//! Container screens on the real BTA sheets: survival inventory (armor, 2x2 crafting,
//! mouse-tracking player preview), workbench, chest / large chest, furnace, blast
//! furnace, trommel, dispenser and the creative inventory (palette, search, tabs,
//! pages, delete slot). One slot-interaction routine drives every screen.

use super::menu::{Button, MenuKind, MenuOp, SlotRef, TileUi, max_stack, tile_slot};
use super::recipes::RecipeBook;
use super::{
    Action, CONTAINER_TEXT, CONTAINER_UV, DOUBLE_CLICK, GuiContext, GuiState, Ui, WHITE,
    draw_stack, layout, sheets, stack_name,
};
use crate::tiles::{self, MachineKind};
use bta_render::UiSprite;
use bta_world::{ItemStack, Sim, containers::Container};
use std::time::Instant;

/// One drawn slot: where its 16x16 icon goes and what it holds.
#[derive(Clone, Copy, Debug)]
pub struct SlotView {
    pub slot: SlotRef,
    pub x: f32,
    pub y: f32,
    pub item: Option<ItemStack>,
}

const PALETTE_COLS: usize = 6;
const PALETTE_ROWS: usize = 6;
/// Placeholder colour of BTA text fields (`Search...`).
const SEARCH_HINT: [u8; 4] = [95, 95, 95, 255];
/// `TextFieldEditor` limit of the creative search box.
pub const SEARCH_MAX: usize = 14;

/// A palette gap (`CreativeMenuContents.addGap`): drawn and clicked as nothing.
const GAP: ItemStack = ItemStack {
    id: 0,
    count: 0,
    meta: 0,
};

#[derive(Clone, Debug, Default)]
pub struct CreativeState {
    pub search: String,
    pub page: usize,
    pub focus: bool,
    key: Option<String>,
    /// The palette: the ordered 1,008-slot `CreativeMenuContents` catalog (gaps
    /// kept) or, while searching, the matching stacks packed together.
    pub items: Vec<ItemStack>,
}

impl CreativeState {
    /// Rebuild [`Self::items`] from `RegistryBundle::creative_catalog` when the
    /// search text changed.
    pub fn refresh(&mut self, assets: &bta_assets::PreparedAssets, sim: &Sim) {
        let key = self.search.to_lowercase();
        if self.key.as_ref() == Some(&key) && !self.items.is_empty() {
            return;
        }
        self.items = creative_palette(assets, &sim.registry, &key);
        self.key = Some(key);
        self.page = self.page.min(self.pages() - 1);
    }

    pub fn pages(&self) -> usize {
        self.items
            .len()
            .div_ceil(PALETTE_COLS * PALETTE_ROWS)
            .max(1)
    }
}

/// `MenuInventoryCreative.searchPage`: the catalog in Java order with gaps, or
/// the stacks whose translated name contains `search` (lowercase) without gaps.
pub fn creative_palette(
    assets: &bta_assets::PreparedAssets,
    reg: &bta_core::registry::RegistryBundle,
    search: &str,
) -> Vec<ItemStack> {
    let stack = |c: &bta_core::registry::CreativeItemDef| ItemStack {
        id: c.id,
        count: u16::from(c.count.max(1)),
        meta: c.meta,
    };
    if search.is_empty() {
        return reg
            .creative_catalog
            .iter()
            .map(|c| c.as_ref().map_or(GAP, stack))
            .collect();
    }
    reg.creative_catalog
        .iter()
        .flatten()
        .filter(|c| {
            let name = assets
                .lang
                .get(&format!("{}.name", c.item_key))
                .unwrap_or(&c.display_name);
            name.to_lowercase().contains(search)
        })
        .map(stack)
        .collect()
}

/// Read-only view of a slot's contents (mirrors `menu::Menu::get`).
pub fn slot_item(
    st: &GuiState,
    _ctx: &GuiContext<'_>,
    sim: &Sim,
    slot: SlotRef,
) -> Option<ItemStack> {
    match slot {
        SlotRef::Inv(i) => sim.inventory.slots.get(i).copied().flatten(),
        SlotRef::Armor(i) => sim.player.armor.get(i).copied().flatten(),
        SlotRef::Craft(i) => st.menu.craft.get(i).copied().flatten(),
        SlotRef::CraftOut => st.menu.output(),
        SlotRef::Chest(i) => {
            let p = match st.menu.kind {
                MenuKind::Chest(a, _) if i < 27 => a,
                MenuKind::Chest(_, Some(b)) => b,
                _ => return None,
            };
            match sim.world.container(p)? {
                Container::Chest(s) => s[i % 27],
                _ => None,
            }
        }
        SlotRef::Furnace(k) => match st.menu.kind {
            MenuKind::Furnace(p) => match sim.world.container(p)? {
                Container::Furnace(f) => [f.input, f.fuel, f.output][k as usize % 3],
                _ => None,
            },
            _ => None,
        },
        SlotRef::Machine(i) => match st.menu.kind {
            MenuKind::Machine(p, _) => tiles::machine(sim, p)?.slots.get(i).copied().flatten(),
            _ => None,
        },
        SlotRef::Tile(i) => match st.menu.kind {
            MenuKind::Tile(p, _) => tile_slot(sim, p, i),
            _ => None,
        },
        SlotRef::Palette(s) => Some(s),
        SlotRef::Trash => None,
    }
}

/// `ScreenFlag` editing state: the tool (`0..3` brush sizes 1-3, fill, rectangle,
/// circle, line), the colour slot painted with (0 = blank, 1..=3) and a shape drag.
#[derive(Clone, Debug)]
pub struct FlagEditor {
    pub tool: u8,
    pub color: u8,
    /// Press cell and whether the right button (erase) started it.
    drag: Option<((i32, i32), bool)>,
}

impl Default for FlagEditor {
    fn default() -> Self {
        Self {
            tool: 0,
            color: 1,
            drag: None,
        }
    }
}

/// Flag canvas size in pixels (`TileEntityFlag`).
pub const FLAG_W: i32 = 24;
pub const FLAG_H: i32 = 16;

/// Canvas cells a flag tool touches between `a` (press) and `b` (cursor).
pub fn flag_cells(tool: u8, a: (i32, i32), b: (i32, i32), grid: &[u8], color: u8) -> Vec<usize> {
    let inside = |x: i32, y: i32| (0..FLAG_W).contains(&x) && (0..FLAG_H).contains(&y);
    let idx = |x: i32, y: i32| (y * FLAG_W + x) as usize;
    let mut out = vec![];
    match tool {
        0..=2 => {
            let r = i32::from(tool);
            for y in b.1 - r..=b.1 + r {
                for x in b.0 - r..=b.0 + r {
                    if inside(x, y) && (r < 2 || (x - b.0).abs() + (y - b.1).abs() <= 3) {
                        out.push(idx(x, y));
                    }
                }
            }
        }
        3 => {
            // Flood fill of the clicked colour.
            if !inside(b.0, b.1) {
                return out;
            }
            let from = grid.get(idx(b.0, b.1)).copied().unwrap_or(0);
            if from == color {
                return out;
            }
            let mut seen = vec![false; (FLAG_W * FLAG_H) as usize];
            let mut stack = vec![b];
            while let Some((x, y)) = stack.pop() {
                if !inside(x, y) || seen[idx(x, y)] || grid[idx(x, y)] != from {
                    continue;
                }
                seen[idx(x, y)] = true;
                out.push(idx(x, y));
                stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
            }
        }
        4 => {
            let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
            let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if inside(x, y) && (x == x0 || x == x1 || y == y0 || y == y1) {
                        out.push(idx(x, y));
                    }
                }
            }
        }
        5 => {
            let (cx, cy) = (f64::from(a.0 + b.0) / 2.0, f64::from(a.1 + b.1) / 2.0);
            let (rx, ry) = (
                (f64::from((b.0 - a.0).abs()) / 2.0).max(0.5),
                (f64::from((b.1 - a.1).abs()) / 2.0).max(0.5),
            );
            for y in a.1.min(b.1)..=a.1.max(b.1) {
                for x in a.0.min(b.0)..=a.0.max(b.0) {
                    let d = ((f64::from(x) - cx) / rx).powi(2) + ((f64::from(y) - cy) / ry).powi(2);
                    let inner = ((f64::from(x) - cx) / (rx - 1.0).max(0.1)).powi(2)
                        + ((f64::from(y) - cy) / (ry - 1.0).max(0.1)).powi(2);
                    if inside(x, y) && d <= 1.05 && (inner > 1.0 || rx < 1.5 || ry < 1.5) {
                        out.push(idx(x, y));
                    }
                }
            }
        }
        _ => {
            // Bresenham line.
            let (mut x, mut y) = a;
            let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
            let (sx, sy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
            let mut err = dx + dy;
            loop {
                if inside(x, y) {
                    out.push(idx(x, y));
                }
                if (x, y) == b {
                    break;
                }
                let e2 = 2 * err;
                if e2 >= dy {
                    err += dy;
                    x += sx;
                }
                if e2 <= dx {
                    err += dx;
                    y += sy;
                }
            }
        }
    }
    out
}

fn player_slots(
    st: &GuiState,
    ctx: &GuiContext<'_>,
    sim: &Sim,
    gx: f32,
    gy: f32,
    main_y: f32,
    hotbar_y: f32,
) -> Vec<SlotView> {
    (0..36)
        .map(|i| {
            let (x, y) = if i < 9 {
                (gx + 8.0 + i as f32 * 18.0, gy + hotbar_y)
            } else {
                let j = i - 9;
                (
                    gx + 8.0 + (j % 9) as f32 * 18.0,
                    gy + main_y + (j / 9) as f32 * 18.0,
                )
            };
            // Java's fixed slot order: the hotbar row is always slots 0..9.
            let slot = SlotRef::Inv(i);
            SlotView {
                slot,
                x,
                y,
                item: slot_item(st, ctx, sim, slot),
            }
        })
        .collect()
}

fn view(st: &GuiState, ctx: &GuiContext<'_>, sim: &Sim, slot: SlotRef, x: f32, y: f32) -> SlotView {
    SlotView {
        slot,
        x,
        y,
        item: slot_item(st, ctx, sim, slot),
    }
}

/// `ScreenInventory` armor column and 2x2 grid (shared by survival and creative).
fn armor_and_grid(
    st: &GuiState,
    ctx: &GuiContext<'_>,
    sim: &Sim,
    gx: f32,
    gy: f32,
    v: &mut Vec<SlotView>,
) {
    for k in 0..4 {
        let [ax, ay] = layout::ARMOR;
        v.push(view(
            st,
            ctx,
            sim,
            SlotRef::Armor(3 - k),
            gx + ax,
            gy + ay + k as f32 * 18.0,
        ));
    }
    for (n, &cell) in [0usize, 1, 3, 4].iter().enumerate() {
        let [cx, cy] = layout::CRAFT_2X2;
        v.push(view(
            st,
            ctx,
            sim,
            SlotRef::Craft(cell),
            gx + cx + (n % 2) as f32 * 18.0,
            gy + cy + (n / 2) as f32 * 18.0,
        ));
    }
    let [ox, oy] = layout::CRAFT_2X2_OUT;
    v.push(view(st, ctx, sim, SlotRef::CraftOut, gx + ox, gy + oy));
}

/// `SlotArmor.getItemIcon`: outline icons in empty armor slots (helmet at the top).
fn armor_outlines(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, sim: &Sim, gx: f32, gy: f32) {
    const OUTLINES: [&str; 4] = [
        "item/armor_helmet_outline.png",
        "item/armor_chestplate_outline.png",
        "item/armor_leggings_outline.png",
        "item/armor_boots_outline.png",
    ];
    let [ax, ay] = layout::ARMOR;
    for (k, rel) in OUTLINES.iter().enumerate() {
        if sim.player.armor[3 - k].is_some() {
            continue;
        }
        if let Some(sprite) = sheets::pixel_sprite(ctx.assets, rel) {
            ui.pixel_sprite(&sprite, gx + ax, gy + ay + k as f32 * 18.0, 1.0);
        }
    }
}

/// `ScreenInventory.updateOverlayButtons`: the info-overlay toggles above the panel
/// (11x11 cells, 1 px margin, from `(x, y - 10)` of the panel), each a 9x9 icon
/// from `inventory.png` at `u = 176, v = 9 + 9 * index`. Returns a clicked index.
fn overlay_toggles(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    sim: &Sim,
    gx: f32,
    gy: f32,
) -> Option<usize> {
    let creative = sim.player.creative;
    let has = |needle| creative || super::has_item_containing(sim, ctx.assets, needle);
    let mut icons = vec![];
    if has("tool_compass") {
        icons.extend([0, 1]);
    }
    if has("tool_clock") {
        icons.push(2);
    }
    if has("tool_calendar") {
        icons.extend([3, 4, 5]);
    }
    let y0 = gy - 10.0;
    let mut clicked = None;
    for (i, &k) in icons.iter().enumerate() {
        let x = gx + i as f32 * 12.0 + 1.0;
        let v = 9.0 + 9.0 * k as f32;
        let on = ctx.config.overlays[k];
        let cell = [x - 1.0, y0, 11.0, 11.0];
        let tint = if on { WHITE } else { [96, 96, 96, 255] };
        ui.sprite_uv(
            UiSprite::ContainerInventory,
            [x, y0 + 1.0, 9.0, 9.0],
            [176.0 / 256.0, v / 256.0, 185.0 / 256.0, (v + 9.0) / 256.0],
            tint,
        );
        if ui.hovered(cell) && ui.input.pressed && !ui.consumed {
            ui.consumed = true;
            clicked = Some(k);
        }
    }
    clicked
}

fn preview(ui: &mut Ui<'_>, gx: f32, gy: f32) {
    let s = ui.s;
    let (fx, fy) = (gx + 51.0, gy + 75.0);
    let (mx, my) = (ui.mouse[0], ui.mouse[1]);
    ui.list
        .player_preview(fx * s, fy * s, 30.0 * s, fx - mx, fy - 50.0 - my);
}

/// Draw a sheet region or a plain panel when the sheet atlas is unavailable.
fn sheet_or_panel(ui: &mut Ui<'_>, name: &str, src: [f32; 4], x: f32, y: f32) {
    if !ui.sheet(name, src, x, y) {
        ui.panel([x, y, src[2], src[3]]);
    }
}

impl GuiState {
    /// The open container screen (`Screen::Inventory` with `self.menu.kind`).
    pub(super) fn container(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let Some(sim) = ctx.sim else {
            self.pop();
            return;
        };
        let book = RecipeBook::shared(&sim.registry);
        self.menu.refresh(&book);
        // The inventory key opens `ScreenInventoryCreative` for creative players (see
        // `live.rs`); a plain `ScreenInventory` stays the survival layout, as in BTA.
        if self.menu.kind == MenuKind::Creative && !sim.player.creative {
            self.menu.kind = MenuKind::Player;
        }
        ui.world_scrim();
        let (lw, lh) = (ui.lw, ui.lh);
        let mut slots = vec![];
        let window = match self.menu.kind {
            MenuKind::Player => {
                let (gx, gy) = (((lw - 176.0) / 2.0).floor(), ((lh - 166.0) / 2.0).floor());
                ui.sprite_uv(
                    UiSprite::ContainerInventory,
                    [gx, gy, 176.0, 166.0],
                    CONTAINER_UV,
                    WHITE,
                );
                ui.text_flat(gx + 86.0, gy + 16.0, "Crafting", CONTAINER_TEXT);
                preview(ui, gx, gy);
                armor_and_grid(self, ctx, sim, gx, gy, &mut slots);
                armor_outlines(ui, ctx, sim, gx, gy);
                self.overlay_click = overlay_toggles(ui, ctx, sim, gx, gy).or(self.overlay_click);
                slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));
                if sim.player.creative {
                    // A creative player's `inventoryMenu` is `MenuInventoryCreative`:
                    // `ScreenInventory` draws its palette slots (no slot art) at the
                    // creative positions beside the survival panel.
                    self.creative.refresh(ctx.assets, sim);
                    let per = PALETTE_COLS * PALETTE_ROWS;
                    let first = self.creative.page * per;
                    for (i, &it) in self.creative.items.iter().skip(first).take(per).enumerate() {
                        if it.id == 0 {
                            continue;
                        }
                        slots.push(SlotView {
                            slot: SlotRef::Palette(it),
                            x: gx + 184.0 + (i % PALETTE_COLS) as f32 * 18.0,
                            y: gy + 30.0 + (i / PALETTE_COLS) as f32 * 18.0,
                            item: Some(it),
                        });
                    }
                }
                [gx, gy, 176.0, 166.0]
            }
            MenuKind::Creative => self.creative_screen(ui, ctx, sim, &mut slots, out),
            MenuKind::Workbench(_) => {
                let (gx, gy) = (((lw - 176.0) / 2.0).floor(), ((lh - 166.0) / 2.0).floor());
                ui.sprite_uv(
                    UiSprite::ContainerCrafting,
                    [gx, gy, 176.0, 166.0],
                    CONTAINER_UV,
                    WHITE,
                );
                ui.text_flat(gx + 28.0, gy + 6.0, "Crafting", CONTAINER_TEXT);
                ui.text_flat(gx + 8.0, gy + 72.0, "Inventory", CONTAINER_TEXT);
                for cell in 0..9 {
                    let [bx, by] = layout::CRAFT_3X3;
                    slots.push(view(
                        self,
                        ctx,
                        sim,
                        SlotRef::Craft(cell),
                        gx + bx + (cell % 3) as f32 * 18.0,
                        gy + by + (cell / 3) as f32 * 18.0,
                    ));
                }
                let [ox, oy] = layout::CRAFT_3X3_OUT;
                slots.push(view(self, ctx, sim, SlotRef::CraftOut, gx + ox, gy + oy));
                slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));
                [gx, gy, 176.0, 166.0]
            }
            MenuKind::Chest(_, second) => {
                let rows = if second.is_some() { 6 } else { 3 };
                let h = 114.0 + rows as f32 * 18.0;
                let (gx, gy) = (((lw - 176.0) / 2.0).floor(), ((lh - h) / 2.0).floor());
                let top = rows as f32 * 18.0 + 17.0;
                sheet_or_panel(ui, "container", [0.0, 0.0, 176.0, top], gx, gy);
                sheet_or_panel(ui, "container", [0.0, 126.0, 176.0, 96.0], gx, gy + top);
                let title = if rows == 6 { "Large chest" } else { "Chest" };
                ui.text_flat(gx + 8.0, gy + 6.0, title, CONTAINER_TEXT);
                ui.text_flat(gx + 8.0, gy + h - 96.0 + 2.0, "Inventory", CONTAINER_TEXT);
                for i in 0..rows * 9 {
                    slots.push(view(
                        self,
                        ctx,
                        sim,
                        SlotRef::Chest(i),
                        gx + 8.0 + (i % 9) as f32 * 18.0,
                        gy + 18.0 + (i / 9) as f32 * 18.0,
                    ));
                }
                let shift = (rows as f32 - 4.0) * 18.0;
                slots.extend(player_slots(
                    self,
                    ctx,
                    sim,
                    gx,
                    gy,
                    103.0 + shift,
                    161.0 + shift,
                ));
                [gx, gy, 176.0, h]
            }
            MenuKind::Furnace(p) => {
                let (gx, gy) = (((lw - 176.0) / 2.0).floor(), ((lh - 166.0) / 2.0).floor());
                sheet_or_panel(ui, "furnace", [0.0, 0.0, 176.0, 166.0], gx, gy);
                if let Some(Container::Furnace(f)) = sim.world.container(p) {
                    let burn = if f.max_burn_ticks > 0 {
                        f32::from(f.burn_ticks) / f32::from(f.max_burn_ticks)
                    } else {
                        0.0
                    };
                    draw_progress(
                        ui,
                        "furnace",
                        gx,
                        gy,
                        burn,
                        f32::from(f.cook_ticks) / 200.0,
                        [56.0, 36.0],
                        [79.0, 34.0],
                    );
                }
                let w = ui.width("Furnace");
                ui.text_flat(gx + 88.0 - w / 2.0, gy + 6.0, "Furnace", CONTAINER_TEXT);
                ui.text_flat(gx + 8.0, gy + 72.0, "Inventory", CONTAINER_TEXT);
                slots.push(view(
                    self,
                    ctx,
                    sim,
                    SlotRef::Furnace(0),
                    gx + 56.0,
                    gy + 17.0,
                ));
                slots.push(view(
                    self,
                    ctx,
                    sim,
                    SlotRef::Furnace(1),
                    gx + 56.0,
                    gy + 53.0,
                ));
                slots.push(view(
                    self,
                    ctx,
                    sim,
                    SlotRef::Furnace(2),
                    gx + 116.0,
                    gy + 35.0,
                ));
                slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));
                [gx, gy, 176.0, 166.0]
            }
            MenuKind::Machine(p, kind) => {
                let machine = tiles::machine(sim, p);
                let (h, sheet) = match kind {
                    MachineKind::Trommel => (192.0, "trommel"),
                    MachineKind::BlastFurnace => (166.0, "blastfurnace"),
                    MachineKind::Dispenser => (166.0, "dispenser"),
                };
                let (gx, gy) = (((lw - 176.0) / 2.0).floor(), ((lh - h) / 2.0).floor());
                sheet_or_panel(ui, sheet, [0.0, 0.0, 176.0, h], gx, gy);
                let title = kind.title();
                let w = ui.width(title);
                ui.text_flat(gx + 88.0 - w / 2.0, gy + 6.0, title, CONTAINER_TEXT);
                ui.text_flat(gx + 8.0, gy + h - 96.0 + 2.0, "Inventory", CONTAINER_TEXT);
                let at: &[(f32, f32)] = match kind {
                    MachineKind::BlastFurnace => {
                        &[(46.0, 17.0), (66.0, 17.0), (56.0, 53.0), (116.0, 35.0)]
                    }
                    MachineKind::Trommel => &[
                        (105.0, 30.0),
                        (85.0, 50.0),
                        (125.0, 50.0),
                        (105.0, 70.0),
                        (33.0, 50.0),
                    ],
                    MachineKind::Dispenser => &[
                        (62.0, 17.0),
                        (80.0, 17.0),
                        (98.0, 17.0),
                        (62.0, 35.0),
                        (80.0, 35.0),
                        (98.0, 35.0),
                        (62.0, 53.0),
                        (80.0, 53.0),
                        (98.0, 53.0),
                    ],
                };
                if let Some(m) = &machine {
                    match kind {
                        MachineKind::BlastFurnace => draw_progress(
                            ui,
                            sheet,
                            gx,
                            gy,
                            m.burn_fraction(),
                            m.cook_fraction(),
                            [56.0, 36.0],
                            [79.0, 34.0],
                        ),
                        MachineKind::Trommel => {
                            let l = (m.burn_fraction() * 13.0).ceil();
                            if l > 0.0 {
                                ui.sheet(
                                    sheet,
                                    [176.0, 13.0 - l, 14.0, l + 1.0],
                                    gx + 34.0,
                                    gy + 34.0 + 13.0 - l,
                                );
                            }
                            if m.active() {
                                let frame = (sim.ticks / 2 % 4) as f32;
                                ui.sheet(
                                    sheet,
                                    [176.0 + frame * 16.0, 16.0, 16.0, 16.0],
                                    gx + 105.0,
                                    gy + 50.0,
                                );
                            }
                        }
                        MachineKind::Dispenser => {}
                    }
                }
                for (i, &(x, y)) in at.iter().enumerate() {
                    slots.push(view(self, ctx, sim, SlotRef::Machine(i), gx + x, gy + y));
                }
                slots.extend(player_slots(self, ctx, sim, gx, gy, h - 82.0, h - 24.0));
                [gx, gy, 176.0, h]
            }
            MenuKind::Tile(p, TileUi::Activator) => {
                let (gx, gy) = (((lw - 176.0) / 2.0).floor(), ((lh - 166.0) / 2.0).floor());
                sheet_or_panel(ui, "activator", [0.0, 0.0, 176.0, 166.0], gx, gy);
                let title = "Activator";
                let w = ui.width(title);
                ui.text_flat(gx + 88.0 - w / 2.0, gy + 6.0, title, CONTAINER_TEXT);
                ui.text_flat(gx + 8.0, gy + 72.0, "Inventory", CONTAINER_TEXT);
                // `stackSelector`: the arrow over the slot used next.
                let sel = match sim.world.container(p) {
                    Some(Container::Activator { stack_selector, .. }) => stack_selector.min(8),
                    _ => 0,
                };
                ui.sheet(
                    "activator",
                    [180.0, 0.0, 10.0, 6.0],
                    gx + 11.0 + 18.0 * f32::from(sel),
                    gy + 27.0,
                );
                for i in 0..9 {
                    slots.push(view(
                        self,
                        ctx,
                        sim,
                        SlotRef::Tile(i),
                        gx + 8.0 + 18.0 * i as f32,
                        gy + 35.0,
                    ));
                }
                slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));
                [gx, gy, 176.0, 166.0]
            }
            MenuKind::Tile(p, TileUi::Flag) => self.flag_screen(ui, ctx, sim, p, &mut slots, out),
        };
        self.slots_ui(ui, ctx, sim, &slots, window, out);
    }

    /// `ScreenFlag` (176x192 `flag_editor.png`): the 24x16 canvas at (27, 8) in
    /// 4 px cells, the three dye slots at (129, 10 + 22 i), the seven tools at
    /// (11 + 22 i, 75) and the inventory. Left paints with the selected colour
    /// (the wheel over the canvas cycles blank/1/2/3), right erases.
    fn flag_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        sim: &Sim,
        p: bta_world::BlockPos,
        slots: &mut Vec<SlotView>,
        out: &mut Vec<Action>,
    ) -> [f32; 4] {
        let (lw, lh) = (ui.lw, ui.lh);
        let (gx, gy) = (((lw - 176.0) / 2.0).floor(), ((lh - 192.0) / 2.0).floor());
        sheet_or_panel(ui, "flag_editor", [0.0, 0.0, 176.0, 192.0], gx, gy);
        let Some(Container::Flag { pixels, colors }) = sim.world.container(p) else {
            return [gx, gy, 176.0, 192.0];
        };
        let palette = colors.map(|c| c.map(|s| tiles::dye_rgb(s.meta)));
        let (cx0, cy0) = (gx + 27.0, gy + 8.0);
        for (i, &px) in pixels.iter().enumerate() {
            let Some(rgb) = px.checked_sub(1).and_then(|k| palette[usize::from(k)]) else {
                continue;
            };
            let (x, y) = ((i as i32 % FLAG_W) as f32, (i as i32 / FLAG_W) as f32);
            ui.fill(
                [cx0 + x * 4.0, cy0 + y * 4.0, 4.0, 4.0],
                [rgb[0], rgb[1], rgb[2], 255],
            );
        }
        // Tools: dark = unavailable, grey = idle, blue = selected.
        for t in 0..7u8 {
            let r = [gx + 11.0 + 22.0 * f32::from(t), gy + 75.0, 20.0, 21.0];
            let row = if t == self.flag.tool { 2.0 } else { 1.0 };
            ui.sheet(
                "flag_editor",
                [20.0 * f32::from(t), 192.0 + 21.0 * row, 20.0, 21.0],
                r[0],
                r[1],
            );
            if ui.hovered(r) && ui.input.pressed && !ui.consumed {
                ui.consumed = true;
                ui.clicks += 1;
                self.flag.tool = t;
            }
        }
        // Selected colour slot outline.
        if self.flag.color > 0 {
            let y = gy + 10.0 + 22.0 * f32::from(self.flag.color - 1);
            ui.fill([gx + 127.0, y - 2.0, 20.0, 1.0], WHITE);
            ui.fill([gx + 127.0, y + 17.0, 20.0, 1.0], WHITE);
            ui.fill([gx + 127.0, y - 2.0, 1.0, 20.0], WHITE);
            ui.fill([gx + 146.0, y - 2.0, 1.0, 20.0], WHITE);
        }
        let canvas = [cx0, cy0, 96.0, 64.0];
        if ui.hovered(canvas) && ui.input.scroll != 0.0 {
            let d = if ui.input.scroll > 0.0 { 3 } else { 1 };
            self.flag.color = (self.flag.color + d) % 4;
        }
        let cell = |ui: &Ui<'_>| {
            (
                ((ui.mouse[0] - cx0) / 4.0).floor() as i32,
                ((ui.mouse[1] - cy0) / 4.0).floor() as i32,
            )
        };
        let shape = self.flag.tool >= 4;
        if ui.hovered(canvas) && (ui.input.pressed || ui.input.right_pressed) && !ui.consumed {
            ui.consumed = true;
            self.flag.drag = Some((cell(ui), ui.input.right_pressed));
        }
        if let Some((start, erase)) = self.flag.drag {
            let color = if erase { 0 } else { self.flag.color };
            let held = ui.input.down || ui.input.right_down;
            let at = cell(ui);
            if !shape && held {
                let cells = flag_cells(self.flag.tool, at, at, &pixels, color);
                if self.flag.tool == 3 {
                    self.flag.drag = None;
                }
                if !cells.is_empty() {
                    out.push(Action::Menu(MenuOp::PaintFlag {
                        pixels: cells,
                        color,
                    }));
                }
            } else if shape && held {
                // Preview the shape outline.
                for i in flag_cells(self.flag.tool, start, at, &pixels, color) {
                    let (x, y) = ((i as i32 % FLAG_W) as f32, (i as i32 / FLAG_W) as f32);
                    ui.fill(
                        [cx0 + x * 4.0, cy0 + y * 4.0, 4.0, 4.0],
                        [255, 255, 255, 0x80],
                    );
                }
            } else {
                if shape {
                    let cells = flag_cells(self.flag.tool, start, at, &pixels, color);
                    out.push(Action::Menu(MenuOp::PaintFlag {
                        pixels: cells,
                        color,
                    }));
                }
                self.flag.drag = None;
            }
        }
        ui.text_flat(gx + 8.0, gy + 102.0, "Inventory", CONTAINER_TEXT);
        for i in 0..3 {
            slots.push(view(
                self,
                ctx,
                sim,
                SlotRef::Tile(i),
                gx + 129.0,
                gy + 10.0 + 22.0 * i as f32,
            ));
        }
        slots.extend(player_slots(self, ctx, sim, gx, gy, 113.0, 171.0));
        [gx, gy, 176.0, 192.0]
    }

    /// `ScreenInventoryCreative` (298x166 `creative.png`): the survival half, the
    /// search box at (183, 7) with its clear button at (280, 6), the 6x6 palette at
    /// (184, 30) over the ordered catalog, and the `<` / `>` page buttons at
    /// (182, 140) / (272, 140) (Shift: `|<` / `>|`) around the `page/pages` text.
    fn creative_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        sim: &Sim,
        slots: &mut Vec<SlotView>,
        _out: &mut Vec<Action>,
    ) -> [f32; 4] {
        let (lw, lh) = (ui.lw, ui.lh);
        let (w, h) = (298.0, 166.0);
        let (gx, gy) = (((lw - w) / 2.0).floor(), ((lh - h) / 2.0).floor());
        sheet_or_panel(ui, "creative", [0.0, 0.0, w, h], gx, gy);
        ui.text_flat(gx + 86.0, gy + 16.0, "Crafting", CONTAINER_TEXT);
        preview(ui, gx, gy);
        armor_and_grid(self, ctx, sim, gx, gy, slots);
        armor_outlines(ui, ctx, sim, gx, gy);
        self.overlay_click = overlay_toggles(ui, ctx, sim, gx, gy).or(self.overlay_click);
        slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));

        // Search box.
        let field = [gx + 183.0, gy + 7.0, 96.0, 18.0];
        if ui.input.pressed && ui.hovered(field) {
            self.creative.focus = true;
            ui.consumed = true;
        } else if ui.input.pressed && !ui.hovered(field) {
            self.creative.focus = false;
        }
        let cs = &mut self.creative;
        if cs.focus {
            let before = cs.search.clone();
            for c in ui.input.text.chars() {
                if !c.is_control() && cs.search.chars().count() < SEARCH_MAX {
                    cs.search.push(c);
                }
            }
            if ui.input.backspace {
                cs.search.pop();
            }
            if before != cs.search {
                cs.page = 0;
            }
        }
        let blink = (self.title_since.elapsed().as_millis() / 300).is_multiple_of(2);
        let cs = &mut self.creative;
        let (tx, ty) = (field[0] + 4.0, field[1] + 5.0);
        if cs.search.is_empty() && !cs.focus {
            ui.text(tx, ty, "Search...", SEARCH_HINT);
        } else {
            let caret = if cs.focus && blink { "_" } else { "" };
            ui.text(tx, ty, &format!("{}{caret}", cs.search), super::BUTTON_TEXT);
        }
        let clear = [gx + 280.0, gy + 6.0, 12.0, 20.0];
        let hot = ui.hovered(clear);
        let rel = if hot {
            "gui/sprites/screen/creative/clear_highlighted.png"
        } else {
            "gui/sprites/screen/creative/clear.png"
        };
        if let Some(sprite) = sheets::pixel_sprite(ctx.assets, rel) {
            ui.pixel_sprite(&sprite, clear[0], clear[1], 1.0);
        }
        if hot && ui.input.pressed && !ui.consumed {
            ui.consumed = true;
            cs.search.clear();
            cs.page = 0;
            ui.clicks += 1;
        }

        cs.refresh(ctx.assets, sim);
        let pages = cs.pages();
        let area = [gx + 183.0, gy + 29.0, 108.0, 108.0];
        if ui.hovered(area) && ui.input.scroll != 0.0 {
            let d = -ui.input.scroll.signum() as isize;
            cs.page = (cs.page as isize + d).clamp(0, pages as isize - 1) as usize;
        }
        let per = PALETTE_COLS * PALETTE_ROWS;
        let first = cs.page * per;
        for (i, &it) in cs.items.iter().skip(first).take(per).enumerate() {
            if it.id == 0 {
                continue;
            }
            slots.push(SlotView {
                slot: SlotRef::Palette(it),
                x: gx + 184.0 + (i % PALETTE_COLS) as f32 * 18.0,
                y: gy + 30.0 + (i / PALETTE_COLS) as f32 * 18.0,
                item: Some(it),
            });
        }
        let shift = ui.input.shift;
        let (back, fwd) = if shift { ("|<", ">|") } else { ("<", ">") };
        let page = self.creative.page;
        if ui.button([gx + 182.0, gy + 140.0, 20.0, 20.0], back, page > 0) {
            self.creative.page = if shift { 0 } else { page - 1 };
        }
        if ui.button([gx + 272.0, gy + 140.0, 20.0, 20.0], fwd, page + 1 < pages) {
            self.creative.page = if shift { pages - 1 } else { page + 1 };
        }
        let label = format!("{}/{}", self.creative.page + 1, pages);
        let tw = ui.width(&label);
        ui.text_flat(
            gx + 238.0 - (tw / 2.0).floor(),
            gy + 146.0,
            &label,
            CONTAINER_TEXT,
        );
        [gx, gy, w, h]
    }

    /// Draw slot contents and turn mouse/keyboard gestures into [`MenuOp`]s.
    fn slots_ui(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        sim: &Sim,
        slots: &[SlotView],
        window: [f32; 4],
        out: &mut Vec<Action>,
    ) {
        let cursor = self.menu.cursor;
        let mut hovered: Option<SlotView> = None;
        let dragging = self.slot_drag.as_ref().is_some_and(|(_, v)| v.len() > 1);
        for sv in slots {
            let r = [sv.x - 1.0, sv.y - 1.0, 18.0, 18.0];
            let in_drag = dragging
                && self
                    .slot_drag
                    .as_ref()
                    .is_some_and(|(_, v)| v.contains(&sv.slot));
            if let Some(it) = sv.item {
                draw_stack(ui, ctx, it, sv.x, sv.y);
            }
            if ui.hovered(r) {
                hovered = Some(*sv);
            }
            if ui.hovered(r) || in_drag {
                ui.fill([sv.x, sv.y, 16.0, 16.0], [255, 255, 255, 0x80]);
            }
        }
        let menu = |op| Action::Menu(op);
        if let Some(h) = hovered {
            let press = if ui.input.pressed {
                Some(Button::Left)
            } else if ui.input.right_pressed {
                Some(Button::Right)
            } else {
                None
            };
            if let Some(button) = press
                && !ui.consumed
            {
                ui.consumed = true;
                let now = Instant::now();
                let double = button == Button::Left
                    && self
                        .last_slot_click
                        .is_some_and(|(s, t)| s == h.slot && now - t < DOUBLE_CLICK);
                let takes_drag = !matches!(
                    h.slot,
                    SlotRef::Palette(_) | SlotRef::Trash | SlotRef::CraftOut
                );
                if ui.input.shift {
                    out.push(menu(MenuOp::Click {
                        slot: h.slot,
                        button,
                        shift: true,
                    }));
                } else if cursor.is_some() && double {
                    out.push(menu(MenuOp::Gather(h.slot)));
                    self.last_slot_click = None;
                } else if cursor.is_some() && takes_drag {
                    self.slot_drag = Some((button, vec![h.slot]));
                } else {
                    out.push(menu(MenuOp::Click {
                        slot: h.slot,
                        button,
                        shift: false,
                    }));
                    self.last_slot_click = Some((h.slot, now));
                }
            }
            if ui.input.middle_pressed {
                out.push(menu(MenuOp::Click {
                    slot: h.slot,
                    button: Button::Middle,
                    shift: false,
                }));
            }
            if let Some(key) = ui.input.hotbar_key {
                out.push(menu(MenuOp::Hotbar { slot: h.slot, key }));
            }
            if ui.input.drop_key {
                out.push(menu(MenuOp::Drop {
                    slot: h.slot,
                    all: ui.input.ctrl,
                }));
            }
        }
        // Drag-distribute across slots while the button stays down.
        if let Some((button, mut v)) = self.slot_drag.take() {
            let held = match button {
                Button::Left => ui.input.down,
                _ => ui.input.right_down,
            };
            if held {
                if let Some(h) = hovered
                    && !v.contains(&h.slot)
                    && !matches!(
                        h.slot,
                        SlotRef::Palette(_) | SlotRef::Trash | SlotRef::CraftOut
                    )
                    && cursor
                        .is_some_and(|c| v.len() < usize::from(c.count) || button == Button::Left)
                {
                    v.push(h.slot);
                }
                self.slot_drag = Some((button, v));
            } else if v.len() == 1 {
                out.push(menu(MenuOp::Click {
                    slot: v[0],
                    button,
                    shift: false,
                }));
                self.last_slot_click = Some((v[0], Instant::now()));
            } else {
                out.push(menu(MenuOp::Distribute {
                    slots: v,
                    right: button == Button::Right,
                }));
            }
        }
        // Clicking outside the window throws the cursor stack.
        if (ui.input.pressed || ui.input.right_pressed)
            && hovered.is_none()
            && !ui.consumed
            && !ui.hovered(window)
            && cursor.is_some()
        {
            ui.consumed = true;
            out.push(menu(MenuOp::DropCursor {
                all: ui.input.pressed,
            }));
        }
        if let Some(c) = cursor {
            let [mx, my] = ui.mouse;
            draw_stack(ui, ctx, c, mx - 8.0, my - 8.0);
        } else if let Some(h) = hovered
            && let Some(it) = h.item
        {
            self.hover_item = Some(it);
            let mut lines = vec![stack_name(ctx.assets, it.id, it.meta)];
            let max = sim
                .registry
                .items
                .iter()
                .find(|i| i.id == it.id)
                .map_or(0, |i| i.max_damage);
            if max > 0 && it.meta > 0 {
                lines.push(format!(
                    "Durability: {}/{}",
                    i32::from(max) - i32::from(it.meta),
                    max
                ));
            }
            if matches!(h.slot, SlotRef::Palette(_)) {
                lines.push(format!("Stack of {}", max_stack(sim, it.id)));
            }
            ui.tooltip(&lines);
        }
    }
}

/// Furnace-style flame (`burn` 0..1) and arrow (`cook` 0..1) from the sheet's icons at
/// x=176: flame 14x14 at y=0, arrow 24x17 at y=14.
#[allow(clippy::too_many_arguments)]
fn draw_progress(
    ui: &mut Ui<'_>,
    sheet: &str,
    gx: f32,
    gy: f32,
    burn: f32,
    cook: f32,
    flame: [f32; 2],
    arrow: [f32; 2],
) {
    if burn > 0.0 {
        let l = (burn * 12.0).ceil().min(12.0);
        ui.sheet(
            sheet,
            [176.0, 12.0 - l, 14.0, l + 2.0],
            gx + flame[0],
            gy + flame[1] + 12.0 - l,
        );
    }
    let a = (cook.clamp(0.0, 1.0) * 24.0).floor();
    if a > 0.0 {
        ui.sheet(
            sheet,
            [176.0, 14.0, a + 1.0, 16.0],
            gx + arrow[0],
            gy + arrow[1],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_tools_cover_the_expected_cells() {
        let grid = [0u8; 384];
        assert_eq!(flag_cells(0, (3, 3), (3, 3), &grid, 1), vec![3 * 24 + 3]);
        assert_eq!(flag_cells(1, (0, 0), (0, 0), &grid, 1).len(), 4);
        assert_eq!(flag_cells(3, (0, 0), (5, 5), &grid, 1).len(), 384);
        assert!(flag_cells(3, (0, 0), (5, 5), &[1; 384], 1).is_empty());
        let rect = flag_cells(4, (2, 2), (5, 4), &grid, 1);
        assert_eq!(rect.len(), 2 * 4 + 2);
        let line = flag_cells(6, (0, 0), (23, 0), &grid, 1);
        assert_eq!(line.len(), 24);
        assert!(flag_cells(5, (0, 0), (8, 8), &grid, 1).len() > 8);
    }

    #[test]
    fn creative_catalog_has_1008_slots_and_no_mystery_names() {
        let Ok(Some(assets)) =
            crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
        else {
            return; // no prepared BTA cache on this machine
        };
        let reg = &assets.registry;
        let all = creative_palette(&assets, reg, "");
        assert_eq!(all.len(), 1008);
        assert_eq!(all.len().div_ceil(36), 28);
        for c in reg.creative_catalog.iter().flatten() {
            let name = assets
                .lang
                .item_stack_name(reg, c.id, c.meta)
                .unwrap_or(&c.display_name);
            assert!(!name.contains("Mystery"), "{} {} -> {name}", c.id, c.meta);
        }
        // Searching packs matches without gaps and is case-insensitive.
        let wool = creative_palette(&assets, reg, "wool");
        assert!(wool.len() >= 16 && wool.iter().all(|s| s.id != 0));
    }
}
