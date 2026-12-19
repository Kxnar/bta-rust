//! BTA 8.0.1 `ScreenPhotoMode`: an isometric orthographic camera
//! (`EntityCameraIsometric`) with the Java control layout: top-left `X`, the right
//! column (`Center Camera`, `Show Player`, `Tilt`, `Time of Day`, `Fog`, `Season`,
//! `Shader`, `Intensity`), the hint line and the bottom row (`<`, `Take Screenshot`,
//! folder, `>`). Left drag pans, right drag rotates, the wheel zooms by `0.25`.

use super::{Action, GuiContext, GuiState, Screen, Ui, WHITE};
use bta_render::OrthoCamera;
use bta_world::seasons::SeasonState;
use std::time::Instant;

/// Column width of the right-hand controls.
const COL_W: f32 = 120.0;
const COL_PITCH: f32 = 21.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PhotoState {
    /// Tilt slider (`int(90 * v)` degrees; `1/3` = 30 = DEFAULT).
    tilt: f32,
    /// Time of Day slider (`0` = DEFAULT, else `long(24000 * v)`).
    pub(crate) time: f32,
    /// Fog slider (`2^(16 v - 8)`, `0.5` = 100%).
    pub(crate) fog: f32,
    /// Season override (`0` = DEFAULT, 1..=4 spring..winter).
    pub(crate) season: u8,
    pub(crate) shader: u8,
    pub(crate) intensity: f32,
    pub(crate) show_player: bool,
    pub(crate) screenshot_pending: bool,
    preview_clock: bool,
    /// World time captured when Photo Mode opened (`ScreenPhotoMode.originalTOD`).
    pub(crate) original_season: Option<SeasonState>,
    goal: PhotoCamera,
    current: PhotoCamera,
    previous: PhotoCamera,
    last_update: Option<Instant>,
    /// The first free click hides the "Click and drag" hint.
    pub(crate) hint_hidden: bool,
    drag: Option<Drag>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    origin: [f32; 2],
    right: bool,
    rotation: f32,
    pan: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PhotoCamera {
    rotation: f32,
    zoom: f32,
    pub(crate) tilt: f32,
    fog: f32,
    pub(crate) pan: [f32; 2],
}

impl PhotoCamera {
    pub(crate) fn yaw(self) -> f32 {
        45.0 + 45.0 * self.rotation
    }

    /// The projection width and height scale by `2^zoom` in physical pixels.
    pub(crate) fn ortho(self, viewport_h: f32) -> OrthoCamera {
        OrthoCamera {
            half_height: (f64::from(viewport_h) / 2.0 / 2f64.powf(f64::from(self.zoom))) as f32,
            fog_multiplier: self.fog,
        }
    }

    fn pan_divisor(self) -> f32 {
        2f64.powf(f64::from(self.zoom)) as f32 / 3.0
    }
}

impl Default for PhotoState {
    fn default() -> Self {
        let camera = PhotoCamera {
            rotation: 0.0,
            zoom: 1.0,
            tilt: 30.0,
            fog: 1.0,
            pan: [0.0; 2],
        };
        Self {
            tilt: 1.0 / 3.0,
            time: 0.0,
            fog: 0.5,
            season: 0,
            shader: 0,
            intensity: 1.0,
            show_player: true,
            screenshot_pending: false,
            preview_clock: false,
            original_season: None,
            goal: camera,
            current: camera,
            previous: camera,
            last_update: None,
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
    pub(crate) fn camera(&self, partial_tick: f32) -> PhotoCamera {
        let lerp = |a: f32, b| a + (b - a) * partial_tick;
        let a = self.previous;
        let b = self.current;
        PhotoCamera {
            rotation: lerp(a.rotation, b.rotation),
            zoom: lerp(a.zoom, b.zoom),
            tilt: lerp(a.tilt, b.tilt),
            fog: lerp(a.fog, b.fog),
            pan: [lerp(a.pan[0], b.pan[0]), lerp(a.pan[1], b.pan[1])],
        }
    }

    pub(crate) fn advance_camera(&mut self, now: Instant) {
        if self
            .last_update
            .is_some_and(|last| (now - last).as_millis() <= 5)
        {
            return;
        }
        self.last_update = Some(now);
        let current = &mut self.current;
        let goal = self.goal;
        self.previous = *current;
        let ease = |value: &mut f32, target, coefficient, threshold| {
            let next = *value + (target - *value) * coefficient;
            let remaining: f32 = target - next;
            *value = if remaining.abs() < threshold {
                target
            } else {
                next
            };
        };
        ease(&mut current.zoom, goal.zoom, 0.08, 0.0005);
        ease(&mut current.rotation, goal.rotation, 0.08, 0.0005);
        ease(&mut current.tilt, goal.tilt, 0.08, 0.01);
        ease(&mut current.fog, goal.fog, 0.08, 0.00005);
        ease(&mut current.pan[0], goal.pan[0], 0.4, 0.01);
        ease(&mut current.pan[1], goal.pan[1], 0.4, 0.01);
    }

    pub(crate) fn controller(&mut self, [x, y]: [f32; 2], pan: bool, tilt: bool) {
        if pan {
            let div = self.current.pan_divisor();
            self.goal.pan[0] -= x / div;
            self.goal.pan[1] -= y / div;
        } else if tilt {
            self.goal.tilt = (self.goal.tilt - y / 2.0).clamp(0.0, 90.0);
        } else {
            self.goal.rotation -= x / 64.0;
            self.goal.zoom -= y / 128.0;
        }
    }

    fn rotate(&mut self, left: bool) {
        self.goal.rotation = (self.goal.rotation + if left { 1.0 } else { -1.0 }).trunc();
    }

    fn center_enabled(&self) -> bool {
        self.current.pan != [0.0; 2] && self.goal.pan != [0.0; 2]
    }

    fn fog_goal(&self) -> f32 {
        2f64.powf(16.0 * f64::from(self.fog) - 8.0) as f32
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
            self.goal.zoom += 0.25 * scroll.signum();
        }
    }

    /// World time override (`None` = DEFAULT).
    pub(crate) fn time_override(&self) -> Option<i64> {
        (self.time > 0.0).then_some((24000.0 * f64::from(self.time)) as i64)
    }

    pub(crate) fn remember_season(&mut self, original: SeasonState) -> SeasonState {
        *self.original_season.get_or_insert(original)
    }

    pub(crate) fn render_season(&self, original: SeasonState) -> SeasonState {
        let original = self.original_season.unwrap_or(original);
        if !self.preview_clock {
            return original;
        }
        // The default-day branch in 8.0.1 uses the original day count directly.
        let day = match self.season {
            0 => original.time / 24000,
            season => 336000 * (i64::from(season) - 1) + 72000,
        };
        let tod = self.time_override().unwrap_or(original.time % 24000);
        SeasonState {
            time: day + tod,
            ..original
        }
    }
}

/// PHOTO-08: `ScreenPhotoMode.updateButtonsText` tilt text (`(int)(v * 90.0)`, literal
/// ` degrees`, `DEFAULT` at 30).
pub(crate) fn tilt_label(slider: f32) -> String {
    let degrees = (f64::from(slider) * 90.0) as i32;
    if degrees == 30 {
        "Tilt: DEFAULT".to_string()
    } else {
        format!("Tilt: {degrees} degrees")
    }
}

/// PHOTO-08: raw world ticks `(long)(v * 24000.0)`, `DEFAULT` only for slider value 0.
pub(crate) fn time_label(slider: f32) -> String {
    if slider == 0.0 {
        "Time of Day: DEFAULT".to_string()
    } else {
        format!("Time of Day: {}", (f64::from(slider) * 24000.0) as i64)
    }
}

/// PHOTO-08: linear `(int)(v * 200.0)` percent, independent of the exponential fog goal.
pub(crate) fn fog_label(slider: f32) -> String {
    format!("Fog: {}%", (f64::from(slider) * 200.0) as i32)
}

/// PHOTO-08: truncated `(int)(v * 100.0)` percent.
pub(crate) fn intensity_label(slider: f32) -> String {
    format!("Intensity: {}%", (f64::from(slider) * 100.0) as i32)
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
            p.goal.pan = [0.0, 0.0];
        }
        let show = if p.show_player { "ON" } else { "OFF" };
        if ui.button(row(1), &format!("Show Player: {show}"), true) {
            p.show_player = !p.show_player;
        }
        if let Some(v) = ui.slider(row(2), &tilt_label(p.tilt), p.tilt) {
            p.tilt = v;
            p.goal.tilt = (90.0 * f64::from(v)).trunc() as f32;
        }
        if let Some(v) = ui.slider(row(3), &time_label(p.time), p.time) {
            p.time = v;
            p.preview_clock = true;
        }
        if let Some(v) = ui.slider(row(4), &fog_label(p.fog), p.fog) {
            p.fog = v;
            p.goal.fog = p.fog_goal();
        }
        if ui.button(
            row(5),
            &format!("Season: {}", SEASONS[usize::from(p.season) % 5]),
            true,
        ) {
            p.season = (p.season + 1) % 5;
            p.preview_clock = true;
        }
        if ui.button(row(6), &format!("Shader: {}", p.shader_name()), true) {
            p.cycle_shader(ui.input.ctrl);
        }
        let intensity = intensity_label(p.intensity);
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
            p.rotate(true);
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
            p.rotate(false);
        }

        // Drag the world: left pans by `delta / (2^iZoom / 3)`, right rotates by
        // `dx / 128`; the wheel changes `iZoom` by 0.25.
        let controls = ui.consumed || ui.dragging();
        let mouse = ui.mouse.map(f32::floor);
        if p.drag.is_none() && !controls && (ui.input.pressed || ui.input.right_pressed) {
            p.drag = Some(Drag {
                origin: mouse,
                right: ui.input.right_pressed,
                rotation: p.current.rotation,
                pan: p.current.pan,
            });
            p.hint_hidden = true;
        }
        if let Some(drag) = p.drag {
            let [dx, dy] = [mouse[0] - drag.origin[0], mouse[1] - drag.origin[1]];
            if !(ui.input.down || ui.input.right_down) {
                p.drag = None;
            } else if drag.right {
                p.goal.rotation = drag.rotation + dx / 128.0;
            } else {
                let div = p.current.pan_divisor();
                p.goal.pan = [drag.pan[0] + dx / div, drag.pan[1] + dy / div];
            }
        }
        p.wheel(ui.input.scroll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_mode_defaults_shaders_clock_and_camera() {
        {
            // PHOTO-08
            assert_eq!(time_label(0.0), "Time of Day: DEFAULT");
            assert_eq!(time_label(0.5), "Time of Day: 12000");
            assert_eq!(time_label(0.99999), "Time of Day: 23999");
            assert_eq!(fog_label(0.5), "Fog: 100%");
            assert_eq!(fog_label(1.0), "Fog: 200%");
            assert_eq!(fog_label(0.337), "Fog: 67%");
            assert_eq!(tilt_label(1.0 / 3.0), "Tilt: DEFAULT");
            assert_eq!(tilt_label(0.5), "Tilt: 45 degrees");
            assert_eq!(intensity_label(0.999), "Intensity: 99%");
            assert_eq!(intensity_label(1.0), "Intensity: 100%");
        }
        {
            let p = PhotoState::default();
            let camera = p.camera(1.0);
            assert_eq!(camera.yaw(), 45.0);
            assert_eq!(camera.tilt, 30.0);
            assert_eq!(camera.fog, 1.0);
            assert_eq!(p.time_override(), None);
            let o = camera.ortho(720.0);
            assert!((o.half_height - 180.0).abs() < 1e-4);
            assert!((camera.ortho(1080.0).half_height - 270.0).abs() < 1e-4);
        }
        {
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
            assert_eq!(p.goal.zoom, 1.5);
            p.wheel(-1.0);
            p.wheel(1.0);
            p.wheel(1.0);
            p.wheel(1.0);
            assert_eq!(p.goal.zoom, 2.0);
            assert_eq!(p.goal.ortho(720.0).half_height, 90.0);
            for _ in 0..24 {
                p.wheel(1.0);
            }
            assert_eq!(p.goal.zoom, 8.0);
            for _ in 0..56 {
                p.wheel(-1.0);
            }
            assert_eq!(p.goal.zoom, -6.0);
            p.goal.pan = [3.0, 0.0];
            assert!(!p.center_enabled());
            p.advance_camera(Instant::now());
            assert!(p.center_enabled());
        }
        {
            use bta_world::seasons::{Season, SeasonConfig};

            let original = SeasonState::new(345_000);
            let mut p = PhotoState::default();
            assert_eq!(p.render_season(original), original);
            p.preview_clock = true;
            p.time = 0.5;
            assert_eq!(p.render_season(original).time, 12_014);
            p.season = 4;
            assert_eq!(p.render_season(original).time, 1_092_000);
            assert_eq!(p.render_season(original).season(), Season::Winter);
            p.time = 0.0;
            assert_eq!(p.render_season(original).time, 1_089_000);
            let fixed = SeasonConfig::Fixed(Season::Summer).state(original.time);
            assert_eq!(p.render_season(fixed).season(), Season::Summer);
            p.season = 0;
            assert_eq!(p.render_season(original).time, 9_014);
            assert_eq!(PhotoState::default().render_season(original), original);
            p.remember_season(original);
            p.time = 0.25;
            assert_eq!(p.render_season(SeasonState::new(0)).time, 6_014);
        }
        {
            let mut fx = bta_render::FrameEffects::default();
            let mut p = PhotoState::default();
            p.cycle_shader(false);
            p.cycle_shader(false);
            p.intensity = 0.4;
            fx.photo_shader = p.shader;
            fx.photo_intensity = p.intensity;
            assert_eq!(p.shader_name(), "SILHOUETTE");
            assert_eq!(fx.photo_shader, 2);
            assert!((fx.photo_intensity - 0.4).abs() < f32::EPSILON);
            p.cycle_shader(true);
            fx.photo_shader = p.shader;
            assert_eq!(fx.photo_shader, 0, "NONE disables the photo pass");
        }
        {
            use std::time::Duration;

            let now = Instant::now();
            let mut p = PhotoState::default();
            p.rotate(true);
            p.wheel(1.0);
            p.controller([-1.0, 0.0], true, true);
            p.controller([0.0, -1.0], false, true);
            p.goal.fog = 2.0;
            p.advance_camera(now);
            assert_eq!(p.camera(0.0).yaw(), 45.0);
            assert!((p.camera(0.5).yaw() - 46.8).abs() < 1e-5);
            assert!((p.current.zoom - 1.02).abs() < 1e-6);
            assert!((p.current.tilt - 30.04).abs() < 1e-5);
            assert!((p.current.fog - 1.08).abs() < 1e-6);
            assert!((p.current.pan[0] - 0.6).abs() < 1e-6);
            let current = p.current;
            p.advance_camera(now + Duration::from_millis(5));
            assert_eq!(p.current, current);
            p.advance_camera(now + Duration::from_millis(6));
            assert_eq!(p.previous, current);
            assert!((p.current.rotation - 0.1536).abs() < 1e-6);

            p.rotate(false);
            p.rotate(false);
            assert_eq!(p.goal.yaw(), 0.0);
            p.controller([1.0, -1.0], false, false);
            assert_eq!(p.goal.rotation, -1.0 - 1.0 / 64.0);
            assert_eq!(p.goal.zoom, 1.25 + 1.0 / 128.0);
        }
        {
            let mut g = GuiState::default();
            g.photo.goal.zoom = 3.0;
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
}
