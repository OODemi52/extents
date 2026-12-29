mod raster;
mod raw_bayer;

use super::compute::ImageComputePipeline;
use crate::core::image::source::RasterEncoding;
use crate::renderer::input::DevelopmentSource;
use raster::RasterDevelopmentStage;
use raw_bayer::{RawBayerDevelopmentStage, RawBayerPipelines};
use std::sync::OnceLock;

pub(in crate::renderer::processing_graph) struct DevelopmentPipelines {
    raster: ImageComputePipeline,
    raw: OnceLock<RawBayerPipelines>,
}

impl DevelopmentPipelines {
    pub(in crate::renderer::processing_graph) fn new(device: &wgpu::Device) -> Self {
        Self {
            raster: RasterDevelopmentStage::compile(device),
            raw: OnceLock::new(),
        }
    }

    pub(in crate::renderer::processing_graph) fn needs_raw(&self) -> bool {
        self.raw.get().is_none()
    }

    pub(in crate::renderer::processing_graph) fn prepare_raw(&self, device: &wgpu::Device) {
        self.raw(device);
    }

    fn raw(&self, device: &wgpu::Device) -> &RawBayerPipelines {
        self.raw.get_or_init(|| RawBayerPipelines::new(device))
    }
}

/// Source-specific development pipeline for uploaded renderer input.
///
/// Raster input and RAW Bayer input have different source-domain semantics, so
/// development is selected at the graph boundary instead of branching inside one
/// large shader.
pub(in crate::renderer::processing_graph) enum DevelopmentStage {
    Raster(RasterDevelopmentStage, RasterEncoding),
    RawBayer(RawBayerDevelopmentStage),
}

impl DevelopmentStage {
    pub(in crate::renderer::processing_graph) fn camera_rgb(&self) -> Option<&wgpu::Texture> {
        match self {
            Self::RawBayer(stage) => Some(stage.camera_rgb()),
            Self::Raster(..) => None,
        }
    }

    /// Creates a development pipeline for the provided source kind.
    pub(in crate::renderer::processing_graph) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &DevelopmentPipelines,
        development_source: DevelopmentSource,
        source_view: &wgpu::TextureView,
        output_view: &wgpu::TextureView,
        development_parameters_binding: wgpu::BindingResource<'_>,
    ) -> Self {
        match development_source {
            DevelopmentSource::Raster(encoding) => Self::Raster(
                RasterDevelopmentStage::new(
                    device,
                    &pipelines.raster,
                    source_view,
                    output_view,
                    development_parameters_binding,
                ),
                encoding,
            ),
            DevelopmentSource::RawBayer2x2 => Self::RawBayer(RawBayerDevelopmentStage::new(
                device,
                queue,
                pipelines.raw(device),
                source_view,
                output_view,
                development_parameters_binding,
            )),
        }
    }

    /// Returns the source kind this development pipeline was created for.
    pub(in crate::renderer::processing_graph) fn development_source(&self) -> DevelopmentSource {
        match self {
            Self::Raster(_, encoding) => DevelopmentSource::Raster(*encoding),
            Self::RawBayer(_) => DevelopmentSource::RawBayer2x2,
        }
    }

    /// Recreates this pipeline if the source kind changed, otherwise rebinds resources.
    pub(in crate::renderer::processing_graph) fn rebuild_or_rebind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &DevelopmentPipelines,
        development_source: DevelopmentSource,
        source_view: &wgpu::TextureView,
        output_view: &wgpu::TextureView,
        development_parameters_binding: wgpu::BindingResource<'_>,
        width: u32,
        height: u32,
    ) {
        if let (Self::Raster(_, current), DevelopmentSource::Raster(next)) =
            (&mut *self, development_source)
        {
            // Raster encodings share one shader. Its source uniform was updated by the graph.
            *current = next;
        }
        if self.development_source() != development_source {
            *self = Self::new(
                device,
                queue,
                pipelines,
                development_source,
                source_view,
                output_view,
                development_parameters_binding.clone(),
            );
        }

        self.rebind(
            device,
            source_view,
            output_view,
            development_parameters_binding,
            width,
            height,
        );
    }

    /// Rebinds this pipeline after graph texture resources are replaced.
    pub(in crate::renderer::processing_graph) fn rebind(
        &mut self,
        device: &wgpu::Device,
        source_view: &wgpu::TextureView,
        output_view: &wgpu::TextureView,
        development_parameters_binding: wgpu::BindingResource<'_>,
        width: u32,
        height: u32,
    ) {
        match self {
            Self::Raster(stage, _) => stage.rebind(
                device,
                source_view,
                output_view,
                development_parameters_binding,
            ),
            Self::RawBayer(stage) => stage.rebind(
                device,
                source_view,
                output_view,
                development_parameters_binding,
                width,
                height,
            ),
        }
    }

    /// Runs the selected development pipeline over the current source dimensions.
    pub(in crate::renderer::processing_graph) fn run(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
    ) {
        match self {
            Self::Raster(stage, _) => stage.run(device, queue, width, height),
            Self::RawBayer(stage) => stage.run(device, queue, width, height),
        }
    }

    pub(in crate::renderer::processing_graph) fn run_color(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
    ) {
        match self {
            Self::Raster(stage, _) => stage.run(device, queue, width, height),
            Self::RawBayer(stage) => stage.run_color(device, queue, width, height),
        }
    }
}
