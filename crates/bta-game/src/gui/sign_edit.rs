//! Sign text and picture editing.

use super::{Action, GuiState, Ui, WHITE, sheets};
use bta_assets::{PreparedAssets, SIGN_BOARD_COLORS, SIGN_PICTURES};
use bta_world::BlockPos;

#[derive(Clone, Debug)]
pub(crate) struct SignEdit {
    pub(crate) pos: BlockPos,
    pub(crate) lines: [String; 4],
    pub(crate) line: usize,
    pub(crate) picture: u8,
    pub(crate) ink: u8,
    pub(crate) glowing: bool,
    pub(crate) paint: Option<u8>,
    pub(crate) wall: bool,
}

impl GuiState {
    pub(super) fn sign_editor(
        &mut self,
        ui: &mut Ui<'_>,
        assets: &PreparedAssets,
        out: &mut Vec<Action>,
    ) {
        let Some(sign) = self.sign.as_mut() else {
            self.pop();
            return;
        };
        ui.world_scrim();
        let cx = (ui.lw / 2.0).floor();
        let columns = (ui.lw / 27.0).clamp(7.0, 12.0) as usize;
        let rows = SIGN_PICTURES.len().div_ceil(columns) as f32;
        let top = ((ui.lh - 103.0 - rows * 15.0) / 2.0).max(0.0).floor();
        ui.centered(cx, top, "Edit sign message:", WHITE);
        let line = &mut sign.lines[sign.line];
        for ch in ui.input.text.chars() {
            if !ch.is_control() && line.encode_utf16().count() + ch.len_utf16() <= 15 {
                line.push(ch);
            }
        }
        if ui.input.backspace {
            line.pop();
        }
        if ui.input.key_up {
            sign.line = (sign.line + 3) % 4;
        }
        if ui.input.key_down || ui.input.enter || ui.input.tab {
            sign.line = (sign.line + 1) % 4;
        }

        let board = [cx - 48.0, top + 15.0, 96.0, 48.0];
        for row in 0..4 {
            if ui.clicked([board[0], board[1] + 4.0 + row as f32 * 10.0, board[2], 10.0]) {
                sign.line = row;
            }
        }
        let sheet = sign.paint.map_or_else(
            || "sign".to_string(),
            |n| format!("sign-board-{}", SIGN_BOARD_COLORS[usize::from(n)]),
        );
        if !ui.sheet_tinted(&sheet, [2.0, 2.0, 24.0, 12.0], board, WHITE) {
            ui.fill(board, [160, 120, 70, 255]);
        }
        if !sign.wall {
            ui.sheet_tinted(
                &sheet,
                [2.0, 16.0, 2.0, 14.0],
                [cx - 4.0, board[1] + board[3], 8.0, 14.0],
                WHITE,
            );
        }

        let mut tooltip = None;
        for (i, name) in SIGN_PICTURES.iter().enumerate() {
            let x = cx - columns as f32 * 13.5 + (i % columns) as f32 * 27.0;
            let y = top + 80.0 + (i / columns) as f32 * 15.0;
            let r = [x, y, 26.0, 14.0];
            if ui.clicked(r) {
                sign.picture = i as u8;
            }
            let hovered = ui.hovered(r);
            let color = if sign.picture as usize == i || hovered {
                [230, 230, 230, 255]
            } else {
                [108, 108, 108, 255]
            };
            ui.fill(r, color);
            ui.fill([x + 1.0, y + 1.0, 24.0, 12.0], [161, 122, 74, 255]);
            if let Some(sprite) = sheets::pixel_sprite(assets, &format!("gui/sign/{name}.png")) {
                ui.pixel_sprite(&sprite, x + 1.0, y + 1.0, 1.0);
            }
            if hovered {
                let key = format!("sign.image.{name}");
                tooltip = Some(assets.lang.get(&key).unwrap_or(name).to_string());
            }
        }
        if let Some(name) = SIGN_PICTURES
            .get(usize::from(sign.picture))
            .filter(|_| sign.picture != 0)
            && let Some(sprite) = sheets::pixel_sprite(assets, &format!("gui/sign/{name}.png"))
        {
            for &(x, y, len, color) in &sprite.runs {
                ui.fill(
                    [
                        board[0] + f32::from(x) * 4.0,
                        board[1] + f32::from(y) * 4.0,
                        f32::from(len) * 4.0,
                        4.0,
                    ],
                    color,
                );
            }
        }
        let mut ink = assets.sign_colors[usize::from(sign.ink)];
        if sign.glowing {
            for channel in &mut ink[..3] {
                *channel = channel.saturating_add(96);
            }
        }
        let blink = (self.epoch.elapsed().as_millis() / 300).is_multiple_of(2);
        for (i, l) in sign.lines.iter().enumerate() {
            let t = if i == sign.line && blink {
                format!("> {l} <")
            } else {
                l.clone()
            };
            let w = ui.width(&t);
            ui.text_flat(cx - w / 2.0, board[1] + 5.0 + i as f32 * 10.0, &t, ink);
        }
        let done_y = top + 83.0 + rows * 15.0;
        if ui.button([cx - 100.0, done_y, 200.0, 20.0], "Done", true) {
            out.push(Action::SignDone(sign.pos, sign.lines.clone(), sign.picture));
            self.sign = None;
            self.pop();
        }
        if let Some(label) = tooltip {
            ui.tooltip(&[label]);
        }
    }
}
