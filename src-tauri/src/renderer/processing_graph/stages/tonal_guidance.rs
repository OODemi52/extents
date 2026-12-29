use super::compute::{ImageComputeStage, ImageComputeStageLabels};
use crate::renderer::texture::ImageTexture;
use wgpu::util::DeviceExt;

const LABELS: ImageComputeStageLabels = ImageComputeStageLabels {
    bind_group_layout: "Tonal Guide Bindings",
    pipeline_layout: "Tonal Guide Layout",
    shader: "Tonal Guide Shader",
    pipeline: "Tonal Guide Pipeline",
    bind_group: "Tonal Guide Bind Group",
    encoder: "Tonal Guide Encoder",
    pass: "Tonal Guide Pass",
};

/// Cached, source-based affine guidance coefficients. No recipe or display pixels.
pub(in crate::renderer::processing_graph) struct TonalGuidance {
    moments: ImageTexture,
    temporary: ImageTexture,
    output: ImageTexture,
    parameters: wgpu::Buffer,
    pack: ImageComputeStage,
    horizontal: ImageComputeStage,
    vertical: ImageComputeStage,
    coefficients: ImageComputeStage,
}

impl TonalGuidance {
    pub(in crate::renderer::processing_graph) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: &wgpu::TextureView,
    ) -> Self {
        let moments = ImageTexture::new_two_channel(device, queue, "Tonal Guide Moments");
        let temporary = ImageTexture::new_two_channel(device, queue, "Tonal Guide Temporary");
        let output = ImageTexture::new_two_channel(device, queue, "Tonal Guide Coefficients");
        let parameters = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Tonal Guide Parameters"),
            contents: bytemuck::cast_slice(&[1u32, 1, 0, 0]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let stage = |entry, input, out| {
            ImageComputeStage::new(
                device,
                LABELS,
                include_str!("../../../shaders/tonal_guidance.wgsl"),
                input,
                out,
                parameters.as_entire_binding(),
                wgpu::TextureFormat::Rg32Float,
                None,
                entry,
            )
        };
        let pack = stage("pack", source, moments.view());
        let horizontal = stage("horizontal", moments.view(), temporary.view());
        let vertical = stage("vertical", temporary.view(), output.view());
        let coefficients = stage("coefficients", output.view(), moments.view());
        Self {
            moments,
            temporary,
            output,
            parameters,
            pack,
            horizontal,
            vertical,
            coefficients,
        }
    }

    /// Release any previous full-size development texture even when the new
    /// recipe needs no guide. The smaller guide textures can stay cached.
    pub(in crate::renderer::processing_graph) fn bind_source(
        &mut self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
    ) {
        self.pack.rebind(
            device,
            source,
            self.moments.view(),
            self.parameters.as_entire_binding(),
            None,
        );
    }

    /// Analysis size depends on the source, never on a requested preview size.
    pub(in crate::renderer::processing_graph) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) {
        let factor = width.max(height).div_ceil(1024).max(1);
        let w = width.div_ceil(factor);
        let h = height.div_ceil(factor);
        let radius = ((width.max(height) as f32 * 0.02 / factor as f32).round() as u32).max(1);
        queue.write_buffer(
            &self.parameters,
            0,
            bytemuck::cast_slice(&[factor, radius, 0, 0]),
        );
        self.moments.resize_empty(device, w, h);
        self.temporary.resize_empty(device, w, h);
        self.output.resize_empty(device, w, h);
        self.bind_source(device, source);
        self.horizontal.rebind(
            device,
            self.moments.view(),
            self.temporary.view(),
            self.parameters.as_entire_binding(),
            None,
        );
        self.vertical.rebind(
            device,
            self.temporary.view(),
            self.output.view(),
            self.parameters.as_entire_binding(),
            None,
        );
        self.coefficients.rebind(
            device,
            self.output.view(),
            self.moments.view(),
            self.parameters.as_entire_binding(),
            None,
        );
    }

    pub(in crate::renderer::processing_graph) fn run(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) {
        let (w, h) = (self.output.width(), self.output.height());
        for stage in [
            &self.pack,
            &self.horizontal,
            &self.vertical,
            &self.coefficients,
            &self.horizontal,
            &self.vertical,
        ] {
            stage.run(device, queue, w, h);
        }
    }

    pub(in crate::renderer::processing_graph) fn view(&self) -> &wgpu::TextureView {
        self.output.view()
    }
}
