#[path = "display_scope.rs"]
mod display_scope;
#[path = "gamut_scope.rs"]
mod gamut_scope;
#[path = "scope_readback.rs"]
mod scope_readback;
#[path = "white_balance_picker.rs"]
mod white_balance_picker;

use display_scope::{DisplayScopePipelines, DisplayScopeReducer};
use gamut_scope::GamutSampler;
pub(in crate::renderer) use scope_readback::PendingScope;

use super::super::inspection::{capture_output_png, TextureInspection, TextureResourceInspection};
use super::super::output::{read_output_image, RenderSettings};
use super::super::texture::ImageTexture;
use super::parameters::{
    AdjustmentParameters, AdjustmentParametersBuffer, DevelopmentParameters,
    DevelopmentParametersBuffer, OutputTransformParameters, OutputTransformParametersBuffer,
};
use super::stages::{
    AdjustmentStage, DevelopmentPipelines, DevelopmentStage, OutputTransformStage, TonalGuidance,
};
use crate::core::editing::{EditRecipe, ProcessVersion};
use crate::renderer::input::{DevelopmentSource, Input, OutputTransformSettings};
use crate::renderer::inspection::DisplayScopeKind;
use anyhow::Result;
use image::RgbaImage;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// GPU-side image processing graph for the active renderer image.
///
/// The graph owns source upload, GPU-side image stage execution, and the current
/// output texture consumed by display resources.
pub(in crate::renderer) struct ImageProcessingGraph {
    source_texture: ImageTexture,
    development_output_texture: ImageTexture,
    adjustment_output_texture: ImageTexture,
    output_texture: ImageTexture,
    development_parameters_buffer: DevelopmentParametersBuffer,
    adjustment_parameters_buffer: AdjustmentParametersBuffer,
    output_transform_parameters_buffer: OutputTransformParametersBuffer,
    development_pipelines: Arc<DevelopmentPipelines>,
    development_stage: DevelopmentStage,
    adjustment_stage: AdjustmentStage,
    output_transform_stage: OutputTransformStage,
    gamut_sampler: Arc<OnceLock<GamutSampler>>,
    display_scope_pipelines: Arc<DisplayScopePipelines>,
    display_scopes: HashMap<DisplayScopeKind, DisplayScopeReducer>,
    guidance: TonalGuidance,
    guidance_ready: bool,
    recipe: EditRecipe,
    process_version: ProcessVersion,
    output_transform: OutputTransformSettings,
}

impl ImageProcessingGraph {
    /// Creates an empty processing graph with placeholder source and output textures.
    pub(in crate::renderer) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let source_texture = ImageTexture::new_source(device, queue);
        let development_output_texture = ImageTexture::new_development_output(device, queue);
        let adjustment_output_texture = ImageTexture::new_adjustment_output(device, queue);
        let output_texture = ImageTexture::new_display_output(device, queue);
        let development_parameters_buffer = DevelopmentParametersBuffer::new(device);
        let adjustment_parameters_buffer = AdjustmentParametersBuffer::new(device);
        let output_transform_parameters_buffer = OutputTransformParametersBuffer::new(device);
        let development_pipelines = Arc::new(DevelopmentPipelines::new(device));
        let development_stage = DevelopmentStage::new(
            device,
            queue,
            &development_pipelines,
            DevelopmentSource::Raster(crate::core::image::source::RasterEncoding::Srgb),
            source_texture.view(),
            development_output_texture.view(),
            development_parameters_buffer.as_entire_binding(),
        );
        let guidance = TonalGuidance::new(device, queue, development_output_texture.view());
        let adjustment_stage = AdjustmentStage::new(
            device,
            development_output_texture.view(),
            adjustment_output_texture.view(),
            adjustment_parameters_buffer.as_entire_binding(),
            guidance.view(),
        );
        let output_transform_stage = OutputTransformStage::new(
            device,
            adjustment_output_texture.view(),
            output_texture.view(),
            output_transform_parameters_buffer.as_entire_binding(),
        );

        Self {
            source_texture,
            development_output_texture,
            adjustment_output_texture,
            output_texture,
            development_parameters_buffer,
            adjustment_parameters_buffer,
            output_transform_parameters_buffer,
            development_pipelines,
            development_stage,
            adjustment_stage,
            output_transform_stage,
            gamut_sampler: Arc::default(),
            display_scope_pipelines: Arc::default(),
            display_scopes: HashMap::new(),
            guidance,
            guidance_ready: false,
            recipe: EditRecipe::default(),
            process_version: ProcessVersion::default(),
            output_transform: OutputTransformSettings::direct_sdr(),
        }
    }

    /// The raster preview remains usable while Metal builds the RAW pipelines.
    pub(in crate::renderer) fn cold_development(
        &self,
        device: &wgpu::Device,
        source: DevelopmentSource,
    ) -> Option<Box<dyn FnOnce() + Send>> {
        if source != DevelopmentSource::RawBayer2x2 || !self.development_pipelines.needs_raw() {
            return None;
        }
        let pipelines = self.development_pipelines.clone();
        let device = device.clone();
        Some(Box::new(move || pipelines.prepare_raw(&device)))
    }

    /// Detached preparation lets Metal compile without holding the live renderer mutex.
    pub(in crate::renderer) fn cold_scope(
        &self,
        device: &wgpu::Device,
        kind: Option<DisplayScopeKind>,
    ) -> Option<Box<dyn FnOnce() + Send>> {
        match kind {
            Some(kind) if self.display_scope_pipelines.for_kind(kind).get().is_none() => {
                let pipelines = self.display_scope_pipelines.clone();
                let device = device.clone();
                Some(Box::new(move || {
                    pipelines.get(&device, kind);
                }))
            }
            None if self.gamut_sampler.get().is_none() => {
                let sampler = self.gamut_sampler.clone();
                let device = device.clone();
                Some(Box::new(move || {
                    sampler.get_or_init(|| GamutSampler::new(&device));
                }))
            }
            _ => None,
        }
    }

    /// Install the selected edits before any development or display pass of a new source.
    pub(in crate::renderer) fn set_input_with_recipe(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: &Input,
        recipe: &EditRecipe,
        version: ProcessVersion,
    ) {
        self.recipe.clone_from(recipe);
        self.set_input(device, queue, input, version);
    }

    /// Applies the same source and output settings for desktop and offscreen use.
    pub(in crate::renderer) fn set_input(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: &Input,
        process_version: ProcessVersion,
    ) {
        self.process_version = process_version;
        self.output_transform = input.output_transform();
        self.configure_output_transform(queue);
        let image = input.image();
        let dimensions = image.dimensions();
        self.upload_source_image(
            device,
            queue,
            image.texels(),
            dimensions.width(),
            dimensions.height(),
            input.development_source(),
            input.development_parameters(),
        );
    }

    /// Uploads packed renderer texels and runs the graph's current processing stages.
    fn upload_source_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texels: &[f32],
        width: u32,
        height: u32,
        development_source: DevelopmentSource,
        development_parameters: DevelopmentParameters,
    ) {
        let source_format = match development_source {
            DevelopmentSource::RawBayer2x2 => wgpu::TextureFormat::R32Float,
            DevelopmentSource::Raster(_) => wgpu::TextureFormat::Rgba32Float,
        };
        self.source_texture
            .update_source(device, queue, texels, width, height, source_format);
        self.development_parameters_buffer
            .set_source(queue, development_parameters, &self.recipe);
        self.development_output_texture
            .resize_empty(device, width, height);
        self.adjustment_output_texture
            .resize_empty(device, width, height);
        self.output_texture.resize_empty(device, width, height);
        self.rebind_stages(device, queue, development_source);
        if !self.recipe.needs_tonal_guidance() {
            self.guidance
                .bind_source(device, self.development_output_texture.view());
        }
        self.run_full_graph(device, queue);
    }

    pub(in crate::renderer) fn process_version(&self) -> ProcessVersion {
        self.process_version
    }

    pub(in crate::renderer) fn base_exposure_ev(&self) -> f32 {
        self.output_transform.base_exposure_ev()
    }

    pub(in crate::renderer) fn camera_white_balance(&self) -> Option<[f32; 3]> {
        self.development_parameters_buffer.camera_white_balance()
    }

    pub(in crate::renderer) fn white_balance_inspection(
        &self,
    ) -> crate::core::editing::WhiteBalanceInspection {
        self.inspect_white_balance(&self.recipe)
    }

    pub(in crate::renderer) fn inspect_white_balance(
        &self,
        recipe: &EditRecipe,
    ) -> crate::core::editing::WhiteBalanceInspection {
        self.development_parameters_buffer
            .inspect_white_balance(recipe)
    }

    pub(in crate::renderer) fn solve_white_balance_sample(
        &self,
        rgb: [f32; 3],
    ) -> Result<crate::core::editing::WhiteBalance> {
        self.development_parameters_buffer
            .solve_white_balance_sample(rgb)
    }

    /// Applies a recipe and its process version together, including on retained images.
    pub(in crate::renderer) fn set_recipe(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        recipe: &EditRecipe,
        version: ProcessVersion,
    ) {
        let white_changed = self.recipe.white_balance != recipe.white_balance
            || (recipe.white_balance.is_none()
                && (self.recipe.temperature != recipe.temperature
                    || self.recipe.tint != recipe.tint));
        self.recipe = recipe.clone();
        self.process_version = version;
        let adjustments_changed = self.configure_output_transform(queue);
        if white_changed {
            self.development_parameters_buffer.update(queue, recipe);
            self.guidance_ready = false;
            self.development_stage.run_color(
                device,
                queue,
                self.development_output_texture.width(),
                self.development_output_texture.height(),
            );
        } else if !adjustments_changed {
            self.run_output_transform(device, queue);
            return;
        }
        self.run_from_adjustments(device, queue);
    }

    #[cfg(test)]
    pub(in crate::renderer) fn update_output_transform(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        display_intent: u32,
        base_exposure_ev: f32,
    ) {
        use crate::renderer::input::DisplayIntent;
        let intent = match display_intent {
            0 => DisplayIntent::DirectSdr,
            1 => DisplayIntent::ToneMapToSdr,
            _ => panic!("unknown test display intent"),
        };
        self.output_transform = OutputTransformSettings::fixed(intent, base_exposure_ev);
        if self.configure_output_transform(queue) {
            self.run_from_adjustments(device, queue);
        } else {
            self.run_output_transform(device, queue);
        }
    }

    fn configure_output_transform(&mut self, queue: &wgpu::Queue) -> bool {
        let base_exposure_ev = self.base_exposure_ev();
        let parameters = OutputTransformParameters::from_output_transform(
            self.output_transform.display_intent().graph_value(),
        );

        self.output_transform_parameters_buffer
            .update(queue, parameters);
        self.adjustment_parameters_buffer.update(
            queue,
            AdjustmentParameters::from_recipe(&self.recipe, base_exposure_ev),
        )
    }

    /// Returns the current graph output view used by the display resources.
    pub(in crate::renderer) fn output_view(&self) -> &wgpu::TextureView {
        self.output_texture.view()
    }

    /// Returns the current graph output width.
    pub(in crate::renderer) fn output_width(&self) -> u32 {
        self.output_texture.width()
    }

    /// Returns the current graph output height.
    pub(in crate::renderer) fn output_height(&self) -> u32 {
        self.output_texture.height()
    }

    /// Captures the current display output texture to an 8-bit sRGB PNG.
    pub(in crate::renderer) fn capture_display_output_png(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &Path,
    ) -> Result<(u32, u32)> {
        capture_output_png(
            device,
            queue,
            self.output_texture.texture(),
            self.output_texture.width(),
            self.output_texture.height(),
            path,
        )
    }

    /// Reads sRGB output at the requested size without requiring a file or surface.
    pub(in crate::renderer) fn read_display_output(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        settings: &RenderSettings,
    ) -> Result<RgbaImage> {
        read_output_image(
            device,
            queue,
            self.output_texture.texture(),
            self.output_texture.width(),
            self.output_texture.height(),
            settings,
        )
    }

    /// Returns graph texture state for the Inspector.
    pub(in crate::renderer) fn texture_inspection(
        &self,
        surface_format: wgpu::TextureFormat,
        surface_width: u32,
        surface_height: u32,
    ) -> TextureInspection {
        TextureInspection {
            source: texture_resource_inspection(&self.source_texture),
            development_output: texture_resource_inspection(&self.development_output_texture),
            adjustment_output: texture_resource_inspection(&self.adjustment_output_texture),
            display_output: texture_resource_inspection(&self.output_texture),
            surface: TextureResourceInspection::new(
                "Window Surface",
                surface_format,
                surface_width,
                surface_height,
            ),
        }
    }

    fn rebind_stages(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        development_source: DevelopmentSource,
    ) {
        self.development_stage.rebuild_or_rebind(
            device,
            queue,
            &self.development_pipelines,
            development_source,
            self.source_texture.view(),
            self.development_output_texture.view(),
            self.development_parameters_buffer.as_entire_binding(),
            self.development_output_texture.width(),
            self.development_output_texture.height(),
        );
        self.adjustment_stage.rebind(
            device,
            self.development_output_texture.view(),
            self.adjustment_output_texture.view(),
            self.adjustment_parameters_buffer.as_entire_binding(),
            self.guidance.view(),
        );
        self.output_transform_stage.rebind(
            device,
            self.adjustment_output_texture.view(),
            self.output_texture.view(),
            self.output_transform_parameters_buffer.as_entire_binding(),
        );
    }

    fn run_full_graph(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.guidance_ready = false;
        self.development_stage.run(
            device,
            queue,
            self.development_output_texture.width(),
            self.development_output_texture.height(),
        );
        self.run_from_adjustments(device, queue);
    }

    fn run_from_adjustments(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.recipe.needs_tonal_guidance() && !self.guidance_ready {
            self.guidance.prepare(
                device,
                queue,
                self.development_output_texture.view(),
                self.development_output_texture.width(),
                self.development_output_texture.height(),
            );
            self.guidance.run(device, queue);
            self.adjustment_stage.rebind(
                device,
                self.development_output_texture.view(),
                self.adjustment_output_texture.view(),
                self.adjustment_parameters_buffer.as_entire_binding(),
                self.guidance.view(),
            );
            self.guidance_ready = true;
        }
        self.adjustment_stage.run(
            device,
            queue,
            self.adjustment_output_texture.width(),
            self.adjustment_output_texture.height(),
        );
        self.run_output_transform(device, queue);
    }

    fn run_output_transform(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.output_transform_stage.run(
            device,
            queue,
            self.output_texture.width(),
            self.output_texture.height(),
        );
    }
}

fn texture_resource_inspection(texture: &ImageTexture) -> TextureResourceInspection {
    TextureResourceInspection::new(
        texture.label(),
        texture.format(),
        texture.width(),
        texture.height(),
    )
}

#[cfg(test)]
#[path = "display_scope_tests.rs"]
mod display_scope_tests;

#[cfg(test)]
#[path = "gamut_scope_tests.rs"]
mod gamut_scope_tests;

#[cfg(test)]
#[path = "tonal_tests.rs"]
mod tonal_tests;

#[cfg(test)]
#[path = "process_version_tests.rs"]
mod process_version_tests;

#[cfg(test)]
#[path = "raw_development_tests.rs"]
mod raw_development_tests;

#[cfg(test)]
#[path = "white_balance_tests.rs"]
mod white_balance_tests;

#[cfg(test)]
#[path = "raster_icc_tests.rs"]
mod raster_icc_tests;
