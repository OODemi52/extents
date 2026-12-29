use super::super::{
    adapt_to_d65, inverse, invert_response, multiply, multiply_row1, positive, scale_columns,
    Illuminant, Matrix, Rgb, XYZ_TO_WORKING,
};
use super::{Anchor, CameraTransform, ColorMatrices};

#[derive(Debug, Clone)]
pub(super) struct AbsoluteProfile {
    pub(super) shot: Illuminant,
    reference_response: Rgb,
    sensor: ColorMatrices,
    balanced: ColorMatrices,
    alignment: Matrix,
}

impl AbsoluteProfile {
    pub(super) fn new(sensor: ColorMatrices, gains: Rgb, legacy: Matrix) -> Option<Self> {
        let shot = solve_sensor_white(sensor, gains.map(f32::recip))?;
        let reference_response = multiply_row1(&sensor.at(shot.kelvin), &shot.xyz());
        if !positive(reference_response) {
            return None;
        }
        let balanced = match sensor {
            ColorMatrices::Single(_) => ColorMatrices::Single(legacy),
            ColorMatrices::Dual(a, b) => {
                ColorMatrices::Dual(balanced_anchor(a)?, balanced_anchor(b)?)
            }
        };
        let alignment = multiply(&legacy, &inverse(balanced.at(shot.kelvin))?);
        Some(Self {
            shot,
            reference_response,
            sensor,
            balanced,
            alignment,
        })
    }

    pub(super) fn transform(&self, white: Illuminant, as_shot: CameraTransform) -> CameraTransform {
        if white == self.shot {
            return as_shot;
        }
        let response = multiply_row1(&self.sensor.at(white.kelvin), &white.xyz());
        // Sensor chromaticities are relative to green. Preserve its original
        // exposure scale while the independently measured red/blue gains move.
        let green = response[1] / self.reference_response[1];
        let gains = std::array::from_fn(|i| {
            as_shot.gains[i]
                * invert_response(response[i] / (self.reference_response[i] * green.max(0.02)))
        });
        let matrix = multiply(&self.alignment, &self.balanced.at(white.kelvin));
        CameraTransform { gains, matrix }
    }

    pub(super) fn sample_white(&self, sample: Rgb) -> Option<Illuminant> {
        solve_sensor_white(self.sensor, sample)
    }
}

fn solve_sensor_white(matrices: ColorMatrices, neutral: Rgb) -> Option<Illuminant> {
    let mut kelvin: f32 = 6504.0;
    for _ in 0..48 {
        let xyz = multiply_row1(&inverse(matrices.at(kelvin))?, &neutral);
        let white = Illuminant::from_xyz(xyz)?;
        if (white.kelvin.recip() - kelvin.recip()).abs() < 1.0e-9 {
            return Some(white);
        }
        kelvin = 2.0 / (kelvin.recip() + white.kelvin.recip());
    }
    None
}

// Convert the camera profile at its actual calibration lamps. Interpolate
// these white-balanced transforms between lamps and hold the endpoints beyond
// them. Temperature/tint still change the sensor gains over the full range.
// This avoids extrapolating a Bradford inverse through a zero cone response.
fn balanced_anchor(anchor: Anchor) -> Option<Anchor> {
    let xy = match anchor.kelvin as i32 {
        4874 => Some([0.34842, 0.35161]),
        6774 => Some([0.31006, 0.31616]),
        5503 => Some([0.33242, 0.34743]),
        6504 => Some([0.31271, 0.32902]),
        7504 => Some([0.29902, 0.31485]),
        5003 => Some([0.34567, 0.35850]),
        _ => None,
    };
    let xyz = match xy {
        Some([x, y]) => [x / y, 1.0, (1.0 - x - y) / y],
        None => Illuminant {
            kelvin: anchor.kelvin,
            tint: 0.0,
        }
        .xyz(),
    };
    let response = multiply_row1(&anchor.matrix, &xyz);
    if !positive(response) {
        return None;
    }
    let camera_to_xyz = scale_columns(inverse(anchor.matrix)?, response);
    let matrix = multiply(
        &multiply(&XYZ_TO_WORKING, &adapt_to_d65(xyz)?),
        &camera_to_xyz,
    );
    Some(Anchor { matrix, ..anchor })
}
