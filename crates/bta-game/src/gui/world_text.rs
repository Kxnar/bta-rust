//! Editable fields in `ScreenCreateWorld` (Java's `TextFieldElement`).

use super::{BUTTON_TEXT, GRAY, TextEdit, Ui, chat::ChatState, widgets::net_text_character};

#[derive(Clone, Debug, Default)]
pub(super) struct WorldText {
    pub(super) value: String,
    cursor: usize,
    focused_at: u64,
}

impl WorldText {
    pub(super) fn before_cursor(&self) -> &str {
        &self.value[..self.cursor]
    }

    pub(super) fn focus(&mut self, tick: u64) {
        self.cursor = self.value.len();
        self.focused_at = tick;
    }

    pub(super) fn set(&mut self, value: String) {
        let column = self.value[..self.cursor].chars().count();
        self.cursor = value
            .char_indices()
            .nth(column)
            .map_or(value.len(), |(at, _)| at);
        self.value = value;
    }

    pub(super) fn insert(&mut self, text: &str, limit: usize) {
        // Java's allowed characters are single UTF-16 units.
        let remaining = limit.saturating_sub(self.value.chars().count());
        let allowed: String = text
            .chars()
            .filter(|&ch| net_text_character(ch))
            .take(remaining)
            .collect();
        self.value.insert_str(self.cursor, &allowed);
        self.cursor += allowed.len();
    }

    fn target(&self, forward: bool, word: bool) -> usize {
        let anchor = |at: usize, ch: char| {
            !word || (ch != ' ' && self.value[..at].ends_with(java_whitespace))
        };
        if forward {
            self.value[self.cursor..]
                .char_indices()
                .skip(1)
                .map(|(at, ch)| (self.cursor + at, ch))
                .find(|&(at, ch)| anchor(at, ch))
                .map_or(self.value.len(), |(at, _)| at)
        } else {
            self.value[..self.cursor]
                .char_indices()
                .rev()
                .find(|&(at, ch)| anchor(at, ch))
                .map_or(0, |(at, _)| at)
        }
    }

    pub(super) fn erase(&mut self, forward: bool, word: bool) {
        let target = self.target(forward, word);
        let start = self.cursor.min(target);
        self.value.replace_range(start..self.cursor.max(target), "");
        self.cursor = start;
    }

    pub(super) fn edit(&mut self, edit: &TextEdit, limit: usize, chat: &mut ChatState) {
        match edit {
            TextEdit::Text(text) => self.insert(text, limit),
            TextEdit::Backspace { word } => self.erase(false, *word),
            TextEdit::Delete { word } => self.erase(true, *word),
            TextEdit::Move { forward, word } => self.cursor = self.target(*forward, *word),
            TextEdit::Home => self.cursor = 0,
            TextEdit::End => self.cursor = self.value.len(),
            TextEdit::Copy => {
                if let Err(error) = chat.clipboard().and_then(|cb| cb.set_text(&self.value)) {
                    tracing::warn!("copying world field to clipboard: {error}");
                }
            }
            TextEdit::Paste => match chat.clipboard().and_then(arboard::Clipboard::get_text) {
                Ok(text) => self.insert(&text, limit),
                Err(error) => tracing::warn!("reading world field clipboard: {error}"),
            },
            _ => {}
        }
    }

    pub(super) fn draw(
        &self,
        ui: &mut Ui<'_>,
        rect: [f32; 4],
        hint: &str,
        focused: bool,
        tick: u64,
    ) {
        self.draw_field(ui, rect, hint, focused, tick, true);
    }
    pub(super) fn draw_field(
        &self,
        ui: &mut Ui<'_>,
        rect: [f32; 4],
        hint: &str,
        focused: bool,
        tick: u64,
        background: bool,
    ) {
        let [x, y, w, h] = rect;
        if ui.hovered(rect) {
            ui.cursor_icon = winit::window::CursorIcon::Text;
        }
        if background {
            ui.fill([x - 1.0, y - 1.0, w + 2.0, h + 2.0], GRAY);
            ui.fill(rect, [0, 0, 0, 255]);
        }
        let (x, y) = (x + 4.0, y + (h - 8.0) / 2.0);
        if self.value.is_empty() && !focused {
            ui.text(x, y, hint, [0x5F, 0x5F, 0x5F, 255]);
            return;
        }

        // Java sizes the visible substring using the underscore glyph's width.
        let columns = (w / ui.width("_").ceil().max(1.0)) as usize;
        let length = self.value.chars().count();
        let caret = self.value[..self.cursor].chars().count();
        let shown = if length >= columns {
            let start = caret.saturating_sub(columns);
            let end = caret.min(length).max(columns);
            let byte_at = |column| {
                self.value
                    .char_indices()
                    .nth(column)
                    .map_or(self.value.len(), |(at, _)| at)
            };
            &self.value[byte_at(start)..byte_at(end)]
        } else {
            &self.value
        };
        ui.text(x, y, shown, BUTTON_TEXT);
        if focused && ((tick - self.focused_at) / 6).is_multiple_of(2) {
            let mut offset = ui.width(&self.value[..self.cursor]).ceil();
            if offset >= w - 4.0
                && let Some(ch) = self.value.chars().rev().nth(1)
            {
                offset = w - 4.0 - ui.width(ch.encode_utf8(&mut [0; 4])).ceil();
            }
            ui.text(x + offset, y + 1.0, "_", BUTTON_TEXT);
        }
    }
}

fn java_whitespace(ch: char) -> bool {
    matches!(ch, '\t'..='\r' | '\u{1c}'..=' ' | '\u{1680}' | '\u{2000}'..='\u{2006}'
        | '\u{2008}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_world_edits_at_the_caret_and_filters_pasted_text() {
        let mut seed = WorldText::default();
        let mut chat = ChatState::default();
        seed.insert("1234", 1000);
        for _ in 0..2 {
            seed.edit(
                &TextEdit::Move {
                    forward: false,
                    word: false,
                },
                1000,
                &mut chat,
            );
        }
        seed.insert(" A\né🙂 ", 1000);
        assert_eq!(seed.value, "12 Aé 34");
        seed.edit(
            &TextEdit::Move {
                forward: false,
                word: true,
            },
            1000,
            &mut chat,
        );
        seed.erase(true, true);
        assert_eq!(seed.value, "12 34");
        seed.edit(&TextEdit::Home, 1000, &mut chat);
        seed.erase(true, false);
        seed.edit(&TextEdit::End, 1000, &mut chat);
        seed.erase(false, false);
        assert_eq!(seed.value, "2 3");
        seed.insert(&"9".repeat(1100), 1000);
        assert_eq!(seed.value.len(), 1000);
    }
}
