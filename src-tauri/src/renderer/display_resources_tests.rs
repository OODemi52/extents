use super::context::GpuContext;
use super::display_resources::DisplayResources;
use super::output::{read_output_image, RenderSettings};
use super::texture::{ImageTexture, DISPLAY_TEXTURE_FORMAT};
use super::viewer::Viewer;
use super::FrameOpening;

#[test]
#[ignore = "requires a working GPU adapter"]
fn window_clipping_follows_output_codes_and_leaves_the_image_untouched() {
    let gpu = GpuContext::new().unwrap();
    let pixels: [[f32; 4]; 8] = [
        [0.00014, 0.2, 0.3, 1.0],
        [0.00016, 0.2, 0.3, 1.0],
        [0.2, 0.3, 0.995, 1.0],
        [0.2, 0.3, 0.997, 1.0],
        [0.0, 1.0, 0.3, 1.0],
        [0.0, 0.0, 0.0, 0.0],
        [0.25, 0.25, 0.25, 1.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut input = ImageTexture::new_display_output(&gpu.device, &gpu.queue);
    input.update(&gpu.device, &gpu.queue, bytemuck::cast_slice(&pixels), 8, 1);
    let mut display = DisplayResources::new(&gpu.device, DISPLAY_TEXTURE_FORMAT, input.view());
    display.update_vertices_for_surface(&gpu.queue, 8, 1, 8, 1);
    let target = window_texture(&gpu, 8, 1);
    let read = |tex| {
        read_output_image(
            &gpu.device,
            &gpu.queue,
            tex,
            8,
            1,
            &RenderSettings::default(),
        )
        .unwrap()
    };
    let original = read(input.texture());
    for (shadows, highlights) in [(false, false), (true, false), (false, true), (true, true)] {
        display.set_clipping(&gpu.queue, shadows, highlights);
        // A later pan/zoom uniform write must preserve the pinned overlay.
        display.update_transform(&gpu.queue, 1.0, 0.0, 0.0, 0.0);
        present(&gpu, &display, &target);
        let image = read(&target);
        for (x, (actual, source)) in image.pixels().zip(original.pixels()).enumerate() {
            let rgb = &source.0[..3];
            let low = shadows && source[3] > 0 && rgb.contains(&0);
            let high = highlights && source[3] > 0 && rgb.contains(&255);
            if low && (!high || x >= 4) {
                assert!(actual[2] == 255 && actual[0] < 64, "shadow {x}: {actual:?}");
            } else if high {
                assert!(
                    actual[0] == 255 && actual[2] < 64,
                    "highlight {x}: {actual:?}"
                );
            } else {
                assert_eq!(&actual.0[..3], rgb, "unmarked {x}");
            }
        }
    }
    assert_eq!(read(input.texture()), original);
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn zoom_reveals_photo_beneath_the_filmstrip_while_picking_stays_in_the_editor() {
    let gpu = GpuContext::new().unwrap();
    let mut input = ImageTexture::new_display_output(&gpu.device, &gpu.queue);
    input.update(&gpu.device, &gpu.queue, &[1.0, 0.0, 0.0, 1.0], 1, 1);
    let mut display = DisplayResources::new(&gpu.device, DISPLAY_TEXTURE_FORMAT, input.view());
    let (sx, sy) = display.update_vertices_for_surface(&gpu.queue, 12, 10, 1, 1);
    let target = window_texture(&gpu, 12, 10);
    let mut viewer = Viewer::new(12, 10);
    viewer.update_viewport(crate::renderer::Viewport::new(4, 2, 4, 4));
    viewer.update_image_quad_scale(sx, sy);

    for (zoom, red_under_filmstrip) in [(1.0, 0), (4.0, 255)] {
        viewer.update_user_transform(zoom, 0.0, 0.0, (zoom > 1.0).then_some([4, 4]));
        let t = viewer.transform_for_surface(12, 10).unwrap();
        display.update_transform(
            &gpu.queue,
            t.scale,
            t.offset_x,
            t.offset_y,
            t.checkerboard_enabled,
        );
        present(&gpu, &display, &target);
        let image = read_output_image(
            &gpu.device,
            &gpu.queue,
            &target,
            12,
            10,
            &RenderSettings::default(),
        )
        .unwrap();
        assert_eq!(image.get_pixel(6, 4).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(6, 8).0, [red_under_filmstrip, 0, 0, 255]);
        assert!(viewer.source_pixel_at(6.0, 8.0, [12, 10], [1, 1]).is_none());
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn manual_pick_matches_displayed_pixels_through_clamp_center_and_return() {
    let gpu = GpuContext::new().unwrap();
    let mut input = ImageTexture::new_display_output(&gpu.device, &gpu.queue);
    let pixels = (0..32)
        .flat_map(|i| [(i % 8) as f32 / 8.0, (i / 8) as f32 / 4.0, 0.25, 1.0])
        .collect::<Vec<_>>();
    input.update(&gpu.device, &gpu.queue, &pixels, 8, 4);
    let mut display = DisplayResources::new(&gpu.device, DISPLAY_TEXTURE_FORMAT, input.view());
    let (sx, sy) = display.update_vertices_for_surface(&gpu.queue, 16, 8, 8, 4);
    let target = window_texture(&gpu, 16, 8);
    let read = |tex, w, h| {
        read_output_image(
            &gpu.device,
            &gpu.queue,
            tex,
            w,
            h,
            &RenderSettings::default(),
        )
        .unwrap()
    };
    let source = read(input.texture(), 8, 4);
    let mut viewer = Viewer::new(16, 8);
    viewer.update_image_quad_scale(sx, sy);
    // One physical pixel per texel. Keep the left edge while the view is
    // narrow, then center the whole photo when both axes have spare room.
    viewer.update_user_transform(2.0, 1.0, 0.0, Some([4, 4]));
    for (width, left) in [(4, 2), (6, 2), (10, 3), (4, 2)] {
        viewer.update_viewport(crate::renderer::Viewport::new(2, 1, width, 6));
        let t = viewer.transform_for_surface(16, 8).unwrap();
        display.update_transform(&gpu.queue, t.scale, t.offset_x, t.offset_y, 0.0);
        present(&gpu, &display, &target);
        let frame = read(&target, 16, 8);
        for y in 1..7 {
            for x in 2..2 + width {
                let pick =
                    viewer.pick_pixel(x as f32 + 0.5, y as f32 + 0.5, [16, 8], [8, 4], false);
                if (2..6).contains(&y) && (left..left + 8).contains(&x) {
                    let [u, v] = pick.unwrap();
                    assert_eq!([u, v], [x - left, y - 2]);
                    assert_eq!(frame.get_pixel(x, y), source.get_pixel(u, v));
                } else {
                    assert!(pick.is_err());
                    assert_eq!(frame.get_pixel(x, y).0, [0, 0, 0, 255]);
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a working GPU adapter"]
fn frosted_frame_only_changes_pixels_outside_the_canvas() {
    let gpu = GpuContext::new().unwrap();
    let mut input = ImageTexture::new_display_output(&gpu.device, &gpu.queue);
    let pixels = (0..120)
        .flat_map(|i| [(i % 2) as f32, 0.25, 0.5, 1.0])
        .collect::<Vec<_>>();
    input.update(&gpu.device, &gpu.queue, &pixels, 12, 10);
    let mut display = DisplayResources::new(&gpu.device, DISPLAY_TEXTURE_FORMAT, input.view());
    display.update_vertices_for_surface(&gpu.queue, 12, 10, 12, 10);
    let target = window_texture(&gpu, 12, 10);
    let read = |tex| {
        read_output_image(
            &gpu.device,
            &gpu.queue,
            tex,
            12,
            10,
            &RenderSettings::default(),
        )
        .unwrap()
    };
    let source = read(input.texture());
    present(&gpu, &display, &target);
    let original = read(&target);
    let bounds = FrameOpening {
        rect: [3, 2, 9, 9],
        radius: 0,
    };
    display.set_opening(&gpu.queue, Some(bounds));
    display.update_transform(&gpu.queue, 1.0, 0.0, 0.0, 0.0);
    draw_window(&gpu, &display, &target, Some(bounds), false);
    let empty = read(&target);
    draw_window(&gpu, &display, &target, Some(bounds), true);
    let frosted = read(&target);
    for (x, y, pixel) in frosted.enumerate_pixels() {
        let inside = (3..9).contains(&x) && (2..9).contains(&y);
        let bg = empty.get_pixel(x, y).0;
        if inside {
            assert_eq!(pixel, original.get_pixel(x, y), "inside {x},{y}");
            assert_eq!(bg[3], 255);
            assert!(bg[0] == bg[1] && bg[0] == bg[2] && (24..=26).contains(&bg[0]));
        } else {
            assert_eq!(bg[3], 0, "outside {x},{y}");
            assert!(
                (1..255).contains(&pixel[0]),
                "softening at {x},{y}: {pixel:?}"
            );
        }
    }
    let rounded = FrameOpening {
        radius: 3,
        ..bounds
    };
    display.set_opening(&gpu.queue, Some(rounded));
    draw_window(&gpu, &display, &target, Some(rounded), false);
    let corners = read(&target);
    assert_eq!(corners.get_pixel(3, 2)[3], 0);
    assert!((1..255).contains(&corners.get_pixel(4, 2)[3]));
    // The top middle pixel center is half a pixel from the arc's axis.
    let expected = ((3.5 - 0.5f32.hypot(2.5)) * 255.0).round() as u8;
    assert!(corners.get_pixel(6, 2)[3].abs_diff(expected) <= 1);
    assert_eq!(corners.get_pixel(6, 3)[3], 255);
    draw_window(&gpu, &display, &target, Some(rounded), true);
    let photo = read(&target);
    assert_ne!(photo.get_pixel(3, 2), original.get_pixel(3, 2));
    assert_eq!(photo.get_pixel(6, 3), original.get_pixel(6, 3));

    display.set_opening(&gpu.queue, None);
    present(&gpu, &display, &target);
    assert_eq!(read(&target), original);
    assert_eq!(read(input.texture()), source);
}

fn window_texture(gpu: &GpuContext, width: u32, height: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Window presentation fixture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DISPLAY_TEXTURE_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn present(gpu: &GpuContext, display: &DisplayResources, target: &wgpu::Texture) {
    draw_window(gpu, display, target, None, true);
}

fn draw_window(
    gpu: &GpuContext,
    display: &DisplayResources,
    target: &wgpu::Texture,
    opening: Option<FrameOpening>,
    photo: bool,
) {
    let view = target.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(if opening.is_some() {
                        wgpu::Color::TRANSPARENT
                    } else {
                        wgpu::Color::BLACK
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        if let Some(bounds) = opening {
            display.draw_backdrop(&mut pass, bounds, target.width(), target.height());
        }
        if photo {
            display.draw(&mut pass);
        }
    }
    gpu.queue.submit([encoder.finish()]);
}
