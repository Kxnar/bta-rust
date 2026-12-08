use super::{Action, GuiContext, GuiState, Ui, WHITE};

#[derive(Clone, Debug, Default)]
pub(crate) struct PadSnapshot {
    pub(crate) guid: String,
    pub(crate) name: String,
    pub(crate) axes: [f32; 6],
    pub(crate) buttons: [bool; 15],
}

fn next_controller<'a>(controllers: &'a [PadSnapshot], selected: &str) -> Option<&'a PadSnapshot> {
    match controllers.iter().position(|pad| pad.guid == selected) {
        Some(i) => controllers.get(i + 1),
        None => controllers.first(),
    }
}

impl GuiState {
    pub(super) fn controller_setup(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &mut GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        if ctx.sim.is_some() {
            ui.world_scrim();
        } else {
            ui.dirt_background();
        }
        let x = (ui.lw / 2.0).floor();
        let selected = &ctx.config.selected_controller;
        let pad = ctx
            .controllers
            .iter()
            .find(|device| &device.guid == selected);
        let label = pad.map_or_else(
            || {
                ctx.assets
                    .lang
                    .get("gui.controller_setup.label.no_controller_selected")
                    .unwrap_or("No controller selected!")
            },
            |dev| dev.name.trim_start_matches("SDL GameController "),
        );
        if ui.button([x - 100.0, 16.0, 200.0, 20.0], label, true) {
            ctx.config.selected_controller = next_controller(ctx.controllers, selected)
                .map_or_else(String::new, |dev| dev.guid.clone());
            out.push(Action::ConfigChanged { rebuild: false });
        }
        if let Some(pad) = pad {
            let [left, top] = [x - 116.0, (ui.lh / 2.0).floor() - 82.0];
            ui.sheet("controller_layout", [0.0, 0.0, 232.0, 164.0], left, top);
            let device = ui.ellipsize(label, 220.0);
            ui.centered(x, top + 30.0, &device, WHITE);
            for (i, [cx, cy]) in [[66.0, 84.0], [141.0, 114.0]].into_iter().enumerate() {
                let x = left + cx + pad.axes[i * 2] * 8.0;
                let y = top + cy + pad.axes[i * 2 + 1] * 8.0;
                ui.fill([x - 2.0, y - 2.0, 4.0, 4.0], WHITE);
            }
            let buttons = [
                "A", "B", "X", "Y", "Back", "Guide", "Start", "L3", "R3", "LB", "RB", "Up", "Down",
                "Left", "Right",
            ];
            let mut pressed: Vec<_> = buttons
                .into_iter()
                .zip(pad.buttons)
                .filter_map(|(label, pressed)| pressed.then_some(label))
                .collect();
            if pad.axes[4] > 0.5 {
                pressed.push("LT");
            }
            if pad.axes[5] > 0.5 {
                pressed.push("RT");
            }
            ui.centered(x, top + 148.0, &pressed.join(" "), WHITE);
        }
        let back = ctx
            .assets
            .lang
            .get("gui.controller_setup.button.back")
            .unwrap_or("Back");
        if ui.button([x - 100.0, ui.lh - 40.0, 200.0, 20.0], back, true) {
            self.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_setup_cycles_and_clears_selection() {
        let devices = ["left", "right"].map(|guid| PadSnapshot {
            guid: guid.into(),
            ..Default::default()
        });
        assert_eq!(next_controller(&devices, "").unwrap().guid, "left");
        assert_eq!(next_controller(&devices, "left").unwrap().guid, "right");
        assert!(next_controller(&devices, "right").is_none());
        assert!(next_controller(&[], "removed").is_none());
    }
}
