use super::context::{GpuContext, SurfaceContext};
use super::display_resources::DisplayResources;
use super::image_load::DecodedInput;
use super::image_request::ImageRequest;
use super::input::{DevelopmentSource, Input, OutputTransformSettings, SourceMetadata};
use super::inspection::{
    DisplayScope, DisplayScopeKind, GamutScope, ImageInspection, InspectionSnapshot,
    PipelineInspection, RawImageInspection,
};
use super::processing_graph::{ImageProcessingGraph, PendingScope};
use super::schedule::{RenderSchedule, RenderState};
use super::source_recipe::{RenderRecipe, SourceRecipe};
use super::viewer::Viewer;
use super::{FrameOpening, PresentationFrame, Viewport};
use crate::core::editing::{EditRecipe, ProcessVersion, WhiteBalance, WhiteBalanceInspection};
use crate::core::sidecar::Sidecar;
use anyhow::Result;
use log::{error, info};
use std::path::Path;
use tauri::WebviewWindow;

pub struct Renderer {
    gpu: GpuContext,
    surface: SurfaceContext,
    processing_graph: ImageProcessingGraph,
    display_resources: DisplayResources,
    viewer: Viewer,
    image_request: ImageRequest,
    source_recipe: SourceRecipe,
    render_schedule: RenderSchedule,
    inspection: InspectionSnapshot,
    has_image: bool,
    full_source_path: Option<String>,
    presentation_suspended: bool,
    frame: Option<PresentationFrame>,
    measured_viewport: Viewport,
    opening: Option<FrameOpening>,
    presentation_pending: bool,
}

impl Renderer {
    pub fn new(window: WebviewWindow) -> Result<Self> {
        let gpu = match GpuContext::new() {
            Ok(gpu) => gpu,
            Err(error) => return Err(error),
        };

        let surface = match SurfaceContext::new(window, &gpu) {
            Ok(surface) => surface,
            Err(error) => return Err(error),
        };

        let processing_graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);

        let display_resources = DisplayResources::new(
            &gpu.device,
            surface.format(),
            processing_graph.output_view(),
        );

        let viewer = Viewer::new(surface.width(), surface.height());

        let image_request = ImageRequest::default();

        let render_schedule = RenderSchedule::new();
        let inspection =
            InspectionSnapshot::empty(surface.format(), surface.width(), surface.height());

        let mut renderer = Self {
            gpu,
            surface,
            processing_graph,
            display_resources,
            viewer,
            image_request,
            source_recipe: SourceRecipe::default(),
            render_schedule,
            inspection,
            has_image: false,
            full_source_path: None,
            presentation_suspended: false,
            frame: None,
            measured_viewport: Viewport::default(),
            opening: None,
            presentation_pending: false,
        };

        renderer.refresh_texture_inspection();
        renderer.update_vertices();

        Ok(renderer)
    }

    pub fn begin_image_request(
        &mut self,
        path: &str,
        sidecar: Option<&Sidecar>,
        frame: PresentationFrame,
        viewport: Viewport,
        fit_scale: f32,
    ) -> u64 {
        // Either texture can arrive before the first successful presentation
        // receipt. Give the new generation its own Fit before accepting pixels.
        self.frame = Some(frame);
        self.measured_viewport = viewport;
        self.viewer.update_user_transform(fit_scale, 0.0, 0.0, None);
        self.apply_layout();
        // Keep reusable allocations, but never present the previous photo while
        // the newly selected source is waiting for its first pixels.
        self.clear();
        self.source_recipe.select(path, sidecar);
        self.image_request.begin_request()
    }

    pub(super) fn owns_request(&self, path: &str, request_id: u64) -> bool {
        self.image_request.generation() == request_id && self.source_recipe.selected(path)
    }

    pub(super) fn is_request_active(&self, path: &str, request_id: u64) -> bool {
        self.image_request.is_request_active(request_id) && self.source_recipe.selected(path)
    }

    pub fn update_vertices(&mut self) {
        self.presentation_pending = false;
        let window_width = self.surface.width();

        let window_height = self.surface.height();

        if window_width == 0
            || window_height == 0
            || self.processing_graph.output_width() == 0
            || self.processing_graph.output_height() == 0
        {
            return;
        }

        if !self.viewer.has_valid_viewport() {
            return;
        }

        let (scale_x, scale_y) = self.display_resources.update_vertices_for_surface(
            &self.gpu.queue,
            window_width,
            window_height,
            self.processing_graph.output_width(),
            self.processing_graph.output_height(),
        );

        self.viewer.update_image_quad_scale(scale_x, scale_y);

        self.apply_transform();
    }

    pub fn resize(&mut self, new_width: u32, new_height: u32) {
        if new_width == 0
            || new_height == 0
            || (new_width, new_height) == (self.surface.width(), self.surface.height())
        {
            return;
        }
        self.surface.resize(&self.gpu, new_width, new_height);
        self.apply_layout();
        self.update_vertices();
        self.refresh_texture_inspection();
        self.render();
    }

    pub(super) fn texture_limit(&self) -> u32 {
        self.gpu.device.limits().max_texture_dimension_2d
    }

    pub(super) fn has_preview(&self) -> bool {
        self.has_image && self.full_source_path.is_none()
    }

    /// Sets the current input as the live display image.
    pub(super) fn set_input(
        &mut self,
        decoded: DecodedInput,
        full_path: Option<&str>,
    ) -> Result<[u32; 2], String> {
        let DecodedInput {
            input,
            build_ms,
            saved,
        } = decoded;
        let image = input.image();
        let dimensions = image.dimensions();
        let displayed_size =
            |graph: &ImageProcessingGraph| [graph.output_width(), graph.output_height()];
        // A delayed thumbnail cannot replace an already visible larger preview.
        if full_path.is_none()
            && self.has_image
            && dimensions.width().max(dimensions.height())
                <= self
                    .processing_graph
                    .output_width()
                    .max(self.processing_graph.output_height())
        {
            return Ok(displayed_size(&self.processing_graph));
        }
        let development_source = input.development_source();
        let output_transform = input.output_transform();

        self.display_checkboard(image.has_transparency());
        let edits = self.source_recipe.bind_input(saved.as_ref());
        self.upload_source_image(&input, &edits);
        self.inspection.pipeline.user_exposure_ev = edits.recipe.exposure_ev;
        self.update_inspection_for_input(
            dimensions.width(),
            dimensions.height(),
            image.has_transparency(),
            development_source,
            input.source_metadata(),
            output_transform,
        );
        self.inspection.timings.input_build_ms = Some(build_ms);
        self.full_source_path = full_path.map(str::to_owned);
        self.render();
        if full_path.is_some() {
            self.image_request.clear();
        }
        Ok(displayed_size(&self.processing_graph))
    }

    pub(super) fn full_source_path(&self) -> Option<&str> {
        self.full_source_path.as_deref()
    }

    pub(super) fn scope_request(
        &self,
        path: &str,
        recipe: Option<&EditRecipe>,
        version: ProcessVersion,
    ) -> Option<u64> {
        (self.full_source_path() == Some(path)
            && self.processing_graph.matches_recipe(recipe, version))
        .then(|| self.image_request.generation())
    }

    pub(super) fn is_source_selected(&self, path: &str) -> bool {
        self.source_recipe.selected(path)
    }

    pub(super) fn cold_development(&self, input: &Input) -> Option<Box<dyn FnOnce() + Send>> {
        self.processing_graph
            .cold_development(&self.gpu.device, input.development_source())
    }

    pub(super) fn cold_scope(
        &self,
        kind: Option<DisplayScopeKind>,
    ) -> Option<Box<dyn FnOnce() + Send>> {
        self.processing_graph.cold_scope(&self.gpu.device, kind)
    }

    pub(super) fn enqueue_gamut_scope(&mut self, path: &str) -> PendingScope<GamutScope> {
        self.processing_graph
            .enqueue_gamut_scope(&self.gpu.device, &self.gpu.queue, path)
    }

    pub(super) fn enqueue_display_scope(
        &mut self,
        path: &str,
        kind: DisplayScopeKind,
    ) -> PendingScope<DisplayScope> {
        self.processing_graph
            .enqueue_display_scope(&self.gpu.device, &self.gpu.queue, path, kind)
    }

    pub(super) fn inspect_white_balance(&self, recipe: &EditRecipe) -> WhiteBalanceInspection {
        self.processing_graph.inspect_white_balance(recipe)
    }

    pub(super) fn pick_white_balance(&self, path: &str, x: f32, y: f32) -> Result<WhiteBalance> {
        anyhow::ensure!(
            self.has_image
                && !self.presentation_suspended
                && self.full_source_path.as_deref() == Some(path),
            "Wait for the full photo to load before sampling white balance."
        );
        let surface = [self.surface.width(), self.surface.height()];
        let dimensions = [
            self.processing_graph.output_width(),
            self.processing_graph.output_height(),
        ];
        let [sx, sy] =
            self.viewer
                .pick_pixel(x, y, surface, dimensions, self.presentation_pending)?;
        self.processing_graph
            .pick_white_balance(&self.gpu.device, &self.gpu.queue, sx, sy)
    }

    fn upload_source_image(&mut self, input: &Input, edits: &RenderRecipe) {
        let dimensions = input.image().dimensions();
        let (width, height) = (dimensions.width(), dimensions.height());
        info!("[Renderer] Uploading source image ({}x{})", width, height);

        self.has_image = true;

        self.processing_graph.set_input_with_recipe(
            &self.gpu.device,
            &self.gpu.queue,
            input,
            &edits.recipe,
            edits.version,
        );
        self.refresh_texture_inspection();

        self.display_resources
            .bind_image_texture(&self.gpu.device, self.processing_graph.output_view());

        self.update_vertices();
    }

    pub(super) fn sync_source_recipe(&mut self, path: Option<&str>, sidecar: &Sidecar) {
        let recipe = sidecar.recipe();
        let version = sidecar.process_version();
        if self.source_recipe.sync(path, sidecar)
            && !self.processing_graph.matches_recipe(Some(recipe), version)
        {
            self.update_edit_recipe(recipe, version);
            self.render();
        }
    }

    /// Updates graph-owned edit parameters and reruns GPU image processing.
    pub fn update_edit_recipe(&mut self, recipe: &EditRecipe, version: ProcessVersion) {
        self.processing_graph
            .set_recipe(&self.gpu.device, &self.gpu.queue, recipe, version);
        self.inspection.pipeline.process_version = version;
        self.inspection.pipeline.user_exposure_ev = recipe.exposure_ev;
        if self.has_image {
            self.inspection.pipeline.base_exposure_ev =
                Some(self.processing_graph.base_exposure_ev());
            self.inspection.pipeline.camera_white_balance =
                self.processing_graph.camera_white_balance();
            self.inspection.pipeline.white_balance =
                Some(self.processing_graph.white_balance_inspection());
        }
    }

    pub fn process_version(&self) -> ProcessVersion {
        self.processing_graph.process_version()
    }

    pub fn clear(&mut self) {
        self.source_recipe = SourceRecipe::default();
        self.full_source_path = None;
        self.image_request.clear();

        self.has_image = false;
        self.inspection.has_image = false;
        self.inspection.image = None;
        self.inspection.pipeline = PipelineInspection::default();
        self.inspection.timings = Default::default();

        self.render();
    }

    pub fn update_transform(
        &mut self,
        scale: f32,
        offset_x: f32,
        offset_y: f32,
        manual_size: Option<[u32; 2]>,
    ) {
        self.viewer
            .update_user_transform(scale, offset_x, offset_y, manual_size);
        if self.apply_layout() {
            self.update_vertices();
        } else {
            self.apply_transform();
        }
    }

    fn display_checkboard(&mut self, enabled: bool) {
        if !self.viewer.set_checkerboard_enabled(enabled) {
            return;
        }

        self.apply_transform();
    }

    pub fn update_proxy_viewport(&mut self, x: f32, y: f32, width: f32, height: f32) {
        self.measured_viewport = Viewport::measured(x, y, width, height);
        self.viewer.update_viewport(self.measured_viewport);
    }

    pub fn set_clipping_preview(&mut self, shadows: bool, highlights: bool) {
        self.display_resources
            .set_clipping(&self.gpu.queue, shadows, highlights);
        self.render();
    }

    fn apply_layout(&mut self) -> bool {
        let Some(frame) = self.frame else {
            return false;
        };
        let surface = [self.surface.width(), self.surface.height()];
        let viewport = frame.viewport_for(self.measured_viewport, surface);
        let moved = self.viewer.update_viewport(viewport);
        moved || self.opening != frame.opening_for(surface)
    }

    pub(super) fn set_frame_opening(&mut self, frame: PresentationFrame) {
        self.frame = Some(frame);
        self.apply_layout();
    }

    /// Accept layout changes in command order, without calling into Metal.
    /// A pending draw always uses the latest state, including a later suspend.
    pub(super) fn stage_viewport(
        &mut self,
        frame: PresentationFrame,
        viewport: Viewport,
        manual_size: Option<[u32; 2]>,
        scale: f32,
        offset_x: f32,
        offset_y: f32,
    ) -> bool {
        self.frame = Some(frame);
        self.measured_viewport = viewport;
        let moved = self.apply_layout();
        let transformed = self
            .viewer
            .update_user_transform(scale, offset_x, offset_y, manual_size);
        let resumed = self.set_presentation_suspended(false);
        if self.presentation_pending || !(moved || transformed || resumed) {
            return false;
        }
        self.presentation_pending = true;
        true
    }

    pub(super) fn draw_pending_viewport(&mut self) {
        if self.presentation_pending {
            self.update_vertices();
            self.render();
        }
    }

    pub fn should_render(&self) -> bool {
        self.render_schedule.should_render()
    }

    pub fn set_render_state(&mut self, state: RenderState) {
        self.render_schedule.set_state(state);
    }

    /// Controls only whether the retained image is composited onto the window.
    /// Image and processing resources remain resident while presentation is suspended.
    pub fn set_presentation_suspended(&mut self, suspended: bool) -> bool {
        if self.presentation_suspended == suspended {
            return false;
        }

        self.presentation_suspended = suspended;

        true
    }

    pub fn render(&mut self) {
        if self.render_schedule.is_paused() {
            return;
        }

        if self.presentation_pending {
            self.update_vertices();
        }
        let opening = self
            .frame
            .and_then(|frame| frame.opening_for([self.surface.width(), self.surface.height()]));
        if self.opening != opening {
            self.opening = opening;
            self.display_resources.set_opening(&self.gpu.queue, opening);
        }

        let output = match self.surface.current_texture() {
            Ok(texture) => texture,

            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                return;
            }

            Err(e) => {
                error!("[Renderer] Failed to get current texture: {:?}", e);
                return;
            }
        };

        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });

        {
            let glass = self.opening.filter(|_| self.surface.transparent());
            let background = if glass.is_some() {
                wgpu::Color::TRANSPARENT
            } else {
                wgpu::Color {
                    r: 0.01,
                    g: 0.01,
                    b: 0.01,
                    a: 1.0,
                }
            };
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(background),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            if let Some(bounds) = glass {
                self.display_resources.draw_backdrop(
                    &mut render_pass,
                    bounds,
                    self.surface.width(),
                    self.surface.height(),
                );
            }
            if self.has_image && !self.presentation_suspended {
                // The viewport controls fit and picking. A panned or zoomed photo
                // can extend underneath translucent controls anywhere in the window.
                self.display_resources.draw(&mut render_pass);
            }
        }

        self.gpu.queue.submit(std::iter::once(encoder.finish()));

        output.present();

        self.render_schedule.mark_rendered();
    }

    /// Returns the current Inspector snapshot.
    pub fn inspection_snapshot(&self) -> InspectionSnapshot {
        self.inspection.clone()
    }

    /// Captures the current display output texture to a PNG artifact.
    pub fn capture_display_output_png(&self, path: &Path) -> Result<(u32, u32)> {
        self.processing_graph
            .capture_display_output_png(&self.gpu.device, &self.gpu.queue, path)
    }

    fn apply_transform(&mut self) {
        let Some(transform) = self
            .viewer
            .transform_for_surface(self.surface.width(), self.surface.height())
        else {
            return;
        };

        self.display_resources.update_transform(
            &self.gpu.queue,
            transform.scale,
            transform.offset_x,
            transform.offset_y,
            transform.checkerboard_enabled,
        );
    }

    fn update_inspection_for_input(
        &mut self,
        width: u32,
        height: u32,
        has_transparency: bool,
        development_source: DevelopmentSource,
        source_metadata: &SourceMetadata,
        output_transform: OutputTransformSettings,
    ) {
        self.inspection.has_image = true;
        self.inspection.image = Some(ImageInspection {
            source_kind: development_source.source_kind().to_string(),
            width,
            height,
            has_transparency,
            raw: source_metadata
                .raw_metadata()
                .map(RawImageInspection::from_source_metadata),
        });
        self.inspection.pipeline = PipelineInspection {
            process_version: self.processing_graph.process_version(),
            development_source: development_source.label().to_string(),
            display_intent: output_transform.display_intent().label().to_string(),
            base_exposure_ev: Some(output_transform.base_exposure_ev()),
            user_exposure_ev: self.inspection.pipeline.user_exposure_ev,
            camera_white_balance: self.processing_graph.camera_white_balance(),
            white_balance: Some(self.processing_graph.white_balance_inspection()),
        };
    }

    fn refresh_texture_inspection(&mut self) {
        self.inspection.textures = self.processing_graph.texture_inspection(
            self.surface.format(),
            self.surface.width(),
            self.surface.height(),
        );
    }
}
