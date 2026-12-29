use super::{draw, install, EditRecipe, GpuContext, ImageProcessingGraph, ProcessVersion, Result};

// D65 Rec.2020 to Oklab in f64, with real cube roots for signed cone signals.
fn working_lab([r, g, b, _]: [f32; 4]) -> [f64; 3] {
    let [r, g, b] = [r, g, b].map(f64::from);
    lab_from_lms([
        0.61675579 * r + 0.36019840 * g + 0.02304581 * b,
        0.26513306 * r + 0.63583936 * g + 0.09902757 * b,
        0.10010263 * r + 0.20390652 * g + 0.69599085 * b,
    ])
}

fn lab_from_lms(lms: [f64; 3]) -> [f64; 3] {
    let [l, m, s] = lms.map(f64::cbrt);
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn display_chroma_and_hue([r, g, b, _]: [u8; 4]) -> (f64, f64) {
    let [r, g, b] = [r, g, b].map(|code| {
        let v = f64::from(code) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let [_, a, b] = lab_from_lms([
        0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b,
        0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b,
        0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b,
    ]);
    (a.hypot(b), b.atan2(a).to_degrees())
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn scene_chroma_preserves_hue_lightness_and_hdr_scale_before_display() -> Result<()> {
    let gpu = GpuContext::new()?;
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    let swatches = [
        [0.0, 0.0, 0.0, 0.0],
        [4.0, 4.0, 4.0, 0.25],
        [0.30, 0.25, 0.42, 0.5],
        [2.40, 2.0, 3.36, 0.75],   // Eight times the previous signal.
        [-0.125, 0.10, 0.32, 1.0], // Negative Rec.2020 red and first cone coordinate.
    ];
    install(&gpu, &mut graph, swatches.len() as u32, 1, &swatches);
    assert_eq!(draw(&gpu, &mut graph, &EditRecipe::default())?, swatches);
    for (saturation, vibrance) in [(-100., 70.), (-50., 0.), (70., 0.), (0., -70.), (0., 70.)] {
        let recipe = EditRecipe {
            saturation,
            vibrance,
            ..Default::default()
        };
        let out = draw(&gpu, &mut graph, &recipe)?;
        assert_eq!(out[..2], swatches[..2]);
        for (&source, &result) in swatches.iter().zip(&out) {
            assert!(result.iter().all(|channel| channel.is_finite()));
            assert_eq!(result[3], source[3]);
            let [l, a, b] = working_lab(source);
            let [edited_l, edited_a, edited_b] = working_lab(result);
            assert!(
                (edited_l - l).abs() < 2e-4,
                "{recipe:?} {source:?} -> {result:?}"
            );
            if saturation == -100.0 {
                for &channel in &result[..3] {
                    assert!((f64::from(channel) - l.powi(3)).abs() < 4e-4);
                }
            } else if a.hypot(b) > 1e-4 {
                let dot = a * edited_a + b * edited_b;
                let cross = a * edited_b - b * edited_a;
                assert!(
                    dot > 0.0 && cross.abs() < 0.002 * dot,
                    "scene hue changed: {recipe:?} {source:?} -> {result:?}"
                );
            }
        }
        let [_, a, b] = working_lab(swatches[2]);
        let [_, edited_a, edited_b] = working_lab(out[2]);
        let ratio = edited_a.hypot(edited_b) / a.hypot(b);
        if saturation < 0.0 || vibrance < 0.0 {
            assert!(ratio < 0.9, "{recipe:?}: {ratio}");
        } else {
            assert!(ratio > 1.1, "{recipe:?}: {ratio}");
        }
        for c in 0..3 {
            assert!((out[3][c] - 8.0 * out[2][c]).abs() < 5e-4);
        }
        let raised = draw(
            &gpu,
            &mut graph,
            &EditRecipe {
                exposure_ev: 3.,
                ..recipe
            },
        )?;
        for c in 0..3 {
            assert!((raised[2][c] - out[3][c]).abs() < 5e-4);
        }
    }
    for exposure_ev in [-140., 126.] {
        let recipe = EditRecipe {
            exposure_ev,
            saturation: 100.,
            vibrance: 100.,
            ..Default::default()
        };
        let out = draw(&gpu, &mut graph, &recipe)?;
        assert!(out.iter().flatten().all(|channel| channel.is_finite()));
        assert!(out
            .iter()
            .zip(swatches)
            .all(|(after, before)| after[3] == before[3]));
        if exposure_ev > 0.0 {
            assert!(out[3][2] > 1e30);
        } else {
            assert!(out[3][2].abs() < 1e-30);
        }
    }
    graph.set_recipe(
        &gpu.device,
        &gpu.queue,
        &EditRecipe {
            saturation: -100.0,
            ..Default::default()
        },
        ProcessVersion::V2,
    );
    // V2 applies chroma in the display transform.
    assert_eq!(super::read_working(&gpu, &graph)?, swatches);
    Ok(())
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn photographic_view_keeps_smooth_blue_hue_and_chroma_ramps_continuous() -> Result<()> {
    const WIDTH: u32 = 65;
    // Row 0 is already outside sRGB. Row 1 crosses the same blue boundary
    // under the color controls. Endpoints are linear Rec.2020 at Oklab L=0.45.
    // The first sweeps hue across 264.2°, the second varies chroma at 264.1°.
    let endpoints: [([f32; 3], [f32; 3]); 2] = [
        (
            [0.04317575, -0.00351400, 0.9897140],
            [0.04426031, -0.00431349, 0.9901667],
        ),
        (
            [0.07015141, 0.08795844, 0.2033756],
            [0.06899386, 0.08743593, 0.2121480],
        ),
    ];
    let mut pixels = Vec::new();
    for (start, end) in endpoints {
        for x in 0..WIDTH {
            let t = x as f32 / (WIDTH - 1) as f32;
            let [r, g, b] = std::array::from_fn(|c| start[c] + t * (end[c] - start[c]));
            pixels.push([r, g, b, 0.5]);
        }
    }
    let gpu = GpuContext::new()?;
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    install(&gpu, &mut graph, WIDTH, 2, &pixels);
    graph.update_output_transform(&gpu.device, &gpu.queue, 1, 0.0);
    for (y, amount) in [(0, 0.0), (1, 100.0)] {
        let recipe = EditRecipe {
            saturation: amount,
            vibrance: amount,
            ..Default::default()
        };
        graph.set_recipe(&gpu.device, &gpu.queue, &recipe, ProcessVersion::V3);
        let image = graph.read_display_output(
            &gpu.device,
            &gpu.queue,
            &super::RenderSettings::default(),
        )?;
        for x in 0..WIDTH {
            let current = image.get_pixel(x, y).0;
            assert!(
                current[2] > 180 && current[2].saturating_sub(current[0].max(current[1])) > 100,
                "blue at ({x},{y}) rendered as {current:?}"
            );
            assert_eq!(current[3], 128);
            if x > 0 {
                let previous = image.get_pixel(x - 1, y).0;
                assert!((0..3).all(|c| current[c].abs_diff(previous[c]) <= 3),
                    "blue gradient at ({x},{y}) with both controls {amount}: {previous:?} -> {current:?}");
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn photographic_view_keeps_the_yellow_reflection_chromatic() -> Result<()> {
    // A native linear Rec.2020 sample on the lit yellow seam of Canon
    // Canon test frame, before the file's As Shot baseline exposure.
    let pixel = [0.30389455, 0.21209134, 0.00219078, 1.0];
    let gpu = GpuContext::new()?;
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    install(&gpu, &mut graph, 1, 1, &[pixel]);
    graph.update_output_transform(&gpu.device, &gpu.queue, 1, 1.66402);
    let mut render = |amount| -> Result<[u8; 4]> {
        let recipe = EditRecipe {
            saturation: amount,
            vibrance: amount,
            ..Default::default()
        };
        graph.set_recipe(&gpu.device, &gpu.queue, &recipe, ProcessVersion::V3);
        let image = graph.read_display_output(
            &gpu.device,
            &gpu.queue,
            &super::RenderSettings::default(),
        )?;
        Ok(image.get_pixel(0, 0).0)
    };
    let neutral = render(0.0)?;
    let (chroma, hue) = display_chroma_and_hue(neutral);
    assert!(
        chroma > 0.10 && (75.0..100.0).contains(&hue),
        "initial yellow {neutral:?}"
    );
    for amount in [50.0, 75.0, 100.0] {
        let edited = render(amount)?;
        let (edited_chroma, edited_hue) = display_chroma_and_hue(edited);
        assert!(edited_chroma >= 0.92 * chroma && (edited_hue - hue).abs() <= 5.0,
            "both controls +{amount}: {neutral:?} (C={chroma:.3}, h={hue:.1}) -> {edited:?} (C={edited_chroma:.3}, h={edited_hue:.1})");
    }
    Ok(())
}
