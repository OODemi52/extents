mod raster;
mod raw;

use anyhow::Result;

use super::processing_graph::DevelopmentParameters;
use crate::core::image::source::{decode_source_from_path, ImageSource, RasterEncoding};
use crate::core::image::ImageDimensions;

/// Renderer-ready input built from source-domain image data.
///
/// This keeps the CPU-side source upload payload together with the graph
/// development pipeline selection, development parameters, and display intent
/// needed by the live renderer.
pub(super) struct Input {
    image: InputImage,
    development_source: DevelopmentSource,
    development_parameters: DevelopmentParameters,
    output_transform: OutputTransformSettings,
    source_metadata: SourceMetadata,
}

impl Input {
    /// Builds renderer input from an upload payload and processing metadata.
    pub(in crate::renderer) fn new(
        image: InputImage,
        development_source: DevelopmentSource,
        mut development_parameters: DevelopmentParameters,
        output_transform: OutputTransformSettings,
        source_metadata: SourceMetadata,
    ) -> Self {
        development_parameters.prepare_auto(
            image.texels(),
            image.dimensions().width(),
            image.dimensions().height(),
        );
        Self {
            image,
            development_source,
            development_parameters,
            output_transform,
            source_metadata,
        }
    }

    /// Returns the CPU-side source payload to upload into graph resources.
    pub(super) fn image(&self) -> &InputImage {
        &self.image
    }

    /// Returns which development pipeline should process the uploaded source.
    pub(super) fn development_source(&self) -> DevelopmentSource {
        self.development_source
    }

    /// Returns the GPU development parameters for the uploaded source.
    pub(super) fn development_parameters(&self) -> DevelopmentParameters {
        self.development_parameters.clone()
    }

    /// Returns how this input should be transformed for display.
    pub(super) fn output_transform(&self) -> OutputTransformSettings {
        self.output_transform
    }

    /// Returns source-domain metadata associated with this renderer input.
    pub(super) fn source_metadata(&self) -> &SourceMetadata {
        &self.source_metadata
    }
}

/// CPU-side texel payload used for renderer source upload.
pub(super) struct InputImage {
    texels: Vec<f32>,
    dimensions: ImageDimensions,
    has_transparency: bool,
}

impl InputImage {
    /// Builds a renderer source-upload payload.
    pub(in crate::renderer) fn new(
        texels: Vec<f32>,
        dimensions: ImageDimensions,
        has_transparency: bool,
    ) -> Self {
        Self {
            texels,
            dimensions,
            has_transparency,
        }
    }

    /// Returns packed source texels as a read-only slice.
    pub(super) fn texels(&self) -> &[f32] {
        &self.texels
    }

    /// Returns the source image dimensions represented by this upload payload.
    pub(super) fn dimensions(&self) -> ImageDimensions {
        self.dimensions
    }

    /// Validate before allocating or mutating any texture on the active device.
    pub(super) fn check_texture_limit(&self, limit: u32) -> Result<(), String> {
        let width = self.dimensions.width();
        let height = self.dimensions.height();
        if width > limit || height > limit {
            return Err(format!("Source dimensions {width}×{height} exceed the GPU texture limit of {limit} pixels."));
        }
        Ok(())
    }

    /// Returns whether any texel in this renderer input contains transparency.
    pub(super) fn has_transparency(&self) -> bool {
        self.has_transparency
    }
}

/// Selects the graph development pipeline for renderer source input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::renderer) enum DevelopmentSource {
    Raster(RasterEncoding),
    RawBayer2x2,
}

impl DevelopmentSource {
    pub(super) fn profile_fallback(self) -> bool {
        matches!(self, Self::Raster(RasterEncoding::ProfileFallback))
    }

    pub(super) fn source_kind(self) -> &'static str {
        match self {
            Self::Raster(_) => "Raster",
            Self::RawBayer2x2 => "RAW",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Raster(RasterEncoding::Srgb) => "Raster sRGB",
            Self::Raster(RasterEncoding::EmbeddedSrgb) => "Raster sRGB (embedded ICC)",
            Self::Raster(RasterEncoding::ProfileFallback) => "Raster sRGB (embedded ICC fallback)",
            Self::Raster(RasterEncoding::LinearRec2020) => "ICC raster to linear Rec.2020",
            Self::RawBayer2x2 => "RAW Bayer 2x2",
        }
    }
}

/// Controls how graph output should be rendered for display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DisplayIntent {
    DirectSdr,
    ToneMapToSdr,
}

impl DisplayIntent {
    pub(super) fn graph_value(self) -> u32 {
        match self {
            Self::DirectSdr => 0,
            Self::ToneMapToSdr => 1,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::DirectSdr => "Direct SDR",
            Self::ToneMapToSdr => "Tone Map to SDR",
        }
    }
}

/// Output-transform settings selected for renderer input display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct OutputTransformSettings {
    display_intent: DisplayIntent,
    base_exposure_ev: f32,
}

/// Source-domain metadata retained for renderer inspection.
#[derive(Debug, Clone, Default)]
pub(in crate::renderer) struct SourceMetadata {
    raw: Option<RawSourceMetadata>,
}

impl SourceMetadata {
    /// Builds source metadata for raster input.
    pub(in crate::renderer) fn raster() -> Self {
        Self { raw: None }
    }

    /// Builds source metadata for RAW input.
    pub(in crate::renderer) fn raw(raw: RawSourceMetadata) -> Self {
        Self { raw: Some(raw) }
    }

    /// Returns RAW-specific metadata when the input came from a RAW source.
    pub(in crate::renderer) fn raw_metadata(&self) -> Option<&RawSourceMetadata> {
        self.raw.as_ref()
    }
}

/// RAW source metadata used by the Inspector.
#[derive(Debug, Clone)]
pub(in crate::renderer) struct RawSourceMetadata {
    pub(in crate::renderer) camera_make: String,
    pub(in crate::renderer) camera_model: String,
    pub(in crate::renderer) bits_per_sample: u32,
    pub(in crate::renderer) sensor_dimensions: ImageDimensions,
    pub(in crate::renderer) crop_area: SourceRect,
    pub(in crate::renderer) cfa_pattern: [u32; 4],
    pub(in crate::renderer) source_black_levels: [f32; 4],
    pub(in crate::renderer) source_white_levels: [f32; 4],
    pub(in crate::renderer) normalized_black_levels: [f32; 4],
    pub(in crate::renderer) normalized_white_levels: [f32; 4],
    pub(in crate::renderer) as_shot_white_balance: [f32; 4],
    pub(in crate::renderer) headroom_white_balance: [f32; 3],
}

/// A rectangle in source image coordinates.
#[derive(Debug, Clone, Copy)]
pub(in crate::renderer) struct SourceRect {
    pub(in crate::renderer) x: u32,
    pub(in crate::renderer) y: u32,
    pub(in crate::renderer) width: u32,
    pub(in crate::renderer) height: u32,
}

impl OutputTransformSettings {
    /// Builds output settings for display-referred SDR input.
    pub(super) fn direct_sdr() -> Self {
        Self::fixed(DisplayIntent::DirectSdr, 0.0)
    }

    #[cfg(test)]
    pub(super) fn tone_map_to_sdr(base_exposure_ev: f32) -> Self {
        Self::fixed(DisplayIntent::ToneMapToSdr, base_exposure_ev)
    }

    pub(super) fn fixed(display_intent: DisplayIntent, base_exposure_ev: f32) -> Self {
        Self {
            display_intent,
            base_exposure_ev,
        }
    }

    /// Invert the camera's headroom normalization so sensor green has a stable
    /// display exposure across illuminants. Keep placement anchored to As Shot
    /// as the photographer changes the white balance.
    pub(super) fn raw(as_shot_green: Option<f32>) -> Self {
        let base_exposure_ev = as_shot_green
            .filter(|green| green.is_normal() && *green > 0.0)
            // The working signal can reach 2^120. Reserve f32 headroom for
            // the display matrix even if camera metadata is pathological.
            .map_or(1.5, |green| (0.65 - green.log2()).min(6.0));
        Self {
            display_intent: DisplayIntent::ToneMapToSdr,
            base_exposure_ev,
        }
    }

    /// Returns the display-output routing mode.
    pub(super) fn display_intent(self) -> DisplayIntent {
        self.display_intent
    }

    /// Returns the baseline display exposure applied before tone mapping.
    pub(super) fn base_exposure_ev(self) -> f32 {
        self.base_exposure_ev
    }
}

/// Builds renderer-ready image data from a source image path.
pub(super) fn build_input_from_path(path: &str) -> Result<Input> {
    let source = match decode_source_from_path(path) {
        Ok(source) => source,
        Err(error) => return Err(error),
    };

    match source {
        ImageSource::Raster(raster) => raster::build_input(raster),
        ImageSource::Raw(raw) => raw::build_input(raw),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_texture_limit_checks_both_oriented_edges_before_upload() {
        for (width, height, allowed) in [(8192, 5464, true), (9000, 100, false), (100, 9000, false)]
        {
            let image = InputImage::new(
                Vec::new(),
                ImageDimensions::new(width, height).unwrap(),
                false,
            );
            assert_eq!(image.check_texture_limit(8192).is_ok(), allowed);
        }
    }
}
