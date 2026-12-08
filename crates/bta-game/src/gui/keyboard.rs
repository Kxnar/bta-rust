//! Pointer- and controller-operated keyboard for client text fields.

use super::{Ui, UiInput, WHITE};

#[derive(Clone, Copy)]
enum Key {
    Char(char),
    Shift,
    Backspace,
    Enter,
}

const ROWS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl;", "zxcvbnm-./"];

pub(super) struct Keyboard {
    area: [f32; 4],
    keys: Vec<([f32; 4], Key)>,
}

impl Keyboard {
    pub(super) fn new(width: f32, height: f32) -> Self {
        let step = ((width - 16.0) / 10.0).clamp(8.0, 22.0);
        let height_key = 15.0;
        let area_width = step * 10.0 + 4.0;
        let area_height = height_key * 5.0 + 4.0;
        let area = [
            (width - area_width) / 2.0,
            (height - area_height - 24.0).max(0.0),
            area_width,
            area_height,
        ];
        let mut keys = vec![];
        for (row, line) in ROWS.into_iter().enumerate() {
            let x = (width - step * line.len() as f32) / 2.0;
            let y = area[1] + 2.0 + row as f32 * height_key;
            for (col, key) in line.chars().enumerate() {
                keys.push((
                    [x + col as f32 * step, y, step - 1.0, height_key - 1.0],
                    Key::Char(key),
                ));
            }
        }
        let y = area[1] + 2.0 + 4.0 * height_key;
        let x = area[0] + 2.0;
        for (start, span, key) in [
            (0.0, 2.0, Key::Shift),
            (2.0, 4.0, Key::Char(' ')),
            (6.0, 2.0, Key::Backspace),
            (8.0, 2.0, Key::Enter),
        ] {
            keys.push((
                [x + start * step, y, span * step - 1.0, height_key - 1.0],
                key,
            ));
        }
        Self { area, keys }
    }

    pub(super) fn input(&self, raw: &UiInput, scale: f32, shift: &mut bool) -> UiInput {
        let mouse = raw.mouse.map(|point| point / scale);
        let mut input = raw.clone();
        let inside = |[x, y, w, h]: [f32; 4]| {
            mouse[0] >= x && mouse[0] < x + w && mouse[1] >= y && mouse[1] < y + h
        };
        if inside(self.area) {
            input.pressed = false;
            if raw.pressed
                && let Some(&(_, key)) = self.keys.iter().find(|(rect, _)| inside(*rect))
            {
                match key {
                    Key::Char(c) => input.text.push(character(c, *shift)),
                    Key::Shift => *shift = !*shift,
                    Key::Backspace => input.backspace = true,
                    Key::Enter => input.enter = true,
                }
            }
        }
        input
    }

    pub(super) fn draw(&self, ui: &mut Ui<'_>, shift: bool) {
        ui.fill(self.area, [0, 0, 0, 225]);
        for &(rect, key) in &self.keys {
            let label = match key {
                Key::Char(' ') => "Space".into(),
                Key::Char(c) => character(c, shift).to_string(),
                Key::Shift if shift => "SHIFT".into(),
                Key::Shift => "Shift".into(),
                Key::Backspace => "Erase".into(),
                Key::Enter => "Enter".into(),
            };
            ui.button(rect, &label, true);
        }
        ui.fill([self.area[0], self.area[1], self.area[2], 1.0], WHITE);
    }
}

fn character(c: char, shift: bool) -> char {
    if !shift {
        return c;
    }
    match c {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        ';' => ':',
        '.' => '>',
        '/' => '?',
        _ => c.to_ascii_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_keys_feed_text_without_clicking_behind_the_keyboard() {
        let keyboard = Keyboard::new(320., 240.);
        let mut shift = false;
        let click = |[x, y, _, _]: [f32; 4]| UiInput {
            pressed: true,
            mouse: [2.0 * (x + 1.), 2.0 * (y + 1.)],
            ..Default::default()
        };
        let rect = |matches_key: fn(Key) -> bool| {
            keyboard
                .keys
                .iter()
                .find_map(|&(rect, key)| matches_key(key).then_some(rect))
                .unwrap()
        };
        let shift_key = rect(|key| matches!(key, Key::Shift));
        keyboard.input(&click(shift_key), 2.0, &mut shift);
        let letter = rect(|key| matches!(key, Key::Char('q')));
        let input = keyboard.input(&click(letter), 2.0, &mut shift);
        assert_eq!(input.text, "Q");
        assert!(!input.pressed);
    }
}
