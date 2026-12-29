use super::{positive, Rgb, D65};
use crate::core::editing::WhiteBalance;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::renderer) struct Illuminant {
    pub(in crate::renderer) kelvin: f32,
    pub(in crate::renderer) tint: f32,
}

impl Illuminant {
    pub(in crate::renderer) fn daylight() -> Self {
        Self::from_xyz(D65).expect("D65 is a valid white point")
    }

    pub(in crate::renderer) fn selection(selection: WhiteBalance, shot: Self, auto: Self) -> Self {
        use WhiteBalance::*;
        let xy = match selection {
            AsShot => return shot,
            Auto => return auto,
            Custom { kelvin, tint } => return Self { kelvin, tint },
            Daylight => [0.33242, 0.34743], // CIE D55
            Cloudy => [0.31271, 0.32902],   // CIE D65
            Shade => [0.29902, 0.31485],    // CIE D75
            Tungsten => {
                return Self {
                    kelvin: 2856.0,
                    tint: 0.0,
                }
            } // CIE A
            Fluorescent => [0.37208, 0.37529], // CIE F2, cool-white fluorescent
            Flash => [0.32168, 0.33767],    // ACES white, a ~6000 K daylight-balanced flash preset
        };
        Self::from_xyz([xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]])
            .expect("standard white point")
    }

    pub(in crate::renderer) fn custom(self) -> WhiteBalance {
        WhiteBalance::Custom {
            kelvin: self.kelvin,
            tint: self.tint,
        }
    }

    pub(super) fn xyz(self) -> Rgb {
        let (locus, normal) = locus_frame(1.0e6 / self.kelvin as f64);
        let duv = f64::from(self.tint) / 3000.0;
        let u = locus[0] + duv * normal[0];
        let v = locus[1] + duv * normal[1];
        [
            (1.5 * u / v) as f32,
            1.0,
            ((4.0 - u - 10.0 * v) / (2.0 * v)) as f32,
        ]
    }

    pub(super) fn from_xyz(xyz: Rgb) -> Option<Self> {
        if !positive(xyz) {
            return None;
        }
        let [x, y, z] = xyz.map(f64::from);
        let d = x + 15.0 * y + 3.0 * z;
        let uv = [4.0 * x / d, 6.0 * y / d];
        let (mut low, mut high) = (20.0, 500.0);
        for _ in 0..32 {
            let middle = 0.5 * (low + high);
            let (locus, normal) = locus_frame(middle);
            let along = (uv[0] - locus[0]) * normal[1] - (uv[1] - locus[1]) * normal[0];
            if along > 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }
        let mired = (low + high) / 2.0;
        let (locus, normal) = locus_frame(mired);
        let tint = 3000.0 * ((uv[0] - locus[0]) * normal[0] + (uv[1] - locus[1]) * normal[1]);
        Some(Self {
            kelvin: (1.0e6 / mired) as f32,
            tint: (tint as f32).clamp(-150.0, 150.0),
        })
    }
}

// Fit to Planck radiance integrated against the CIE 1931 2° observer,
// 360–830 nm (CIE 2019, doi:10.25039/CIE.DS.xvudnb9b). The maximum uv error
// over 2000–50000 K is 1.3e-6. The slope gives the greenward isotherm normal.
fn locus_frame(mired: f64) -> ([f64; 2], [f64; 2]) {
    const U: [f64; 11] = [
        0.228019426556,
        0.070424983064,
        0.013662119785,
        -0.009355820973,
        0.002650593722,
        -0.000293587182,
        -0.000622075292,
        0.001419789347,
        -0.000880646890,
        -0.000334704741,
        0.000356176785,
    ];
    const V: [f64; 11] = [
        0.336322736094,
        0.045239266696,
        -0.029323405681,
        0.005495336051,
        0.003933442378,
        -0.004577872540,
        0.003513806325,
        -0.002061909314,
        -0.000161208782,
        0.001210854151,
        -0.000525536778,
    ];
    let s = (mired - 260.0) / 240.0;
    let eval = |coefficients: &[f64; 11]| {
        coefficients
            .iter()
            .rev()
            .fold((0.0, 0.0), |(value, slope), c| {
                (value * s + c, slope * s + value)
            })
    };
    let (u, du) = eval(&U);
    let (v, dv) = eval(&V);
    let length = du.hypot(dv);
    ([u, v], [-dv / length, du / length])
}
