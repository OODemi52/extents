mod auto;
mod chromaticity;
mod illuminant;
mod profile;

use chromaticity::WhitePoint;
use rawler::imgop::matrix::{multiply, multiply_row1, pseudo_inverse};

pub(super) use auto::AutoSamples;
pub(super) use illuminant::Illuminant;
pub(super) use profile::CameraColor;
pub(super) type Matrix = [[f32; 3]; 3];
pub(super) type Rgb = [f32; 3];

// Keep the original f32 coefficients for the as-shot camera transform.
#[allow(clippy::excessive_precision)]
const WORKING_TO_XYZ: Matrix = [
    [0.6369580483012913, 0.14461690358620838, 0.16888097516417205],
    [0.26270021201126703, 0.677998071518871, 0.05930171646986194],
    [0.0, 0.0280726930490875, 1.0609850577107909],
];
pub(super) const XYZ_TO_WORKING: Matrix = [
    [1.7166512, -0.35567078, -0.2533663],
    [-0.6666843, 1.6164812, 0.015768547],
    [0.017639857, -0.042770613, 0.94210315],
];
const D65: Rgb = [0.9504559, 1.0, 1.0890578];
const SRGB_TO_XYZ: Matrix = [
    [0.4123908, 0.35758433, 0.1804808],
    [0.212639, 0.71516865, 0.07219232],
    [0.01933082, 0.11919478, 0.95053214],
];
const BRADFORD: Matrix = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];
const BRADFORD_INVERSE: Matrix = [
    [0.9869929, -0.1470543, 0.1599627],
    [0.4323053, 0.5183603, 0.0492912],
    [-0.0085287, 0.0400428, 0.9684867],
];

fn scale_columns(matrix: Matrix, scales: Rgb) -> Matrix {
    matrix.map(|row| std::array::from_fn(|c| row[c] * scales[c]))
}

fn inverse(matrix: Matrix) -> Option<Matrix> {
    let candidate = pseudo_inverse(matrix);
    let product = multiply(&matrix, &candidate);
    let valid = product.iter().enumerate().all(|(i, row)| {
        row.iter()
            .enumerate()
            .all(|(j, &v)| (v - f32::from(i == j)).abs() < 0.0005)
    });
    valid.then_some(candidate)
}

fn positive(rgb: Rgb) -> bool {
    rgb.iter().all(|v| v.is_finite() && *v > 0.0)
}

fn adapt_to_d65(xyz: Rgb) -> Option<Matrix> {
    let cones = multiply_row1(&BRADFORD, &xyz);
    let daylight = multiply_row1(&BRADFORD, &D65);
    if !positive(cones) || cones.iter().zip(daylight).any(|(v, d)| *v < 0.015 * d) {
        return None;
    }
    let ratio = std::array::from_fn(|c| daylight[c] / cones[c]);
    Some(multiply(&scale_columns(BRADFORD_INVERSE, ratio), &BRADFORD))
}

/// Large joint temperature/tint offsets can put a requested white outside
/// the physical locus, where inverting a vanishing Bradford cone is singular.
/// Compress the distance along the requested XYZ direction. Each cone and
/// tristimulus stays within two stops of its source value. The soft knee has
/// unit slope at the join, so ordinary edits and slider motion stay smooth.
fn bounded_white(reference: Rgb, request: Rgb) -> Rgb {
    let source_cones = multiply_row1(&BRADFORD, &reference);
    let wanted_cones = multiply_row1(&BRADFORD, &request);
    let mut distance = 0.0_f32;
    for (start, end) in reference
        .into_iter()
        .zip(request)
        .chain(source_cones.into_iter().zip(wanted_cones))
    {
        let change = end / start - 1.0;
        distance = distance.max(if change < 0.0 {
            -change / 0.75
        } else {
            change / 3.0
        });
    }
    const KNEE: f32 = 0.8;
    if distance <= KNEE {
        return request;
    }
    let excess = distance - KNEE;
    let scale = (KNEE + excess / (1.0 + excess / (1.0 - KNEE))) / distance;
    std::array::from_fn(|i| reference[i] + scale * (request[i] - reference[i]))
}

fn working_luminance(rgb: Rgb) -> f32 {
    rgb.into_iter()
        .zip(WORKING_TO_XYZ[1])
        .map(|(v, w)| v * w)
        .sum()
}

// Inverting a sensor or cone response that approaches zero is ill-conditioned.
// Preserve the full linear range above 18% of its starting response, then
// approach a finite 12.5× gain with matching slope. This also handles requested
// extreme CIE tints whose extrapolated XYZ can be outside the physical gamut.
fn invert_response(relative: f32) -> f32 {
    if relative >= 0.18 {
        relative.recip()
    } else {
        (0.08 + 0.10 * ((relative - 0.18) / 0.10).exp()).recip()
    }
}

pub(super) fn raster_absolute(white: Illuminant) -> Matrix {
    let reference = multiply_row1(&BRADFORD, &D65);
    let target = multiply_row1(&BRADFORD, &white.xyz());
    let gains = std::array::from_fn(|i| invert_response(target[i] / reference[i]));
    let adapt = multiply(&scale_columns(BRADFORD_INVERSE, gains), &BRADFORD);
    let matrix = multiply(&multiply(&XYZ_TO_WORKING, &adapt), &WORKING_TO_XYZ);
    let y = working_luminance(multiply_row1(&matrix, &[1.0; 3]));
    matrix.map(|row| row.map(|v| v / y))
}

pub(super) fn raster_sample_illuminant(rgb: Rgb) -> Option<Illuminant> {
    Illuminant::from_xyz(multiply_row1(&SRGB_TO_XYZ, &rgb))
}

pub(super) fn corrected_raster_sample(rgb: Rgb, white: Illuminant) -> Rgb {
    let working = multiply_row1(&XYZ_TO_WORKING, &multiply_row1(&SRGB_TO_XYZ, &rgb));
    multiply_row1(&raster_absolute(white), &working)
}

pub(super) fn legacy_raster_white(temperature: f32, tint: f32) -> Illuminant {
    let reference = WhitePoint::from_xyz(D65).expect("D65 is a valid white point");
    Illuminant::from_xyz(reference.shifted(temperature, tint).xyz())
        .unwrap_or_else(Illuminant::daylight)
}

/// Raster RGB was already white-balanced by its producer. Adapt the assumed
/// white to D65 in linear light, keeping the luminance of a starting gray.
pub(super) fn raster_matrix(temperature: f32, tint: f32) -> Matrix {
    let reference = WhitePoint::from_xyz(D65).expect("D65 is a positive white point");
    let selected = reference.shifted(temperature, tint);
    let adaptation = adapt_to_d65(selected.xyz()).expect("bounded raster illuminant");
    let transform = multiply(&multiply(&XYZ_TO_WORKING, &adaptation), &WORKING_TO_XYZ);
    let gray_y = working_luminance(multiply_row1(&transform, &[1.0; 3]));
    transform.map(|row| row.map(|v| v / gray_y))
}
