use bta_assets::FontChoice;
use bta_render::SlotRect;
use bta_world::ItemStack;

use super::widgets::{Ui, WHITE, draw_item_icon};
use super::{GuiContext, Screen};

#[derive(Default)]
pub(crate) struct DebugViewers {
    textures: Browser,
    models: Browser,
    plane: usize,
    font_page: usize,
    face: usize,
    sample: String,
    model_category: usize,
    metadata: u8,
}

#[derive(Default)]
struct Browser {
    filter: String,
    selected: usize,
}

impl Browser {
    fn draw_filter(&mut self, ui: &mut Ui<'_>, left: f32, width: f32) {
        if ui.text_field_hint(
            [left, 33., width, 16.],
            &mut self.filter,
            true,
            96,
            "Filter by name or ID",
            [160, 160, 160, 255],
        ) {
            self.selected = 0;
        }
    }

    fn navigation(&mut self, ui: &mut Ui<'_>, left: f32, width: f32, count: usize) {
        if count == 0 {
            self.selected = 0;
            return;
        }
        self.selected = self.selected.min(count - 1);
        let y = ui.lh - 53.;
        let prev = ui.button([left, y, 30., 20.], "<", self.selected > 0);
        let next = ui.button(
            [left + width - 30., y, 30., 20.],
            ">",
            self.selected + 1 < count,
        );
        if prev
            || ui.input.key_up
            || ui.input.key.as_deref() == Some("ArrowLeft")
            || ui.input.scroll > 0.
        {
            self.selected = self.selected.saturating_sub(1);
        } else if next
            || ui.input.key_down
            || ui.input.key.as_deref() == Some("ArrowRight")
            || ui.input.scroll < 0.
        {
            self.selected = (self.selected + 1).min(count - 1);
        }
        ui.centered(
            left + width / 2.,
            y + 6.,
            &format!("{} / {count}", self.selected + 1),
            WHITE,
        );
    }
}

impl DebugViewers {
    pub(crate) fn next_texture_layer(&mut self) {
        self.textures.selected = self.textures.selected.saturating_add(1);
    }

    pub(super) fn draw(&mut self, screen: Screen, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) -> bool {
        ui.fill([0., 0., ui.lw, ui.lh], [23, 23, 28, 255]);
        let title = match screen {
            Screen::TextureViewer => "Texture Viewer",
            Screen::FontViewer => "Font Tester",
            Screen::ModelViewer => "Model Viewer",
            _ => return false,
        };
        let center = ui.lw / 2.;
        let width = (ui.lw - 20.).min(340.);
        let left = center - width / 2.;
        ui.centered(center, 13., title, WHITE);
        match screen {
            Screen::TextureViewer => self.texture(ui, ctx, left, width),
            Screen::FontViewer => self.font(ui, ctx, left, width),
            Screen::ModelViewer => self.model(ui, ctx, left, width),
            _ => {}
        }
        ui.button([center - 75., ui.lh - 25., 150., 20.], "Done", true)
    }

    fn texture(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, left: f32, width: f32) {
        self.textures.draw_filter(ui, left, width);
        let atlas = &ctx.assets.atlas;
        let query = self.textures.filter.to_ascii_lowercase();
        let matches: Vec<_> = atlas
            .layer_names
            .iter()
            .enumerate()
            .filter(|(id, name)| name.contains(&query) || id.to_string() == query)
            .collect();
        self.textures.navigation(ui, left, width, matches.len());
        let Some(&(id, name)) = matches.get(self.textures.selected) else {
            ui.centered(ui.lw / 2., 75., "No matching textures", WHITE);
            return;
        };
        let id = id as u16;
        let y = 78.;
        let size = (ui.lh - y - 70.).clamp(16., 160.).min(width * 0.48);
        ui.centered(ui.lw / 2., 60., &format!("{id}  {name}"), WHITE);
        let x = left;
        let palette = ["Color", "Biome Tint Mask", "Emissive Mask"];
        if ui.button(
            [left + width - 110., y, 110., 20.],
            palette[self.plane],
            true,
        ) {
            self.plane = (self.plane + 1) % palette.len();
        }
        for row in 0..8 {
            for col in 0..8 {
                let cell = size / 8.;
                let gray = if (row + col) % 2 == 0 { 106 } else { 69 };
                ui.fill(
                    [x + col as f32 * cell, y + row as f32 * cell, cell, cell],
                    [gray, gray, gray, 255],
                );
            }
        }
        if self.plane == 0 {
            ui.list.atlas_icon(ui.px([x, y, size, size]), id);
        } else {
            let data = if self.plane == 1 {
                atlas.layer_cmask(id)
            } else {
                atlas.layer_emiss(id)
            };
            let cell = size / 16.;
            for (i, &gray) in data.iter().enumerate() {
                ui.fill(
                    [
                        x + (i % 16) as f32 * cell,
                        y + (i / 16) as f32 * cell,
                        cell,
                        cell,
                    ],
                    [gray, gray, gray, 255],
                );
            }
        }
        let grid_x = left + size + 8.;
        let cols = (((left + width - grid_x) / 19.) as usize).max(1);
        let rows = (((ui.lh - y - 94.) / 19.) as usize).max(1);
        let capacity = cols * rows;
        let start = self.textures.selected / capacity * capacity;
        for (index, &(id, label)) in matches.iter().enumerate().skip(start).take(capacity) {
            let i = index - start;
            let r = [
                grid_x + (i % cols) as f32 * 19.,
                y + 23. + (i / cols) as f32 * 19.,
                17.,
                17.,
            ];
            let hovered = ui.hovered(r);
            if index == self.textures.selected || hovered {
                ui.fill(r, [115, 115, 126, 255]);
            }
            ui.list.atlas_icon(ui.px(r), id as u16);
            if hovered {
                ui.text(grid_x, ui.lh - 65., &format!("{id}  {label}"), WHITE);
                if ui.input.pressed {
                    self.textures.selected = index;
                }
            }
        }
    }

    fn font(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, left: f32, width: f32) {
        let pages = ctx.assets.font_texture_pages();
        let count = pages.len();
        let center = ui.lw / 2.;
        if count > 0 {
            self.font_page = self.font_page.min(count - 1);
            let previous = ui.button([left, 32., 38., 20.], "<", self.font_page > 0);
            let next = ui.button(
                [left + width - 38., 32., 38., 20.],
                ">",
                self.font_page + 1 < count,
            );
            if previous || ui.input.key_up || ui.input.scroll > 0. {
                self.font_page = self.font_page.saturating_sub(1);
            } else if next
                || ui.input.key_down
                || ui.input.key.as_deref() == Some("ArrowRight")
                || ui.input.scroll < 0.
            {
                self.font_page = (self.font_page + 1).min(count - 1);
            }
            ui.centered(
                center,
                37.,
                &format!("Texture Page {} / {count}", self.font_page + 1),
                WHITE,
            );
            let size = (ui.lh - 148.).clamp(24., 256.).min(width);
            let preview = [center - size / 2., 57., size, size];
            ui.fill(preview, [10, 10, 10, 255]);
            ui.list.font_page(
                ui.px(preview),
                self.font_page as u8,
                [0., 0., 1., 1.],
                WHITE,
            );
        }
        let labels = ["Default", "Monospace", "Unicode"];
        let y = ui.lh - 78.;
        if ui.button([left, y, 84., 18.], labels[self.face], true) {
            self.face = (self.face + 1) % labels.len();
        }
        ui.text_field_hint(
            [left + 89., y + 1., width - 89., 16.],
            &mut self.sample,
            true,
            64,
            "Type a sample",
            [160, 160, 160, 255],
        );
        let face = [
            FontChoice::Default,
            FontChoice::Monospace,
            FontChoice::Unicode,
        ][self.face];
        let sample = if self.sample.is_empty() {
            "BTA — AaBbCc 0123 Ω 日"
        } else {
            &self.sample
        };
        let mut x = left;
        for ch in sample.chars() {
            if let Some(g) = ctx.assets.font_glyph(face, ch) {
                if x + g.width_px * 2. > left + width {
                    break;
                }
                if g.width_px > 0. {
                    ui.list.font_page(
                        ui.px([x, y + 24., g.width_px * 2., g.height_px * 2.]),
                        g.page,
                        [g.u0, g.v0, g.u1, g.v1],
                        WHITE,
                    );
                }
                x += g.advance_px * 2.;
            }
        }
    }

    fn model(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, left: f32, width: f32) {
        let categories = ["Blocks", "Items", "Player"];
        if ui.button([left, 56., 80., 20.], categories[self.model_category], true) {
            self.model_category = (self.model_category + 1) % categories.len();
            self.models.selected = 0;
        }
        let center = ui.lw / 2.;
        let size = (ui.lh - 168.).clamp(24., 170.).min(width);
        if self.model_category == 2 {
            let mouse = [
                (ui.mouse[0] - center).clamp(-90., 90.),
                (ui.mouse[1] - 125.).clamp(-70., 70.),
            ];
            ui.list.player_preview(
                center * ui.s,
                (91. + size) * ui.s,
                size * 0.64 * ui.s,
                mouse[0],
                mouse[1],
            );
            return;
        }
        self.models.draw_filter(ui, left, width);
        if ui.button(
            [left + width - 80., 56., 80., 20.],
            &format!("Data {}", self.metadata),
            true,
        ) {
            self.metadata = (self.metadata + 1) & 15;
        }
        let query = self.models.filter.to_ascii_lowercase();
        let matches = |id: u16, name: &str| name.contains(&query) || id.to_string() == query;
        let assets = ctx.assets;
        let mut entries: Vec<_> = if self.model_category == 0 {
            assets
                .registry
                .blocks
                .iter()
                .filter(|b| b.id > 0 && matches(b.id, &b.namespace_id))
                .map(|b| (b.id, b.namespace_id.as_str()))
                .collect()
        } else {
            assets
                .registry
                .items
                .iter()
                .filter(|b| b.id > 0 && matches(b.id, &b.namespace_id))
                .map(|b| (b.id, b.namespace_id.as_str()))
                .collect()
        };
        entries.sort_unstable();
        self.models.navigation(ui, left, width, entries.len());
        let Some(&(id, name)) = entries.get(self.models.selected) else {
            ui.centered(center, 95., "No matching models", WHITE);
            return;
        };
        ui.centered(center, 83., &format!("{id}  {name}"), WHITE);
        let x = center - size / 2.;
        let y = 97.;
        if self.model_category == 0 {
            let visual = assets.visuals.get(usize::from(id), self.metadata);
            let slot = SlotRect {
                x: x * ui.s,
                y: y * ui.s,
                size: size * ui.s,
            };
            if !ui
                .list
                .iso_block_model_for(assets, id, self.metadata, visual, WHITE, WHITE, slot)
            {
                let layer = visual
                    .side_layers
                    .into_iter()
                    .find(|&layer| layer != 0)
                    .unwrap_or(0);
                ui.list.atlas_icon(ui.px([x, y, size, size]), layer);
            }
        } else {
            draw_item_icon(
                ui,
                ctx,
                ItemStack {
                    id,
                    count: 1,
                    meta: i16::from(self.metadata),
                },
                x,
                y,
                size,
            );
        }
    }
}
