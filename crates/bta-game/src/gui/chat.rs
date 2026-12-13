//! `GuiChat`: the chat input bar with history and Tab completion, and the fading
//! chat log above the hotbar.

use super::hud_layout::Part;
use crate::config::GameConfig;

use super::{Action, BUTTON_TEXT, GuiContext, GuiState, TextEdit, Ui};
use bta_world::Sim;
use std::time::Instant;

/// Chat lines kept in the log.
pub(crate) const CHAT_HISTORY: usize = 100;
const SEND_HISTORY_LIMIT: usize = 100;
const INPUT_LIMIT: usize = 256;
const SUGGESTION_ROWS: usize = 10;
/// Seconds a chat line stays on the HUD (`GuiIngame`: 200 ticks).
pub(crate) const CHAT_FADE_SECONDS: f32 = 10.0;

#[derive(Default)]
pub(crate) struct ChatState {
    pub(crate) log: Vec<(String, Instant)>,
    pub(crate) input: String,
    pub(crate) history: Vec<String>,
    cursor: usize,
    hist: Option<usize>,
    draft: Option<String>,
    tab: Option<(String, usize, isize)>,
    suggestion_scroll: usize,
    suggestion_area: Option<[f32; 4]>,
    scroll: f32,
    pub(crate) picker: bool,
    emote_scroll: i32,
    clipboard: Option<arboard::Clipboard>,
}

// ChatEmotes.getEmotes() iteration order from the pinned client.
const EMOTES: &str = "←♫☂✉☀✔♠♣↑⚐⌚☁⛄❌❄⭐❤↓→♀☽⛏☺♂♪☠⌛⚡☻♦";

impl ChatState {
    fn select_emote(&mut self, x: i32, y: i32, shift: bool) {
        if !(0..80).contains(&x) || !(0..64).contains(&y) {
            return;
        }
        let cell = (y + self.emote_scroll) / 16 * 5 + x / 16;
        if let Some(c) = EMOTES.chars().nth(cell as usize) {
            self.append_input(&c.to_string());
            self.picker = shift;
        }
    }

    fn emote_picker(&mut self, ui: &mut Ui<'_>, x: f32, button_y: f32, top: f32) {
        let button = [x, button_y, 12., 12.];
        let over = ui.hovered(button);
        let highlight = [255, 255, 255, 128];
        let yellow = [255, 255, 160, 255];
        ui.fill(button, if over { highlight } else { [0, 0, 0, 128] });
        ui.centered(
            x + 6.,
            button_y + 2.,
            "☺",
            if over { yellow } else { BUTTON_TEXT },
        );
        if over && ui.input.pressed {
            self.picker = !self.picker;
            ui.consumed = true;
        }
        if !self.picker {
            return;
        }
        self.emote_scroll = (self.emote_scroll - (ui.input.scroll / 0.1) as i32).clamp(0, 32);
        if !ui.consumed && ui.input.pressed && ui.hovered([x, top, 80., 64.]) {
            self.select_emote(
                (ui.mouse[0] - x) as i32,
                (ui.mouse[1] - top) as i32,
                ui.input.shift,
            );
            ui.consumed = true;
            if !self.picker {
                return;
            }
        }
        ui.fill([x, top, 82., 64.], [0, 0, 0, 192]);
        ui.fill(
            [x + 80., top + (self.emote_scroll * 22 / 32) as f32, 2., 42.],
            [128, 128, 128, 255],
        );
        for (i, c) in EMOTES.chars().enumerate() {
            let xx = x + (i % 5 * 16) as f32;
            let yy = top + (i / 5 * 16) as f32 - self.emote_scroll as f32;
            let from = yy.max(top);
            let to = (yy + 16.).min(top + 64.);
            if from >= to {
                continue;
            }
            let rect = [xx, from, 16., to - from];
            let hover = ui.hovered(rect);
            if hover {
                ui.fill(rect, highlight);
            }
            let text = c.to_string();
            let left = super::widgets::centered_left(xx + 8., ui.width(&text));
            ui.list.text_shadow_clipped(
                [left * ui.s, (yy + 4.) * ui.s],
                &text,
                ui.s,
                if hover { yellow } else { [255; 4] },
                [top * ui.s, (top + 64.) * ui.s],
            );
        }
    }
}

#[test]
fn chat_emote_grid_keeps_shift_selection_open_and_respects_scroll() {
    let mut chat = ChatState {
        picker: true,
        ..Default::default()
    };
    chat.append_input("a");
    chat.select_emote(0, 0, true);
    assert_eq!(chat.input, "a←");
    assert!(chat.picker);
    chat.emote_scroll = 32;
    chat.select_emote(80, 63, false);
    assert!(chat.picker);
    chat.select_emote(79, 63, false);
    assert_eq!(chat.input, "a←♦");
    assert!(!chat.picker);
}

impl ChatState {
    pub(crate) fn push(&mut self, line: impl Into<String>) {
        self.log.push((line.into(), Instant::now()));
        if self.log.len() > CHAT_HISTORY {
            self.log.remove(0);
        }
    }

    pub(super) fn reset_navigation(&mut self) {
        self.cursor = self.input.len();
        self.hist = None;
        self.draft = None;
        self.reset_completion();
    }

    pub(super) fn reset_scroll(&mut self) {
        self.picker = false;
        self.emote_scroll = 0;
        self.scroll = 0.0;
        self.suggestion_area = None;
    }

    fn reset_completion(&mut self) {
        self.tab = None;
        self.suggestion_scroll = 0;
    }

    fn scroll_log(&mut self, wheel: f32, visible: usize) -> usize {
        self.scroll =
            (self.scroll + wheel).clamp(0.0, self.log.len().saturating_sub(visible) as f32);
        self.scroll as usize
    }

    fn append_input(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut remaining = INPUT_LIMIT.saturating_sub(self.input.encode_utf16().count());
        for ch in text
            .chars()
            .filter(|&ch| super::widgets::net_text_character(ch))
        {
            if let Some(next) = remaining.checked_sub(ch.len_utf16()) {
                self.input.insert(self.cursor, ch);
                self.cursor += ch.len_utf8();
                self.reset_completion();
                remaining = next;
            }
        }
    }

    fn erase(&mut self) {
        self.delete(false, false);
    }

    fn move_target(&self, forward: bool, word: bool) -> usize {
        let is_anchor = |i: usize| {
            !word
                || (self.input[i..].starts_with(|c: char| c != ' ')
                    && self.input[..i]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_whitespace))
        };
        if forward {
            self.input[self.cursor..]
                .char_indices()
                .skip(1)
                .map(|(i, _)| self.cursor + i)
                .find(|&i| is_anchor(i))
                .unwrap_or(self.input.len())
        } else {
            self.input[..self.cursor]
                .char_indices()
                .rev()
                .map(|(i, _)| i)
                .find(|&i| i == 0 || is_anchor(i))
                .unwrap_or(0)
        }
    }

    fn delete(&mut self, forward: bool, word: bool) {
        let target = self.move_target(forward, word);
        self.input
            .replace_range(self.cursor.min(target)..self.cursor.max(target), "");
        self.cursor = self.cursor.min(target);
        self.reset_completion();
    }

    pub(crate) fn clipboard(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        if self.clipboard.is_none() {
            self.clipboard = Some(arboard::Clipboard::new()?);
        }
        Ok(self.clipboard.as_mut().unwrap())
    }

    fn copy(&mut self) {
        let draft = self.input.clone();
        if let Err(error) = self
            .clipboard()
            .and_then(|clipboard| clipboard.set_text(draft))
        {
            tracing::warn!("copying chat text: {error}");
        }
    }

    fn paste(&mut self) {
        match self.clipboard().and_then(arboard::Clipboard::get_text) {
            Ok(text) => self.append_input(&text),
            Err(error) => tracing::warn!("reading chat clipboard: {error}"),
        }
    }

    fn complete(&mut self, sim: Option<&Sim>, reverse: bool) {
        let delta = if reverse { -1 } else { 1 };
        let index = self
            .tab
            .as_ref()
            .map_or(if reverse { -2 } else { 0 }, |(_, _, current)| {
                current + delta
            });
        self.select_completion(sim, index);
    }

    fn select_completion(&mut self, sim: Option<&Sim>, index: isize) {
        let (base, cursor) = self.tab.as_ref().map_or_else(
            || (self.input.clone(), self.cursor),
            |(base, cursor, _)| (base.clone(), *cursor),
        );
        let candidates = crate::chat::completions(&base[..cursor], sim);
        let active = index.rem_euclid(candidates.len().max(1) as isize) as usize;
        if let Some(done) = candidates.get(active) {
            self.cursor = done.len();
            self.input = done.clone() + &base[cursor..];
            self.tab = Some((base, cursor, active as isize));
            if active >= self.suggestion_scroll + SUGGESTION_ROWS {
                self.suggestion_scroll = active + 1 - SUGGESTION_ROWS;
            } else if active < self.suggestion_scroll {
                self.suggestion_scroll = active;
            }
        }
    }

    fn draw_suggestions(&mut self, ui: &mut Ui<'_>, sim: Option<&Sim>, x: f32, y: f32) {
        const HEIGHT: f32 = 12.0;
        let prefix = self
            .tab
            .as_ref()
            .map_or(&self.input[..self.cursor], |(base, cursor, _)| {
                &base[..*cursor]
            });
        let candidates = crate::chat::completions(prefix, sim);
        if candidates.is_empty() {
            self.suggestion_area = None;
            return;
        }
        let start = prefix.rfind(' ').map_or(1, |p| p + 1);
        let labels: Vec<_> = candidates
            .iter()
            .map(|candidate| candidate.get(start..).unwrap_or(candidate))
            .collect();
        let active = self
            .tab
            .as_ref()
            .map(|(_, _, current)| current.rem_euclid(labels.len() as isize) as usize);
        let visible = labels.len().min(SUGGESTION_ROWS);
        let max_scroll = labels.len() - visible;
        let width = labels.iter().map(|s| ui.width(s)).fold(0.0, f32::max) + 4.0;
        let x = (x + ui.width(&prefix[..start])).min(ui.lw - width).max(0.0);
        let height = HEIGHT * visible as f32;
        let area = [x, (y - height - 1.0).max(0.0), width, height];
        self.suggestion_area = Some(area);
        let hovering = ui.hovered(area);
        if hovering && ui.input.scroll != 0.0 {
            self.suggestion_scroll = self
                .suggestion_scroll
                .saturating_add_signed(-3 * ui.input.scroll.signum() as isize)
                .min(max_scroll);
        }
        self.suggestion_scroll = self.suggestion_scroll.min(max_scroll);
        ui.fill(area, [0, 0, 0, 0x80]);
        let clicked = (hovering && ui.input.pressed)
            .then(|| self.suggestion_scroll + ((ui.mouse[1] - area[1]) / HEIGHT) as usize);
        for (row, label) in labels
            .iter()
            .skip(self.suggestion_scroll)
            .take(visible)
            .enumerate()
        {
            let selected = active == Some(self.suggestion_scroll + row);
            let color = if selected { super::YELLOW } else { BUTTON_TEXT };
            ui.text(x + 2.0, area[1] + 2.0 + row as f32 * HEIGHT, label, color);
        }
        if let Some(index) = clicked {
            self.select_completion(sim, index as isize);
        }
    }

    fn apply_edits(&mut self, edits: &[TextEdit], sim: Option<&Sim>) -> bool {
        for edit in edits {
            match edit {
                TextEdit::Text(text) => self.append_input(text),
                TextEdit::Backspace { word } => self.delete(false, *word),
                TextEdit::Delete { word } => self.delete(true, *word),
                TextEdit::Move { forward, word } => {
                    self.cursor = self.move_target(*forward, *word);
                    self.reset_completion();
                }
                TextEdit::Home | TextEdit::End => {
                    self.cursor = if matches!(edit, TextEdit::Home) {
                        0
                    } else {
                        self.input.len()
                    };
                    self.reset_completion();
                }
                TextEdit::Copy => self.copy(),
                TextEdit::Paste => self.paste(),
                TextEdit::Older if self.tab.is_some() => self.complete(sim, true),
                TextEdit::Newer if self.tab.is_some() => self.complete(sim, false),
                TextEdit::Older => self.older(),
                TextEdit::Newer => self.newer(),
                TextEdit::Complete { reverse } => self.complete(sim, *reverse),
                TextEdit::Submit => return true,
            }
        }
        false
    }

    fn older(&mut self) {
        let Some(newest) = self.history.len().checked_sub(1) else {
            return;
        };
        let i = match self.hist {
            Some(0) => return,
            Some(i) => i - 1,
            None => {
                self.draft = Some(std::mem::take(&mut self.input));
                newest
            }
        };
        self.hist = Some(i);
        self.input.clone_from(&self.history[i]);
        self.cursor = self.input.len();
        self.reset_completion();
    }

    fn newer(&mut self) {
        let Some(i) = self.hist else {
            return;
        };
        if i + 1 < self.history.len() {
            self.hist = Some(i + 1);
            self.input.clone_from(&self.history[i + 1]);
            self.cursor = self.input.len();
            self.reset_completion();
        } else {
            self.input = self.draft.take().unwrap_or_default();
            self.reset_navigation();
        }
    }

    fn submit(&mut self) -> Option<String> {
        let input = std::mem::take(&mut self.input);
        let line = input.trim();
        self.reset_navigation();
        if line.is_empty() {
            return None;
        }
        self.history.retain(|previous| previous != line);
        if self.history.len() == SEND_HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.history.push(line.to_owned());
        Some(line.to_owned())
    }
}

fn wrap_starts(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<usize> {
    let mut starts = vec![0];
    let mut word = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if ch == '§' && chars.peek().is_some() {
            chars.next();
            continue;
        }
        let end = index + ch.len_utf8();
        if ch == ' ' {
            word = end;
            continue;
        }
        let start = *starts.last().unwrap();
        if index > start && measure(&text[start..end]) > width {
            if word > start && word < index {
                starts.push(word);
            }
            if measure(&text[*starts.last().unwrap()..end]) > width {
                starts.push(index);
                word = index;
            }
        }
    }
    starts
}

impl GuiState {
    /// `GuiChat`: the input bar; Enter sends, Up/Down browse history, Tab completes.
    pub(super) fn chat(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let c = &mut self.chat;
        let submit = c.apply_edits(&ui.input.text_edits, ctx.sim);
        if !submit {
            // On-screen keyboard input and synthetic GUI frames use the shared fields.
            c.append_input(&ui.input.text);
            if ui.input.backspace {
                c.erase();
            }
            if ui.input.key_up {
                c.older();
            }
            if ui.input.key_down {
                c.newer();
            }
            if ui.input.tab {
                c.complete(ctx.sim, false);
            }
        }
        if submit || ui.input.enter {
            if let Some(line) = c.submit() {
                out.push(Action::Chat(line));
            }
            self.pop();
            return;
        }
        let [x, y, width, h] = Part::ChatInput.bounds(ctx.config, ui.lw, ui.lh);
        let width_px = (width - 18.).max(1.);
        let rows = wrap_starts(&self.chat.input, width_px, |text| ui.width(text)).len();
        self.chat
            .emote_picker(ui, x, y + h - 12., y - (rows - 1) as f32 * 10. - 66.);
        let input = &self.chat.input;
        let text_x = x + 16.;
        let starts = wrap_starts(input, width_px, |text| ui.width(text));
        let extension = (starts.len() - 1) as f32 * 10.0;
        let top = y - extension;
        ui.fill([x + 14., top, width - 14., h + extension], [0, 0, 0, 0x80]);
        for (row, &start) in starts.iter().enumerate() {
            let end = starts.get(row + 1).copied().unwrap_or(input.len());
            ui.text(
                text_x,
                top + 2.0 + row as f32 * 10.0,
                &input[start..end],
                BUTTON_TEXT,
            );
        }
        if (self.gui_tick() / 6).is_multiple_of(2) {
            let cursor = self.chat.cursor;
            let row = starts
                .partition_point(|&start| start <= cursor)
                .saturating_sub(1);
            let caret = text_x + ui.width(&input[starts[row]..cursor]);
            ui.text(caret, top + 2.0 + row as f32 * 10.0, "_", BUTTON_TEXT);
        }
        if !self.chat.picker {
            self.chat.draw_suggestions(ui, ctx.sim, text_x, top);
        }
    }

    /// Chat log above the hotbar: recent lines fade out, all recent lines while typing.
    pub(super) fn draw_chat_log(&mut self, ui: &mut Ui<'_>, open: bool, config: &GameConfig) {
        let [x, top, w, h] = Part::Chat.bounds(config, ui.lw, ui.lh);
        let visible = if open {
            ((ui.lh - 96.0) / 11.0).max((h - 4.0) / 11.0).max(1.0) as usize
        } else {
            10
        };
        let offset = if open {
            let hovering_suggestion = self
                .chat
                .suggestion_area
                .is_some_and(|area| ui.hovered(area));
            self.chat.scroll_log(
                if hovering_suggestion || self.chat.picker {
                    0.0
                } else {
                    ui.input.scroll
                },
                visible,
            )
        } else {
            0
        };
        for (i, (line, at)) in self
            .chat
            .log
            .iter()
            .rev()
            .skip(offset)
            .take(visible)
            .enumerate()
        {
            let age = at.elapsed().as_secs_f32();
            let alpha = if open {
                1.0
            } else {
                let a = ((1.0 - age / CHAT_FADE_SECONDS) * 10.0).clamp(0.0, 1.0);
                a * a
            };
            if alpha <= 0.02 {
                continue;
            }
            let y = top + h - 2.0 - i as f32 * 9.0;
            ui.fill([x, y - 1.0, w, 9.0], [0, 0, 0, (alpha * 127.0) as u8]);
            ui.text(x, y, line, [255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::Screen;

    #[test]
    fn completion_at_the_caret_preserves_following_arguments() {
        let mut chat = ChatState {
            input: "/time se night".into(),
            cursor: "/time se".len(),
            ..Default::default()
        };
        chat.select_completion(None, 0);
        assert_eq!(chat.input, "/time set night");
        assert_eq!(chat.cursor, "/time set".len());
    }

    #[test]
    fn chat_scroll_clamps_to_history_and_reopening_resets_it() {
        let mut gui = GuiState::default();
        for i in 0..30 {
            gui.chat.push(i.to_string());
        }
        gui.push(Screen::Chat);
        assert_eq!(gui.chat.scroll_log(1.0, 20), 1);
        assert_eq!(gui.chat.scroll_log(100.0, 20), 10);
        assert_eq!(gui.chat.scroll_log(-1.0, 20), 9);
        gui.pop();
        gui.push(Screen::Chat);
        assert_eq!(gui.chat.scroll_log(0.0, 20), 0);
    }

    #[test]
    fn chat_accepts_up_to_256_utf16_units() {
        let mut chat = ChatState::default();
        chat.append_input(&"a".repeat(255));
        chat.append_input("éb");
        assert_eq!(chat.input.encode_utf16().count(), 256);
        assert!(chat.input.ends_with('é'));
    }

    #[test]
    fn chat_restores_draft_after_browsing_sent_messages() {
        let mut chat = ChatState {
            history: vec!["old".into(), "new".into()],
            input: "/draft".into(),
            ..Default::default()
        };
        chat.older();
        assert_eq!(chat.input, "new");
        chat.older();
        assert_eq!(chat.input, "old");
        chat.append_input(" edited");
        chat.older();
        assert_eq!(chat.input, "old edited");
        chat.newer();
        assert_eq!(chat.input, "new");
        chat.newer();
        assert_eq!(chat.input, "/draft");
    }

    #[test]
    fn chat_send_history_keeps_the_newest_occurrence_and_at_most_100_entries() {
        let mut chat = ChatState::default();
        for i in 0..101 {
            chat.input = i.to_string();
            chat.submit();
        }
        assert_eq!(chat.history.len(), 100);
        assert_eq!(chat.history[0], "1");
        chat.input = " 1 ".into();
        assert_eq!(chat.submit().as_deref(), Some("1"));
        assert_eq!(chat.history.len(), 100);
        assert_eq!(chat.history[0], "2");
        assert_eq!(chat.history[99], "1");
    }

    #[test]
    fn chat_reopen_starts_at_the_newest_message() {
        let mut gui = GuiState::default();
        gui.chat.history = vec!["old".into(), "new".into()];
        gui.push(Screen::Chat);
        gui.chat.older();
        assert_eq!(gui.chat.input, "new");
        gui.pop();
        gui.chat.input = "/".into();
        gui.push(Screen::Chat);
        gui.chat.older();
        assert_eq!(gui.chat.input, "new");
        gui.chat.newer();
        assert_eq!(gui.chat.input, "/");
    }

    #[test]
    fn chat_applies_queued_keys_in_order_without_collapsing_repeats() {
        let mut chat = ChatState {
            history: vec!["abcd".into(), "newer".into()],
            ..Default::default()
        };
        assert!(chat.apply_edits(
            &[
                TextEdit::Older,
                TextEdit::Older,
                TextEdit::Backspace { word: false },
                TextEdit::Backspace { word: false },
                TextEdit::Text("EF".into()),
                TextEdit::Submit,
                TextEdit::Backspace { word: false },
            ],
            None,
        ));
        assert_eq!(chat.submit().as_deref(), Some("abEF"));
    }

    #[test]
    fn cursor_edits_and_wrapping_preserve_text() {
        let mut chat = ChatState::default();
        chat.append_input("one café three");
        chat.apply_edits(
            &[
                TextEdit::Move {
                    forward: false,
                    word: true,
                },
                TextEdit::Backspace { word: true },
                TextEdit::Text("deux ".into()),
                TextEdit::Delete { word: false },
            ],
            None,
        );
        assert_eq!(chat.input, "one deux hree");
        let starts = wrap_starts(&chat.input, 6.0, |text| text.chars().count() as f32);
        assert_eq!(starts, [0, 4, 9]);
        chat.append_input("\u{200b}\u{e000}é");
        assert_eq!(chat.input, "one deux éhree");
    }
}
