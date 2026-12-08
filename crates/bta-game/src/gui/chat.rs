//! `GuiChat`: the chat input bar with history and Tab completion, and the fading
//! chat log above the hotbar.

use super::hud_layout::Part;
use crate::config::GameConfig;

use super::{Action, BUTTON_TEXT, GuiContext, GuiState, Ui};
use std::time::Instant;

/// Chat lines kept in the log.
pub(crate) const CHAT_HISTORY: usize = 100;
/// Seconds a chat line stays on the HUD (`GuiIngame`: 200 ticks).
pub(crate) const CHAT_FADE_SECONDS: f32 = 10.0;

#[derive(Clone, Debug, Default)]
pub(crate) struct ChatState {
    pub(crate) log: Vec<(String, Instant)>,
    pub(crate) input: String,
    pub(crate) history: Vec<String>,
    hist: Option<usize>,
    tab: Option<(String, usize)>,
}

impl ChatState {
    pub(crate) fn push(&mut self, line: impl Into<String>) {
        self.log.push((line.into(), Instant::now()));
        if self.log.len() > CHAT_HISTORY {
            self.log.remove(0);
        }
    }
}

impl GuiState {
    /// `GuiChat`: the input bar; Enter sends, Up/Down browse history, Tab completes.
    pub(super) fn chat(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let c = &mut self.chat;
        let typed: String = ui
            .input
            .text
            .chars()
            .filter(|ch| !ch.is_control())
            .collect();
        if !typed.is_empty() {
            c.tab = None;
            for ch in typed.chars() {
                if c.input.chars().count() < 100 {
                    c.input.push(ch);
                }
            }
        }
        if ui.input.backspace {
            c.input.pop();
            c.tab = None;
        }
        if ui.input.key_up && !c.history.is_empty() {
            let i = c.hist.map_or(c.history.len() - 1, |i| i.saturating_sub(1));
            c.hist = Some(i);
            c.input = c.history[i].clone();
        }
        if ui.input.key_down
            && let Some(i) = c.hist
        {
            if i + 1 < c.history.len() {
                c.hist = Some(i + 1);
                c.input = c.history[i + 1].clone();
            } else {
                c.hist = None;
                c.input.clear();
            }
        }
        if ui.input.tab {
            let (base, n) = c.tab.clone().unwrap_or((c.input.clone(), 0));
            if let Some(done) = crate::chat::complete(&base, n, ctx.sim) {
                c.input = done;
                c.tab = Some((base, n + 1));
            }
        }
        if ui.input.enter {
            let line = c.input.trim().to_string();
            if !line.is_empty() {
                if c.history.last() != Some(&line) {
                    c.history.push(line.clone());
                }
                out.push(Action::Chat(line));
            }
            c.input.clear();
            c.hist = None;
            c.tab = None;
            self.pop();
            return;
        }
        let [x, y, width, h] = Part::ChatInput.bounds(ctx.config, ui.lw, ui.lh);
        ui.fill([x, y, width, h], [0, 0, 0, 0x80]);
        let caret = if (self.gui_tick() / 6).is_multiple_of(2) {
            "_"
        } else {
            ""
        };
        let text = format!("> {}{caret}", self.chat.input);
        let shown = {
            let mut t: Vec<char> = text.chars().collect();
            while t.len() > 2 && ui.width(&t.iter().collect::<String>()) > width - 8.0 {
                t.remove(2);
            }
            t.into_iter().collect::<String>()
        };
        ui.text(x + 2.0, y + 2.0, &shown, BUTTON_TEXT);
    }

    /// Chat log above the hotbar: recent lines fade out, all recent lines while typing.
    pub(super) fn draw_chat_log(&self, ui: &mut Ui<'_>, open: bool, config: &GameConfig) {
        let [x, top, w, h] = Part::Chat.bounds(config, ui.lw, ui.lh);
        let max = if open { 20 } else { 10 };
        for (i, (line, at)) in self.chat.log.iter().rev().take(max).enumerate() {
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
