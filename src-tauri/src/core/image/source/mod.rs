mod decode;
mod icc;
mod raster;
#[cfg(test)]
mod raster_tests;
mod raw;

pub use decode::decode_source_from_path;
pub(in crate::core::image) use raster::decode_raster_preview;
pub(crate) use raster::RasterEncoding;
pub use raster::RasterSource;
pub use raw::{RawCfaPattern, RawColorMatrixAnchor, RawLevels, RawRect, RawSamples, RawSource};

/// Decoded source-domain image data before GPU upload or development.
///
/// Raster and RAW inputs stay distinct here because they carry different source
/// samples, metadata, and development requirements.
#[derive(Debug, Clone)]
pub enum ImageSource {
    Raster(RasterSource),
    Raw(RawSource),
}
