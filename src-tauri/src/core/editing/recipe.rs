use super::WhiteBalance;
use anyhow::{ensure, Result};

/// User-editable processing parameters applied to a canonical pipeline image.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EditRecipe {
    pub exposure_ev: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    /// Relative warmth from the as-shot RAW or encoded raster white balance.
    pub temperature: f32,
    /// Relative green–magenta shift from the same source white balance.
    pub tint: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub white_balance: Option<WhiteBalance>,
    pub saturation: f32,
    pub vibrance: f32,
}

impl EditRecipe {
    /// Checks that these parameters can be applied by the processing graph.
    pub fn validate(&self) -> Result<()> {
        let multiplier = self.exposure_ev.exp2();
        ensure!(
            self.exposure_ev.is_finite() && multiplier.is_finite() && multiplier > 0.0,
            "exposure must produce a finite, positive multiplier"
        );
        for (name, value) in [
            ("contrast", self.contrast),
            ("highlights", self.highlights),
            ("shadows", self.shadows),
            ("whites", self.whites),
            ("blacks", self.blacks),
            ("temperature", self.temperature),
            ("tint", self.tint),
            ("saturation", self.saturation),
            ("vibrance", self.vibrance),
        ] {
            ensure!(
                value.is_finite() && (-100.0..=100.0).contains(&value),
                "{name} must be between -100 and 100"
            );
        }
        if let Some(white_balance) = self.white_balance {
            return white_balance.validate();
        }
        Ok(())
    }

    pub fn needs_tonal_guidance(&self) -> bool {
        self.highlights != 0.0 || self.shadows != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_adjustments_default_to_neutral() {
        for (json, expected) in [
            ("{}", EditRecipe::default()),
            (
                r#"{"contrast":25}"#,
                EditRecipe {
                    contrast: 25.0,
                    ..Default::default()
                },
            ),
            (
                r#"{"exposure_ev":1,"contrast":2,"highlights":3,"shadows":4,"whites":5,"blacks":6}"#,
                EditRecipe {
                    exposure_ev: 1.0,
                    contrast: 2.0,
                    highlights: 3.0,
                    shadows: 4.0,
                    whites: 5.0,
                    blacks: 6.0,
                    ..Default::default()
                },
            ),
        ] {
            let recipe: EditRecipe = serde_json::from_str(json).expect("valid recipe JSON");
            assert_eq!(recipe, expected);
            assert!(recipe.validate().is_ok());
        }
        assert!(serde_json::from_str::<EditRecipe>(r#"{"exposure_ev":null}"#).is_err());
        assert!(serde_json::from_str::<EditRecipe>(r#"{"exposur_ev":1}"#).is_err());
    }

    #[test]
    fn legacy_recipes_keep_neutral_tones_and_extended_exposure() -> Result<()> {
        let recipe: EditRecipe = serde_json::from_str(r#"{"exposure_ev":-10}"#)?;
        assert_eq!(
            recipe,
            EditRecipe {
                exposure_ev: -10.0,
                ..Default::default()
            }
        );
        recipe.validate()?;
        assert!(!recipe.needs_tonal_guidance());
        for value in [f32::NAN, f32::INFINITY, -101.0, 101.0] {
            assert!(EditRecipe {
                shadows: value,
                ..Default::default()
            }
            .validate()
            .is_err());
        }
        Ok(())
    }
}
