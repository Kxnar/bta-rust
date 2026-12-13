//! BTA 8.0.1 `ScreenPaintingPicker`: a full-screen vertical carousel of the 36
//! `ArtType`s centred on the player's selected art (no panel or buttons). The
//! selected art sits at the centre with its title and artist below; following arts
//! fade out downwards and previous arts upwards. The wheel scrolls (down = next),
//! hovering outlines an art, a left click selects it and closes, Escape closes.

use super::{Action, GuiContext, GuiState, Screen, Ui, WHITE};
use bta_world::art::{self, ART, ArtType};

/// The carousel position (index of the centred art).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PaintingPicker {
    pub(crate) center: usize,
}

/// One placed art of the carousel (GUI units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ArtSlot {
    pub(crate) index: usize,
    pub(crate) rect: [i32; 4],
    pub(crate) alpha: f32,
}

/// The carousel for a `w x h` scaled screen at GUI scale `gui_scale`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PickerLayout {
    /// Art scale `min(int(h * 0.9 / 64), gui_scale)`.
    pub(crate) scale: i32,
    /// The centred art first, then the following arts downwards, then the previous
    /// arts upwards (the click order).
    pub(crate) slots: Vec<ArtSlot>,
    /// Title and artist text positions.
    pub(crate) title: [i32; 2],
    pub(crate) artist: [i32; 2],
}

/// `ScreenPaintingPicker.render` geometry.
pub(crate) fn picker_layout(w: i32, h: i32, gui_scale: i32, center: usize) -> PickerLayout {
    let n = ART.len();
    let s = ((h as f32 * 0.9 / 64.0) as i32).min(gui_scale).max(1);
    let (cx, cy) = (w / 2, h / 2);
    let x = cx - 32 * s;
    let size = |a: &ArtType| (i32::from(a.width) * s, i32::from(a.height) * s);
    let main = art::get(center);
    let (mw, mh) = size(main);
    let mut slots = vec![ArtSlot {
        index: center % n,
        rect: [x, cy - mh / 2, mw, mh],
        alpha: 1.0,
    }];
    let half = h as f32 / 2.0;
    // Following arts below the centre.
    let mut dy = mh / 2 + 30;
    for k in 1..n {
        let i = (center + k) % n;
        let (aw, ah) = size(art::get(i));
        let alpha = 0.75 * (1.0 - dy as f32 / half);
        if alpha <= 0.0 {
            break;
        }
        slots.push(ArtSlot {
            index: i,
            rect: [x, cy + dy, aw, ah],
            alpha,
        });
        dy += ah + 2;
    }
    // Previous arts above it.
    let mut dy = -mh / 2;
    for k in 1..n {
        let i = (center + n - k) % n;
        let (aw, ah) = size(art::get(i));
        dy -= ah + 2;
        let alpha = 0.75 * (1.0 + (dy + ah) as f32 / half);
        if alpha <= 0.0 {
            break;
        }
        slots.push(ArtSlot {
            index: i,
            rect: [x, cy + dy, aw, ah],
            alpha,
        });
    }
    let title_y = cy + i32::from(main.height) / 2 * s + 4;
    PickerLayout {
        scale: s,
        slots,
        title: [x, title_y],
        artist: [x, title_y + 12],
    }
}

impl PickerLayout {
    /// The art under the cursor with a strict interior test (hover outline).
    pub(crate) fn hovered(&self, mouse: [f32; 2]) -> Option<usize> {
        self.slots
            .iter()
            .find(|a| {
                let [x, y, w, h] = a.rect.map(|v| v as f32);
                mouse[0] > x && mouse[0] < x + w && mouse[1] > y && mouse[1] < y + h
            })
            .map(|a| a.index)
    }

    /// The art a left click selects (inclusive edges, first hit).
    pub(crate) fn clicked(&self, mouse: [f32; 2]) -> Option<usize> {
        self.slots
            .iter()
            .find(|a| {
                let [x, y, w, h] = a.rect.map(|v| v as f32);
                mouse[0] >= x && mouse[0] <= x + w && mouse[1] >= y && mouse[1] <= y + h
            })
            .map(|a| a.index)
    }
}

impl PaintingPicker {
    /// One wheel read: negative = next art, positive = previous.
    pub(crate) fn wheel(&mut self, scroll: f32) {
        let n = ART.len();
        if scroll < 0.0 {
            self.center = (self.center + 1) % n;
        } else if scroll > 0.0 {
            self.center = (self.center + n - 1) % n;
        }
    }
}

impl GuiState {
    /// `ItemPainting.onUse`: open the picker centred on the player's art.
    pub(crate) fn open_painting_picker(&mut self, selected: usize) {
        self.painting = PaintingPicker {
            center: selected % ART.len(),
        };
        self.push(Screen::PaintingPicker);
    }

    pub(super) fn painting_picker_screen(
        &mut self,
        ui: &mut Ui<'_>,
        _ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        // ScreenPaintingPicker renders directly over the world.
        self.painting.wheel(ui.input.scroll);
        let layout = picker_layout(
            ui.lw as i32,
            ui.lh as i32,
            ui.s.round() as i32,
            self.painting.center,
        );
        let hover = layout.hovered(ui.mouse);
        let s = layout.scale as f32;
        for slot in &layout.slots {
            let a = &ART[slot.index];
            let [x, y, w, h] = slot.rect.map(|v| v as f32);
            let hovered = hover == Some(slot.index);
            let alpha = if hovered { 1.0 } else { slot.alpha };
            if hovered {
                ui.fill([x - s, y - s, w + 2.0 * s, h + 2.0 * s], WHITE);
            }
            let tint = [255, 255, 255, (alpha.clamp(0.0, 1.0) * 255.0) as u8];
            let name = format!("art_{}", a.suffix);
            let src = [0.0, 0.0, f32::from(a.width), f32::from(a.height)];
            if !ui.sheet_tinted(&name, src, [x, y, w, h], tint) {
                ui.fill([x, y, w, h], [0x6B, 0x4A, 0x2F, tint[3]]);
            }
        }
        let main = art::get(self.painting.center);
        let [tx, ty] = layout.title.map(|v| v as f32);
        ui.text(tx, ty, main.title, WHITE);
        let [ax, ay] = layout.artist.map(|v| v as f32);
        ui.text(ax, ay, art::ARTIST, [0x7F, 0x7F, 0x7F, 0x7F]);
        if ui.input.pressed
            && !ui.consumed
            && let Some(i) = layout.clicked(ui.mouse)
        {
            ui.consumed = true;
            ui.clicks += 1;
            out.push(Action::SetPaintingArt(i));
            self.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn painting_picker_geometry_sheets_and_input() {
        {
            // 426x240 scaled: s = min(int(240 * 0.9 / 64), 3) = 3.
            let l = picker_layout(426, 240, 3, 0);
            assert_eq!(l.scale, 3);
            let main = l.slots[0];
            assert_eq!(
                (main.index, main.rect, main.alpha),
                (0, [117, 96, 48, 48], 1.0)
            );
            assert_eq!(l.title, [117, 148]);
            assert_eq!(l.artist, [117, 160]);
            // Next (Aztec) 30 px below the centre art, fading with distance.
            let next = l.slots[1];
            assert_eq!((next.index, next.rect), (1, [117, 174, 48, 48]));
            assert!((next.alpha - 0.4125).abs() < 1e-6);
            assert_eq!(l.slots[2].rect[1], 224);
            assert!((l.slots[2].alpha - 0.1).abs() < 1e-6);
            // Previous (wrapping to BurningSkull, 64x64 -> 192x192) above it.
            let prev = l.slots.iter().find(|a| a.index == 35).unwrap();
            assert_eq!(prev.rect, [117, 120 - 24 - 194, 192, 192]);
            assert!(l.slots.iter().all(|a| a.alpha > 0.0 && a.alpha <= 1.0));
            // Small windows clamp the scale by height.
            assert_eq!(picker_layout(320, 120, 4, 0).scale, 1);
            assert_eq!(picker_layout(1000, 1000, 2, 0).scale, 2);
        }
        {
            let sheets = crate::gui::sheets::ART_SHEETS;
            assert_eq!(sheets.len(), ART.len());
            for (a, (name, rel, crop)) in ART.iter().zip(sheets) {
                assert_eq!(*name, format!("art_{}", a.suffix));
                assert_eq!(*rel, format!("art/{}.png", a.suffix));
                assert_eq!(*crop, Some([0, 0, u32::from(a.width), u32::from(a.height)]));
            }
        }
        {
            let mut p = PaintingPicker { center: 0 };
            p.wheel(-1.0);
            assert_eq!(p.center, 1);
            p.wheel(1.0);
            p.wheel(1.0);
            assert_eq!(p.center, 35);
            p.wheel(0.0);
            assert_eq!(p.center, 35);
            for _ in 0..36 {
                p.wheel(-1.0);
            }
            assert_eq!(p.center, 35);
            let l = picker_layout(426, 240, 3, 0);
            // Strict interior for hover, inclusive edges for clicks.
            assert_eq!(l.hovered([117.0, 100.0]), None);
            assert_eq!(l.clicked([117.0, 100.0]), Some(0));
            assert_eq!(l.hovered([140.0, 120.0]), Some(0));
            assert_eq!(l.clicked([140.0, 200.0]), Some(1));
            assert_eq!(l.clicked([10.0, 10.0]), None);
            // Every art is reachable and centred with its own title.
            for i in 0..36 {
                let l = picker_layout(426, 240, 3, i);
                assert_eq!(l.slots[0].index, i);
                assert_eq!(l.clicked([140.0, 120.0]), Some(i));
            }
        }
    }
}
