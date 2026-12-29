use super::*;
use crate::renderer::context::GpuContext;

#[test]
fn bands_fit_both_the_buffer_and_the_remaining_image() -> Result<()> {
    // An 8192 × 5464 photo needs 358,088,704 bytes at eight bytes per pixel.
    assert_eq!(rows_per_band(8192 * 8, 5464, 256 << 20)?, 4096);
    assert_eq!(rows_per_band(256, 3, 1024)?, 3);
    assert!(rows_per_band(512, 1, 511).is_err());
    assert!(rows_per_band(0, 1, 512).is_err());
    Ok(())
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn cropped_last_band_preserves_row_order_and_skips_padding() -> Result<()> {
    let gpu = GpuContext::new()?;
    let (device, queue) = (&gpu.device, &gpu.queue);
    let size = wgpu::Extent3d {
        width: 3,
        height: 5,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Banded Readback Fixture"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut input = Vec::new();
    let mut expected = Vec::new();
    for y in 0..size.height {
        for x in 0..size.width {
            let red = y as f32 / 4.0;
            let green = x as f32 / 2.0;
            for value in [red, green, 1.0, 0.5] {
                input.extend_from_slice(&f16::from_f32(value).to_bits().to_le_bytes());
            }
            expected.extend_from_slice(&[
                linear_srgb_to_u8(red),
                linear_srgb_to_u8(green),
                255,
                128,
            ]);
        }
    }
    queue.write_texture(
        texture.as_image_copy(),
        &input,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 8),
            rows_per_image: None,
        },
        size,
    );
    let two_rows = u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * 2;
    let result = read_bands(device, queue, &texture, 3, 5, two_rows)?;
    assert_eq!(result, expected);
    assert_eq!(
        result,
        read_display_texture_as_rgba8(device, queue, &texture, 3, 5)?
    );
    Ok(())
}
