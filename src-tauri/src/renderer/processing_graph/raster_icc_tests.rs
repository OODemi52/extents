use std::fs::File;
use std::io::BufWriter;

use super::{tonal_tests::read_working, EditRecipe, ImageProcessingGraph, Input, ProcessVersion};
use crate::core::editing::WhiteBalance;
use crate::core::image::source::RasterEncoding;
use crate::core::image::ImageDimensions;
use crate::renderer::context::GpuContext;
use crate::renderer::input::{
    build_input_from_path, DevelopmentSource, InputImage, OutputTransformSettings, SourceMetadata,
};
use crate::renderer::processing_graph::DevelopmentParameters;

fn profiled_fixture() -> Input {
    let file =
        std::env::temp_dir().join(format!("extents-raster-icc-gpu-{}.tif", std::process::id()));
    {
        let writer = BufWriter::new(File::create(&file).unwrap());
        let mut tiff = tiff::encoder::TiffEncoder::new(writer).unwrap();
        let mut page = tiff
            .new_image::<tiff::encoder::colortype::RGBA16>(8, 24)
            .unwrap();
        let profile = moxcms::ColorProfile::new_pro_photo_rgb().encode().unwrap();
        page.encoder()
            .write_tag(tiff::tags::Tag::IccProfile, profile.as_slice())
            .unwrap();
        page.encoder()
            .write_tag(tiff::tags::Tag::Orientation, 6u16)
            .unwrap();
        let mut pixels = Vec::new();
        for row in 0..24 {
            let x = 23 - row; // Orientation 6 rotates source rows into display columns.
            let code = match x {
                0..=3 => [65535, 0, 0, 32839],
                4..=7 => [30000 + x, 28000, 27000, 65535],
                _ => [32000, 30000, 29000, 65535],
            };
            for _ in 0..8 {
                pixels.extend(code);
            }
        }
        page.write_data(&pixels).unwrap();
    }
    let result = build_input_from_path(file.to_str().unwrap());
    std::fs::remove_file(file).unwrap();
    result.unwrap()
}

fn srgb_equivalent(profiled: &Input) -> Input {
    let mut texels = Vec::new();
    for rgba in profiled.image().texels().chunks_exact(4) {
        let rgb = RasterEncoding::LinearRec2020.to_linear_srgb([rgba[0], rgba[1], rgba[2]]);
        texels.extend(rgb.map(|v| {
            let bounded = v.clamp(0.0, 1.0);
            if bounded <= 0.0031308 {
                12.92 * bounded
            } else {
                1.055 * bounded.powf(1.0 / 2.4) - 0.055
            }
        }));
        texels.push(rgba[3]);
    }
    Input::new(
        InputImage::new(texels, ImageDimensions::new(24, 8).unwrap(), true),
        DevelopmentSource::Raster(RasterEncoding::Srgb),
        DevelopmentParameters::from_raster_srgb(),
        OutputTransformSettings::direct_sdr(),
        SourceMetadata::raster(),
    )
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gpu_icc_preserves_wide_light_precision_orientation_and_neutral_sampling() {
    let gpu = GpuContext::new().unwrap();
    let (d, q) = (&gpu.device, &gpu.queue);
    let input = profiled_fixture();
    assert_eq!(
        input.image().dimensions(),
        ImageDimensions::new(24, 8).unwrap()
    );
    let mut graph = ImageProcessingGraph::new(d, q);
    graph.set_input(d, q, &input, ProcessVersion::V1);
    let working = read_working(&gpu, &graph).unwrap();
    let red = working[0];
    assert!(
        (red[0] - 1.20066).abs() < 0.002
            && (red[1] + 0.06994).abs() < 0.002
            && (red[2] - 0.00554).abs() < 0.002,
        "{red:?}"
    );
    assert!((red[3] - 32839.0 / 65535.0).abs() < 1e-6);
    assert!(working[5][0] > working[4][0] + 0.000005);
    let selection = graph.pick_white_balance(d, q, 15, 4).unwrap();
    let automatic = EditRecipe {
        white_balance: Some(WhiteBalance::Auto),
        ..Default::default()
    };
    let auto = graph.inspect_white_balance(&automatic);
    let equivalent = srgb_equivalent(&input);
    let recipe = EditRecipe {
        white_balance: Some(selection),
        exposure_ev: -0.75,
        ..Default::default()
    };
    graph.set_recipe(d, q, &recipe, ProcessVersion::V1);
    let edited = read_working(&gpu, &graph).unwrap();
    let rgb =
        RasterEncoding::LinearRec2020.to_linear_srgb([edited[15][0], edited[15][1], edited[15][2]]);
    assert!(
        (rgb[0] - rgb[1]).abs() < 0.002 && (rgb[1] - rgb[2]).abs() < 0.002,
        "{rgb:?}"
    );
    assert!(edited[15][1] < working[15][1] * 0.75);
    assert_eq!(edited[0][3], red[3]);

    graph.set_input(d, q, &equivalent, ProcessVersion::V1);
    let equal_auto = graph.inspect_white_balance(&automatic);
    assert!(
        (auto.kelvin - equal_auto.kelvin).abs() < 1.0 && (auto.tint - equal_auto.tint).abs() < 0.1
    );
    let picked = graph.pick_white_balance(d, q, 15, 4).unwrap();
    let coordinates = |selection| {
        graph.inspect_white_balance(&EditRecipe {
            white_balance: Some(selection),
            ..Default::default()
        })
    };
    let (p1, p2) = (coordinates(selection), coordinates(picked));
    assert!((p1.kelvin - p2.kelvin).abs() < 1.0 && (p1.tint - p2.tint).abs() < 0.1);
    let equivalent_edit = read_working(&gpu, &graph).unwrap();
    for c in 0..3 {
        assert!((edited[15][c] - equivalent_edit[15][c]).abs() < 0.0001);
    }
}
