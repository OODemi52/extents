use super::{ImageProcessingGraph, PendingScope};
use crate::renderer::inspection::{DisplayScope, DisplayScopeKind};
use std::sync::OnceLock;
use wgpu::util::DeviceExt;

const DENSITY_EDGE: u32 = 128;
const SAMPLE_EDGE: u32 = 1024;

impl DisplayScopeKind {
    fn bin_shape(self) -> (u32, u32, u32) {
        match self {
            Self::Histogram => (256, 1, 4),
            Self::Waveform => (DENSITY_EDGE, DENSITY_EDGE, 4),
            _ => (DENSITY_EDGE, DENSITY_EDGE, 1),
        }
    }

    fn shader_kind(self) -> u32 {
        match self {
            Self::Histogram => 0,
            Self::Waveform => 1,
            Self::Vectorscope => 2,
            Self::CieXy => 3,
            Self::CieUv => 4,
        }
    }
}

#[derive(Default)]
pub(super) struct DisplayScopePipelines {
    shader: OnceLock<wgpu::ShaderModule>,
    histogram: OnceLock<wgpu::ComputePipeline>,
    density: OnceLock<wgpu::ComputePipeline>,
}

impl DisplayScopePipelines {
    pub(super) fn for_kind(&self, kind: DisplayScopeKind) -> &OnceLock<wgpu::ComputePipeline> {
        if kind == DisplayScopeKind::Histogram {
            &self.histogram
        } else {
            &self.density
        }
    }

    pub(super) fn get(
        &self,
        device: &wgpu::Device,
        kind: DisplayScopeKind,
    ) -> &wgpu::ComputePipeline {
        self.for_kind(kind).get_or_init(|| {
            let shader = self.shader.get_or_init(|| {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Display scope shader"),
                    source: wgpu::ShaderSource::Wgsl(
                        include_str!("../../shaders/display_scopes.wgsl").into(),
                    ),
                })
            });
            let entry = if kind == DisplayScopeKind::Histogram {
                "histogram"
            } else {
                "density"
            };
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Display scope reduction"),
                layout: None,
                module: shader,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[
                        ("density_edge", DENSITY_EDGE.into()),
                        ("sample_edge", SAMPLE_EDGE.into()),
                    ],
                    ..Default::default()
                },
                cache: None,
            })
        })
    }
}

pub(super) struct DisplayScopeReducer {
    counts: wgpu::Buffer,
    mode: Option<wgpu::Buffer>,
}

impl DisplayScopeReducer {
    fn new(device: &wgpu::Device, kind: DisplayScopeKind) -> Self {
        let (w, h, planes) = kind.bin_shape();
        let counts = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Display scope bins"),
            size: u64::from(w * h * planes) * 4,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mode = (kind != DisplayScopeKind::Histogram).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Display density mode"),
                contents: &kind.shader_kind().to_le_bytes(),
                usage: wgpu::BufferUsages::UNIFORM,
            })
        });
        Self { counts, mode }
    }

    fn enqueue(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &wgpu::ComputePipeline,
        display: &wgpu::TextureView,
        scope: DisplayScope,
    ) -> PendingScope<DisplayScope> {
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(display),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: self.counts.as_entire_binding(),
            },
        ];
        if let Some(mode) = &self.mode {
            entries.push(wgpu::BindGroupEntry {
                binding: 2,
                resource: mode.as_entire_binding(),
            });
        }
        let bins = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Display scope input"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Display scope readback"),
            size: self.counts.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&self.counts, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Reduce display scope bins"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bins, &[]);
            let tile = if scope.kind == DisplayScopeKind::Histogram {
                64
            } else {
                8
            };
            pass.dispatch_workgroups(
                scope.sample_width.div_ceil(tile),
                scope.sample_height.div_ceil(tile),
                1,
            );
        }
        encoder.copy_buffer_to_buffer(&self.counts, 0, &staging, 0, self.counts.size());
        let submission = queue.submit([encoder.finish()]);
        PendingScope::new(device, staging, submission, scope, |scope, bytes| {
            scope.counts = bytemuck::cast_slice(bytes).to_vec();
        })
    }
}

impl ImageProcessingGraph {
    pub(in crate::renderer) fn enqueue_display_scope(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
        kind: DisplayScopeKind,
    ) -> PendingScope<DisplayScope> {
        let source_width = self.output_width();
        let source_height = self.output_height();
        let (bin_width, bin_height, _) = kind.bin_shape();
        let (sample_width, sample_height) = if kind == DisplayScopeKind::Histogram {
            (source_width, source_height)
        } else {
            (
                source_width.min(SAMPLE_EDGE),
                source_height.min(SAMPLE_EDGE),
            )
        };
        let scope = DisplayScope {
            source_path: path.to_owned(),
            process_version: self.process_version,
            recipe: self.recipe.clone(),
            source_kind: self.development_stage.development_source().source_kind(),
            source_width,
            source_height,
            kind,
            bin_width,
            bin_height,
            sample_width,
            sample_height,
            counts: Vec::new(),
        };
        self.display_scopes
            .entry(kind)
            .or_insert_with(|| DisplayScopeReducer::new(device, kind))
            .enqueue(
                device,
                queue,
                self.display_scope_pipelines.get(device, kind),
                self.output_texture.view(),
                scope,
            )
    }
}
