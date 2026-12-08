use std::{
    collections::VecDeque,
    io::{self, Write},
    sync::{LazyLock, Mutex},
};

use super::{Action, GuiState, Ui, WHITE};

static MESSAGES: LazyLock<Mutex<VecDeque<String>>> = LazyLock::new(Mutex::default);
const LOG_LINES: usize = 256;

pub(super) fn push(line: String) {
    if let Ok(mut messages) = MESSAGES.lock() {
        if messages.len() == LOG_LINES {
            messages.pop_front();
        }
        messages.push_back(line);
    }
}

pub(super) fn recent(count: usize) -> Vec<String> {
    MESSAGES
        .lock()
        .map(|messages| {
            messages
                .iter()
                .skip(messages.len().saturating_sub(count))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Default)]
pub(crate) struct ConsoleWriter(Vec<u8>);

impl Write for ConsoleWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = io::stderr().write(bytes)?;
        self.0.extend_from_slice(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stderr().flush()
    }
}

impl Drop for ConsoleWriter {
    fn drop(&mut self) {
        for line in String::from_utf8_lossy(&self.0).lines() {
            let mut clean = String::with_capacity(line.len());
            let mut chars = line.chars().peekable();
            while let Some(ch) = chars.next() {
                if ch == '\u{1b}' && chars.next_if_eq(&'[').is_some() {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                } else {
                    clean.push(ch);
                }
            }
            push(clean);
        }
    }
}

#[derive(Default)]
pub(super) struct ConsoleState {
    input: String,
    scroll: usize,
}

impl GuiState {
    pub(super) fn console(&mut self, ui: &mut Ui<'_>, in_world: bool, actions: &mut Vec<Action>) {
        ui.fill([0.0, 0.0, ui.lw, ui.lh], [0, 0, 0, 207]);
        let rows = ((ui.lh - 38.0) / 10.0).max(1.0) as usize;
        let state = &mut self.console;
        if ui.input.scroll != 0.0 {
            let delta = (ui.input.scroll * 3.0).round() as isize;
            state.scroll = state.scroll.saturating_add_signed(delta).min(LOG_LINES - 1);
        }
        if let Ok(messages) = MESSAGES.lock() {
            state.scroll = state.scroll.min(messages.len().saturating_sub(1));
            for (i, line) in messages
                .iter()
                .rev()
                .skip(state.scroll)
                .take(rows)
                .enumerate()
            {
                let line = ui.ellipsize(line, ui.lw - 12.0);
                ui.text_flat(6.0, ui.lh - 30.0 - i as f32 * 10.0, &line, WHITE);
            }
        }
        if ui.input.backspace {
            state.input.pop();
        }
        state
            .input
            .extend(ui.input.text.chars().filter(|c| !c.is_control()));
        if ui.input.enter && !state.input.trim().is_empty() {
            let command = std::mem::take(&mut state.input);
            push(format!("> {command}"));
            if in_world && command.starts_with('/') {
                actions.push(Action::Chat(command));
            } else {
                push("Enter a game command beginning with / while in a world.".to_string());
            }
            state.scroll = 0;
        }
        ui.fill([0.0, ui.lh - 19.0, ui.lw, 19.0], [24, 24, 24, 255]);
        let text = ui.ellipsize(&format!("> {}_", state.input), ui.lw - 12.0);
        ui.text_flat(6.0, ui.lh - 14.0, &text, WHITE);
    }
}
