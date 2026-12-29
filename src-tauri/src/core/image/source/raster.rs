use std::io::{BufRead, Seek};

use anyhow::{Context, Result};
use image::{DynamicImage, ImageDecoder, ImageReader, Rgba32FImage, RgbaImage};
use rayon::prelude::*;

use super::icc;
use crate::core::image::orientation::Orientation;
use crate::core::image::preview_gamut::{display_srgb, working_to_linear_srgb};
use crate::core::image::ImageDimensions;

/// An untagged raster retains its native sample depth and uses the sRGB fallback.
/// A profiled raster has already been transformed to unbounded linear Rec.2020.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RasterEncoding {
    Srgb,
    EmbeddedSrgb,
    ProfileFallback,
    LinearRec2020,
}

impl RasterEncoding {
    /// Auto and the neutral picker both solve illuminants in linear sRGB.
    pub(crate) fn to_linear_srgb(self, rgb: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Srgb | Self::EmbeddedSrgb | Self::ProfileFallback => rgb.map(|value| {
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            }),
            Self::LinearRec2020 => working_to_linear_srgb(rgb),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RasterSource {
    pixels: DynamicImage,
    encoding: RasterEncoding,
}

impl RasterSource {
    pub(super) fn decode<R: BufRead + Seek>(
        reader: ImageReader<R>,
        orientation: Option<Orientation>,
    ) -> Result<Self> {
        let (mut pixels, icc) = match read_pixels(reader) {
            Ok(decoded) => decoded,
            Err(error) => return Err(error),
        };
        if let Err(error) = ImageDimensions::new(pixels.width(), pixels.height()) {
            return Err(error);
        }
        // Rotate the original bit depth first. In particular, an 8-bit tagged
        // portrait doesn't need a second full-size RGBA32F image for orientation.
        if let Some(orientation) = orientation {
            pixels.apply_orientation(orientation.for_image());
        }
        let conversion = match icc {
            Ok(Some(bytes)) => icc::convert(&pixels, &bytes),
            Ok(None) => {
                return Ok(Self {
                    pixels,
                    encoding: RasterEncoding::Srgb,
                })
            }
            Err(error) => Err(error),
        };
        let (pixels, encoding) = match conversion {
            Ok(Some(working)) => (
                DynamicImage::ImageRgba32F(working),
                RasterEncoding::LinearRec2020,
            ),
            Ok(None) => (pixels, RasterEncoding::EmbeddedSrgb),
            Err(error) => {
                log::warn!(
                    "Using decoded raster samples as sRGB after ICC import failure: {error:#}"
                );
                (pixels, RasterEncoding::ProfileFallback)
            }
        };
        Ok(Self { pixels, encoding })
    }

    pub(crate) fn into_texels(self) -> (Rgba32FImage, RasterEncoding) {
        (self.pixels.into_rgba32f(), self.encoding)
    }
}

/// Primary-image RGB for a bounded sRGB derivative, still in stored orientation.
pub(in crate::core::image) fn decode_raster_preview<R: BufRead + Seek>(
    reader: ImageReader<R>,
) -> Result<RgbaImage> {
    let raster = match RasterSource::decode(reader, None) {
        Ok(raster) => raster,
        Err(error) => return Err(error),
    };
    if raster.encoding != RasterEncoding::LinearRec2020 {
        return Ok(raster.pixels.into_rgba8());
    }
    let pixels = raster.pixels.into_rgba32f();
    let (width, height) = pixels.dimensions();
    let mut output = RgbaImage::new(width, height);
    output
        .as_flat_samples_mut()
        .samples
        .par_chunks_exact_mut(4)
        .zip(pixels.as_raw().par_chunks_exact(4))
        .for_each(|(dst, src)| {
            let rgb = display_srgb([src[0], src[1], src[2]]);
            for c in 0..3 {
                let encoded = if rgb[c] <= 0.0031308 {
                    12.92 * rgb[c]
                } else {
                    1.055 * rgb[c].powf(1.0 / 2.4) - 0.055
                };
                dst[c] = (encoded * 255.0).round() as u8;
            }
            dst[3] = (src[3] * 255.0).round() as u8;
        });
    Ok(output)
}

type EmbeddedIcc = Result<Option<Vec<u8>>>;

fn read_pixels<R: BufRead + Seek>(reader: ImageReader<R>) -> Result<(DynamicImage, EmbeddedIcc)> {
    if reader.format() == Some(image::ImageFormat::Tiff) {
        // ImageReader sets the TIFF decoding buffer to the pixel byte count.
        // The pinned TIFF decoder also charges each ICC byte as an IFD Value
        // against that limit, losing valid profiles on small images. Read the
        // tag once from the same decoder before applying image allocation limits.
        let mut decoder = match image::codecs::tiff::TiffDecoder::new(reader.into_inner())
            .context("Could not open TIFF decoder")
        {
            Ok(decoder) => decoder,
            Err(error) => return Err(error),
        };
        let icc = decoder
            .icc_profile()
            .context("Could not read embedded TIFF ICC profile");
        if let Err(error) = decoder
            .set_limits(image::Limits::default())
            .context("TIFF exceeds decoding limits")
        {
            return Err(error);
        }
        return DynamicImage::from_decoder(decoder)
            .map(|pixels| (pixels, icc))
            .context("Could not decode TIFF pixels");
    }
    let mut decoder = match reader
        .into_decoder()
        .context("Could not open raster decoder")
    {
        Ok(decoder) => decoder,
        Err(error) => return Err(error),
    };
    let icc = decoder
        .icc_profile()
        .context("Could not read embedded ICC profile");
    DynamicImage::from_decoder(decoder)
        .map(|pixels| (pixels, icc))
        .context("Could not decode raster pixels")
}
