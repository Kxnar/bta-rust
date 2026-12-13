//! `ScreenGuidebook`: the recipe book with its section ribbons, the front cover and
//! "Recipes for X" / "Uses of X" lookups.

use super::recipes::{Category, Choice, RecipeBook};
use super::{
    CONTAINER_TEXT, GuiContext, GuiState, Screen, Ui, WHITE, draw_item_icon, draw_stack, stack_name,
};
use bta_world::ItemStack;

mod catalog;
mod mobs;
mod pages;
mod search;
use super::Action;
use catalog::{Catalog, Page, SECTIONS};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub(crate) struct GuideState {
    pub(crate) spread: usize,
    history: Vec<usize>,
    forward: Vec<usize>,
    pub(crate) search: search::Search,
    cycles: pages::Cycles,
    all: Option<Arc<Catalog>>,
    filtered: Option<Arc<Catalog>>,
    cache_dir: std::path::PathBuf,
    pending_query: Option<String>,
    variants: [u8; 18],
    tip: Option<String>,
    /// The cleared `ScreenGuidebook.canPlaySound`, re-armed every game tick.
    pub(super) page_sound_played: bool,
    /// The pitch of a `random.page` cue waiting for the audio engine.
    pub(super) page_sound: Option<f32>,
}

impl GuideState {
    /// `ScreenGuidebook.playPageSound` (AUDIO-29): pitch `0.9 + (r - r) * 0.1` from a
    /// fresh `Random`, once per tick and only when the left page left `previous`.
    fn play_page_sound(&mut self, previous: usize) {
        if self.page_sound_played || self.spread == previous {
            return;
        }
        self.page_sound_played = true;
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        let mut random = bta_core::rng::JavaRandom::new(seed);
        self.page_sound = Some(0.9 + (random.next_float() - random.next_float()) * 0.1);
    }

    fn go(&mut self, spread: usize) {
        if self.spread != spread {
            self.history.push(self.spread);
            self.forward.clear();
            self.spread = spread;
        }
    }

    pub(crate) fn history(&mut self, forward: bool) {
        let (from, to) = if forward {
            (&mut self.forward, &mut self.history)
        } else {
            (&mut self.history, &mut self.forward)
        };
        if let Some(dest) = from.pop() {
            let previous = self.spread;
            to.push(previous);
            self.spread = dest;
            self.play_page_sound(previous);
        }
    }

    fn rebuild(&mut self, book: &RecipeBook, ctx: &GuiContext<'_>) {
        let raw = self.search.query();
        self.filtered = (!raw.is_empty())
            .then(|| Arc::new(Catalog::build(book, ctx.assets, raw, self.all.as_deref())));
    }

    fn view(&self) -> Arc<Catalog> {
        self.filtered
            .as_ref()
            .or(self.all.as_ref())
            .unwrap()
            .clone()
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
    pub(crate) fn open_guidebook_cover(&mut self) {
        self.guide = Default::default();
        self.push(Screen::Guidebook);
    }

    pub(crate) fn guide_lookup(&mut self, name: String, usage: bool) {
        self.guide.pending_query = Some(format!("{}:{name}!", if usage { "u" } else { "r" }));
        if self.top() != Some(&Screen::Guidebook) {
            self.push(Screen::Guidebook);
        }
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
        view: &Catalog,
    ) -> Option<usize> {
        let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255];
        let mut clicked = None;
        let mut tip = None;
        let mut row = 0;
        for (i, (_, icon, fill, line)) in GUIDE_TABS.iter().enumerate() {
            let Some(first) = view.starts[i] else {
                continue;
            };
            let selected = view.spread(first) == self.guide.spread;
            let y = book_y + 7.0 + 26.0 * row as f32;
            row += 1;
            let x = book_x - 36.0 + if selected { 0.0 } else { 16.0 };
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
                tip = Some(
                    ctx.assets
                        .lang
                        .translate(&format!("guidebook.section.{}", SECTIONS[i]))
                        .to_owned(),
                );
                if ui.input.pressed && !ui.consumed {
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

    fn guide_index(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        [x, y]: [f32; 2],
        start: usize,
    ) {
        let all = self.guide.all.as_ref().unwrap().clone();
        for line in start..(start + 14).min(7 + mobs::MOBS.len()) {
            let yy = y + 20. + (line - start) as f32 * 12.;
            let (name, indent, dest) = if line < 7 {
                let section = line + 1;
                let Some(page) = all.starts[section] else {
                    continue;
                };
                (
                    ctx.assets
                        .lang
                        .translate(&format!("guidebook.section.{}", SECTIONS[section]))
                        .to_owned(),
                    0.,
                    page,
                )
            } else {
                let i = line - 7;
                (
                    mobs::name(ctx, mobs::MOBS[i], true),
                    16.,
                    all.starts[7].unwrap() + i,
                )
            };
            let rect = [x + 8., yy - 2., 142., 12.];
            let over = ui.hovered(rect);
            if over {
                ui.fill(rect, [0, 0, 0, 128]);
                if !ui.consumed
                    && (ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed)
                {
                    ui.consumed = true;
                    self.guide.filtered = None;
                    self.guide.go(all.spread(dest));
                }
            }
            let ink = if over { WHITE } else { CONTAINER_TEXT };
            ui.text_flat(
                x + 10. + indent,
                yy,
                &name,
                if !over && line >= 7 {
                    [96, 96, 96, 255]
                } else {
                    ink
                },
            );
            let number = dest.to_string();
            let right = x + 148. - ui.width(&number).ceil();
            ui.text_flat(right, yy, &number, ink);
            let left = x + 14. + indent + ui.width(&name).ceil();
            ui.fill(
                [left, yy + 6., (right - left - 4.).max(0.), 1.],
                [160, 160, 160, 255],
            );
        }
    }

    pub(super) fn guidebook(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        ui.world_scrim();
        let tick = self.gui_tick();
        let book = RecipeBook::shared(&ctx.assets.registry);
        self.guide.cycles.begin_frame(tick);
        self.guide.tip = None;
        if self.guide.all.is_none() || self.guide.cache_dir != ctx.assets.cache_dir {
            self.guide.cache_dir = ctx.assets.cache_dir.clone();
            self.guide.all = Some(Arc::new(Catalog::build(&book, ctx.assets, "", None)));
            self.guide.rebuild(&book, ctx);
        }
        if let Some(query) = self.guide.pending_query.take() {
            self.guide.search.set(query);
            self.guide.rebuild(&book, ctx);
            let view = self.guide.view();
            if let Some(page) = view.starts[3..7].iter().flatten().next() {
                self.guide.go(view.spread(*page));
            }
        }
        let view = self.guide.view();
        let last = view.spread(usize::MAX);
        self.guide.spread = self.guide.spread.min(last);
        let previous = self.guide.spread;
        let arrows = !self.guide.search.focused || self.guide.search.query().is_empty();
        let turn = if ui.input.scroll != 0. {
            let count = match (ui.input.ctrl, ui.input.shift) {
                (true, true) => 100,
                (true, false) => 10,
                _ => 1,
            };
            -ui.input.scroll.signum() as isize * count
        } else if arrows {
            match ui.input.key.as_deref() {
                Some("ArrowLeft") => -1,
                Some("ArrowRight") => 1,
                _ => 0,
            }
        } else {
            0
        };
        if turn != 0 {
            self.guide
                .go(previous.saturating_add_signed(turn).min(last));
            // Arrow keys turn the page silently.
            if ui.input.scroll != 0. {
                self.guide.play_page_sound(previous);
            }
        }
        let spread = self.guide.spread;
        let right = spread * 2;
        let left = right.checked_sub(1);
        if right != 4 {
            self.guide.search.focused = false;
        }
        let top = (ui.lh / 2.).floor() - 110.;
        let center = (ui.lw / 2.).floor();
        let x = center
            - if spread == 0 || right >= view.pages.len() {
                79.
            } else {
                158.
            };
        if let Some(section) = self.guide_ribbons(ui, ctx, x, top, &view)
            && let Some(first) = view.starts[section]
        {
            self.guide.go(view.spread(first));
            self.guide.play_page_sound(previous);
        }
        let mut hover = None;
        for (side, idx) in [left, Some(right)].into_iter().enumerate() {
            let Some(i) = idx else { continue };
            let Some(page) = view.pages.get(i) else {
                continue;
            };
            let px = x + if side == 1 && spread != 0 { PAGE_W } else { 0. };
            let origin = [px, top];
            let sprite = match page {
                Page::Cover => "guide_cover",
                Page::Mob(_) => "guide_mob",
                _ => "guidebook",
            };
            ui.sheet(sprite, [0., 0., PAGE_W, PAGE_H], px, top);
            match page {
                Page::Cover => {
                    let vx = px + 84. - (ui.width("8.0.1") / 2.).ceil();
                    ui.text_flat(vx, top + 151., "8.0.1", [48, 38, 7, 255]);
                    ui.text_flat(vx, top + 150., "8.0.1", [194, 155, 28, 255]);
                }
                Page::Index(start) => self.guide_index(ui, ctx, origin, *start),
                Page::Search => {
                    if self
                        .guide
                        .search
                        .render(ui, ctx, origin, view.results, tick, &mut self.chat)
                    {
                        self.guide.rebuild(&book, ctx);
                    }
                }
                Page::Recipes(_, rows) => {
                    self.recipe_page(ui, ctx, origin, &book, rows, tick, &mut hover)
                }
                Page::Mob(m) => {
                    if let Some(key) = mobs::draw(
                        ui,
                        ctx,
                        origin,
                        mobs::MOBS[*m],
                        &mut self.guide.variants[*m],
                    ) {
                        out.push(Action::GuideSound(key));
                    }
                }
            }
            if i != 0 {
                let number = i.to_string();
                let xx = if side == 0 {
                    px + 12.
                } else {
                    px + 146. - ui.width(&number).ceil()
                };
                ui.text_flat(xx, top + 200., &number, [0, 0, 0, 255]);
                let key = format!("guidebook.section.{}", SECTIONS[page.section()]);
                let title = ctx.assets.lang.translate(&key);
                ui.text_flat(
                    super::widgets::centered_left(px + 79., ui.width(title)),
                    top + 200.,
                    title,
                    [128, 128, 128, 255],
                );
            }
            if (side == 0 && spread > 0) || (side == 1 && spread < last) {
                let xx = if side == 0 { px } else { px + 134. };
                for (yy, u) in [(top, 0.), (top + 196., 48.)] {
                    if ui.hovered([xx, yy, 24., 24.]) {
                        ui.sheet("guidebook", [u + side as f32 * 24., 220., 24., 24.], xx, yy);
                        if !ui.consumed
                            && (ui.input.pressed
                                || ui.input.right_pressed
                                || ui.input.middle_pressed)
                        {
                            ui.consumed = true;
                            self.guide
                                .go(if side == 0 { spread - 1 } else { spread + 1 });
                            self.guide.play_page_sound(previous);
                        }
                    }
                }
            }
        }
        if let Some((stack, extra)) = hover {
            let name = stack_name(ctx.assets, stack);
            let mut lines = vec![name.clone()];
            lines.extend(extra);
            ui.tooltip(&lines);
            if !ui.consumed && (ui.input.pressed || ui.input.right_pressed) {
                self.guide_lookup(name, ui.input.right_pressed);
                ui.consumed = true;
            }
        } else if let Some(t) = self.guide.tip.take() {
            ui.tooltip(&[t]);
        }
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
                let name = stack_name(ctx.assets, it);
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
    /// AUDIO-29: `random.page` plays once per tick, only when the left page changed.
    #[test]
    fn turning_a_page_plays_the_page_sound_once_per_tick() {
        let mut g = GuiState::default();
        g.guide.play_page_sound(0);
        assert!(g.take_page_sound().is_none(), "unchanged page stays quiet");
        g.guide.go(1);
        assert!(g.take_page_sound().is_none(), "index links turn silently");
        g.guide.play_page_sound(0);
        let pitch = g.take_page_sound().expect("page turn cue");
        assert!((0.8..=1.0).contains(&pitch));
        g.guide.history(false);
        assert!(g.take_page_sound().is_none(), "one cue per tick");
        g.tick_guidebook();
        g.guide.history(true);
        assert!(g.take_page_sound().is_some());
    }

    #[test]
    fn lookup_keeps_exact_item_names_even_when_no_recipe_matches() {
        let mut gui = GuiState::default();
        gui.open_guidebook_cover();
        assert_eq!(gui.guide.spread, 0);
        gui.guide_lookup("Red Wool".into(), false);
        assert_eq!(gui.guide.pending_query.as_deref(), Some("r:Red Wool!"));
        gui.guide_lookup("Nothing".into(), true);
        assert_eq!(gui.guide.pending_query.as_deref(), Some("u:Nothing!"));
        assert_eq!(gui.stack, vec![Screen::Guidebook]);
    }
    #[test]
    fn page_history_tracks_both_directions_and_discards_the_forward_branch() {
        let mut g = GuideState::default();
        g.go(2);
        g.go(13);
        g.history(false);
        assert_eq!(g.spread, 2);
        g.history(true);
        assert_eq!(g.spread, 13);
        g.history(false);
        g.go(4);
        g.history(true);
        assert_eq!(g.spread, 4);
    }
}
