use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use exif::{In, Reader, Tag};
use image::{self, DynamicImage, ImageReader, RgbaImage};
use memmap2::MmapOptions;
use rawler::imgop::develop::RawDevelop;
use tokio::sync::Semaphore;

use crate::core::image::orientation::{
    resolve_raster_file_orientation, resolve_raw_file_orientation,
};
use crate::core::image::source::decode_raster_preview;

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
    let image = match decode_derived_image(path, EmbeddedPreviewPolicy::None) {
        Ok(value) => value,
        Err(error) => return Err(error.into()),
    };
    let (width, height) = image.dimensions();
    Ok((image.into_raw(), width, height))
}

pub fn decode_derived_image(
    path: &str,
    embedded_preview: EmbeddedPreviewPolicy,
) -> Result<RgbaImage> {
    let is_raw = is_supported_raw_extension(path);
    if !is_raw {
        // An EXIF thumbnail may omit the raster's color profile or carry another rendering.
        let reader = match ImageReader::open(path) {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        }
        .with_guessed_format()?;
        let image = match decode_raster_preview(reader)
            .with_context(|| format!("Failed to decode raster preview: {path}"))
        {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        };
        return orient_file_image(path, false, image);
    }
    if matches!(embedded_preview, EmbeddedPreviewPolicy::None) {
        return orient_file_image(
            path,
            true,
            match decode_raw_file(path) {
                Ok(value) => value,
                Err(error) => return Err(error.into()),
            },
        );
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
    let Some(limit) = raw_fallback_limit.filter(|_| {
        is_supported_raw_extension(path) && !matches!(embedded_preview, EmbeddedPreviewPolicy::None)
    }) else {
        return decode_derived_image(path, embedded_preview).map(Some);
    };
    let file = File::open(path)?;
    let mmap = unsafe { MmapOptions::new().map(&file)? };
    if let Some(preview) = decode_embedded_preview(&mmap, embedded_preview) {
        return orient_file_image(path, true, preview).map(Some);
    }
    let Ok(_permit) = limit.try_acquire_owned() else {
        return Ok(None);
    };
    orient_file_image(
        path,
        true,
        match decode_raw_file(path) {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        },
    )
    .map(Some)
}

pub fn decode_derived_image_buffer(
    path: &str,
    bytes: &[u8],
    embedded_preview: EmbeddedPreviewPolicy,
) -> Result<RgbaImage> {
    let is_raw = is_supported_raw_extension(path);

    let image = if is_raw {
        match decode_embedded_preview(bytes, embedded_preview) {
            Some(preview) => preview,
            None => match decode_raw_file(path) {
                Ok(value) => value,
                Err(error) => return Err(error.into()),
            },
        }
    } else {
        let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        match decode_raster_preview(reader) {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        }
    };
    orient_file_image(path, is_raw, image)
}

fn orient_file_image(path: &str, is_raw: bool, image: RgbaImage) -> Result<RgbaImage> {
    let orientation = if is_raw {
        match resolve_raw_file_orientation(path) {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        }
    } else {
        match resolve_raster_file_orientation(path) {
            Ok(value) => value,
            Err(error) => return Err(error.into()),
        }
    };
    let mut image = DynamicImage::ImageRgba8(image);
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation.for_image());
    }
    Ok(image.into_rgba8())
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

fn decode_embedded_preview(bytes: &[u8], policy: EmbeddedPreviewPolicy) -> Option<RgbaImage> {
    let minimum_size = match policy {
        EmbeddedPreviewPolicy::None => return None,
        EmbeddedPreviewPolicy::Any => 0,
        EmbeddedPreviewPolicy::MinSize(size) => size,
    };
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

    if embedded_image.width() >= minimum_size || embedded_image.height() >= minimum_size {
        Some(embedded_image)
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
