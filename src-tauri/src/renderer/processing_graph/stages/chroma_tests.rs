use crate::core::editing::{EditRecipe, ProcessVersion};
use crate::core::image::ImageDimensions;
use crate::renderer::input::{
    DevelopmentSource, Input, InputImage, OutputTransformSettings, SourceMetadata,
};
use crate::renderer::output::RenderSettings;
use crate::renderer::processing_graph::{DevelopmentParameters, ImageProcessingGraph};
use crate::renderer::GpuContext;

fn raster_chart(swatches: &[[f32; 3]]) -> Input {
    let size = ImageDimensions::new(swatches.len() as u32, 1).expect("valid test dimensions");
    let mut source = Vec::new();
    for &[r, g, b] in swatches {
        source.extend_from_slice(&[r / 255.0, g / 255.0, b / 255.0, 0.5]);
    }
    Input::new(
        InputImage::new(source, size, true),
        DevelopmentSource::Raster(crate::core::image::source::RasterEncoding::Srgb),
        DevelopmentParameters::from_raster_srgb(),
        OutputTransformSettings::direct_sdr(),
        SourceMetadata::default(),
    )
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gpu_saturation_and_vibrance_preserve_grays_and_distinguish_muted_colors() {
    // Encoded sRGB gray, a skin-like warm color, muted blue, vivid red,
    // a dark blue shadow, and bright blue and yellow gamut-boundary swatches.
    let swatches = [
        [116u8, 116, 116],
        [188, 145, 120],
        [96, 118, 148],
        [230, 47, 49],
        [10, 18, 35],
        [0, 0, 255],
        [15, 48, 247],
        [252, 202, 0],
    ];
    let input = raster_chart(&swatches.map(|rgb| rgb.map(f32::from)));
    let gpu = GpuContext::new().expect("create GPU context");
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    for version in [ProcessVersion::V2, ProcessVersion::V3] {
        graph.set_input(&gpu.device, &gpu.queue, &input, version);
        let mut render = |saturation, vibrance| {
            let recipe = EditRecipe {
                saturation,
                vibrance,
                ..EditRecipe::default()
            };
            graph.set_recipe(&gpu.device, &gpu.queue, &recipe, version);
            graph
                .read_display_output(&gpu.device, &gpu.queue, &RenderSettings::default())
                .expect("read chart")
        };
        let neutral = render(0.0, 0.0);
        let saturated = render(75.0, 0.0);
        let vibrant = render(0.0, 75.0);
        let muted = render(0.0, -75.0);
        let gray = render(-100.0, 100.0);
        let difference = |image: &image::RgbaImage, x: u32| -> u32 {
            (0..3)
                .map(|i| u32::from(image.get_pixel(x, 0)[i].abs_diff(neutral.get_pixel(x, 0)[i])))
                .sum()
        };
        assert!(difference(&vibrant, 2) > 20);
        assert!(difference(&muted, 2) > 12);
        if version == ProcessVersion::V2 {
            assert!(difference(&vibrant, 1) * 3 < difference(&saturated, 1));
            assert!(difference(&vibrant, 3) <= 2);
            assert!(difference(&vibrant, 4) * 2 < difference(&saturated, 4));
        } else {
            let span = |image: &image::RgbaImage, x: u32| {
                let rgb = &image.get_pixel(x, 0).0[..3];
                u32::from(rgb.iter().max().unwrap() - rgb.iter().min().unwrap())
            };
            let down = render(0.0, -100.0);
            let half_down = render(0.0, -50.0);
            let half_up = render(0.0, 50.0);
            let up = render(0.0, 100.0);
            let muted_blue = span(&neutral, 2);
            assert!((1..muted_blue / 4).contains(&span(&down, 2)));
            assert!((muted_blue / 3..2 * muted_blue / 3).contains(&span(&half_down, 2)));
            assert!(span(&half_up, 2) > muted_blue + muted_blue / 4);
            assert!(span(&up, 2) > span(&half_up, 2) + muted_blue / 2);
            // Already-vivid red retains a larger fraction of its original color.
            assert!(span(&down, 3) * muted_blue > span(&down, 2) * span(&neutral, 3));
            assert!(difference(&vibrant, 1) < difference(&saturated, 1));
            // Pushing a vivid blue or yellow outside sRGB must still produce
            // a bright blue or a chromatic yellow in the finished image.
            for vibrance in [0.0, 100.0] {
                let image = render(100.0, vibrance);
                let blue = image.get_pixel(6, 0);
                let yellow = image.get_pixel(7, 0);
                assert!(
                    blue[2] > 220 && blue[2].saturating_sub(blue[0].max(blue[1])) > 100,
                    "Saturation +100 / Vibrance {vibrance} blue: {blue:?}"
                );
                assert!(
                    yellow[0] > 190 && yellow[1] > 130 && yellow[2] < 40,
                    "Saturation +100 / Vibrance {vibrance} yellow: {yellow:?}"
                );
            }
        }
        assert!(vibrant.get_pixel(2, 0)[2] > neutral.get_pixel(2, 0)[2]);
        assert!(muted.get_pixel(2, 0)[2] < neutral.get_pixel(2, 0)[2]);
        for image in [&neutral, &saturated, &vibrant, &muted, &gray] {
            assert_eq!(image.get_pixel(0, 0), neutral.get_pixel(0, 0));
            assert!(image.pixels().all(|p| p[3] == 128));
        }
        assert!(gray.pixels().all(|p| p[0] == p[1] && p[1] == p[2]));
        // The Oklab lightness of sRGB blue is about 0.452, yielding gray code 86.
        assert!(gray.get_pixel(5, 0)[0].abs_diff(86) <= 1);
        assert_eq!(render(0.0, 0.0), neutral);
        if version == ProcessVersion::V3 {
            // Exercise the same scene blue through the photographic tone map.
            graph.update_output_transform(&gpu.device, &gpu.queue, 1, 0.0);
            let read = |graph: &ImageProcessingGraph| {
                graph
                    .read_display_output(&gpu.device, &gpu.queue, &RenderSettings::default())
                    .unwrap()
            };
            let neutral_blue = read(&graph).get_pixel(6, 0)[2];
            let recipe = EditRecipe {
                saturation: 100.0,
                ..Default::default()
            };
            graph.set_recipe(&gpu.device, &gpu.queue, &recipe, version);
            let display = read(&graph);
            let blue = display.get_pixel(6, 0);
            assert!(
                blue[2] > 160
                    && blue[2] > neutral_blue.saturating_sub(35)
                    && blue[2].saturating_sub(blue[0].max(blue[1])) > 80,
                "photographic blue {neutral_blue} -> {blue:?}"
            );
        }
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gpu_adjacent_srgb_blues_remain_continuous_at_neutral_and_full_color() {
    const SUBSTEPS: usize = 16;
    const WIDTH: usize = 7 * SUBSTEPS + 1;
    // Each strip covers seven encoded sRGB codes and samples between them.
    // The last strip includes [48,80,150] and [49,80,150].
    let strips = [
        ([0u8, 0, 254], 1),
        ([38, 71, 160], 1),
        ([43, 75, 160], 1),
        ([45, 80, 150], 0),
    ];
    let mut swatches = Vec::new();
    for (start, channel) in strips {
        for offset in 0..WIDTH {
            let mut rgb = start.map(f32::from);
            rgb[channel] += offset as f32 / SUBSTEPS as f32;
            swatches.push(rgb);
        }
    }
    let gpu = GpuContext::new().expect("create GPU context");
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    graph.set_input(
        &gpu.device,
        &gpu.queue,
        &raster_chart(&swatches),
        ProcessVersion::V3,
    );
    for (saturation, vibrance) in [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)] {
        let recipe = EditRecipe {
            saturation,
            vibrance,
            ..Default::default()
        };
        graph.set_recipe(&gpu.device, &gpu.queue, &recipe, ProcessVersion::V3);
        let image = graph
            .read_display_output(&gpu.device, &gpu.queue, &RenderSettings::default())
            .expect("read blue ramps");
        for (x, &rgb) in swatches.iter().enumerate() {
            let current = image.get_pixel(x as u32, 0).0;
            assert_eq!(current[3], 128);
            if saturation == 0.0 {
                assert!(
                    (0..3).all(|c| current[c].abs_diff(rgb[c].round() as u8) <= 1),
                    "neutral sRGB {rgb:?} rendered as {current:?}"
                );
            }
            // Near zero, the display green can vary steeply across a whole
            // input code. Smaller intervals must resolve that change smoothly.
            let column = x % WIDTH;
            for (distance, limit) in [(1, 3), (SUBSTEPS, 24)] {
                if column >= distance && column % distance == 0 {
                    let previous = image.get_pixel((x - distance) as u32, 0).0;
                    assert!((0..3).all(|c| current[c].abs_diff(previous[c]) <= limit),
                        "blue step {:?} -> {rgb:?}, Saturation {saturation}, Vibrance {vibrance}: {previous:?} -> {current:?}",
                        swatches[x - distance]);
                }
            }
        }
    }
}
