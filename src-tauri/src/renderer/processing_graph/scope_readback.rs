use anyhow::{Context, Result};
use std::sync::mpsc;

/// Owns one submitted capture, letting both the renderer and its GPU scratch space
/// process a newer frame while this staging buffer is read.
pub(in crate::renderer) struct PendingScope<T> {
    device: wgpu::Device,
    staging: wgpu::Buffer,
    submission: wgpu::SubmissionIndex,
    scope: T,
    unpack: fn(&mut T, &[u8]),
}

impl<T> PendingScope<T> {
    pub(super) fn new(
        device: &wgpu::Device,
        staging: wgpu::Buffer,
        submission: wgpu::SubmissionIndex,
        scope: T,
        unpack: fn(&mut T, &[u8]),
    ) -> Self {
        Self {
            device: device.clone(),
            staging,
            submission,
            scope,
            unpack,
        }
    }

    pub(in crate::renderer) fn finish(mut self) -> Result<T> {
        let (send, receive) = mpsc::channel();
        let slice = self.staging.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_for(self.submission))
            .context("Could not finish GPU scope sampling")?;
        receive
            .recv()
            .context("Lost the GPU scope readback")?
            .context("Could not map GPU scope results")?;
        let mapped = slice.get_mapped_range();
        (self.unpack)(&mut self.scope, &mapped);
        drop(mapped);
        self.staging.unmap();
        Ok(self.scope)
    }
}
