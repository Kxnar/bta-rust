//! `KEY_ZOOM` (hold `C`): `WorldRenderer.getZoomedFOV`.
//!
//! The base zoom is `0.45x` the current FOV. While the key is held the mouse wheel
//! moves `progress` by `-wheel / 4` within `[-7.5, 7.5]`, and a logistic curve maps it
//! between 5° (fully zoomed in) and 160° (fully zoomed out). Mouse look runs at a
//! quarter speed and the held item is not drawn; releasing the key resets progress.

/// Mouse/controller look multiplier while zoomed.
pub(crate) const ZOOM_SENSITIVITY: f32 = 0.25;
/// Base zoom factor applied to the FOV.
pub(crate) const ZOOM_BASE: f32 = 0.45;
const PROGRESS_LIMIT: f32 = 7.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Zoom {
    /// Whether the zoom key is held.
    pub(crate) active: bool,
    /// Wheel-driven zoom progress (`0` = the plain `0.45x` zoom).
    pub(crate) progress: f32,
    /// `progress` before the last wheel input (interpolation source).
    pub(crate) prev_progress: f32,
}

impl Zoom {
    /// Key state for this frame; releasing resets the progress to `0`.
    pub(crate) fn set_active(&mut self, held: bool) {
        if self.active && !held {
            self.progress = 0.0;
            self.prev_progress = 0.0;
        }
        self.active = held;
    }

    /// Feed a mouse-wheel delta (in notches) while zoomed. Returns true if consumed.
    pub(crate) fn wheel(&mut self, notches: f32) -> bool {
        if !self.active {
            return false;
        }
        self.prev_progress = self.progress;
        self.progress = (self.progress - notches / 4.0).clamp(-PROGRESS_LIMIT, PROGRESS_LIMIT);
        true
    }

    /// The world FOV for a base FOV `fov` (degrees), interpolated by `partial`.
    pub(crate) fn fov(&self, fov: f32, partial: f32) -> f32 {
        if !self.active {
            return fov;
        }
        let z = self.prev_progress + (self.progress - self.prev_progress) * partial;
        zoomed_fov(fov, z, self.progress)
    }

    /// Look-speed multiplier (`x0.25` while zoomed).
    pub(crate) fn sensitivity(&self) -> f32 {
        if self.active { ZOOM_SENSITIVITY } else { 1.0 }
    }

    /// Whether the held item may be drawn (it is skipped while zooming).
    pub(crate) fn shows_hand(&self) -> bool {
        !self.active
    }
}

/// `getZoomedFOV`: `b = 0.45 f`, `L = 1 / (1 + e^(-1.1 z))`; zooming out (new
/// progress > 0) spans `b..160`, zooming in `5..b`.
pub(crate) fn zoomed_fov(fov: f32, z: f32, progress: f32) -> f32 {
    let b = fov * ZOOM_BASE;
    let l = 1.0 / (1.0 + (-1.1 * z).exp());
    if progress > 0.0 {
        b + 2.0 * (160.0 - b) * (l - 0.5)
    } else {
        5.0 + 2.0 * (b - 5.0) * l
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_c_is_0_45x_with_a_logistic_wheel_curve() {
        let mut z = Zoom::default();
        assert_eq!(z.fov(70.0, 1.0), 70.0);
        assert_eq!(z.sensitivity(), 1.0);
        assert!(z.shows_hand());
        assert!(!z.wheel(1.0), "the wheel is only consumed while zoomed");
        z.set_active(true);
        assert!((z.fov(70.0, 1.0) - 31.5).abs() < 1e-4);
        assert_eq!(z.sensitivity(), 0.25);
        assert!(!z.shows_hand());
        // Wheel up zooms in: progress -0.25 per notch toward the 5° floor.
        assert!(z.wheel(1.0));
        assert_eq!(z.progress, -0.25);
        let l = 1.0 / (1.0 + (1.1f32 * 0.25).exp());
        assert!((z.fov(70.0, 1.0) - (5.0 + 2.0 * (31.5 - 5.0) * l)).abs() < 1e-4);
        // Half way through the interpolation.
        let half = zoomed_fov(70.0, -0.125, -0.25);
        assert!((z.fov(70.0, 0.5) - half).abs() < 1e-5);
        for _ in 0..100 {
            z.wheel(1.0);
        }
        assert_eq!(z.progress, -7.5);
        assert!(z.fov(70.0, 1.0) < 5.2);
        // Wheel down zooms out toward 160°.
        for _ in 0..100 {
            z.wheel(-1.0);
        }
        assert_eq!(z.progress, 7.5);
        let out = z.fov(70.0, 1.0);
        assert!(out > 155.0 && out < 160.0, "{out}");
        // Releasing C resets the progress.
        z.set_active(false);
        assert_eq!((z.progress, z.prev_progress), (0.0, 0.0));
        assert_eq!(z.fov(70.0, 1.0), 70.0);
        z.set_active(true);
        assert!((z.fov(90.0, 1.0) - 40.5).abs() < 1e-4);
        // The two branches meet at progress 0.
        assert!((zoomed_fov(70.0, 0.0, 0.0) - 31.5).abs() < 1e-5);
        assert!((zoomed_fov(70.0, 0.0, 1e-6) - 31.5).abs() < 1e-3);
    }
}
