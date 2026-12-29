use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use image::codecs::{jpeg::JpegEncoder, png::PngEncoder};
use image::{ExtendedColorType, ImageEncoder, Rgb, RgbImage};
use moxcms::ColorProfile;
use tokio::sync::Semaphore;

use super::{decode_derived_image, decode_derived_image_buffer, EmbeddedPreviewPolicy};
use crate::core::cache::generator::{
    generate_preview, generate_thumbnail, generate_thumbnail_prefetch,
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Result<Self> {
        let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path =
            std::env::temp_dir().join(format!("extents-proxy-{}-{time}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn tagged_raster_cache_uses_the_oriented_primary_in_foreground_and_prefetch() -> Result<()> {
    let fixture = Fixture::new()?;
    let source = fixture.0.join("tagged.jpg");
    let mut embedded = Vec::new();
    JpegEncoder::new(&mut embedded).encode_image(&RgbImage::from_pixel(8, 8, Rgb([0, 0, 255])))?;
    // Little-endian EXIF with primary orientation 6 and an untagged JPEG in IFD1.
    let mut exif = vec![
        b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 26, 0, 0, 0, 2,
        0, 1, 2, 4, 0, 1, 0, 0, 0, 56, 0, 0, 0, 2, 2, 4, 0, 1, 0, 0, 0,
    ];
    exif.extend_from_slice(&(embedded.len() as u32).to_le_bytes());
    exif.extend_from_slice(&[0; 4]);
    exif.extend_from_slice(&embedded);
    let mut encoder = JpegEncoder::new_with_quality(File::create(&source)?, 98);
    encoder.set_exif_metadata(exif)?;
    encoder.set_icc_profile(ColorProfile::new_display_p3().encode()?)?;
    encoder.encode_image(&RgbImage::from_pixel(420, 72, Rgb([200, 120, 55])))?;
    drop(encoder);

    let path = source.to_str().unwrap();
    let original = decode_derived_image(path, EmbeddedPreviewPolicy::Any)?;
    assert_eq!(original.dimensions(), (72, 420));
    let buffered =
        decode_derived_image_buffer(path, &fs::read(&source)?, EmbeddedPreviewPolicy::Any)?;
    assert_eq!(original, buffered);

    let thumbnail = fixture.0.join("thumbnail.jpg");
    let prefetched = fixture.0.join("prefetched.jpg");
    let preview = fixture.0.join("preview.jpg");
    generate_thumbnail(path, &thumbnail)?;
    generate_thumbnail_prefetch(path, &prefetched, Arc::new(Semaphore::new(0)))?;
    generate_preview(path, &preview)?;
    assert_eq!(fs::read(&thumbnail)?, fs::read(&prefetched)?);
    for (cached, dimensions) in [(thumbnail, (51, 300)), (preview, (72, 420))] {
        let pixels = image::open(cached)?.into_rgb8();
        assert_eq!(pixels.dimensions(), dimensions);
        let center = pixels.get_pixel(dimensions.0 / 2, dimensions.1 / 2).0;
        // Relative-colorimetric Display P3 -> sRGB. JPEG encoding permits small shifts.
        for (actual, expected) in center.into_iter().zip([213, 115, 34]) {
            assert!(
                actual.abs_diff(expected) <= 4,
                "unexpected sRGB proxy {center:?}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn tagged_proxy_matches_neutral_gpu_view_at_the_srgb_boundary() -> Result<()> {
    use crate::core::editing::EditRecipe;
    use crate::renderer::offscreen::OffscreenImage;
    use crate::renderer::output::RenderSettings;

    let fixture = Fixture::new()?;
    let source = fixture.0.join("p3.png");
    let mut encoder = PngEncoder::new(File::create(&source)?);
    encoder.set_icc_profile(ColorProfile::new_display_p3().encode()?)?;
    let swatches = [
        [255, 0, 0, 255],
        [0, 255, 0, 210],
        [0, 0, 255, 180],
        [64, 55, 250, 170],
        [255, 230, 0, 160],
        [200, 120, 55, 128],
        [81, 81, 81, 85],
        [0, 0, 0, 0],
    ];
    encoder.write_image(
        &swatches.concat(),
        swatches.len() as u32,
        1,
        ExtendedColorType::Rgba8,
    )?;
    let preview = decode_derived_image(source.to_str().unwrap(), EmbeddedPreviewPolicy::Any)?;
    let view = OffscreenImage::open(&source)?
        .render(&EditRecipe::default(), &RenderSettings::default())?
        .pixels;
    for (i, (proxy, full)) in preview.pixels().zip(view.pixels()).enumerate() {
        for c in 0..4 {
            assert!(
                proxy[c].abs_diff(full[c]) <= 1,
                "swatch {i}: proxy {proxy:?}, GPU {full:?}"
            );
        }
    }
    Ok(())
}
