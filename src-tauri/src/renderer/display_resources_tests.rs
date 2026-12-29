use super::context::GpuContext;
use super::display_resources::DisplayResources;
use super::output::{read_output_image, RenderSettings};
use super::texture::{ImageTexture, DISPLAY_TEXTURE_FORMAT};
use super::viewer::Viewer;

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
    viewer.update_viewport(4.0, 2.0, 4.0, 4.0);
    viewer.update_image_quad_scale(sx, sy);
    viewer.update_fit_scale(12, 10);

    for (zoom, red_under_filmstrip) in [(1.0, 0), (4.0, 255)] {
        viewer.update_user_transform(zoom, 0.0, 0.0);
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
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        display.draw(&mut pass);
    }
    gpu.queue.submit([encoder.finish()]);
}
