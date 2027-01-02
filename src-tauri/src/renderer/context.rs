#[cfg(any(feature = "desktop", feature = "appkit"))]
use super::WindowTarget;
#[cfg(any(feature = "desktop", feature = "appkit"))]
use anyhow::anyhow;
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

/// Window-backed presentation state for the renderer surface.
///
/// This context owns only the swapchain-facing surface and its configuration.
/// General GPU work should use `GpuContext` instead.
#[cfg(any(feature = "desktop", feature = "appkit"))]
pub struct SurfaceContext {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

#[cfg(any(feature = "desktop", feature = "appkit"))]
impl SurfaceContext {
    /// Creates and configures the window surface used for presentation.
    pub fn new(window: WindowTarget, gpu: &GpuContext) -> Result<Self> {
        #[cfg(feature = "desktop")]
        let ([width, height], surface) = {
            let size = window
                .inner_size()
                .context("failed to read renderer window size")?;
            let surface = gpu
                .instance
                .create_surface(window)
                .map_err(|error| anyhow!("failed to create renderer surface: {error}"))?;
            ([size.width, size.height], surface)
        };
        #[cfg(all(feature = "appkit", not(feature = "desktop")))]
        let ([width, height], surface) = window.into_surface(&gpu.instance)?;

        let surface_capabilities = surface.get_capabilities(&gpu.adapter);

        let surface_format = surface_capabilities
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| surface_capabilities.formats.first().copied());
        let surface_format = match surface_format {
            Some(surface_format) => surface_format,
            None => return Err(anyhow!("renderer surface exposes no supported formats")),
        };

        let present_mode = match surface_capabilities.present_modes.first().copied() {
            Some(present_mode) => present_mode,
            None => {
                return Err(anyhow!(
                    "renderer surface exposes no supported present modes"
                ));
            }
        };

        let alpha_mode = match surface_capabilities.alpha_modes.first().copied() {
            Some(alpha_mode) => alpha_mode,
            None => return Err(anyhow!("renderer surface exposes no supported alpha modes")),
        };

        // Metal exposes post-multiplied alpha for a nonopaque CAMetalLayer.
        #[cfg(target_os = "macos")]
        let alpha_mode = if surface_capabilities
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PostMultiplied)
        {
            wgpu::CompositeAlphaMode::PostMultiplied
        } else {
            alpha_mode
        };

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        surface.configure(&gpu.device, &config);

        Ok(Self { surface, config })
    }

    /// Returns the texture format used by the window surface.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub(super) fn transparent(&self) -> bool {
        cfg!(target_os = "macos")
            && self.config.alpha_mode == wgpu::CompositeAlphaMode::PostMultiplied
    }

    /// Returns the current configured surface width.
    pub fn width(&self) -> u32 {
        self.config.width
    }

    /// Returns the current configured surface height.
    pub fn height(&self) -> u32 {
        self.config.height
    }

    /// Acquires the next drawable surface texture from the presentation chain.
    pub fn current_texture(&self) -> Result<wgpu::SurfaceTexture, wgpu::SurfaceError> {
        self.surface.get_current_texture()
    }

    /// Reconfigures the presentation surface after a non-zero window resize.
    pub fn resize(&mut self, gpu: &GpuContext, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;

            self.config.height = height;

            self.surface.configure(&gpu.device, &self.config);
        }
    }
}
