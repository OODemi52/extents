//! Independent double-precision reference and working-space GPU checks.
use super::*;
use crate::renderer::context::GpuContext;
use std::sync::mpsc;

fn install(
    gpu: &GpuContext,
    graph: &mut ImageProcessingGraph,
    w: u32,
    h: u32,
    pixels: &[[f32; 4]],
) {
    graph.development_output_texture.update(
        &gpu.device,
        &gpu.queue,
        bytemuck::cast_slice(pixels),
        w,
        h,
    );
    graph
        .adjustment_output_texture
        .resize_empty(&gpu.device, w, h);
    graph.output_texture.resize_empty(&gpu.device, w, h);
    graph.guidance_ready = false;
    graph.rebind_stages(
        &gpu.device,
        &gpu.queue,
        DevelopmentSource::Raster(crate::core::image::source::RasterEncoding::Srgb),
    );
    graph.run_from_adjustments(&gpu.device, &gpu.queue);
}

pub(super) fn read_working(
    gpu: &GpuContext,
    graph: &ImageProcessingGraph,
) -> Result<Vec<[f32; 4]>> {
    let texture = &graph.adjustment_output_texture;
    let (w, h) = (texture.width(), texture.height());
    let row = (w * 16).div_ceil(256) * 256;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Tonal Test Readback"),
        size: row as u64 * h as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: texture.texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(Some(encoder.finish()));
    let (tx, rx) = mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device.poll(wgpu::PollType::Wait)?;
    rx.recv()??;
    let bytes = buffer.slice(..).get_mapped_range();
    let mut pixels = Vec::new();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let offset = y * row as usize + x * 16;
            pixels.push(std::array::from_fn(|c| {
                f32::from_le_bytes(
                    bytes[offset + c * 4..offset + c * 4 + 4]
                        .try_into()
                        .unwrap(),
                )
            }));
        }
    }
    drop(bytes);
    buffer.unmap();
    Ok(pixels)
}

fn draw(
    gpu: &GpuContext,
    graph: &mut ImageProcessingGraph,
    r: &EditRecipe,
) -> Result<Vec<[f32; 4]>> {
    graph.set_recipe(&gpu.device, &gpu.queue, r, graph.process_version());
    read_working(gpu, graph)
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gpu_raw_base_and_manual_exposure_enter_working_light_once() -> Result<()> {
    let gpu = GpuContext::new()?;
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    let pixels = [[0.02, 0.04, 0.03, 0.5], [0.4, 0.2, 0.08, 0.75]];
    install(&gpu, &mut graph, 2, 1, &pixels);
    graph.update_output_transform(&gpu.device, &gpu.queue, 1, 0.0);
    assert_eq!(draw(&gpu, &mut graph, &EditRecipe::default())?, pixels);

    let recipe = |exposure_ev| EditRecipe {
        exposure_ev,
        ..Default::default()
    };
    graph.update_output_transform(&gpu.device, &gpu.queue, 1, 1.5);
    let working = draw(&gpu, &mut graph, &recipe(1.0))?;
    for (before, after) in pixels.iter().zip(&working) {
        for c in 0..3 {
            assert!((after[c] / before[c] - 2.5_f32.exp2()).abs() < 2e-5);
        }
        assert_eq!(after[3], before[3]);
    }
    let view = |g: &ImageProcessingGraph| {
        g.read_display_output(&gpu.device, &gpu.queue, &RenderSettings::default())
    };
    let placed = view(&graph)?;
    graph.update_output_transform(&gpu.device, &gpu.queue, 1, 0.0);
    let manual = draw(&gpu, &mut graph, &recipe(2.5))?;
    assert_eq!(working, manual);
    assert_eq!(placed, view(&graph)?);
    Ok(())
}

#[path = "scene_chroma_tests.rs"]
mod scene_chroma_tests;

fn means(input: &[f64], w: usize, h: usize, r: usize) -> Vec<f64> {
    let mut integral = vec![0.0; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0.0;
        for x in 0..w {
            row += input[y * w + x];
            integral[(y + 1) * (w + 1) + x + 1] = integral[y * (w + 1) + x + 1] + row;
        }
    }
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let (l, t, rr, b) = (
                x.saturating_sub(r),
                y.saturating_sub(r),
                (x + r + 1).min(w),
                (y + r + 1).min(h),
            );
            (integral[b * (w + 1) + rr] - integral[t * (w + 1) + rr] - integral[b * (w + 1) + l]
                + integral[t * (w + 1) + l])
                / ((rr - l) * (b - t)) as f64
        })
        .collect()
}

fn luminance(p: &[f32; 4]) -> f64 {
    0.2627 * p[0] as f64 + 0.6780 * p[1] as f64 + 0.0593 * p[2] as f64
}

fn guide_reference(pixels: &[[f32; 4]], w: usize, h: usize) -> Vec<f64> {
    let factor = w.max(h).div_ceil(1024);
    let (mw, mh) = (w.div_ceil(factor), h.div_ceil(factor));
    let radius = (w.max(h) as f64 * 0.02 / factor as f64).round().max(1.0) as usize;
    let mut source = vec![0.0; mw * mh];
    for y in 0..mh {
        for x in 0..mw {
            let mut total = 0.0;
            let mut weight = 0.0;
            for yy in y * factor..((y + 1) * factor).min(h) {
                for xx in x * factor..((x + 1) * factor).min(w) {
                    let pixel = &pixels[yy * w + xx];
                    let alpha = pixel[3].clamp(0.0, 1.0) as f64;
                    total += luminance(pixel).max(2.0f64.powi(-24)).log2() * alpha;
                    weight += alpha;
                }
            }
            source[y * mw + x] = if weight > 0.0 { total / weight } else { -24.0 };
        }
    }
    let mean = means(&source, mw, mh, radius);
    let square = means(
        &source.iter().map(|v| v * v).collect::<Vec<_>>(),
        mw,
        mh,
        radius,
    );
    let a: Vec<_> = mean
        .iter()
        .zip(square)
        .map(|(m, m2)| {
            let v = (m2 - m * m).max(0.0);
            v / (v + 0.04)
        })
        .collect();
    let b: Vec<_> = a.iter().zip(mean).map(|(a, m)| (1.0 - a) * m).collect();
    let (a, b) = (means(&a, mw, mh, radius), means(&b, mw, mh, radius));
    (0..w * h)
        .map(|i| {
            let sample = |values: &[f64]| {
                let (x, y) = (
                    ((i % w) as f64 + 0.5) / factor as f64 - 0.5,
                    ((i / w) as f64 + 0.5) / factor as f64 - 0.5,
                );
                let (xx, yy) = (x.floor() as isize, y.floor() as isize);
                let at = |dx: isize, dy: isize| {
                    values[(yy + dy).clamp(0, mh as isize - 1) as usize * mw
                        + (xx + dx).clamp(0, mw as isize - 1) as usize]
                };
                let (fx, fy) = (x - x.floor(), y - y.floor());
                (at(0, 0) * (1.0 - fx) + at(1, 0) * fx) * (1.0 - fy)
                    + (at(0, 1) * (1.0 - fx) + at(1, 1) * fx) * fy
            };
            sample(&a) * luminance(&pixels[i]).max(2.0f64.powi(-24)).log2() + sample(&b)
        })
        .collect()
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gpu_photographic_guidance_matches_reference_and_invalidates_on_source_change() -> Result<()> {
    let gpu = GpuContext::new()?;
    for w in [65usize, 1031] {
        let h = 17;
        let mut pixels: Vec<[f32; 4]> = (0..w * h)
            .map(|i| {
                let x = i % w;
                let y = if x == 0 {
                    0.0
                } else if x < w / 2 {
                    0.003
                } else {
                    0.4
                };
                let texture = 1.0 + 0.04 * ((i % 7) as f32 - 3.0);
                [y * 1.3 * texture, y * 0.8 * texture, y * 0.6 * texture, 0.6]
            })
            .collect();
        let guide = guide_reference(&pixels, w, h);
        let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
        install(&gpu, &mut graph, w as u32, h as u32, &pixels);
        graph.update_output_transform(&gpu.device, &gpu.queue, 0, 1.5);
        let recipe = EditRecipe {
            shadows: 70.0,
            highlights: -60.0,
            ..Default::default()
        };
        let output = draw(&gpu, &mut graph, &recipe)?;
        for (i, (actual, input)) in output.iter().zip(&pixels).enumerate() {
            let z = guide[i] + 1.5 - 0.18f64.log2();
            let shadow = 1.0 - smooth(-4.5, 0.5, z);
            let highlight = smooth(0.0, 3.5, z) * (1.0 - smooth(3.5, 7.75, z));
            let ev = 2.6 * 0.7 * shadow - 2.0 * 0.6 * highlight;
            let gain = (1.5 + ev).exp2();
            for c in 0..3 {
                let expected = input[c] as f64 * gain;
                assert!(
                    (actual[c] as f64 - expected).abs() < 0.003 * expected.abs() + 2e-6,
                    "pixel {i}: {actual:?}, channel {c} expected {expected}"
                );
            }
            assert_eq!(actual[3], input[3]);
        }
        assert!(graph.guidance_ready);
        let changed = EditRecipe {
            exposure_ev: 1.0,
            ..recipe.clone()
        };
        let cached = draw(&gpu, &mut graph, &changed)?;
        let mut fresh = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
        install(&gpu, &mut fresh, w as u32, h as u32, &pixels);
        fresh.update_output_transform(&gpu.device, &gpu.queue, 0, 1.5);
        assert_eq!(cached, draw(&gpu, &mut fresh, &changed)?);
        let neutral = draw(&gpu, &mut graph, &EditRecipe::default())?;
        assert_eq!(neutral, draw(&gpu, &mut fresh, &EditRecipe::default())?);
        for pixel in &mut pixels {
            for c in &mut pixel[..3] {
                *c *= 0.3;
            }
        }
        install(&gpu, &mut graph, w as u32, h as u32, &pixels);
        install(&gpu, &mut fresh, w as u32, h as u32, &pixels);
        let updated = draw(&gpu, &mut graph, &changed)?;
        assert_ne!(updated, cached);
        assert_eq!(updated, draw(&gpu, &mut fresh, &changed)?);
    }
    Ok(())
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gpu_photographic_controls_preserve_black_order_and_channel_ratios() {
    let gpu = GpuContext::new().expect("create GPU context");
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    let mut ramp = vec![[0.0, 0.0, 0.0, 0.37]];
    for i in 0..1024 {
        let level = 0.18 * 2.0f32.powf(-16.0 + i as f32 * 28.0 / 1023.0);
        ramp.push([1.25 * level, level, 0.7 * level, 0.37]);
    }
    install(&gpu, &mut graph, ramp.len() as u32, 1, &ramp);
    graph.update_output_transform(&gpu.device, &gpu.queue, 1, 1.5);
    for mask in 0..32 {
        let endpoint = |bit: u32| {
            if mask & (1u32 << bit) == 0 {
                -100.0
            } else {
                100.0
            }
        };
        let recipe = EditRecipe {
            contrast: endpoint(0),
            highlights: endpoint(1),
            shadows: endpoint(2),
            whites: endpoint(3),
            blacks: endpoint(4),
            ..Default::default()
        };
        let output = draw(&gpu, &mut graph, &recipe).expect("read adjusted ramp");
        assert_eq!(output[0], ramp[0], "{recipe:?}");
        for pair in output.windows(2) {
            let p = pair[1];
            assert!(
                p[1].is_finite() && p[1] > pair[0][1],
                "ramp reversal for {recipe:?} at {pair:?}"
            );
            assert!((p[0] / p[1] - 1.25).abs() < 2e-5);
            assert!((p[2] / p[1] - 0.7).abs() < 2e-5);
            assert_eq!(p[3], 0.37);
        }
    }

    let probe = [0.0, 0.18 / 4096.0, 0.09, 0.18, 0.36, 4.0].map(|y| [y, y, y, 1.0]);
    install(&gpu, &mut graph, probe.len() as u32, 1, &probe);
    graph.update_output_transform(&gpu.device, &gpu.queue, 1, 0.0);
    let adjusted = draw(
        &gpu,
        &mut graph,
        &EditRecipe {
            contrast: -100.0,
            ..Default::default()
        },
    )
    .expect("read low-contrast probe");
    assert!(adjusted[1][0] < 1.5 * probe[1][0]);
    assert!(adjusted[2][0] > 1.4 * probe[2][0] && adjusted[4][0] < 0.76 * probe[4][0]);
    assert!((adjusted[3][0] - 0.18).abs() < 1e-6);
    let black = draw(
        &gpu,
        &mut graph,
        &EditRecipe {
            blacks: 50.0,
            ..Default::default()
        },
    )
    .expect("read positive Blacks probe");
    assert_eq!(black[0], probe[0]);
    assert!((black[1][0] / probe[1][0] - 2.0).abs() < 1e-5);
    assert_eq!(&black[3..], &probe[3..]);

    for ev in [-140.0, 126.0] {
        let recipe = EditRecipe {
            exposure_ev: ev,
            ..Default::default()
        };
        recipe.validate().expect("valid extended exposure");
        let working = draw(&gpu, &mut graph, &recipe).expect("read extreme exposure");
        assert!(working.iter().flatten().all(|v| v.is_finite()));
        assert_eq!(working[0], probe[0]);
        let image = graph
            .read_display_output(&gpu.device, &gpu.queue, &RenderSettings::default())
            .expect("read extreme display output");
        let expected = if ev < 0.0 { 0 } else { 255 };
        assert_eq!(image.get_pixel(5, 0).0, [expected, expected, expected, 255]);
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn positive_blacks_opens_deep_shadows_and_preserves_spacing_between_stops() {
    let gpu = GpuContext::new().expect("create GPU context");
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    let pixels: Vec<_> = (0..=72)
        .map(|i| {
            let y = 0.18 * (-8.0 + i as f32 / 8.0).exp2();
            [y, y, y, 1.0]
        })
        .collect();
    install(&gpu, &mut graph, pixels.len() as u32, 1, &pixels);
    for base_recipe in [
        EditRecipe::default(),
        EditRecipe {
            exposure_ev: -0.5,
            contrast: 30.0,
            shadows: 55.0,
            ..Default::default()
        },
    ] {
        let before = draw(&gpu, &mut graph, &base_recipe).expect("read reference gray ramp");
        for blacks in [50.0, 100.0] {
            let recipe = EditRecipe {
                blacks,
                ..base_recipe.clone()
            };
            let after = draw(&gpu, &mut graph, &recipe).expect("read lifted gray ramp");
            for (original, edited) in before.windows(2).zip(after.windows(2)) {
                let spacing = (original[1][0] / original[0][0]).log2();
                let lifted_spacing = (edited[1][0] / edited[0][0]).log2();
                assert!(
                    lifted_spacing >= (1.0 - 0.52 * blacks / 100.0) * spacing,
                    "{recipe:?}: {original:?} -> {edited:?}"
                );
            }
            if base_recipe == EditRecipe::default() {
                // Retain the intended amount of lift at -8 and -3 stops,
                // independently of the spacing requirement.
                let gain_at = |i: usize| (after[i][0] / before[i][0]).log2();
                assert!((gain_at(0) - 2.0 * blacks / 100.0).abs() < 1e-5);
                assert!((gain_at(40) - blacks / 100.0).abs() < 1e-5);
                assert_eq!(after[64..], before[64..]);
            }
        }
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gpu_guided_photographic_gains_preserve_detail_at_a_light_dark_edge() {
    let gpu = GpuContext::new().expect("create GPU context");
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    let width = 128usize;
    let height = 17usize;
    let pixels: Vec<_> = (0..width * height)
        .map(|i| {
            let x = i % width;
            let level = if x < width / 2 { 0.025 } else { 1.2 };
            let y = level * if x % 2 == 0 { 0.97 } else { 1.03 };
            [y, y, y, 0.6]
        })
        .collect();
    install(&gpu, &mut graph, width as u32, height as u32, &pixels);
    let recipe = EditRecipe {
        shadows: 100.0,
        highlights: -100.0,
        ..Default::default()
    };
    let result = draw(&gpu, &mut graph, &recipe).expect("read textured edge");
    let at = |x: usize| result[8 * width + x][0];
    assert!(at(32) > 3.0 * pixels[32][0]);
    assert!(at(96) < 0.4 * pixels[96][0]);
    for x in 2..width - 2 {
        let reference = if x < width / 2 { 32 } else { 96 } + x % 2;
        assert!(
            (at(x) / at(reference) - 1.0).abs() < 0.035,
            "edge halo at {x}"
        );
    }
    for x in [30, 94] {
        assert!(at(x + 1) / at(x) > 1.045, "fine texture lost at {x}");
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn gpu_photographic_display_retains_bright_color_and_orders_hdr_grays() {
    let gpu = GpuContext::new().expect("create GPU context");
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    let mut samples = [0.0, 0.18, 1.0, 4.0, 8.0, 16.0]
        .map(|y| [y, y, y, 0.5])
        .to_vec();
    let working = |[r, g, b]: [f32; 3]| {
        [
            0.627404 * r + 0.329283 * g + 0.043313 * b,
            0.069097 * r + 0.919540 * g + 0.011362 * b,
            0.016391 * r + 0.088013 * g + 0.895595 * b,
            0.5,
        ]
    };
    samples.push(working([2.0, 0.7, 0.18]));
    samples.push(working([0.2, 1.0, 3.0]));
    // Measured illumination on the yellow material and its unclipped seam glint.
    samples.push(working([0.886, 0.477, -0.046]));
    samples.push(working([1.056, 0.559, -0.066]));
    install(&gpu, &mut graph, samples.len() as u32, 1, &samples);
    graph.update_output_transform(&gpu.device, &gpu.queue, 1, 0.0);
    let settings = RenderSettings::default();
    graph.set_recipe(
        &gpu.device,
        &gpu.queue,
        &EditRecipe::default(),
        ProcessVersion::V1,
    );
    let current = graph
        .read_display_output(&gpu.device, &gpu.queue, &settings)
        .expect("read display colors");
    let gray = |x: u32| current.get_pixel(x, 0)[1];
    assert_eq!(gray(0), 0);
    assert!(gray(1).abs_diff(141) <= 2);
    assert!((230..=238).contains(&gray(2)));
    for x in 1..=5 {
        assert!(gray(x) > gray(x - 1));
    }
    for (x, hi, lo) in [(6, 0, 2), (7, 2, 0)] {
        let p = current.get_pixel(x, 0);
        assert!(p[hi] > p[lo].saturating_add(50), "bright color {p:?}");
        assert_eq!(p[3], 128);
    }
    // Chroma direction in linear sRGB survives both the tone and gamut operations.
    let linear = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b, _] = current.get_pixel(6, 0).0.map(linear);
    assert!(((g - b) / (r - b) - (0.7 - 0.18) / (2.0 - 0.18)).abs() < 0.02);
    let material = current.get_pixel(8, 0);
    let reflection = current.get_pixel(9, 0);
    assert!(reflection[2].saturating_sub(material[2]) > 40);
    let display_y =
        |p: &image::Rgba<u8>| 0.2126 * linear(p[0]) + 0.7152 * linear(p[1]) + 0.0722 * linear(p[2]);
    assert!(display_y(reflection) > 1.055 * display_y(material));
}
