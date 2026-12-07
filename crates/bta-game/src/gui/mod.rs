//! Native Vulkan 2D GUI built on [`bta_render::UiDrawList`], laid out like Better than
//! Adventure! 8.0.1: title screen (`ScreenMainMenu`), world selection and creation,
//! asset packs, options, pause menu, death screen, inventory/crafting containers, the
//! in-game HUD and the F3 debug overlay.
//!
//! Layout happens in Minecraft's logical "GUI pixels" (`lw x lh`, see [`scaled_resolution`]);
//! [`Ui`] multiplies by the integer GUI scale when emitting draw commands, so every
//! sprite lands on whole device pixels. Widgets use the real BTA sprites (9-slice stone
//! buttons, hotbar, hearts, container backgrounds, tooltips) and the proportional BTA
//! font through a measuring callback (`BtaRenderer::measure_text`).
//!
//! Everything here is immediate mode and pure: screens draw into a draw list from
//! read-only game state and return [`Action`]s that the app applies afterwards.

pub(crate) mod achievements;
pub(crate) mod containers;
pub(crate) mod flag;
pub(crate) mod menu;
pub(crate) mod options;
pub(crate) mod overlays;
pub(crate) mod painting;
pub(crate) mod photo;
pub(crate) mod recipes;
pub(crate) mod screens;
pub(crate) mod sheets;

use crate::config::{GameConfig, PrismWorldSummary, WorldSummary};
use bta_assets::PreparedAssets;
use bta_render::{UiDrawList, UiSprite};
use bta_world::{BlockPos, ItemStack, Sim, WorldType};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(crate) type Rgba = [u8; 4];
pub(crate) const WHITE: Rgba = [255, 255, 255, 255];
/// `0xA0A0A0`: labels, hints and disabled button text.
pub(crate) const GRAY: Rgba = [160, 160, 160, 255];
/// `0x808080`: secondary world-list lines.
pub(crate) const DARK_GRAY: Rgba = [128, 128, 128, 255];
/// `0x404040`: container titles (drawn without shadow).
pub(crate) const CONTAINER_TEXT: Rgba = [64, 64, 64, 255];
pub(crate) const BUTTON_TEXT: Rgba = [0xE0, 0xE0, 0xE0, 255];
pub(crate) const BUTTON_HOVER: Rgba = [0xFF, 0xFF, 0xA0, 255];
pub(crate) const BUTTON_DISABLED: Rgba = [0xA0, 0xA0, 0xA0, 255];
pub(crate) const YELLOW: Rgba = [0xFF, 0xFF, 0xA0, 255];
pub(crate) const SPLASH: Rgba = [0xFF, 0xFF, 0x00, 255];
pub(crate) const RED: Rgba = [0xFF, 0x55, 0x55, 255];

/// 9-slice borders `[left, top, right, bottom]` of `button.png`/`button_highlighted.png`.
pub(crate) const BUTTON_CUTS: [f32; 4] = [2.0, 2.0, 2.0, 3.0];
/// 9-slice border of `button_disabled.png`.
pub(crate) const BUTTON_DISABLED_CUTS: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// 9-slice border of `tooltip/default/border.png`.
pub(crate) const TOOLTIP_CUTS: [f32; 4] = [3.0, 3.0, 3.0, 3.0];
/// Seconds each title backdrop is shown.
pub(crate) const BACKDROP_SECONDS: f32 = 20.0;
const BACKDROP_FADE: f32 = 0.6;
const DOUBLE_CLICK: Duration = Duration::from_millis(300);

/// `176x166` container backgrounds inside their `256x256` textures.
const CONTAINER_UV: [f32; 4] = [0.0, 0.0, 176.0 / 256.0, 166.0 / 256.0];
/// One `18x18` slot frame cut from `inventory.png` (the first main-inventory slot).
const SLOT_UV: [f32; 4] = [7.0 / 256.0, 83.0 / 256.0, 25.0 / 256.0, 101.0 / 256.0];

/// Slot item origins (top-left of the 16x16 icon) inside `inventory.png`.
pub(crate) mod layout {
    pub(crate) const ARMOR: [f32; 2] = [8.0, 8.0];
    pub(crate) const CRAFT_2X2: [f32; 2] = [88.0, 26.0];
    pub(crate) const CRAFT_2X2_OUT: [f32; 2] = [144.0, 36.0];
    /// `crafting.png`: 3x3 grid and result slot.
    pub(crate) const CRAFT_3X3: [f32; 2] = [30.0, 17.0];
    pub(crate) const CRAFT_3X3_OUT: [f32; 2] = [124.0, 35.0];
}

/// Mouse and keyboard state the GUI reads for one frame (device pixels).
#[derive(Clone, Debug, Default)]
pub(crate) struct UiInput {
    pub(crate) mouse: [f32; 2],
    pub(crate) pressed: bool,
    pub(crate) down: bool,
    pub(crate) released: bool,
    pub(crate) right_pressed: bool,
    pub(crate) scroll: f32,
    pub(crate) text: String,
    pub(crate) backspace: bool,
    pub(crate) enter: bool,
    pub(crate) tab: bool,
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
    pub(crate) right_down: bool,
    pub(crate) middle_pressed: bool,
    /// Number key 1-9 (as 0..9) pressed this frame.
    pub(crate) hotbar_key: Option<u8>,
    /// The drop key pressed this frame.
    pub(crate) drop_key: bool,
    /// Arrow keys this frame.
    pub(crate) key_up: bool,
    pub(crate) key_down: bool,
    /// winit `KeyCode` debug name of a key pressed this frame (key rebinding).
    pub(crate) key: Option<String>,
}

impl UiInput {
    /// Clear per-frame edges, keeping held state and the cursor position.
    pub(crate) fn end_frame(&mut self) {
        self.pressed = false;
        self.released = false;
        self.right_pressed = false;
        self.scroll = 0.0;
        self.text.clear();
        self.backspace = false;
        self.enter = false;
        self.tab = false;
        self.middle_pressed = false;
        self.hotbar_key = None;
        self.drop_key = false;
        self.key_up = false;
        self.key_down = false;
        self.key = None;
    }
}

/// Java `ScaledResolution.getMaxScale`: `max(1, min(w / 320, h / 240))` (integer
/// division in window pixels).
pub(crate) fn max_gui_scale(w: f32, h: f32) -> u32 {
    let (w, h) = (w.max(0.0) as u32, h.max(0.0) as u32);
    (w / 320).min(h / 240).max(1)
}

/// Java `ScaledResolution.setScale(GameSettings.GUI_SCALE)`: `0` (Auto) uses the
/// maximum, any explicit `n` is capped by it. 1280x720 -> 3 (a `427x240` canvas).
pub(crate) fn scaled_resolution(w: f32, h: f32, setting: u32) -> u32 {
    let max = max_gui_scale(w, h);
    if setting == 0 { max } else { setting.min(max) }
}

fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] < r[0] + r[2] && p[1] < r[1] + r[3]
}

/// Immediate-mode drawing helper bound to one frame. All coordinates are logical
/// GUI pixels unless a method says otherwise.
pub(crate) struct Ui<'a> {
    pub(crate) list: &'a mut UiDrawList,
    /// Device pixel size of the target.
    pub(crate) w: f32,
    pub(crate) h: f32,
    /// Integer GUI scale.
    pub(crate) s: f32,
    /// Logical (scaled) size: `ceil(w / s) x ceil(h / s)`.
    pub(crate) lw: f32,
    pub(crate) lh: f32,
    pub(crate) input: &'a UiInput,
    /// Cursor in logical pixels.
    pub(crate) mouse: [f32; 2],
    measure: &'a dyn Fn(&str) -> f32,
    drag: &'a mut Option<u32>,
    next_id: u32,
    /// Set when a widget consumed the click this frame.
    pub(crate) consumed: bool,
    /// Buttons activated this frame (UI click sound).
    pub(crate) clicks: u32,
}

impl<'a> Ui<'a> {
    /// `measure` returns a string's width in logical pixels at scale 1;
    /// `scale_setting` is Java's `GUI_SCALE` setting (`0` = Auto).
    pub(crate) fn with_scale(
        list: &'a mut UiDrawList,
        w: f32,
        h: f32,
        scale_setting: u32,
        input: &'a UiInput,
        drag: &'a mut Option<u32>,
        measure: &'a dyn Fn(&str) -> f32,
    ) -> Self {
        if !input.down {
            *drag = None;
        }
        let s = scaled_resolution(w, h, scale_setting) as f32;
        Self {
            list,
            w,
            h,
            s,
            lw: (w / s).ceil(),
            lh: (h / s).ceil(),
            input,
            mouse: [input.mouse[0] / s, input.mouse[1] / s],
            measure,
            drag,
            next_id: 0,
            consumed: false,
            clicks: 0,
        }
    }

    /// Logical rectangle to device pixels.
    pub(crate) fn px(&self, r: [f32; 4]) -> [f32; 4] {
        r.map(|v| v * self.s)
    }

    pub(crate) fn fill(&mut self, r: [f32; 4], color: Rgba) {
        let r = self.px(r);
        self.list.rect(r, color);
    }

    /// Vertical gradient, one band per logical row (Minecraft's `drawGradientRect`).
    pub(crate) fn gradient(&mut self, r: [f32; 4], top: Rgba, bottom: Rgba) {
        let rows = r[3].ceil().max(1.0) as usize;
        for i in 0..rows {
            let t = if rows > 1 {
                i as f32 / (rows - 1) as f32
            } else {
                0.0
            };
            let c: Rgba = std::array::from_fn(|k| {
                (f32::from(top[k]) * (1.0 - t) + f32::from(bottom[k]) * t) as u8
            });
            let h = (r[3] - i as f32).min(1.0);
            self.fill([r[0], r[1] + i as f32, r[2], h], c);
        }
    }

    pub(crate) fn sprite(&mut self, sprite: UiSprite, x: f32, y: f32, w: f32, h: f32, tint: Rgba) {
        let s = self.s;
        self.list.sprite(sprite, x * s, y * s, w * s, h * s, tint);
    }

    pub(crate) fn sprite_uv(&mut self, sprite: UiSprite, r: [f32; 4], uv: [f32; 4], tint: Rgba) {
        let [x, y, w, h] = self.px(r);
        self.list.sprite_uv(sprite, x, y, w, h, uv, tint);
    }

    /// 9-slice sprite with source borders `cuts` (texels; 1 texel = 1 logical pixel).
    pub(crate) fn nine(&mut self, sprite: UiSprite, r: [f32; 4], cuts: [f32; 4], tint: Rgba) {
        let [x, y, w, h] = self.px(r);
        self.list.nine_slice(sprite, x, y, w, h, cuts, self.s, tint);
    }

    /// A [`sheets::PixelSprite`] with its top-left at logical `(x, y)`.
    pub(crate) fn pixel_sprite(
        &mut self,
        sprite: &sheets::PixelSprite,
        x: f32,
        y: f32,
        alpha: f32,
    ) {
        for &(rx, ry, len, mut c) in &sprite.runs {
            c[3] = (f32::from(c[3]) * alpha.clamp(0.0, 1.0)) as u8;
            self.fill(
                [x + f32::from(rx), y + f32::from(ry), f32::from(len), 1.0],
                c,
            );
        }
    }

    /// Draw texels `src` of atlas sheet `name` at logical `(x, y)` (1 texel = 1 GUI
    /// pixel). Returns false when the sheet atlas is unavailable.
    pub(crate) fn sheet(&mut self, name: &str, src: [f32; 4], x: f32, y: f32) -> bool {
        self.sheet_tinted(name, src, [x, y, src[2], src[3]], WHITE)
    }

    /// [`Ui::sheet`] stretched into `dst` with a tint.
    pub(crate) fn sheet_tinted(
        &mut self,
        name: &str,
        src: [f32; 4],
        dst: [f32; 4],
        tint: Rgba,
    ) -> bool {
        let Some(uv) = sheets::atlas().and_then(|a| a.uv(name, src)) else {
            return false;
        };
        self.sprite_uv(UiSprite::TitleBackdrop, dst, uv, tint);
        true
    }

    /// Classic container panel (`#C6C6C6` with bevelled edges) for fallbacks.
    pub(crate) fn panel(&mut self, r: [f32; 4]) {
        let [x, y, w, h] = r;
        self.fill([x + 1.0, y, w - 2.0, h], [0, 0, 0, 255]);
        self.fill([x, y + 1.0, w, h - 2.0], [0, 0, 0, 255]);
        self.fill([x + 1.0, y + 1.0, w - 2.0, h - 2.0], [255, 255, 255, 255]);
        self.fill([x + 3.0, y + 3.0, w - 4.0, h - 4.0], [85, 85, 85, 255]);
        self.fill([x + 3.0, y + 3.0, w - 6.0, h - 6.0], [198, 198, 198, 255]);
    }

    /// Opaque full-screen black first, so the renderer can skip the 3D scene.
    pub(crate) fn opaque_base(&mut self) {
        self.list.rect([0.0, 0.0, self.w, self.h], [0, 0, 0, 255]);
    }

    /// BTA options-style background: `background.png` tiled every 32 logical pixels,
    /// tinted `#404040`.
    pub(crate) fn dirt_background(&mut self) {
        self.opaque_base();
        self.dirt([0.0, 0.0, self.lw, self.lh], [64, 64, 64, 255]);
    }

    /// Dirt tiles over a logical rectangle (tile origin follows the rectangle).
    pub(crate) fn dirt(&mut self, r: [f32; 4], tint: Rgba) {
        let [x, y, w, h] = self.px(r);
        // background.png is 16x16; one tile spans 32 logical pixels.
        self.list.nine_slice(
            UiSprite::DirtBackground,
            x,
            y,
            w,
            h,
            [0.0; 4],
            2.0 * self.s,
            tint,
        );
    }

    /// `drawDefaultBackground` over a live world: dark translucent gradient.
    pub(crate) fn world_scrim(&mut self) {
        let r = [0.0, 0.0, self.lw, self.lh];
        self.gradient(r, [16, 16, 16, 0xC0], [16, 16, 16, 0xD0]);
    }

    /// Text width in logical pixels.
    pub(crate) fn width(&self, t: &str) -> f32 {
        (self.measure)(t)
    }

    /// Shadowed text at a logical position (snapped to device pixels).
    pub(crate) fn text(&mut self, x: f32, y: f32, t: &str, color: Rgba) {
        let s = self.s;
        self.list
            .text_shadow([(x * s).round(), (y * s).round()], t, s, color);
    }

    /// Text without shadow (container titles).
    pub(crate) fn text_flat(&mut self, x: f32, y: f32, t: &str, color: Rgba) {
        let s = self.s;
        self.list
            .text([(x * s).round(), (y * s).round()], t, s, color);
    }

    /// Shadowed text centered on `cx` like `drawCenteredString`:
    /// `int(cx) - width / 2` with integer division.
    pub(crate) fn centered(&mut self, cx: f32, y: f32, t: &str, color: Rgba) {
        let x = centered_left(cx, self.width(t));
        self.text(x, y, t, color);
    }

    /// Shadowed text drawn at an extra integer `zoom` over the GUI scale.
    pub(crate) fn text_zoom(&mut self, cx: f32, y: f32, t: &str, zoom: f32, color: Rgba) {
        let s = self.s * zoom;
        let x = cx * self.s - self.width(t) * s / 2.0;
        self.list
            .text_shadow([x.round(), (y * self.s).round()], t, s, color);
    }

    /// `t` shortened with "..." so it fits `max` logical pixels.
    pub(crate) fn ellipsize(&self, t: &str, max: f32) -> String {
        if self.width(t) <= max {
            return t.to_string();
        }
        let dots = self.width("...");
        let mut out = String::new();
        for c in t.chars() {
            out.push(c);
            if self.width(&out) + dots > max {
                out.pop();
                break;
            }
        }
        out + "..."
    }

    pub(crate) fn hovered(&self, r: [f32; 4]) -> bool {
        inside(r, self.mouse)
    }

    fn clicked(&mut self, r: [f32; 4]) -> bool {
        let hit = self.input.pressed && !self.consumed && self.hovered(r);
        if hit {
            self.consumed = true;
        }
        hit
    }

    /// The stone button body (normal, highlighted or disabled sprite).
    fn button_body(&mut self, r: [f32; 4], enabled: bool, hover: bool) {
        match (enabled, hover) {
            (false, _) => self.nine(UiSprite::ButtonDisabled, r, BUTTON_DISABLED_CUTS, WHITE),
            (true, true) => self.nine(UiSprite::ButtonHighlighted, r, BUTTON_CUTS, WHITE),
            (true, false) => self.nine(UiSprite::Button, r, BUTTON_CUTS, WHITE),
        }
    }

    fn button_label(&mut self, r: [f32; 4], label: &str, color: Rgba) {
        let t = self.ellipsize(label, r[2] - 6.0);
        self.centered(r[0] + r[2] / 2.0, r[1] + (r[3] - 8.0) / 2.0, &t, color);
    }

    /// BTA 9-slice stone button; returns true when clicked.
    pub(crate) fn button(&mut self, r: [f32; 4], label: &str, enabled: bool) -> bool {
        let hover = enabled && self.hovered(r);
        self.button_body(r, enabled, hover);
        let color = match (enabled, hover) {
            (false, _) => BUTTON_DISABLED,
            (true, true) => BUTTON_HOVER,
            (true, false) => BUTTON_TEXT,
        };
        self.button_label(r, label, color);
        let hit = enabled && self.clicked(r);
        self.clicks += u32::from(hit);
        hit
    }

    /// Horizontal slider over `0..=1`: disabled-button track with an 8 px stone knob.
    /// Returns `Some(v)` while dragging; [`Ui::dragging`] reports when the drag ends.
    pub(crate) fn slider(&mut self, r: [f32; 4], label: &str, value: f32) -> Option<f32> {
        let id = self.next_id;
        self.next_id += 1;
        if self.input.pressed && !self.consumed && self.hovered(r) {
            *self.drag = Some(id);
            self.consumed = true;
        }
        let active = *self.drag == Some(id);
        let mut v = value.clamp(0.0, 1.0);
        if active {
            v = ((self.mouse[0] - r[0] - 4.0) / (r[2] - 8.0)).clamp(0.0, 1.0);
        }
        let hover = active || self.hovered(r);
        self.nine(UiSprite::ButtonDisabled, r, BUTTON_DISABLED_CUTS, WHITE);
        let knob = [(r[0] + v * (r[2] - 8.0)).round(), r[1], 8.0, r[3]];
        self.button_body(knob, true, hover);
        self.button_label(r, label, if hover { BUTTON_HOVER } else { BUTTON_TEXT });
        active.then_some(v)
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Allocate the next positional widget id (sliders, drags).
    pub(crate) fn next_widget_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub(crate) fn set_drag(&mut self, id: u32) {
        *self.drag = Some(id);
    }

    pub(crate) fn is_dragging(&self, id: u32) -> bool {
        *self.drag == Some(id)
    }

    /// Minecraft text field (`#A0A0A0` frame, black body); returns true on edits.
    pub(crate) fn text_field(
        &mut self,
        r: [f32; 4],
        text: &mut String,
        focused: bool,
        max: usize,
    ) -> bool {
        self.fill([r[0] - 1.0, r[1] - 1.0, r[2] + 2.0, r[3] + 2.0], GRAY);
        self.fill(r, [0, 0, 0, 255]);
        let mut changed = false;
        if focused {
            for c in self.input.text.chars() {
                if !c.is_control() && c.is_ascii() && text.chars().count() < max {
                    text.push(c);
                    changed = true;
                }
            }
            if self.input.backspace {
                changed |= text.pop().is_some();
            }
        }
        let shown = if focused {
            format!("{text}_")
        } else {
            text.clone()
        };
        let room = r[2] - 8.0;
        let mut tail: Vec<char> = shown.chars().collect();
        while !tail.is_empty() && self.width(&tail.iter().collect::<String>()) > room {
            tail.remove(0);
        }
        let tail: String = tail.into_iter().collect();
        self.text(r[0] + 4.0, r[1] + (r[3] - 8.0) / 2.0, &tail, BUTTON_TEXT);
        changed
    }

    /// [`Ui::text_field`] that shows a dimmed `hint` (and no cursor) while empty.
    pub(crate) fn text_field_hint(
        &mut self,
        r: [f32; 4],
        text: &mut String,
        focused: bool,
        max: usize,
        hint: &str,
        hint_color: Rgba,
    ) -> bool {
        let empty_before = text.is_empty();
        let typed = focused && (!self.input.text.is_empty() || self.input.backspace);
        if empty_before && !typed {
            self.fill([r[0] - 1.0, r[1] - 1.0, r[2] + 2.0, r[3] + 2.0], GRAY);
            self.fill(r, [0, 0, 0, 255]);
            self.text(r[0] + 4.0, r[1] + (r[3] - 8.0) / 2.0, hint, hint_color);
            return false;
        }
        let changed = self.text_field(r, text, focused, max);
        if text.is_empty() {
            self.fill(r, [0, 0, 0, 255]);
            self.text(r[0] + 4.0, r[1] + (r[3] - 8.0) / 2.0, hint, hint_color);
        }
        changed
    }

    /// One `18x18` slot frame whose 16x16 item area starts at `(x, y)`.
    pub(crate) fn slot_frame(&mut self, x: f32, y: f32) {
        self.sprite_uv(
            UiSprite::ContainerInventory,
            [x - 1.0, y - 1.0, 18.0, 18.0],
            SLOT_UV,
            WHITE,
        );
    }

    /// BTA tooltip: tiled `inner.png` under a 9-slice `border.png`.
    pub(crate) fn tooltip(&mut self, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        let tw = lines.iter().map(|l| self.width(l)).fold(0.0, f32::max);
        let th = 8.0 + 10.0 * (lines.len() - 1) as f32;
        let mut x = self.mouse[0] + 12.0;
        let mut y = self.mouse[1] - 12.0;
        if x + tw + 4.0 > self.lw {
            x = (self.mouse[0] - 16.0 - tw).max(4.0);
        }
        y = y.clamp(4.0, (self.lh - th - 4.0).max(4.0));
        let r = [x - 4.0, y - 4.0, tw + 8.0, th + 8.0];
        self.nine(UiSprite::TooltipInner, r, [0.0; 4], WHITE);
        self.nine(UiSprite::TooltipBorder, r, TOOLTIP_CUTS, WHITE);
        for (i, l) in lines.iter().enumerate() {
            let c = if i == 0 { WHITE } else { GRAY };
            self.text(x, y + i as f32 * 10.0, l, c);
        }
    }
}

/// Information shown on the title screen and the F3 overlay.
#[derive(Clone, Debug, Default)]
pub(crate) struct SystemInfo {
    pub(crate) gpu_name: String,
    pub(crate) backend: String,
    pub(crate) driver: String,
    pub(crate) mdi: bool,
    pub(crate) mdi_count: bool,
    pub(crate) gpu_culling: bool,
    pub(crate) cache: Option<PathBuf>,
}

/// Live performance numbers for the F3 overlay.
#[derive(Clone, Debug, Default)]
pub(crate) struct DebugInfo {
    pub(crate) fps: f64,
    pub(crate) median_ms: f64,
    pub(crate) p95_ms: f64,
    pub(crate) p99_ms: f64,
    pub(crate) rss_mib: f64,
    pub(crate) resident_sections: usize,
    pub(crate) drawn_sections: usize,
    pub(crate) drawn_quads: u32,
    pub(crate) mesh_jobs: usize,
    pub(crate) chunks_loaded: usize,
    pub(crate) chunks_in_flight: usize,
    pub(crate) render_distance: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    Title,
    Worlds,
    Create,
    AssetPacks,
    Options,
    Pause,
    Inventory,
    Death,
    /// Confirm deleting the native world with this directory name.
    ConfirmDelete(String),
    Loading(String),
    Chat,
    Guidebook,
    Achievements,
    SignEdit,
    /// Opens the Options screen on its Controls page.
    Controls,
    /// `ScreenStats` (General / Blocks / Items).
    Stats,
    /// `ScreenPhotoMode` (isometric orthographic camera).
    PhotoMode,
    /// `ScreenWorldSettings` opened from Create World.
    WorldSettings,
    /// `ScreenSleepSP`: in bed until the night skips.
    Sleep,
    /// `ScreenPaintingPicker` (using a painting in the air).
    PaintingPicker,
}

#[derive(Clone, Debug)]
pub(crate) struct CreateForm {
    pub(crate) name: String,
    pub(crate) seed: String,
    pub(crate) world_type: WorldType,
    pub(crate) creative: bool,
    pub(crate) cheats: bool,
    pub(crate) focus: u8,
    /// `Survival`, `Creative`, `Hardcore`, `Adventure`.
    pub(crate) mode: u8,
    /// Placeholder seed shown in the empty Seed field (used when it stays empty).
    pub(crate) seed_hint: i64,
    /// Game rules toggled on World Settings (`doDaylightCycle`, ...).
    pub(crate) rules: [bool; 4],
}

impl Default for CreateForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            seed: String::new(),
            world_type: WorldType::OverworldDefault,
            creative: false,
            cheats: false,
            focus: 0,
            mode: 0,
            seed_hint: 0,
            rules: [true, true, true, true],
        }
    }
}

/// Things the GUI asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    OpenWorld(PathBuf),
    Prepare,
    ImportPrism(usize),
    DeleteWorld(String),
    CreateWorld {
        name: String,
        seed: i64,
        world_type: WorldType,
        creative: bool,
        cheats: bool,
    },
    Resume,
    SaveQuit,
    Respawn,
    Quit,
    /// Options changed; `rebuild` means meshes/renderer state must be refreshed.
    ConfigChanged {
        rebuild: bool,
    },
    /// A container gesture (applied with [`menu::apply`]).
    Menu(menu::MenuOp),
    /// A chat line or `/command`.
    Chat(String),
    /// Sign text confirmed in the editor.
    SignDone(BlockPos, [String; 4]),
    CloseScreen,
    /// Open a directory in the desktop file manager.
    OpenFolder(PathBuf),
    /// `InputCommand::WakeUp` from the sleep screen.
    WakeUp,
    /// Photo Mode "Take Screenshot".
    PhotoScreenshot,
    /// Open a web page in the desktop browser.
    OpenUrl(String),
    /// `ScreenPaintingPicker` choice: index into `bta_world::art::ART`.
    SetPaintingArt(usize),
}

pub(crate) struct GuiState {
    pub(crate) stack: Vec<Screen>,
    pub(crate) drag: Option<u32>,
    pub(crate) selected_world: Option<usize>,
    pub(crate) selected_prism: Option<usize>,
    /// World list scroll, logical pixels.
    pub(crate) scroll: f32,
    pub(crate) form: CreateForm,
    pub(crate) native: Vec<WorldSummary>,
    pub(crate) prism: Vec<PrismWorldSummary>,
    pub(crate) status: Option<(String, Instant)>,
    pub(crate) show_f3: bool,
    /// F1: hide the HUD (and hand).
    pub(crate) hud_hidden: bool,
    /// Title backdrop the screen wants displayed (`BtaRenderer::set_title_backdrop`).
    pub(crate) backdrop: Option<usize>,
    /// Splash shown under the logo (index into `PreparedAssets::splashes`).
    pub(crate) splash: Option<usize>,
    /// Open container: cursor stack, crafting grid, kind.
    pub(crate) menu: menu::MenuState,
    pub(crate) creative: containers::CreativeState,
    pub(crate) chat: screens::ChatState,
    pub(crate) guide: screens::GuideState,
    pub(crate) options: options::OptionsState,
    /// Hovered guidebook ribbon label (tooltip drawn last).
    guide_tip: Option<String>,
    pub(crate) stats: overlays::StatsState,
    pub(crate) photo: photo::PhotoState,
    /// `ScreenPaintingPicker` carousel.
    pub(crate) painting: painting::PaintingPicker,
    /// `MusicToast`: `(title, artist, shown at)`.
    pub(crate) music_toast: Option<(String, String, Instant)>,
    /// Stack under the cursor in a container screen this frame (`R`/`U` lookups).
    pub(crate) hover_item: Option<bta_world::ItemStack>,
    /// `ScreenFlag` tool and colour.
    pub(crate) flag: flag::FlagEditor,
    /// Inventory overlay icon clicked this frame (toggles `config.overlays[i]`).
    overlay_click: Option<usize>,
    pub(crate) ach_view: screens::AchievementView,
    pub(crate) achievements: achievements::Achievements,
    /// Player score shown on the pause screen (`PlayerLocal.getScore`).
    pub(crate) score: i32,
    /// Save's `HotbarOffset` (0, 9, 18 or 27): the Sim rotates the inventory so the
    /// active hotbar page is slots 0..9; container panels show the unrotated order.
    pub(crate) hotbar_offset: usize,
    pub(crate) sign: Option<screens::SignEdit>,
    /// Keybind waiting for a key on the Controls screen.
    pub(crate) rebinding: Option<&'static str>,
    slot_drag: Option<(menu::Button, Vec<menu::SlotRef>)>,
    last_slot_click: Option<(menu::SlotRef, Instant)>,
    title_since: Instant,
    epoch: Instant,
    backdrop_seed: usize,
    held_name: Option<(u16, Instant)>,
    last_click: Option<(usize, Instant)>,
    button_clicked: bool,
}

/// Shown when the prepared assets carry no `splashes.txt`.
const FALLBACK_SPLASH: &str = "Better than Adventure!";

impl Default for GuiState {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as usize);
        Self {
            stack: vec![],
            drag: None,
            selected_world: None,
            selected_prism: None,
            scroll: 0.0,
            form: CreateForm::default(),
            native: vec![],
            prism: vec![],
            status: None,
            show_f3: false,
            hud_hidden: false,
            backdrop: None,
            splash: None,
            menu: menu::MenuState::default(),
            creative: containers::CreativeState::default(),
            chat: screens::ChatState::default(),
            guide: screens::GuideState::default(),
            options: options::OptionsState::default(),
            guide_tip: None,
            stats: overlays::StatsState::default(),
            photo: photo::PhotoState::default(),
            painting: painting::PaintingPicker::default(),
            music_toast: None,
            hover_item: None,
            overlay_click: None,
            flag: flag::FlagEditor::default(),
            ach_view: screens::AchievementView::default(),
            achievements: achievements::Achievements::default(),
            score: 0,
            hotbar_offset: 0,
            sign: None,
            rebinding: None,
            slot_drag: None,
            last_slot_click: None,
            title_since: Instant::now(),
            epoch: Instant::now(),
            backdrop_seed: seed,
            held_name: None,
            last_click: None,
            button_clicked: false,
        }
    }
}

/// Read-only context screens draw from.
pub(crate) struct GuiContext<'a> {
    pub(crate) config: &'a mut GameConfig,
    pub(crate) sim: Option<&'a Sim>,
    pub(crate) assets: &'a PreparedAssets,
    /// Atlas layer of a stack's 2D icon (`BtaRenderer::item_stack_icon_layer`).
    pub(crate) icon: &'a dyn Fn(u16, i16) -> u16,
    /// Logical width of a string at scale 1 (`BtaRenderer::measure_text(t, 1.0)`).
    pub(crate) measure: &'a dyn Fn(&str) -> f32,
    pub(crate) info: &'a SystemInfo,
    pub(crate) debug: Option<&'a DebugInfo>,
    pub(crate) preparing: bool,
}

/// Seed text: integers are used as-is, anything else hashes like Java's `String.hashCode`.
pub(crate) fn parse_seed(text: &str) -> Option<i64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(v) = t.parse::<i64>() {
        return Some(v);
    }
    let mut h: i32 = 0;
    for u in t.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(u));
    }
    Some(i64::from(h))
}

pub(crate) fn world_type_label(t: WorldType) -> &'static str {
    match t {
        WorldType::OverworldDefault => "Overworld Default",
        WorldType::OverworldExtended => "Overworld Extended",
        WorldType::Flat => "Flat",
        preset => short_world_type(preset.key()),
    }
}

/// World types offered by Create World (every overworld preset, flat and empty).
pub(crate) fn creatable_world_types() -> Vec<WorldType> {
    let mut v: Vec<WorldType> = WorldType::ALL
        .into_iter()
        .filter(|t| !t.key().starts_with("minecraft:nether"))
        .collect();
    // BTA lists the two defaults first.
    v.sort_by_key(|t| match t {
        WorldType::OverworldDefault => 0,
        WorldType::OverworldExtended => 1,
        _ => 2,
    });
    v
}

fn world_type_def(assets: &PreparedAssets, t: WorldType) -> Option<&str> {
    assets
        .registry
        .world_types
        .iter()
        .find(|d| d.key == t.key())
        .map(|d| d.translation_key.as_str())
}

/// `worldType.*.name` from the language files.
pub(crate) fn world_type_name(assets: &PreparedAssets, t: WorldType) -> String {
    world_type_def(assets, t)
        .and_then(|k| assets.lang.get(&format!("{k}.name")).map(str::to_string))
        .unwrap_or_else(|| world_type_label(t).to_string())
}

/// `worldType.*.desc` lines for the tooltip.
pub(crate) fn world_type_description(assets: &PreparedAssets, t: WorldType) -> Option<Vec<String>> {
    let k = world_type_def(assets, t)?;
    let desc = assets.lang.get(&format!("{k}.desc"))?;
    Some(
        std::iter::once(world_type_name(assets, t))
            .chain(desc.split("\\n").map(str::to_string))
            .collect(),
    )
}

pub(crate) fn short_world_type(key: &str) -> &str {
    key.rsplit(':').next().unwrap_or(key)
}

pub(crate) fn block_name(assets: &PreparedAssets, id: u16) -> String {
    assets
        .registry
        .blocks
        .iter()
        .find(|b| b.id == id)
        .map_or_else(
            || format!("block {id}"),
            |b| assets.lang.name_of(&b.translation_key).to_string(),
        )
}

/// `Lang.item_stack_name`: the subtype-aware display name of a stack (wool
/// colours, log species...), falling back to the base item's translation.
pub(crate) fn stack_name(assets: &PreparedAssets, id: u16, meta: i16) -> String {
    match assets.lang.item_stack_name(&assets.registry, id, meta) {
        Some(n) => n.to_string(),
        None => item_name(assets, id),
    }
}

pub(crate) fn item_name(assets: &PreparedAssets, id: u16) -> String {
    assets
        .registry
        .items
        .iter()
        .find(|i| i.id == id)
        .map_or_else(
            || format!("item {id}"),
            |i| assets.lang.name_of(&i.translation_key).to_string(),
        )
}

const SEASON_COLORMAPS: [&str; 4] = [
    "overworld_spring",
    "overworld_summer",
    "overworld_fall",
    "overworld_winter",
];

/// Draw an item icon at logical `(x, y)`: blocks whose BTA item model renders in 3D
/// (`item_render_hints.json`) become isometric cubes from their top/south/east faces
/// with the inventory grass/foliage tint; everything else (torches, tools, food...)
/// uses its flat 2D item sprite.
pub(crate) fn draw_item_icon(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    stack: ItemStack,
    x: f32,
    y: f32,
    size: f32,
) {
    let assets = ctx.assets;
    let id = stack.id;
    if assets.item_is_render_3d(id) {
        let block = assets
            .registry
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.block_id)
            .unwrap_or(id);
        let v = assets
            .visuals
            .get(usize::from(block), stack.meta.clamp(0, 15) as u8);
        let [_, top, _, south, _, east] = v.side_layers;
        if top != 0 || south != 0 || east != 0 {
            let season = ctx.sim.map_or(1, |s| s.seasons.season() as usize);
            let tint = v
                .tint
                .colormap_name()
                .and_then(|k| assets.colormaps.get(k, SEASON_COLORMAPS[season]))
                .map_or(WHITE, |map| {
                    let c = map.sample(0.5, 1.0);
                    [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
                });
            let s = ui.s;
            // Real model cuboids (slabs, stairs, fences, chests...); plain cubes
            // fall back to the three-face icon.
            let meta = stack.meta.clamp(0, 15) as u8;
            if !ui
                .list
                .iso_block_model(assets, block, meta, tint, tint, x * s, y * s, size * s)
            {
                ui.list
                    .iso_block_icon(top, south, east, tint, tint, x * s, y * s, size * s);
            }
            return;
        }
    }
    let r = ui.px([x, y, size, size]);
    ui.list.atlas_icon(r, (ctx.icon)(id, stack.meta));
}

/// Icon plus the shadowed stack count (bottom-right, like `renderItemOverlayIntoGUI`).
fn draw_stack(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, stack: ItemStack, x: f32, y: f32) {
    draw_item_icon(ui, ctx, stack, x, y, 16.0);
    if stack.count > 1 {
        let t = stack.count.to_string();
        let tx = x + 17.0 - ui.width(&t);
        ui.text(tx, y + 9.0, &t, WHITE);
    }
}

fn facing(yaw: f32) -> &'static str {
    match (((yaw.rem_euclid(360.0) + 45.0) / 90.0) as i32) % 4 {
        0 => "south (+Z)",
        1 => "west (-X)",
        2 => "north (-Z)",
        _ => "east (+X)",
    }
}

fn biome_key_at(sim: &Sim, p: BlockPos) -> Option<String> {
    let sp = bta_world::SectionPos {
        x: p.x >> 4,
        y: p.y.clamp(0, 255) >> 4,
        z: p.z >> 4,
    };
    let n = sim.world.snapshot_section_3x3(sp)?;
    let (s, ly) = match n.sections[13].as_ref() {
        Some(s) => (s.clone(), (p.y.clamp(0, 255) & 15) as usize),
        None => {
            // Upper empty air sections are pruned; Overworld biomes match column section 0.
            let base = sim.world.snapshot_section_3x3(bta_world::SectionPos {
                x: sp.x,
                y: 0,
                z: sp.z,
            })?;
            (base.sections[13].as_ref()?.clone(), 0)
        }
    };
    let id = s.get_biome((p.x & 15) as usize, ly, (p.z & 15) as usize);
    n.biome_registry
        .iter()
        .find(|(_, v)| **v == i32::from(id))
        .map(|(k, _)| k.clone())
}

fn biome_at(sim: &Sim, p: BlockPos) -> Option<String> {
    biome_key_at(sim, p).map(|k| short_world_type(&k).to_string())
}

fn biome_display_name(sim: &Sim, assets: &PreparedAssets, p: BlockPos) -> Option<String> {
    let key = biome_key_at(sim, p)?;
    if let Some(def) = assets
        .registry
        .biomes
        .iter()
        .find(|b| b.registry_key == key)
        && let Some(label) = assets.lang.get(&def.translation_key)
    {
        return Some(label.to_string());
    }
    let short = short_world_type(&key);
    let tail = short.rsplit('.').next().unwrap_or(short);
    Some(
        tail.split('_')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                match c.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn has_item_containing(sim: &Sim, assets: &PreparedAssets, needle: &str) -> bool {
    sim.inventory.slots.iter().flatten().any(|st| {
        assets
            .registry
            .items
            .iter()
            .find(|i| i.id == st.id)
            .is_some_and(|i| i.namespace_id.contains(needle))
    })
}

fn format_floor10(v: f64) -> String {
    let scaled = (v * 10.0).trunc() / 10.0;
    format!("{scaled:.1}")
}

/// BTA `HudComponentInfoOverlay`: top-left coords, direction, time, season, biome.
/// In Creative all lines show; in Survival Compass/Clock/Calendar gate their sections.
fn draw_info_overlay(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, sim: &Sim) {
    let creative = sim.player.creative;
    let show_compass = creative || has_item_containing(sim, ctx.assets, "tool_compass");
    let show_clock = creative || has_item_containing(sim, ctx.assets, "tool_clock");
    let show_calendar = creative || has_item_containing(sim, ctx.assets, "tool_calendar");
    let mut lines: Vec<String> = Vec::with_capacity(5);
    let p = sim.player.position;
    let on = ctx.config.overlays;
    if show_compass && on[0] {
        lines.push(format!(
            "x: {} y: {} z: {}",
            format_floor10(p.x),
            format_floor10(p.y),
            format_floor10(p.z),
        ));
    }
    if show_compass && on[1] {
        let dir = ["North", "East", "South", "West"]
            [((sim.player.yaw * 4.0 / 360.0 + 0.5).floor() as i32 + 2).rem_euclid(4) as usize];
        lines.push(dir.into());
    }
    if show_clock && on[2] {
        let t = sim.seasons.time;
        let ticks = t.rem_euclid(24000);
        let hours = (ticks / 1000 + 6) % 24;
        let mins = ((ticks % 1000) * 60) / 1000;
        let day = t.div_euclid(24000);
        lines.push(format!("{hours}:{mins:02} Day {day}"));
    }
    if show_calendar && on[3] {
        let season = match sim.seasons.season() {
            bta_world::seasons::Season::Spring => "Spring",
            bta_world::seasons::Season::Summer => "Summer",
            bta_world::seasons::Season::Fall => "Fall",
            bta_world::seasons::Season::Winter => "Winter",
        };
        lines.push(season.into());
    }
    if show_calendar && on[4] {
        let bp = BlockPos {
            x: p.x.floor() as i32,
            y: p.y.floor() as i32,
            z: p.z.floor() as i32,
        };
        if let Some(biome) = biome_display_name(sim, ctx.assets, bp) {
            lines.push(biome);
        }
    }
    // LayoutAbsolute(0, 0, TOP_LEFT) at SCREEN_PADDING, text inset by two pixels.
    let o = HUD_PADDING + 2.0;
    for (i, line) in lines.iter().enumerate() {
        ui.text(o, o + i as f32 * 10.0, line, WHITE);
    }
}

/// `GameSettings.SCREEN_PADDING` default used by BTA's HUD layouts.
pub(crate) const HUD_PADDING: f32 = 2.0;
/// `HudComponentHotbar` size: the 6 px page strip plus the 182 px `hotbar.png`.
pub(crate) const HOTBAR_SIZE: [f32; 2] = [187.0, 22.0];

/// Top-left of the BTA hotbar component: `LayoutAbsolute(0.5, 1.0, BOTTOM_CENTER)`,
/// i.e. `pad + (int)(0.5 * (w - 2 pad)) - (int)(187 * 0.5)` and `h - pad - 22`.
pub(crate) fn hotbar_origin(lw: f32, lh: f32) -> [f32; 2] {
    let pad = HUD_PADDING;
    let x = pad + ((0.5 * (lw - 2.0 * pad)) as i32) as f32 - (HOTBAR_SIZE[0] * 0.5).floor();
    let y = pad + ((lh - 2.0 * pad) as i32) as f32 - HOTBAR_SIZE[1];
    [x, y]
}

/// `HudComponentCrosshair` (15x15, `LayoutAbsolute(0.5, 0.5, CENTER)`): top-left
/// `pad + (int)(0.5 * (w - 2 pad)) - (int)(15 * 0.5)` on each axis.
pub(crate) fn crosshair_origin(lw: f32, lh: f32) -> [f32; 2] {
    let pad = HUD_PADDING;
    let axis = |v: f32| pad + ((0.5 * ((v as i32) as f32 - 2.0 * pad)) as i32) as f32 - 7.0;
    [axis(lw), axis(lh)]
}

/// `drawStringCentered`: the left edge `int(cx) - int(width / 2)`.
pub(crate) fn centered_left(cx: f32, width: f32) -> f32 {
    cx.floor() - (width / 2.0).floor()
}

/// `HudComponentDynamicTooltip` text top: `LayoutSnap(HOTBAR, ..., 0, -29)`, the
/// same in survival and creative.
pub(crate) fn held_tooltip_y(lh: f32) -> f32 {
    lh - 59.0
}

/// `HudComponentHotbar`: the page strip index `((HotbarOffset + 27) % 36) / 9`.
pub(crate) fn hotbar_selector_index(offset: u8) -> u8 {
    ((offset % 36 + 27) % 36) / 9
}

/// BTA bubble counts `(full, popping)` for an air supply out of 300.
pub(crate) fn air_bubbles(air: i32) -> (i32, i32) {
    let ceil_div = |a: i32| (a * 10 + 299).div_euclid(300);
    let full = ceil_div(air - 2).max(0);
    let pop = (ceil_div(air) - full).max(0);
    (full, pop)
}

/// In-game HUD: inverted crosshair, hotbar, held item name, hearts, armor and air,
/// plus the F3 overlay when `show_f3` is set.
fn draw_hud(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, held_alpha: f32, show_f3: bool) {
    let Some(sim) = ctx.sim else { return };
    let (lw, lh, s) = (ui.lw, ui.lh, ui.s);
    if !sim.player.dead {
        let [x, y] = crosshair_origin(lw, lh);
        ui.list.crosshair_inverted(x * s, y * s, 15.0 * s);
    }
    // HudComponentHotbar.drawOrientedBackgrounds: hotbar at +5, the page strip
    // `hotbar_selector<n>` with `n = ((HotbarOffset + 27) % 36) / 9` (3 for the
    // first page) and the selection.
    let [cx, hy] = hotbar_origin(lw, lh);
    let hx = cx + 5.0;
    ui.sprite(UiSprite::Hotbar, hx, hy, 182.0, 22.0, WHITE);
    let strip = format!(
        "gui/sprites/hud/hotbar_selector{}.png",
        hotbar_selector_index(sim.inventory.hotbar_offset)
    );
    if let Some(strip) = sheets::pixel_sprite(ctx.assets, &strip) {
        ui.pixel_sprite(&strip, cx, hy, 1.0);
    }
    let sel = f32::from(sim.inventory.selected.min(8));
    let carrying = sim.player.held_object.is_some();
    if carrying
        && let Some(locked) =
            sheets::pixel_sprite(ctx.assets, "gui/sprites/hud/hotbar_selection_locked.png")
    {
        ui.pixel_sprite(&locked, cx + 4.0 + sel * 20.0, hy - 1.0, 1.0);
    } else {
        ui.sprite(
            UiSprite::HotbarSelection,
            cx + 4.0 + sel * 20.0,
            hy - 1.0,
            24.0,
            24.0,
            if carrying { [230, 178, 98, 255] } else { WHITE },
        );
    }
    for (i, slot) in sim.inventory.hotbar().iter().enumerate() {
        if let Some(it) = *slot {
            draw_stack(ui, ctx, it, cx + 8.0 + i as f32 * 20.0, hy + 3.0);
        }
    }
    let survival = !sim.player.creative;
    if survival {
        let p = &sim.player;
        let hearts_y = hy - 10.0;
        for i in 0..10 {
            let x = hx + i as f32 * 8.0;
            // Hearts shake at low health (GuiIngame uses a per-tick random).
            let jitter = if p.health <= 4 {
                ((sim.ticks as i64 * 312_871 + i as i64 * 7).rem_euclid(3) - 1) as f32
            } else {
                0.0
            };
            let y = hearts_y + jitter;
            ui.sprite(UiSprite::HeartContainer, x, y, 9.0, 9.0, WHITE);
            let n = i * 2 + 1;
            if n < p.health {
                ui.sprite(UiSprite::HeartFull, x, y, 9.0, 9.0, WHITE);
            } else if n == p.health {
                ui.sprite(UiSprite::HeartHalf, x, y, 9.0, 9.0, WHITE);
            }
            // Queued food healing: preview hearts up to `health + queued`.
            let goal = (p.health + p.queued_healing()).min(20);
            let queued = |hp: i32| hp > p.health && hp <= goal;
            let name = match (queued(n), queued(n + 1)) {
                (true, true) => Some("full"),
                (false, true) => Some("half_right"),
                (true, false) => Some("half"),
                _ => None,
            };
            if let Some(name) = name {
                let rel = format!("gui/sprites/hud/heart/survival/preview/{name}.png");
                if let Some(spr) = sheets::pixel_sprite(ctx.assets, &rel) {
                    ui.pixel_sprite(&spr, x, y, 1.0);
                }
            }
        }
        if p.armor_points > 0 {
            let y = hearts_y - 10.0;
            for i in 0..10 {
                let n = i * 2 + 1;
                let sprite = if n < p.armor_points {
                    UiSprite::ArmorFull
                } else if n == p.armor_points {
                    UiSprite::ArmorHalf
                } else {
                    UiSprite::ArmorEmpty
                };
                ui.sprite(sprite, hx + i as f32 * 8.0, y, 9.0, 9.0, WHITE);
            }
        }
        if p.air_supply < 300 {
            let (full, pop) = air_bubbles(p.air_supply);
            let x0 = hx + 182.0 - 81.0;
            for i in 0..(full + pop).min(10) {
                let sprite = if i < full {
                    UiSprite::AirFull
                } else {
                    UiSprite::AirPop
                };
                ui.sprite(sprite, x0 + i as f32 * 8.0, hearts_y, 9.0, 9.0, WHITE);
            }
        }
    }
    let alpha = if carrying { 1.0 } else { held_alpha };
    if alpha > 0.0
        && let Some(it) = sim.displayed_item()
    {
        let name = stack_name(ctx.assets, it.id, it.meta);
        let y = held_tooltip_y(lh);
        let a = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
        ui.centered(lw / 2.0, y, &name, [255, 255, 255, a]);
    }
    if show_f3 {
        draw_f3(ui, ctx, sim);
    } else {
        draw_info_overlay(ui, ctx, sim);
    }
}

fn draw_f3(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, sim: &Sim) {
    let p = sim.player.position;
    let eye = sim.player.eye();
    let block = |v: glam::DVec3| BlockPos {
        x: v.x.floor() as i32,
        y: v.y.floor() as i32,
        z: v.z.floor() as i32,
    };
    let (bp, ebp) = (block(p), block(eye));
    let light = sim.world.packed_light(ebp);
    let t = sim.seasons.time;
    let mut left = vec![format!(
        "BTA-Rust {} (Better than Adventure! 8.0.1)",
        env!("CARGO_PKG_VERSION")
    )];
    if let Some(d) = ctx.debug {
        left.push(format!(
            "{:.0} fps ({:.2} ms, p95 {:.2}, p99 {:.2})",
            d.fps, d.median_ms, d.p95_ms, d.p99_ms
        ));
        left.push(format!(
            "C: {}/{} sections, {} quads, {} jobs",
            d.drawn_sections, d.resident_sections, d.drawn_quads, d.mesh_jobs
        ));
        left.push(format!(
            "Chunks: {} loaded, {} streaming, RD {}",
            d.chunks_loaded, d.chunks_in_flight, d.render_distance
        ));
    }
    left.push(String::new());
    left.push(format!("XYZ: {:.3} / {:.5} / {:.3}", p.x, p.y, p.z));
    left.push(format!("Block: {} {} {}", bp.x, bp.y, bp.z));
    left.push(format!(
        "Chunk: {} {} {} in {} {} {}",
        bp.x & 15,
        bp.y & 15,
        bp.z & 15,
        bp.x >> 4,
        bp.y >> 4,
        bp.z >> 4
    ));
    left.push(format!(
        "Facing: {} ({:.1} / {:.1})",
        facing(sim.player.yaw),
        sim.player.yaw,
        sim.player.pitch
    ));
    left.push(format!(
        "Biome: {}",
        biome_at(sim, bp).unwrap_or_else(|| "?".into())
    ));
    left.push(format!(
        "Season: {:?} ({:.0}%), day {}",
        sim.seasons.season(),
        sim.seasons.progress() * 100.0,
        t.div_euclid(24000)
    ));
    left.push(format!("Time: {}", t.rem_euclid(24000)));
    left.push(format!(
        "Light: {} ({} sky, {} block)",
        (light >> 4).max(light & 15),
        light >> 4,
        light & 15
    ));
    left.push(format!(
        "Mode: {}{}",
        if sim.player.creative {
            "creative"
        } else {
            "survival"
        },
        if sim.player.flying { ", flying" } else { "" }
    ));
    if let Some(hit) = sim.target() {
        left.push(format!(
            "Looking at: {} {} {} ({:?})",
            hit.pos.x, hit.pos.y, hit.pos.z, hit.face
        ));
        left.push(format!(
            "{} ({}:{})",
            block_name(ctx.assets, sim.world.block(hit.pos)),
            sim.world.block(hit.pos),
            sim.world.meta(hit.pos)
        ));
    }
    let info = ctx.info;
    let mut right = vec![
        format!("Rust {} / wgpu", info.backend),
        format!("GPU: {}", info.gpu_name),
        info.driver.clone(),
        format!(
            "MDI {}, count {}, cull {}",
            yes(info.mdi),
            yes(info.mdi_count),
            yes(info.gpu_culling)
        ),
    ];
    if let Some(d) = ctx.debug {
        right.push(format!("Mem: {:.0} MiB", d.rss_mib));
    }
    right.push(format!("Ticks: {}", sim.ticks));
    right.retain(|l| !l.is_empty());

    // Lay out in device pixels at the largest text scale where both columns fit
    // side by side; otherwise stack the right column under the left one.
    let lws: Vec<f32> = left.iter().map(|l| ui.width(l)).collect();
    let rws: Vec<f32> = right.iter().map(|l| ui.width(l)).collect();
    let max_l = lws.iter().copied().fold(0.0, f32::max);
    let max_r = rws.iter().copied().fold(0.0, f32::max);
    let fits = |fs: f32| (max_l + max_r + 8.0) * fs <= ui.w;
    let mut fs = ui.s;
    while fs > 1.0 && !fits(fs) {
        fs -= 1.0;
    }
    let side_by_side = fits(fs);
    let line = 9.0 * fs;
    let bg = [0x50, 0x50, 0x50, 0x90];
    let mut draw = |l: &str, w: f32, x: f32, y: f32| {
        ui.list.rect([x - fs, y - fs, w * fs + 2.0 * fs, line], bg);
        ui.list.text([x, y], l, fs, BUTTON_TEXT);
    };
    for (i, (l, w)) in left.iter().zip(&lws).enumerate() {
        if !l.is_empty() {
            draw(l, *w, 2.0 * fs, 2.0 * fs + i as f32 * line);
        }
    }
    let right_y0 = if side_by_side {
        2.0 * fs
    } else {
        2.0 * fs + (left.len() as f32 + 1.0) * line
    };
    let screen_w = ui.w;
    for (i, (l, w)) in right.iter().zip(&rws).enumerate() {
        let x = if side_by_side {
            screen_w - w * fs - 2.0 * fs
        } else {
            2.0 * fs
        };
        draw(l, *w, x, right_y0 + i as f32 * line);
    }
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

impl GuiState {
    pub(crate) fn top(&self) -> Option<&Screen> {
        self.stack.last()
    }

    /// True when the game view is visible without any menu (cursor should be grabbed).
    pub(crate) fn in_game(&self) -> bool {
        self.stack.is_empty()
    }

    /// `ScreenSleepSP`: open while the player is in bed (from the game view only)
    /// and close again once they wake up.
    pub(crate) fn sync_sleep(&mut self, sleeping: bool) {
        if sleeping && self.in_game() {
            self.push(Screen::Sleep);
        } else if !sleeping && self.top() == Some(&Screen::Sleep) {
            self.pop();
        }
    }

    /// Like singleplayer BTA, only menus such as pause/options stop the world; the
    /// inventory, chat, guidebook, sign editor and death screens keep it running.
    pub(crate) fn sim_paused(&self) -> bool {
        self.stack.iter().any(|s| {
            !matches!(
                s,
                Screen::Inventory
                    | Screen::Death
                    | Screen::Chat
                    | Screen::Guidebook
                    | Screen::SignEdit
                    | Screen::Sleep
            )
        })
    }

    /// Whether the first-person hand should be drawn under the current screens.
    pub(crate) fn shows_hand(&self) -> bool {
        !self
            .stack
            .iter()
            .any(|s| matches!(s, Screen::Death | Screen::Loading(_) | Screen::Title))
    }

    pub(crate) fn push(&mut self, s: Screen) {
        if s == Screen::Controls {
            self.options.page = options::Page::Controls;
            self.options.scroll = 0.0;
            return self.push(Screen::Options);
        }
        self.scroll = 0.0;
        self.slot_drag = None;
        if s == Screen::Title {
            self.title_since = Instant::now();
            self.splash = None;
        }
        self.stack.push(s);
    }

    pub(crate) fn pop(&mut self) {
        self.stack.pop();
        self.slot_drag = None;
        self.rebinding = None;
        self.options.rebinding = None;
        self.drag = None;
    }

    /// Show a chat line (also on the HUD for a few seconds).
    pub(crate) fn chat_line(&mut self, line: impl Into<String>) {
        self.chat.push(line);
    }

    pub(crate) fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    pub(crate) fn refresh_worlds(
        &mut self,
        native: Vec<WorldSummary>,
        prism: Vec<PrismWorldSummary>,
    ) {
        self.native = native;
        self.prism = prism;
        if self.selected_world.is_some_and(|i| i >= self.native.len()) {
            self.selected_world = None;
        }
        if self.selected_prism.is_some_and(|i| i >= self.prism.len()) {
            self.selected_prism = None;
        }
    }

    /// Opacity of the held-item name above the hotbar (2 s, then a short fade).
    fn held_name_alpha(&mut self, sim: Option<&Sim>) -> f32 {
        let held = sim.and_then(|s| s.inventory.held()).map(|s| s.id);
        match (held, self.held_name) {
            (None, _) => {
                self.held_name = None;
                0.0
            }
            (Some(id), Some((cur, at))) if cur == id => {
                let t = at.elapsed().as_secs_f32();
                (1.0 - (t - 2.0) / 0.5).clamp(0.0, 1.0)
            }
            (Some(id), _) => {
                self.held_name = Some((id, Instant::now()));
                1.0
            }
        }
    }

    /// Draw the active screen (or the HUD) and return the actions it requested.
    pub(crate) fn draw(
        &mut self,
        list: &mut UiDrawList,
        w: f32,
        h: f32,
        input: &UiInput,
        ctx: &mut GuiContext<'_>,
    ) -> Vec<Action> {
        list.clear();
        let mut actions = vec![];
        self.hover_item = None;
        let screen = self.top().cloned();
        if !matches!(screen, Some(Screen::Title)) {
            // Outside the title screen the backdrop slot holds the GUI sheet atlas.
            self.backdrop = sheets::atlas().map(|a| a.backdrop_index);
        }
        let held_alpha = self.held_name_alpha(ctx.sim);
        let mut drag = self.drag;
        let measure = ctx.measure;
        {
            let mut ui =
                Ui::with_scale(list, w, h, ctx.config.gui_scale, input, &mut drag, measure);
            let covered = matches!(
                screen,
                Some(Screen::Loading(_) | Screen::Title | Screen::Worlds | Screen::Create)
                    | Some(Screen::AssetPacks | Screen::ConfirmDelete(_) | Screen::WorldSettings)
                    | Some(Screen::PhotoMode)
            );
            let hud =
                ctx.sim.is_some() && !covered && !self.hud_hidden && ctx.config.immersive_mode == 0;
            if hud {
                // The HUD (with the held-item tooltip) keeps rendering behind
                // translucent screens such as ScreenPause and ScreenOptions.
                draw_hud(&mut ui, ctx, held_alpha, self.show_f3 && screen.is_none());
                let chat_open = matches!(screen, Some(Screen::Chat));
                if screen.is_none() || chat_open {
                    self.draw_chat_log(&mut ui, chat_open);
                }
            }
            match screen {
                None => {}
                Some(Screen::Title) => self.title(&mut ui, ctx, &mut actions),
                Some(Screen::Worlds) => self.worlds(&mut ui, &mut actions),
                Some(Screen::Create) => self.create(&mut ui, ctx, &mut actions),
                Some(Screen::AssetPacks) => self.asset_packs(&mut ui, ctx, &mut actions),
                Some(Screen::Options | Screen::Controls) => {
                    self.options_screen(&mut ui, ctx, &mut actions)
                }
                Some(Screen::Stats) => self.stats_screen(&mut ui, ctx, &mut actions),
                Some(Screen::PhotoMode) => self.photo_screen(&mut ui, ctx, &mut actions),
                Some(Screen::WorldSettings) => self.world_settings(&mut ui, ctx),
                Some(Screen::Sleep) => self.sleep_screen(&mut ui, &mut actions),
                Some(Screen::PaintingPicker) => {
                    self.painting_picker_screen(&mut ui, ctx, &mut actions)
                }
                Some(Screen::Pause) => self.pause(&mut ui, ctx, &mut actions),
                Some(Screen::Inventory) => {
                    self.container(&mut ui, ctx, &mut actions);
                    if let Some(k) = self.overlay_click.take() {
                        ctx.config.overlays[k] = !ctx.config.overlays[k];
                        actions.push(Action::ConfigChanged { rebuild: false });
                    }
                }
                Some(Screen::Chat) => self.chat(&mut ui, ctx, &mut actions),
                Some(Screen::Guidebook) => self.guidebook(&mut ui, ctx, &mut actions),
                Some(Screen::Achievements) => self.achievements_screen(&mut ui, ctx, &mut actions),
                Some(Screen::SignEdit) => self.sign_editor(&mut ui, &mut actions),
                Some(Screen::Death) => self.death(&mut ui, &mut actions),
                Some(Screen::ConfirmDelete(dir)) => {
                    self.confirm_delete(&mut ui, &dir, &mut actions)
                }
                Some(Screen::Loading(msg)) => {
                    ui.dirt_background();
                    let (lw, lh) = (ui.lw, ui.lh);
                    ui.centered(lw / 2.0, lh / 2.0 - 4.0, &msg, WHITE);
                }
            }
            if ctx.sim.is_some() && !covered {
                self.draw_toast(&mut ui, ctx);
            }
            if self.top() != Some(&Screen::PhotoMode) {
                self.draw_music_toast(&mut ui, ctx);
            }
            self.button_clicked |= ui.clicks > 0;
            if let Some((msg, at)) = &self.status {
                if at.elapsed().as_secs_f32() < 4.0 {
                    let tw = ui.width(msg).min(ui.lw - 16.0);
                    let msg = ui.ellipsize(msg, tw);
                    let r = [((ui.lw - tw) / 2.0).floor() - 4.0, 4.0, tw + 8.0, 16.0];
                    ui.nine(UiSprite::TooltipInner, r, [0.0; 4], WHITE);
                    ui.nine(UiSprite::TooltipBorder, r, TOOLTIP_CUTS, WHITE);
                    let lw = ui.lw;
                    ui.centered(lw / 2.0, 8.0, &msg, YELLOW);
                } else {
                    self.status = None;
                }
            }
        }
        self.drag = drag;
        actions
    }

    /// True once after a frame in which a button was clicked.
    pub(crate) fn take_button_click(&mut self) -> bool {
        std::mem::take(&mut self.button_clicked)
    }

    /// `ScreenMainMenu`: panorama backdrop, logo, splash and the BTA button column.
    fn title(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let n = sheets::title_background_count(ctx.assets);
        if n > 0 {
            let t = self.title_since.elapsed().as_secs_f32();
            let cycle = (t / BACKDROP_SECONDS) as usize;
            self.backdrop = Some((self.backdrop_seed + cycle) % n);
            ui.opaque_base();
            let (w, h) = (ui.w, ui.h);
            ui.list
                .sprite(UiSprite::TitleBackdrop, 0.0, 0.0, w, h, WHITE);
            let phase = t % BACKDROP_SECONDS;
            let fade_in = if cycle == 0 {
                0.0
            } else {
                1.0 - phase / BACKDROP_FADE
            };
            let fade_out = (phase - (BACKDROP_SECONDS - BACKDROP_FADE)) / BACKDROP_FADE;
            let fade = fade_in.max(fade_out).clamp(0.0, 1.0);
            if fade > 0.0 {
                ui.fill([0.0, 0.0, lw, lh], [0, 0, 0, (fade * 255.0) as u8]);
            }
        } else {
            self.backdrop = None;
            ui.dirt_background();
        }
        let cx = (lw / 2.0).floor();
        ui.sprite(UiSprite::McLogo, cx - 137.0, 30.0, 274.0, 50.0, WHITE);
        let splashes = &ctx.assets.splashes;
        if self.splash.is_none_or(|i| i >= splashes.len()) && !splashes.is_empty() {
            self.splash = Some((self.backdrop_seed.wrapping_mul(2654435761) >> 7) % splashes.len());
        }
        let splash = self
            .splash
            .and_then(|i| splashes.get(i))
            .map_or(FALLBACK_SPLASH, String::as_str);
        self.draw_splash(ui, cx + 90.0, 70.0, splash);

        let y = (lh / 4.0).floor() + 48.0;
        let ready = ctx.info.cache.is_some();
        if ui.button([cx - 100.0, y, 200.0, 20.0], "Singleplayer", true) {
            self.selected_prism = None;
            self.push(Screen::Worlds);
        }
        let mp = [cx - 100.0, y + 24.0, 200.0, 20.0];
        ui.button(mp, "Multiplayer", false);
        let mp_hover = ui.hovered(mp);
        if ui.button([cx - 100.0, y + 48.0, 200.0, 20.0], "Asset Packs", true) {
            self.push(Screen::AssetPacks);
        }
        if ui.button([cx - 100.0, y + 84.0, 98.0, 20.0], "Options...", true) {
            self.push(Screen::Options);
        }
        if ui.button([cx + 2.0, y + 84.0, 98.0, 20.0], "Quit Game", true) {
            out.push(Action::Quit);
        }
        ui.text(2.0, lh - 10.0, "Better than Adventure! 8.0.1", WHITE);
        let footer = if ready {
            format!("{} - {}", ctx.info.backend, ctx.info.gpu_name)
        } else {
            "Assets not prepared - open Asset Packs".to_string()
        };
        let footer = ui.ellipsize(&footer, lw / 2.0 - 8.0);
        let fx = lw - ui.width(&footer) - 2.0;
        ui.text(fx, lh - 10.0, &footer, if ready { GRAY } else { RED });
        if mp_hover {
            ui.tooltip(&["Multiplayer".into(), "Not available in BTA-Rust yet".into()]);
        }
    }

    /// `ScreenSelectWorld`: native saves plus PrismLauncher BTA worlds to import.
    fn worlds(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        let top = 32.0;
        let bottom = (lh - 64.0).max(top + 36.0);
        ui.dirt([0.0, top, lw, bottom - top], [32, 32, 32, 255]);
        // Rows: (height, kind)
        enum Row {
            Native(usize),
            Header(&'static str),
            Prism(usize),
            Note(&'static str),
        }
        let mut rows: Vec<Row> = (0..self.native.len()).map(Row::Native).collect();
        if self.native.is_empty() {
            rows.push(Row::Note("No worlds yet - create one below."));
        }
        rows.push(Row::Header("PrismLauncher BTA worlds"));
        if self.prism.is_empty() {
            rows.push(Row::Note("No PrismLauncher BTA worlds found."));
        }
        rows.extend((0..self.prism.len()).map(Row::Prism));
        let row_h = |r: &Row| match r {
            Row::Native(_) | Row::Prism(_) => 36.0,
            Row::Header(_) | Row::Note(_) => 16.0,
        };
        let content: f32 = rows.iter().map(row_h).sum::<f32>() + 4.0;
        let view = bottom - top;
        if ui.hovered([0.0, top, lw, view]) {
            self.scroll -= ui.input.scroll * 18.0;
        }
        self.scroll = self.scroll.clamp(0.0, (content - view).max(0.0));
        let x = cx - 110.0;
        let mut y = top + 4.0 - self.scroll.round();
        let mut open: Option<PathBuf> = None;
        let mouse_in_list = ui.hovered([0.0, top, lw, view]);
        for row in &rows {
            let h = row_h(row);
            let visible = y + h > top && y < bottom;
            match *row {
                Row::Native(i) if visible => {
                    let wsum = &self.native[i];
                    let r = [x - 2.0, y - 2.0, 224.0, 36.0];
                    if self.selected_world == Some(i) {
                        ui.fill(r, DARK_GRAY);
                        ui.fill(
                            [r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0],
                            [0, 0, 0, 255],
                        );
                    }
                    let name = ui.ellipsize(&wsum.name, 216.0);
                    ui.text(x + 2.0, y + 1.0, &name, WHITE);
                    let sub =
                        ui.ellipsize(&format!("{} (seed {})", wsum.dir_name, wsum.seed), 216.0);
                    ui.text(x + 2.0, y + 12.0, &sub, DARK_GRAY);
                    ui.text(
                        x + 2.0,
                        y + 22.0,
                        short_world_type(&wsum.world_type),
                        DARK_GRAY,
                    );
                    if mouse_in_list && ui.clicked(r) {
                        let double = self.selected_world == Some(i)
                            && self
                                .last_click
                                .is_some_and(|(j, t)| j == i && t.elapsed() < DOUBLE_CLICK);
                        if double {
                            open = Some(wsum.path.clone());
                        }
                        self.selected_world = Some(i);
                        self.selected_prism = None;
                        self.last_click = Some((i, Instant::now()));
                    }
                }
                Row::Prism(i) if visible => {
                    let p = &self.prism[i];
                    let r = [x - 2.0, y - 2.0, 224.0, 36.0];
                    if self.selected_prism == Some(i) {
                        ui.fill(r, DARK_GRAY);
                        ui.fill(
                            [r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0],
                            [0, 0, 0, 255],
                        );
                    }
                    let name = p
                        .summary
                        .as_ref()
                        .map_or(p.dir_name.as_str(), |s| s.name.as_str());
                    let name = ui.ellipsize(name, 216.0);
                    ui.text(x + 2.0, y + 1.0, &name, WHITE);
                    let sub = ui.ellipsize(&p.reference(), 216.0);
                    ui.text(x + 2.0, y + 12.0, &sub, DARK_GRAY);
                    let third = match &p.summary {
                        Some(sm) => {
                            format!("{} - seed {}", short_world_type(&sm.world_type), sm.seed)
                        }
                        None => "unreadable level.dat".into(),
                    };
                    let third = ui.ellipsize(&third, 216.0);
                    ui.text(x + 2.0, y + 22.0, &third, DARK_GRAY);
                    if mouse_in_list && ui.clicked(r) {
                        self.selected_prism = Some(i);
                        self.selected_world = None;
                    }
                }
                Row::Header(t) if visible => ui.text(x + 2.0, y + 4.0, t, YELLOW),
                Row::Note(t) if visible => ui.text(x + 2.0, y + 4.0, t, GRAY),
                _ => {}
            }
            y += h;
        }
        // Scrollbar.
        if content > view {
            let sx = cx + 124.0;
            ui.fill([sx, top, 6.0, view], [0, 0, 0, 255]);
            let th = (view * view / content).clamp(32.0, view - 8.0).min(view);
            let ty = top + (self.scroll / (content - view)) * (view - th);
            ui.fill([sx, ty, 6.0, th], DARK_GRAY);
            ui.fill([sx, ty, 5.0, th - 1.0], [192, 192, 192, 255]);
        }
        // Cover rows that scrolled past the list edges, then shade the edges.
        ui.dirt([0.0, 0.0, lw, top], [64, 64, 64, 255]);
        ui.dirt([0.0, bottom, lw, lh - bottom], [64, 64, 64, 255]);
        ui.gradient([0.0, top, lw, 4.0], [0, 0, 0, 255], [0, 0, 0, 0]);
        ui.gradient([0.0, bottom - 4.0, lw, 4.0], [0, 0, 0, 0], [0, 0, 0, 255]);
        ui.centered(cx, 16.0, "Select World", WHITE);

        let sel = self
            .selected_world
            .and_then(|i| self.native.get(i))
            .map(|w| (w.path.clone(), w.dir_name.clone()));
        let prism_ok = self
            .selected_prism
            .and_then(|i| self.prism.get(i))
            .is_some_and(|p| p.summary.is_some());
        let (r1, r2) = (lh - 52.0, lh - 28.0);
        if ui.button(
            [cx - 154.0, r1, 150.0, 20.0],
            "Play Selected World",
            sel.is_some(),
        ) && let Some((path, _)) = &sel
        {
            open = Some(path.clone());
        }
        if ui.button([cx + 4.0, r1, 150.0, 20.0], "Create New World", true) {
            self.form = CreateForm::default();
            self.push(Screen::Create);
        }
        if ui.button(
            [cx - 154.0, r2, 150.0, 20.0],
            "Import Prism World",
            prism_ok,
        ) && let Some(i) = self.selected_prism
        {
            out.push(Action::ImportPrism(i));
        }
        if ui.button([cx + 4.0, r2, 72.0, 20.0], "Delete", sel.is_some())
            && let Some((_, dir)) = sel
        {
            self.push(Screen::ConfirmDelete(dir));
        }
        if ui.button([cx + 80.0, r2, 74.0, 20.0], "Cancel", true) {
            self.pop();
        }
        if let Some(p) = open {
            out.push(Action::OpenWorld(p));
        }
    }

    /// `ScreenYesNo` for world deletion.
    fn confirm_delete(&mut self, ui: &mut Ui<'_>, dir: &str, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        let name = self
            .native
            .iter()
            .find(|w| w.dir_name == dir)
            .map_or(dir, |w| w.name.as_str())
            .to_string();
        ui.centered(
            cx,
            70.0,
            "Are you sure you want to delete this world?",
            WHITE,
        );
        let line = ui.ellipsize(
            &format!("'{name}' will be lost forever! (A long time!)"),
            lw - 8.0,
        );
        ui.centered(cx, 90.0, &line, WHITE);
        let y = (lh / 6.0).floor() + 96.0;
        if ui.button([cx - 155.0, y, 150.0, 20.0], "Delete", true) {
            out.push(Action::DeleteWorld(dir.to_string()));
            self.pop();
            self.selected_world = None;
        }
        if ui.button([cx + 5.0, y, 150.0, 20.0], "Cancel", true) {
            self.pop();
        }
    }

    /// `ScreenCreateWorld`: name and seed fields with random buttons, gamemode and
    /// cheats toggles, World Settings, Create New World and Cancel (layout measured
    /// on the live Java capture `create_world`).
    fn create(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let _ = ctx;
        let lw = ui.lw;
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        ui.centered(cx, 20.0, "Create New World", WHITE);
        let x = cx - 100.0;
        if ui.input.tab {
            self.form.focus = (self.form.focus + 1) % 2;
        }
        if self.form.seed_hint == 0 {
            self.form.seed_hint = crate::cli::random_seed();
        }
        const HINT: Rgba = [0x60, 0x60, 0x60, 255];
        for (i, (label, y)) in [("World Name", 60.0), ("Seed", 100.0)]
            .into_iter()
            .enumerate()
        {
            ui.text(x, y - 13.0, label, GRAY);
            let r = [x, y, 176.0, 20.0];
            if ui.input.pressed && ui.hovered(r) {
                self.form.focus = i as u8;
                ui.consumed = true;
            }
            let focus = self.form.focus == i as u8;
            let (value, max) = if i == 0 {
                (&mut self.form.name, 32)
            } else {
                (&mut self.form.seed, 32)
            };
            // An empty field shows its dimmed placeholder (`New World` / the
            // random seed) instead of a bare cursor, as in the Java capture.
            let hint = if i == 0 {
                "New World".to_string()
            } else {
                self.form.seed_hint.to_string()
            };
            ui.text_field_hint(r, value, focus, max, &hint, HINT);
            // `button_random`: a fresh name or seed.
            let rb = [x + 180.0, y, 20.0, 20.0];
            if self.icon_button(ui, ctx, rb, "gui/sprites/misc/button_random") {
                if i == 0 {
                    const NAMES: [&str; 8] = [
                        "Adventure Land",
                        "Better World",
                        "Sunny Meadows",
                        "Pine Ridge",
                        "Outback",
                        "Retro Valley",
                        "Birch Shore",
                        "Frozen Peaks",
                    ];
                    let k =
                        (crate::cli::random_seed().unsigned_abs() % NAMES.len() as u64) as usize;
                    self.form.name = NAMES[k].to_string();
                } else {
                    self.form.seed = crate::cli::random_seed().to_string();
                }
            }
        }
        const MODES: [&str; 4] = ["Survival", "Creative", "Hardcore", "Adventure"];
        let mode = MODES[usize::from(self.form.mode.min(3))];
        if ui.button([x, 124.0, 98.0, 20.0], &format!("Mode: {mode}"), true) {
            self.form.mode = (self.form.mode + 1) % 4;
            self.form.creative = self.form.mode == 1;
            if self.form.mode == 1 {
                self.form.cheats = true;
            }
        }
        let cheats = if self.form.cheats { "ON" } else { "OFF" };
        if ui.button(
            [x + 102.0, 124.0, 98.0, 20.0],
            &format!("Cheats: {cheats}"),
            self.form.mode != 2,
        ) {
            self.form.cheats = !self.form.cheats;
        }
        if ui.button([x, 148.0, 200.0, 20.0], "World Settings", true) {
            self.push(Screen::WorldSettings);
        }
        if ui.button([x, 176.0, 200.0, 20.0], "Create New World", true) || ui.input.enter {
            let seed = parse_seed(&self.form.seed).unwrap_or(self.form.seed_hint);
            let name = if self.form.name.trim().is_empty() {
                "New World".to_string()
            } else {
                self.form.name.trim().to_string()
            };
            out.push(Action::CreateWorld {
                name,
                seed,
                world_type: self.form.world_type,
                creative: self.form.mode == 1,
                cheats: self.form.cheats,
            });
            self.form.seed_hint = 0;
        }
        if ui.button([x, 200.0, 200.0, 20.0], "Cancel", true) {
            self.pop();
        }
    }

    /// A `20x20` sprite button (`<base>.png` / `<base>_highlighted.png`), with a
    /// stone fallback when the sprite is missing.
    pub(crate) fn icon_button(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        r: [f32; 4],
        base: &str,
    ) -> bool {
        let hover = ui.hovered(r);
        let tex = if hover {
            format!("{base}_highlighted.png")
        } else {
            format!("{base}.png")
        };
        match sheets::pixel_sprite(ctx.assets, &tex) {
            Some(sprite) => ui.pixel_sprite(&sprite, r[0], r[1], 1.0),
            None => {
                ui.button(r, "?", true);
                return false;
            }
        }
        let hit = ui.clicked(r);
        ui.clicks += u32::from(hit);
        hit
    }

    /// `ScreenWorldSettings`: world type and game rules for the pending world.
    fn world_settings(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        ui.centered(cx, 20.0, "World Settings", WHITE);
        let x = cx - 100.0;
        let types = creatable_world_types();
        let label = format!(
            "World Type: {}",
            world_type_name(ctx.assets, self.form.world_type)
        );
        let wt = [x, 48.0, 200.0, 20.0];
        if ui.button(wt, &label, true) {
            let i = types
                .iter()
                .position(|t| *t == self.form.world_type)
                .map_or(0, |i| (i + 1) % types.len());
            self.form.world_type = types[i];
        }
        if ui.input.right_pressed && ui.hovered(wt) {
            let i = types
                .iter()
                .position(|t| *t == self.form.world_type)
                .map_or(0, |i| (i + types.len() - 1) % types.len());
            self.form.world_type = types[i];
        }
        ui.text(x, 80.0, "Game Rules", GRAY);
        const RULES: [&str; 4] = [
            "Daylight Cycle",
            "Mob Spawning",
            "Keep Inventory Off",
            "Fire Spread",
        ];
        for (i, rule) in RULES.iter().enumerate() {
            let on = self.form.rules[i];
            let r = [
                x + (i % 2) as f32 * 102.0,
                92.0 + (i / 2) as f32 * 24.0,
                98.0,
                20.0,
            ];
            if ui.button(
                r,
                &format!("{rule}: {}", if on { "ON" } else { "OFF" }),
                true,
            ) {
                self.form.rules[i] = !on;
            }
        }
        let tip = ui
            .hovered(wt)
            .then(|| world_type_description(ctx.assets, self.form.world_type))
            .flatten();
        if ui.button([x, lh - 28.0, 200.0, 20.0], "Done", true) {
            self.pop();
        }
        if let Some(t) = tip {
            ui.tooltip(&t);
        }
    }

    /// Asset/cache information with the BTA 8.0.1 (re-)prepare action.
    fn asset_packs(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        ui.centered(cx, 16.0, "Asset Packs", WHITE);
        let a = ctx.assets;
        let g = &a.gui_sprites;
        let sprite_total = bta_assets::gui_sprites::SPRITE_PATHS.len();
        let ready = ctx.info.cache.is_some();
        let lines: Vec<(String, Rgba)> = vec![
            ("Better than Adventure! 8.0.1 (default)".into(), WHITE),
            (
                match &ctx.info.cache {
                    Some(p) => format!("Cache: {}", p.display()),
                    None => "Cache: not prepared".into(),
                },
                if ready { GRAY } else { RED },
            ),
            (
                format!(
                    "GUI sprites: {} of {} loaded",
                    sprite_total.saturating_sub(g.missing.len()),
                    sprite_total
                ),
                GRAY,
            ),
            (
                format!("Title backgrounds: {}", g.title_backgrounds.len()),
                GRAY,
            ),
            (format!("Font pages: {}", g.font_pages.len()), GRAY),
            (format!("Item render hints: {}", a.item_hints.len()), GRAY),
            (format!("Block textures: {} layers", a.atlas.layers), GRAY),
            (
                format!("Entity models: {}", a.entity_geo.models.len()),
                GRAY,
            ),
        ];
        let top = 32.0;
        let bottom = (lh - 64.0).max(top + 20.0);
        ui.dirt([0.0, top, lw, bottom - top], [32, 32, 32, 255]);
        ui.gradient([0.0, top, lw, 4.0], [0, 0, 0, 255], [0, 0, 0, 0]);
        ui.gradient([0.0, bottom - 4.0, lw, 4.0], [0, 0, 0, 0], [0, 0, 0, 255]);
        for (i, (l, c)) in lines.iter().enumerate() {
            let y = top + 8.0 + i as f32 * 12.0;
            if y + 8.0 > bottom {
                break;
            }
            let l = ui.ellipsize(l, lw - 16.0);
            ui.centered(cx, y, &l, *c);
        }
        let label = if ctx.preparing {
            "Preparing BTA 8.0.1..."
        } else if ready {
            "Re-prepare BTA 8.0.1 Cache"
        } else {
            "Prepare BTA 8.0.1"
        };
        if ui.button([cx - 100.0, lh - 52.0, 200.0, 20.0], label, !ctx.preparing) {
            out.push(Action::Prepare);
        }
        if ui.button([cx - 100.0, lh - 28.0, 200.0, 20.0], "Done", true) {
            self.pop();
        }
    }

    /// `ScreenPause` over the live world: title, yellow score, the BTA 8.0.1 button
    /// grid (`y0 = -16` offsets from `height / 4`) and the bug-report button.
    fn pause(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        let q = (lh / 4.0).floor() - 16.0;
        ui.world_scrim();
        ui.centered(cx, 40.0, "Game Menu", WHITE);
        let score = format!("Score: \u{a7}e{}", self.score);
        ui.centered(cx, 56.0, &score, [0xFE, 0xFE, 0xFE, 0xFF]);
        if ui.button([cx - 100.0, q + 24.0, 200.0, 20.0], "Back to game", true) {
            out.push(Action::Resume);
        }
        if ui.button([cx - 100.0, q + 48.0, 98.0, 20.0], "Achievements", true) {
            self.push(Screen::Achievements);
        }
        if ui.button([cx + 2.0, q + 48.0, 98.0, 20.0], "Statistics", true) {
            self.stats = overlays::StatsState::default();
            self.push(Screen::Stats);
        }
        if ui.button([cx - 100.0, q + 96.0, 98.0, 20.0], "Options...", true) {
            self.open_options(options::Page::General);
        }
        if ui.button([cx + 2.0, q + 96.0, 98.0, 20.0], "Photo Mode...", true) {
            self.open_photo_mode();
        }
        if ui.button(
            [cx - 100.0, q + 120.0, 200.0, 20.0],
            "Save and quit to title",
            true,
        ) {
            out.push(Action::SaveQuit);
        }
        // `button_support` replaces the stone body; it opens the bug tracker in Java.
        let support = [cx - 124.0, q + 120.0, 20.0, 20.0];
        let tex = if ui.hovered(support) {
            "gui/sprites/misc/button_support_highlighted.png"
        } else {
            "gui/sprites/misc/button_support.png"
        };
        match sheets::pixel_sprite(ctx.assets, tex) {
            Some(sprite) => {
                ui.pixel_sprite(&sprite, support[0], support[1], 1.0);
                if ui.clicked(support) {
                    ui.clicks += 1;
                    out.push(Action::OpenUrl(BUG_TRACKER.into()));
                }
            }
            None => {
                ui.button(support, "?", true);
            }
        }
    }

    /// `ScreenGameOver`: red gradient, "Game Over!", the yellow score, Respawn and
    /// Title Screen.
    fn death(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.gradient(
            [0.0, 0.0, lw, lh],
            [0x50, 0, 0, 0x60],
            [0x80, 0x30, 0x30, 0xA0],
        );
        ui.text_zoom(cx, 30.0, "Game Over!", 2.0, WHITE);
        let score = format!("Score: \u{a7}e{}", self.score);
        ui.centered(cx, 100.0, &score, WHITE);
        let q = (lh / 4.0).floor();
        if ui.button([cx - 100.0, q + 72.0, 200.0, 20.0], "Respawn", true) {
            out.push(Action::Respawn);
        }
        if ui.button([cx - 100.0, q + 96.0, 200.0, 20.0], "Title Screen", true) {
            out.push(Action::SaveQuit);
        }
    }

    /// `ScreenSleepSP`: the darkened in-bed view with a Leave Bed button.
    fn sleep_screen(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.fill([0.0, 0.0, lw, lh], [0, 0, 0, 0x60]);
        if ui.button([cx - 100.0, lh - 40.0, 200.0, 20.0], "Leave Bed", true) {
            out.push(Action::WakeUp);
        }
    }
}

/// `ScreenPause` button 10 (`button_support`): the BTA issue tracker.
pub(crate) const BUG_TRACKER: &str =
    "https://github.com/Better-than-Adventure/bta-issue-tracker/issues";

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(t: &str) -> f32 {
        t.chars().count() as f32 * 6.0
    }

    #[test]
    fn seeds_and_scale() {
        assert_eq!(parse_seed("12345"), Some(12345));
        assert_eq!(parse_seed("-7"), Some(-7));
        assert_eq!(parse_seed("  "), None);
        // Java "hello".hashCode() == 99162322
        assert_eq!(parse_seed("hello"), Some(99_162_322));
        assert_eq!(scaled_resolution(1280.0, 720.0, 0), 3);
        assert_eq!(scaled_resolution(1920.0, 1080.0, 0), 4);
        assert_eq!(scaled_resolution(854.0, 480.0, 0), 2);
        assert_eq!(scaled_resolution(640.0, 480.0, 0), 2);
        // Java ScaledResolution: max(1, min(w / 320, h / 240)), no upper cap.
        assert_eq!(scaled_resolution(320.0, 240.0, 0), 1);
        assert_eq!(scaled_resolution(3840.0, 2160.0, 0), 9);
        assert_eq!(scaled_resolution(1280.0, 720.0, 2), 2);
        assert_eq!(scaled_resolution(1280.0, 720.0, 5), 3);
        assert_eq!(scaled_resolution(1280.0, 720.0, 0), 3);
        assert_eq!(hotbar_selector_index(0), 3);
        assert_eq!(hotbar_selector_index(9), 0);
        assert_eq!(hotbar_selector_index(27), 2);
        let mut list = UiDrawList::new();
        let mut drag = None;
        let input = UiInput::default();
        let ui = Ui::with_scale(&mut list, 1280.0, 720.0, 0, &input, &mut drag, &measure);
        assert_eq!((ui.lw, ui.lh), (427.0, 240.0));
        // Measured from the Java BTA 8.0.1 flat_hud capture: component at (120, 216).
        assert_eq!(hotbar_origin(ui.lw, ui.lh), [120.0, 216.0]);
    }

    #[test]
    fn air_bubble_counts() {
        assert_eq!(air_bubbles(300), (10, 0));
        assert_eq!(air_bubbles(299), (10, 0));
        assert_eq!(air_bubbles(150), (5, 0));
        assert_eq!(air_bubbles(152), (5, 1));
        assert_eq!(air_bubbles(0), (0, 0));
        assert_eq!(air_bubbles(-10), (0, 0));
    }

    #[test]
    fn buttons_click_and_sliders_drag() {
        let mut list = UiDrawList::new();
        let mut drag = None;
        let input = UiInput {
            mouse: [50.0, 15.0],
            pressed: true,
            down: true,
            ..Default::default()
        };
        let mut ui = Ui::with_scale(&mut list, 640.0, 480.0, 0, &input, &mut drag, &measure);
        assert_eq!(ui.mouse, [25.0, 7.5]);
        assert!(ui.button([0.0, 0.0, 50.0, 20.0], "A", true));
        // A click is consumed by the first widget only.
        assert!(!ui.button([0.0, 0.0, 50.0, 20.0], "B", true));
        let mut drag = None;
        let mut list = UiDrawList::new();
        let mut ui = Ui::with_scale(&mut list, 640.0, 480.0, 0, &input, &mut drag, &measure);
        // The 8 px knob centres on the cursor: (25 - 4) / (58 - 8).
        let v = ui.slider([0.0, 0.0, 58.0, 20.0], "S", 0.0).unwrap();
        assert!((v - 0.42).abs() < 1e-4, "{v}");
        assert!(ui.dragging());
        assert_eq!(ui.ellipsize("abcdefghij", 30.0), "ab...");
        assert_eq!(ui.ellipsize("abc", 30.0), "abc");
    }

    #[test]
    fn facing_names() {
        assert_eq!(facing(0.0), "south (+Z)");
        assert_eq!(facing(90.0), "west (-X)");
        assert_eq!(facing(180.0), "north (-Z)");
        assert_eq!(facing(270.0), "east (+X)");
        assert_eq!(facing(359.0), "south (+Z)");
    }

    #[test]
    fn sleep_screen_opens_in_bed_and_leave_bed_wakes() {
        use bta_world::{BlockPos, ChunkPos, Sim, World, WorldType};
        let mut w = World::new(3, WorldType::Flat);
        w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
        let mut sim = Sim::new(w).unwrap();
        let foot = BlockPos { x: 4, y: 10, z: 4 };
        let head = BlockPos { x: 4, y: 10, z: 5 };
        sim.world.set_block(foot, 610, 0);
        sim.world.set_block(head, 610, 8);
        sim.player.position = glam::DVec3::new(4.5, 10.0, 3.5);
        sim.seasons.time = 18000;
        sim.sleep_at(foot);
        assert!(sim.player.sleeping, "{:?}", sim.drain_feedback());
        let mut g = GuiState::default();
        g.sync_sleep(sim.player.sleeping);
        assert_eq!(g.top(), Some(&Screen::Sleep));
        assert!(!g.sim_paused(), "ScreenSleepSP keeps the world ticking");
        g.sync_sleep(true);
        assert_eq!(g.stack.len(), 1, "opened once");
        // "Leave Bed" at (cx - 100, lh - 40, 200, 20): 640x480 is GUI scale 2.
        let mut list = UiDrawList::new();
        let mut drag = None;
        let input = UiInput {
            mouse: [320.0, 420.0],
            pressed: true,
            down: true,
            ..Default::default()
        };
        let mut ui = Ui::with_scale(&mut list, 640.0, 480.0, 0, &input, &mut drag, &measure);
        let mut out = vec![];
        g.sleep_screen(&mut ui, &mut out);
        assert!(matches!(out.as_slice(), [Action::WakeUp]));
        sim.wake_up();
        assert!(!sim.player.sleeping);
        assert_eq!(sim.world.meta(head) & 4, 0, "the bed is free again");
        g.sync_sleep(sim.player.sleeping);
        assert!(g.in_game());
        // Never opens over another screen.
        g.stack = vec![Screen::Pause];
        g.sync_sleep(true);
        assert_eq!(g.top(), Some(&Screen::Pause));
    }

    #[test]
    fn crosshair_tooltip_and_centered_text_alignment() {
        // 1280x720 at GUI scale 3: the 15x15 crosshair at int(0.5 * w) - 7.
        assert_eq!(crosshair_origin(427.0, 240.0), [206.0, 113.0]);
        assert_eq!(crosshair_origin(426.0, 240.0), [206.0, 113.0]);
        // The held-item tooltip snaps 29 px above the hotbar top (h - 22 - 29 - 8).
        assert_eq!(held_tooltip_y(240.0), 181.0);
        // `drawStringCentered`: `x - width / 2` in ints (floors both parts).
        assert_eq!(centered_left(213.5, 41.0), 193.0);
        assert_eq!(centered_left(213.0, 40.0), 193.0);
        assert_eq!(centered_left(10.9, 3.0), 9.0);
    }

    #[test]
    fn screens_pause_and_hand() {
        let mut g = GuiState::default();
        assert!(!g.sim_paused() && g.shows_hand());
        g.push(Screen::Death);
        assert!(!g.sim_paused() && !g.shows_hand());
        g.stack = vec![Screen::Pause];
        assert!(g.sim_paused() && g.shows_hand());
    }
}
