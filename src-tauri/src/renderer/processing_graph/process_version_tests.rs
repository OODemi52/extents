use super::*;
use crate::core::image::ImageDimensions;
use crate::renderer::context::GpuContext;
use crate::renderer::input::{InputImage, OutputTransformSettings, SourceMetadata};

#[test]
fn raw_display_placement_cancels_as_shot_green_normalization() {
    for green in [0.33, 0.42, 0.56, 1.0] {
        let raw = OutputTransformSettings::raw(Some(green));
        let effective = green * raw.base_exposure_ev(ProcessVersion::V3).exp2();
        assert!((effective - 0.65_f32.exp2()).abs() < 1e-5);
        assert_eq!(raw.base_exposure_ev(ProcessVersion::V2), 1.5);
    }
    for invalid in [None, Some(0.0), Some(f32::NAN)] {
        assert_eq!(
            OutputTransformSettings::raw(invalid).base_exposure_ev(ProcessVersion::V3),
            1.5
        );
    }
    let extreme = OutputTransformSettings::raw(Some(f32::MIN_POSITIVE));
    assert!(extreme.base_exposure_ev(ProcessVersion::V3) <= 6.0);
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn retained_bayer_version_switches_match_fresh_development_and_guidance() {
    let gpu = GpuContext::new().expect("initialize GPU");
    let dimensions = ImageDimensions::new(96, 40).unwrap();
    let cfa = [0, 1, 1, 2];
    let white_balance = [1.0, 0.45, 0.72];
    let mut texels = Vec::new();
    // A neutral wedge spans distinct plateaus for one-, two- and three-channel
    // clipping. The stripes introduce real spatial structure for the guide.
    for y in 0..dimensions.height() {
        for x in 0..dimensions.width() {
            let channel = cfa[((y % 2) * 2 + x % 2) as usize] as usize;
            let light = (0.02 + 1.35 * (x as f32 / 95.0).powi(2))
                * if y / 10 % 2 == 0 { 0.93 } else { 1.0 };
            texels.extend_from_slice(&[(light / white_balance[channel]).min(1.0), 0.0, 0.0, 1.0]);
        }
    }
    let input = Input::new(
        InputImage::new(texels, dimensions, false),
        DevelopmentSource::RawBayer2x2,
        DevelopmentParameters::from_raw_bayer_2x2(
            cfa,
            [0.0; 4],
            [1.0; 4],
            [1.0; 4],
            crate::renderer::white_balance::CameraColor::working_space_camera(white_balance),
        ),
        OutputTransformSettings::raw(Some(white_balance[1])),
        SourceMetadata::default(),
    );
    let recipe = EditRecipe {
        exposure_ev: -0.75,
        highlights: -75.0,
        shadows: 45.0,
        ..Default::default()
    };
    let open = |version| {
        let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
        graph.set_input(&gpu.device, &gpu.queue, &input, version);
        graph
    };
    let render = |graph: &mut ImageProcessingGraph, version| {
        graph.set_recipe(&gpu.device, &gpu.queue, &recipe, version);
        graph
            .read_display_output(&gpu.device, &gpu.queue, &RenderSettings::default())
            .expect("read display pixels")
    };
    let mut retained = open(ProcessVersion::V2);
    let v2 = render(&mut retained, ProcessVersion::V2);
    assert_eq!(retained.base_exposure_ev(), 1.5);
    let v3 = render(&mut open(ProcessVersion::V3), ProcessVersion::V3);
    assert_ne!(v2, v3);
    assert_eq!(render(&mut retained, ProcessVersion::V3), v3);
    assert!((retained.base_exposure_ev() - (0.65 - 0.45_f32.log2())).abs() < 1e-6);
    assert_eq!(render(&mut retained, ProcessVersion::V2), v2);
    assert_eq!(retained.base_exposure_ev(), 1.5);

    retained.set_recipe(
        &gpu.device,
        &gpu.queue,
        &EditRecipe::default(),
        ProcessVersion::V3,
    );
    assert!(!retained.guidance_ready);
    assert_eq!(render(&mut retained, ProcessVersion::V3), v3);
}
