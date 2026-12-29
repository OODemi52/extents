use super::viewport::Viewport;

/// Shader transform values derived from the current viewer.
///
/// This is the CPU-side shape passed into the display transform uniform after
/// viewport placement, fit scale, user pan/zoom, and checkerboard state are resolved.
pub(super) struct ViewerTransform {
    pub(super) scale: f32,
    pub(super) offset_x: f32,
    pub(super) offset_y: f32,
    pub(super) checkerboard_enabled: f32,
}

/// Interactive image-view model independent of GPU resource ownership.
///
/// The viewer tracks the logical interaction viewport, user pan/zoom values,
/// image fit scale, and display-only toggles. It can then derive the normalized
/// transform values consumed by the display shader.
pub(super) struct Viewer {
    viewport: Viewport,
    user_scale: f32,
    user_offset_x: f32,
    user_offset_y: f32,
    checkerboard_enabled: f32,
    image_quad_scale_x: f32,
    image_quad_scale_y: f32,
    // Manual scale and pan are relative to the viewport at the gesture.
    // Resizing can constrain the visible pan without changing that intent.
    manual_size: Option<[u32; 2]>,
}

impl Viewer {
    /// Creates a viewer with a viewport matching the initial window size.
    pub(super) fn new(window_width: u32, window_height: u32) -> Self {
        Self {
            viewport: Viewport::new(0, 0, window_width, window_height),
            user_scale: 1.0,
            user_offset_x: 0.0,
            user_offset_y: 0.0,
            checkerboard_enabled: 0.0,
            image_quad_scale_x: 1.0,
            image_quad_scale_y: 1.0,
            manual_size: None,
        }
    }

    /// Returns true when the current interaction viewport can be used for placement.
    pub(super) fn has_valid_viewport(&self) -> bool {
        self.viewport.is_valid()
    }

    /// Updates the logical interaction viewport from frontend layout coordinates.
    pub(super) fn update_viewport(&mut self, viewport: Viewport) -> bool {
        let changed = self.viewport != viewport;
        self.viewport = viewport;
        changed
    }

    /// Stores the latest user pan/zoom transform values.
    pub(super) fn update_user_transform(
        &mut self,
        scale: f32,
        offset_x: f32,
        offset_y: f32,
        manual_size: Option<[u32; 2]>,
    ) -> bool {
        let manual_size = manual_size.filter(|size| !size.contains(&0));
        let changed = (
            self.user_scale,
            self.user_offset_x,
            self.user_offset_y,
            self.manual_size,
        ) != (scale, offset_x, offset_y, manual_size);
        self.manual_size = manual_size;
        self.user_scale = scale;
        self.user_offset_x = offset_x;
        self.user_offset_y = offset_y;
        changed
    }

    /// Stores whether transparent images should draw over the checkerboard background.
    pub(super) fn set_checkerboard_enabled(&mut self, enabled: bool) -> bool {
        let value = if enabled { 1.0 } else { 0.0 };

        if (self.checkerboard_enabled - value).abs() < f32::EPSILON {
            return false;
        }

        self.checkerboard_enabled = value;

        true
    }

    /// Stores the current image-quad scale generated from image and surface aspect ratios.
    pub(super) fn update_image_quad_scale(&mut self, scale_x: f32, scale_y: f32) {
        self.image_quad_scale_x = scale_x;
        self.image_quad_scale_y = scale_y;
    }

    /// Resolves the display-shader transform for the current viewer and surface state.
    pub(super) fn transform_for_surface(
        &self,
        surface_width: u32,
        surface_height: u32,
    ) -> Option<ViewerTransform> {
        if surface_width == 0 || surface_height == 0 || !self.viewport.is_valid() {
            return None;
        }

        let surface_width = surface_width as f32;
        let surface_height = surface_height as f32;

        let viewport_center_x = self.viewport.x as f32 + self.viewport.width as f32 / 2.0;
        let viewport_center_y = self.viewport.y as f32 + self.viewport.height as f32 / 2.0;

        let [width, height] = self
            .manual_size
            .unwrap_or([self.viewport.width, self.viewport.height]);
        let fit_x = (width as f32 / surface_width) / self.image_quad_scale_x.max(f32::EPSILON);
        let fit_y = (height as f32 / surface_height) / self.image_quad_scale_y.max(f32::EPSILON);
        let scale = self.user_scale * fit_x.min(fit_y);

        // In normalized device coordinates a full viewport spans two units.
        // Center each axis that fits. Otherwise allow pan up to the photo edge.
        let pan = |offset: f32, basis: u32, visible: u32, surface: f32, quad: f32| {
            let requested = offset * (basis as f32 / surface);
            if self.manual_size.is_none() {
                return requested;
            }
            let limit = (scale * quad - visible as f32 / surface).max(0.0);
            requested.clamp(-limit, limit)
        };
        let ndc_center_x = (viewport_center_x / surface_width) * 2.0 - 1.0;
        let ndc_center_y = 1.0 - (viewport_center_y / surface_height) * 2.0;

        Some(ViewerTransform {
            scale,
            offset_x: ndc_center_x
                + pan(
                    self.user_offset_x,
                    width,
                    self.viewport.width,
                    surface_width,
                    self.image_quad_scale_x,
                ),
            offset_y: ndc_center_y
                + pan(
                    self.user_offset_y,
                    height,
                    self.viewport.height,
                    surface_height,
                    self.image_quad_scale_y,
                ),
            checkerboard_enabled: self.checkerboard_enabled,
        })
    }

    /// The placement can be staged before the corresponding draw.
    /// A neutral pick must never combine the new viewport with the old fit.
    pub(super) fn pick_pixel(
        &self,
        x: f32,
        y: f32,
        surface: [u32; 2],
        image: [u32; 2],
        presentation_pending: bool,
    ) -> anyhow::Result<[u32; 2]> {
        anyhow::ensure!(
            !presentation_pending,
            "The photo is moving. Pick a neutral point again when it stops."
        );
        self.source_pixel_at(x, y, surface, image)
            .ok_or_else(|| anyhow::anyhow!("Choose a point inside the photo."))
    }

    /// Inverts the displayed quad in physical window pixels. Uploaded textures already
    /// include the source crop and orientation, so these indices address the shown image.
    pub(super) fn source_pixel_at(
        &self,
        x: f32,
        y: f32,
        surface: [u32; 2],
        image: [u32; 2],
    ) -> Option<[u32; 2]> {
        let view = self.viewport;
        if image.contains(&0)
            || x < view.x as f32
            || y < view.y as f32
            || x >= view.x as f32 + view.width as f32
            || y >= view.y as f32 + view.height as f32
        {
            return None;
        }
        let transform = match self.transform_for_surface(surface[0], surface[1]) {
            Some(transform) => transform,
            None => return None,
        };
        let ndc_x = 2.0 * x / surface[0] as f32 - 1.0;
        let ndc_y = 1.0 - 2.0 * y / surface[1] as f32;
        let u =
            0.5 + (ndc_x - transform.offset_x) / (2.0 * transform.scale * self.image_quad_scale_x);
        let v =
            0.5 - (ndc_y - transform.offset_y) / (2.0 * transform.scale * self.image_quad_scale_y);
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        Some([(u * image[0] as f32) as u32, (v * image[1] as f32) as u32])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Read the displayed center and extents back from the shader uniform.
    fn placement(viewer: &Viewer, w: u32, h: u32) -> [f32; 4] {
        let t = viewer.transform_for_surface(w, h).unwrap();
        [
            (t.offset_x + 1.0) * w as f32 / 2.0,
            (1.0 - t.offset_y) * h as f32 / 2.0,
            t.scale * viewer.image_quad_scale_x * w as f32,
            t.scale * viewer.image_quad_scale_y * h as f32,
        ]
    }

    fn check(actual: [f32; 4], expected: [f32; 4]) {
        for (a, b) in actual.iter().zip(expected) {
            assert!((a - b).abs() < 0.001, "{actual:?} != {expected:?}");
        }
    }

    #[test]
    fn below_fit_zoom_stays_visible_through_adjustments_resize_and_texture_arrival() {
        let mut viewer = Viewer::new(2586, 1574);
        let scale = 0.97 * 0.9_f32.powi(10);
        viewer.update_user_transform(scale, 0.0, 0.0, Some([1914, 1150]));
        let width = 1150.0 * 1.6 * scale;
        assert_eq!(width.round(), 622.0);
        for (w, h, visible) in [
            (2586, 1574, 1914),
            (1874, 1200, 1202),
            (1874, 1200, 714),
            (2586, 1574, 1914),
        ] {
            viewer.update_viewport(Viewport::new(560, 112, visible, h - 424));
            // The first texture can arrive after the panel has already moved.
            let aspect = w as f32 / h as f32;
            viewer.update_image_quad_scale((1.6 / aspect).min(1.0), (aspect / 1.6).min(1.0));
            let x = 560.0 + visible as f32 / 2.0;
            let y = h as f32 / 2.0 - 100.0;
            check(placement(&viewer, w, h), [x, y, width, width / 1.6]);
            assert_eq!(
                viewer
                    .pick_pixel(x + 0.1, y + 0.1, [w, h], [1280, 800], false)
                    .unwrap(),
                [640, 400]
            );
            assert!(viewer
                .pick_pixel(562.0, y, [w, h], [1280, 800], false)
                .is_err());
        }
    }

    #[test]
    fn mixed_axes_preserve_subject_and_recover_pan_across_the_fit_threshold() {
        let mut viewer = Viewer::new(1600, 1000);
        viewer.update_image_quad_scale(1.0, 1.0);
        // A 960x600 photo, deliberately shifted right 80 and up 25.
        viewer.update_user_transform(1.5, 0.25, 0.1, Some([640, 500]));
        for width in [640, 800, 900, 959, 960, 961, 1180, 960, 810, 640] {
            let x = 100.0 + width as f32 * 0.5;
            viewer.update_viewport(Viewport::new(100, 100, width, 500));
            let pan = ((960.0 - width as f32) * 0.5).clamp(0.0, 80.0);
            check(
                placement(&viewer, 1600, 1000),
                [x + pan, 325.0, 960.0, 600.0],
            );
            let pick = viewer
                .pick_pixel(x + 0.1, 350.1, [1600, 1000], [960, 600], false)
                .unwrap();
            assert_eq!(pick, [(480.1 - pan) as u32, 325]);
        }
        // A tall opening constrains Y independently of X.
        viewer.update_viewport(Viewport::new(40, 70, 640, 720));
        check(placement(&viewer, 1600, 1000), [440.0, 430.0, 960.0, 600.0]);
        viewer.update_viewport(Viewport::new(100, 100, 640, 500));
        check(placement(&viewer, 1600, 1000), [500.0, 325.0, 960.0, 600.0]);
    }

    #[test]
    fn picks_follow_the_clamped_photo_edge_and_fit_uses_the_current_view() {
        let mut viewer = Viewer::new(1600, 1000);
        viewer.update_viewport(Viewport::new(200, 100, 800, 500));
        viewer.update_user_transform(3.0, 8.0, -6.0, Some([800, 500]));
        check(
            placement(&viewer, 1600, 1000),
            [1400.0, 850.0, 2400.0, 1500.0],
        );
        let pick = |v: &Viewer| {
            v.pick_pixel(200.5, 100.5, [1600, 1000], [2400, 1500], false)
                .unwrap()
        };
        assert_eq!(pick(&viewer), [0, 0]);
        viewer.update_user_transform(3.0, 1.97, -2.0, Some([800, 500]));
        assert_eq!(pick(&viewer), [12, 0]);
        viewer.update_viewport(Viewport::new(40, 100, 1120, 800));
        viewer.update_user_transform(0.97, 0.0, 0.0, None);
        check(
            placement(&viewer, 1600, 1000),
            [600.0, 500.0, 1086.4, 679.0],
        );
    }

    #[test]
    fn neutral_pick_retries_while_the_panel_draw_is_pending() {
        let mut viewer = Viewer::new(1280, 800);
        let pick = |viewer: &Viewer, pending| {
            viewer.pick_pixel(860.0, 350.0, [1280, 800], [2000, 1000], pending)
        };
        viewer.update_viewport(Viewport::new(280, 56, 700, 588));
        viewer.update_image_quad_scale(1.0, 0.8);
        viewer.update_user_transform(0.97, 0.0, 0.0, None);
        assert_eq!(pick(&viewer, false).unwrap(), [1677, 500]);

        // Stage closing Adjustments and hold the draw until after the click.
        viewer.update_viewport(Viewport::new(280, 56, 944, 588));
        assert!(pick(&viewer, true).is_err());
        assert_eq!(pick(&viewer, false).unwrap(), [1235, 500]);
    }

    #[test]
    fn picker_inverts_fit_zoom_pan_and_excludes_letterbox_and_panels() {
        let mut viewer = Viewer::new(1000, 800);
        viewer.update_viewport(Viewport::new(100, 150, 800, 500));
        viewer.update_image_quad_scale(1.0, 0.625); // 2:1 image on a 1.25:1 surface
        let pixel = |v: &Viewer, x, y| v.source_pixel_at(x, y, [1000, 800], [2000, 1000]);
        assert_eq!(pixel(&viewer, 500.0, 400.0), Some([1000, 500]));
        assert_eq!(pixel(&viewer, 500.0, 180.0), None);
        viewer.update_user_transform(2.0, 0.25, -0.4, Some([800, 500]));
        assert_eq!(pixel(&viewer, 600.3, 500.3), Some([1000, 500]));
        assert_eq!(pixel(&viewer, 800.3, 300.3), Some([1250, 250]));
        assert_eq!(pixel(&viewer, 920.0, 500.0), None);
        assert_eq!(pixel(&viewer, f32::NAN, 500.0), None);
    }
}
