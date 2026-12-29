use std::sync::mpsc;

use anyhow::{ensure, Context, Result};
use half::f16;

// A single 45 MP RGBA16F image exceeds the default 256 MiB GPU buffer limit.
// Reuse one staging buffer and convert complete rows before requesting more.
const MAX_STAGING_BYTES: u64 = 64 * 1024 * 1024;

pub(in crate::renderer) fn read_display_texture_as_rgba8(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    read_bands(device, queue, texture, width, height, MAX_STAGING_BYTES)
}

fn rows_per_band(stride: u32, height: u32, limit: u64) -> Result<u32> {
    ensure!(stride > 0 && height > 0, "empty display texture");
    let rows = (limit / u64::from(stride)).min(u64::from(height));
    ensure!(rows > 0, "one display row exceeds the readback limit");
    Ok(rows as u32)
}

fn read_bands(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    limit: u64,
) -> Result<Vec<u8>> {
    ensure!(
        width <= texture.width() && height <= texture.height(),
        "readback exceeds display texture"
    );
    let row_bytes = width * 8;
    let stride = align_to(row_bytes, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let rows = rows_per_band(stride, height, limit.min(device.limits().max_buffer_size))?;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Image Output Readback Buffer"),
        size: u64::from(stride) * u64::from(rows),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in (0..height).step_by(rows as usize) {
        let count = rows.min(height - y);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Image Output Readback Encoder"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(count),
                },
            },
            wgpu::Extent3d {
                width,
                height: count,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..u64::from(count) * u64::from(stride));
        map_pixels(device, slice, stride, row_bytes, &mut rgba)?;
        buffer.unmap();
    }
    Ok(rgba)
}

fn map_pixels(
    device: &wgpu::Device,
    slice: wgpu::BufferSlice<'_>,
    stride: u32,
    row_bytes: u32,
    rgba: &mut Vec<u8>,
) -> Result<()> {
    let (sender, receiver) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device.poll(wgpu::PollType::Wait)?;
    receiver
        .recv()
        .context("failed to receive renderer output")?
        .context("failed to map renderer output texture")?;

    let mapped = slice.get_mapped_range();
    for row in mapped.chunks_exact(stride as usize) {
        for pixel in row[..row_bytes as usize].chunks_exact(8) {
            rgba.extend_from_slice(&[
                linear_srgb_to_u8(read_f16(pixel, 0)),
                linear_srgb_to_u8(read_f16(pixel, 2)),
                linear_srgb_to_u8(read_f16(pixel, 4)),
                alpha_to_u8(read_f16(pixel, 6)),
            ]);
        }
    }
    Ok(())
}

fn align_to(value: u32, alignment: u32) -> u32 {
    value.div_ceil(alignment) * alignment
}

fn read_f16(bytes: &[u8], offset: usize) -> f32 {
    let bits = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);

    f16::from_bits(bits).to_f32()
}

fn linear_srgb_to_u8(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        (1.055 * value.powf(1.0 / 2.4)) - 0.055
    };

    ((encoded.clamp(0.0, 1.0) * 255.0) + 0.5) as u8
}

fn alpha_to_u8(value: f32) -> u8 {
    ((value.clamp(0.0, 1.0) * 255.0) + 0.5) as u8
}

#[cfg(test)]
#[path = "readback_tests.rs"]
mod tests;
