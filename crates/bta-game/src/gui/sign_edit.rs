//! `ScreenEditSign`: four 15-character lines on the sign board.

use super::machines::SIGN_LINE_LIMIT;
use super::{Action, GuiState, Ui, WHITE};
use bta_world::BlockPos;

#[derive(Clone, Debug)]
pub(crate) struct SignEdit {
    pub(crate) pos: BlockPos,
    pub(crate) lines: [String; 4],
    pub(crate) line: usize,
}

impl GuiState {
    pub(super) fn sign_editor(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let Some(sign) = self.sign.as_mut() else {
            self.pop();
            return;
        };
        ui.world_scrim();
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.centered(cx, 40.0, "Edit sign message:", WHITE);
        for ch in ui.input.text.chars() {
            if !ch.is_control() && sign.lines[sign.line].chars().count() < SIGN_LINE_LIMIT {
                sign.lines[sign.line].push(ch);
            }
        }
        if ui.input.backspace {
            sign.lines[sign.line].pop();
        }
        if ui.input.key_up {
            sign.line = (sign.line + 3) % 4;
        }
        if ui.input.key_down || ui.input.enter || ui.input.tab {
            sign.line = (sign.line + 1) % 4;
        }
        // Board (front face texels 2..26 x 2..14 of entity/sign.png) at 4x, plus post.
        let (bw, bh) = (96.0, 48.0);
        let (bx, by) = (cx - bw / 2.0, 60.0);
        if !ui.sheet_tinted("sign", [2.0, 2.0, 24.0, 12.0], [bx, by, bw, bh], WHITE) {
            ui.fill([bx, by, bw, bh], [160, 120, 70, 255]);
        }
        ui.sheet_tinted(
            "sign",
            [2.0, 16.0, 2.0, 14.0],
            [cx - 4.0, by + bh, 8.0, 56.0],
            WHITE,
        );
        let blink = (self.epoch.elapsed().as_millis() / 300).is_multiple_of(2);
        let sign = self.sign.as_ref().unwrap();
        for (i, l) in sign.lines.iter().enumerate() {
            let t = if i == sign.line && blink {
                format!("> {l} <")
            } else {
                l.clone()
            };
            let w = ui.width(&t);
            ui.text_flat(cx - w / 2.0, by + 6.0 + i as f32 * 10.0, &t, [0, 0, 0, 255]);
        }
        if ui.button(
            [cx - 100.0, (lh / 4.0).floor() + 120.0, 200.0, 20.0],
            "Done",
            true,
        ) {
            out.push(Action::SignDone(sign.pos, sign.lines.clone()));
            self.sign = None;
            self.pop();
        }
    }
}
