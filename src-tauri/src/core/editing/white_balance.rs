use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// An absolute source illuminant selection.
#[derive(Debug, Copy, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "mode",
    rename_all = "snake_case",
    try_from = "WhiteBalanceFields"
)]
pub enum WhiteBalance {
    AsShot,
    Auto,
    Daylight,
    Cloudy,
    Shade,
    Tungsten,
    Fluorescent,
    Flash,
    Custom { kelvin: f32, tint: f32 },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhiteBalanceMode {
    AsShot,
    Auto,
    Daylight,
    Cloudy,
    Shade,
    Tungsten,
    Fluorescent,
    Flash,
    Custom,
}

// Read all fields so we can reject a preset like {"mode":"daylight","kelvin":3200}.
// Only custom white balance accepts Kelvin and tint.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WhiteBalanceFields {
    mode: WhiteBalanceMode,
    #[serde(default, deserialize_with = "present_number")]
    kelvin: Option<f32>,
    #[serde(default, deserialize_with = "present_number")]
    tint: Option<f32>,
}

fn present_number<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<f32>, D::Error> {
    f32::deserialize(deserializer).map(Some)
}

impl TryFrom<WhiteBalanceFields> for WhiteBalance {
    type Error = anyhow::Error;
    fn try_from(fields: WhiteBalanceFields) -> Result<Self> {
        use WhiteBalanceMode::*;
        if fields.mode == Custom {
            let (Some(kelvin), Some(tint)) = (fields.kelvin, fields.tint) else {
                return Err(anyhow::anyhow!(
                    "Custom white balance requires both kelvin and tint"
                ));
            };
            let selection = Self::Custom { kelvin, tint };
            selection.validate()?;
            return Ok(selection);
        }
        ensure!(
            fields.kelvin.is_none() && fields.tint.is_none(),
            "only Custom white balance accepts kelvin and tint"
        );
        Ok(match fields.mode {
            AsShot => Self::AsShot,
            Auto => Self::Auto,
            Daylight => Self::Daylight,
            Cloudy => Self::Cloudy,
            Shade => Self::Shade,
            Tungsten => Self::Tungsten,
            Fluorescent => Self::Fluorescent,
            Flash => Self::Flash,
            Custom => unreachable!("handled above"),
        })
    }
}

impl WhiteBalance {
    pub fn validate(self) -> Result<()> {
        if let Self::Custom { kelvin, tint } = self {
            ensure!(
                kelvin.is_finite() && (2000.0..=50000.0).contains(&kelvin),
                "white balance kelvin must be between 2000 and 50000"
            );
            ensure!(
                tint.is_finite() && (-150.0..=150.0).contains(&tint),
                "white balance tint must be between -150 and 150"
            );
        }
        Ok(())
    }

    pub fn mode(self) -> WhiteBalanceMode {
        match self {
            Self::AsShot => WhiteBalanceMode::AsShot,
            Self::Auto => WhiteBalanceMode::Auto,
            Self::Daylight => WhiteBalanceMode::Daylight,
            Self::Cloudy => WhiteBalanceMode::Cloudy,
            Self::Shade => WhiteBalanceMode::Shade,
            Self::Tungsten => WhiteBalanceMode::Tungsten,
            Self::Fluorescent => WhiteBalanceMode::Fluorescent,
            Self::Flash => WhiteBalanceMode::Flash,
            Self::Custom { .. } => WhiteBalanceMode::Custom,
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhiteBalanceInspection {
    pub mode: WhiteBalanceMode,
    pub kelvin: f32,
    pub tint: f32,
    pub as_shot_kelvin: f32,
    pub as_shot_tint: f32,
    pub camera_calibrated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absolute_recipes_keep_modes_and_bounds_explicit() {
        for name in [
            "as_shot",
            "auto",
            "daylight",
            "cloudy",
            "shade",
            "tungsten",
            "fluorescent",
            "flash",
        ] {
            let json = serde_json::json!({"mode":name});
            let choice: WhiteBalance = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(serde_json::to_value(choice).unwrap(), json);
        }
        for (kelvin, tint, valid) in [
            (1999.0, 0.0, false),
            (2000.0, -150.0, true),
            (50000.0, 150.0, true),
            (50001.0, 0.0, false),
            (6000.0, -151.0, false),
            (f32::NAN, 0.0, false),
        ] {
            assert_eq!(
                WhiteBalance::Custom { kelvin, tint }.validate().is_ok(),
                valid
            );
        }
        for json in [
            r#"{"mode":"custom","tint":4}"#,
            r#"{"mode":"custom","kelvin":4000}"#,
            r#"{"mode":"unknown"}"#,
            r#"{"mode":"auto","kelvin":3000}"#,
            r#"{"mode":"custom","kelvin":4000,"tint":4,"extra":true}"#,
        ] {
            assert!(serde_json::from_str::<WhiteBalance>(json).is_err());
        }
    }
}
