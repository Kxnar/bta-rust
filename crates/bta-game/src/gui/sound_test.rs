//! Sound event browser opened from the Debug options page.
use super::{Action, GuiContext, Ui, WHITE};

pub(super) struct SoundTest {
    index: usize,
    show_paths: bool,
    fields: [String; 2],
    focus: Option<usize>,
}

impl Default for SoundTest {
    fn default() -> Self {
        Self {
            index: 0,
            show_paths: true,
            fields: ["1.0".into(), "1.0".into()],
            focus: None,
        }
    }
}

impl SoundTest {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) -> bool {
        let (w, h) = (ui.lw, ui.lh);
        let bottom = h - 28.0;
        if ctx.sim.is_none() {
            ui.dirt_background();
        }
        ui.fill([0.0, 0.0, w, 24.0], [0, 0, 0, 95]);
        ui.fill([0.0, bottom, w, 28.0], [0, 0, 0, 95]);
        let tr = |key| ctx.assets.lang.translate(key);
        ui.centered(w * 0.5, 5.0, tr("gui.sound_test.label.title"), WHITE);
        let count = ctx.assets.sounds.events.len();
        let select = tr("gui.sound_test.label.select_entry");
        ui.text_flat(w - 52.0 - ui.width(select), bottom - 42.0, select, WHITE);
        for (dx, label, dir) in [(48.0, "<", -1), (24.0, ">", 1)] {
            if ui.button([w - dx, bottom - 48.0, 20.0, 20.0], label, count > 0) {
                self.index = (self.index as isize + dir).rem_euclid(count as isize) as usize;
            }
        }
        let selected = ctx.assets.sounds.events.iter().nth(self.index);
        if let Some((name, event)) = selected {
            let subtitle = event.subtitle().unwrap_or("null");
            ui.text(
                5.0,
                54.0,
                &tr("gui.sound_test.label.id").replacen("%s", name, 1),
                WHITE,
            );
            ui.text(
                5.0,
                64.0,
                &tr("gui.sound_test.label.subtitle")
                    .replacen("%s", subtitle, 1)
                    .replacen("%s", tr(subtitle), 1),
                WHITE,
            );
        }
        for (index, (x, label)) in [(w - 64.0, "Vol:"), (w - 152.0, "Pitch:")]
            .into_iter()
            .enumerate()
        {
            let rect = [x, bottom - 72.0, 60.0, 20.0];
            ui.text(x - ui.width(label) - 2.0, rect[1] + 6.0, label, WHITE);
            if ui.clicked(rect) {
                self.focus = Some(index);
                if ui.input.ctrl {
                    self.fields[index] = "1".into();
                }
            }
            ui.text_field(rect, &mut self.fields[index], self.focus == Some(index), 20);
        }
        let play = ui.button(
            [w * 0.5 - 100.0, bottom - 24.0, 200.0, 20.0],
            tr("gui.sound_test.button.play"),
            selected.is_some(),
        );
        if play && let Some((name, _)) = selected {
            // ScreenSoundTest.playEntry uses unit gain and pitch even after a field is edited.
            out.push(Action::PreviewSound(Some(name.clone())));
        }
        if ui.button([w * 0.5 + 104.0, bottom - 24.0, 20.0, 20.0], "X", true) {
            out.push(Action::PreviewSound(None));
        }
        if ui.button([4.0, bottom - 24.0, 20.0, 20.0], "...", true) {
            let dir = ctx
                .assets
                .manifest
                .resources_dir
                .as_ref()
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| crate::config::data_dir().join("resources"));
            out.push(Action::OpenFolder(dir));
        }
        if ui.button([28.0, bottom - 24.0, 20.0, 20.0], "V", true) {
            self.show_paths = !self.show_paths;
        }
        if ui.button(
            [52.0, bottom - 24.0, 40.0, 20.0],
            tr("gui.sound_test.button.reload"),
            true,
        ) {
            self.index = 0;
            out.push(Action::ReloadSound);
        }
        let done = ui.button(
            [w * 0.5 - 100.0, h - 24.0, 200.0, 20.0],
            tr("gui.sound_test.button.done"),
            true,
        );
        if done {
            out.push(Action::PreviewSound(None));
        }
        done
    }
}
