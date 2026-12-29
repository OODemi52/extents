use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use exif::{In, Reader, Tag};
use image::{self, ImageReader, RgbaImage};
use memmap2::MmapOptions;
use rawler::imgop::develop::RawDevelop;
use tokio::sync::Semaphore;

use crate::core::image::orientation::{
    apply_orientation, resolve_raster_file_orientation, resolve_raw_file_orientation, Orientation,
};

#[derive(Clone, Copy, Debug)]
pub enum EmbeddedPreviewPolicy {
    None,
    Any,
    MinSize(u32),
}

pub fn is_supported_raw_extension(path: &str) -> bool {
    let ext = Path::new(path).extension().and_then(|value| value.to_str());

    let Some(ext) = ext else {
        return false;
    };

    rawler::decoders::supported_extensions()
        .iter()
        .any(|supported| supported.eq_ignore_ascii_case(ext))
}

pub fn decode_full_image(path: &str) -> Result<(Vec<u8>, u32, u32)> {
    let is_raw = is_supported_raw_extension(path);

    let mut image = if is_raw {
        match decode_raw_file(path) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    } else {
        match decode_raster_file(path) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    };

    if let Some(orientation) = match resolve_image_file_orientation(path, is_raw) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    } {
        image = match apply_orientation_to_rgba(image, orientation) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
    }

    let (width, height) = image.dimensions();

    Ok((image.into_raw(), width, height))
}

pub fn decode_derived_image(
    path: &str,
    embedded_preview: EmbeddedPreviewPolicy,
) -> Result<RgbaImage> {
    if matches!(embedded_preview, EmbeddedPreviewPolicy::None) {
        let is_raw = is_supported_raw_extension(path);

        let mut image = if is_raw {
            match decode_raw_file(path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
        } else {
            match decode_raster_file(path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
        };

        if let Some(orientation) = match resolve_image_file_orientation(path, is_raw) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        } {
            image = match apply_orientation_to_rgba(image, orientation) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
        }

        return Ok(image);
    }

    let file = match File::open(path) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };
    let mmap = unsafe {
        match MmapOptions::new().map(&file) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    };

    decode_derived_image_buffer(path, &mmap, embedded_preview)
}

pub fn decode_derived_image_prefetch(
    path: &str,
    embedded_preview: EmbeddedPreviewPolicy,
    raw_fallback_limit: Option<std::sync::Arc<Semaphore>>,
) -> Result<Option<RgbaImage>> {
    if matches!(embedded_preview, EmbeddedPreviewPolicy::None) {
        let is_raw = is_supported_raw_extension(path);

        let mut image = if is_raw {
            match decode_raw_file(path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
        } else {
            match decode_raster_file(path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
        };

        if let Some(orientation) = match resolve_image_file_orientation(path, is_raw) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        } {
            image = match apply_orientation_to_rgba(image, orientation) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
        }

        return Ok(Some(image));
    }

    let file = match File::open(path) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };
    let mmap = unsafe {
        match MmapOptions::new().map(&file) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    };

    decode_derived_image_prefetch_buffer(path, &mmap, embedded_preview, raw_fallback_limit)
}

pub fn decode_derived_image_buffer(
    path: &str,
    bytes: &[u8],
    embedded_preview: EmbeddedPreviewPolicy,
) -> Result<RgbaImage> {
    let is_raw = is_supported_raw_extension(path);

    let embedded_result = match embedded_preview {
        EmbeddedPreviewPolicy::Any => decode_embedded_preview(bytes, None),
        EmbeddedPreviewPolicy::MinSize(min_size) => decode_embedded_preview(bytes, Some(min_size)),
        EmbeddedPreviewPolicy::None => None,
    };

    let mut image = if let Some(image_result) = embedded_result {
        match image_result {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    } else if is_raw {
        match decode_raw_file(path) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    } else {
        match decode_raster_buffer(bytes) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    };

    if let Some(orientation) = match resolve_image_file_orientation(path, is_raw) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    } {
        image = match apply_orientation_to_rgba(image, orientation) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
    }

    Ok(image)
}

fn decode_derived_image_prefetch_buffer(
    path: &str,
    bytes: &[u8],
    embedded_preview: EmbeddedPreviewPolicy,
    raw_fallback_limit: Option<std::sync::Arc<Semaphore>>,
) -> Result<Option<RgbaImage>> {
    let is_raw = is_supported_raw_extension(path);

    let embedded_result = match embedded_preview {
        EmbeddedPreviewPolicy::Any => decode_embedded_preview(bytes, None),
        EmbeddedPreviewPolicy::MinSize(min_size) => decode_embedded_preview(bytes, Some(min_size)),
        EmbeddedPreviewPolicy::None => None,
    };

    let image = if let Some(image_result) = embedded_result {
        Some(match image_result {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        })
    } else if is_raw {
        if let Some(semaphore) = raw_fallback_limit {
            let _permit = match semaphore.try_acquire_owned() {
                Ok(permit) => permit,
                Err(_) => return Ok(None),
            };

            Some(match decode_raw_file(path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            })
        } else {
            Some(match decode_raw_file(path) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            })
        }
    } else {
        Some(match decode_raster_buffer(bytes) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        })
    };

    if let Some(image) = image {
        let image = if let Some(orientation) = match resolve_image_file_orientation(path, is_raw) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        } {
            match apply_orientation_to_rgba(image, orientation) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            }
        } else {
            image
        };

        Ok(Some(image))
    } else {
        Ok(None)
    }
}

fn decode_raster_file(path: &str) -> Result<RgbaImage> {
    let image = match image::open(path).with_context(|| format!("Failed to decode image: {}", path))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    Ok(image.into_rgba8())
}

fn decode_raster_buffer(bytes: &[u8]) -> Result<RgbaImage> {
    let cursor = Cursor::new(bytes);
    let reader = match ImageReader::new(cursor).with_guessed_format() {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    Ok(match reader.decode() {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    }
    .to_rgba8())
}

fn resolve_image_file_orientation(path: &str, is_raw: bool) -> Result<Option<Orientation>> {
    if is_raw {
        resolve_raw_file_orientation(path)
    } else {
        resolve_raster_file_orientation(path)
    }
}

fn apply_orientation_to_rgba(image: RgbaImage, orientation: Orientation) -> Result<RgbaImage> {
    let (width, height) = image.dimensions();
    let pixels: Vec<_> = image.pixels().copied().collect();

    let (oriented_pixels, oriented_width, oriented_height) =
        match apply_orientation(pixels, width, height, orientation) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };

    Ok(RgbaImage::from_fn(
        oriented_width,
        oriented_height,
        |x, y| oriented_pixels[((y * oriented_width) + x) as usize],
    ))
}

fn decode_raw_file(path: &str) -> Result<RgbaImage> {
    let raw_image_data = match rawler::decode_file(path)
        .with_context(|| format!("Failed to decode raw image: {}", path))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    // Note for later: developer does a lot under the hood (e.g. demosaic, wb, cm, crop, and srgb gamma)
    // It does not apply a tone curve or perform any recovery
    let developer = RawDevelop::default();

    let intermediate_image_buffer = match developer
        .develop_intermediate(&raw_image_data)
        .map_err(|err| anyhow!("Raw develop failed: {err}"))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    let dynamic_image = match intermediate_image_buffer
        .to_dynamic_image()
        .ok_or_else(|| anyhow!("Raw develop produced no image for {}", path))
    {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    Ok(dynamic_image.into_rgba8())
}

fn decode_embedded_preview(bytes: &[u8], minimum_size: Option<u32>) -> Option<Result<RgbaImage>> {
    let mut cursor = Cursor::new(bytes);

    let preview_bytes = match match Reader::new().read_from_container(&mut cursor) {
        Ok(exif) => extract_jpeg_preview(&exif),
        Err(_) => None,
    } {
        Some(value) => value,
        None => return None,
    };

    let embedded_image = match image::load_from_memory(&preview_bytes) {
        Ok(embedded_image) => embedded_image.to_rgba8(),
        Err(_) => return None,
    };

    let minimum_size = minimum_size.unwrap_or(0);

    if embedded_image.width() >= minimum_size || embedded_image.height() >= minimum_size {
        Some(Ok(embedded_image))
    } else {
        None
    }
}

fn extract_jpeg_preview(exif: &exif::Exif) -> Option<Vec<u8>> {
    for image_file_directory in [In::PRIMARY, In::THUMBNAIL] {
        if let (Some(offset_field), Some(length_field)) = (
            exif.get_field(Tag::JPEGInterchangeFormat, image_file_directory),
            exif.get_field(Tag::JPEGInterchangeFormatLength, image_file_directory),
        ) {
            let offset = (match offset_field.value.get_uint(0) {
                Some(value) => value,
                None => return None,
            }) as usize;

            let length = (match length_field.value.get_uint(0) {
                Some(value) => value,
                None => return None,
            }) as usize;

            let buffer = exif.buf();

            if offset + length <= buffer.len() {
                return Some(buffer[offset..offset + length].to_vec());
            }
        }
    }

    None
}
