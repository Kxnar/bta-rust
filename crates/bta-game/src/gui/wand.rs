//! ScreenMobPicker and ScreenWandMobPicker share the PopupBuilder label and searchable ListComponent.
use super::{
    Action, BUTTON_HOVER, BUTTON_TEXT, GRAY, GuiContext, GuiState, Ui, WHITE, world_text::WorldText,
};
use bta_render::UiSprite;

// Sorted nonabstract Mob entries from the 8.0.1 EntityDispatcher. All are in
// minecraft and none have capitals, so Java displays the value verbatim.
const MOBS: [&str; 21] = [
    "butterfly",
    "chicken",
    "cow",
    "creeper",
    "deer",
    "firefly_cluster",
    "ghast",
    "giant",
    "human",
    "pig",
    "scorpion",
    "sheep",
    "skeleton",
    "slime",
    "snowman",
    "spider",
    "squid",
    "wolf",
    "zombie",
    "zombie_armored",
    "zombie_pigman",
];
const VIEW: f32 = 140. - 25. - 2.;
const DIRT: [u8; 4] = [64, 64, 64, 255];

#[derive(Default, Debug)]
pub(crate) struct WandPicker {
    pub(crate) spawner: Option<bta_world::BlockPos>,
    search: WorldText,
    focused: bool,
    scroll: f32,
    drag: Option<(f32, f32)>,
}

fn matches(query: &str, spawner: bool) -> impl Iterator<Item = &'static str> {
    let query = query.to_lowercase();
    MOBS.into_iter()
        .filter(move |name| (!spawner || *name != "firefly_cluster") && name.contains(&query))
}

struct List {
    x: f32,
    y: f32,
    content: f32,
}

impl List {
    fn new(width: f32, height: f32, count: usize) -> Self {
        // Popup height = 8 + label 12 + gap 4 + list 140 + 8.
        Self {
            x: (width / 2.).floor() - 75. + 8.,
            y: (height / 2.).floor() - 86. + 24.,
            content: 20. * count as f32,
        }
    }

    fn outside(&self, [mx, my]: [f32; 2]) -> bool {
        mx < self.x - 8. || mx > self.x + 142. || my < self.y - 24. || my > self.y + 148.
    }

    fn thumb(&self, scroll: f32) -> Option<[f32; 4]> {
        // Java tests the whole component height, including its search bar.
        if self.content <= 138. {
            return None;
        }
        let h = (VIEW / self.content * VIEW).floor();
        Some([
            self.x + 127.,
            self.y + 26. + (scroll * (VIEW - h)).floor(),
            6.,
            h,
        ])
    }

    fn row(&self, i: usize, scroll: f32) -> [f32; 4] {
        let pixels = (scroll * (self.content - VIEW)).trunc();
        [
            self.x + 1.,
            self.y + 26. + 20. * i as f32 - pixels,
            if self.content > 138. { 126. } else { 132. },
            20.,
        ]
    }
}

impl GuiState {
    pub(super) fn wand_picker_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        actions: &mut Vec<Action>,
    ) {
        let tick = self.gui_tick();
        let picker = &mut self.wand;
        let mouse = ui.mouse.map(f32::floor);
        let click =
            !ui.consumed && (ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed);
        let old_count = matches(&picker.search.value, picker.spawner.is_some()).count();
        let mut list = List::new(ui.lw, ui.lh, old_count);
        let (x, y) = (list.x, list.y);
        let search = [x, y, 134., 20.];
        let over = ui.hovered([x, y, 134., 140.]);
        if click {
            ui.consumed = true;
            if list.outside(mouse) {
                self.pop();
                return;
            }
            let focus = ui.hovered(search);
            if focus && !picker.focused {
                picker.search.focus(tick);
            }
            picker.focused = focus;
            if focus && ui.input.right_pressed {
                picker.search.set(String::new());
            }
        }
        if picker.focused {
            for edit in &ui.input.text_edits {
                picker.search.edit(edit, 1000, &mut self.chat);
            }
        }
        let rows: Vec<_> = matches(&picker.search.value, picker.spawner.is_some()).collect();
        if rows.len() != old_count {
            picker.scroll = 0.;
            list.content = 20. * rows.len() as f32;
        }

        ui.fill([0., 0., ui.lw, ui.lh], [16, 16, 16, 192]);
        ui.fill([x - 9., y - 25., 152., 174.], GRAY);
        ui.dirt([x - 8., y - 24., 150., 172.], DIRT);
        ui.fill([x, y + 25., 134., 115.], GRAY);
        let top = y + 26.;
        let bottom = top + VIEW;
        ui.fill([x + 1., top, 132., VIEW], [0, 0, 0, 255]);
        if ui.input.released || !ui.input.down {
            picker.drag = None;
        }
        if list.thumb(picker.scroll).is_some() && over {
            picker.scroll = (picker.scroll - ui.input.scroll / 12.).clamp(0., 1.);
        }
        if let Some(thumb @ [tx, ty, _, th]) = list.thumb(picker.scroll) {
            if click && ui.input.pressed && ui.hovered(thumb) {
                picker.drag = Some((mouse[1], picker.scroll));
            }
            ui.fill(thumb, [128, 128, 128, 255]);
            ui.fill([tx, ty, 5., th - 1.], [192, 192, 192, 255]);
            if let Some((start, previous)) = picker.drag {
                let screens = (mouse[1] - start) / th;
                picker.scroll = (previous + VIEW * screens / (list.content - VIEW)).clamp(0., 1.);
            }
        }
        for (i, name) in rows.into_iter().enumerate() {
            let row = list.row(i, picker.scroll);
            // ListComponent.onClick checks the full list (including search),
            // even when the rendered button is cut off by the scissor.
            let hover = over && ui.hovered(row);
            if hover && click {
                ui.clicks += 1;
                let key = format!("minecraft:{name}");
                actions.push(if let Some(pos) = picker.spawner {
                    Action::SetSpawnerMob(pos, key)
                } else {
                    Action::SetWandMob(key)
                });
                self.pop();
                return;
            }
            if row[1] < bottom && row[1] + 20. > top {
                draw_row(ui, row, name, hover, bottom);
            }
        }
        // Restore the popup above and below the list, masking clipped text
        // while keeping the 32px dirt tiles aligned with the popup origin.
        ui.dirt([x - 8., y - 24., 150., 49.], DIRT);
        ui.fill([x, y + 25., 134., 1.], GRAY);
        ui.fill([x, bottom, 134., 1.], GRAY);
        for dx in (0..150).step_by(32) {
            let width = (150 - dx).min(32) as f32;
            ui.sprite_uv(
                UiSprite::DirtBackground,
                [x - 8. + dx as f32, bottom + 1., width, 8.],
                [0., 4. / 32., width / 32., 12. / 32.],
                DIRT,
            );
        }
        let lang = &ctx.assets.lang;
        ui.centered(
            x + 67.,
            y - 16.,
            lang.translate("gui.pick_monster.label.title"),
            WHITE,
        );
        picker.search.draw(
            ui,
            search,
            lang.translate("gui.inventory.creative.label.search"),
            picker.focused,
            tick,
        );
    }
}

fn draw_row(ui: &mut Ui<'_>, row: [f32; 4], name: &str, hover: bool, bottom: f32) {
    let [x, y, w, _] = row;
    let sprite = if hover {
        ui.cursor_icon = winit::window::CursorIcon::Pointer;
        UiSprite::ButtonHighlighted
    } else {
        UiSprite::Button
    };
    // The 200x20 button's centre tile is wider than every row. Crop its
    // right side, then draw the two-pixel right border from the source.
    let h = (bottom - y).min(20.);
    ui.sprite_uv(
        sprite,
        [x, y, w - 2., h],
        [0., 0., (w - 2.) / 200., h / 20.],
        WHITE,
    );
    ui.sprite_uv(
        sprite,
        [x + w - 2., y, 2., h],
        [198. / 200., 0., 1., h / 20.],
        WHITE,
    );
    if h > 6. {
        ui.centered(
            x + w / 2.,
            y + 6.,
            name,
            if hover { BUTTON_HOVER } else { BUTTON_TEXT },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wand_popup_names_search_and_clipping() {
        // BLOCK-51: ScreenMobPicker alone excludes firefly clusters.
        assert_eq!(matches("", true).count(), 20);
        assert_eq!(matches("fly", true).collect::<Vec<_>>(), ["butterfly"]);
        {
            assert_eq!(matches("", false).count(), 21);
            assert!(MOBS.windows(2).all(|pair| pair[0] < pair[1]));
            assert_eq!(
                matches("ZoMb", false).collect::<Vec<_>>(),
                ["zombie", "zombie_armored", "zombie_pigman"]
            );
            assert_eq!(
                matches("fly", false).collect::<Vec<_>>(),
                ["butterfly", "firefly_cluster"]
            );
            assert_eq!(matches("firefly cluster", false).count(), 0);
        }
        {
            let list = List::new(427., 240., 21);
            assert!(!list.outside([138., 34.]));
            assert!(!list.outside([288., 206.]));
            assert!(list.outside([289., 206.]));
            assert_eq!(list.row(0, 0.), [147., 84., 126., 20.]);
            assert_eq!(list.row(20, 1.), [147., 177., 126., 20.]);
            assert_eq!(list.thumb(0.), Some([273., 84., 6., 30.]));
            assert_eq!(list.thumb(1.), Some([273., 167., 6., 30.]));
        }
        {
            let list = List::new(427., 240., 6);
            assert_eq!(list.thumb(0.), None);
            assert_eq!(list.row(5, 0.), [147., 184., 132., 20.]);
            assert!(List::new(427., 240., 7).thumb(0.).is_some());
        }
    }
}
