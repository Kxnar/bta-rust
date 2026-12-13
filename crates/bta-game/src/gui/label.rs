//! ScreenLabelEditor edits the original inventory slot, including on Escape.
use super::{
    Action, GuiContext, GuiState, Screen, TextEdit, Ui, UiInput, WHITE, world_text::WorldText,
};

#[derive(Default)]
pub(super) struct LabelEditor {
    field: WorldText,
    color: u8,
    opened: u64,
}

impl GuiState {
    pub(crate) fn open_label(&mut self, slot: usize, color: u8) {
        self.item_slot = slot;
        self.label = LabelEditor {
            color,
            opened: self.gui_tick(),
            ..Default::default()
        };
        self.push(Screen::LabelEditor);
    }

    fn edit_label(&mut self, input: &UiInput) -> bool {
        for edit in &input.text_edits {
            if matches!(edit, TextEdit::Submit) {
                return true;
            }
            self.label.field.edit(edit, 16, &mut self.chat);
        }
        if input.text_edits.is_empty() {
            self.label.field.insert(&input.text, 16);
            if input.backspace {
                self.label.field.erase(false, false);
            }
        }
        input.enter
    }

    pub(crate) fn finish_label_input(&mut self, input: &UiInput) -> String {
        self.edit_label(input);
        std::mem::take(&mut self.label.field.value)
    }

    pub(super) fn label_editor(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let submit = self.edit_label(ui.input);
        let center = (ui.lw / 2.).floor();
        ui.world_scrim();
        ui.sheet("label_scroll", [0., 0., 113., 34.], center - 56., 89.);
        let lang = &ctx.assets.lang;
        ui.centered(
            center,
            40.,
            lang.translate("gui.edit_label.label.title"),
            WHITE,
        );
        let code = "0123456789abcdefklmnopr+-"
            .chars()
            .nth(self.label.color as usize)
            .unwrap_or('0');
        let text = &self.label.field.value;
        ui.centered(center, 100., &format!("§{code}> {text} <"), WHITE);
        if !text.is_empty() && ((self.gui_tick() - self.label.opened) / 6).is_multiple_of(2) {
            // The pinned screen uses the full screen width for this cursor.
            let x = (ui.lw - ui.width(text) / 2.).ceil()
                + ui.width(self.label.field.before_cursor()).ceil();
            ui.text(x, 101., "_", WHITE);
        }
        if ui.button(
            [center - 100., (ui.lh / 4.).floor() + 120., 200., 20.],
            lang.translate("gui.edit_label.button.done"),
            true,
        ) || submit
        {
            out.push(Action::FinishLabel(std::mem::take(
                &mut self.label.field.value,
            )));
            self.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn label_edits_at_caret_and_caps_before_submission() {
        let mut gui = GuiState::default();
        gui.open_label(5, 3);
        let input = UiInput {
            text_edits: vec![
                TextEdit::Text("abcdefghijklmn".into()),
                TextEdit::Home,
                TextEdit::Text("XYZ".into()),
                TextEdit::Submit,
            ],
            ..Default::default()
        };
        assert_eq!(gui.finish_label_input(&input), "XYabcdefghijklmn");
        assert_eq!(gui.item_slot, 5);
    }
}
