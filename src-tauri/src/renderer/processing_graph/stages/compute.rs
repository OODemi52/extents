const WORKGROUP_SIZE: u32 = 16;

/// Debug labels used by one image compute stage.
#[derive(Clone, Copy)]
pub(in crate::renderer::processing_graph::stages) struct ImageComputeStageLabels {
    pub(in crate::renderer::processing_graph::stages) bind_group_layout: &'static str,
    pub(in crate::renderer::processing_graph::stages) pipeline_layout: &'static str,
    pub(in crate::renderer::processing_graph::stages) shader: &'static str,
    pub(in crate::renderer::processing_graph::stages) pipeline: &'static str,
    pub(in crate::renderer::processing_graph::stages) bind_group: &'static str,
    pub(in crate::renderer::processing_graph::stages) encoder: &'static str,
    pub(in crate::renderer::processing_graph::stages) pass: &'static str,
}

/// Compiled code and layout only. A cached pipeline must not retain any
/// bindings to a previously selected photo or its full-size intermediates.
#[derive(Clone)]
pub(in crate::renderer::processing_graph::stages) struct ImageComputePipeline {
    pipeline: wgpu::ComputePipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    labels: ImageComputeStageLabels,
}

impl ImageComputePipeline {
    pub(in crate::renderer::processing_graph::stages) fn new(
        device: &wgpu::Device,
        labels: ImageComputeStageLabels,
        shader_source: &'static str,
        storage_format: wgpu::TextureFormat,
        has_auxiliary: bool,
        entry_point: &'static str,
    ) -> Self {
        let bind_group_layout = create_bind_group_layout(
            device,
            labels.bind_group_layout,
            storage_format,
            has_auxiliary,
        );
        let pipeline = create_pipeline(
            device,
            &bind_group_layout,
            labels,
            shader_source,
            entry_point,
        );
        Self {
            pipeline,
            bind_group_layout,
            labels,
        }
    }

    pub(in crate::renderer::processing_graph::stages) fn bind(
        &self,
        device: &wgpu::Device,
        source_view: &wgpu::TextureView,
        output_view: &wgpu::TextureView,
        parameters_binding: wgpu::BindingResource<'_>,
        auxiliary_view: Option<&wgpu::TextureView>,
    ) -> ImageComputeStage {
        let bind_group = create_bind_group(
            device,
            &self.bind_group_layout,
            self.labels.bind_group,
            source_view,
            output_view,
            parameters_binding,
            auxiliary_view,
        );
        ImageComputeStage {
            code: self.clone(),
            bind_group,
        }
    }
}

pub(in crate::renderer::processing_graph::stages) struct ImageComputeStage {
    code: ImageComputePipeline,
    bind_group: wgpu::BindGroup,
}

impl ImageComputeStage {
    /// Creates a compute stage from shader source and initial graph bindings.
    pub(in crate::renderer::processing_graph::stages) fn new(
        device: &wgpu::Device,
        labels: ImageComputeStageLabels,
        shader_source: &'static str,
        source_view: &wgpu::TextureView,
        output_view: &wgpu::TextureView,
        parameters_binding: wgpu::BindingResource<'_>,
        storage_format: wgpu::TextureFormat,
        auxiliary_view: Option<&wgpu::TextureView>,
        entry_point: &'static str,
    ) -> Self {
        ImageComputePipeline::new(
            device,
            labels,
            shader_source,
            storage_format,
            auxiliary_view.is_some(),
            entry_point,
        )
        .bind(
            device,
            source_view,
            output_view,
            parameters_binding,
            auxiliary_view,
        )
    }

    /// Rebinds graph resources after textures are replaced or resized.
    pub(in crate::renderer::processing_graph::stages) fn rebind(
        &mut self,
        device: &wgpu::Device,
        source_view: &wgpu::TextureView,
        output_view: &wgpu::TextureView,
        parameters_binding: wgpu::BindingResource<'_>,
        auxiliary_view: Option<&wgpu::TextureView>,
    ) {
        self.bind_group = create_bind_group(
            device,
            &self.code.bind_group_layout,
            self.code.labels.bind_group,
            source_view,
            output_view,
            parameters_binding,
            auxiliary_view,
        );
    }

    /// Dispatches this compute stage over the provided output dimensions.
    pub(in crate::renderer::processing_graph::stages) fn run(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
    ) {
        let workgroup_count_x = width.div_ceil(WORKGROUP_SIZE);
        let workgroup_count_y = height.div_ceil(WORKGROUP_SIZE);

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some(self.code.labels.encoder),
        });

        {
            let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(self.code.labels.pass),
                timestamp_writes: None,
            });

            compute_pass.set_pipeline(&self.code.pipeline);
            compute_pass.set_bind_group(0, &self.bind_group, &[]);
            compute_pass.dispatch_workgroups(workgroup_count_x, workgroup_count_y, 1);
        }

        queue.submit(std::iter::once(encoder.finish()));
    }
}

fn create_bind_group_layout(
    device: &wgpu::Device,
    label: &'static str,
    output_format: wgpu::TextureFormat,
    has_auxiliary: bool,
) -> wgpu::BindGroupLayout {
    let mut entries = vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                multisampled: false,
                view_dimension: wgpu::TextureViewDimension::D2,
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: output_format,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
    ];
    if has_auxiliary {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                multisampled: false,
                view_dimension: wgpu::TextureViewDimension::D2,
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
            },
            count: None,
        });
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &entries,
    })
}

fn create_pipeline(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
    labels: ImageComputeStageLabels,
    shader_source: &'static str,
    entry_point: &'static str,
) -> wgpu::ComputePipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(labels.pipeline_layout),
        bind_group_layouts: &[bind_group_layout],
        push_constant_ranges: &[],
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(labels.shader),
        source: wgpu::ShaderSource::Wgsl(shader_source.into()),
    });

    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(labels.pipeline),
        layout: Some(&pipeline_layout),
        module: &shader,
        entry_point: Some(entry_point),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

fn create_bind_group(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
    label: &'static str,
    source_view: &wgpu::TextureView,
    output_view: &wgpu::TextureView,
    parameters_binding: wgpu::BindingResource<'_>,
    auxiliary_view: Option<&wgpu::TextureView>,
) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(source_view),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::TextureView(output_view),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: parameters_binding,
        },
    ];
    if let Some(view) = auxiliary_view {
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::TextureView(view),
        });
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: bind_group_layout,
        entries: &entries,
    })
}
