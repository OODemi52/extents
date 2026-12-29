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
    fit_scale: f32,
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
            fit_scale: 1.0,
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
    ) -> bool {
        let changed = (self.user_scale, self.user_offset_x, self.user_offset_y)
            != (scale, offset_x, offset_y);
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

    /// Recomputes how much the image quad should scale to fit the interaction viewport.
    pub(super) fn update_fit_scale(&mut self, surface_width: u32, surface_height: u32) {
        if surface_width == 0
            || surface_height == 0
            || self.viewport.width == 0
            || self.viewport.height == 0
        {
            self.fit_scale = 1.0;
            return;
        }

        let surface_width = surface_width as f32;
        let surface_height = surface_height as f32;

        let scale_from_width = (self.viewport.width as f32 / surface_width)
            / self.image_quad_scale_x.max(f32::EPSILON);

        let scale_from_height = (self.viewport.height as f32 / surface_height)
            / self.image_quad_scale_y.max(f32::EPSILON);

        self.fit_scale = scale_from_width.min(scale_from_height);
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

        let viewport_fraction_x = self.viewport.width as f32 / surface_width;
        let viewport_fraction_y = self.viewport.height as f32 / surface_height;

        let ndc_center_x = (viewport_center_x / surface_width) * 2.0 - 1.0;
        let ndc_center_y = 1.0 - (viewport_center_y / surface_height) * 2.0;

        Some(ViewerTransform {
            scale: self.user_scale * self.fit_scale,
            offset_x: ndc_center_x + self.user_offset_x * viewport_fraction_x,
            offset_y: ndc_center_y + self.user_offset_y * viewport_fraction_y,
            checkerboard_enabled: self.checkerboard_enabled,
        })
    }

    /// The placement is staged before the draw recomputes the fitted quad.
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

    #[test]
    fn neutral_pick_retries_while_the_panel_draw_is_pending() {
        let mut viewer = Viewer::new(1280, 800);
        let pick = |viewer: &Viewer, pending| {
            viewer.pick_pixel(860.0, 350.0, [1280, 800], [2000, 1000], pending)
        };
        viewer.update_viewport(Viewport::new(280, 56, 700, 588));
        viewer.update_image_quad_scale(1.0, 0.8);
        viewer.update_user_transform(0.97, 0.0, 0.0);
        viewer.update_fit_scale(1280, 800);
        assert_eq!(pick(&viewer, false).unwrap(), [1677, 500]);

        // Stage closing Adjustments and hold the draw until after the click.
        viewer.update_viewport(Viewport::new(280, 56, 944, 588));
        assert!(pick(&viewer, true).is_err());
        viewer.update_fit_scale(1280, 800);
        assert_eq!(pick(&viewer, false).unwrap(), [1235, 500]);
    }

    #[test]
    fn picker_inverts_fit_zoom_pan_and_excludes_letterbox_and_panels() {
        let mut viewer = Viewer::new(1000, 800);
        viewer.update_viewport(Viewport::new(100, 150, 800, 500));
        viewer.update_image_quad_scale(1.0, 0.625); // 2:1 image on a 1.25:1 surface
        viewer.update_fit_scale(1000, 800);
        let pixel = |v: &Viewer, x, y| v.source_pixel_at(x, y, [1000, 800], [2000, 1000]);
        assert_eq!(pixel(&viewer, 500.0, 400.0), Some([1000, 500]));
        assert_eq!(pixel(&viewer, 500.0, 180.0), None);
        viewer.update_user_transform(2.0, 0.25, -0.4);
        assert_eq!(pixel(&viewer, 600.3, 500.3), Some([1000, 500]));
        assert_eq!(pixel(&viewer, 800.3, 300.3), Some([1250, 250]));
        assert_eq!(pixel(&viewer, 920.0, 500.0), None);
        assert_eq!(pixel(&viewer, f32::NAN, 500.0), None);
    }
}
