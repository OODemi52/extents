use super::{DevelopmentParameters, RawBayerDevelopmentParameters};
use crate::core::editing::{EditRecipe, WhiteBalance, WhiteBalanceInspection, WhiteBalanceMode};
use crate::core::image::source::RasterEncoding;
use crate::renderer::white_balance::{
    legacy_raster_white, raster_sample_illuminant, AutoSamples, Illuminant,
};
use anyhow::{anyhow, Result};

impl RawBayerDevelopmentParameters {
    pub(super) fn pick_clip_levels(&self) -> [f32; 4] {
        std::array::from_fn(|i| {
            self.black_levels[i] + 0.965 * (self.clipping_levels[i] - self.black_levels[i])
        })
    }

    fn auto_sample(
        &self,
        texels: &[f32],
        [width, height]: [usize; 2],
        [x, y]: [usize; 2],
        clip: [f32; 4],
    ) -> Option<[f32; 3]> {
        let (x, y) = (x & !1, y & !1);
        if x + 1 >= width || y + 1 >= height {
            return None;
        }
        let mut rgb = [0.0; 3];
        let mut counts = [0; 3];
        for (slot, limit) in clip.into_iter().enumerate() {
            let sample = texels[4 * ((y + slot / 2) * width + x + slot % 2)];
            if sample >= limit {
                return None;
            }
            let channel = self.cfa_pattern[slot] as usize;
            counts[channel] += 1;
            rgb[channel] += (sample - self.black_levels[slot])
                / (self.white_levels[slot] - self.black_levels[slot]).max(1e-6);
        }
        if counts.contains(&0) {
            return None;
        }
        Some(std::array::from_fn(|c| rgb[c] / counts[c] as f32))
    }
}

impl DevelopmentParameters {
    pub(super) fn shot(&self) -> Illuminant {
        match self {
            Self::RawBayer(raw) => raw.color.shot(),
            Self::Raster(_) => Illuminant::daylight(),
        }
    }

    pub(super) fn resolve(&self, selection: WhiteBalance) -> Illuminant {
        let shot = self.shot();
        let auto = match self {
            Self::RawBayer(raw) => raw.automatic,
            Self::Raster(raster) => raster.automatic,
        };
        Illuminant::selection(selection, shot, auto.unwrap_or(shot))
    }

    pub(super) fn inspect_white_balance(&self, recipe: &EditRecipe) -> WhiteBalanceInspection {
        let shot = self.shot();
        let (mode, selected) = match recipe.white_balance {
            Some(selection) => (selection.mode(), self.resolve(selection)),
            None if recipe.temperature == 0.0 && recipe.tint == 0.0 => {
                (WhiteBalanceMode::AsShot, shot)
            }
            None => {
                let white = match self {
                    Self::RawBayer(raw) => raw.color.legacy_white(recipe.temperature, recipe.tint),
                    Self::Raster(_) => legacy_raster_white(recipe.temperature, recipe.tint),
                };
                (WhiteBalanceMode::Custom, white)
            }
        };
        WhiteBalanceInspection {
            mode,
            kelvin: selected.kelvin,
            tint: selected.tint,
            as_shot_kelvin: shot.kelvin,
            as_shot_tint: shot.tint,
            camera_calibrated: matches!(self, Self::RawBayer(raw) if raw.color.calibrated()),
        }
    }

    pub(super) fn solve_white_balance_sample(&self, rgb: [f32; 3]) -> Result<WhiteBalance> {
        if !rgb.iter().all(|v| v.is_finite() && *v > 0.0) {
            return Err(anyhow!(
                "The sampled area is too dark to determine a white balance"
            ));
        }
        let candidate = match self {
            Self::RawBayer(raw) => raw.color.sample_white(rgb),
            Self::Raster(_) => raster_sample_illuminant(rgb),
        };
        if let Some(white) = candidate {
            let corrected = match self {
                Self::RawBayer(raw) => raw.color.corrected_sample(rgb, white),
                Self::Raster(_) => {
                    crate::renderer::white_balance::corrected_raster_sample(rgb, white)
                }
            };
            let high = corrected.into_iter().fold(0.0, f32::max);
            let low = corrected.into_iter().fold(f32::INFINITY, f32::min);
            if high > 0.0 && high - low < 0.06 * high {
                return Ok(white.custom());
            }
        }
        Err(anyhow!(
            "The sampled color cannot be neutralized within the white balance range"
        ))
    }

    /// Sample at most 48×48 neighborhoods once at source construction. A RAW
    /// sample includes one complete normalized CFA cell; raster RGB is linear.
    pub(in crate::renderer) fn prepare_auto(&mut self, texels: &[f32], width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let gains = match self {
            Self::RawBayer(r) => r.color.transform(0.0, 0.0).gains,
            Self::Raster(_) => [1.0; 3],
        };
        let (w, h) = (width as usize, height as usize);
        let (nx, ny) = (w.min(48), h.min(48));
        let mut samples = AutoSamples::default();
        let clip = match self {
            Self::RawBayer(r) => r.pick_clip_levels(),
            Self::Raster(_) => [1.0; 4],
        };
        for gy in 0..ny {
            for gx in 0..nx {
                let x = (2 * gx + 1) * w / (2 * nx);
                let y = (2 * gy + 1) * h / (2 * ny);
                let signal = match self {
                    Self::RawBayer(raw) => raw.auto_sample(texels, [w, h], [x, y], clip),
                    Self::Raster(raster) => {
                        raster_auto_sample(&texels[4 * (y * w + x)..][..4], raster.encoding)
                    }
                };
                if let Some(rgb) = signal {
                    samples.add(rgb, gains);
                }
            }
        }
        let signal = samples.estimate(gains);
        match self {
            Self::RawBayer(raw) => {
                raw.automatic = signal.and_then(|rgb| raw.color.sample_white(rgb))
            }
            Self::Raster(raster) => raster.automatic = signal.and_then(raster_sample_illuminant),
        }
    }
}

fn raster_auto_sample(pixel: &[f32], encoding: RasterEncoding) -> Option<[f32; 3]> {
    let rgb = encoding.to_linear_srgb([pixel[0], pixel[1], pixel[2]]);
    // 0.98 in encoded sRGB. Test after conversion so a profiled input
    // and its equivalent sRGB encoding choose the same white-balance candidates.
    if pixel[3] < 0.5 || rgb.iter().any(|v| *v >= 0.955_104_6) {
        return None;
    }
    Some(rgb)
}
