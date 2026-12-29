//! Location relative to the Planckian locus in CIE 1960 UCS.

use super::{bounded_white, Rgb};

const MIN_KELVIN: f32 = 1000.0;
const MAX_KELVIN: f32 = 15000.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct WhitePoint {
    uv: [f32; 2],
    pub(super) kelvin: f32,
}

impl WhitePoint {
    pub(super) fn from_xyz(xyz: Rgb) -> Option<Self> {
        let [x, y, z] = xyz;
        if !xyz.iter().all(|v| v.is_finite() && *v > 0.0) {
            return None;
        }
        let denominator = x + 15.0 * y + 3.0 * z;
        let uv = [4.0 * x / denominator, 6.0 * y / denominator];
        Some(Self {
            uv,
            kelvin: nearest_temperature(uv),
        })
    }

    pub(super) fn xyz(self) -> Rgb {
        xyz_from_uv(self.uv)
    }

    /// Temperature spans one octave either way. Tint offsets the assumed
    /// illuminant toward green (+), producing a magenta correction in the image.
    pub(super) fn shifted(self, temperature: f32, tint: f32) -> Self {
        let kelvin = (self.kelvin * (temperature / 100.0).exp2()).clamp(MIN_KELVIN, MAX_KELVIN);
        let original = planck_uv(self.kelvin);
        let target = planck_uv(kelvin);
        let normal = green_normal(kelvin);
        let duv = tint * (0.025 / 100.0);
        let uv = std::array::from_fn(|i| self.uv[i] + (target[i] - original[i]) + duv * normal[i]);
        // The as-shot white can be off the locus (e.g. fluorescent lighting).
        // Use the actual shifted chromaticity for the profile interpolation.
        let request = xyz_from_uv(uv);
        let bounded = bounded_white(self.xyz(), request);
        if bounded != request {
            return Self::from_xyz(bounded).unwrap_or(self);
        }
        Self {
            uv,
            kelvin: nearest_temperature(uv),
        }
    }
}

fn xyz_from_uv(uv: [f32; 2]) -> Rgb {
    let [u, v] = uv;
    [1.5 * u / v, 1.0, (4.0 - u - 10.0 * v) / (2.0 * v)]
}

/// Krystek, Color Research & Application 10 (1985), doi:10.1002/col.5080100109.
fn planck_uv(t: f32) -> [f32; 2] {
    let u = (0.86011776 + t * (1.5411825e-4 + t * 1.2864121e-7))
        / (1.0 + t * (8.4242024e-4 + t * 7.0814516e-7));
    let v = (0.31739873 + t * (4.2280625e-5 + t * 4.204817e-8))
        / (1.0 + t * (-2.8974182e-5 + t * 1.6145605e-7));
    [u, v]
}

fn green_normal(kelvin: f32) -> [f32; 2] {
    let cooler = planck_uv((kelvin * 1.001).min(MAX_KELVIN));
    let warmer = planck_uv((kelvin * 0.999).max(MIN_KELVIN));
    let tangent = [warmer[0] - cooler[0], warmer[1] - cooler[1]];
    let length = tangent[0].hypot(tangent[1]);
    [-tangent[1] / length, tangent[0] / length]
}

fn nearest_temperature(uv: [f32; 2]) -> f32 {
    // Bisect in reciprocal kelvin using the sign of the tangent projection.
    let mut low = 1.0 / MAX_KELVIN;
    let mut high = 1.0 / MIN_KELVIN;
    for _ in 0..20 {
        let mid = (low + high) * 0.5;
        let t = 1.0 / mid;
        let point = planck_uv(t);
        let normal = green_normal(t);
        let projection = (uv[0] - point[0]) * normal[1] - (uv[1] - point[1]) * normal[0];
        if projection > 0.0 {
            low = mid;
        } else {
            high = mid;
        }
    }
    2.0 / (low + high)
}
