//! Chat, guidebook, achievements, sign editor, controls, toasts and the title splash.

use super::achievements::{TOAST_SECONDS, toast_slide};
use super::recipes::{Category, Choice, RecipeBook};
use super::{
    Action, BUTTON_TEXT, CONTAINER_TEXT, GRAY, GuiContext, GuiState, SPLASH, Screen, Ui, WHITE,
    draw_item_icon, draw_stack, stack_name,
};
use crate::config::key_display;
use bta_world::{BlockPos, ItemStack};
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
}

impl Default for GuideState {
    fn default() -> Self {
        Self {
            cover: true,
            category: Category::Crafting,
            spread: 0,
            filter: None,
            history: vec![],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AchievementView {
    pub(crate) page: i32,
    pub(crate) scroll: Option<[f32; 2]>,
    drag: Option<[f32; 2]>,
}

#[derive(Clone, Debug)]
pub(crate) struct SignEdit {
    pub(crate) pos: BlockPos,
    pub(crate) lines: [String; 4],
    pub(crate) line: usize,
}

fn ax(a: &bta_core::registry::AchievementDef) -> i32 {
    a.x.unwrap_or(0)
}

fn ay(a: &bta_core::registry::AchievementDef) -> i32 {
    a.y.unwrap_or(0)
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

/// Wrap `text` to `width` logical pixels.
pub(crate) fn wrap(ui: &Ui<'_>, text: &str, width: f32) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let next = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if ui.width(&next) > width && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

impl GuiState {
    /// Wall-clock 20 Hz tick for GUI animations (the sim pauses under menus).
    fn gui_tick(&self) -> u64 {
        (self.epoch.elapsed().as_millis() / 50) as u64
    }

    /// `GuiChat`: the input bar; Enter sends, Up/Down browse history, Tab completes.
    pub(super) fn chat(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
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
            if let Some(done) = crate::commands::complete(&base, n, ctx.sim) {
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
        ui.fill([2.0, lh - 14.0, lw - 4.0, 12.0], [0, 0, 0, 0x80]);
        let caret = if (self.gui_tick() / 6).is_multiple_of(2) {
            "_"
        } else {
            ""
        };
        let text = format!("> {}{caret}", self.chat.input);
        let shown = {
            let mut t: Vec<char> = text.chars().collect();
            while t.len() > 2 && ui.width(&t.iter().collect::<String>()) > lw - 12.0 {
                t.remove(2);
            }
            t.into_iter().collect::<String>()
        };
        ui.text(4.0, lh - 12.0, &shown, BUTTON_TEXT);
    }

    /// Chat log above the hotbar: recent lines fade out, all recent lines while typing.
    pub(super) fn draw_chat_log(&self, ui: &mut Ui<'_>, open: bool) {
        let lh = ui.lh;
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
            let y = lh - 48.0 - i as f32 * 9.0;
            ui.fill([2.0, y - 1.0, 320.0, 9.0], [0, 0, 0, (alpha * 127.0) as u8]);
            ui.text(2.0, y, line, [255, 255, 255, (alpha * 255.0) as u8]);
        }
    }

    /// "Achievement get!" toast sliding down at the top right.
    pub(super) fn draw_toast(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        let Some((key, age)) = self.achievements.current_toast() else {
            return;
        };
        if age > TOAST_SECONDS {
            return;
        }
        let Some(a) = ctx
            .assets
            .registry
            .achievements
            .iter()
            .find(|a| a.key == key)
        else {
            return;
        };
        let y = -32.0 * toast_slide(age);
        let x = ui.lw - 160.0;
        if !ui.sheet("toast", [0.0, 0.0, 160.0, 32.0], x, y) {
            ui.panel([x, y, 160.0, 32.0]);
        }
        ui.text(x + 30.0, y + 7.0, "Achievement get!", [255, 255, 0, 255]);
        let name = ctx.assets.lang.translate(&a.name_key).to_string();
        ui.text(x + 30.0, y + 18.0, &name, WHITE);
        draw_item_icon(
            ui,
            ctx,
            ItemStack {
                id: a.icon_item_id,
                count: 1,
                meta: a.icon_meta.max(0),
            },
            x + 8.0,
            y + 8.0,
            16.0,
        );
    }

    // ---------------------------------------------------------------- guidebook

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
                    ui.consumed = true;
                    ui.clicks += 1;
                    clicked = Some(i);
                }
            }
        }
        if let Some(t) = tip {
            self.guide_tip = Some(t);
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
            ui.clicks += 1;
            self.guide.cover = false;
            self.guide.category = Category::Crafting;
            self.guide.spread = 0;
        }
    }

    /// `ScreenGuidebook`: two pages of recipes with bookmark ribbons per section.
    pub(super) fn guidebook(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let _ = out;
        ui.world_scrim();
        self.guide_tip = None;
        if self.guide.cover {
            self.guidebook_cover(ui, ctx);
            if let Some(t) = self.guide_tip.take() {
                ui.tooltip(&[t]);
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
                            self.guide_slot(ui, ctx, sx, sy, shown, &mut hover, choice.as_ref());
                        }
                        ui.sheet("guidebook", [234.0, 0.0, 22.0, 15.0], x0 + 60.0, y + 19.0);
                        self.guide_slot(ui, ctx, x0 + 92.0, y + 18.0, e.output, &mut hover, None);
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
                            x0,
                            y,
                            input.and_then(|c| c.shown(tick)),
                            &mut hover,
                            input,
                        );
                        ui.sheet("guidebook", [234.0, 0.0, 22.0, 15.0], x0 + 22.0, y + 1.0);
                        self.guide_slot(ui, ctx, x0 + 48.0, y, e.output, &mut hover, None);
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
                            x0,
                            y0,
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
                            self.guide_slot(ui, ctx, x0, y, Some(w.stack), &mut hover, None);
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
        } else if let Some(t) = self.guide_tip.take() {
            ui.tooltip(&[t]);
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

    #[allow(clippy::too_many_arguments)]
    fn guide_slot(
        &self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        x: f32,
        y: f32,
        item: Option<ItemStack>,
        hover: &mut Option<(ItemStack, Option<String>)>,
        choice: Option<&Choice>,
    ) {
        if !ui.sheet("guide_slot", [0.0, 0.0, 18.0, 18.0], x - 1.0, y - 1.0) {
            ui.slot_frame(x, y);
        }
        let Some(it) = item else { return };
        draw_stack(ui, ctx, it, x, y);
        if ui.hovered([x - 1.0, y - 1.0, 18.0, 18.0]) {
            ui.fill([x, y, 16.0, 16.0], [255, 255, 255, 0x80]);
            let extra = choice
                .filter(|c| c.options.len() > 1)
                .map(|c| format!("Any of {} items", c.options.len()));
            *hover = Some((it, extra));
        }
    }

    // ------------------------------------------------------------- achievements

    /// `ScreenAchievements`: the achievement tree with pan, pages and tooltips.
    pub(super) fn achievements_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let _ = out;
        ui.world_scrim();
        let reg = &ctx.assets.registry;
        let (lw, lh) = (ui.lw, ui.lh);
        let (w, h) = (256.0, 202.0);
        let (gx, gy) = (((lw - w) / 2.0).floor(), ((lh - h) / 2.0).floor());
        ui.panel([gx, gy, w, h]);
        let area = [gx + 16.0, gy + 17.0, 224.0, 155.0];
        let page = self.ach_view.page;
        let nodes: Vec<_> = reg
            .achievements
            .iter()
            .filter(|a| a.page.unwrap_or(0) as i32 == page)
            .collect();
        let (minx, maxx, miny, maxy) =
            nodes
                .iter()
                .fold((i32::MAX, i32::MIN, i32::MAX, i32::MIN), |m, a| {
                    (
                        m.0.min(ax(a)),
                        m.1.max(ax(a)),
                        m.2.min(ay(a)),
                        m.3.max(ay(a)),
                    )
                });
        let bounds = if nodes.is_empty() {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            [
                minx as f32 * 24.0 - 112.0,
                maxx as f32 * 24.0 - 112.0 + 26.0,
                miny as f32 * 24.0 - 77.0,
                maxy as f32 * 24.0 - 77.0 + 26.0,
            ]
        };
        let mut scroll = self
            .ach_view
            .scroll
            .unwrap_or([(bounds[0] + bounds[1]) / 2.0, (bounds[2] + bounds[3]) / 2.0]);
        // Drag to pan.
        if ui.input.down && (ui.hovered(area) || self.ach_view.drag.is_some()) {
            if let Some(last) = self.ach_view.drag {
                scroll[0] -= ui.mouse[0] - last[0];
                scroll[1] -= ui.mouse[1] - last[1];
            }
            self.ach_view.drag = Some(ui.mouse);
        } else {
            self.ach_view.drag = None;
        }
        scroll[0] = scroll[0].clamp(bounds[0].min(bounds[1]), bounds[0].max(bounds[1]));
        scroll[1] = scroll[1].clamp(bounds[2].min(bounds[3]), bounds[2].max(bounds[3]));
        self.ach_view.scroll = Some(scroll);
        // Background: darkened dirt that scrolls with the tree.
        ui.fill(area, [0, 0, 0, 255]);
        ui.dirt(area, [56, 48, 40, 255]);
        let to_screen = |ax: i32, ay: i32| {
            [
                (area[0] + ax as f32 * 24.0 - scroll[0]).floor(),
                (area[1] + ay as f32 * 24.0 - scroll[1]).floor(),
            ]
        };
        let clip = |r: [f32; 4]| -> Option<[f32; 4]> {
            let x0 = r[0].max(area[0]);
            let y0 = r[1].max(area[1]);
            let x1 = (r[0] + r[2]).min(area[0] + area[2]);
            let y1 = (r[1] + r[3]).min(area[1] + area[3]);
            (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
        };
        let pulse =
            ((self.gui_tick() as f32 / 20.0 * std::f32::consts::TAU / 2.0).sin() > 0.6) as u8;
        // Parent links.
        for a in &nodes {
            let Some(parent) = a
                .parent_key
                .as_ref()
                .and_then(|p| nodes.iter().find(|n| &n.key == p))
            else {
                continue;
            };
            let done = self.achievements.is_unlocked(&a.key);
            let can = self.achievements.can_unlock(a);
            let color = if done {
                [0x70, 0x70, 0x70, 255]
            } else if can {
                [0, 255, 0, if pulse == 1 { 255 } else { 130 }]
            } else {
                [0, 0, 0, 255]
            };
            let [cx, cy] = to_screen(ax(a), ay(a)).map(|v| v + 11.0);
            let [px, py] = to_screen(ax(parent), ay(parent)).map(|v| v + 11.0);
            let hseg = [cx.min(px), cy, (cx - px).abs() + 1.0, 1.0];
            let vseg = [px, cy.min(py), 1.0, (cy - py).abs() + 1.0];
            for seg in [hseg, vseg] {
                if let Some(r) = clip(seg) {
                    ui.fill(r, color);
                }
            }
        }
        // Nodes.
        let mut tip = None;
        for a in &nodes {
            let [x, y] = to_screen(ax(a), ay(a));
            if x < area[0] - 2.0
                || y < area[1] - 2.0
                || x + 24.0 > area[0] + area[2] + 2.0
                || y + 24.0 > area[1] + area[3] + 2.0
            {
                continue;
            }
            let done = self.achievements.is_unlocked(&a.key);
            let can = self.achievements.can_unlock(a);
            let hidden = a.is_secret && !done;
            let b: u8 = if done {
                255
            } else if can {
                if pulse == 1 { 190 } else { 160 }
            } else {
                76
            };
            let frame = if hidden {
                "ach_secret"
            } else if a.is_special {
                "ach_special"
            } else {
                "ach_normal"
            };
            if !ui.sheet_tinted(
                frame,
                [0.0, 0.0, 26.0, 26.0],
                [x - 2.0, y - 2.0, 26.0, 26.0],
                [b, b, b, 255],
            ) {
                ui.fill([x - 2.0, y - 2.0, 26.0, 26.0], [b / 2, b / 2, b / 2, 255]);
            }
            if !hidden {
                draw_item_icon(
                    ui,
                    ctx,
                    ItemStack {
                        id: a.icon_item_id,
                        count: 1,
                        meta: a.icon_meta.max(0),
                    },
                    x + 3.0,
                    y + 3.0,
                    16.0,
                );
                if !done {
                    ui.fill(
                        [x + 3.0, y + 3.0, 16.0, 16.0],
                        [0, 0, 0, if can { 90 } else { 170 }],
                    );
                }
            }
            if ui.hovered([x - 2.0, y - 2.0, 26.0, 26.0]) && ui.hovered(area) {
                tip = Some(*a);
            }
        }
        ui.text_flat(gx + 15.0, gy + 5.0, "Achievements", CONTAINER_TEXT);
        let pages = reg
            .achievements
            .iter()
            .map(|a| a.page.unwrap_or(0) as i32)
            .max()
            .unwrap_or(0)
            + 1;
        let label = if page == 1 { "Nether" } else { "Overworld" };
        if ui.button([gx + 16.0, gy + h - 26.0, 80.0, 20.0], label, pages > 1) {
            self.ach_view.page = (page + 1) % pages;
            self.ach_view.scroll = None;
        }
        let count = format!(
            "{}/{}",
            nodes
                .iter()
                .filter(|a| self.achievements.is_unlocked(&a.key))
                .count(),
            nodes.len()
        );
        ui.text_flat(gx + 104.0, gy + h - 20.0, &count, CONTAINER_TEXT);
        if ui.button([gx + w - 96.0, gy + h - 26.0, 80.0, 20.0], "Done", true) {
            self.pop();
        }
        if let Some(a) = tip {
            let done = self.achievements.is_unlocked(&a.key);
            let hidden = a.is_secret && !done;
            let name = if hidden {
                "???".to_string()
            } else {
                ctx.assets.lang.translate(&a.name_key).to_string()
            };
            let color = if a.is_special { "§e" } else { "§f" };
            let mut lines = vec![format!("{color}{name}")];
            let desc = if hidden {
                "Keep playing to discover this achievement.".to_string()
            } else {
                ctx.assets
                    .lang
                    .translate(&a.desc_key)
                    .replace("%1$s", &key_display(ctx.config.key_for("inventory")))
            };
            lines.extend(wrap(ui, &desc, 120.0).into_iter().map(|l| format!("§7{l}")));
            if done {
                lines.push("§9Taken!".into());
            } else if !self.achievements.can_unlock(a)
                && let Some(p) = a
                    .parent_key
                    .as_ref()
                    .and_then(|p| reg.achievements.iter().find(|x| &x.key == p))
            {
                lines.push(format!(
                    "§cRequires '{}'",
                    ctx.assets.lang.translate(&p.name_key)
                ));
            }
            ui.tooltip(&lines);
        }
    }

    // ------------------------------------------------------------- sign editor

    /// `ScreenEditSign`: four 15-character lines on the sign board.
    pub(super) fn sign_editor(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let Some(sign) = self.sign.as_mut() else {
            self.pop();
            return;
        };
        ui.world_scrim();
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.centered(cx, 40.0, "Edit sign message:", WHITE);
        for ch in ui.input.text.chars() {
            if !ch.is_control()
                && sign.lines[sign.line].chars().count() < crate::tiles::SIGN_LINE_LIMIT
            {
                sign.lines[sign.line].push(ch);
            }
        }
        if ui.input.backspace {
            sign.lines[sign.line].pop();
        }
        if ui.input.key_up {
            sign.line = (sign.line + 3) % 4;
        }
        if ui.input.key_down || ui.input.enter || ui.input.tab {
            sign.line = (sign.line + 1) % 4;
        }
        // Board (front face texels 2..26 x 2..14 of entity/sign.png) at 4x, plus post.
        let (bw, bh) = (96.0, 48.0);
        let (bx, by) = (cx - bw / 2.0, 60.0);
        if !ui.sheet_tinted("sign", [2.0, 2.0, 24.0, 12.0], [bx, by, bw, bh], WHITE) {
            ui.fill([bx, by, bw, bh], [160, 120, 70, 255]);
        }
        ui.sheet_tinted(
            "sign",
            [2.0, 16.0, 2.0, 14.0],
            [cx - 4.0, by + bh, 8.0, 56.0],
            WHITE,
        );
        let blink = (self.epoch.elapsed().as_millis() / 300).is_multiple_of(2);
        let sign = self.sign.as_ref().unwrap();
        for (i, l) in sign.lines.iter().enumerate() {
            let t = if i == sign.line && blink {
                format!("> {l} <")
            } else {
                l.clone()
            };
            let w = ui.width(&t);
            ui.text_flat(cx - w / 2.0, by + 6.0 + i as f32 * 10.0, &t, [0, 0, 0, 255]);
        }
        if ui.button(
            [cx - 100.0, (lh / 4.0).floor() + 120.0, 200.0, 20.0],
            "Done",
            true,
        ) {
            out.push(Action::SignDone(sign.pos, sign.lines.clone()));
            self.sign = None;
            self.pop();
        }
    }

    // ------------------------------------------------------------- title splash

    /// Pulsing splash on a -20 degree baseline (`ScreenMainMenu.drawScreen`).
    pub(super) fn draw_splash(&self, ui: &mut Ui<'_>, cx: f32, y: f32, splash: &str) {
        let ms = self.epoch.elapsed().as_millis() % 1000;
        let pulse = 1.8 - ((ms as f32 / 1000.0 * std::f32::consts::TAU).sin() * 0.1).abs();
        let sc = pulse * 100.0 / (ui.width(splash) + 32.0);
        let (sin, cos) = (-20f32).to_radians().sin_cos();
        let total = ui.width(splash);
        let s = ui.s;
        let mut prefix = String::new();
        for ch in splash.chars() {
            let lx = -total / 2.0 + ui.width(&prefix);
            let ly = -8.0;
            let x = cx + (lx * cos - ly * sin) * sc;
            let yy = y + (lx * sin + ly * cos) * sc;
            ui.list
                .text_shadow([x * s, yy * s], &ch.to_string(), s * sc, SPLASH);
            prefix.push(ch);
        }
    }
}

/// Screen that opens for a key action while playing.
pub(crate) fn screen_for_action(action: &str) -> Option<Screen> {
    Some(match action {
        "chat" | "command" => Screen::Chat,
        "guidebook" => Screen::Guidebook,
        "achievements" => Screen::Achievements,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{Sim, World, WorldType};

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

    #[test]
    fn p_opens_photo_mode_with_fresh_state() {
        let mut g = GuiState::default();
        g.photo.zoom = 3.0;
        g.photo.shader = 4;
        g.stack = vec![Screen::Pause];
        g.open_photo_mode();
        assert!(g.photo_active());
        assert_eq!(g.stack, vec![Screen::PhotoMode]);
        assert_eq!(g.photo, crate::gui::photo::PhotoState::default());
        let c = crate::config::GameConfig::default();
        assert_eq!(c.key_for("photo_mode"), "KeyP");
        assert_eq!(c.key_for("guidebook"), "KeyR");
        assert_eq!(c.key_for("show_usage"), "KeyU");
    }
}
