//! `ScreenGuidebook`: the recipe book with its section ribbons, the front cover and
//! "Recipes for X" / "Uses of X" lookups.

use super::recipes::{Category, Choice, RecipeBook};
use super::{
    CONTAINER_TEXT, GRAY, GuiContext, GuiState, Screen, Ui, WHITE, draw_item_icon, draw_stack,
    stack_name,
};
use bta_world::ItemStack;

/// A guidebook lookup: label and recipe indexes.
pub(crate) type GuideFilter = (String, Vec<usize>);
/// Where the guidebook was (for Back).
type GuidePlace = (Category, usize, Option<GuideFilter>);

#[derive(Clone, Debug)]
pub(crate) struct GuideState {
    /// Showing the closed front cover (`GuidebookPageCover`).
    pub(crate) cover: bool,
    pub(crate) category: Category,
    pub(crate) spread: usize,
    /// "Recipes for X" / "Uses of X" lookups.
    pub(crate) filter: Option<GuideFilter>,
    history: Vec<GuidePlace>,
    /// Hovered ribbon label (its tooltip is drawn last).
    tip: Option<String>,
    /// `ScreenGuidebook.lastPage`: the left page when the frame began.
    last_left: LeftPage,
    /// `ScreenGuidebook.canPlaySound`, re-armed every game tick.
    pub(super) can_play_sound: bool,
    /// The pitch of a `random.page` cue waiting for the audio engine.
    pub(super) page_sound: Option<f32>,
}

/// Identity of the left page of the open spread (`GuidebookPageManager.getLeftPage`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct LeftPage {
    cover: bool,
    category: Option<Category>,
    spread: usize,
    filter: Option<u64>,
}

impl GuideState {
    fn left_page(&self) -> LeftPage {
        use std::hash::{Hash, Hasher};
        LeftPage {
            cover: self.cover,
            category: Some(self.category),
            spread: self.spread,
            filter: self.filter.as_ref().map(|(label, list)| {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                label.hash(&mut hasher);
                list.hash(&mut hasher);
                hasher.finish()
            }),
        }
    }

    /// `ScreenGuidebook.playPageSound` (AUDIO-29): `random.page` at volume 0.8 and
    /// pitch `0.9 + (r - r) * 0.1` from a fresh `Random`, once per tick and only
    /// when the left page differs from the one the frame started with.
    fn play_page_sound(&mut self) {
        if !self.can_play_sound || self.last_left == self.left_page() {
            return;
        }
        self.can_play_sound = false;
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        let mut random = bta_core::rng::JavaRandom::new(seed);
        self.page_sound = Some(0.9 + (random.next_float() - random.next_float()) * 0.1);
    }
}

impl Default for GuideState {
    fn default() -> Self {
        Self {
            cover: true,
            category: Category::Crafting,
            spread: 0,
            filter: None,
            history: vec![],
            tip: None,
            last_left: LeftPage::default(),
            can_play_sound: true,
            page_sound: None,
        }
    }
}

const PAGE_W: f32 = 158.0;

/// `ScreenGuidebook` sections: `(label, icon, ribbon color, outline color)`.
pub(crate) const GUIDE_TABS: [(&str, &str, u32, u32); 8] = [
    (
        "Cover",
        "minecraft:block/motion_sensor_active",
        10759465,
        12753692,
    ),
    ("Index", "minecraft:item/tool_compass", 38143, 12753692),
    ("Search", "minecraft:block/glass", 8421504, 16777215),
    ("Crafting", "minecraft:block/workbench", 11035445, 10823970),
    (
        "Furnace",
        "minecraft:block/furnace_stone_active",
        6316128,
        4210752,
    ),
    (
        "Blast Furnace",
        "minecraft:block/furnace_blast_active",
        10526880,
        8421504,
    ),
    (
        "Trommel",
        "minecraft:block/trommel_active",
        2105376,
        4210752,
    ),
    ("Mobs", "minecraft:item/bone", 6723115, 12753692),
];
const PAGE_H: f32 = 220.0;

fn per_page(c: Category) -> usize {
    match c {
        Category::Crafting => 3,
        Category::Furnace | Category::Blast => 8,
        Category::Trommel => 1,
    }
}

fn ns_item(ctx: &GuiContext<'_>, ns: &str) -> Option<u16> {
    let reg = &ctx.assets.registry;
    reg.items
        .iter()
        .find(|i| i.namespace_id == ns)
        .map(|i| i.id)
        .or_else(|| {
            reg.blocks
                .iter()
                .find(|b| b.namespace_id == ns)
                .map(|b| bta_world::inventory::block_item(reg, b.id))
        })
}

impl GuiState {
    fn guide_entries(&self, book: &RecipeBook) -> Vec<usize> {
        match &self.guide.filter {
            Some((_, v)) => v
                .iter()
                .copied()
                .filter(|&i| i < book.entries.len())
                .collect(),
            None => book.category(self.guide.category).to_vec(),
        }
    }

    fn guide_jump(&mut self, book: &RecipeBook, label: String, list: Vec<usize>) {
        if list.is_empty() {
            return;
        }
        self.guide.history.push((
            self.guide.category,
            self.guide.spread,
            self.guide.filter.take(),
        ));
        if let Some(c) = list.first().map(|&i| book.entries[i].category)
            && list.iter().all(|&i| book.entries[i].category == c)
        {
            self.guide.category = c;
        }
        self.guide.filter = Some((label, list));
        self.guide.spread = 0;
    }

    /// Open the guidebook on its front cover (first open, `R` with no slot).
    pub(crate) fn open_guidebook_cover(&mut self) {
        self.guide.cover = true;
        self.push(Screen::Guidebook);
    }

    /// Jump to ribbon `i` (`GUIDE_TABS`).
    fn guide_select(&mut self, i: usize) {
        self.guide.cover = i == 0 || i == 7;
        self.guide.filter = None;
        self.guide.spread = 0;
        self.guide.history.clear();
        self.guide.category = match i {
            4 => Category::Furnace,
            5 => Category::Blast,
            6 => Category::Trommel,
            _ => Category::Crafting,
        };
    }

    /// `ScreenGuidebook$Tab`: eight `36x24` ribbons at `bookX - 36, bookY + 7 + 26 i`
    /// (the selected one sticks out 16 px further), tinted with the bytecode color
    /// pairs, each with its section icon. Returns a clicked ribbon.
    fn guide_ribbons(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        book_x: f32,
        book_y: f32,
        selected: usize,
    ) -> Option<usize> {
        let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255];
        let mut clicked = None;
        let mut tip = None;
        for (i, (label, icon, fill, line)) in GUIDE_TABS.iter().enumerate() {
            let y = book_y + 7.0 + 26.0 * i as f32;
            let x = book_x - 36.0 + if i == selected { 0.0 } else { 16.0 };
            let fill_r = [x, y, 98.0, 24.0];
            if super::sheets::atlas().is_some() {
                ui.sheet_tinted("guidebook", [158.0, 0.0, 98.0, 24.0], fill_r, rgb(*fill));
                ui.sheet_tinted("guidebook", [158.0, 24.0, 98.0, 24.0], fill_r, rgb(*line));
            } else {
                ui.fill([x, y, 36.0, 24.0], rgb(*fill));
            }
            if let Some(id) = ns_item(ctx, icon) {
                draw_item_icon(ui, ctx, ItemStack::new(id, 1), x + 15.0, y + 4.0, 16.0);
            }
            let hit = [x, y, book_x - x, 24.0];
            if ui.hovered(hit) {
                tip = Some(label.to_string());
                if ui.input.pressed && !ui.consumed {
                    // Tabs are not `GuiButton`s: the click makes the page cue, not
                    // the button click (AUDIO-29).
                    ui.consumed = true;
                    clicked = Some(i);
                }
            }
        }
        if let Some(t) = tip {
            self.guide.tip = Some(t);
        }
        clicked
    }

    /// `GuidebookPageCover`: the closed red and gold book with the version.
    fn guidebook_cover(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let bx = ((lw - PAGE_W) / 2.0).floor();
        let by = ((lh - PAGE_H) / 2.0).floor().max(0.0);
        if let Some(i) = self.guide_ribbons(ui, ctx, bx, by, 0) {
            self.guide_select(i);
            self.guide.play_page_sound();
        }
        let r = [bx, by, PAGE_W, PAGE_H];
        if !ui.sheet("guide_cover", [0.0, 0.0, PAGE_W, PAGE_H], bx, by) {
            ui.fill(r, [0xA4, 0x10, 0x04, 255]);
            ui.centered(
                bx + PAGE_W / 2.0,
                by + 60.0,
                "BTA! GUIDEBOOK",
                [0xF0, 0xC8, 0x20, 255],
            );
        }
        // Aligned to the Java `guidebook_cover` capture (text box at bx + 74, by + 150).
        let v = "8.0.1";
        ui.centered(
            bx + PAGE_W / 2.0 + 5.0,
            by + 150.0,
            v,
            [0xC2, 0x9B, 0x1C, 255],
        );
        if ui.hovered(r) && ui.input.pressed && !ui.consumed {
            ui.consumed = true;
            self.guide.cover = false;
            self.guide.category = Category::Crafting;
            self.guide.spread = 0;
            self.guide.play_page_sound();
        }
    }

    /// `ScreenGuidebook`: two pages of recipes with bookmark ribbons per section.
    pub(super) fn guidebook(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        ui.world_scrim();
        self.guide.tip = None;
        // `ScreenGuidebook.render` records the left page before any input.
        self.guide.last_left = self.guide.left_page();
        if self.guide.cover {
            self.guidebook_cover(ui, ctx);
            if let Some(t) = self.guide.tip.take() {
                ui.tooltip(&t.lines().map(str::to_owned).collect::<Vec<_>>());
            }
            return;
        }
        let book = RecipeBook::shared(&ctx.assets.registry);
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        let py = ((lh - PAGE_H) / 2.0).floor().max(0.0);
        let left = [cx - PAGE_W, py];
        let right = [cx, py];
        // Bookmark ribbons on the left edge, tucked under the pages.
        let selected = match (&self.guide.filter, self.guide.category) {
            (Some(_), _) => 1,
            (None, Category::Crafting) => 3,
            (None, Category::Furnace) => 4,
            (None, Category::Blast) => 5,
            (None, Category::Trommel) => 6,
        };
        if let Some(i) = self.guide_ribbons(ui, ctx, left[0], py, selected) {
            self.guide_select(i);
            self.guide.play_page_sound();
        }
        // Left page mirrored, right page as drawn in the sheet.
        if let Some(uv) =
            super::sheets::atlas().and_then(|a| a.uv("guidebook", [0.0, 0.0, PAGE_W, PAGE_H]))
        {
            ui.sprite_uv(
                bta_render::UiSprite::TitleBackdrop,
                [left[0], left[1], PAGE_W, PAGE_H],
                [uv[2], uv[1], uv[0], uv[3]],
                WHITE,
            );
            ui.sprite_uv(
                bta_render::UiSprite::TitleBackdrop,
                [right[0], right[1], PAGE_W, PAGE_H],
                uv,
                WHITE,
            );
        } else {
            ui.panel([left[0], left[1], PAGE_W * 2.0, PAGE_H]);
        }
        let entries = self.guide_entries(&book);
        let per = per_page(self.guide.category);
        let pages = entries.len().div_ceil(per).max(1);
        let spreads = pages.div_ceil(2);
        if ui.input.scroll != 0.0 {
            let d = -ui.input.scroll.signum() as isize;
            self.guide.spread =
                (self.guide.spread as isize + d).clamp(0, spreads as isize - 1) as usize;
            self.guide.play_page_sound();
        }
        self.guide.spread = self.guide.spread.min(spreads - 1);
        let title = match &self.guide.filter {
            Some((label, _)) => label.clone(),
            None => self.guide.category.label().to_string(),
        };
        let title = ui.ellipsize(&title, PAGE_W - 24.0);
        let tw = ui.width(&title);
        ui.text_flat(
            left[0] + (PAGE_W - tw) / 2.0,
            py + 8.0,
            &title,
            CONTAINER_TEXT,
        );
        let tick = self.gui_tick();
        let mut hover: Option<(ItemStack, Option<String>)> = None;
        for (side, origin) in [left, right].into_iter().enumerate() {
            let page = self.guide.spread * 2 + side;
            let label = format!("{}/{}", page + 1, pages);
            let w = ui.width(&label);
            ui.text_flat(
                origin[0] + (PAGE_W - w) / 2.0,
                origin[1] + PAGE_H - 14.0,
                &label,
                GRAY,
            );
            for k in 0..per {
                let Some(&idx) = entries.get(page * per + k) else {
                    break;
                };
                let e = &book.entries[idx];
                let x0 = origin[0] + 14.0;
                let y0 = origin[1] + 22.0;
                match e.category {
                    Category::Crafting => {
                        let y = y0 + k as f32 * 62.0;
                        for (cell, choice) in e.grid.iter().enumerate() {
                            let (sx, sy) =
                                (x0 + (cell % 3) as f32 * 18.0, y + (cell / 3) as f32 * 18.0);
                            let shown = choice.as_ref().and_then(|c| c.shown(tick));
                            self.guide_slot(ui, ctx, [sx, sy], shown, &mut hover, choice.as_ref());
                        }
                        ui.sheet("guidebook", [234.0, 0.0, 22.0, 15.0], x0 + 60.0, y + 19.0);
                        self.guide_slot(ui, ctx, [x0 + 92.0, y + 18.0], e.output, &mut hover, None);
                        if !e.shaped {
                            ui.text_flat(x0 + 58.0, y + 40.0, "Shapeless", GRAY);
                        }
                    }
                    Category::Furnace | Category::Blast => {
                        let y = y0 + k as f32 * 23.0;
                        let input = e.inputs.first();
                        self.guide_slot(
                            ui,
                            ctx,
                            [x0, y],
                            input.and_then(|c| c.shown(tick)),
                            &mut hover,
                            input,
                        );
                        ui.sheet("guidebook", [234.0, 0.0, 22.0, 15.0], x0 + 22.0, y + 1.0);
                        self.guide_slot(ui, ctx, [x0 + 48.0, y], e.output, &mut hover, None);
                        if let Some(o) = e.output {
                            let name =
                                ui.ellipsize(&stack_name(ctx.assets, o.id, o.meta), PAGE_W - 92.0);
                            ui.text_flat(x0 + 68.0, y + 4.0, &name, CONTAINER_TEXT);
                        }
                    }
                    Category::Trommel => {
                        let input = e.inputs.first();
                        self.guide_slot(
                            ui,
                            ctx,
                            [x0, y0],
                            input.and_then(|c| c.shown(tick)),
                            &mut hover,
                            input,
                        );
                        if let Some(s) = input.and_then(|c| c.shown(tick)) {
                            let name =
                                ui.ellipsize(&stack_name(ctx.assets, s.id, s.meta), PAGE_W - 50.0);
                            ui.text_flat(x0 + 22.0, y0 + 4.0, &name, CONTAINER_TEXT);
                        }
                        let total: f64 = e.weighted.iter().map(|w| w.weight).sum();
                        for (j, w) in e.weighted.iter().enumerate().take(9) {
                            let y = y0 + 24.0 + j as f32 * 19.0;
                            self.guide_slot(ui, ctx, [x0, y], Some(w.stack), &mut hover, None);
                            let pct = if total > 0.0 {
                                w.weight / total * 100.0
                            } else {
                                0.0
                            };
                            let n = if w.min == w.max {
                                format!("x{}", w.min)
                            } else {
                                format!("x{}-{}", w.min, w.max)
                            };
                            ui.text_flat(
                                x0 + 22.0,
                                y + 4.0,
                                &format!("{pct:.1}% {n}"),
                                CONTAINER_TEXT,
                            );
                        }
                    }
                }
            }
        }
        // Page turns and back.
        let prev = [left[0] + 8.0, py + PAGE_H - 26.0, 20.0, 20.0];
        let next = [right[0] + PAGE_W - 28.0, py + PAGE_H - 26.0, 20.0, 20.0];
        if self.guide.spread > 0 {
            let src = if ui.hovered(prev) {
                [76.0, 224.0, 20.0, 20.0]
            } else {
                [0.0, 220.0, 20.0, 20.0]
            };
            if !ui.sheet("guidebook", src, prev[0], prev[1]) {
                ui.centered(prev[0] + 10.0, prev[1] + 6.0, "<", CONTAINER_TEXT);
            }
            if ui.input.pressed && ui.hovered(prev) {
                ui.consumed = true;
                self.guide.spread -= 1;
                self.guide.play_page_sound();
            }
        }
        if self.guide.spread + 1 < spreads {
            let src = if ui.hovered(next) {
                [48.0, 224.0, 20.0, 20.0]
            } else {
                [28.0, 220.0, 20.0, 20.0]
            };
            if !ui.sheet("guidebook", src, next[0], next[1]) {
                ui.centered(next[0] + 10.0, next[1] + 6.0, ">", CONTAINER_TEXT);
            }
            if ui.input.pressed && ui.hovered(next) {
                ui.consumed = true;
                self.guide.spread += 1;
                self.guide.play_page_sound();
            }
        }
        if !self.guide.history.is_empty() {
            let back = [left[0] + 34.0, py + PAGE_H - 24.0, 40.0, 14.0];
            if (ui.button(back, "Back", true) || ui.input.backspace)
                && let Some((c, s, f)) = self.guide.history.pop()
            {
                {
                    self.guide.category = c;
                    self.guide.spread = s;
                    self.guide.filter = f;
                }
            }
        }
        // Click-to-jump: left = how to make it, right = what it is used in.
        if let Some((stack, extra)) = hover {
            let name = stack_name(ctx.assets, stack.id, stack.meta);
            let made = book.producing(stack.id).to_vec();
            let used = book.using(stack.id).to_vec();
            let mut lines = vec![name.clone()];
            if let Some(e) = extra {
                lines.push(e);
            }
            if !made.is_empty() {
                lines.push(format!("Click: {} recipe(s)", made.len()));
            }
            if !used.is_empty() {
                lines.push(format!("Right-click: {} use(s)", used.len()));
            }
            ui.tooltip(&lines);
            if ui.input.pressed && !ui.consumed && !made.is_empty() {
                ui.consumed = true;
                self.guide_jump(&book, format!("Recipes for {name}"), made);
            } else if ui.input.right_pressed && !used.is_empty() {
                self.guide_jump(&book, format!("Uses of {name}"), used);
            }
        } else if let Some(t) = self.guide.tip.take() {
            ui.tooltip(&t.lines().map(str::to_owned).collect::<Vec<_>>());
        }
    }

    /// `KEY_SHOW_RECIPE` (`R`) / `KEY_SHOW_USAGE` (`U`) on an item: open the
    /// guidebook on its recipes or uses. Returns false when there are none.
    pub(crate) fn guide_lookup(
        &mut self,
        ctx_reg: &bta_core::registry::RegistryBundle,
        name: String,
        id: u16,
        usage: bool,
    ) -> bool {
        let book = RecipeBook::shared(ctx_reg);
        let list = if usage {
            book.using(id).to_vec()
        } else {
            book.producing(id).to_vec()
        };
        if list.is_empty() {
            return false;
        }
        self.guide.cover = false;
        self.guide.filter = None;
        self.guide.history.clear();
        let label = if usage {
            format!("Uses of {name}")
        } else {
            format!("Recipes for {name}")
        };
        self.guide_jump(&book, label, list);
        if self.top() != Some(&Screen::Guidebook) {
            self.push(Screen::Guidebook);
        }
        true
    }

    fn guide_slot(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        [x, y]: [f32; 2],
        item: Option<ItemStack>,
        hover: &mut Option<(ItemStack, Option<String>)>,
        choice: Option<&Choice>,
    ) {
        if !ui.sheet("guide_slot", [0.0, 0.0, 18.0, 18.0], x - 1.0, y - 1.0) {
            ui.slot_frame(x, y);
        }
        let Some(it) = item else { return };
        if ctx.config.option_switch("hide_undiscovered_items", true)
            && let Some(sim) = ctx.sim
            && !sim.player.creative()
            && let Some(item) = sim.registry.items.iter().find(|i| i.id == it.id)
            && sim
                .stats()
                .get(&format!("{}_stat_picked_up", item.namespace_id))
                .copied()
                .unwrap_or(0)
                <= 0
        {
            super::widgets::draw_item_icon_tinted(ui, ctx, it, [x, y, 16.0], Some([0, 0, 0, 255]));
            if it.count > 1 {
                let count = it.count.to_string();
                ui.text(x + 17.0 - ui.width(&count), y + 9.0, &count, WHITE);
            }
            if ui.hovered([x - 1.0, y - 1.0, 18.0, 18.0]) {
                let name = stack_name(ctx.assets, it.id, it.meta);
                let masked: String = name
                    .chars()
                    .map(|c| if c.is_alphanumeric() { '?' } else { c })
                    .collect();
                let mut lines = vec![masked];
                if ui.input.ctrl {
                    lines.push(ctx.assets.lang.translate("item.unknown.desc").to_owned());
                }
                self.guide.tip = Some(lines.join("\n"));
                ui.fill([x, y, 16.0, 16.0], [255, 255, 255, 0x80]);
            }
            return;
        }
        draw_stack(ui, ctx, it, x, y);
        if ui.hovered([x - 1.0, y - 1.0, 18.0, 18.0]) {
            ui.fill([x, y, 16.0, 16.0], [255, 255, 255, 0x80]);
            let extra = choice
                .filter(|c| c.options.len() > 1)
                .map(|c| format!("Any of {} items", c.options.len()));
            *hover = Some((it, extra));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{Sim, World, WorldType};

    /// AUDIO-29: `random.page` plays once per tick, only when the left page changed.
    #[test]
    fn turning_a_page_plays_the_page_sound_once_per_tick() {
        let mut g = GuiState::default();
        g.guide.last_left = g.guide.left_page();
        g.guide.play_page_sound();
        assert!(g.take_page_sound().is_none(), "unchanged page stays quiet");
        g.guide.spread += 1;
        g.guide.play_page_sound();
        let pitch = g.take_page_sound().expect("page turn cue");
        assert!((0.9 - 0.1..=0.9 + 0.1).contains(&pitch));
        g.guide.spread += 1;
        g.guide.play_page_sound();
        assert!(g.take_page_sound().is_none(), "one cue per tick");
        g.tick_guidebook();
        g.guide.play_page_sound();
        assert!(g.take_page_sound().is_some());
    }

    #[test]
    fn r_and_u_open_the_guidebook_on_recipes_and_uses() {
        let sim = Sim::new(World::new(1, WorldType::Empty)).unwrap();
        let reg = &sim.registry;
        let book = RecipeBook::shared(reg);
        // `R` with no hovered item: the front cover.
        let mut g = GuiState::default();
        g.open_guidebook_cover();
        assert_eq!(g.top(), Some(&Screen::Guidebook));
        assert!(g.guide.cover && g.guide.filter.is_none());
        // Items with no recipe / no use: nothing opens.
        let mut g = GuiState::default();
        assert!(!g.guide_lookup(reg, "Nothing".into(), u16::MAX, false));
        assert!(!g.guide_lookup(reg, "Nothing".into(), u16::MAX, true));
        assert!(g.in_game());
        let Some(made) = (1..u16::MAX).find(|&id| !book.producing(id).is_empty()) else {
            return; // registry without recipes
        };
        let used = (1..u16::MAX)
            .find(|&id| !book.using(id).is_empty())
            .unwrap();
        // `R` on an item: "Recipes for X".
        assert!(g.guide_lookup(reg, "Made".into(), made, false));
        assert_eq!(g.top(), Some(&Screen::Guidebook));
        assert!(!g.guide.cover);
        let (label, list) = g.guide.filter.clone().unwrap();
        assert_eq!(label, "Recipes for Made");
        assert_eq!(list, book.producing(made));
        // `U` from inside the open book: "Uses of X", without stacking a second book.
        assert!(g.guide_lookup(reg, "Used".into(), used, true));
        assert_eq!(g.stack, vec![Screen::Guidebook]);
        let (label, list) = g.guide.filter.clone().unwrap();
        assert_eq!(label, "Uses of Used");
        assert_eq!(list, book.using(used));
    }
}
