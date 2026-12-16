//! Container screens on the real BTA sheets: survival inventory (armor, 2x2 crafting,
//! mouse-tracking player preview), workbench, chest / large chest, furnace, blast
//! furnace, trommel, dispenser and the creative inventory (palette, search, tabs,
//! pages, delete slot). One slot-interaction routine drives every screen.

use super::machines::{self, MachineKind};
use super::menu::{
    Button, CraftAmount, DragMode, MenuKind, MenuOp, MoveAction, SlotRef, TileUi, drag_accepts,
    drag_plan, tile_slot,
};
use super::recipes::RecipeBook;
use super::widgets::{UiInput, inside};
use super::{
    Action, CONTAINER_TEXT, DOUBLE_CLICK, GuiContext, GuiState, Ui, WHITE, draw_stack, sheets,
    stack_name,
};
use bta_render::UiSprite;
use bta_world::{ItemStack, Sim, containers::Container};
use std::time::Instant;

/// `176x166` container backgrounds inside their `256x256` textures.
const CONTAINER_UV: [f32; 4] = [0.0, 0.0, 176.0 / 256.0, 166.0 / 256.0];

/// Slot item origins (top-left of the 16x16 icon) inside `inventory.png`.
mod layout {
    pub(super) const ARMOR: [f32; 2] = [8.0, 8.0];
    pub(super) const CRAFT_2X2: [f32; 2] = [88.0, 26.0];
    pub(super) const CRAFT_2X2_OUT: [f32; 2] = [144.0, 36.0];
    /// `crafting.png`: 3x3 grid and result slot.
    pub(super) const CRAFT_3X3: [f32; 2] = [30.0, 17.0];
    pub(super) const CRAFT_3X3_OUT: [f32; 2] = [124.0, 35.0];
}

/// Per-frame and gesture state of slot interaction in container screens.
#[derive(Clone, Debug, Default)]
pub(crate) struct SlotInput {
    pub(crate) controller_slots: Vec<([f32; 2], SlotRef)>,
    /// Stack under the cursor this frame (`R`/`U` guidebook lookups).
    pub(crate) hover_item: Option<ItemStack>,
    /// Inventory overlay icon clicked this frame (toggles `config.overlays[i]`).
    pub(super) overlay_click: Option<usize>,
    /// Button held and the slots painted by a drag across several slots.
    drag: Option<SlotDrag>,
    modifier_drag: Option<SlotDrag>,
    activator_drag: Option<ActivatorDrag>,
    last_click: Option<(SlotRef, Instant)>,
}

impl SlotInput {
    pub(crate) fn cancel_drag(&mut self) {
        self.last_click = None;
        self.drag = None;
        self.modifier_drag = None;
        self.activator_drag = None;
    }
}

#[derive(Clone, Debug)]
struct SlotDrag {
    button: Button,
    previous: [f32; 2],
    visited: Vec<SlotRef>,
    double: bool,
}

#[derive(Clone, Debug)]
struct ActivatorDrag {
    previous: [f32; 2],
    lock: Option<bool>,
}

impl ActivatorDrag {
    fn sweep(
        &mut self,
        mouse: [f32; 2],
        slots: &[SlotView],
        locks: &mut u16,
        toggled: &mut Vec<usize>,
    ) {
        let mut crossed = false;
        for slot in slots
            .iter()
            .filter(|slot| slot.crossed_by(self.previous, mouse))
        {
            crossed = true;
            if let SlotRef::Tile(index) = slot.slot
                && slot.item.is_none()
            {
                let mask = 1 << index;
                let lock = *locks & mask == 0;
                if *self.lock.get_or_insert(lock) == lock {
                    *locks ^= mask;
                    toggled.push(index);
                }
            }
        }
        if !crossed {
            self.lock = None;
        }
        self.previous = mouse;
    }
}

impl SlotDrag {
    fn sweep(&mut self, mouse: [f32; 2], slots: &[SlotView]) {
        for slot in slots {
            if !self.visited.contains(&slot.slot)
                && (slot.contains(mouse) || slot.crossed_by(self.previous, mouse))
            {
                self.visited.push(slot.slot);
            }
        }
        self.previous = mouse;
    }
}

fn button_down(input: &UiInput, button: Button) -> bool {
    match button {
        Button::Left => input.down,
        Button::Right => input.right_down,
        Button::Middle => input.middle_down,
    }
}

/// `ScreenContainer` for a storage minecart: centered 176x167 (`ySize = 113 + 18 * 3`).
pub(crate) fn cart_window(lw: f32, lh: f32) -> [f32; 4] {
    let h = 113.0 + 18.0 * 3.0;
    [
        ((lw - 176.0) / 2.0).floor(),
        ((lh - h) / 2.0).floor(),
        176.0,
        h,
    ]
}

/// `MenuContainer` storage slot `i` (panel-relative): `(8 + 18 col, 18 + 18 row)`.
pub(crate) fn cart_slot(i: usize) -> [f32; 2] {
    [8.0 + 18.0 * (i % 9) as f32, 18.0 + 18.0 * (i / 9) as f32]
}

/// One drawn slot: where its 16x16 icon goes and what it holds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SlotView {
    pub(crate) slot: SlotRef,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) item: Option<ItemStack>,
}

impl SlotView {
    fn contains(&self, point: [f32; 2]) -> bool {
        inside([self.x - 1.0, self.y - 1.0, 18.0, 18.0], point)
    }

    fn crossed_by(&self, from: [f32; 2], to: [f32; 2]) -> bool {
        // ScreenContainerAbstract.getHasMouseMovedOverSlot only interpolates
        // within one row or column. A diagonal jump cannot paint unseen cells.
        if from == to {
            return self.contains(to);
        }
        let [x, y] = to;
        let [px, py] = from;
        let (left, right) = (x.min(px), x.max(px));
        let (top, bottom) = (y.min(py), y.max(py));
        let (sx, sy) = (self.x - 1., self.y - 1.);
        if left >= sx && right < sx + 18. {
            top < sy + 18. && bottom > sy
        } else {
            top >= sy && bottom < sy + 18. && left < sx + 18. && right > sx
        }
    }
}

const PALETTE_COLS: usize = 6;
const PALETTE_ROWS: usize = 6;
/// `TextFieldEditor` limit of the creative search box.
pub(crate) const SEARCH_MAX: usize = 14;

/// A palette gap (`CreativeMenuContents.addGap`): empty but clickable.
const GAP: ItemStack = ItemStack::with_meta(0, 0, 0);

#[derive(Clone, Debug, Default)]
pub(crate) struct CreativeState {
    search: super::world_text::WorldText,
    pub(crate) page: usize,
    pub(crate) focus: bool,
    key: Option<String>,
    /// The palette: the ordered 1,008-slot `CreativeMenuContents` catalog (gaps
    /// kept) or, while searching, the matching stacks packed together.
    pub(crate) items: Vec<ItemStack>,
}

impl CreativeState {
    // MenuInventoryCreative retains all 36 slots on partial and empty pages.
    fn add_slots(&self, slots: &mut Vec<SlotView>, gx: f32, gy: f32) {
        let per = PALETTE_COLS * PALETTE_ROWS;
        for i in 0..per {
            let item = self
                .items
                .get(self.page * per + i)
                .copied()
                .filter(|it| it.id != 0);
            slots.push(SlotView {
                slot: SlotRef::Palette(item),
                x: gx + 184.0 + (i % PALETTE_COLS) as f32 * 18.0,
                y: gy + 30.0 + (i / PALETTE_COLS) as f32 * 18.0,
                item,
            });
        }
    }

    fn turn(&mut self, direction: isize, shift: bool, ctrl: bool) {
        let last = self.pages() - 1;
        let amount = if shift {
            last
        } else if ctrl {
            10
        } else {
            1
        };
        self.page = self
            .page
            .saturating_add_signed(direction * amount as isize)
            .min(last);
    }

    /// Rebuild [`Self::items`] from `RegistryBundle::creative_catalog` when the
    /// search text changed.
    pub(crate) fn refresh(&mut self, assets: &bta_assets::PreparedAssets, sim: &Sim) {
        let key = self.search.value.to_lowercase();
        if self.key.as_ref() == Some(&key) && !self.items.is_empty() {
            return;
        }
        self.items = creative_palette(assets, &sim.registry, &key);
        self.key = Some(key);
        self.page = self.page.min(self.pages() - 1);
    }

    pub(crate) fn pages(&self) -> usize {
        self.items
            .len()
            .div_ceil(PALETTE_COLS * PALETTE_ROWS)
            .max(1)
    }
}

/// `MenuInventoryCreative.searchPage`: the catalog in Java order with gaps, or
/// the stacks whose translated name contains `search` (lowercase) without gaps.
pub(crate) fn creative_palette(
    assets: &bta_assets::PreparedAssets,
    reg: &bta_core::registry::RegistryBundle,
    search: &str,
) -> Vec<ItemStack> {
    // Tagged entries (bucket `State`/`Charges`) keep their item Data in the
    // runtime stack, so picking one hands out that exact stack.
    let stack = ItemStack::from_creative_entry;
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
pub(crate) fn slot_item(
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
            if let MenuKind::Cart(id) = st.menu.kind {
                return sim.cart_slots(id)?.get(i).copied().flatten();
            }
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
            MenuKind::Machine(p, _) => machines::machine(sim, p)?.slots.get(i).copied().flatten(),
            _ => None,
        },
        SlotRef::Tile(i) => match st.menu.kind {
            MenuKind::Tile(p, _) => tile_slot(sim, p, i),
            _ => None,
        },
        SlotRef::Palette(s) => s,
    }
}

pub(super) fn player_slots(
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

pub(super) fn view(
    st: &GuiState,
    ctx: &GuiContext<'_>,
    sim: &Sim,
    slot: SlotRef,
    x: f32,
    y: f32,
) -> SlotView {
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
            SlotRef::Armor(k),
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
        if sim.player.armor[k].is_some() {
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
    let creative = sim.player.creative();
    let has = |needle| creative || super::hud::has_item_containing(sim, ctx.assets, needle);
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
pub(super) fn sheet_or_panel(ui: &mut Ui<'_>, name: &str, src: [f32; 4], x: f32, y: f32) {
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
        // The inventory key opens `ScreenInventoryCreative` for creative players; a
        // plain `ScreenInventory` stays the survival layout, as in BTA.
        if self.menu.kind == MenuKind::Creative && !sim.player.creative() {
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
                self.slots.overlay_click =
                    overlay_toggles(ui, ctx, sim, gx, gy).or(self.slots.overlay_click);
                slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));
                if sim.player.creative() {
                    // A creative player's `inventoryMenu` is `MenuInventoryCreative`:
                    // `ScreenInventory` draws its palette slots (no slot art) at the
                    // creative positions beside the survival panel.
                    self.creative.refresh(ctx.assets, sim);
                    self.creative.add_slots(&mut slots, gx, gy);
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
                        [gx, gy],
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
                let machine = machines::machine(sim, p);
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
                            [gx, gy],
                            m.burn_fraction(),
                            m.cook_fraction(),
                            [56.0, 36.0],
                            [79.0, 34.0],
                        ),
                        MachineKind::Trommel => {
                            let (flame, frame) = m.trommel_indicators();
                            if let Some(l) = flame {
                                ui.sheet(
                                    sheet,
                                    [176., 12. - l, 14., l + 2.],
                                    gx + 33.,
                                    gy + 45. - l,
                                );
                            }
                            ui.sheet(
                                sheet,
                                [176. + frame * 16., 16., 16., 16.],
                                gx + 105.,
                                gy + 50.,
                            );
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
                let (sel, locks) = match sim.world.container(p) {
                    Some(Container::Activator {
                        stack_selector,
                        locked_slots,
                        ..
                    }) => (stack_selector, locked_slots),
                    _ => (0, 0),
                };
                if locks & (1 << sel) == 0 {
                    ui.sheet(
                        "activator",
                        [176.0, 0.0, 18.0, 34.0],
                        gx + 7.0 + 18.0 * f32::from(sel),
                        gy + 26.0,
                    );
                }
                for i in 0..9 {
                    if locks & (1 << i) != 0 {
                        ui.fill(
                            [gx + 8.0 + 18.0 * i as f32, gy + 35.0, 16.0, 16.0],
                            [28, 28, 28, 150],
                        );
                    }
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
            MenuKind::Cart(id) => {
                let usable = sim.cart_slots(id).is_some()
                    && sim
                        .entities
                        .entity_position(id)
                        .is_some_and(|c| c.distance_squared(sim.player.position) <= 64.0);
                if !usable {
                    // The cart broke, lost its chest, unloaded or rolled out of reach.
                    out.push(Action::CloseScreen);
                    return;
                }
                let window = cart_window(lw, lh);
                let [gx, gy, _, _] = window;
                // `container.png`: the 3-row top `(0, 0, 176, 71)` and the inventory
                // `(0, 126, 176, 96)` at y + 71.
                sheet_or_panel(ui, "container", [0.0, 0.0, 176.0, 71.0], gx, gy);
                sheet_or_panel(ui, "container", [0.0, 126.0, 176.0, 96.0], gx, gy + 71.0);
                ui.text_flat(gx + 8.0, gy + 6.0, "Minecart", CONTAINER_TEXT);
                ui.text_flat(gx + 8.0, gy + 73.0, "Inventory", CONTAINER_TEXT);
                for i in 0..27 {
                    let [x, y] = cart_slot(i);
                    slots.push(view(self, ctx, sim, SlotRef::Chest(i), gx + x, gy + y));
                }
                slots.extend(player_slots(self, ctx, sim, gx, gy, 85.0, 143.0));
                window
            }
        };
        self.slots_ui(ui, ctx, sim, &slots, window, out);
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
        out: &mut Vec<Action>,
    ) -> [f32; 4] {
        let (lw, lh) = (ui.lw, ui.lh);
        let (w, h) = (298.0, 166.0);
        let (gx, gy) = (((lw - w) / 2.0).floor(), ((lh - h) / 2.0).floor());
        sheet_or_panel(ui, "creative", [0.0, 0.0, w, h], gx, gy);
        ui.text_flat(gx + 86.0, gy + 16.0, "Crafting", CONTAINER_TEXT);
        preview(ui, gx, gy);
        armor_and_grid(self, ctx, sim, gx, gy, slots);
        armor_outlines(ui, ctx, sim, gx, gy);
        self.slots.overlay_click =
            overlay_toggles(ui, ctx, sim, gx, gy).or(self.slots.overlay_click);
        slots.extend(player_slots(self, ctx, sim, gx, gy, 84.0, 142.0));

        // Search box.
        let field = [gx + 183.0, gy + 7.0, 96.0, 18.0];
        let tick = self.gui_tick();
        let cs = &mut self.creative;
        if ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed {
            let focus = ui.hovered(field);
            if focus && !cs.focus {
                cs.search.focus(tick);
            }
            cs.focus = focus;
            if focus {
                ui.consumed = true;
                if ui.input.right_pressed {
                    cs.search.set(String::new());
                    cs.page = 0;
                }
            }
        }
        for edit in &ui.input.text_edits {
            if cs.focus {
                cs.search.edit(edit, SEARCH_MAX, &mut self.chat);
                cs.page = 0;
            } else if matches!(edit,super::TextEdit::Text(s) if s=="t") {
                cs.focus = true;
                cs.search.focus(tick);
            }
        }
        if cs.focus
            && ui.input.text_edits.is_empty()
            && (!ui.input.text.is_empty() || ui.input.backspace)
        {
            cs.search.insert(&ui.input.text, SEARCH_MAX);
            if ui.input.backspace {
                cs.search.erase(false, false);
            }
            cs.page = 0;
        }
        cs.search.draw_field(
            ui,
            field,
            ctx.assets
                .lang
                .translate("gui.inventory.creative.label.search"),
            cs.focus,
            tick,
            false,
        );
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
            if ui.input.shift {
                out.push(Action::Menu(MenuOp::ClearCreative));
            } else {
                cs.search.set(String::new());
                cs.page = 0;
            }
            ui.clicks += 1;
        }

        cs.refresh(ctx.assets, sim);
        let pages = cs.pages();
        if ui.input.scroll != 0. {
            cs.turn(
                -ui.input.scroll.signum() as isize,
                ui.input.shift,
                ui.input.ctrl,
            );
        }
        cs.add_slots(slots, gx, gy);
        let shift = ui.input.shift;
        let (back, fwd) = if shift { ("|<", ">|") } else { ("<", ">") };
        let page = self.creative.page;
        if ui.button([gx + 182.0, gy + 140.0, 20.0, 20.0], back, page > 0) {
            self.creative.turn(-1, shift, ui.input.ctrl);
        }
        if ui.button([gx + 272.0, gy + 140.0, 20.0, 20.0], fwd, page + 1 < pages) {
            self.creative.turn(1, shift, ui.input.ctrl);
        }
        if ctx.config.last_creative_inventory_page != self.creative.page {
            out.push(Action::SaveCreativePage(self.creative.page));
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
        self.slots.controller_slots.clear();
        self.slots.controller_slots.extend(
            slots
                .iter()
                .map(|sv| ([(sv.x + 8.0) * ui.s, (sv.y + 8.0) * ui.s], sv.slot)),
        );
        let slot_at = |point| slots.iter().copied().find(|sv| sv.contains(point));
        let hovered = slot_at(ui.mouse);
        // Recipe and usage lookups work even while carrying a stack.
        self.slots.hover_item = hovered
            .filter(|_| inside(window, ui.mouse))
            .and_then(|h| h.item);
        let logical = |[x, y]: [f32; 2]| [x / ui.s, y / ui.s];
        let [press_shift, ctrl, alt, space] = ui.input.slot_modifiers.unwrap_or([
            ui.input.shift,
            ui.input.ctrl,
            ui.input.alt,
            ui.input.space,
        ]);
        let modified = press_shift || ctrl || alt || space || ui.input.controller_quick_move;
        let drag_enabled = ctx.config.option_switch("item_dragging", true);
        let menu = |op| Action::Menu(op);
        if ui.input.controller_craft_repeats > 0
            && let Some(h) = hovered.filter(|slot| {
                slot.item.is_some() && self.menu.kind.is_controller_craft_input(slot.slot)
            })
        {
            out.push(menu(MenuOp::RepeatCraftInput {
                slot: h.slot,
                count: ui.input.controller_craft_repeats,
            }));
        }
        let press = if ui.input.pressed {
            Some(Button::Left)
        } else if ui.input.right_pressed {
            Some(Button::Right)
        } else if ui.input.middle_pressed {
            Some(Button::Middle)
        } else {
            None
        };
        let right_start = ui.input.right_drag_start.map_or(ui.mouse, logical);
        let start = if press == Some(Button::Right) {
            right_start
        } else {
            ui.mouse
        };
        let press_point = ui.input.slot_drag_start.map_or(start, logical);
        let pressed_slot = slot_at(press_point).filter(|_| inside(window, press_point));
        if let Some(h) = hovered.filter(|_| inside(window, ui.mouse)) {
            if ui.input.sort_key {
                out.push(menu(MenuOp::Sort(h.slot)));
                ui.consumed = true;
            } else if let Some(key) = ui.input.hotbar_key {
                out.push(menu(MenuOp::Hotbar { slot: h.slot, key }));
                ui.consumed = true;
            } else if ui.input.drop_key {
                out.push(menu(MenuOp::Drop {
                    slot: h.slot,
                    all: ui.input.ctrl,
                }));
                ui.consumed = true;
            }
        }
        if let Some(button @ (Button::Left | Button::Right)) = press
            && !ui.consumed
            && drag_enabled
            && modified
        {
            self.slots.cancel_drag();
            self.slots.modifier_drag = Some(SlotDrag {
                button,
                previous: press_point,
                double: false,
                visited: pressed_slot.iter().map(|h| h.slot).collect(),
            });
        }
        if let MenuKind::Tile(pos, TileUi::Activator) = self.menu.kind
            && let Some(Container::Activator { locked_slots, .. }) = sim.world.container(pos)
            && cursor.is_none()
            && drag_enabled
        {
            let mut locks = locked_slots;
            let mut toggled = Vec::new();
            if press == Some(Button::Right)
                && !ui.consumed
                && !modified
                && self.slots.drag.is_none()
                && slot_at(right_start).is_none_or(|slot| slot.item.is_none())
            {
                self.slots.activator_drag = Some(ActivatorDrag {
                    previous: right_start,
                    lock: None,
                });
                ui.consumed = true;
                if let Some(drag) = &mut self.slots.activator_drag {
                    drag.sweep(right_start, slots, &mut locks, &mut toggled);
                }
            }
            if let Some(drag) = &mut self.slots.activator_drag {
                for &point in &ui.input.right_drag_path {
                    drag.sweep(logical(point), slots, &mut locks, &mut toggled);
                }
                if ui.input.right_down {
                    drag.sweep(ui.mouse, slots, &mut locks, &mut toggled);
                }
            }
            if !toggled.is_empty() {
                ui.clicks += toggled.len() as u32;
                out.push(menu(MenuOp::ActivatorLocks(toggled)));
            }
        }
        if !ui.input.right_down {
            self.slots.activator_drag = None;
        }
        // ScreenContainerAbstract.clickInventory is shared by presses, releases
        // and each occupied slot touched during a modifier drag.
        let click = |slot, button, [shift, ctrl, alt, space]: [bool; 4]| {
            if let SlotRef::Palette(stack) = slot {
                return MenuOp::PaletteClick {
                    stack,
                    button,
                    shift,
                    ctrl,
                };
            }
            if button != Button::Middle {
                if alt
                    && sim.player.creative()
                    && matches!(self.menu.kind, MenuKind::Creative | MenuKind::Player)
                {
                    return MenuOp::DeleteCreative(slot);
                }
                if slot == SlotRef::CraftOut {
                    if let Some(amount) = CraftAmount::modifiers(
                        shift,
                        ctrl,
                        ctx.config.option_switch("swap_crafting_buttons", false),
                    ) {
                        return MenuOp::Craft(amount);
                    }
                } else if let Some(action) = MoveAction::from_modifiers(shift, ctrl, alt, space) {
                    if action == MoveAction::Stack && !alt {
                        return MenuOp::Click {
                            slot,
                            button,
                            shift: true,
                        };
                    }
                    return MenuOp::Move { slot, action, alt };
                }
            }
            MenuOp::Click {
                slot,
                button,
                shift: false,
            }
        };
        let modifiers = [
            press_shift || ui.input.controller_quick_move,
            ctrl,
            alt,
            space,
        ];
        if let Some(button) = press
            && !ui.consumed
        {
            let now = Instant::now();
            let double = drag_enabled
                && !modified
                && button == Button::Left
                && cursor.is_some()
                && pressed_slot.is_some_and(|h| {
                    !matches!(h.slot, SlotRef::Palette(_) | SlotRef::CraftOut)
                        && self
                            .slots
                            .last_click
                            .is_some_and(|(s, t)| s == h.slot && now - t < DOUBLE_CLICK)
                });
            if button == Button::Left {
                self.slots.last_click = pressed_slot
                    .filter(|_| drag_enabled && !modified && cursor.is_none())
                    .map(|h| (h.slot, now));
            }
            if button == Button::Right
                && sim.player.creative()
                && cursor.is_some_and(|s| s.id == bta_world::ids::NBT_WAND)
                && let Some(h) = pressed_slot
                && !matches!(h.slot, SlotRef::Palette(_) | SlotRef::CraftOut)
            {
                out.push(menu(MenuOp::Click {
                    slot: h.slot,
                    button,
                    shift: false,
                }));
            } else if drag_enabled && !modified && cursor.is_some() {
                self.slots.drag = Some(SlotDrag {
                    button,
                    previous: press_point,
                    visited: vec![],
                    double,
                });
            } else if let Some(h) = pressed_slot {
                out.push(menu(click(h.slot, button, modifiers)));
            } else if !inside(window, press_point) && cursor.is_some() && button != Button::Middle {
                out.push(menu(MenuOp::DropCursor {
                    all: button == Button::Left,
                }));
            }
        }
        if let Some(drag) = &mut self.slots.modifier_drag {
            let previous = drag.visited.len();
            for &point in &ui.input.slot_drag_path {
                drag.sweep(logical(point), slots);
            }
            if button_down(ui.input, drag.button) {
                drag.sweep(ui.mouse, slots);
            }
            for &slot in &drag.visited[previous..] {
                if slots.iter().any(|sv| sv.slot == slot && sv.item.is_some()) {
                    out.push(menu(click(slot, drag.button, modifiers)));
                }
            }
            if !drag_enabled || !button_down(ui.input, drag.button) {
                self.slots.modifier_drag = None;
            }
        }
        if let Some(mut drag) = self.slots.drag.take()
            && let Some(stack) = cursor
        {
            let button = drag.button;
            let mode = DragMode::of(button, sim.player.creative());
            for &point in &ui.input.slot_drag_path {
                drag.sweep(logical(point), slots);
            }
            drag.sweep(ui.mouse, slots);
            drag.visited.retain(|slot| {
                slots.iter().any(|sv| {
                    sv.slot == *slot && drag_accepts(self.menu.kind, sim, *slot, stack, sv.item)
                })
            });
            if mode != DragMode::Creative {
                drag.visited.truncate(usize::from(stack.count));
            }
            if button_down(ui.input, button) {
                self.slots.drag = Some(drag);
            } else if drag.double
                && let Some(h) = hovered
                && !matches!(h.slot, SlotRef::Palette(_) | SlotRef::CraftOut)
            {
                out.push(menu(MenuOp::Gather(h.slot)));
            } else if drag.visited.len() > 1 {
                out.push(menu(MenuOp::Distribute {
                    slots: drag.visited,
                    mode,
                }));
            } else if let Some(h) = hovered.filter(|_| inside(window, ui.mouse)) {
                out.push(menu(click(h.slot, button, modifiers)));
            } else if !inside(window, ui.mouse) {
                out.push(menu(MenuOp::DropCursor {
                    all: button != Button::Right,
                }));
            }
        }
        let mut cursor_preview = cursor;
        let mut preview = Vec::new();
        if let Some(SlotDrag {
            button,
            visited: dragged,
            ..
        }) = &self.slots.drag
            && dragged.len() > 1
            && let Some(stack) = cursor
        {
            let contents: Vec<_> = dragged
                .iter()
                .filter_map(|slot| {
                    slots
                        .iter()
                        .find(|sv| sv.slot == *slot)
                        .map(|sv| (*slot, sv.item))
                })
                .collect();
            let mode = DragMode::of(*button, sim.player.creative());
            let (items, remainder) = drag_plan(self.menu.kind, sim, stack, &contents, mode);
            preview = items;
            cursor_preview = Some(ItemStack {
                count: if mode == DragMode::Creative {
                    1
                } else {
                    remainder.map_or(0, |v| v.count)
                },
                ..stack
            });
        }
        for sv in slots {
            if let Some((_, item)) = preview.iter().find(|(slot, _)| *slot == sv.slot) {
                ui.fill([sv.x, sv.y, 16., 16.], [255, 255, 255, 128]);
                draw_stack(ui, ctx, *item, sv.x, sv.y);
            } else {
                if let Some(item) = sv.item {
                    draw_stack(ui, ctx, item, sv.x, sv.y);
                }
                // Palette cells can share a SlotRef, including every empty search result.
                if sv.contains(ui.mouse) {
                    ui.fill([sv.x, sv.y, 16., 16.], [255, 255, 255, 128]);
                }
            }
        }
        if let Some(c) = cursor_preview {
            let [mx, my] = ui.mouse;
            draw_stack(ui, ctx, c, mx - 8.0, my - 8.0);
        } else if let Some(h) = hovered
            && let Some(it) = h.item
        {
            let settings = super::options::tooltip_settings(ctx.config, &ctx.assets.lang);
            let keys = ModifierKeys {
                description: ui.input.description,
                shift: ui.input.shift,
                ctrl: ui.input.ctrl,
            };
            let text = stack_tooltip(
                ctx.assets,
                it,
                &it.item_data(),
                &settings,
                h.slot == SlotRef::CraftOut,
                keys,
            );
            // `ScreenContainerAbstract.render`: `tooltipElement.render(str, mx, my, 8, -8)`.
            ui.item_tooltip(&text, 8.0, -8.0);
        }
    }
}

/// Modifier state `TooltipElement.getTooltipText` reads.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ModifierKeys {
    /// `KEY_DESCRIPTION.isPressed()` (the rebindable `description` action).
    pub(crate) description: bool,
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
}

/// What `TooltipElement.getTooltipText` reads from an `ItemStack`.
#[derive(Clone, Debug, Default)]
pub(crate) struct TooltipItem<'a> {
    /// `Item.getTranslatedName(stack)`.
    pub(crate) name: &'a str,
    /// `getItemDescription()`: the translated `<item key>.desc`.
    pub(crate) description: &'a str,
    /// `getItem().namespaceID`.
    pub(crate) namespace_id: &'a str,
    /// `getItemKey()`.
    pub(crate) item_key: &'a str,
    pub(crate) id: u16,
    /// `getMetadata()` (native `Damage`).
    pub(crate) metadata: i16,
    /// `getMaxDamage()` when `isItemStackDamageable()`.
    pub(crate) max_damage: Option<i32>,
    /// `getData()`: the item tag.
    pub(crate) data: Option<&'a bta_core::nbt::Compound>,
}

/// `TextFormatting` codes (BTA's palette: `0` white, `2` magenta, `7` gray,
/// `8` light gray, `o` italic, `r` reset).
const FMT_CODES: &[u8] = b"0123456789abcdefklmnopr+-";
fn fmt(id: usize) -> String {
    format!(
        "\u{a7}{}",
        FMT_CODES.get(id).copied().unwrap_or(b'0') as char
    )
}
const RESET: &str = "\u{a7}r";
const MAGENTA: &str = "\u{a7}2";
const ITALIC: &str = "\u{a7}o";
const GRAY: &str = "\u{a7}7";
const LIGHT_GRAY: &str = "\u{a7}8";

/// `TooltipElement.getTooltipText(stack, DescriptionPromptEnum.showDescription(), slot)`
/// for a discovered stack: `getDisplayColor`/`getDisplayName` (an `overrideName`
/// is italic), the magenta bullet (or `+NBT` with debug info) for a
/// `tileEntityData` tag, then with `SHOW_ITEM_DEBUG_INFO` the `#id:meta`,
/// namespace and key lines and durability, the wrapped description or the
/// `gui.tooltip.prompt.description` prompt, the crafting hints of a result slot
/// (Shift/Ctrl swapped by `SWAP_CRAFTING_BUTTONS`) and the debug tag count.
pub(crate) fn tooltip_text(
    item: &TooltipItem<'_>,
    settings: &super::options::TooltipSettings,
    result: bool,
    keys: ModifierKeys,
) -> String {
    let ModifierKeys {
        description,
        mut shift,
        mut ctrl,
    } = keys;
    let debug = settings.debug;
    let mut show_description = settings.descriptions == 2 || description;
    if result {
        show_description = false;
        if settings.swap_crafting {
            std::mem::swap(&mut shift, &mut ctrl);
        }
    }
    let data = item.data;
    let flag = |k: &str| {
        data.and_then(|d| d.get(k))
            .is_some_and(|v| matches!(v, bta_core::nbt::NbtTag::Byte(1)))
    };
    let color = if flag("overrideColor") {
        match data.and_then(|d| d.get("color")) {
            Some(bta_core::nbt::NbtTag::Byte(c)) => *c as u8 as usize,
            _ => 0,
        }
    } else {
        0
    };
    let name = match data.and_then(|d| d.get("name")) {
        Some(bta_core::nbt::NbtTag::String(n)) if flag("overrideName") => format!("{ITALIC}{n}"),
        _ => item.name.to_string(),
    };
    let mut text = format!("{}{name}{RESET}", fmt(color));
    if data.is_some_and(|d| d.contains_key("tileEntityData")) {
        if debug {
            text.push_str(&format!(" {MAGENTA}{ITALIC}+NBT{RESET}{}", fmt(color)));
        } else {
            text.push_str(&format!(" {MAGENTA}\u{2022}{RESET}"));
        }
    }
    if debug {
        text.push_str(&format!(" #{}:{}", item.id, item.metadata));
        text.push_str(&format!("\n{LIGHT_GRAY}{}", item.namespace_id));
        text.push_str(&format!("\n{LIGHT_GRAY}{}", item.item_key));
        if let Some(max) = item.max_damage {
            let remaining = max - i32::from(item.metadata);
            text.push_str(&format!("\n{LIGHT_GRAY}{} / {}", remaining + 1, max + 1));
        }
    }
    if show_description {
        text.push('\n');
        text.push_str(&format_description(item.description));
    } else if !result && settings.descriptions != 0 {
        text.push('\n');
        text.push_str(&format_description(&settings.prompt));
    }
    if result {
        if shift && !ctrl {
            text.push_str(&format!("\n{LIGHT_GRAY}Craft Stack"));
        } else if ctrl && !shift {
            text.push_str(&format!("\n{LIGHT_GRAY}Craft Once"));
        } else if ctrl {
            text.push_str(&format!("\n{LIGHT_GRAY}Craft All"));
        }
    }
    if debug && let Some(d) = data.filter(|d| !d.is_empty()) {
        if ctrl && let Some(expanded) = expanded_stack_data(d) {
            text.push('\n');
            text.push_str(&expanded);
        } else {
            let n = d.len();
            let word = if n == 1 { " Tag" } else { " Tags" };
            text.push_str(&format!("\n{GRAY}{n}{word} <CTRL>"));
        }
    }
    text
}

/// Inline compounds emitted by `NBTFormatHelper` for the native tags that the
/// runtime stack carries. Java's bucket compound iterates State before Charges.
fn expanded_stack_data(data: &bta_core::nbt::Compound) -> Option<String> {
    use bta_core::nbt::NbtTag::{Int, String as NbtString};
    let fields = match (data.get("State"), data.get("Charges"), data.get("Color")) {
        (Some(NbtString(state)), Some(Int(charges)), None) if data.len() == 2 => {
            format!(
                "{MAGENTA}State{GRAY}: {LIGHT_GRAY}\"{state}\"{GRAY}; {MAGENTA}Charges{GRAY}: {LIGHT_GRAY}{charges}{GRAY};"
            )
        }
        (None, None, Some(Int(color))) if data.len() == 1 => {
            format!("{MAGENTA}Color{GRAY}: {LIGHT_GRAY}{color}{GRAY};")
        }
        _ => return None,
    };
    Some(format!("{MAGENTA}Tag{GRAY}: {GRAY}{{ {fields} {GRAY}}}"))
}

/// [`tooltip_text`] for a runtime stack: the name and key follow the stack's
/// identity (a filled bucket's `.<state>` key), the description is the JAR's
/// `<item key>.desc` (Java's `translateKey` falls back to the raw key) and
/// `data` is the item tag the stack carries.
pub(crate) fn stack_tooltip(
    assets: &bta_assets::PreparedAssets,
    it: ItemStack,
    data: &bta_core::nbt::Compound,
    settings: &super::options::TooltipSettings,
    result: bool,
    keys: ModifierKeys,
) -> String {
    let name = stack_name(assets, it);
    let key = super::widgets::stack_key(assets, it).map(|(k, _)| k);
    let description = key
        .as_deref()
        .map(|k| assets.lang.translate(&format!("{k}.desc")).to_string())
        .unwrap_or_default();
    let def = assets.registry.items.iter().find(|i| i.id == it.id);
    tooltip_text(
        &TooltipItem {
            name: &name,
            description: &description,
            namespace_id: def.map_or("", |d| d.namespace_id.as_str()),
            item_key: key.as_deref().unwrap_or(""),
            id: it.id,
            metadata: it.native_damage(),
            max_damage: def
                .filter(|d| d.max_damage > 0)
                .map(|d| i32::from(d.max_damage)),
            data: Some(data),
        },
        settings,
        result,
        keys,
    )
}

/// `TooltipElement.formatDescription`: light gray (`\u{a7}8`), wrapping at the
/// first space after more than 16 non-space characters.
fn format_description(description: &str) -> String {
    let mut out = String::from("\u{a7}8");
    let mut len = 0;
    for c in description.chars() {
        if c == ' ' {
            if len > 16 {
                len = 0;
                out.push_str("\n\u{a7}8");
                continue;
            }
            out.push(c);
            continue;
        }
        len += 1;
        out.push(c);
    }
    out
}

/// Furnace-style flame (`burn` 0..1) and arrow (`cook` 0..1) from the sheet's icons at
/// x=176: flame 14x14 at y=0, arrow 24x17 at y=14.
fn draw_progress(
    ui: &mut Ui<'_>,
    sheet: &str,
    [gx, gy]: [f32; 2],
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
    fn container_activator_drag_and_cart_shift_click() {
        {
            use bta_world::{BlockPos, World, WorldType};
            let mut sim = Sim::new(World::new(1, WorldType::Empty)).unwrap();
            let pos = BlockPos { x: 1, y: 8, z: 1 };
            sim.world.set_block(pos, bta_world::ids::ACTIVATOR, 0);
            let mut slots = [None; 9];
            slots[2] = Some(ItemStack::new(1, 1));
            sim.world.set_container(
                pos,
                Container::Activator {
                    slots,
                    stack_selector: 0,
                    locked_slots: 2,
                },
            );
            let mut menu_state = super::super::menu::MenuState::default();
            menu_state.kind = MenuKind::Tile(pos, TileUi::Activator);
            let book = RecipeBook::build(&sim.registry);
            let mut drag = ActivatorDrag {
                previous: [16., 43.],
                lock: None,
            };
            let geometry = slots
                .into_iter()
                .enumerate()
                .map(|(i, item)| SlotView {
                    slot: SlotRef::Tile(i),
                    x: 8. + 18. * i as f32,
                    y: 35.,
                    item,
                })
                .collect::<Vec<_>>();
            for (pointer, expected) in [
                ([16., 43.], 3),
                ([88., 43.], 27),
                ([52., 43.], 27),
                ([90., 72.], 27),
                ([91., 72.], 27),
                ([88., 43.], 11),
                ([88., 43.], 11),
                ([16., 43.], 0),
            ] {
                let Some(Container::Activator { locked_slots, .. }) = sim.world.container(pos)
                else {
                    panic!("missing activator");
                };
                let mut mask = locked_slots;
                let mut toggled = Vec::new();
                drag.sweep(pointer, &geometry, &mut mask, &mut toggled);
                super::super::menu::apply(
                    &mut menu_state,
                    MenuOp::ActivatorLocks(toggled),
                    &mut sim,
                    &book,
                );
                assert_eq!(
                    sim.world.container(pos),
                    Some(Container::Activator {
                        slots,
                        stack_selector: 2,
                        locked_slots: expected,
                    }),
                    "pointer at {pointer:?}"
                );
            }
        }
        {
            let Some(assets) =
                crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                    .unwrap()
            else {
                return;
            };
            let mut sim = Sim::with_registry(
                bta_world::World::new(1, bta_world::WorldType::Empty),
                std::sync::Arc::new(assets.registry.clone()),
            )
            .unwrap();
            sim.inventory.slots.fill(None);
            let cart = sim.spawn_storage_minecart(glam::DVec3::ZERO);
            let stack = Some(ItemStack::new(4, 5));
            let mut contents = [None; 27];
            contents[..3].fill(stack);
            assert!(sim.set_cart_slots(cart, contents));
            let book = RecipeBook::shared(&sim.registry);
            let mut state = GuiState::default();
            state.menu.kind = MenuKind::Cart(cart);
            state.push(super::super::Screen::Inventory);
            let mut config = crate::config::GameConfig {
                gui_scale: 1,
                ..Default::default()
            };
            let [gx, gy, _, _] = cart_window(320., 240.);
            let mut frame = |input, sim: &mut Sim, state: &mut GuiState| {
                let mut ctx = GuiContext {
                    config: &mut config,
                    sim: Some(sim),
                    third_person: false,
                    assets: &assets,
                    subtitles: &[],
                    controllers: &[],
                    icon: &|_, _| 0,
                    measure: &|_| 0.,
                    info: &super::super::SystemInfo::default(),
                    debug: None,
                    preparing: false,
                };
                let mut list = bta_render::UiDrawList::new();
                for action in state.draw(&mut list, 320., 240., &input, &mut ctx) {
                    if let Action::Menu(op) = action {
                        super::super::menu::apply(&mut state.menu, op, sim, &book);
                    }
                }
            };
            let mut input = UiInput {
                mouse: [gx + 16., gy + 26.],
                pressed: true,
                down: true,
                shift: true,
                ..Default::default()
            };
            frame(input.clone(), &mut sim, &mut state);
            assert_eq!(sim.cart_slots(cart).unwrap()[..3], [None, stack, stack]);
            input.end_frame();
            input.mouse[0] += 36.;
            frame(input.clone(), &mut sim, &mut state);
            assert_eq!(sim.cart_slots(cart).unwrap()[..3], [None; 3]);
            assert_eq!(sim.inventory.slots[8], Some(ItemStack::new(4, 15)));

            // Re-entering a visited slot does not move a stack added during the hold.
            contents[..3].fill(None);
            contents[0] = stack;
            assert!(sim.set_cart_slots(cart, contents));
            input.mouse[0] -= 36.;
            frame(input.clone(), &mut sim, &mut state);
            assert_eq!(sim.cart_slots(cart).unwrap()[0], stack);
            input.down = false;
            input.released = true;
            frame(input.clone(), &mut sim, &mut state);

            // A fresh Shift-right drag transfers in the other direction.
            sim.inventory.slots[0] = stack;
            sim.inventory.slots[1] = stack;
            input.end_frame();
            input.mouse = [gx + 16., gy + 151.];
            input.right_pressed = true;
            input.right_down = true;
            frame(input.clone(), &mut sim, &mut state);
            assert_eq!(sim.inventory.slots[0], None);
            input.end_frame();
            input.mouse[0] += 18.;
            frame(input.clone(), &mut sim, &mut state);
            assert_eq!(sim.inventory.slots[1], None);
            assert_eq!(
                sim.cart_slots(cart).unwrap()[0],
                Some(ItemStack::new(4, 15))
            );

            // A complete gesture can arrive between redraws. Preserve the initial
            // click, the diagonal intermediate slot, and the turn before release.
            contents.fill(None);
            for i in [0, 10, 20, 21, 22] {
                contents[i] = stack;
            }
            assert!(sim.set_cart_slots(cart, contents));
            input.end_frame();
            input.right_down = false;
            input.pressed = true;
            input.released = true;
            input.slot_drag_start = Some([gx + 16., gy + 26.]);
            input.slot_drag_path = vec![
                [gx + 34., gy + 44.],
                [gx + 52., gy + 62.],
                [gx + 70., gy + 62.],
            ];
            input.mouse = [gx + 88., gy + 62.];
            frame(input, &mut sim, &mut state);
            let remaining = sim.cart_slots(cart).unwrap();
            for i in [0, 10, 20, 21] {
                assert_eq!(remaining[i], None, "slot {i} was crossed before release");
            }
            assert_eq!(remaining[22], stack);

            sim.player.set_creative(true);
            sim.inventory.slots.fill(None);
            state.menu.kind = MenuKind::Creative;
            state.creative.search.set("statu".into());
            let hotbar = [27., 187.];
            let gap = [257., 119.];
            let at = |mouse| UiInput {
                mouse,
                ..Default::default()
            };
            for right in [false, true] {
                sim.inventory.slots[0] = stack;
                frame(
                    UiInput {
                        pressed: true,
                        ..at(hotbar)
                    },
                    &mut sim,
                    &mut state,
                );
                assert_eq!(state.menu.cursor, stack);
                assert_eq!(sim.inventory.slots[0], None);
                let mut press = at(gap);
                press.pressed = !right;
                press.down = !right;
                press.right_pressed = right;
                press.right_down = right;
                frame(press, &mut sim, &mut state);
                assert_eq!(state.menu.cursor, stack);
                frame(at(gap), &mut sim, &mut state);
                assert_eq!(state.menu.cursor, None);
                assert!(sim.inventory.slots.iter().all(Option::is_none));
            }
            sim.inventory.slots[..3].fill(stack);
            let mut clone = at(hotbar);
            clone.middle_pressed = true;
            frame(clone, &mut sim, &mut state);
            assert_eq!(state.menu.cursor, Some(ItemStack::new(4, 64)));
            let mut sweep = at([63., 187.]);
            sweep.pressed = true;
            sweep.alt = true;
            sweep.slot_drag_start = Some(hotbar);
            sweep.slot_drag_path = vec![sweep.mouse];
            frame(sweep, &mut sim, &mut state);
            assert_eq!(sim.inventory.slots[..3], [None; 3]);
            assert_eq!(state.menu.cursor, Some(ItemStack::new(4, 64)));
            let mut clear = at(gap);
            clear.ctrl = true;
            clear.pressed = true;
            frame(clear, &mut sim, &mut state);
            assert_eq!(state.menu.cursor, None);
            let mut swap = at([203., 75.]);
            swap.hotbar_key = Some(8);
            frame(swap, &mut sim, &mut state);
            assert_eq!(
                sim.inventory.slots[8],
                state.creative.items.first().copied()
            );
            assert!(sim.inventory.slots[8].is_some());
            state.menu.cursor = Some(ItemStack::new(4, 6));
            let mut spread = at([63., 187.]);
            spread.pressed = true;
            spread.slot_drag_start = Some(hotbar);
            spread.slot_drag_path.push(spread.mouse);
            frame(spread, &mut sim, &mut state);
            assert_eq!(sim.inventory.slots[..3], [Some(ItemStack::new(4, 2)); 3]);
            assert_eq!(state.menu.cursor, None);
            let mut single = at([63., 187.]);
            single.pressed = true;
            single.ctrl = true;
            single.slot_drag_start = Some(hotbar);
            single.slot_drag_path = vec![single.mouse, hotbar];
            frame(single, &mut sim, &mut state);
            assert_eq!(sim.inventory.slots[..3], [Some(ItemStack::new(4, 1)); 3]);
            assert_eq!(sim.inventory.slots[9], Some(ItemStack::new(4, 3)));
            let mut pickup = at(hotbar);
            pickup.pressed = true;
            frame(pickup.clone(), &mut sim, &mut state);
            frame(pickup, &mut sim, &mut state);
            assert_eq!(state.menu.cursor, Some(ItemStack::new(4, 6)));
            state.menu.cursor = None;
            sim.inventory.slots[0] = stack;
            for (ctrl, expected) in [(false, Some(ItemStack::new(4, 4))), (true, None)] {
                let mut drop = at(hotbar);
                drop.drop_key = true;
                drop.ctrl = ctrl;
                frame(drop, &mut sim, &mut state);
                assert_eq!(sim.inventory.slots[0], expected);
            }
        }
    }

    fn tooltip_lines(
        name: &str,
        description: &str,
        result: bool,
        shift: bool,
        ctrl: bool,
    ) -> Vec<String> {
        let settings = super::super::options::TooltipSettings {
            descriptions: 1,
            debug: false,
            swap_crafting: false,
            prompt: "LCONTROL: Show more...".into(),
        };
        tooltip_text(
            &TooltipItem {
                name,
                description,
                ..Default::default()
            },
            &settings,
            result,
            ModifierKeys {
                description: ctrl,
                shift,
                ctrl,
            },
        )
        .lines()
        .map(str::to_owned)
        .collect()
    }

    #[test]
    fn container_tooltips_and_creative_catalog() {
        {
            let mut catalog = CreativeState {
                items: vec![GAP; 21 * PALETTE_COLS * PALETTE_ROWS + 1],
                ..Default::default()
            };
            for page in [0, 21] {
                catalog.page = page;
                let mut slots = Vec::new();
                catalog.add_slots(&mut slots, 0., 0.);
                assert_eq!(slots.len(), 36);
                assert!(
                    slots
                        .iter()
                        .all(|sv| sv.slot == SlotRef::Palette(None) && sv.item.is_none())
                );
                assert!(slots[35].contains([282., 128.]));
                assert!(!slots[35].contains([291., 128.]));
            }
            catalog.page = 0;
            // ScreenInventoryCreative.scroll handles Shift before Control.
            for (direction, shift, ctrl, page) in [
                (1, false, false, 1),
                (1, false, true, 11),
                (1, true, true, 21),
                (-1, false, true, 11),
                (-1, true, false, 0),
                (-1, false, true, 0),
            ] {
                catalog.turn(direction, shift, ctrl);
                assert_eq!(catalog.page, page);
            }
        }
        {
            assert_eq!(
                tooltip_lines("Stone", "A block of solid stone.", false, false, false),
                vec!["§0Stone§r", "\u{a7}8LCONTROL: Show more..."]
            );
            assert_eq!(
                tooltip_lines("Stone", "A block of solid stone.", false, false, true),
                vec!["§0Stone§r", "\u{a7}8A block of solid stone."]
            );
            assert_eq!(
                format_description("aaaaaaaaaaaaaaaaa bb cc"),
                "\u{a7}8aaaaaaaaaaaaaaaaa\n\u{a7}8bb cc"
            );
            assert_eq!(
                tooltip_lines("Torch", "", true, false, false),
                vec!["§0Torch§r"]
            );
            assert_eq!(
                tooltip_lines("Torch", "", true, true, true),
                vec!["§0Torch§r", "\u{a7}8Craft All"]
            );
        }
        {
            let Some(assets) =
                crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                    .unwrap()
            else {
                return;
            };
            let settings = super::super::options::TooltipSettings {
                descriptions: 0,
                debug: true,
                swap_crafting: false,
                prompt: String::new(),
            };
            let mut tested = 0;
            for entry in assets
                .registry
                .creative_catalog
                .iter()
                .flatten()
                .filter(|e| !e.nbt.is_empty())
            {
                let stack = ItemStack::from_creative_entry(entry);
                let (_, exported) = bta_core::nbt::read_named_root(entry.nbt.as_slice()).unwrap();
                let data = stack.item_data();
                assert_eq!(exported.as_compound(), Some(&data));
                assert_eq!(stack.native_damage(), entry.meta);
                let name = assets
                    .lang
                    .translate(&format!("{}.name", entry.item_key))
                    .to_string();
                let text = stack_tooltip(
                    &assets,
                    stack,
                    &data,
                    &settings,
                    false,
                    ModifierKeys::default(),
                );
                assert_eq!(
                    text.lines().next().unwrap(),
                    format!("§0{name}§r #{}:{}", entry.id, entry.meta)
                );
                assert!(text.ends_with("§72 Tags <CTRL>"));
                let expanded = stack_tooltip(
                    &assets,
                    stack,
                    &data,
                    &settings,
                    false,
                    ModifierKeys {
                        ctrl: true,
                        ..Default::default()
                    },
                );
                let state = exported.get_string("State").unwrap();
                let charges = exported.get_int("Charges").unwrap();
                assert!(expanded.ends_with(&format!(
                    "§2Tag§7: §7{{ §2State§7: §8\"{state}\"§7; §2Charges§7: §8{charges}§7; §7}}"
                )));
                tested += 1;
            }
            assert_eq!(tested, 10);
        }
        {
            let Some(assets) =
                crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                    .unwrap()
            else {
                return;
            };
            let reg = &assets.registry;
            let settings = super::super::options::TooltipSettings {
                descriptions: 2,
                debug: false,
                swap_crafting: false,
                prompt: String::new(),
            };
            let palette = creative_palette(&assets, reg, "");
            assert_eq!(palette.len(), reg.creative_catalog.len());
            let mut tested = 0;
            for (stack, entry) in palette.into_iter().zip(&reg.creative_catalog) {
                let Some(entry) = entry else { continue };
                let key = &entry.item_key;
                // ItemMap.getTranslatedName checks the initialized flag. The
                // creative inventory supplies a blank map regardless of metadata.
                let name = if key == "item.map" {
                    assets.lang.translate("item.map.blank.name")
                } else {
                    assets
                        .lang
                        .get(&format!("{key}.name"))
                        .unwrap_or(&entry.display_name)
                };
                let desc_key = format!("{key}.desc");
                let desc = assets.lang.translate(&desc_key);
                let tooltip = stack_tooltip(
                    &assets,
                    stack,
                    &stack.item_data(),
                    &settings,
                    false,
                    ModifierKeys::default(),
                );
                assert_eq!(
                    tooltip,
                    format!("§0{name}§r\n{}", format_description(desc)),
                    "{key}"
                );
                tested += 1;
            }
            assert_eq!(tested, 767);
        }
        {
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
}
