use super::ImageProcessingGraph;
use crate::core::editing::WhiteBalance;
use crate::core::image::source::RasterEncoding;
use anyhow::{bail, ensure, Result};
use std::sync::mpsc;

const RADIUS: u32 = 2;

#[derive(Copy, Clone)]
enum SampleSpace<'a> {
    Raster(RasterEncoding),
    Raw(&'a [[f32; 4]], [f32; 4]),
}

/// One extra photosite around the 5×5 sampling patch covers each Bayer color.
struct Patch {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

impl Patch {
    fn around(x: u32, y: u32, width: u32, height: u32) -> Self {
        let left = x.saturating_sub(RADIUS + 1);
        let top = y.saturating_sub(RADIUS + 1);
        Self {
            left,
            top,
            width: (x + RADIUS + 2).min(width) - left,
            height: (y + RADIUS + 2).min(height) - top,
        }
    }

    fn index(&self, x: u32, y: u32) -> usize {
        ((y - self.top) * self.width + x - self.left) as usize
    }

    fn read(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> Result<Vec<[f32; 4]>> {
        // Read a compact sensor or a four-channel color patch.
        let pixel_bytes = match texture.format() {
            wgpu::TextureFormat::R32Float => 4,
            wgpu::TextureFormat::Rgba32Float => 16,
            other => bail!("Unexpected white balance sample format {other:?}"),
        };
        let stride = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("White balance sample"),
            size: u64::from(self.height * stride),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: self.left,
                    y: self.top,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let (sender, receiver) = mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        if let Err(error) = device.poll(wgpu::PollType::Wait) {
            bail!("Could not read the white-balance sample: {error}");
        }
        match receiver.recv() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => bail!("Could not map the white-balance sample: {error}"),
            Err(error) => bail!("Lost the white-balance sample: {error}"),
        }
        let bytes = buffer.slice(..).get_mapped_range();
        let mut pixels = Vec::with_capacity((self.width * self.height) as usize);
        for row in bytes.chunks_exact(stride as usize) {
            for pixel in row[..self.width as usize * pixel_bytes].chunks_exact(pixel_bytes) {
                pixels.push(if pixel_bytes == 4 {
                    [bytemuck::pod_read_unaligned(pixel), 0.0, 0.0, 1.0]
                } else {
                    bytemuck::pod_read_unaligned(pixel)
                });
            }
        }
        drop(bytes);
        buffer.unmap();
        Ok(pixels)
    }

    fn clipped_bayer_neighbor(
        &self,
        x: u32,
        y: u32,
        source: &[[f32; 4]],
        levels: [f32; 4],
    ) -> bool {
        for sy in y.saturating_sub(1).max(self.top)..=(y + 1).min(self.top + self.height - 1) {
            for sx in x.saturating_sub(1).max(self.left)..=(x + 1).min(self.left + self.width - 1) {
                let slot = ((sy % 2) * 2 + sx % 2) as usize;
                if source[self.index(sx, sy)][0] >= levels[slot] {
                    return true;
                }
            }
        }
        false
    }

    fn neutral_sample(
        &self,
        x: u32,
        y: u32,
        source: &[[f32; 4]],
        space: SampleSpace,
    ) -> Result<[f32; 3]> {
        let mut channels = [Vec::new(), Vec::new(), Vec::new()];
        let mut total = 0;
        for sy in
            y.saturating_sub(RADIUS).max(self.top)..=(y + RADIUS).min(self.top + self.height - 1)
        {
            for sx in x.saturating_sub(RADIUS).max(self.left)
                ..=(x + RADIUS).min(self.left + self.width - 1)
            {
                total += 1;
                let i = self.index(sx, sy);
                let (rgb, usable) = match space {
                    SampleSpace::Raw(camera, levels) => (
                        [camera[i][0], camera[i][1], camera[i][2]],
                        !self.clipped_bayer_neighbor(sx, sy, source, levels),
                    ),
                    SampleSpace::Raster(encoding) => {
                        let [r, g, b, alpha] = source[i];
                        let rgb = encoding.to_linear_srgb([r, g, b]);
                        // 0.999 in encoded sRGB.
                        (rgb, alpha >= 1.0 && rgb.iter().all(|v| *v < 0.997_726_6))
                    }
                };
                if !usable
                    || !rgb.iter().all(|v| v.is_finite() && *v > 0.0)
                    || rgb.into_iter().fold(0.0, f32::max) < 0.004
                {
                    if sx == x && sy == y {
                        bail!("Choose an opaque, unclipped midtone for white balance.");
                    }
                    continue;
                }
                for (channel, value) in channels.iter_mut().zip(rgb) {
                    channel.push(value);
                }
            }
        }
        ensure!(
            channels[0].len() * 2 >= total,
            "Too few usable pixels around this point. Choose a larger neutral area."
        );
        Ok(channels.map(|mut values| {
            values.sort_unstable_by(f32::total_cmp);
            (values[(values.len() - 1) / 2] + values[values.len() / 2]) * 0.5
        }))
    }
}

impl ImageProcessingGraph {
    pub(in crate::renderer) fn pick_white_balance(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        x: u32,
        y: u32,
    ) -> Result<WhiteBalance> {
        let (w, h) = (self.source_texture.width(), self.source_texture.height());
        ensure!(x < w && y < h, "Choose a point inside the photo.");
        let patch = Patch::around(x, y, w, h);
        let source = match patch.read(device, queue, self.source_texture.texture()) {
            Ok(pixels) => pixels,
            Err(error) => return Err(error),
        };
        let camera;
        let space = match (
            self.development_stage.camera_rgb(),
            self.development_parameters_buffer.raw_pick_clip_levels(),
            self.development_parameters_buffer.raster_encoding(),
        ) {
            (Some(texture), Some(levels), None) => {
                camera = match patch.read(device, queue, texture) {
                    Ok(pixels) => pixels,
                    Err(error) => return Err(error),
                };
                SampleSpace::Raw(&camera, levels)
            }
            (None, None, Some(encoding)) => SampleSpace::Raster(encoding),
            _ => bail!("The full RAW source is not ready for sampling."),
        };
        match patch.neutral_sample(x, y, &source, space) {
            Ok(rgb) => self.solve_white_balance_sample(rgb),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_unclipped_neighborhood_uses_linear_source_and_rejects_invalid_center() {
        let patch = Patch::around(3, 3, 7, 7);
        let srgb = SampleSpace::Raster(RasterEncoding::Srgb);
        let mut source = vec![[0.6, 0.45, 0.32, 1.0]; 49];
        source[16] = [0.99, 0.34, 0.81, 1.0]; // One off-color outlier.
        assert_eq!(
            patch.neutral_sample(3, 3, &source, srgb).unwrap(),
            RasterEncoding::Srgb.to_linear_srgb([0.6, 0.45, 0.32])
        );
        for value in [
            [1.0, 0.4, 0.4, 1.0],
            [0.4, 0.4, 0.4, 0.2],
            [0.01, 0.01, 0.01, 1.0],
        ] {
            source[24] = value;
            assert!(patch.neutral_sample(3, 3, &source, srgb).is_err());
        }
        let camera = vec![[0.4, 0.3, 0.2, 0.0]; 49];
        let mut mosaic = vec![[0.2, 0.0, 0.0, 1.0]; 49];
        assert_eq!(
            patch
                .neutral_sample(3, 3, &mosaic, SampleSpace::Raw(&camera, [0.9; 4]))
                .unwrap(),
            [0.4, 0.3, 0.2]
        );
        mosaic[25][0] = 0.84; // Adjacent CFA slot 2 saturates earlier.
        assert!(patch
            .neutral_sample(
                3,
                3,
                &mosaic,
                SampleSpace::Raw(&camera, [0.9, 0.9, 0.83, 0.9])
            )
            .is_err());
    }
}
