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
pub(crate) const DOUBLE_CLICK: Duration = Duration::from_millis(300);

/// One `18x18` slot frame cut from `inventory.png` (the first main-inventory slot).
const SLOT_UV: [f32; 4] = [7.0 / 256.0, 83.0 / 256.0, 25.0 / 256.0, 101.0 / 256.0];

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

    pub(crate) fn clicked(&mut self, r: [f32; 4]) -> bool {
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

/// `drawStringCentered`: the left edge `int(cx) - int(width / 2)`.
pub(crate) fn centered_left(cx: f32, width: f32) -> f32 {
    cx.floor() - (width / 2.0).floor()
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
            let slot = bta_render::SlotRect {
                x: x * s,
                y: y * s,
                size: size * s,
            };
            if !ui
                .list
                .iso_block_model(assets, block, meta, tint, tint, slot)
            {
                ui.list.iso_block_icon(top, south, east, tint, tint, slot);
            }
            return;
        }
    }
    let r = ui.px([x, y, size, size]);
    ui.list.atlas_icon(r, (ctx.icon)(id, stack.meta));
}

/// Icon plus the shadowed stack count (bottom-right, like `renderItemOverlayIntoGUI`).
pub(crate) fn draw_stack(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, stack: ItemStack, x: f32, y: f32) {
    draw_item_icon(ui, ctx, stack, x, y, 16.0);
    if stack.count > 1 {
        let t = stack.count.to_string();
        let tx = x + 17.0 - ui.width(&t);
        ui.text(tx, y + 9.0, &t, WHITE);
    }
}

/// A `20x20` sprite button (`<base>.png` / `<base>_highlighted.png`), with a
/// stone fallback when the sprite is missing.
pub(crate) fn icon_button(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, r: [f32; 4], base: &str) -> bool {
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

/// Wrap `text` to `width` logical pixels.
pub(crate) fn wrap(ui: &Ui<'_>, text: &str, width: f32) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let next = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if ui.width(&next) > width && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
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
    fn gui_scale_matches_scaled_resolution() {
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
}
