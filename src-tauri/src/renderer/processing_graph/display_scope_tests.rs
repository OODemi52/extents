use super::*;
use crate::renderer::context::GpuContext;
use crate::renderer::inspection::DisplayScope;
use half::f16;
use std::time::Instant;
use DisplayScopeKind::{CieUv, CieXy, Histogram, Vectorscope, Waveform};

fn capture(
    gpu: &GpuContext,
    graph: &mut ImageProcessingGraph,
    kind: DisplayScopeKind,
) -> Result<DisplayScope> {
    graph
        .enqueue_display_scope(&gpu.device, &gpu.queue, "fixture", kind)
        .finish()
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn display_scope_histogram_agrees_with_every_finite_sdr_half_code() -> Result<()> {
    let gpu = GpuContext::new()?;
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    let size = (259, 61); // Partial workgroups on both axes.
    let levels = u32::from(f16::ONE.to_bits()) + 1;
    let half_value = |n: u32| f16::from_bits((n % levels) as u16).to_f32();
    let mut pixels = vec![];
    for i in 0..size.0 * size.1 {
        pixels.push([
            half_value(i),
            half_value(i + 2951),
            half_value(i + 5000),
            0.25,
        ]);
    }
    pixels[levels as usize] = [f32::NAN, 0.3, 0.8, 1.0];
    pixels[levels as usize + 1] = [0.7, f32::INFINITY, 0.8, 1.0];
    pixels[levels as usize + 2] = [0.7, 0.3, 0.8, 0.0];
    graph.output_texture.update(
        &gpu.device,
        &gpu.queue,
        bytemuck::cast_slice(&pixels),
        size.0,
        size.1,
    );
    assert!(graph.display_scopes.is_empty());
    let output = graph.read_display_output(&gpu.device, &gpu.queue, &RenderSettings::default())?;
    let mut expected = vec![0u32; 1024];
    for (original, pixel) in pixels.iter().zip(output.pixels()) {
        if original[3] <= 0.0 || !original.iter().all(|v| v.is_finite()) {
            continue;
        }
        let [r, g, b, _] = pixel.0.map(u32::from);
        let y = (2126 * r + 7152 * g + 722 * b + 5000) / 10000;
        for (plane, level) in [r, g, b, y].into_iter().enumerate() {
            expected[plane * 256 + level as usize] += 1;
        }
    }
    for _ in 0..2 {
        let scope = capture(&gpu, &mut graph, Histogram)?;
        assert_eq!((scope.sample_width, scope.sample_height), size);
        assert_eq!((scope.bin_width, scope.bin_height), (256, 1));
        assert_eq!(scope.counts, expected);
    }
    assert_eq!(graph.display_scopes.len(), 1);
    Ok(())
}

fn point_count(scope: &DisplayScope, x: f64, y: f64) -> u32 {
    let bin = |v: f64| (v * 128.0).floor().clamp(0.0, 127.0) as i32;
    // Several exact primaries lie on a bin edge. Either side is within one density bin.
    let mut n = 0;
    for row in (bin(y) - 1).max(0)..=(bin(y) + 1).min(127) {
        for col in (bin(x) - 1).max(0)..=(bin(x) + 1).min(127) {
            n += scope.counts[(row * 128 + col) as usize];
        }
    }
    n
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn display_scopes_place_the_gray_ramp_and_color_primaries() -> Result<()> {
    let gpu = GpuContext::new()?;
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    let mut pixels: Vec<[f32; 4]> = (0..128)
        .map(|x| {
            let code = (2 * x) as f32 / 255.0;
            let light = if code <= 0.04045 {
                code / 12.92
            } else {
                ((code + 0.055) / 1.055).powf(2.4)
            };
            [light, light, light, 0.5]
        })
        .collect();
    let primaries = [[1., 0., 0., 1.], [0., 1., 0., 1.], [0., 0., 1., 1.]];
    pixels.extend((0..128).map(|x| {
        if x < 126 {
            primaries[x / 42]
        } else {
            [1., 0., 0., 0.]
        }
    }));
    graph.output_texture.update(
        &gpu.device,
        &gpu.queue,
        bytemuck::cast_slice(&pixels),
        128,
        2,
    );
    let wave = capture(&gpu, &mut graph, Waveform)?;
    let plane = 128 * 128;
    assert_eq!((wave.bin_width, wave.bin_height), (128, 128));
    for ch in 0..4 {
        let counts = &wave.counts[ch * plane..(ch + 1) * plane];
        assert_eq!(counts.iter().sum::<u32>(), 254);
        for x in 0..128 {
            let primary_row = if x >= 126 {
                None
            } else {
                Some(if ch == 3 {
                    [27, 91, 9][x / 42]
                } else if ch == x / 42 {
                    127
                } else {
                    0
                })
            };
            assert_eq!(counts[x * 128 + x], 1 + u32::from(primary_row == Some(x)));
            if let Some(y) = primary_row {
                assert_eq!(counts[y * 128 + x], 1 + u32::from(y == x));
            }
        }
    }
    let vector = capture(&gpu, &mut graph, Vectorscope)?;
    assert_eq!(vector.counts.iter().sum::<u32>(), 254);
    assert_eq!(vector.counts[64 * 128 + 64], 128);
    for (cb, cr) in [(-0.11457, 0.5), (-0.38543, -0.45415), (0.5, -0.04585)] {
        assert_eq!(point_count(&vector, 0.5 + cb, 0.5 + cr), 42);
    }
    for kind in [CieXy, CieUv] {
        let cie = capture(&gpu, &mut graph, kind)?;
        assert_eq!(cie.counts.iter().sum::<u32>(), 253); // Black has no chromaticity.
        for (x, y, n) in [
            (0.64, 0.33, 42),
            (0.30, 0.60, 42),
            (0.15, 0.06, 42),
            (0.3127, 0.3290, 127),
        ] {
            let (u, v) = if kind == CieXy {
                (x / 0.8, y / 0.9)
            } else {
                let denom = -2.0 * x + 12.0 * y + 3.0;
                (4.0 * x / denom / 0.65, 9.0 * y / denom / 0.65)
            };
            assert_eq!(point_count(&cie, u, v), n, "{kind:?} near ({u}, {v})");
        }
    }
    Ok(())
}

fn fill_measurement_frame(
    gpu: &GpuContext,
    graph: &ImageProcessingGraph,
    flat: bool,
) -> Result<()> {
    let (device, queue) = (&gpu.device, &gpu.queue);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("24 MP scope measurement fixture"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
          override flat: bool;
          @group(0) @binding(0) var frame: texture_storage_2d<rgba16float, write>;
          @compute @workgroup_size(8, 8)
          fn fill(@builtin(global_invocation_id) id: vec3<u32>) {
            let size = textureDimensions(frame);
            if (any(id.xy >= size)) { return; }
            let uv = (vec2<f32>(id.xy) + vec2<f32>(0.5)) / vec2<f32>(size);
            let rgb = select(vec3<f32>(uv * uv, 0.03 + uv.x * uv.y), vec3<f32>(0.18), flat);
            textureStore(frame, vec2<i32>(id.xy), vec4<f32>(rgb, 1.0));
          }"#
            .into(),
        ),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("fill"),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: &[("flat", f64::from(u8::from(flat)))],
            ..Default::default()
        },
        cache: None,
    });
    let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(graph.output_texture.view()),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &binding, &[]);
        pass.dispatch_workgroups(
            graph.output_width().div_ceil(8),
            graph.output_height().div_ceil(8),
            1,
        );
    }
    device.poll(wgpu::PollType::wait_for(queue.submit([encoder.finish()])))?;
    Ok(())
}

#[test]
#[ignore = "uses a 24 MP GPU display texture to measure scope transfer and latency"]
fn display_scope_full_frame_reductions_have_bounded_readbacks() -> Result<()> {
    let gpu = GpuContext::new()?;
    let mut graph = ImageProcessingGraph::new(&gpu.device, &gpu.queue);
    graph.output_texture.resize_empty(&gpu.device, 6000, 4000);
    for (pattern, flat) in [("gradient", false), ("neutral", true)] {
        fill_measurement_frame(&gpu, &graph, flat)?;
        for (kind, bins, samples, planes) in [
            (Histogram, 256, 24_000_000, 4),
            (Waveform, 16384, 1024 * 1024, 4),
            (Vectorscope, 16384, 1024 * 1024, 1),
            (CieXy, 16384, 1024 * 1024, 1),
            (CieUv, 16384, 1024 * 1024, 1),
        ] {
            capture(&gpu, &mut graph, kind)?;
            let mut timings = vec![];
            let mut json_bytes = 0;
            let mut json_ms = 0.0;
            for _ in 0..5 {
                let start = Instant::now();
                let scope = capture(&gpu, &mut graph, kind)?;
                timings.push(start.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(scope.counts.len(), bins * planes);
                for counts in scope.counts.chunks_exact(bins) {
                    assert_eq!(counts.iter().sum::<u32>(), samples);
                }
                let serial = Instant::now();
                json_bytes = serde_json::to_vec(&scope)?.len();
                json_ms += serial.elapsed().as_secs_f64() * 1000.0;
            }
            timings.sort_by(f64::total_cmp);
            eprintln!("{kind:?} {pattern} 24MP GPU+map ms {timings:?}, {} readback bytes, {json_bytes} JSON bytes in {:.2} ms avg", bins * planes * 4, json_ms / 5.0);
        }
    }
    Ok(())
}
