//! `ScreenOptions` geometry and its BTA widgets: `SwitchElement`, `SliderElement`
//! and the frame bands, all clipped to the scrolling pane.
//!
//! Layout constants come from `ScreenOptions` (`TOP_SPACING = 24`,
//! `BUTTON_SPACING = 4`, `SEPARATOR_WIDTH = 8`, `PADDING = 8`,
//! `PAGE_BUTTON_HEIGHT = 20`) and were checked against the live Java captures
//! (`options_general`, `options_video`, `options_controls`).

use super::catalog::on_off;
use crate::gui::{BUTTON_HOVER, BUTTON_TEXT, Rgba, Ui, WHITE};

pub(in crate::gui) const TOP: f32 = 24.0;
pub(in crate::gui) const SEPARATOR: f32 = 8.0;
pub(in crate::gui) const PAD: f32 = 8.0;
pub(in crate::gui) const PAGE_H: f32 = 20.0;
pub(in crate::gui) const ROW: f32 = 24.0;
pub(in crate::gui) const HEADER: f32 = 24.0;
pub(in crate::gui) const SCROLLBAR_W: f32 = 6.0;
/// Inactive page labels and section headers.
pub(in crate::gui) const DIM: Rgba = [127, 127, 127, 255];
/// The hairline between a label and its widget.
pub(in crate::gui) const HAIRLINE: Rgba = [127, 127, 127, 95];
/// The extra darkening of the title/bottom bands and the column separator.
pub(in crate::gui) const BAND: Rgba = [0, 0, 0, 0x60];

/// `ScreenOptions.init` geometry for a `w`-wide scaled screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OptionsLayout {
    /// Sidebar width `S = int(W * 0.25)`.
    pub(crate) sidebar: f32,
    /// Sidebar page rows: `x = 4`, width `S - 8`.
    pub(crate) page_x: f32,
    pub(crate) page_w: f32,
    /// Sidebar scrollbar `x = S - 6`.
    pub(crate) page_scrollbar_x: f32,
    /// Top-level content rows: `x = S + 16`, width `W - S - 32`.
    pub(crate) row_x: f32,
    pub(crate) row_w: f32,
    /// Option rows inside a category: indented 16, same right edge.
    pub(crate) child_x: f32,
    pub(crate) child_w: f32,
    /// Main control (`100x20`) right-aligned in the child row.
    pub(crate) control_x: f32,
    /// Reset button (`20x20`) directly left of the control, no gap.
    pub(crate) reset_x: f32,
    /// Content scrollbar `x = W - 6`, width 6.
    pub(crate) scrollbar_x: f32,
}

/// Main option control size.
pub(crate) const CONTROL_W: f32 = 100.0;
/// `KeyBindingComponent`: binding button and clear button widths (no gap).
pub(crate) const KEY_W: f32 = 88.0;
pub(crate) const KEY_CLEAR_W: f32 = 12.0;

impl OptionsLayout {
    pub(crate) fn new(w: f32) -> Self {
        let sidebar = (w * 0.25).floor();
        let row_x = sidebar + SEPARATOR + PAD;
        let row_w = w - sidebar - 32.0;
        let control_x = row_x + row_w - CONTROL_W;
        Self {
            sidebar,
            page_x: 4.0,
            page_w: sidebar - 8.0,
            page_scrollbar_x: sidebar - SCROLLBAR_W,
            row_x,
            row_w,
            child_x: row_x + 16.0,
            child_w: row_w - 16.0,
            control_x,
            reset_x: control_x - 20.0,
            scrollbar_x: w - SCROLLBAR_W,
        }
    }
}

impl Ui<'_> {
    /// Draw a horizontally split sheet sprite: the left half and the right half of
    /// a `sw`-wide source (vanilla button rendering), clipped to `clip_y`.
    pub(crate) fn sheet_split(&mut self, name: &str, sw: f32, dst: [f32; 4], clip: [f32; 2]) {
        let [x, y, w, h] = dst;
        let half = (w / 2.0).floor();
        self.sheet_clipped(name, [0.0, 0.0, half, h], [x, y, half, h], clip);
        self.sheet_clipped(
            name,
            [sw - (w - half), 0.0, w - half, h],
            [x + half, y, w - half, h],
            clip,
        );
    }

    /// [`Ui::sheet_tinted`] cropped to the logical rows `clip = [top, bottom]`.
    pub(crate) fn sheet_clipped(
        &mut self,
        name: &str,
        src: [f32; 4],
        dst: [f32; 4],
        clip: [f32; 2],
    ) {
        let top = dst[1].max(clip[0]);
        let bottom = (dst[1] + dst[3]).min(clip[1]);
        if bottom <= top || dst[3] <= 0.0 {
            return;
        }
        let k = src[3] / dst[3];
        let s = [
            src[0],
            src[1] + (top - dst[1]) * k,
            src[2],
            (bottom - top) * k,
        ];
        self.sheet_tinted(name, s, [dst[0], top, dst[2], bottom - top], WHITE);
    }

    /// `fill` cropped to `clip` rows.
    pub(crate) fn fill_clipped(&mut self, r: [f32; 4], c: Rgba, clip: [f32; 2]) {
        let top = r[1].max(clip[0]);
        let bottom = (r[1] + r[3]).min(clip[1]);
        if bottom > top {
            self.fill([r[0], top, r[2], bottom - top], c);
        }
    }

    /// The `ScreenOptions`-style frame over the world (or dirt): title band, bottom
    /// band and the column separator.
    pub(crate) fn options_frame(&mut self, in_world: bool, separator_x: Option<f32>) {
        let (lw, lh) = (self.lw, self.lh);
        if in_world {
            self.world_scrim();
            self.fill([0.0, 0.0, lw, TOP], BAND);
            self.fill([0.0, lh - 28.0, lw, 28.0], BAND);
            if let Some(x) = separator_x {
                self.fill([x, TOP, SEPARATOR, lh - 28.0 - TOP], BAND);
            }
        } else {
            self.dirt_background();
            self.dirt([0.0, TOP, lw, lh - 28.0 - TOP], [32, 32, 32, 255]);
        }
    }

    pub(super) fn options_dirt(&mut self, sidebar: f32, scroll: f32) {
        let bottom = self.lh - 28.;
        self.dirt_background();
        for (x, right, offset) in [
            (0., sidebar, 0.),
            (sidebar + SEPARATOR, self.lw, scroll.trunc()),
        ] {
            self.list.textured_rect(
                self.px([x, TOP, right - x, bottom - TOP]),
                bta_render::UiTexture::Background,
                [x, TOP + offset, right, bottom + offset].map(|v| v / 32.),
                [32, 32, 32, 255],
            );
        }
    }

    /// BTA `SwitchElement`: background plus a `2w/3` handle on the left (OFF) or
    /// right (ON) with the state centered on the handle. Returns true on click.
    pub(crate) fn switch(&mut self, r: [f32; 4], on: bool, clip: [f32; 2]) -> bool {
        let [x, y, w, h] = r;
        let hover = self.hovered(r) && self.mouse[1] >= clip[0] && self.mouse[1] < clip[1];
        self.sheet_split("switch_bg", 200.0, r, clip);
        let hw = (2.0 * w / 3.0).floor();
        let hx = if on { x + (w / 3.0).floor() + 1.0 } else { x };
        let handle = if hover { "switch_hl" } else { "switch" };
        self.sheet_split(handle, 200.0, [hx, y, hw, h], clip);
        // The pane scissor also clips partially visible text at the scroll edges.
        let c = if hover { BUTTON_HOVER } else { BUTTON_TEXT };
        self.centered(hx + hw / 2.0, y + (h - 8.0) / 2.0, on_off(on), c);
        let hit = hover && self.input.pressed && !self.consumed;
        if hit {
            self.consumed = true;
            self.clicks += 1;
        }
        hit
    }

    /// BTA `SliderElement`: background, `8x20` handle over `w - 8`, centered label.
    /// Returns the dragged position.
    pub(crate) fn bta_slider(
        &mut self,
        r: [f32; 4],
        label: &str,
        value: f32,
        clip: [f32; 2],
    ) -> Option<f32> {
        self.options_slider(r, label, value, clip, true)
    }

    pub(super) fn options_slider(
        &mut self,
        r: [f32; 4],
        label: &str,
        value: f32,
        clip: [f32; 2],
        enabled: bool,
    ) -> Option<f32> {
        let [x, y, w, h] = r;
        let id = self.next_widget_id();
        let inside =
            enabled && self.hovered(r) && self.mouse[1] >= clip[0] && self.mouse[1] < clip[1];
        if self.input.pressed && !self.consumed && inside {
            self.set_drag(id);
            self.consumed = true;
        }
        let active = enabled && self.is_dragging(id);
        let mut v = value.clamp(0.0, 1.0);
        if active {
            v = ((self.mouse[0] - x - 4.0) / (w - 8.0)).clamp(0.0, 1.0);
        }
        let hover = active || inside;
        self.sheet_split("slider_bg", 200.0, r, clip);
        let hx = (x + v * (w - 8.0)).floor();
        let handle = if !enabled {
            "slider_disabled"
        } else if hover {
            "slider_hl"
        } else {
            "slider"
        };
        self.sheet_clipped(handle, [0.0, 0.0, 8.0, 20.0], [hx, y, 8.0, h], clip);
        let c = if !enabled {
            [160, 160, 160, 255]
        } else if hover {
            BUTTON_HOVER
        } else {
            BUTTON_TEXT
        };
        let t = self.ellipsize(label, w - 4.0);
        self.centered(x + w / 2.0, y + (h - 8.0) / 2.0, &t, c);
        active.then_some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_geometry_matches_screen_options() {
        // 1280x720 at GUI scale 3: W = 426.
        let g = OptionsLayout::new(426.0);
        assert_eq!(g.sidebar, 106.0);
        assert_eq!((g.page_x, g.page_w, g.page_scrollbar_x), (4.0, 98.0, 100.0));
        assert_eq!((g.row_x, g.row_w), (122.0, 288.0));
        assert_eq!((g.child_x, g.child_w), (138.0, 272.0));
        assert_eq!((g.control_x, g.reset_x), (310.0, 290.0));
        assert_eq!(g.control_x + CONTROL_W, 426.0 - 16.0);
        assert_eq!(g.scrollbar_x, 420.0);
        assert_eq!(KEY_W + KEY_CLEAR_W, CONTROL_W);
        // 1920x1080 at GUI scale 4: W = 480.
        let g = OptionsLayout::new(480.0);
        assert_eq!((g.sidebar, g.row_x, g.control_x), (120.0, 136.0, 364.0));
    }
}
