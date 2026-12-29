use super::{positive, Rgb};

/// Robust gray-world estimate from sparse, unclipped source samples. Work in
/// log chromaticities so reciprocal color casts carry equal weight. Bright,
/// nearly neutral surfaces receive more weight than saturated objects.
#[derive(Default)]
pub(in crate::renderer) struct AutoSamples {
    samples: Vec<(f32, f32, f32)>,
}

impl AutoSamples {
    pub(in crate::renderer) fn add(&mut self, signal: Rgb, shot_gains: Rgb) {
        if !positive(signal) {
            return;
        }
        let rgb: Rgb = std::array::from_fn(|i| signal[i] * shot_gains[i]);
        let light = 0.25 * rgb[0] + 0.5 * rgb[1] + 0.25 * rgb[2];
        let r = (rgb[0] / rgb[1]).ln();
        let b = (rgb[2] / rgb[1]).ln();
        let chroma = r * r + b * b;
        if light < 0.008 || chroma > 1.8 {
            return;
        }
        let weight = light.sqrt() * (-2.5 * chroma).exp();
        self.samples.push((r, b, weight));
    }

    pub(in crate::renderer) fn estimate(mut self, shot_gains: Rgb) -> Option<Rgb> {
        if self.samples.is_empty() {
            return None;
        }
        let half_weight = 0.5 * self.samples.iter().map(|p| p.2).sum::<f32>();
        let mut median = |channel: fn(&(f32, f32, f32)) -> f32| {
            self.samples
                .sort_unstable_by(|a, b| channel(a).total_cmp(&channel(b)));
            let mut total = 0.0;
            for s in &self.samples {
                total += s.2;
                if total >= half_weight {
                    return channel(s);
                }
            }
            0.0
        };
        let r = median(|p| p.0).exp();
        let b = median(|p| p.1).exp();
        Some([r / shot_gains[0], 1.0 / shot_gains[1], b / shot_gains[2]])
    }
}
