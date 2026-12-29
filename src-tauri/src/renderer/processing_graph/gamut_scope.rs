use super::{ImageProcessingGraph, PendingScope};
use crate::core::editing::{EditRecipe, ProcessVersion};
use crate::renderer::inspection::GamutScope;

const GRID_EDGE: u32 = 64;
const PAIR_BYTES: u64 = std::mem::size_of::<[f32; 8]>() as u64;
const SHADER: &str = concat!(
    include_str!("../../shaders/oklab.wgsl"),
    include_str!("../../shaders/display_gamut.wgsl"),
    include_str!("../../shaders/gamut_scope.wgsl"),
);

pub(super) struct GamutSampler {
    pipeline: wgpu::ComputePipeline,
    pairs: wgpu::Buffer,
}

impl GamutSampler {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Gamut scope shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Gamut scope sampling"),
            layout: None,
            module: &shader,
            entry_point: Some("sample_gamut"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[("grid_edge", GRID_EDGE.into())],
                ..Default::default()
            },
            cache: None,
        });
        let pairs = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Gamut scope samples"),
            size: PAIR_BYTES * u64::from(GRID_EDGE * GRID_EDGE),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        Self { pipeline, pairs }
    }

    fn enqueue(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        adjusted: &wgpu::TextureView,
        displayed: &wgpu::TextureView,
        scope: GamutScope,
    ) -> PendingScope<GamutScope> {
        let bytes = PAIR_BYTES * u64::from(scope.grid_width * scope.grid_height);
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Gamut scope readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Gamut scope input"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(adjusted),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(displayed),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.pairs.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Sample adjusted and display RGB"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(
                scope.grid_width.div_ceil(8),
                scope.grid_height.div_ceil(8),
                1,
            );
        }
        // Each request has its own readback buffer. The GPU can reuse pairs on the next submission.
        encoder.copy_buffer_to_buffer(&self.pairs, 0, &staging, 0, bytes);
        let submission = queue.submit([encoder.finish()]);
        PendingScope::new(device, staging, submission, scope, unpack_pairs)
    }
}

fn unpack_pairs(scope: &mut GamutScope, bytes: &[u8]) {
    scope.samples = bytemuck::cast_slice::<u8, [f32; 8]>(bytes)
        .iter()
        .filter_map(|&[r, g, b, alpha, dr, dg, db, _]| {
            let pair = [r, g, b, dr, dg, db, alpha];
            (alpha > 0.0 && pair.iter().all(|v| v.is_finite())).then_some(pair)
        })
        .collect();
}

impl ImageProcessingGraph {
    pub(in crate::renderer) fn matches_recipe(
        &self,
        recipe: Option<&EditRecipe>,
        version: ProcessVersion,
    ) -> bool {
        self.process_version == version && recipe.map_or(true, |expected| &self.recipe == expected)
    }

    pub(in crate::renderer) fn enqueue_gamut_scope(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
    ) -> PendingScope<GamutScope> {
        let source_width = self.output_width();
        let source_height = self.output_height();
        let scope = GamutScope {
            source_path: path.to_owned(),
            process_version: self.process_version,
            recipe: self.recipe.clone(),
            source_kind: self.development_stage.development_source().source_kind(),
            source_width,
            source_height,
            grid_width: source_width.min(GRID_EDGE),
            grid_height: source_height.min(GRID_EDGE),
            samples: Vec::new(),
        };
        self.gamut_sampler
            .get_or_init(|| GamutSampler::new(device))
            .enqueue(
                device,
                queue,
                self.adjustment_output_texture.view(),
                self.output_texture.view(),
                scope,
            )
    }
}
