use anyhow::{Context, Result};

/// Shared GPU objects for offscreen development and both window hosts.
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl GpuContext {
    /// Initializes the shared wgpu instance, adapter, device, and queue.
    pub fn new() -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());

        let adapter = match pollster::block_on(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
        )
        .context("failed to request GPU adapter")
        {
            Ok(adapter) => adapter,
            Err(error) => return Err(error),
        };

        let (device, queue) =
            match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .context("failed to request GPU device")
            {
                Ok(device_and_queue) => device_and_queue,
                Err(error) => return Err(error),
            };

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }
}
