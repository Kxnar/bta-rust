//! BTA 8.0.1 `ScreenPhotoMode`: an isometric orthographic camera
//! (`EntityCameraIsometric`) with the Java control layout: top-left `X`, the right
//! column (`Center Camera`, `Show Player`, `Tilt`, `Time of Day`, `Fog`, `Season`,
//! `Shader`, `Intensity`), the hint line and the bottom row (`<`, `Take Screenshot`,
//! folder, `>`). Left drag pans, right drag rotates, the wheel zooms by `0.25`.

use super::{Action, GuiContext, GuiState, Screen, Ui, WHITE};
use bta_render::OrthoCamera;

/// Column width of the right-hand controls.
const COL_W: f32 = 120.0;
const COL_PITCH: f32 = 21.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PhotoState {
    /// `iRotation` goal (world yaw `45 + 45 * rotation`).
    pub(crate) rotation: f32,
    /// Tilt slider (`int(90 * v)` degrees; `1/3` = 30 = DEFAULT).
    pub(crate) tilt: f32,
    /// Time of Day slider (`0` = DEFAULT, else `long(24000 * v)`).
    pub(crate) time: f32,
    /// Fog slider (`2^(16 v - 8)`, `0.5` = 100%).
    pub(crate) fog: f32,
    /// Season override (`0` = DEFAULT, 1..=4 spring..winter).
    pub(crate) season: u8,
    pub(crate) shader: u8,
    pub(crate) intensity: f32,
    pub(crate) show_player: bool,
    /// `iZoom` exponent (projection uses `2^iZoom`).
    pub(crate) zoom: f32,
    /// Pan offset in blocks (screen right, screen up).
    pub(crate) pan: [f32; 2],
    /// The first free click hides the "Click and drag" hint.
    pub(crate) hint_hidden: bool,
    drag: Option<([f32; 2], bool)>,
}

impl Default for PhotoState {
    fn default() -> Self {
        Self {
            rotation: 0.0,
            tilt: 1.0 / 3.0,
            time: 0.0,
            fog: 0.5,
            season: 0,
            shader: 0,
            intensity: 1.0,
            show_player: true,
            zoom: 1.0,
            pan: [0.0, 0.0],
            hint_hidden: false,
            drag: None,
        }
    }
}

/// `PhotoModeRenderer` shader order (`/shaders/photo/<id>/`, index 0 = none).
pub(crate) const SHADERS: [&str; 11] = [
    "NONE",
    "BLUR",
    "SILHOUETTE",
    "VIGNETTE",
    "TILTSHIFT",
    "OUTLINE",
    "OUTLINE2",
    "EERIE",
    "SEPIA",
    "INVERTED",
    "DISTANTBLUR",
];

impl PhotoState {
    /// World yaw in degrees (`45 + 45 * iRotation`).
    pub(crate) fn yaw(&self) -> f32 {
        45.0 + 45.0 * self.rotation
    }

    /// Camera pitch in degrees (`int(90 * tilt)`).
    pub(crate) fn pitch(&self) -> f32 {
        (90.0 * self.tilt.clamp(0.0, 1.0)).floor()
    }

    /// `2^(16 * fog - 8)`.
    pub(crate) fn fog_multiplier(&self) -> f32 {
        2f32.powf(16.0 * self.fog.clamp(0.0, 1.0) - 8.0)
    }

    /// The orthographic projection for a framebuffer `viewport_h` physical pixels
    /// tall: `ortho(0, W / d, 0, H / d)` with `d = 2^zoom`, i.e. a half height of
    /// `H / (2 d)` blocks (180 at 720 px and the default zoom 1).
    pub(crate) fn ortho(&self, viewport_h: f32) -> OrthoCamera {
        OrthoCamera {
            half_height: viewport_h / (2.0 * 2f32.powf(self.zoom)),
            fog_multiplier: self.fog_multiplier(),
        }
    }

    /// `Center Camera` is disabled while the pan is already zero.
    pub(crate) fn center_enabled(&self) -> bool {
        self.pan != [0.0, 0.0]
    }

    /// `Intensity` is disabled for shader 0 (`NONE`).
    pub(crate) fn intensity_enabled(&self) -> bool {
        self.shader != 0
    }

    /// The `Shader` button: advance modulo 11, Ctrl+click resets to `NONE`.
    pub(crate) fn cycle_shader(&mut self, ctrl: bool) {
        self.shader = if ctrl {
            0
        } else {
            (self.shader + 1) % SHADERS.len() as u8
        };
    }

    pub(crate) fn shader_name(&self) -> &'static str {
        SHADERS[usize::from(self.shader) % SHADERS.len()]
    }

    /// A wheel read: `±0.25` to the zoom exponent by sign.
    pub(crate) fn wheel(&mut self, scroll: f32) {
        if scroll != 0.0 {
            self.zoom = (self.zoom + 0.25 * scroll.signum()).clamp(-4.0, 6.0);
        }
    }

    /// World time override (`None` = DEFAULT).
    pub(crate) fn time_override(&self) -> Option<i64> {
        (self.time > 0.0).then_some((24000.0 * self.time) as i64)
    }
}

const SEASONS: [&str; 5] = ["DEFAULT", "SPRING", "SUMMER", "FALL", "WINTER"];

impl GuiState {
    pub(crate) fn open_photo_mode(&mut self) {
        self.photo = PhotoState::default();
        self.stack = vec![Screen::PhotoMode];
    }

    pub(crate) fn photo_active(&self) -> bool {
        self.top() == Some(&Screen::PhotoMode)
    }

    pub(super) fn photo_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        let p = &mut self.photo;
        if ui.button([0.0, 0.0, 20.0, 20.0], "X", true) {
            self.stack.clear();
            out.push(Action::Resume);
            return;
        }
        let x = lw - COL_W;
        let row = |i: usize| [x, COL_PITCH * i as f32, COL_W, 20.0];
        if ui.button(row(0), "Center Camera", p.center_enabled()) {
            p.pan = [0.0, 0.0];
        }
        let show = if p.show_player { "ON" } else { "OFF" };
        if ui.button(row(1), &format!("Show Player: {show}"), true) {
            p.show_player = !p.show_player;
        }
        let tilt_label = if (p.pitch() - 30.0).abs() < 0.5 {
            "Tilt: DEFAULT".to_string()
        } else {
            format!("Tilt: {}°", p.pitch())
        };
        if let Some(v) = ui.slider(row(2), &tilt_label, p.tilt) {
            p.tilt = v;
        }
        let time_label = match p.time_override() {
            None => "Time of Day: DEFAULT".to_string(),
            Some(t) => {
                let h = (t / 1000 + 6) % 24;
                let m = (t % 1000) * 60 / 1000;
                format!("Time of Day: {h}:{m:02}")
            }
        };
        if let Some(v) = ui.slider(row(3), &time_label, p.time) {
            p.time = v;
        }
        let fog_label = format!("Fog: {}%", (p.fog_multiplier() * 100.0).round() as i64);
        if let Some(v) = ui.slider(row(4), &fog_label, p.fog) {
            p.fog = v;
        }
        if ui.button(
            row(5),
            &format!("Season: {}", SEASONS[usize::from(p.season) % 5]),
            true,
        ) {
            p.season = (p.season + 1) % 5;
        }
        if ui.button(row(6), &format!("Shader: {}", p.shader_name()), true) {
            p.cycle_shader(ui.input.ctrl);
        }
        let intensity = format!("Intensity: {}%", (p.intensity * 100.0).round() as i32);
        if !p.intensity_enabled() {
            // Disabled slider: the dark body with the handle at the value.
            let r = row(7);
            ui.nine(
                bta_render::UiSprite::ButtonDisabled,
                r,
                super::BUTTON_DISABLED_CUTS,
                WHITE,
            );
            let hx = (r[0] + p.intensity * (r[2] - 8.0)).floor();
            ui.nine(
                bta_render::UiSprite::ButtonDisabled,
                [hx, r[1], 8.0, 20.0],
                super::BUTTON_DISABLED_CUTS,
                WHITE,
            );
            ui.centered(
                r[0] + r[2] / 2.0,
                r[1] + 6.0,
                &intensity,
                super::BUTTON_DISABLED,
            );
        } else if let Some(v) = ui.slider(row(7), &intensity, p.intensity) {
            p.intensity = v;
        }

        if !p.hint_hidden {
            ui.centered(cx, lh - 36.0, "Click and drag to move and rotate.", WHITE);
        }
        let by = lh - 20.0;
        if ui.button([cx - 81.0, by, 20.0, 20.0], "<", true) {
            p.rotation = (p.rotation - 1.0).trunc();
        }
        if ui.button([cx - 59.0, by, 98.0, 20.0], "Take Screenshot", true) {
            out.push(Action::PhotoScreenshot);
        }
        let folder = [cx + 40.0, by, 20.0, 20.0];
        if super::icon_button(ui, ctx, folder, "gui/sprites/misc/button_folder") {
            out.push(Action::OpenFolder(crate::live::screenshot_dir()));
        }
        let p = &mut self.photo;
        if ui.button([cx + 62.0, by, 20.0, 20.0], ">", true) {
            p.rotation = (p.rotation + 1.0).trunc();
        }

        // Drag the world: left pans by `delta / (2^iZoom / 3)`, right rotates by
        // `dx / 128`; the wheel changes `iZoom` by 0.25.
        let controls = ui.consumed || ui.dragging();
        if !controls && (ui.input.pressed || ui.input.right_pressed) {
            p.drag = Some((ui.mouse, ui.input.right_pressed));
            p.hint_hidden = true;
        }
        if !(ui.input.down || ui.input.right_down) {
            p.drag = None;
        }
        if let Some((last, right)) = p.drag {
            let d = [ui.mouse[0] - last[0], ui.mouse[1] - last[1]];
            if right {
                p.rotation += d[0] / 128.0;
            } else {
                let k = 2f32.powf(p.zoom) / 3.0;
                p.pan[0] -= d[0] / k;
                p.pan[1] += d[1] / k;
            }
            p.drag = Some((ui.mouse, right));
        }
        if !controls {
            p.wheel(ui.input.scroll);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_defaults_match_java() {
        let p = PhotoState::default();
        assert_eq!(p.yaw(), 45.0);
        assert_eq!(p.pitch(), 30.0);
        assert!((p.fog_multiplier() - 1.0).abs() < 1e-6);
        assert_eq!(p.time_override(), None);
        let o = p.ortho(720.0);
        assert!((o.half_height - 180.0).abs() < 1e-4);
        assert!((p.ortho(1080.0).half_height - 270.0).abs() < 1e-4);
        let p = PhotoState {
            rotation: 2.0,
            time: 0.5,
            ..p
        };
        assert_eq!(p.yaw(), 135.0);
        assert_eq!(p.time_override(), Some(12000));
    }

    #[test]
    fn eleven_shaders_wheel_zoom_and_disabled_controls() {
        let mut p = PhotoState::default();
        assert_eq!(SHADERS.len(), 11);
        assert!(!p.center_enabled(), "Center Camera is disabled at zero pan");
        assert!(!p.intensity_enabled(), "Intensity is disabled for NONE");
        let mut seen = vec![p.shader_name()];
        for _ in 0..10 {
            p.cycle_shader(false);
            seen.push(p.shader_name());
        }
        assert_eq!(seen, SHADERS);
        assert!(p.intensity_enabled());
        p.cycle_shader(false);
        assert_eq!(p.shader_name(), "NONE");
        p.cycle_shader(false);
        p.cycle_shader(false);
        p.cycle_shader(true);
        assert_eq!(p.shader, 0, "Ctrl+click resets");
        // Wheel: ±0.25 per read; zoom 2 halves the ortho span.
        p.wheel(1.0);
        p.wheel(3.0);
        p.wheel(0.0);
        assert_eq!(p.zoom, 1.5);
        p.wheel(-1.0);
        p.wheel(1.0);
        p.wheel(1.0);
        p.wheel(1.0);
        assert_eq!(p.zoom, 2.0);
        assert!((p.ortho(720.0).half_height - 90.0).abs() < 1e-4);
        p.pan = [3.0, 0.0];
        assert!(p.center_enabled());
    }

    #[test]
    fn p_opens_photo_mode_with_fresh_state() {
        let mut g = GuiState::default();
        g.photo.zoom = 3.0;
        g.photo.shader = 4;
        g.stack = vec![Screen::Pause];
        g.open_photo_mode();
        assert!(g.photo_active());
        assert_eq!(g.stack, vec![Screen::PhotoMode]);
        assert_eq!(g.photo, crate::gui::photo::PhotoState::default());
        let c = crate::config::GameConfig::default();
        assert_eq!(c.key_for("photo_mode"), "KeyP");
        assert_eq!(c.key_for("guidebook"), "KeyR");
        assert_eq!(c.key_for("show_usage"), "KeyU");
    }
}
