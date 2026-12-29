//! Output sizing and GPU readback shared by offscreen rendering and inspection.

mod capture;
mod downsample;
mod readback;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub(in crate::renderer) use capture::read_output_image;

/// A provisional default for fitted previews, not a processing-resolution limit.
pub const DEFAULT_PREVIEW_LONG_EDGE: u32 = 1600;

/// Selects the size of the returned image; source development remains full-size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "mode",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RenderSize {
    Full,
    Fit { max_long_edge: u32 },
}

/// Output settings for the current RGBA8 sRGB readback path.
/// Color-space and bit-depth choices can be added when those paths are supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenderSettings {
    pub size: RenderSize,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            size: RenderSize::Fit {
                max_long_edge: DEFAULT_PREVIEW_LONG_EDGE,
            },
        }
    }
}

impl RenderSettings {
    pub fn validate(&self) -> Result<()> {
        if let RenderSize::Fit { max_long_edge } = self.size {
            ensure!(
                max_long_edge > 0,
                "maximum long edge must be greater than zero"
            );
        }
        Ok(())
    }

    fn dimensions(&self, width: u32, height: u32) -> Result<(u32, u32)> {
        match self.validate() {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        ensure!(
            width > 0 && height > 0,
            "cannot read an empty output texture"
        );
        let RenderSize::Fit { max_long_edge } = self.size else {
            return Ok((width, height));
        };
        let long_edge = width.max(height);
        if long_edge <= max_long_edge {
            return Ok((width, height));
        }
        let scale = max_long_edge as f32 / long_edge as f32;
        Ok((
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizing_preserves_source_or_fits_without_upscaling() -> Result<()> {
        let full = RenderSettings {
            size: RenderSize::Full,
        };
        assert_eq!(
            match full.dimensions(6000, 4000) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            (6000, 4000)
        );
        let fitted = RenderSettings {
            size: RenderSize::Fit {
                max_long_edge: 1200,
            },
        };
        assert_eq!(
            match fitted.dimensions(6000, 4000) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            (1200, 800)
        );
        assert_eq!(
            match fitted.dimensions(4000, 6000) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            (800, 1200)
        );
        assert_eq!(
            match fitted.dimensions(300, 200) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            (300, 200)
        );
        assert!(fitted.dimensions(0, 200).is_err());
        assert!(RenderSettings {
            size: RenderSize::Fit { max_long_edge: 0 }
        }
        .validate()
        .is_err());
        Ok(())
    }

    #[test]
    fn settings_round_trip_and_reject_unsupported_output_options() -> Result<()> {
        for size in [
            RenderSize::Full,
            RenderSize::Fit {
                max_long_edge: 1000,
            },
        ] {
            let settings = RenderSettings { size };
            assert_eq!(
                serde_json::from_value::<RenderSettings>(serde_json::to_value(settings)?)?,
                settings
            );
        }
        assert!(serde_json::from_str::<RenderSettings>(
            r#"{"size":{"mode":"full"},"bitDepth":16}"#
        )
        .is_err());
        Ok(())
    }
}
