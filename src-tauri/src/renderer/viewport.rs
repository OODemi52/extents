use super::FrameOpening;

/// A WebKit layout sample in physical pixels, including its reference size.
#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub struct PresentationFrame {
    pub surface: [u32; 2],
    pub opening: Option<FrameOpening>,
}

impl PresentationFrame {
    /// A native resize can precede or overtake the corresponding WebKit
    /// measurement. Preserve the measured insets, always from the same sample.
    fn extent(&self, size: u32, axis: usize, surface: [u32; 2]) -> u32 {
        surface[axis].saturating_sub(self.surface[axis].saturating_sub(size))
    }

    pub(super) fn opening_for(&self, surface: [u32; 2]) -> Option<FrameOpening> {
        let mut opening = self.opening?;
        let [left, top, right, bottom] = opening.rect;
        if left >= right || top >= bottom {
            return None;
        }
        let right = self.extent(right, 0, surface);
        let bottom = self.extent(bottom, 1, surface);
        opening.rect = [left, top, right, bottom];
        (left < right && top < bottom).then_some(opening)
    }

    pub(super) fn viewport_for(&self, view: Viewport, surface: [u32; 2], manual: bool) -> Viewport {
        // Manual zoom and offsets are expressed relative to the measured
        // viewport. Keep that basis until its replacement transform arrives.
        if manual {
            return view;
        }
        Viewport {
            width: self.extent(view.width, 0, surface),
            height: self.extent(view.height, 1, surface),
            ..view
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Viewport {
    pub(super) fn measured(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self::new(
            x.round() as u32,
            y.round() as u32,
            width.round() as u32,
            height.round() as u32,
        )
    }

    pub fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.width > 0 && self.height > 0
    }

    pub fn aspect_ratio(&self) -> f32 {
        if self.height == 0 {
            1.0
        } else {
            self.width as f32 / self.height as f32
        }
    }
}

impl Default for Viewport {
    fn default() -> Self {
        Self::new(0, 0, 900, 600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1280 x 800 points at 2x, both panels open, 112 point filmstrip.
    const DETAIL: PresentationFrame = PresentationFrame {
        surface: [2560, 1600],
        opening: Some(FrameOpening {
            rect: [560, 112, 1960, 1512],
            radius: 32,
        }),
    };

    #[test]
    fn resize_and_reversal_keep_the_opening_and_fit_in_the_same_frame() {
        let view = Viewport::new(560, 112, 1400, 1176);
        for surface in [[1800, 1200], [2880, 1800], [1920, 1270], DETAIL.surface] {
            let [w, h] = surface;
            let frame = DETAIL.opening_for(surface).unwrap();
            assert_eq!(frame.rect, [560, 112, w - 600, h - 88]);
            assert_eq!(frame.radius, 32);
            let fit = DETAIL.viewport_for(view, surface, false);
            assert_eq!(fit, Viewport::new(560, 112, w - 1160, h - 424));
            assert_eq!(frame.rect[3] - (fit.y + fit.height), 224);
            // A late WebKit measurement must converge to the same geometry.
            let measured = PresentationFrame {
                surface,
                opening: Some(frame),
            };
            assert_eq!(measured.viewport_for(fit, DETAIL.surface, false), view);
            assert_eq!(
                measured.opening_for(DETAIL.surface).unwrap().rect,
                DETAIL.opening.unwrap().rect
            );
        }
    }

    #[test]
    fn manual_offsets_keep_their_basis_and_solid_has_no_opening() {
        let view = Viewport::new(560, 112, 1400, 1176);
        let solid = PresentationFrame {
            opening: None,
            ..DETAIL
        };
        for frame in [DETAIL, solid] {
            assert_eq!(frame.viewport_for(view, [1800, 1200], true), view);
        }
        assert!(solid.opening_for([1800, 1200]).is_none());
        assert!(DETAIL.opening_for([500, 200]).is_none());
        assert!(!DETAIL.viewport_for(view, [500, 200], false).is_valid());
    }
}
