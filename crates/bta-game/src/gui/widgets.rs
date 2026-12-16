//! Immediate-mode drawing primitives: the [`Ui`] frame helper, BTA stone buttons,
//! sliders, text fields, tooltips, and item icons.
//!
//! Layout happens in Minecraft's logical "GUI pixels" (`lw x lh`, see
//! [`scaled_resolution`]); [`Ui`] multiplies by the integer GUI scale when emitting
//! draw commands, so every sprite lands on whole device pixels.

use super::{GuiContext, sheets};
use bta_assets::PreparedAssets;
use bta_render::{UiDrawList, UiSprite};
use bta_world::ItemStack;
use std::time::Duration;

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
pub(crate) const RED: Rgba = [0xFF, 0x55, 0x55, 255];

/// 9-slice borders `[left, top, right, bottom]` of `button.png`/`button_highlighted.png`.
pub(crate) const BUTTON_CUTS: [f32; 4] = [2.0, 2.0, 2.0, 3.0];
/// 9-slice border of `button_disabled.png`.
pub(crate) const BUTTON_DISABLED_CUTS: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// 9-slice border of `tooltip/default/border.png`.
pub(crate) const TOOLTIP_CUTS: [f32; 4] = [3.0, 3.0, 3.0, 3.0];
/// Second click on the same row or slot within this window counts as a double click.
pub(crate) const DOUBLE_CLICK: Duration = Duration::from_millis(250);

/// One `18x18` slot frame cut from `inventory.png` (the first main-inventory slot).
const SLOT_UV: [f32; 4] = [7.0 / 256.0, 83.0 / 256.0, 25.0 / 256.0, 101.0 / 256.0];

/// Ordered keyboard actions for text editors.
#[derive(Clone, Debug)]
pub(crate) enum TextEdit {
    Text(String),
    Backspace { word: bool },
    Delete { word: bool },
    Move { forward: bool, word: bool },
    Home,
    End,
    Copy,
    Paste,
    Older,
    Newer,
    Complete { reverse: bool },
    Submit,
}

pub(super) fn net_text_character(ch: char) -> bool {
    use unicode_general_category::{GeneralCategory, get_general_category};
    ch.len_utf16() == 1
        && !matches!(
            get_general_category(ch),
            GeneralCategory::Control
                | GeneralCategory::Format
                | GeneralCategory::PrivateUse
                | GeneralCategory::Unassigned
                | GeneralCategory::Surrogate
        )
}

/// Mouse and keyboard state the GUI reads for one frame (device pixels).
#[derive(Clone, Debug, Default)]
pub(crate) struct UiInput {
    pub(crate) mouse: [f32; 2],
    pub(crate) pressed: bool,
    pub(crate) down: bool,
    pub(crate) released: bool,
    pub(crate) right_pressed: bool,
    /// Device-pixel positions from an activator right-button gesture.
    pub(crate) right_drag_start: Option<[f32; 2]>,
    pub(crate) right_drag_path: Vec<[f32; 2]>,
    /// Shift, Ctrl, Alt and Space at button press, before the next redraw.
    pub(crate) slot_modifiers: Option<[bool; 4]>,
    /// Device-pixel positions sampled by the window during an inventory drag.
    pub(crate) slot_drag_start: Option<[f32; 2]>,
    pub(crate) slot_drag_path: Vec<[f32; 2]>,
    pub(crate) scroll: f32,
    pub(crate) text: String,
    pub(crate) text_edits: Vec<TextEdit>,
    pub(crate) backspace: bool,
    pub(crate) enter: bool,
    pub(crate) tab: bool,
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
    /// Either Alt key is held (`KEY_LMENU`/`KEY_RMENU`).
    pub(crate) alt: bool,
    /// Space is held.
    pub(crate) space: bool,
    /// The `description` binding (`KEY_DESCRIPTION`, Left Ctrl) is held.
    pub(crate) description: bool,
    pub(crate) right_down: bool,
    pub(crate) middle_pressed: bool,
    /// Middle button held.
    pub(crate) middle_down: bool,
    /// Number key 1-9 (as 0..9) pressed this frame.
    pub(crate) hotbar_key: Option<u8>,
    /// The drop key pressed this frame.
    pub(crate) drop_key: bool,
    pub(crate) sort_key: bool,
    pub(crate) controller_quick_move: bool,
    pub(crate) controller_craft_repeats: u32,
    pub(crate) hud_select_down: bool,
    pub(crate) hud_fast_down: bool,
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
        self.right_drag_start = None;
        self.right_drag_path.clear();
        self.slot_modifiers = None;
        self.slot_drag_start = None;
        self.slot_drag_path.clear();
        self.scroll = 0.0;
        self.text.clear();
        self.text_edits.clear();
        self.backspace = false;
        self.enter = false;
        self.tab = false;
        self.middle_pressed = false;
        self.hotbar_key = None;
        self.drop_key = false;
        self.sort_key = false;
        self.controller_quick_move = false;
        self.controller_craft_repeats = 0;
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

pub(super) fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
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
    pub(crate) tooltip_styles: &'a [bta_assets::TooltipStyle],
    pub(crate) tooltip_style: usize,
    pub(crate) gui_background_color: Rgba,
    measure: &'a dyn Fn(&str) -> f32,
    drag: &'a mut Option<u32>,
    next_id: u32,
    /// Set when a widget consumed the click this frame.
    pub(crate) consumed: bool,
    pub(crate) cursor_icon: winit::window::CursorIcon,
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
            tooltip_styles: &[],
            tooltip_style: 0,
            gui_background_color: crate::config::DEFAULT_GUI_BACKGROUND,
            measure,
            drag,
            next_id: 0,
            consumed: false,
            cursor_icon: Default::default(),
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
        self.list.sprite_uv(sprite, self.px(r), uv, tint);
    }

    /// 9-slice sprite with source borders `cuts` (texels; 1 texel = 1 logical pixel).
    pub(crate) fn nine(&mut self, sprite: UiSprite, r: [f32; 4], cuts: [f32; 4], tint: Rgba) {
        self.list.nine_slice(sprite, self.px(r), cuts, self.s, tint);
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
            [x, y, w, h],
            [0.0; 4],
            2.0 * self.s,
            tint,
        );
    }

    /// Java `Screen.renderBackground` uses the same color at both ends.
    pub(crate) fn world_scrim(&mut self) {
        let r = [0.0, 0.0, self.lw, self.lh];
        self.fill(r, self.gui_background_color);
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

    pub(crate) fn clicked(&mut self, r: [f32; 4]) -> bool {
        let hit = self.input.pressed && !self.consumed && self.hovered(r);
        if hit {
            self.consumed = true;
        }
        hit
    }

    /// The stone button body (normal, highlighted or disabled sprite).
    fn button_body(&mut self, r: [f32; 4], enabled: bool, hover: bool) {
        if enabled && hover {
            self.cursor_icon = winit::window::CursorIcon::Pointer;
        }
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
        if self.hovered(r) {
            self.cursor_icon = winit::window::CursorIcon::Text;
        }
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

    pub(crate) fn tooltip_background(&mut self, inner: [f32; 4]) {
        if let Some(style) = self.tooltip_styles.get(self.tooltip_style) {
            self.list
                .tooltip_background(self.tooltip_style, style, self.px(inner), self.s);
        } else {
            self.nine(UiSprite::TooltipInner, inner, [0.; 4], WHITE);
            self.nine(UiSprite::TooltipBorder, inner, TOOLTIP_CUTS, WHITE);
        }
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
        self.tooltip_background(r);
        for (i, l) in lines.iter().enumerate() {
            let c = if i == 0 { WHITE } else { GRAY };
            self.text(x, y + i as f32 * 10.0, l, c);
        }
    }
}

impl Ui<'_> {
    /// `TooltipElement.render(text, mouseX, mouseY, offsetX, offsetY)` with the
    /// selected style: lines `fontHeight + 1 = 9` apart, the box `stringWidth - 1`
    /// by `9 * lines - 1`, flipped left past the 12 px screen margin and clamped
    /// inside it, `inner.png` 2 px around the text and the 9-slice `border.png`
    /// outside it according to the style padding. Formatting codes carry across lines
    /// as in Java's single `renderWidthConstrained` call.
    pub(crate) fn item_tooltip(&mut self, text: &str, offset_x: f32, offset_y: f32) {
        let mut lines = Vec::new();
        let mut carry = String::new();
        for raw in text.split('\n') {
            lines.push(format!("{carry}{raw}"));
            if let Some(code) = last_color_code(raw) {
                carry = code;
            }
        }
        if text.is_empty() {
            return;
        }
        let raw_w = lines
            .iter()
            .map(|l| self.width(l).ceil())
            .fold(0.0, f32::max)
            - 1.0;
        let raw_h = 9.0 * lines.len() as f32 - 1.0;
        let [mx, my] = [self.mouse[0].floor(), self.mouse[1].floor()];
        let (sw, sh) = (self.lw.floor(), self.lh.floor());
        let mut x = mx + offset_x;
        let mut y = my + offset_y;
        if x + raw_w > sw - 12.0 {
            x = mx - raw_w - offset_x;
        }
        if y + raw_h > sh - 12.0 {
            y = sh - raw_h - 12.0;
        }
        // `MathHelper.clamp(v, min, max)`: `max` wins when the box does not fit.
        x = x.max(12.0).min(sw - raw_w - 12.0);
        y = y.max(12.0).min(sh - raw_h - 12.0);
        self.tooltip_background([x - 2., y - 2., raw_w + 4., raw_h + 4.]);
        for (i, l) in lines.iter().enumerate() {
            self.text(x, y + 9.0 * i as f32, l, WHITE);
        }
    }
}

/// The colour/format state a line leaves for the next: everything after the
/// last colour code or reset (`§0`-`§f`, `§r`), as `FontRenderer` keeps it.
fn last_color_code(line: &str) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut state: Option<String> = None;
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == '\u{a7}' {
            let c = chars[i + 1];
            if c.is_ascii_hexdigit() || c == 'r' {
                state = Some(format!("\u{a7}{c}"));
            } else if "klmnop".contains(c) {
                state
                    .get_or_insert_with(String::new)
                    .push_str(&format!("\u{a7}{c}"));
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    state
}

/// `drawStringCentered`: the left edge `int(cx) - int(width / 2)`.
pub(crate) fn centered_left(cx: f32, width: f32) -> f32 {
    cx.floor() - (width / 2.0).floor()
}

/// `Lang.item_stack_name`: the subtype-aware display name of a stack (wool
/// colours, log species...), falling back to the base item's translation.
pub(crate) fn stack_name(assets: &PreparedAssets, stack: ItemStack) -> String {
    use bta_core::nbt::NbtTag as Tag;
    if !stack.data.is_empty() || stack.id == 16486 {
        let data = stack.data.get();
        let flag = |key| matches!(data.get(key),Some(Tag::Byte(v)) if *v!=0);
        if flag("overrideName") {
            let name = match data.get("name") {
                Some(Tag::String(name)) => name.as_str(),
                _ => "",
            };
            return format!("§o{name}");
        }
        if stack.id == 16486 {
            return if flag("initialized") {
                format!("{} #{}", assets.lang.translate("item.map.name"), stack.meta)
            } else {
                assets.lang.translate("item.map.blank.name").to_owned()
            };
        }
    }
    match stack_key(assets, stack) {
        Some((key, fallback)) => assets
            .lang
            .get(&format!("{key}.name"))
            .map_or(fallback, str::to_string),
        None => item_name(assets, stack.id),
    }
}

/// Java ItemStack.getItemKey includes item-specific state from Data.
fn stack_suffix(stack: ItemStack) -> Option<&'static str> {
    if let Some(color) = stack.brush_color() {
        return Some(bta_assets::SIGN_BOARD_COLORS[15 - usize::from(color)]);
    }
    if stack.flag_contents() != (false, false) {
        return Some("modified");
    }
    stack.language_key_suffix()
}

pub(crate) fn stack_key(assets: &PreparedAssets, stack: ItemStack) -> Option<(String, String)> {
    let ItemStack { id, meta, .. } = stack;
    if let Some(suffix) = stack_suffix(stack) {
        let base = assets.registry.subtype_name(id, 0)?;
        let key = format!("{}.{suffix}", base.item_key);
        let fallback = assets
            .registry
            .creative_catalog
            .iter()
            .flatten()
            .find(|c| c.item_key == key)
            .map_or_else(|| key.clone(), |c| c.display_name.clone());
        return Some((key, fallback));
    }
    let n = assets.registry.subtype_name(id, meta)?;
    Some((n.item_key.clone(), n.display_name.clone()))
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
    draw_item_icon_tinted(ui, ctx, stack, [x, y, size], None);
}

pub(super) fn draw_item_icon_tinted(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    stack: ItemStack,
    [x, y, size]: [f32; 3],
    color: Option<Rgba>,
) {
    let assets = ctx.assets;
    let id = stack.id;
    if let Some(path) = paintbrush_icon_path(stack)
        && let Some(sprite) = sheets::pixel_sprite(assets, &path)
    {
        let scale = size / sprite.size[0] as f32;
        let tint = color.unwrap_or(WHITE);
        for &(rx, ry, len, rgba) in &sprite.runs {
            let rgba =
                std::array::from_fn(|i| (u16::from(rgba[i]) * u16::from(tint[i]) / 255) as u8);
            ui.fill(
                [
                    x + f32::from(rx) * scale,
                    y + f32::from(ry) * scale,
                    f32::from(len) * scale,
                    scale,
                ],
                rgba,
            );
        }
        return;
    }
    if assets.item_is_render_3d(id) {
        let block = assets
            .registry
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.block_id)
            .unwrap_or(id);
        let meta = stack.meta.clamp(0, i16::from(u8::MAX)) as u8;
        let v = assets
            .visuals
            .for_quality(block, meta, ctx.config.leaves_quality(), true);
        let [_, top, _, south, _, east] = v.side_layers;
        if top != 0 || south != 0 || east != 0 {
            let variant = ctx.sim.map_or(SEASON_COLORMAPS[1], |s| {
                if s.seasons.default_colormap {
                    "default"
                } else {
                    SEASON_COLORMAPS[s.seasons.season() as usize]
                }
            });
            let tint = v
                .tint
                .colormap_name()
                .and_then(|k| assets.colormaps.get(k, variant))
                .map_or(WHITE, |map| {
                    let c = map.sample(0.5, 1.0);
                    [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
                });
            let brightness = color.map_or(1., |c| f32::from(c[0]) / 255.);
            let s = ui.s;
            // Real model cuboids (slabs, stairs, fences, chests...); plain cubes
            // fall back to the three-face icon.
            let slot = bta_render::SlotRect {
                x: x * s,
                y: y * s,
                size: size * s,
            };
            ui.list.with_block_brightness(brightness, |list| {
                if !list.iso_block_model_for(assets, block, meta, v, tint, tint, slot) {
                    list.iso_block_icon(top, south, east, tint, tint, slot);
                }
            });
            return;
        }
    }
    let r = ui.px([x, y, size, size]);
    ui.list.textured_rect(
        r,
        bta_render::UiTexture::Atlas((ctx.icon)(id, stack.meta)),
        [0., 0., 1., 1.],
        color.unwrap_or_else(|| assets.flat_plant_item_color(id)),
    );
}

fn paintbrush_icon_path(stack: ItemStack) -> Option<String> {
    let color = stack.meta >> 7;
    if stack.id != bta_world::ids::PAINTBRUSH || !(1..=16).contains(&color) {
        return None;
    }
    Some(format!(
        "item/paintbrush_{}.png",
        bta_assets::SIGN_BOARD_COLORS[(16 - color) as usize]
    ))
}

fn durability_bar(stack: ItemStack, max_damage: i32) -> Option<(f32, Rgba, Rgba)> {
    let damage = if stack.id == bta_world::ids::PAINTBRUSH {
        i32::from(stack.meta & 127)
    } else {
        i32::from(stack.meta)
    };
    if max_damage <= 0 || (damage <= 0 && stack.id != bta_world::ids::QUIVER) {
        return None;
    }
    let remaining = 1.0 - f64::from(damage.clamp(0, max_damage)) / f64::from(max_damage);
    let width = (remaining * 13.0).round() as f32;
    let progress = (remaining * 255.0).round() as u8;
    let hue_sector = f32::from(progress) / 255.0 / 3.0 * 6.0;
    let color = if hue_sector < 1.0 {
        [255, (hue_sector * 255.0).round() as u8, 0, 255]
    } else {
        [((2.0 - hue_sector) * 255.0).round() as u8, 255, 0, 255]
    };
    Some((width, color, [(255 - progress) / 4, 63, 0, 255]))
}

/// Icon plus the shadowed stack count or a durability overlay.
pub(crate) fn draw_stack(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, stack: ItemStack, x: f32, y: f32) {
    draw_item_icon(ui, ctx, stack, x, y, 16.0);
    if stack.count > 1 {
        let t = stack.count.to_string();
        let tx = x + 17.0 - ui.width(&t);
        ui.text(tx, y + 9.0, &t, WHITE);
    }
    let damage_limit = ctx
        .assets
        .registry
        .item_props(stack.id)
        .map_or(0, |p| p.max_damage);
    if let Some((fill, foreground, background)) = durability_bar(stack, damage_limit) {
        ui.fill([x + 2.0, y + 13.0, 13.0, 2.0], [0, 0, 0, 255]);
        ui.fill([x + 2.0, y + 13.0, 12.0, 1.0], background);
        if fill > 0.0 {
            ui.fill([x + 2.0, y + 13.0, fill, 1.0], foreground);
        }
    }
}

/// A `20x20` sprite button (`<base>.png` / `<base>_highlighted.png`), with a
/// stone fallback when the sprite is missing.
pub(crate) fn icon_button(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, r: [f32; 4], base: &str) -> bool {
    let hover = ui.hovered(r);
    let tex = if hover {
        ui.cursor_icon = winit::window::CursorIcon::Pointer;
        format!("{base}_highlighted.png")
    } else {
        format!("{base}.png")
    };
    match sheets::pixel_sprite(ctx.assets, &tex) {
        Some(sprite) => ui.pixel_sprite(&sprite, r[0], r[1], 1.0),
        None => return ui.button(r, "?", true),
    }
    let hit = ui.clicked(r);
    ui.clicks += u32::from(hit);
    hit
}

// FontRendererDefault.splitLineIntoConstrainedLine preserves spaces at
// explicit newlines and trims wrapped lines.
pub(crate) fn wrap(ui: &Ui<'_>, text: &str, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut word = String::new();
    let mut width = 0.;
    let mut word_width = 0.;
    let dash = ui.width("-");
    for c in text.chars() {
        if c == '\n' {
            line.push_str(&word);
            lines.push(std::mem::take(&mut line));
            word.clear();
            width = 0.;
            word_width = 0.;
            continue;
        }
        let advance = ui.width(c.encode_utf8(&mut [0; 4]));
        if word_width + advance + dash > max {
            line.push_str(&word);
            line.push('-');
            word.clear();
            word_width = 0.;
        } else if width + word_width + advance <= max {
            if c == ' ' {
                line.push_str(&word);
                line.push(c);
                width += word_width + advance;
                word.clear();
                word_width = 0.;
            } else {
                word.push(c);
                word_width += advance;
            }
            continue;
        }
        lines.push(line.trim().into());
        line.clear();
        width = 0.;
        word.push(c);
        word_width += advance;
    }
    line.push_str(&word);
    if !line.trim().is_empty() {
        lines.push(line.trim().into());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(t: &str) -> f32 {
        t.chars().count() as f32 * 6.0
    }

    #[test]
    fn widgets_durability_names_scale_and_controls() {
        {
            let mut tool = ItemStack::new(16_386, 1);
            assert_eq!(durability_bar(tool, 384), None);
            tool.meta = 192;
            assert_eq!(
                durability_bar(tool, 384),
                Some((7.0, [254, 255, 0, 255], [31, 63, 0, 255]))
            );
            let quiver = ItemStack::new(bta_world::ids::QUIVER, 1);
            assert_eq!(
                durability_bar(quiver, 192),
                Some((13.0, [0, 255, 0, 255], [0, 63, 0, 255]))
            );
        }
        {
            use bta_core::nbt::NbtTag as Tag;
            let Some(assets) =
                crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                    .unwrap()
            else {
                return;
            };
            let mut stack = ItemStack::with_meta(16486, 1, 42);
            assert_eq!(stack_name(&assets, stack), "Blank Map");
            stack.data = bta_world::ItemData::intern([("initialized".into(), Tag::Byte(1))].into());
            assert_eq!(stack_name(&assets, stack), "Map #42");
            stack.data = bta_world::ItemData::intern(
                [
                    ("overrideName".into(), Tag::Byte(1)),
                    ("name".into(), Tag::String("Cliffs".into())),
                ]
                .into(),
            );
            assert_eq!(stack_name(&assets, stack), "§oCliffs");
        }
        {
            use bta_core::nbt::NbtTag as Tag;
            let Some(assets) =
                crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                    .unwrap()
            else {
                return;
            };
            let mut brush = ItemStack::new(bta_world::ids::PAINTBRUSH, 1);
            brush.meta = 17;
            for (dye, name) in [
                (None, "Paintbrush"),
                (Some(0), "Black Paintbrush"),
                (Some(12), "Light Blue Paintbrush"),
                (Some(15), "White Paintbrush"),
            ] {
                brush.set_brush_color(dye);
                assert_eq!(stack_name(&assets, brush), name);
            }
            for (drawn, dyed, name) in [
                (false, false, "Flag"),
                (true, false, "Flag (Edited)"),
                (false, true, "Flag (Edited)"),
            ] {
                let mut flag = ItemStack::new(16526, 1);
                let items = if dyed {
                    vec![Tag::Compound(Default::default())]
                } else {
                    vec![]
                };
                let fields = [
                    ("Colors".into(), Tag::ByteArray(vec![u8::from(drawn); 96])),
                    (
                        "Items".into(),
                        Tag::List {
                            elem_tag: 10,
                            items,
                        },
                    ),
                ]
                .into();
                flag.data = bta_world::ItemData::intern(
                    [("FlagData".into(), Tag::Compound(fields))].into(),
                );
                assert_eq!(stack_name(&assets, flag), name);
            }
        }
        {
            let mut brush = ItemStack::new(bta_world::ids::PAINTBRUSH, 1);
            brush.meta = 17;
            assert_eq!(paintbrush_icon_path(brush), None);
            brush.set_brush_color(Some(0));
            assert_eq!(
                paintbrush_icon_path(brush).as_deref(),
                Some("item/paintbrush_black.png")
            );
            brush.set_brush_color(Some(15));
            assert_eq!(
                paintbrush_icon_path(brush).as_deref(),
                Some("item/paintbrush_white.png")
            );
            assert_eq!(brush.meta & 127, 17);
        }
        {
            assert_eq!(scaled_resolution(1280.0, 720.0, 0), 3);
            assert_eq!(scaled_resolution(1920.0, 1080.0, 0), 4);
            assert_eq!(scaled_resolution(854.0, 480.0, 0), 2);
            assert_eq!(scaled_resolution(640.0, 480.0, 0), 2);
            // Java ScaledResolution: max(1, min(w / 320, h / 240)), no upper cap.
            assert_eq!(scaled_resolution(320.0, 240.0, 0), 1);
            assert_eq!(scaled_resolution(3840.0, 2160.0, 0), 9);
            assert_eq!(scaled_resolution(1280.0, 720.0, 2), 2);
            assert_eq!(scaled_resolution(1280.0, 720.0, 5), 3);
            let mut list = UiDrawList::new();
            let mut drag = None;
            let input = UiInput::default();
            let ui = Ui::with_scale(&mut list, 1280.0, 720.0, 0, &input, &mut drag, &measure);
            assert_eq!((ui.lw, ui.lh), (427.0, 240.0));
        }
        {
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
    }
}
