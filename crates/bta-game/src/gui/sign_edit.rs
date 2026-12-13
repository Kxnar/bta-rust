//! Sign text and picture editing.

use super::{Action, GuiState, Ui, WHITE, sign_preview};
use bta_assets::{PreparedAssets, SIGN_PICTURES};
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
    pub(crate) keyboard: bool,
}

fn append_sign_text(line: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    // NetCharacters accepts only single UTF-16 units, as in ScreenSignEditor.keyPressed.
    let remaining = 15usize.saturating_sub(line.encode_utf16().count());
    line.extend(
        text.chars()
            .filter(|&ch| super::widgets::net_text_character(ch))
            .take(remaining),
    );
}

// ScreenSignEditor.mouseClicked uses a 72px square, while drawFakeSign
// shades only the 36px-tall visible board.
fn cards(cx: f32, wall: bool, picture: u8) -> [(f32, f32, u8); 2] {
    let y = if wall { 102. } else { 75. };
    let count = SIGN_PICTURES.len() as u8;
    let current = if picture < count { picture } else { 0 };
    [
        (cx - 144., y, (current + count - 1) % count),
        (cx + 72., y, (current + 1) % count),
    ]
}

fn over_card([mx, my]: [f32; 2], x: f32, y: f32, height: f32) -> bool {
    (x..=x + 72.).contains(&mx) && (y..=y + height).contains(&my)
}

impl GuiState {
    pub(super) fn sign_editor(
        &mut self,
        ui: &mut Ui<'_>,
        assets: &PreparedAssets,
        keyboard: bool,
        fancy: bool,
        out: &mut Vec<Action>,
    ) {
        let blink = (self.gui_tick() / 6).is_multiple_of(2);
        let Some(sign) = self.sign.as_mut() else {
            self.pop();
            return;
        };
        ui.world_scrim();
        let cx = (ui.lw / 2.0).floor();
        ui.centered(
            cx,
            40.,
            assets.lang.translate("gui.edit_sign.label.title"),
            WHITE,
        );
        let line = &mut sign.lines[sign.line];
        append_sign_text(line, &ui.input.text);
        if ui.input.backspace {
            line.pop();
        }
        if keyboard {
            // Keyboard::input consumes presses inside its area. ScreenKeyboard
            // closes on outside clicks and delivers its result like Enter.
            if ui.input.enter || ui.input.pressed {
                if sign.line < 3 {
                    sign.line += 1;
                } else {
                    sign.keyboard = false;
                }
            }
            ui.consumed = true;
        } else {
            if ui.input.key_up {
                sign.line = (sign.line + 3) % 4;
            }
            if ui.input.key_down || ui.input.enter {
                sign.line = (sign.line + 1) % 4;
            }
            let first = if sign.wall { 98. } else { 67. };
            for row in 0..4 {
                if ui.clicked([cx - 50., first + row as f32 * 12., 100., 12.]) {
                    sign.line = row;
                    sign.keyboard = true;
                }
            }
            if !ui.consumed
                && (ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed)
            {
                for (x, y, picture) in cards(cx, sign.wall, sign.picture) {
                    if over_card(ui.mouse, x, y, 72.) {
                        sign.picture = picture;
                        ui.clicks += 1;
                        ui.consumed = true;
                        break;
                    }
                }
            }
        }
        sign_preview::draw(ui, assets, sign, blink, fancy);
        let name = SIGN_PICTURES
            .get(usize::from(sign.picture))
            .unwrap_or(&"none");
        let key = format!("sign.image.{name}");
        ui.centered(
            cx,
            if sign.wall { 150. } else { 181. },
            assets.lang.translate(&key),
            WHITE,
        );
        for (x, y, picture) in cards(cx, sign.wall, sign.picture) {
            let dim = !over_card(ui.mouse, x, y, 36.);
            sign_preview::board(ui, assets, sign, picture, [x, y, 72., 36.], dim);
        }
        let done = assets.lang.translate("gui.edit_sign.button.done");
        if ui.button([cx - 100., 200., 200., 20.], done, true) {
            out.push(Action::SignDone(sign.pos, sign.lines.clone(), sign.picture));
            self.sign = None;
            self.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_picture_cards_match_java_mouse_edges_and_wrap() {
        for (wall, y) in [(false, 75.), (true, 102.)] {
            let [(x, top, previous), (right, _, next)] = cards(213., wall, 0);
            assert_eq!((x, top, previous, right, next), (69., y, 44, 285., 1));
            assert!(!over_card([69., y + 73.], x, y, 72.));
            assert!(over_card([69., y + 72.], x, y, 72.));
            assert!(!over_card([69., y + 72.], x, y, 36.));
            assert!(over_card([357., y], right, y, 72.));
            assert_eq!(cards(213., wall, 44)[1].2, 0);
        }
    }

    #[test]
    fn sign_filters_net_characters_before_applying_line_limit() {
        let mut line = String::from("123456789012");
        append_sign_text(&mut line, "\t\u{7f}\u{80}\u{200b}\u{e000}\u{378}😀é中!x");
        assert_eq!(line, "123456789012é中!");
    }
}
