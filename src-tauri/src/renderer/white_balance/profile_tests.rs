use super::*;
use crate::renderer::white_balance::D65;

// Distinct synthetic profiles with known camera coordinates for a gray card.
const WARM: Anchor = Anchor {
    kelvin: 2856.0,
    matrix: [[1.1, -0.48, 0.02], [-0.28, 1.02, 0.28], [0.0, 0.09, 0.72]],
};
const COOL: Anchor = Anchor {
    kelvin: 6504.0,
    matrix: [
        [0.94, -0.26, -0.11],
        [-0.40, 1.20, 0.22],
        [-0.04, 0.16, 0.61],
    ],
};

fn assert_close(a: Rgb, b: Rgb, epsilon: f32) {
    for c in 0..3 {
        assert!((a[c] - b[c]).abs() < epsilon, "{a:?} vs {b:?}");
    }
}

#[test]
fn dual_profiles_use_reciprocal_temperature_and_recover_the_camera_neutral() {
    let matrices = ColorMatrices::Dual(WARM, COOL);
    let halfway = 2.0 / (WARM.kelvin.recip() + COOL.kelvin.recip());
    for (i, row) in matrices.at(halfway).iter().enumerate() {
        assert_close(
            *row,
            std::array::from_fn(|c| (WARM.matrix[i][c] + COOL.matrix[i][c]) * 0.5),
            1e-6,
        );
    }
    assert_eq!(matrices.at(1800.0), WARM.matrix);
    for (a, b) in matrices.at(12000.0).into_iter().zip(COOL.matrix) {
        assert_close(a, b, 1e-6);
    }
    let daylight = WhitePoint::from_xyz(D65).unwrap();
    assert!((daylight.kelvin - 6504.0).abs() < 45.0);
    let white = daylight.shifted(-52.0, 20.0);
    let neutral = multiply_row1(&matrices.at(white.kelvin), &white.xyz());
    let gains = neutral.map(f32::recip);
    let solved = matrices.solve_white(gains).unwrap();
    assert_close(white.xyz(), solved.xyz(), 0.001);

    let camera = CameraColor::new(gains, COOL.matrix, matrices).unwrap();
    let legacy = camera.transform(0.0, 0.0);
    assert_eq!(legacy.gains, gains);
    for (temperature, tint) in [(-100.0, -100.0), (55.0, -20.0), (100.0, 100.0)] {
        let edit = camera.transform(temperature, tint);
        let selected = solved.shifted(temperature, tint);
        let sensor_neutral = multiply_row1(&matrices.at(selected.kelvin), &selected.xyz());
        let balanced = std::array::from_fn(|i| sensor_neutral[i] * edit.gains[i]);
        let rendered = multiply_row1(&edit.matrix, &balanced);
        assert_close(rendered, [rendered[1]; 3], 0.003);
        let starting_gray = multiply_row1(
            &edit.matrix,
            &std::array::from_fn(|i| edit.gains[i] / gains[i]),
        );
        assert!((working_luminance(starting_gray) - 1.0).abs() < 0.0001);
    }
    let near_zero = camera.transform(0.001, -0.001);
    assert_close(near_zero.gains, gains, 0.0002);
    for (a, b) in near_zero.matrix.into_iter().zip(legacy.matrix) {
        assert_close(a, b, 0.0002);
    }
}

#[test]
fn relative_controls_run_with_unusual_camera_metadata() {
    let invalid = Anchor {
        matrix: [[0.0; 3]; 3],
        ..WARM
    };
    let source_gains = [1.0, 0.5, 0.8];
    let single = CameraColor::new(
        source_gains,
        COOL.matrix,
        ColorMatrices::Single(COOL.matrix),
    )
    .unwrap();
    let degraded = CameraColor::new(
        source_gains,
        COOL.matrix,
        ColorMatrices::Dual(invalid, COOL),
    )
    .unwrap();
    assert_eq!(
        single.transform(50.0, 25.0).gains,
        degraded.transform(50.0, 25.0).gains
    );
    let unusable = CameraColor::new(
        source_gains,
        invalid.matrix,
        ColorMatrices::Single(invalid.matrix),
    );
    assert!(unusable.is_err());

    // This invertible camera basis maps the reported extreme neutral to
    // negative XYZ. Retain its original gains and use relative adaptation.
    let xyz = [[1.0, 0.75, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let base = [1.0, 0.01, 0.8];
    let unusual = CameraColor::new(base, xyz, ColorMatrices::Single(xyz)).unwrap();
    assert!(matches!(unusual.model, BalanceModel::Relative { .. }));
    assert_eq!(unusual.transform(0.0, 0.0).gains, base);
    assert_ne!(unusual.transform(40.0, 0.0).gains, base);
    assert!(positive(unusual.transform(-100.0, 100.0).gains));
}

#[test]
fn absolute_white_roundtrips_and_neutralizes_an_independent_camera_sample() {
    use super::super::Illuminant;
    let matrices = ColorMatrices::Dual(WARM, COOL);
    let shot = Illuminant {
        kelvin: 5870.0,
        tint: 8.0,
    };
    let sensor = |white: Illuminant| multiply_row1(&matrices.at(white.kelvin), &white.xyz());
    let camera = CameraColor::new(sensor(shot).map(f32::recip), COOL.matrix, matrices).unwrap();
    assert!((camera.shot().kelvin - shot.kelvin).abs() < 0.3);
    assert!((camera.shot().tint - shot.tint).abs() < 0.02);
    let selected = camera.absolute_transform(camera.shot());
    assert_eq!(selected.gains, camera.transform(0.0, 0.0).gains);
    assert_eq!(selected.matrix, camera.transform(0.0, 0.0).matrix);
    let d65 = Illuminant::daylight();
    assert!((d65.kelvin - 6504.0).abs() < 8.0);
    for (k, t) in [
        (2000.0, 0.0),
        (2800.0, -15.0),
        (4200.0, 25.0),
        (6500.0, -35.0),
        (18000.0, 10.0),
        (50000.0, 17.0),
    ] {
        let white = Illuminant { kelvin: k, tint: t };
        let rgb = sensor(white);
        let estimated = camera.sample_white(rgb.map(|v| 0.17 * v)).unwrap();
        assert!(
            (estimated.kelvin - k).abs() < 3.0 && (estimated.tint - t).abs() < 0.02,
            "solution {estimated:?} vs {white:?}"
        );
        let corrected = camera.corrected_sample(rgb, estimated);
        assert_close(corrected, [corrected[1]; 3], 0.005);
    }
    for k in [
        2000.0, 2100.0, 2800.0, 6300.0, 9000.0, 25000.0, 40000.0, 50000.0,
    ] {
        for t in [-150.0, -75.0, 0.0, 75.0, 150.0] {
            let color = camera.absolute_transform(Illuminant { kelvin: k, tint: t });
            assert!(positive(color.gains) && color.gains.iter().all(|g| *g < 32.0));
            assert!(color
                .matrix
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() < 5.0));
        }
    }
    let blue = camera.absolute_transform(Illuminant {
        kelvin: 2000.,
        tint: 17.,
    });
    let warm = camera.absolute_transform(Illuminant {
        kelvin: 50000.,
        tint: 17.,
    });
    let beyond = camera.absolute_transform(Illuminant {
        kelvin: 20000.,
        tint: 17.,
    });
    assert!(blue.gains[2] / blue.gains[0] > 5.0 * warm.gains[2] / warm.gains[0]);
    assert_ne!(beyond.gains, warm.gains);
}

#[test]
fn joint_extremes_keep_gain_matrix_and_slider_steps_bounded() {
    let matrices = ColorMatrices::Dual(WARM, COOL);
    let reference = WhitePoint::from_xyz(D65).unwrap();
    // Test both a daylight and a tungsten capture, each with an off-locus tint.
    for source in [
        reference.shifted(5.0, 15.0),
        reference.shifted(-85.0, -20.0),
    ] {
        let sensor = multiply_row1(&matrices.at(source.kelvin), &source.xyz());
        let gains = sensor.map(f32::recip);
        let camera = CameraColor::new(gains, COOL.matrix, matrices).unwrap();
        for t in (-100..=100).step_by(5) {
            for m in (-100..=100).step_by(5) {
                let edit = camera.transform(t as f32, m as f32);
                let ratios = std::array::from_fn(|c| edit.gains[c] / gains[c]);
                assert!(
                    ratios.into_iter().all(|r| (0.1..8.0).contains(&r)),
                    "{t},{m}: {ratios:?}"
                );
                assert!(
                    edit.matrix.iter().flatten().all(|v| v.abs() < 6.0),
                    "{t},{m}: {:?}",
                    edit.matrix
                );
                let gray = multiply_row1(&edit.matrix, &ratios);
                assert!((working_luminance(gray) - 1.0).abs() < 0.0001);
            }
        }
        for (temperature, tint) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            let mut previous = camera.transform(0.0, 0.0);
            for step in 1..=100 {
                let edit = camera.transform(step as f32 * temperature, step as f32 * tint);
                for c in 0..3 {
                    assert!((edit.gains[c] / previous.gains[c] - 1.0).abs() < 0.07);
                    assert_close(edit.matrix[c], previous.matrix[c], 0.07);
                }
                previous = edit;
            }
        }
    }
}
