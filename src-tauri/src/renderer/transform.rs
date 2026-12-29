use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

/// Physical pixels of the rounded opening in the webview frame.
#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
pub struct FrameOpening {
    pub rect: [u32; 4],
    pub radius: u32,
}

#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
pub struct TransformUniforms {
    pub scale: [f32; 2],
    pub offset: [f32; 2],
    pub display_checkerboard: f32,
    pub frame_radius: f32,
    pub clipping: [u32; 2],
    pub opening: [f32; 4],
}

impl Default for TransformUniforms {
    fn default() -> Self {
        Self {
            scale: [1.0, 1.0],
            offset: [0.0, 0.0],
            display_checkerboard: 0.0,
            frame_radius: 0.0,
            clipping: [0, 0],
            opening: [0.0; 4],
        }
    }
}

pub struct TransformBuffer {
    uniforms: TransformUniforms,
    buffer: wgpu::Buffer,
}

impl TransformBuffer {
    pub fn new(device: &wgpu::Device) -> Self {
        let uniforms = TransformUniforms::default();

        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Transform Buffer"),
            contents: bytemuck::cast_slice(&[uniforms]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self { uniforms, buffer }
    }

    pub fn update(
        &mut self,
        queue: &wgpu::Queue,
        scale: f32,
        offset_x: f32,
        offset_y: f32,
        checkerboard_enabled: f32,
    ) {
        self.uniforms.scale = [scale, scale];

        self.uniforms.offset = [offset_x, offset_y];

        self.uniforms.display_checkerboard = checkerboard_enabled;

        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&[self.uniforms]));
    }

    pub fn set_opening(&mut self, queue: &wgpu::Queue, bounds: Option<FrameOpening>) {
        let frame = bounds.unwrap_or_default();
        self.uniforms.frame_radius = frame.radius as f32;
        self.uniforms.opening = frame.rect.map(|v| v as f32);
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&self.uniforms));
    }

    pub fn set_clipping(&mut self, queue: &wgpu::Queue, shadows: bool, highlights: bool) {
        self.uniforms.clipping = [u32::from(shadows), u32::from(highlights)];
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&self.uniforms));
    }

    pub fn as_entire_binding(&self) -> wgpu::BindingResource<'_> {
        self.buffer.as_entire_binding()
    }
}
