use super::Illuminant;
use super::{
    adapt_to_d65, inverse, multiply, multiply_row1, positive, raster_matrix, scale_columns,
    working_luminance, Matrix, Rgb, WhitePoint, WORKING_TO_XYZ, XYZ_TO_WORKING,
};
use crate::core::image::source::{RawColorMatrixAnchor, RawSource};
use anyhow::{anyhow, Result};
use rawler::imgop::matrix::normalize;
mod absolute;
use absolute::AbsoluteProfile;

#[derive(Debug, Clone, Copy)]
pub(in crate::renderer) struct CameraTransform {
    pub(in crate::renderer) gains: Rgb,
    pub(in crate::renderer) matrix: Matrix,
}

#[derive(Debug, Clone, Copy)]
struct Anchor {
    kelvin: f32,
    matrix: Matrix,
}

#[derive(Debug, Clone, Copy)]
enum ColorMatrices {
    Single(Matrix),
    Dual(Anchor, Anchor),
}

impl ColorMatrices {
    fn at(self, kelvin: f32) -> Matrix {
        match self {
            Self::Single(matrix) => matrix,
            Self::Dual(a, b) => {
                let weight = ((kelvin.recip() - a.kelvin.recip())
                    / (b.kelvin.recip() - a.kelvin.recip()))
                .clamp(0.0, 1.0);
                std::array::from_fn(|r| {
                    std::array::from_fn(|c| {
                        a.matrix[r][c] + weight * (b.matrix[r][c] - a.matrix[r][c])
                    })
                })
            }
        }
    }

    /// DNG chapter 6: iterate the selected matrix and the XYZ chromaticity
    /// which projects to the observed camera neutral.
    fn solve_white(self, gains: Rgb) -> Option<WhitePoint> {
        let neutral = gains.map(f32::recip);
        let mut kelvin: f32 = 6504.0;
        for _ in 0..24 {
            let camera_to_xyz = match inverse(self.at(kelvin)) {
                Some(matrix) => matrix,
                None => return None,
            };
            let white = match WhitePoint::from_xyz(multiply_row1(&camera_to_xyz, &neutral)) {
                Some(white) => white,
                None => return None,
            };
            if (white.kelvin.recip() - kelvin.recip()).abs() < 1.0e-7 {
                return Some(white);
            }
            kelvin = 2.0 / (kelvin.recip() + white.kelvin.recip());
        }
        None
    }
}

#[derive(Debug, Clone)]
pub(in crate::renderer) struct CameraColor {
    as_shot: CameraTransform,
    model: BalanceModel,
    absolute: Option<AbsoluteProfile>,
}

#[derive(Debug, Clone)]
enum BalanceModel {
    Calibrated(Calibration),
    // No reliable CCT can be inferred: express a relative D65 correction
    // in the source's already white-balanced camera coordinates.
    Relative { working_to_camera: Matrix },
}

#[derive(Debug, Clone)]
struct Calibration {
    matrices: ColorMatrices,
    reference: WhitePoint,
    reference_response: Rgb,
    reference_to_legacy: Matrix,
}

impl CameraColor {
    pub(in crate::renderer) fn from_source(raw: &RawSource, gains: Rgb) -> Result<Self> {
        let anchors = raw.color_matrix_anchors();
        let preferred = [21, 17]
            .into_iter()
            .find_map(|code| anchors.iter().find(|a| a.illuminant() == code))
            .or_else(|| anchors.first());
        let legacy_xyz = match preferred {
            Some(anchor) => matrix_from_anchor(anchor),
            None => {
                return Err(anyhow!(
                    "RAW source requires at least one camera color matrix anchor"
                ))
            }
        };
        // RawSource exposes ColorMatrix anchors. A three-illuminant DNG
        // needs calibration information beyond this two-illuminant model.
        let matrices = match anchors {
            [a, b] => match (known_anchor(a), known_anchor(b)) {
                (Some(a), Some(b)) if a.kelvin != b.kelvin => ColorMatrices::Dual(a, b),
                _ => ColorMatrices::Single(legacy_xyz),
            },
            _ => ColorMatrices::Single(legacy_xyz),
        };
        Self::new(gains, legacy_xyz, matrices)
    }

    #[cfg(test)]
    pub(in crate::renderer) fn working_space_camera(gains: Rgb) -> Self {
        Self::new(gains, XYZ_TO_WORKING, ColorMatrices::Single(XYZ_TO_WORKING))
            .expect("valid Rec.2020 test camera")
    }

    fn new(gains: Rgb, legacy_xyz: Matrix, matrices: ColorMatrices) -> Result<Self> {
        // This inverse and its f32 evaluation order are the original v2/v3
        // camera transform, retained exactly when both adjustments are zero.
        let working_to_camera = normalize(multiply(&legacy_xyz, &WORKING_TO_XYZ));
        let legacy = match inverse(working_to_camera) {
            Some(matrix) => matrix,
            None => return Err(anyhow!("RAW camera color matrix is not invertible")),
        };
        let mut calibration = Calibration::new(matrices, gains, legacy);
        if calibration.is_none() && matches!(matrices, ColorMatrices::Dual(_, _)) {
            calibration = Calibration::new(ColorMatrices::Single(legacy_xyz), gains, legacy);
        }
        let model = match calibration {
            Some(value) => BalanceModel::Calibrated(value),
            None => BalanceModel::Relative { working_to_camera },
        };
        let absolute = match &model {
            BalanceModel::Calibrated(c) => AbsoluteProfile::new(c.matrices, gains, legacy)
                .or_else(|| AbsoluteProfile::new(ColorMatrices::Single(legacy_xyz), gains, legacy)),
            BalanceModel::Relative { .. } => None,
        };
        Ok(Self {
            as_shot: CameraTransform {
                gains,
                matrix: legacy,
            },
            model,
            absolute,
        })
    }

    pub(in crate::renderer) fn shot(&self) -> Illuminant {
        self.absolute
            .as_ref()
            .map(|c| c.shot)
            .unwrap_or_else(Illuminant::daylight)
    }

    pub(in crate::renderer) fn calibrated(&self) -> bool {
        self.absolute.is_some()
    }

    pub(in crate::renderer) fn legacy_white(&self, temperature: f32, tint: f32) -> Illuminant {
        if temperature == 0.0 && tint == 0.0 {
            return self.shot();
        }
        match &self.model {
            BalanceModel::Calibrated(c) => {
                Illuminant::from_xyz(c.reference.shifted(temperature, tint).xyz())
                    .unwrap_or_else(|| self.shot())
            }
            BalanceModel::Relative { .. } => super::legacy_raster_white(temperature, tint),
        }
    }

    pub(in crate::renderer) fn absolute_transform(&self, white: Illuminant) -> CameraTransform {
        if white == self.shot() {
            return self.as_shot;
        }
        if let Some(profile) = &self.absolute {
            return profile.transform(white, self.as_shot);
        }
        // Express a D65-relative correction in the usable camera basis so
        // clipping reconstruction still receives white-balanced camera RGB.
        let working_white = multiply_row1(&XYZ_TO_WORKING, &white.xyz());
        let basis = inverse(self.as_shot.matrix).expect("validated base camera matrix");
        let response = multiply_row1(&basis, &working_white);
        let ratios = response.map(|v| super::invert_response(v / response[1].max(0.02)));
        let matrix = multiply(&super::raster_absolute(white), &self.as_shot.matrix);
        CameraTransform {
            gains: std::array::from_fn(|i| self.as_shot.gains[i] * ratios[i]),
            matrix: scale_columns(matrix, ratios.map(f32::recip)),
        }
    }

    pub(in crate::renderer) fn sample_white(&self, sample: Rgb) -> Option<Illuminant> {
        if !positive(sample) {
            return None;
        }
        if let Some(profile) = &self.absolute {
            return profile.sample_white(sample);
        }
        let balanced = std::array::from_fn(|i| sample[i] * self.as_shot.gains[i]);
        let working = multiply_row1(&self.as_shot.matrix, &balanced);
        Illuminant::from_xyz(multiply_row1(&WORKING_TO_XYZ, &working))
    }

    pub(in crate::renderer) fn corrected_sample(&self, sample: Rgb, white: Illuminant) -> Rgb {
        let color = self.absolute_transform(white);
        multiply_row1(
            &color.matrix,
            &std::array::from_fn(|i| color.gains[i] * sample[i]),
        )
    }

    pub(in crate::renderer) fn transform(&self, temperature: f32, tint: f32) -> CameraTransform {
        if temperature == 0.0 && tint == 0.0 {
            return self.as_shot;
        }
        if let Some(transform) = self.at(temperature, tint) {
            return transform;
        }
        // A pathological profile or extreme illuminant can have a nonpositive
        // sensor response. Stop continuously at its last usable chromaticity.
        let (mut low, mut high) = (0.0, 1.0);
        let mut result = self.as_shot;
        for _ in 0..16 {
            let mid = (low + high) * 0.5;
            match self.at(mid * temperature, mid * tint) {
                Some(transform) => {
                    result = transform;
                    low = mid;
                }
                None => {
                    high = mid;
                }
            }
        }
        result
    }

    fn at(&self, temperature: f32, tint: f32) -> Option<CameraTransform> {
        let (matrix, ratios) = match &self.model {
            BalanceModel::Calibrated(calibration) => {
                let white = calibration.reference.shifted(temperature, tint);
                let profile =
                    match calibrated_transform(calibration.matrices.at(white.kelvin), white) {
                        Some(value) => value,
                        None => return None,
                    };
                (
                    multiply(&calibration.reference_to_legacy, &profile.matrix),
                    std::array::from_fn(|i| {
                        calibration.reference_response[i] / profile.response[i]
                    }),
                )
            }
            BalanceModel::Relative { working_to_camera } => {
                let tinted_gray = multiply_row1(&raster_matrix(temperature, tint), &[1.0; 3]);
                (
                    self.as_shot.matrix,
                    multiply_row1(working_to_camera, &tinted_gray),
                )
            }
        };
        // The original neutral keeps its scene luminance as it takes on color.
        // Gains may exceed one; the RAW path is floating-point scene-linear.
        let y = working_luminance(multiply_row1(&matrix, &ratios));
        let gains = std::array::from_fn(|i| self.as_shot.gains[i] * ratios[i] / y);
        positive(gains).then_some(CameraTransform { gains, matrix })
    }
}

impl Calibration {
    fn new(matrices: ColorMatrices, gains: Rgb, legacy: Matrix) -> Option<Self> {
        if let ColorMatrices::Dual(a, b) = matrices {
            if inverse(a.matrix).is_none() || inverse(b.matrix).is_none() {
                return None;
            }
        }
        let reference = match matrices.solve_white(gains) {
            Some(white) => white,
            None => return None,
        };
        let profile = match calibrated_transform(matrices.at(reference.kelvin), reference) {
            Some(profile) => profile,
            None => return None,
        };
        inverse(profile.matrix).map(|calibration_inverse| Self {
            matrices,
            reference,
            reference_response: profile.response,
            reference_to_legacy: multiply(&legacy, &calibration_inverse),
        })
    }
}

struct CalibratedTransform {
    matrix: Matrix,
    response: Rgb,
}

fn calibrated_transform(xyz_to_camera: Matrix, white: WhitePoint) -> Option<CalibratedTransform> {
    let xyz = white.xyz();
    let response = multiply_row1(&xyz_to_camera, &xyz);
    let maximum = response.into_iter().fold(0.0, f32::max);
    if !positive(response) || response.iter().any(|&v| v < 0.015 * maximum) {
        return None;
    }
    let (camera_to_xyz, adaptation) = match (inverse(xyz_to_camera), adapt_to_d65(xyz)) {
        (Some(camera), Some(adapt)) => (camera, adapt),
        _ => return None,
    };
    // The GPU has already multiplied by camera WB before highlight recovery.
    // Factor those gains out of the camera→XYZ transform (Y of the white = 1).
    let matrix = multiply(
        &multiply(&XYZ_TO_WORKING, &adaptation),
        &scale_columns(camera_to_xyz, response),
    );
    Some(CalibratedTransform { matrix, response })
}

fn matrix_from_anchor(anchor: &RawColorMatrixAnchor) -> Matrix {
    let data = anchor.xyz_to_camera();
    std::array::from_fn(|r| std::array::from_fn(|c| data[3 * r + c]))
}

fn known_anchor(anchor: &RawColorMatrixAnchor) -> Option<Anchor> {
    // Standard illuminants with defined chromaticities. Descriptors such as
    // "fluorescent" alone do not identify a calibration temperature.
    let kelvin = match anchor.illuminant() {
        17 => 2856.0,
        18 => 4874.0,
        19 => 6774.0,
        20 => 5503.0,
        21 => 6504.0,
        22 => 7504.0,
        23 => 5003.0,
        _ => return None,
    };
    Some(Anchor {
        kelvin,
        matrix: matrix_from_anchor(anchor),
    })
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
