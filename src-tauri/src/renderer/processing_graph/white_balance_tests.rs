use super::*;
use crate::core::editing::{WhiteBalance, WhiteBalanceMode};
use crate::core::image::ImageDimensions;
use crate::renderer::context::GpuContext;
use crate::renderer::input::{InputImage, OutputTransformSettings, SourceMetadata};
use crate::renderer::white_balance::CameraColor;

fn gray_wedge(raw: bool) -> Input {
    scaled_wedge(raw, 1.0)
}

fn scaled_wedge(raw: bool, intensity: f32) -> Input {
    let (width, height) = (96, 32);
    let cfa = [0, 1, 1, 2];
    let gains = [1.0, 0.62, 0.76];
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let light = (0.03 + 1.3 * x as f32 / 95.0) * intensity;
            let channel = cfa[(2 * (y % 2) + x % 2) as usize] as usize;
            if raw {
                pixels.push((light / gains[channel]).min(1.0));
            } else {
                pixels.extend_from_slice(&[light.min(1.0), light.min(1.0), light.min(1.0), 0.37]);
            }
        }
    }
    let image = InputImage::new(pixels, ImageDimensions::new(width, height).unwrap(), !raw);
    if raw {
        Input::new(
            image,
            DevelopmentSource::RawBayer2x2,
            DevelopmentParameters::from_raw_bayer_2x2(
                cfa,
                [0.0; 4],
                [1.0; 4],
                [1.0; 4],
                CameraColor::working_space_camera(gains),
            ),
            OutputTransformSettings::tone_map_to_sdr(0.0),
            SourceMetadata::default(),
        )
    } else {
        Input::new(
            image,
            DevelopmentSource::Raster(crate::core::image::source::RasterEncoding::Srgb),
            DevelopmentParameters::from_raster_srgb(),
            OutputTransformSettings::direct_sdr(),
            SourceMetadata::default(),
        )
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn preparing_raw_does_not_replace_the_preview_or_change_developed_pixels() {
    let gpu = GpuContext::new().expect("initialize GPU");
    let (device, queue) = (&gpu.device, &gpu.queue);
    let preview = gray_wedge(false);
    let raw = gray_wedge(true);
    let mut graph = ImageProcessingGraph::new(device, queue);
    let read = |graph: &ImageProcessingGraph| tonal_tests::read_working(&gpu, graph).unwrap();
    graph.set_input(device, queue, &preview, ProcessVersion::V1);
    let raster = read(&graph);
    let prepare = graph
        .cold_development(device, raw.development_source())
        .unwrap();
    std::thread::spawn(prepare).join().unwrap();
    assert_eq!(read(&graph), raster);

    let mut cold = ImageProcessingGraph::new(device, queue);
    cold.set_input(device, queue, &raw, ProcessVersion::V1);
    let expected = read(&cold);
    let darker = scaled_wedge(true, 0.5);
    cold.set_input(device, queue, &darker, ProcessVersion::V1);
    let expected_darker = read(&cold);
    assert_ne!(expected, expected_darker);
    for (source, pixels) in [
        (&raw, &expected),
        (&darker, &expected_darker),
        (&raw, &expected),
    ] {
        assert!(graph
            .cold_development(device, source.development_source())
            .is_none());
        graph.set_input(device, queue, source, ProcessVersion::V1);
        assert_eq!(&read(&graph), pixels);
        graph.set_input(device, queue, &preview, ProcessVersion::V1);
        assert_eq!(read(&graph), raster);
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn temperature_and_tint_have_consistent_directions_and_respect_recovery_and_alpha() {
    let gpu = GpuContext::new().expect("initialize GPU");
    for raw in [true, false] {
        let input = gray_wedge(raw);
        let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
        graph.set_input(&gpu.device, &gpu.queue, &input, ProcessVersion::V1);
        let original = tonal_tests::read_working(&gpu, &graph).unwrap();
        let original_gains = graph.camera_white_balance();
        assert_eq!(original_gains.is_some(), raw);
        for (temperature, tint) in [
            (70.0, 0.0),
            (-70.0, 0.0),
            (0.0, 70.0),
            (0.0, -70.0),
            (-100.0, -100.0),
            (-100.0, 100.0),
            (100.0, -100.0),
            (100.0, 100.0),
        ] {
            let recipe = EditRecipe {
                temperature,
                tint,
                ..Default::default()
            };
            graph.set_recipe(&gpu.device, &gpu.queue, &recipe, ProcessVersion::V1);
            let pixels = tonal_tests::read_working(&gpu, &graph).unwrap();
            let [r, g, b, alpha] = pixels[16 * 96 + 20];
            assert_eq!(alpha, original[16 * 96 + 20][3]);
            let before = original[16 * 96 + 20];
            let luma = |rgb: [f32; 4]| 0.2627 * rgb[0] + 0.6780 * rgb[1] + 0.0593 * rgb[2];
            assert!(
                (luma([r, g, b, alpha]) / luma(before) - 1.0).abs() < 0.035,
                "unclipped gray under {temperature},{tint}: {r},{g},{b} vs {before:?}"
            );
            if temperature > 0.0 && tint == 0.0 {
                assert!(r > b, "warm {r},{g},{b}");
            }
            if temperature < 0.0 && tint == 0.0 {
                assert!(b > r, "cool {r},{g},{b}");
            }
            if tint > 0.0 && temperature == 0.0 {
                assert!(r > g && b > g, "magenta {r},{g},{b}");
            }
            if tint < 0.0 && temperature == 0.0 {
                assert!(g > r && g > b, "green {r},{g},{b}");
            }
            if raw {
                assert_ne!(original_gains, graph.camera_white_balance());
                let core = pixels[16 * 96 + 90];
                assert!(
                    (core[0] - core[1]).abs() < 0.001 && (core[2] - core[1]).abs() < 0.001,
                    "fully clipped neutral should be recovered under the edited WB: {core:?}"
                );
            }
        }
        graph.set_recipe(
            &gpu.device,
            &gpu.queue,
            &EditRecipe::default(),
            ProcessVersion::V1,
        );
        assert_eq!(tonal_tests::read_working(&gpu, &graph).unwrap(), original);
        assert_eq!(graph.camera_white_balance(), original_gains);
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn retained_color_luminance_and_clipping_match_a_cold_graph() {
    let gpu = GpuContext::new().expect("initialize GPU");
    let read = |graph: &ImageProcessingGraph| {
        graph
            .read_display_output(&gpu.device, &gpu.queue, &RenderSettings::default())
            .unwrap()
    };
    for raw in [true, false] {
        let input = gray_wedge(raw);
        let mut retained = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
        retained.set_input(&gpu.device, &gpu.queue, &input, ProcessVersion::V1);
        let recipe = EditRecipe {
            temperature: 45.0,
            tint: -15.0,
            exposure_ev: -0.5,
            highlights: -55.0,
            shadows: 40.0,
            ..Default::default()
        };
        retained.set_recipe(&gpu.device, &gpu.queue, &recipe, ProcessVersion::V1);
        assert!(retained.guidance_ready);
        let tones = tonal_tests::read_working(&gpu, &retained).unwrap();
        let without_chroma = read(&retained);
        let color = EditRecipe {
            vibrance: 55.0,
            saturation: 35.0,
            ..recipe.clone()
        };
        retained.set_recipe(&gpu.device, &gpu.queue, &color, ProcessVersion::V1);
        let colored = tonal_tests::read_working(&gpu, &retained).unwrap();
        assert_ne!(colored, tones);
        assert_ne!(read(&retained), without_chroma);
        let mut cold = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
        cold.set_recipe(&gpu.device, &gpu.queue, &color, ProcessVersion::V1);
        cold.set_input(&gpu.device, &gpu.queue, &input, ProcessVersion::V1);
        assert_eq!(colored, tonal_tests::read_working(&gpu, &cold).unwrap());
        assert_eq!(read(&retained), read(&cold));
        let different_white = EditRecipe {
            tint: 60.0,
            ..color.clone()
        };
        retained.set_recipe(
            &gpu.device,
            &gpu.queue,
            &different_white,
            ProcessVersion::V1,
        );
        cold.set_recipe(
            &gpu.device,
            &gpu.queue,
            &different_white,
            ProcessVersion::V1,
        );
        cold.set_input(&gpu.device, &gpu.queue, &input, ProcessVersion::V1);
        assert_eq!(read(&retained), read(&cold));
        retained.set_recipe(
            &gpu.device,
            &gpu.queue,
            &EditRecipe::default(),
            ProcessVersion::V1,
        );
        assert!(!retained.guidance_ready);
    }
}

fn neutral_card_scene(raw: bool, cast: [f32; 3]) -> Input {
    let (w, h) = (80u32, 40u32);
    let cfa = [0, 1, 1, 2];
    let mut texels = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let rgb = match x {
                0..8 => [0.0001; 3],
                72.. => [1.0; 3],
                62..72 => [0.7, 0.012, 0.008],
                _ => cast,
            };
            if raw {
                let c = cfa[(2 * (y % 2) + x % 2) as usize] as usize;
                texels.push(rgb[c]);
            } else {
                let srgb = rgb.map(|v| {
                    if v <= 0.0031308 {
                        12.92 * v
                    } else {
                        1.055 * v.powf(1.0 / 2.4) - 0.055
                    }
                });
                texels.extend_from_slice(&[
                    srgb[0],
                    srgb[1],
                    srgb[2],
                    if x >= 62 { 0.1 } else { 1.0 },
                ]);
            }
        }
    }
    let image = InputImage::new(texels, ImageDimensions::new(w, h).unwrap(), !raw);
    if raw {
        Input::new(
            image,
            DevelopmentSource::RawBayer2x2,
            DevelopmentParameters::from_raw_bayer_2x2(
                cfa,
                [0.0; 4],
                [1.0; 4],
                [1.0; 4],
                CameraColor::working_space_camera([1.0, 0.75, 0.85]),
            ),
            OutputTransformSettings::tone_map_to_sdr(0.0),
            SourceMetadata::default(),
        )
    } else {
        Input::new(
            image,
            DevelopmentSource::Raster(crate::core::image::source::RasterEncoding::Srgb),
            DevelopmentParameters::from_raster_srgb(),
            OutputTransformSettings::direct_sdr(),
            SourceMetadata::raster(),
        )
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn presets_auto_and_picked_neutral_use_the_retained_source() {
    let gpu = GpuContext::new().expect("initialize GPU");
    let (d, q) = (&gpu.device, &gpu.queue);
    for raw in [true, false] {
        let mut graph = ImageProcessingGraph::new(d, q);
        let mut previous_auto = None;
        for cast in [[0.17, 0.22, 0.14], [0.16, 0.18, 0.24]] {
            let image = neutral_card_scene(raw, cast);
            graph.set_recipe(d, q, &EditRecipe::default(), ProcessVersion::V1);
            graph.set_input(d, q, &image, ProcessVersion::V1);
            let original = tonal_tests::read_working(&gpu, &graph).unwrap();
            let shot = graph.white_balance_inspection();
            assert_eq!(shot.mode, WhiteBalanceMode::AsShot);
            assert_eq!(shot.camera_calibrated, raw);
            let as_shot = EditRecipe {
                white_balance: Some(WhiteBalance::AsShot),
                temperature: 70.,
                tint: -15.,
                ..Default::default()
            };
            graph.set_recipe(d, q, &as_shot, ProcessVersion::V1);
            assert_eq!(tonal_tests::read_working(&gpu, &graph).unwrap(), original);
            let picked = graph.solve_white_balance_sample(cast).unwrap();
            let auto = EditRecipe {
                white_balance: Some(WhiteBalance::Auto),
                ..Default::default()
            };
            let proposed = graph.inspect_white_balance(&auto);
            assert_eq!(graph.white_balance_inspection(), shot);
            assert!(graph
                .solve_white_balance_sample([0.9, 0.003, 0.002])
                .is_err());
            if let Some(last) = previous_auto {
                assert!((proposed.kelvin - last as f32).abs() > 200.);
            }
            previous_auto = Some(proposed.kelvin);
            let version = ProcessVersion::V1;
            for selection in [
                WhiteBalance::Auto,
                picked,
                WhiteBalance::Tungsten,
                WhiteBalance::Shade,
                WhiteBalance::Custom {
                    kelvin: 2000.0,
                    tint: 150.0,
                },
                WhiteBalance::Custom {
                    kelvin: 50000.0,
                    tint: -150.0,
                },
            ] {
                let recipe = EditRecipe {
                    white_balance: Some(selection),
                    ..Default::default()
                };
                graph.set_recipe(d, q, &recipe, version);
                let linear = tonal_tests::read_working(&gpu, &graph).unwrap();
                let current = graph.white_balance_inspection();
                assert_eq!(current.mode, selection.mode());
                if raw {
                    let plateau = linear[20 * 80 + 76];
                    assert!(
                        plateau[0] > 0.1
                            && (plateau[0] - plateau[1]).abs() < 0.001
                            && (plateau[2] - plateau[1]).abs() < 0.001,
                        "fully clipped patch under {selection:?}: {plateau:?}"
                    );
                }
                if selection == WhiteBalance::Auto || selection == picked {
                    let c = linear[20 * 80 + 30];
                    assert!(
                        (c[0] - c[1]).abs() < 0.003 && (c[2] - c[1]).abs() < 0.003,
                        "{selection:?}: {c:?}"
                    );
                    assert!((current.kelvin - proposed.kelvin).abs() < 3.);
                }
                let mut cold = ImageProcessingGraph::new(d, q);
                cold.set_recipe(d, q, &recipe, version);
                cold.set_input(d, q, &image, version);
                assert_eq!(linear, tonal_tests::read_working(&gpu, &cold).unwrap());
            }
        }
    }
}
