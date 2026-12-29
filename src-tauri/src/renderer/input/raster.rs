use anyhow::Result;

use super::{DevelopmentSource, Input, InputImage, OutputTransformSettings, SourceMetadata};
use crate::core::image::source::RasterSource;
use crate::core::image::ImageDimensions;
use crate::renderer::processing_graph::DevelopmentParameters;

/// The shared decoder used by both desktop and CLI has already oriented the
/// pixels and converted embedded ICC profiles to unbounded linear Rec.2020.
pub(super) fn build_input(raster: RasterSource) -> Result<Input> {
    let (pixels, encoding) = raster.into_texels();
    let dimensions = match ImageDimensions::new(pixels.width(), pixels.height()) {
        Ok(dimensions) => dimensions,
        Err(error) => return Err(error),
    };
    let texels = pixels.into_raw();
    let has_transparency = texels.chunks_exact(4).any(|pixel| pixel[3] < 1.0);
    Ok(Input::new(
        InputImage::new(texels, dimensions, has_transparency),
        DevelopmentSource::Raster(encoding),
        DevelopmentParameters::from_raster(encoding),
        OutputTransformSettings::direct_sdr(),
        SourceMetadata::raster(),
    ))
}
