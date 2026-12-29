use super::*;
use crate::core::image::ImageDimensions;
use crate::renderer::context::GpuContext;
use crate::renderer::input::{InputImage, OutputTransformSettings, SourceMetadata};

#[test]
#[ignore = "requires a working GPU adapter"]
fn camera_highlights_preserve_measured_color_and_recover_neutral_detail() {
    let gpu = GpuContext::new().expect("initialize GPU");
    let width = 256usize;
    let height = 104usize;
    let cfa = [0, 1, 1, 2];
    let wb = [1.0, 0.48, 0.72];
    let limit: f32 = 1.28;
    let primaries = [
        [0.8, 0.002, 0.002],
        [0.002, 0.8, 0.002],
        [0.002, 0.002, 0.8],
    ];
    let light = |x: usize, y: usize| {
        let ramp = 0.16 + 1.4 * x as f32 / (width - 1) as f32;
        ramp * if y < 16 { 1.0 } else { 0.94 }
    };
    let mut mosaic = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let channel = cfa[(y % 2) * 2 + x % 2] as usize;
            let signal = match y {
                0..32 => light(x, y) / wb[channel],
                32..48 => [1.6, 0.22, 0.15][channel], // saturated red light
                48..64 => [0.14, 1.6, 0.21][channel], // saturated green light
                64..80 => [0.09, 0.26, 1.6][channel], // saturated blue light
                80..88 => [1.17, 1.15, 1.11][channel], // measured above nominal white
                _ => primaries[(x * 3) / width][channel],
            };
            mosaic.extend_from_slice(&[signal.min(limit), 0.0, 0.0, 1.0]);
        }
    }
    let camera = crate::renderer::white_balance::CameraColor::working_space_camera(wb);
    let input = Input::new(
        InputImage::new(
            mosaic,
            ImageDimensions::new(width as u32, height as u32).unwrap(),
            false,
        ),
        DevelopmentSource::RawBayer2x2,
        DevelopmentParameters::from_raw_bayer_2x2(
            cfa,
            [0.0; 4],
            [1.0; 4],
            [limit; 4],
            camera.clone(),
        ),
        OutputTransformSettings::tone_map_to_sdr(0.0),
        SourceMetadata::default(),
    );
    let draw = |version| {
        let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
        graph.set_input(&gpu.device, &gpu.queue, &input, version);
        tonal_tests::read_working(&gpu, &graph).expect("read linear camera test output")
    };
    let legacy = draw(ProcessVersion::V2);
    let current = draw(ProcessVersion::V3);
    for y in [8, 24] {
        for x in 4..width - 4 {
            let expected = light(x, y).min(limit);
            let pixel = current[y * width + x];
            // One, two, and finally all CFA colors saturate as intensity rises.
            // Only the portion with at least one valid channel contains texture.
            for (channel, value) in pixel[..3].iter().enumerate() {
                assert!(
                    (value - expected).abs() < 0.013,
                    "x={x}, y={y}, expected={expected}, rgb={pixel:?}"
                );
                let previous = current[y * width + x - 1][channel];
                assert!((value - previous).abs() < 0.018, "discontinuity at {x},{y}");
            }
            if light(x, y) < 0.55 {
                assert_eq!(pixel, legacy[y * width + x]);
            }
        }
    }
    assert!(legacy[8 * width + 230][0] - legacy[8 * width + 230][1] > 0.5);
    // Known strongly colored single-channel emitters and the fully measured
    // patch retain all three WB values, including legitimate sensor headroom.
    for y in [40, 56, 72, 84] {
        assert_eq!(current[y * width + 64], legacy[y * width + 64]);
    }

    // Colored, unclipped sensor patches can map outside the Rec.2020 triangle
    // under a white-balance edit. Check the camera matrix before viewing.
    let recipe = EditRecipe {
        temperature: -80.,
        tint: 40.,
        ..Default::default()
    };
    let transform = camera.transform(recipe.temperature, recipe.tint);
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    graph.set_input(&gpu.device, &gpu.queue, &input, ProcessVersion::V3);
    let mut saw_negative = false;
    for version in [ProcessVersion::V3, ProcessVersion::V2] {
        graph.set_recipe(&gpu.device, &gpu.queue, &recipe, version);
        let working = tonal_tests::read_working(&gpu, &graph).unwrap();
        for (i, patch) in primaries.iter().enumerate() {
            let at = 96 * width + (2 * i + 1) * width / 6;
            let actual = working[at];
            // The fixture's As Shot matrix is identity. Use the measured
            // demosaiced signal so this assertion isolates the color matrix.
            let sensor = match version {
                ProcessVersion::V2 => legacy[at],
                ProcessVersion::V3 => current[at],
            };
            for (channel, row) in transform.matrix.iter().enumerate() {
                let signed = (0..3)
                    .map(|c| sensor[c] / wb[c] * transform.gains[c] * row[c])
                    .sum::<f32>();
                saw_negative |= signed < -0.001;
                let expected = if version == ProcessVersion::V3 {
                    signed
                } else {
                    signed.max(0.0)
                };
                assert!(
                    (actual[channel] - expected).abs() < 0.0005,
                    "{version:?} {patch:?}: expected {expected}, got {actual:?}"
                );
            }
        }
    }
    assert!(
        saw_negative,
        "the RAW fixture must include a signed matrix coordinate"
    );
}
