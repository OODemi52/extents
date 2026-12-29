use super::*;
use crate::core::image::ImageDimensions;
use crate::renderer::context::GpuContext;
use crate::renderer::input::{InputImage, SourceMetadata};
use crate::renderer::white_balance::CameraColor;

fn raster() -> Input {
    let dimensions = ImageDimensions::new(128, 2).unwrap();
    let mut pixels = Vec::new();
    for y in 0..2 {
        for x in 0..128 {
            let rgba = match (x, y) {
                (1, 0) => [0.45, 0.45, 0.45, 0.375],
                (3, 0) => [1.0, 0.0, 0.0, 1.0],
                (5, 0) => [1.0, 0.0, 0.0, 0.0],
                (x, _) if x % 2 == 0 => [0.1, 0.9, 0.1, 1.0],
                _ => [0.2, 0.2, 0.2, 1.0],
            };
            pixels.extend(rgba);
        }
    }
    Input::new(
        InputImage::new(pixels, dimensions, true),
        DevelopmentSource::Raster(crate::core::image::source::RasterEncoding::Srgb),
        DevelopmentParameters::from_raster_srgb(),
        OutputTransformSettings::direct_sdr(),
        SourceMetadata::raster(),
    )
}

fn encoded(value: f32) -> u8 {
    let code = if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (255.0 * code).round() as u8
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gamut_scope_pairs_signed_raster_and_actual_display_pixels_across_edits() -> Result<()> {
    let gpu = GpuContext::new()?;
    let (device, queue) = (&gpu.device, &gpu.queue);
    assert!(!device
        .features()
        .contains(wgpu::Features::FLOAT32_FILTERABLE));
    let mut graph = ImageProcessingGraph::new(device, queue);
    graph.set_input(device, queue, &raster(), ProcessVersion::V3);
    let edited = EditRecipe {
        exposure_ev: 2.0,
        saturation: 100.0,
        ..Default::default()
    };
    graph.set_recipe(device, queue, &edited, ProcessVersion::V3);
    assert!(graph.gamut_sampler.get().is_none());
    let neutral = EditRecipe::default();
    assert!(graph.matches_recipe(None, ProcessVersion::V3));
    assert!(graph.matches_recipe(Some(&edited), ProcessVersion::V3));
    assert!(!graph.matches_recipe(Some(&neutral), ProcessVersion::V3));
    assert!(!graph.matches_recipe(None, ProcessVersion::V2));
    let first = graph.enqueue_gamut_scope(device, queue, "image.png");
    let output = graph.read_display_output(device, queue, &RenderSettings::default())?;
    graph.set_recipe(device, queue, &neutral, ProcessVersion::V2);
    let second = graph
        .enqueue_gamut_scope(device, queue, "image.png")
        .finish()?;
    let first = first.finish()?;
    assert_eq!(first.source_path, "image.png");
    assert_eq!(first.source_kind, "Raster");
    assert_eq!((first.source_width, first.source_height), (128, 2));
    assert_eq!((first.grid_width, first.grid_height), (64, 2));
    assert_eq!(first.samples.len(), 127);
    assert_eq!(first.process_version, ProcessVersion::V3);
    assert_eq!(first.recipe, edited);
    assert_eq!(second.process_version, ProcessVersion::V2);
    assert_eq!(second.recipe, neutral);
    assert!((first.samples[0][0] / second.samples[0][0] - 4.0).abs() < 0.003);
    let red = first.samples[1];
    assert!(red[0] > 1.0 && red[1].min(red[2]) < 0.0, "{red:?}");
    assert_eq!(first.samples[0][6], 0.375);
    let mut samples = first.samples.iter();
    for (x, y, pixel) in output
        .enumerate_pixels()
        .filter(|(x, _, p)| x % 2 == 1 && p[3] > 0)
    {
        let [_, _, _, r, g, b, alpha] = *samples.next().unwrap();
        assert!([r, g, b].iter().all(|v| (0.0..=1.0).contains(v)));
        assert_eq!(
            [
                encoded(r),
                encoded(g),
                encoded(b),
                (255.0 * alpha).round() as u8
            ],
            pixel.0,
            "paired location ({x}, {y})"
        );
    }
    assert!(samples.next().is_none());
    Ok(())
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gamut_scope_raw_uses_the_adjusted_checkpoint_of_each_process_version() -> Result<()> {
    let gpu = GpuContext::new()?;
    let (device, queue) = (&gpu.device, &gpu.queue);
    let dimensions = ImageDimensions::new(16, 12)?;
    let image = InputImage::new([0.18, 0.0, 0.0, 1.0].repeat(16 * 12), dimensions, false);
    let input = Input::new(
        image,
        DevelopmentSource::RawBayer2x2,
        DevelopmentParameters::from_raw_bayer_2x2(
            [0, 1, 1, 2],
            [0.0; 4],
            [1.0; 4],
            [1.0; 4],
            CameraColor::working_space_camera([1.0; 3]),
        ),
        OutputTransformSettings::raw(Some(1.0)),
        SourceMetadata::default(),
    );
    let mut graph = ImageProcessingGraph::new(device, queue);
    graph.set_input(device, queue, &input, ProcessVersion::V3);
    for (version, exposure_factor) in [
        (ProcessVersion::V3, 2.0_f32.powf(0.65)),
        (ProcessVersion::V2, 1.0),
    ] {
        graph.set_recipe(device, queue, &EditRecipe::default(), version);
        let sample = graph
            .enqueue_gamut_scope(device, queue, "image.dng")
            .finish()?;
        assert_eq!(sample.source_kind, "RAW");
        assert_eq!(sample.process_version, version);
        assert_eq!((sample.grid_width, sample.grid_height), (16, 12));
        assert_eq!(sample.samples.len(), 16 * 12);
        let output = graph.read_display_output(device, queue, &RenderSettings::default())?;
        let [r, g, b, dr, dg, db, alpha] = sample.samples[8 + 6 * 16];
        assert!(
            [r, g, b]
                .into_iter()
                .all(|v| (v - 0.18 * exposure_factor).abs() < 0.001),
            "adjusted {version:?} {r} {g} {b}"
        );
        assert_eq!(
            [encoded(dr), encoded(dg), encoded(db), 255],
            output.get_pixel(8, 6).0
        );
        assert_eq!(alpha, 1.0);
    }
    Ok(())
}
