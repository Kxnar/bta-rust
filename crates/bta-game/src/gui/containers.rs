//! Container screens on the real BTA sheets: survival inventory (armor, 2x2 crafting,
//! mouse-tracking player preview), workbench, chest / large chest, furnace, blast
//! furnace, trommel, dispenser and the creative inventory (palette, search, tabs,
//! pages, delete slot). One slot-interaction routine drives every screen.

use super::menu::{Button, MenuKind, MenuOp, SlotRef, max_stack};
use super::recipes::RecipeBook;
use super::{
    Action, CONTAINER_TEXT, CONTAINER_UV, DOUBLE_CLICK, GRAY, GuiContext, GuiState, Ui, WHITE,
    draw_stack, item_name, layout, sheets,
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

/// Creative palette tabs.
pub const CREATIVE_TABS: [(&str, &str); 6] = [
    ("All", "All Items"),
    ("Blocks", "Building Blocks"),
    ("Tools", "Tools & Combat"),
    ("Redstone", "Redstone & Machines"),
    ("Nature", "Food & Nature"),
    ("Misc", "Miscellaneous"),
];

/// Creative tab (index into [`CREATIVE_TABS`], excluding "All") of an item.
pub fn creative_tab(namespace: &str, is_block: bool) -> usize {
    let n = namespace.rsplit('/').next().unwrap_or(namespace);
    let has = |keys: &[&str]| keys.iter().any(|k| n.contains(k));
    if has(&[
        "tool_",
        "armor_",
        "ammo_",
        "handcannon",
        "bow",
        "sword",
        "quiver",
        "shears",
        "flint_and",
    ]) {
        2
    } else if has(&[
        "redstone",
        "repeater",
        "piston",
        "dispenser",
        "rail",
        "lever",
        "button",
        "pressure_plate",
        "motion_sensor",
        "noteblock",
        "trapdoor",
        "door",
        "mesh",
        "trommel",
        "furnace",
        "minecart",
        "activator",
        "detector",
        "tnt",
        "conduit",
        "pumpkin_redstone",
    ]) {
        3
    } else if has(&[
        "food_",
        "seeds",
        "sapling",
        "leaves",
        "flower",
        "mushroom",
        "wheat",
        "sugarcane",
        "pumpkin",
        "cactus",
        "log_",
        "grass",
        "dirt",
        "bone",
        "egg",
        "feather",
        "spinifex",
        "deadbush",
        "algae",
        "moss",
        "lantern_firefly",
        "cherry",
        "apple",
    ]) {
        4
    } else if is_block {
        1
    } else {
        5
    }
}
const PALETTE_COLS: usize = 6;
const PALETTE_ROWS: usize = 6;

/// `CreativeMenuContents.addNaturalTypes`: the first creative page, six to a row
/// (`None` is a `newLine` gap). The remaining items follow in registry order.
const NATURAL_PAGE: [Option<&str>; 36] = [
    Some("grass"),
    Some("grass_retro"),
    Some("dirt"),
    Some("path_dirt"),
    Some("farmland_dirt"),
    Some("gravel"),
    Some("grass_scorched"),
    Some("dirt_scorched"),
    Some("dirt_scorched_rich"),
    Some("mud"),
    Some("mud_baked"),
    Some("block_clay"),
    Some("sand"),
    Some("brimsand"),
    Some("brimthaw"),
    Some("glowstone"),
    Some("sulfur"),
    None,
    Some("ice"),
    Some("permaice"),
    Some("block_snow"),
    Some("layer_snow"),
    Some("block_ash"),
    Some("layer_ash"),
    Some("brick_clay"),
    Some("stairs_brick_clay"),
    Some("slab_brick_clay"),
    Some("boneshale"),
    Some("bedrock"),
    Some("obsidian"),
    Some("magma"),
    Some("soulsand"),
    Some("soulschist"),
    Some("thermal_vent"),
    Some("ember"),
    None,
];

/// A palette gap (`CreativeMenuContents.addGap`): drawn and clicked as nothing.
const GAP: ItemStack = ItemStack {
    id: 0,
    count: 0,
    meta: 0,
};

#[derive(Clone, Debug, Default)]
pub struct CreativeState {
    pub search: String,
    pub tab: usize,
    pub page: usize,
    pub focus: bool,
    key: Option<(String, usize)>,
    pub items: Vec<ItemStack>,
}

impl CreativeState {
    /// Every placeable block item and item in id order (dyes in all 16 colours),
    /// filtered by tab and search text.
    pub fn refresh(&mut self, ctx: &GuiContext<'_>, sim: &Sim) {
        let key = (self.search.to_lowercase(), self.tab);
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let reg = &sim.registry;
        let mut items = vec![];
        for i in &reg.items {
            if i.id == 0 {
                continue;
            }
            let block = i.is_block_item || i.block_id.is_some() || i.id < 16384;
            if self.tab != 0 && creative_tab(&i.namespace_id, block) != self.tab {
                continue;
            }
            if !key.0.is_empty() && !item_name(ctx.assets, i.id).to_lowercase().contains(&key.0) {
                continue;
            }
            if i.namespace_id == "minecraft:item/dye" {
                items.extend((0..16).map(|m| ItemStack {
                    id: i.id,
                    count: 1,
                    meta: m,
                }));
            } else {
                items.push(ItemStack::new(i.id, 1));
            }
        }
        if self.tab == 0 && key.0.is_empty() {
            let id_of = |name: &str| {
                let ns = format!("minecraft:block/{name}");
                reg.items
                    .iter()
                    .find(|i| i.namespace_id == ns)
                    .map(|i| i.id)
            };
            let page: Vec<ItemStack> = NATURAL_PAGE
                .iter()
                .map(|n| n.and_then(id_of).map_or(GAP, |id| ItemStack::new(id, 1)))
                .collect();
            items.retain(|it| !page.iter().any(|p| p.id == it.id));
            items.splice(0..0, page);
        }
        self.items = items;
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
        SlotRef::Palette(s) => Some(s),
        SlotRef::Trash => None,
    }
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
            // The Sim keeps the active hotbar page in 0..9; the panel shows Java's
            // fixed slot order, so undo the save's `HotbarOffset` rotation.
            let slot = SlotRef::Inv((i + 36 - st.hotbar_offset % 36) % 36);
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
/// (11x11 cells, 1 px margin, from `(width / 2 - 88, height / 2 - 93)`), each a 9x9
/// icon from `inventory.png` at `u = 176, v = 9 + 9 * index`.
fn overlay_toggles(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, sim: &Sim) {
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
    let x0 = (ui.lw.floor() / 2.0).floor() - 88.0;
    let y0 = (ui.lh.floor() / 2.0).floor() - 93.0;
    for (i, &k) in icons.iter().enumerate() {
        let x = x0 + i as f32 * 12.0 + 1.0;
        let v = 9.0 + 9.0 * k as f32;
        ui.sprite_uv(
            UiSprite::ContainerInventory,
            [x, y0 + 1.0, 9.0, 9.0],
            [176.0 / 256.0, v / 256.0, 185.0 / 256.0, (v + 9.0) / 256.0],
            WHITE,
        );
    }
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
                overlay_toggles(ui, ctx, sim);
                slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));
                if sim.player.creative {
                    // A creative player's `inventoryMenu` is `MenuInventoryCreative`:
                    // `ScreenInventory` draws its palette slots (no slot art) at the
                    // creative positions beside the survival panel.
                    self.creative.refresh(ctx, sim);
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
        };
        self.slots_ui(ui, ctx, sim, &slots, window, out);
    }

    /// `ScreenInventoryCreative`: the survival half plus the item palette.
    fn creative_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        sim: &Sim,
        slots: &mut Vec<SlotView>,
        out: &mut Vec<Action>,
    ) -> [f32; 4] {
        let (lw, lh) = (ui.lw, ui.lh);
        let (w, h) = (298.0, 166.0);
        let mut tab_tip: Option<String> = None;
        let (gx, gy) = (((lw - w) / 2.0).floor(), ((lh - h) / 2.0).floor());
        // Tabs above the palette.
        let tab_w = (w / CREATIVE_TABS.len() as f32).floor();
        for (i, (label, full)) in CREATIVE_TABS.iter().enumerate() {
            let r = [gx + i as f32 * tab_w, gy - 14.0, tab_w - 1.0, 14.0];
            if i == self.creative.tab {
                ui.panel(r);
                let tw = ui.width(label);
                ui.text_flat(r[0] + (r[2] - tw) / 2.0, r[1] + 3.0, label, CONTAINER_TEXT);
            } else if ui.button(r, label, true) {
                self.creative.tab = i;
                self.creative.page = 0;
            }
            if ui.hovered(r) {
                tab_tip = Some(full.to_string());
            }
        }
        sheet_or_panel(ui, "creative", [0.0, 0.0, w, 168.0], gx, gy);
        preview(ui, gx, gy);
        armor_and_grid(self, ctx, sim, gx, gy, slots);
        slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));

        // Search field.
        let field = [gx + 184.0, gy + 8.0, 95.0, 17.0];
        if ui.input.pressed && ui.hovered(field) {
            self.creative.focus = true;
            ui.consumed = true;
        } else if ui.input.pressed && !ui.hovered(field) {
            self.creative.focus = false;
        }
        if self.creative.focus {
            let before = self.creative.search.clone();
            for c in ui.input.text.chars() {
                if !c.is_control() && self.creative.search.chars().count() < 32 {
                    self.creative.search.push(c);
                }
            }
            if ui.input.backspace {
                self.creative.search.pop();
            }
            if before != self.creative.search {
                self.creative.page = 0;
            }
        }
        let caret = if self.creative.focus
            && (self.title_since.elapsed().as_millis() / 300).is_multiple_of(2)
        {
            "_"
        } else {
            ""
        };
        let shown = ui.ellipsize(&format!("{}{caret}", self.creative.search), 88.0);
        if self.creative.search.is_empty() && !self.creative.focus {
            ui.text(field[0] + 3.0, field[1] + 5.0, "Search...", GRAY);
        } else {
            ui.text(field[0] + 3.0, field[1] + 5.0, &shown, WHITE);
        }
        let clear = [gx + 279.0, gy + 6.0, 12.0, 20.0];
        if !self.creative.search.is_empty() {
            ui.centered(
                clear[0] + 6.0,
                clear[1] + 6.0,
                "x",
                if ui.hovered(clear) { WHITE } else { GRAY },
            );
            if ui.input.pressed && ui.hovered(clear) {
                self.creative.search.clear();
                ui.consumed = true;
            }
        }
        self.creative.refresh(ctx, sim);
        let pages = self.creative.pages();
        let area = [gx + 183.0, gy + 29.0, 108.0, 108.0];
        if ui.hovered(area) && ui.input.scroll != 0.0 {
            let d = -ui.input.scroll.signum() as isize;
            self.creative.page =
                (self.creative.page as isize + d).clamp(0, pages as isize - 1) as usize;
        }
        let per = PALETTE_COLS * PALETTE_ROWS;
        let first = self.creative.page * per;
        for i in 0..per {
            let Some(&it) = self.creative.items.get(first + i) else {
                break;
            };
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
        // Page buttons and the delete slot between them.
        let prev = [gx + 182.0, gy + 140.0, 20.0, 20.0];
        let next = [gx + 272.0, gy + 140.0, 20.0, 20.0];
        for (r, label, d) in [(prev, "<", -1isize), (next, ">", 1)] {
            let enabled = (self.creative.page as isize + d) >= 0
                && (self.creative.page as isize + d) < pages as isize;
            let c = if !enabled {
                GRAY
            } else if ui.hovered(r) {
                super::YELLOW
            } else {
                WHITE
            };
            ui.centered(r[0] + 10.0, r[1] + 6.0, label, c);
            if enabled && ui.input.pressed && ui.hovered(r) {
                self.creative.page = (self.creative.page as isize + d) as usize;
                ui.consumed = true;
            }
        }
        let trash = [gx + 204.0, gy + 140.0, 66.0, 20.0];
        if self.menu.cursor.is_some() {
            let hot = ui.hovered(trash);
            ui.fill(
                trash,
                if hot {
                    [160, 40, 40, 200]
                } else {
                    [90, 30, 30, 160]
                },
            );
            ui.centered(trash[0] + 33.0, trash[1] + 6.0, "Delete", WHITE);
            if hot && (ui.input.pressed || ui.input.right_pressed) {
                ui.consumed = true;
                out.push(Action::Menu(MenuOp::Click {
                    slot: SlotRef::Trash,
                    button: Button::Left,
                    shift: false,
                }));
            }
        } else {
            let label = format!("{}/{}", self.creative.page + 1, pages);
            ui.centered(trash[0] + 33.0, trash[1] + 6.0, &label, CONTAINER_TEXT);
            if ui.hovered(trash) && ui.input.shift && ui.input.pressed {
                ui.consumed = true;
                out.push(Action::Menu(MenuOp::Click {
                    slot: SlotRef::Trash,
                    button: Button::Left,
                    shift: true,
                }));
            }
        }
        if let Some(t) = tab_tip
            && self.menu.cursor.is_none()
        {
            ui.tooltip(&[t]);
        }
        [gx, gy - 14.0, w, h + 14.0]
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
            let mut lines = vec![item_name(ctx.assets, it.id)];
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
    fn creative_tabs_classify_items() {
        assert_eq!(creative_tab("minecraft:item/tool_pickaxe_iron", false), 2);
        assert_eq!(creative_tab("minecraft:block/rail", true), 3);
        assert_eq!(creative_tab("minecraft:item/food_bread", false), 4);
        assert_eq!(creative_tab("minecraft:block/stone", true), 1);
        assert_eq!(creative_tab("minecraft:item/book", false), 5);
    }
}
