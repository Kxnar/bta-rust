//! Container interaction model (`Container.slotClick` / `transferStackInSlot`): the
//! item on the cursor, the client crafting grid, and every BTA click gesture -- left
//! and right clicks, shift-click quick moves, drag-distribute, 1-9 hotbar swaps, `Q`
//! drops, double-click gathering and the creative palette/trash slots.
//!
//! The GUI only reads a [`MenuState`] while drawing and emits [`MenuOp`]s; the app
//! applies them with [`apply`] against the live [`Sim`], whose native tile entities
//! (chests, furnaces, blast furnaces, trommels, dispensers) are authoritative.

use super::machines::{self, MachineKind};
use crate::gui::recipes::{Category, RecipeBook};
use bta_world::{
    BlockPos, ItemStack, Sim, containers::Container, inventory::Furnace, machines::BlastFurnace,
};

/// Which container screen is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuKind {
    /// Survival inventory with the 2x2 grid.
    Player,
    /// Creative inventory (palette + 2x2 grid + trash).
    Creative,
    Workbench(BlockPos),
    /// A chest, plus the neighbouring half of a double chest.
    Chest(BlockPos, Option<BlockPos>),
    Furnace(BlockPos),
    Machine(BlockPos, MachineKind),
    /// BTA 8 tile containers with their own screens (`Container::Activator`,
    /// `Container::Flag` colour slots).
    Tile(BlockPos, TileUi),
    /// A storage minecart (`ScreenContainer` with 27 slots, `SlotRef::Chest`).
    Cart(u64),
}

/// Which BTA tile-container screen a [`MenuKind::Tile`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TileUi {
    /// `ScreenActivator`: 9 slots.
    Activator,
    /// `ScreenFlag`: the 24x16 canvas and 3 dye slots.
    Flag,
}

impl TileUi {
    pub(crate) fn of_container(c: &Container) -> Option<Self> {
        match c {
            Container::Activator { .. } => Some(Self::Activator),
            Container::Flag { .. } => Some(Self::Flag),
            _ => None,
        }
    }

    pub(crate) fn slots(self) -> usize {
        match self {
            Self::Activator => 9,
            Self::Flag => 3,
        }
    }
}

/// Read a tile-container slot (`TileUi` screens).
pub(crate) fn tile_slot(sim: &Sim, p: BlockPos, i: usize) -> Option<ItemStack> {
    match sim.world.container(p)? {
        Container::Activator { slots, .. } => slots.get(i).copied().flatten(),
        Container::Flag { colors, .. } => colors.get(i).copied().flatten(),
        _ => None,
    }
}

impl MenuKind {
    pub(crate) fn grid_cells(self) -> &'static [usize] {
        match self {
            Self::Player | Self::Creative => &[0, 1, 3, 4],
            Self::Workbench(_) => &[0, 1, 2, 3, 4, 5, 6, 7, 8],
            _ => &[],
        }
    }

    pub(crate) fn is_controller_craft_input(self, slot: SlotRef) -> bool {
        matches!(
            (self, slot),
            (Self::Player | Self::Workbench(_), SlotRef::Craft(_))
                | (Self::Furnace(_), SlotRef::Furnace(0..=1))
                | (
                    Self::Machine(_, MachineKind::BlastFurnace),
                    SlotRef::Machine(0..=2)
                )
        )
    }
}

/// One slot of the open menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotRef {
    /// Player inventory, 0..9 hotbar then 9..36 main.
    Inv(usize),
    /// `player.armor` index (0 helmet .. 3 boots).
    Armor(usize),
    /// Crafting grid cell (3x3 row-major).
    Craft(usize),
    CraftOut,
    /// Chest slot (27.. is the second half of a double chest).
    Chest(usize),
    /// Furnace 0 input, 1 fuel, 2 output.
    Furnace(u8),
    Machine(usize),
    /// A [`MenuKind::Tile`] container slot.
    Tile(usize),
    /// A creative palette entry.
    Palette(ItemStack),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CraftAmount {
    Once,
    Stack,
    All,
}

impl CraftAmount {
    pub(crate) fn modifiers(shift: bool, ctrl: bool, swap: bool) -> Option<Self> {
        match (shift, ctrl) {
            (true, true) => Some(Self::All),
            (false, false) => None,
            _ if shift == swap => Some(Self::Once),
            _ => Some(Self::Stack),
        }
    }
}

/// `InventoryAction.MOVE_*` for a non-result slot (INV-03).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoveAction {
    /// Shift or Alt: the whole stack.
    Stack,
    /// Ctrl: one item.
    Single,
    /// Shift+Ctrl: every stack that stacks with the clicked one.
    Similar,
    /// Space: every stack in the clicked slot's group.
    All,
}

impl MoveAction {
    /// `ScreenContainerAbstract.clickInventory` for a slot that is not a result slot.
    pub(crate) fn from_modifiers(shift: bool, ctrl: bool, alt: bool, space: bool) -> Option<Self> {
        if space {
            Some(Self::All)
        } else if shift && ctrl {
            Some(Self::Similar)
        } else if shift || alt {
            Some(Self::Stack)
        } else if ctrl {
            Some(Self::Single)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuOp {
    ClearCreative,
    DeleteCreative(SlotRef),
    /// Shift, Ctrl, Shift+Ctrl, Alt or Space click on a non-result slot. `alt`
    /// sends the items to the crafting grid in the Player and Workbench menus.
    Move {
        slot: SlotRef,
        action: MoveAction,
        alt: bool,
    },
    Craft(CraftAmount),
    Click {
        slot: SlotRef,
        button: Button,
        shift: bool,
    },
    RepeatCraftInput {
        slot: SlotRef,
        count: u32,
    },
    PaletteClick {
        stack: ItemStack,
        button: Button,
        shift: bool,
        ctrl: bool,
    },
    /// Quick-move each occupied slot crossed during a held Shift-click.
    ShiftDrag {
        slots: Vec<SlotRef>,
        button: Button,
        craft_amount: CraftAmount,
    },
    ActivatorLocks(Vec<usize>),
    /// Double-click with a stack on the cursor: gather matching items.
    Gather(SlotRef),
    /// Mouse-drag across slots with a stack (`MenuAbstract.dragItemsAcrossSlots`).
    Distribute {
        slots: Vec<SlotRef>,
        mode: DragMode,
    },
    /// Number key over a slot: swap with that hotbar slot.
    Hotbar {
        slot: SlotRef,
        key: u8,
    },
    Sort(SlotRef),
    /// `Q` over a slot (Ctrl: the whole stack).
    Drop {
        slot: SlotRef,
        all: bool,
    },
    /// Click outside the window.
    DropCursor {
        all: bool,
    },
    /// Paint flag canvas pixels (`index` into the 24x16 grid) with colour slot
    /// `color` (0 = blank, 1..=3 = the dye slots).
    PaintFlag {
        pixels: Vec<usize>,
        color: u8,
    },
    /// `ScreenFlagEditor` button 50: toggle the flag's `Flip`.
    FlipFlag,
}

/// How a drag spreads the cursor stack (`ItemDragHandler.spreadItemsAcrossDraggedSlots`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DragMode {
    /// Left (or survival middle) drag: `DRAG_ITEMS_ALL`, `stackSize / slots` each.
    Even,
    /// Right drag: `DRAG_ITEMS_ONE`.
    One,
    /// Creative middle drag: `CREATIVE_DRAG`, fills every slot to a full stack and
    /// clears the cursor.
    Creative,
}

impl DragMode {
    pub(crate) fn of(button: Button, creative: bool) -> Self {
        match button {
            Button::Right => Self::One,
            Button::Middle if creative => Self::Creative,
            _ => Self::Even,
        }
    }
}

/// Output slots are take-only.
fn is_output(kind: MenuKind, slot: SlotRef) -> bool {
    match slot {
        SlotRef::CraftOut | SlotRef::Furnace(2) | SlotRef::Palette(_) => true,
        SlotRef::Machine(i) => match kind {
            MenuKind::Machine(_, k) => k.is_output(i),
            _ => false,
        },
        _ => false,
    }
}

/// `Slot.mayPlace` (and `enableDragAndPickup`).
fn accepts(kind: MenuKind, sim: &Sim, slot: SlotRef, item: ItemStack) -> bool {
    match slot {
        SlotRef::Armor(i) => match sim.registry.item_props(item.id).and_then(|p| p.armor_slot) {
            Some(shape) => usize::from(shape) == i,
            None => i == 0,
        },
        s if is_output(kind, s) => false,
        _ => true,
    }
}

/// `min(stack.getMaxStackSize(), slot.getMaxStackSize())`.
fn limit(sim: &Sim, slot: SlotRef, item: ItemStack) -> u16 {
    match slot {
        SlotRef::Armor(_) => 1,
        _ => max_stack(sim, item),
    }
}

/// `ItemDragHandler.onDragOverSlot`: whether a dragged-over slot joins the drag.
/// `have` is what the slot holds now.
pub(crate) fn drag_accepts(
    kind: MenuKind,
    sim: &Sim,
    slot: SlotRef,
    cursor: ItemStack,
    have: Option<ItemStack>,
) -> bool {
    accepts(kind, sim, slot, cursor) && have.is_none_or(|v| same(v, cursor))
}

/// What a drag of `cursor` over `slots` (each with its current content) leaves in
/// every slot, and what stays on the cursor. Shared by the live preview
/// (`ItemDragHandler.drawSlotOverlayWhileDragging`) and the commit
/// (`MenuAbstract.dragItemsAcrossSlots`).
pub(crate) fn drag_plan(
    kind: MenuKind,
    sim: &Sim,
    cursor: ItemStack,
    slots: &[(SlotRef, Option<ItemStack>)],
    mode: DragMode,
) -> (Vec<(SlotRef, ItemStack)>, Option<ItemStack>) {
    let mut out = vec![];
    let ok = |s: SlotRef, have: Option<ItemStack>| drag_accepts(kind, sim, s, cursor, have);
    if mode == DragMode::Creative {
        for &(s, have) in slots {
            if ok(s, have) {
                let full = limit(sim, s, cursor);
                out.push((
                    s,
                    ItemStack {
                        count: full,
                        ..cursor
                    },
                ));
            }
        }
        return (out, None);
    }
    let per = match mode {
        DragMode::One => 1,
        _ => cursor.count / slots.len().max(1) as u16,
    };
    if per == 0 {
        return (out, Some(cursor));
    }
    let mut left = cursor.count;
    for &(s, have) in slots {
        if !ok(s, have) {
            continue;
        }
        let have = have.map_or(0, |v| v.count);
        let n = per
            .min(limit(sim, s, cursor).saturating_sub(have))
            .min(left);
        if n == 0 {
            continue;
        }
        out.push((
            s,
            ItemStack {
                count: have + n,
                ..cursor
            },
        ));
        left -= n;
        if left == 0 {
            break;
        }
    }
    (
        out,
        (left > 0).then_some(ItemStack {
            count: left,
            ..cursor
        }),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuEvent {
    Nbt(SlotRef, ItemStack),
    Crafted(ItemStack),
    /// Taken out of a furnace/blast furnace output.
    Smelted(ItemStack),
}

#[derive(Clone, Debug)]
pub(crate) struct MenuState {
    pub(crate) kind: MenuKind,
    pub(crate) cursor: Option<ItemStack>,
    pub(crate) craft: [Option<ItemStack>; 9],
    matched: Option<(usize, ItemStack)>,
    matched_key: Option<[Option<ItemStack>; 9]>,
}

impl Default for MenuState {
    fn default() -> Self {
        Self {
            kind: MenuKind::Player,
            cursor: None,
            craft: [None; 9],
            matched: None,
            matched_key: None,
        }
    }
}

impl MenuState {
    /// Recompute the crafting result if the grid changed.
    pub(crate) fn refresh(&mut self, book: &RecipeBook) {
        if self.matched_key == Some(self.craft) {
            return;
        }
        self.matched_key = Some(self.craft);
        self.matched = book.match_grid(&self.craft);
    }

    pub(crate) fn output(&self) -> Option<ItemStack> {
        self.matched.map(|m| m.1)
    }
}

fn max_stack(sim: &Sim, item: ItemStack) -> u16 {
    item.max_stack_size(&sim.registry).min(64)
}

/// `ItemStack.canStackWith`, including the `Data` compound (SAVE-01).
fn same(a: ItemStack, b: ItemStack) -> bool {
    a.can_stack_with(b)
}

/// Armor slot index (`player.armor`, 0 helmet .. 3 boots) an item is worn in.
pub(crate) fn armor_index(sim: &Sim, id: u16) -> Option<usize> {
    let slot = sim.registry.item_props(id)?.armor_slot?;
    (slot < 4).then_some(usize::from(slot))
}

struct Menu<'a> {
    st: &'a mut MenuState,
    sim: &'a mut Sim,
    book: &'a RecipeBook,
    events: Vec<MenuEvent>,
}

impl Menu<'_> {
    fn chest_pos(&self, i: usize) -> Option<(BlockPos, usize)> {
        match self.st.kind {
            MenuKind::Chest(a, _) if i < 27 => Some((a, i)),
            MenuKind::Chest(_, Some(b)) if i < 54 => Some((b, i - 27)),
            _ => None,
        }
    }

    fn get(&self, slot: SlotRef) -> Option<ItemStack> {
        match slot {
            SlotRef::Inv(i) => self.sim.inventory.slots.get(i).copied().flatten(),
            SlotRef::Armor(i) => self.sim.player.armor.get(i).copied().flatten(),
            SlotRef::Craft(i) => self.st.craft.get(i).copied().flatten(),
            SlotRef::CraftOut => self.st.output(),
            SlotRef::Chest(i) if matches!(self.st.kind, MenuKind::Cart(_)) => {
                let MenuKind::Cart(id) = self.st.kind else {
                    return None;
                };
                self.sim.cart_slots(id)?.get(i).copied().flatten()
            }
            SlotRef::Chest(i) => {
                let (p, j) = self.chest_pos(i)?;
                match self.sim.world.container(p)? {
                    Container::Chest(s) => s[j],
                    _ => None,
                }
            }
            SlotRef::Furnace(k) => {
                let MenuKind::Furnace(p) = self.st.kind else {
                    return None;
                };
                match self.sim.world.container(p)? {
                    Container::Furnace(f) => {
                        [f.input, f.fuel, f.output].get(k as usize).copied()?
                    }
                    _ => None,
                }
            }
            SlotRef::Machine(i) => {
                let MenuKind::Machine(p, _) = self.st.kind else {
                    return None;
                };
                machines::machine(self.sim, p)?
                    .slots
                    .get(i)
                    .copied()
                    .flatten()
            }
            SlotRef::Tile(i) => {
                let MenuKind::Tile(p, _) = self.st.kind else {
                    return None;
                };
                tile_slot(self.sim, p, i)
            }
            SlotRef::Palette(s) => Some(s),
        }
    }

    fn set(&mut self, slot: SlotRef, v: Option<ItemStack>) {
        let v = v.filter(|s| s.count > 0);
        match slot {
            SlotRef::Inv(i) => {
                if let Some(s) = self.sim.inventory.slots.get_mut(i) {
                    *s = v;
                }
            }
            SlotRef::Armor(i) => {
                if let Some(s) = self.sim.player.armor.get_mut(i) {
                    *s = v;
                    self.sim.armor_slot_changed();
                }
            }
            SlotRef::Craft(i) => {
                if let Some(s) = self.st.craft.get_mut(i) {
                    *s = v;
                }
            }
            SlotRef::Chest(i) if matches!(self.st.kind, MenuKind::Cart(_)) => {
                if let MenuKind::Cart(id) = self.st.kind
                    && let Some(mut slots) = self.sim.cart_slots(id)
                    && i < slots.len()
                {
                    slots[i] = v;
                    self.sim.set_cart_slots(id, slots);
                }
            }
            SlotRef::Chest(i) => {
                if let Some((p, j)) = self.chest_pos(i)
                    && let Some(Container::Chest(mut s)) = self.sim.world.container(p)
                {
                    s[j] = v;
                    self.sim.world.set_container(p, Container::Chest(s));
                }
            }
            SlotRef::Furnace(k) => {
                if let MenuKind::Furnace(p) = self.st.kind
                    && let Some(Container::Furnace(mut f)) = self.sim.world.container(p)
                {
                    match k {
                        0 => f.input = v,
                        1 => f.fuel = v,
                        2 => f.output = v,
                        _ => return,
                    }
                    self.sim.world.set_container(p, Container::Furnace(f));
                }
            }
            SlotRef::Machine(i) => {
                if let MenuKind::Machine(p, _) = self.st.kind {
                    machines::set_machine_slot(self.sim, p, i, v);
                }
            }
            SlotRef::Tile(i) => {
                if let MenuKind::Tile(p, _) = self.st.kind
                    && let Some(mut c) = self.sim.world.container(p)
                {
                    let slot = match &mut c {
                        Container::Activator { slots, .. } => slots.get_mut(i),
                        Container::Flag { colors, .. } => colors.get_mut(i),
                        _ => None,
                    };
                    if let Some(slot) = slot {
                        *slot = v;
                        self.sim.world.set_container(p, c);
                    }
                }
            }
            SlotRef::CraftOut | SlotRef::Palette(_) => {}
        }
    }

    fn is_output(&self, slot: SlotRef) -> bool {
        is_output(self.st.kind, slot)
    }

    fn insert_into_slot(&mut self, slot: SlotRef, stack: ItemStack) {
        self.set(slot, Some(stack));
        if stack.count > 0 && matches!(slot, SlotRef::Inv(_) | SlotRef::Armor(_)) {
            self.sim.count_inventory_pickup(stack.id);
        }
    }

    fn accepts(&self, slot: SlotRef, item: ItemStack) -> bool {
        accepts(self.st.kind, self.sim, slot, item)
    }

    fn limit(&self, slot: SlotRef, item: ItemStack) -> u16 {
        limit(self.sim, slot, item)
    }

    fn take(&mut self, slot: SlotRef, count: u16) -> Option<ItemStack> {
        match slot {
            SlotRef::CraftOut => {
                let (idx, _) = self.st.matched?;
                let out = self.book.craft(idx, &mut self.st.craft)?;
                self.sim
                    .crafted_recipe(out, self.book.entries[idx].acid_conversion);
                self.st.refresh(self.book);
                self.events.push(MenuEvent::Crafted(out));
                Some(out)
            }
            SlotRef::Palette(s) => Some(s),
            _ => {
                let item = self.get(slot)?;
                let taken = ItemStack {
                    count: count.min(item.count),
                    ..item
                };
                self.set(
                    slot,
                    Some(ItemStack {
                        count: item.count - taken.count,
                        ..item
                    }),
                );
                if self.is_output(slot) {
                    if matches!(
                        self.st.kind,
                        MenuKind::Furnace(_) | MenuKind::Machine(_, MachineKind::BlastFurnace)
                    ) {
                        self.sim.smelted_item(taken);
                    }
                    self.events.push(MenuEvent::Smelted(taken));
                }
                Some(taken)
            }
        }
    }

    fn click(&mut self, slot: SlotRef, button: Button, shift: bool) {
        if button == Button::Right
            && self
                .st
                .cursor
                .is_some_and(|s| s.id == bta_world::ids::NBT_WAND)
            && self.sim.player.creative()
        {
            if !self.is_output(slot)
                && !matches!(slot, SlotRef::Palette(_))
                && let Some(stack) = self.get(slot)
            {
                self.events.push(MenuEvent::Nbt(slot, stack));
            }
            return;
        }
        if button == Button::Right
            && self.st.cursor.is_none()
            && let (MenuKind::Tile(p, TileUi::Activator), SlotRef::Tile(i)) = (self.st.kind, slot)
            && self.sim.toggle_activator_lock(p, i)
        {
            return;
        }
        if let SlotRef::Palette(s) = slot {
            self.click_palette(s, button, shift, false);
            return;
        }
        if button == Button::Right && self.interact_quiver(slot) {
            return;
        }
        if button == Button::Right && self.interact_brush(slot) {
            return;
        }
        if button == Button::Middle {
            if self.sim.player.creative() {
                if let Some(s) = self.get(slot) {
                    self.st.cursor = Some(ItemStack {
                        count: max_stack(self.sim, s),
                        ..s
                    });
                } else {
                    self.sort(slot);
                }
            }
            return;
        }
        if shift {
            self.quick_move(slot);
            return;
        }
        let right = button == Button::Right;
        if self.is_output(slot) {
            let Some(out) = self.get(slot) else { return };
            match self.st.cursor {
                None => {
                    let count = if right {
                        out.count.div_ceil(2)
                    } else {
                        out.count
                    };
                    self.st.cursor = self.take(slot, count);
                }
                Some(c)
                    if same(c, out)
                        && out.count <= max_stack(self.sim, c).saturating_sub(c.count) =>
                {
                    if let Some(t) = self.take(slot, out.count) {
                        self.st.cursor = Some(ItemStack {
                            count: c.count + t.count,
                            ..c
                        });
                    }
                }
                _ => {}
            }
            return;
        }
        let cur = self.get(slot);
        match (self.st.cursor, cur) {
            (None, None) => {}
            (None, Some(s)) => {
                let n = if right { s.count.div_ceil(2) } else { s.count };
                self.st.cursor = Some(ItemStack { count: n, ..s });
                self.set(
                    slot,
                    Some(ItemStack {
                        count: s.count - n,
                        ..s
                    }),
                );
            }
            (Some(c), None) => {
                if !self.accepts(slot, c) {
                    return;
                }
                let n = if right { 1 } else { c.count }.min(self.limit(slot, c));
                self.insert_into_slot(slot, ItemStack { count: n, ..c });
                self.st.cursor = Some(ItemStack {
                    count: c.count - n,
                    ..c
                })
                .filter(|s| s.count > 0);
            }
            (Some(c), Some(s)) if same(c, s) => {
                if !self.accepts(slot, c) {
                    return;
                }
                let room = self.limit(slot, c).saturating_sub(s.count);
                let n = if right { 1 } else { c.count }.min(room);
                self.set(
                    slot,
                    Some(ItemStack {
                        count: s.count + n,
                        ..s
                    }),
                );
                self.st.cursor = Some(ItemStack {
                    count: c.count - n,
                    ..c
                })
                .filter(|s| s.count > 0);
            }
            (Some(c), Some(s)) => {
                if self.accepts(slot, c) && c.count <= self.limit(slot, c) {
                    self.insert_into_slot(slot, c);
                    self.st.cursor = Some(s);
                }
            }
        }
    }

    fn click_palette(&mut self, stack: ItemStack, button: Button, shift: bool, ctrl: bool) {
        let max = max_stack(self.sim, stack);
        let copy = |count| ItemStack { count, ..stack };
        if button == Button::Middle {
            self.st.cursor = Some(copy(max));
        } else if let Some(held) = self.st.cursor {
            self.st.cursor = same(held, stack).then(|| {
                copy(if shift || ctrl {
                    max
                } else {
                    held.count.saturating_add(1).min(max)
                })
            });
        } else if shift || ctrl {
            self.sim
                .inventory
                .insert(copy(if shift { max } else { 1 }), &self.sim.registry);
        } else {
            self.st.cursor = Some(copy(1));
        }
    }

    /// Merge `item` into `targets`: first existing stacks, then empty slots.
    /// Returns what did not fit.
    fn merge(&mut self, mut item: ItemStack, targets: &[SlotRef]) -> Option<ItemStack> {
        for pass in 0..2 {
            for &t in targets {
                if item.count == 0 {
                    return None;
                }
                if !self.accepts(t, item) {
                    continue;
                }
                let limit = self.limit(t, item);
                match self.get(t) {
                    Some(s) if pass == 0 && same(s, item) && s.count < limit => {
                        let n = (limit - s.count).min(item.count);
                        self.set(
                            t,
                            Some(ItemStack {
                                count: s.count + n,
                                ..s
                            }),
                        );
                        item.count -= n;
                    }
                    None if pass == 1 => {
                        let n = limit.min(item.count);
                        self.insert_into_slot(t, ItemStack { count: n, ..item });
                        item.count -= n;
                    }
                    _ => {}
                }
            }
        }
        (item.count > 0).then_some(item)
    }

    fn player_slots_reversed() -> Vec<SlotRef> {
        (0..9)
            .rev()
            .chain((9..36).rev())
            .map(SlotRef::Inv)
            .collect()
    }

    fn insert_inventory(&mut self, item: ItemStack) {
        let remaining = self.sim.inventory.insert(item, &self.sim.registry);
        if remaining > 0 {
            drop_stack(
                self.sim,
                ItemStack {
                    count: remaining,
                    ..item
                },
            );
        }
    }

    fn container_targets(&self, item: ItemStack) -> Vec<SlotRef> {
        match self.st.kind {
            MenuKind::Chest(_, second) => {
                let n = if second.is_some() { 54 } else { 27 };
                (0..n).map(SlotRef::Chest).collect()
            }
            MenuKind::Cart(_) => (0..27).map(SlotRef::Chest).collect(),
            MenuKind::Furnace(_) => {
                if self.book.smelt(Category::Furnace, item).is_some() {
                    vec![SlotRef::Furnace(0)]
                } else if Furnace::fuel_ticks(&self.sim.registry, item) > 0 {
                    vec![SlotRef::Furnace(1)]
                } else {
                    vec![]
                }
            }
            MenuKind::Machine(_, MachineKind::BlastFurnace) => {
                if self.book.smelt(Category::Blast, item).is_some() {
                    vec![SlotRef::Machine(0), SlotRef::Machine(1)]
                } else if BlastFurnace::fuel_ticks(item.id) > 0 {
                    vec![SlotRef::Machine(2)]
                } else {
                    vec![]
                }
            }
            MenuKind::Machine(_, MachineKind::Trommel) => {
                if Furnace::fuel_ticks(&self.sim.registry, item) > 0 {
                    vec![SlotRef::Machine(4)]
                } else {
                    (0..4).map(SlotRef::Machine).collect()
                }
            }
            MenuKind::Machine(_, MachineKind::Dispenser) => (0..9).map(SlotRef::Machine).collect(),
            MenuKind::Tile(_, TileUi::Activator) => (0..9).map(SlotRef::Tile).collect(),
            // `SlotFlagColor` only accepts dyes.
            MenuKind::Tile(_, TileUi::Flag)
                if self
                    .sim
                    .registry
                    .items
                    .iter()
                    .any(|i| i.id == item.id && i.namespace_id == "minecraft:item/dye") =>
            {
                (0..3).map(SlotRef::Tile).collect()
            }
            MenuKind::Tile(_, TileUi::Flag) => vec![],
            MenuKind::Player | MenuKind::Creative | MenuKind::Workbench(_) => vec![],
        }
    }

    fn craft_to_inventory(&mut self, amount: CraftAmount) {
        let Some(original) = self.st.output() else {
            return;
        };
        let limit = match amount {
            CraftAmount::Once => 1,
            CraftAmount::Stack => u32::from(max_stack(self.sim, original) / original.count.max(1)),
            CraftAmount::All => 65_536,
        };
        let targets = Self::player_slots_reversed();
        for _ in 0..limit {
            let Some(item) = self.st.output().filter(|&s| same(s, original)) else {
                break;
            };
            let space: u32 = targets
                .iter()
                .map(|&slot| {
                    let limit = self.limit(slot, item);
                    u32::from(match self.get(slot) {
                        None => limit,
                        Some(s) if same(s, item) => limit.saturating_sub(s.count),
                        _ => 0,
                    })
                })
                .sum();
            if space < u32::from(item.count) {
                break;
            }
            let Some(crafted) = self.take(SlotRef::CraftOut, item.count) else {
                break;
            };
            let rest = self.merge(crafted, &targets);
            debug_assert!(rest.is_none());
        }
    }

    fn quick_move(&mut self, slot: SlotRef) {
        if slot == SlotRef::CraftOut {
            self.craft_to_inventory(CraftAmount::Stack);
            return;
        }
        let Some(item) = self.get(slot) else { return };
        let targets = self.quick_targets(slot, item);
        if targets.is_empty() {
            return;
        }
        let Some(taken) = self.take(slot, item.count) else {
            return;
        };
        // A shift move runs the take callback even when the destination is full.
        let rest = self.merge(taken, &targets);
        self.set(slot, rest);
    }

    /// `MenuAbstract.getTargetSlots` for the clicked slot.
    fn quick_targets(&self, slot: SlotRef, item: ItemStack) -> Vec<SlotRef> {
        match slot {
            SlotRef::Inv(i) => {
                let mut t = self.container_targets(item);
                if t.is_empty() {
                    if matches!(self.st.kind, MenuKind::Player | MenuKind::Creative)
                        && let Some(a) = armor_index(self.sim, item.id)
                    {
                        t.push(SlotRef::Armor(a));
                    } else if i < 9 {
                        t = (9..36).map(SlotRef::Inv).collect();
                    } else {
                        t = (0..9).map(SlotRef::Inv).collect();
                    }
                }
                t
            }
            _ => {
                let mut t: Vec<SlotRef> = (9..36).map(SlotRef::Inv).collect();
                t.extend((0..9).map(SlotRef::Inv));
                if slot == SlotRef::Furnace(2)
                    || matches!(
                        self.st.kind,
                        MenuKind::Chest(..)
                            | MenuKind::Cart(_)
                            | MenuKind::Machine(..)
                            | MenuKind::Tile(..)
                    )
                {
                    t = Self::player_slots_reversed();
                }
                t
            }
        }
    }

    /// `MenuAbstract.getMoveSlots`: the slots Space and Shift+Ctrl sweep for the
    /// clicked slot. Space keeps the 27 main and 9 hotbar slots apart.
    fn move_group(&self, slot: SlotRef, action: MoveAction) -> Vec<SlotRef> {
        let inventory = |range: std::ops::Range<usize>| range.map(SlotRef::Inv).collect();
        match slot {
            SlotRef::Inv(i) if action == MoveAction::All => {
                if i >= 9 {
                    inventory(9..36)
                } else {
                    inventory(0..9)
                }
            }
            SlotRef::Inv(_) => (9..36).chain(0..9).map(SlotRef::Inv).collect(),
            SlotRef::Armor(_) => (0..4).map(SlotRef::Armor).collect(),
            SlotRef::Craft(_) => self
                .st
                .kind
                .grid_cells()
                .iter()
                .map(|&i| SlotRef::Craft(i))
                .collect(),
            SlotRef::Chest(_) | SlotRef::Tile(_) => self.container_slots(),
            other => vec![other],
        }
    }

    /// `MenuAbstract.handleItemMove` for MOVE_SINGLE_ITEM, MOVE_SIMILAR, MOVE_ALL
    /// and a crafting-grid MOVE_STACK (INV-03).
    fn move_items(&mut self, slot: SlotRef, action: MoveAction, alt: bool) {
        let Some(item) = self.get(slot) else { return };
        let to_grid = alt
            && matches!(self.st.kind, MenuKind::Player | MenuKind::Workbench(_))
            && matches!(slot, SlotRef::Inv(_) | SlotRef::Armor(_));
        let targets: Vec<SlotRef> = if to_grid {
            self.st
                .kind
                .grid_cells()
                .iter()
                .map(|&i| SlotRef::Craft(i))
                .collect()
        } else {
            self.quick_targets(slot, item)
        };
        match action {
            MoveAction::Stack => {
                if let Some(taken) = self.take(slot, item.count) {
                    let rest = self.merge(taken, &targets);
                    self.set(slot, rest);
                }
            }
            MoveAction::Single => {
                if targets.is_empty() {
                    return;
                }
                if let Some(taken) = self.take(slot, 1)
                    && let Some(rest) = self.merge(taken, &targets)
                {
                    // `stackInSlot.stackSize += item.stackSize`.
                    let now = self.get(slot).map_or(0, |s| s.count);
                    self.set(
                        slot,
                        Some(ItemStack {
                            count: now + rest.count,
                            ..item
                        }),
                    );
                }
            }
            MoveAction::Similar | MoveAction::All => {
                if targets.is_empty() {
                    return;
                }
                for source in self.move_group(slot, action) {
                    let Some(stack) = self.get(source) else {
                        continue;
                    };
                    if action == MoveAction::Similar && !same(item, stack) {
                        continue;
                    }
                    let space: u32 = targets
                        .iter()
                        .map(|&target| {
                            if !self.accepts(target, stack) {
                                return 0;
                            }
                            let limit = self.limit(target, stack);
                            u32::from(match self.get(target) {
                                None => limit,
                                Some(held) if same(held, stack) => limit.saturating_sub(held.count),
                                _ => 0,
                            })
                        })
                        .sum();
                    let amount = space.min(u32::from(stack.count)) as u16;
                    if amount == 0 {
                        continue;
                    }
                    let Some(taken) = self.take(source, amount) else {
                        continue;
                    };
                    if let Some(rest) = self.merge(taken, &targets) {
                        drop_stack(self.sim, rest);
                    }
                }
            }
        }
    }

    fn all_slots(&self) -> Vec<SlotRef> {
        let mut v: Vec<SlotRef> = self
            .st
            .kind
            .grid_cells()
            .iter()
            .map(|&i| SlotRef::Craft(i))
            .collect();
        v.extend(self.container_slots());
        if matches!(self.st.kind, MenuKind::Player | MenuKind::Creative) {
            v.extend((0..4).map(SlotRef::Armor));
        }
        v.extend((9..36).map(SlotRef::Inv));
        v.extend((0..9).map(SlotRef::Inv));
        v
    }

    fn container_slots(&self) -> Vec<SlotRef> {
        match self.st.kind {
            MenuKind::Chest(_, second) => (0..if second.is_some() { 54 } else { 27 })
                .map(SlotRef::Chest)
                .collect(),
            MenuKind::Cart(_) => (0..27).map(SlotRef::Chest).collect(),
            MenuKind::Furnace(_) => vec![SlotRef::Furnace(0), SlotRef::Furnace(1)],
            MenuKind::Machine(_, k) => (0..k.slots())
                .filter(|&i| !k.is_output(i))
                .map(SlotRef::Machine)
                .collect(),
            MenuKind::Tile(_, t) => (0..t.slots()).map(SlotRef::Tile).collect(),
            _ => vec![],
        }
    }

    /// `ItemPaintBrush.onInventoryInteract` (ITEM-07). Right-clicking a brush
    /// with a dye on the cursor adds eight uses, or replaces the colour with a
    /// fresh eight. A brush on the cursor is `INTERACT_GRABBED` and does nothing.
    fn interact_brush(&mut self, slot: SlotRef) -> bool {
        use bta_world::ids::PAINTBRUSH;
        if self.is_output(slot)
            || matches!(slot, SlotRef::Tile(_) if matches!(self.st.kind, MenuKind::Tile(_, TileUi::Flag)))
        {
            return false;
        }
        if self.st.cursor.is_some_and(|stack| stack.id == PAINTBRUSH) {
            return true;
        }
        let Some(mut brush) = self.get(slot).filter(|stack| stack.id == PAINTBRUSH) else {
            return false;
        };
        let Some(mut dye) = self.st.cursor else {
            return true;
        };
        if brush.apply_dye_to_brush(&mut dye) {
            self.st.cursor = Some(dye).filter(|stack| stack.count > 0);
            self.set(slot, Some(brush));
        }
        true
    }

    fn interact_quiver(&mut self, slot: SlotRef) -> bool {
        use bta_world::ids::QUIVER;
        const ARROW: u16 = 16390;
        const CAPACITY: i16 = 192;
        if self.is_output(slot)
            || matches!(slot, SlotRef::Tile(_) if matches!(self.st.kind, MenuKind::Tile(_, TileUi::Flag)))
        {
            return false;
        }
        let mut cursor = self.st.cursor;
        let original = self.get(slot);
        let mut contents = original;
        let cursor_quiver = cursor.is_some_and(|stack| stack.id == QUIVER);
        let (quiver, other) = if cursor_quiver {
            (&mut cursor, &mut contents)
        } else {
            (&mut contents, &mut cursor)
        };
        let Some(quiver) = quiver.as_mut().filter(|stack| stack.id == QUIVER) else {
            return false;
        };
        match other {
            Some(arrows) if arrows.id == ARROW => {
                let loaded = (quiver.meta.max(0) as u16).min(arrows.count);
                quiver.meta -= loaded as i16;
                arrows.count -= loaded;
            }
            None => {
                let count = (CAPACITY - quiver.meta.clamp(0, CAPACITY)).min(64) as u16;
                let arrows = ItemStack::new(ARROW, count);
                if count > 0 && (!cursor_quiver || self.accepts(slot, arrows)) {
                    quiver.meta += count as i16;
                    *other = Some(arrows);
                }
            }
            _ => {}
        }
        cursor = cursor.filter(|stack| stack.count > 0);
        if cursor != self.st.cursor {
            self.st.cursor = cursor;
        }
        if contents != original {
            self.set(slot, contents);
        }
        true
    }

    fn sort(&mut self, selected: SlotRef) {
        let locked = self
            .sim
            .player
            .held_object
            .is_some()
            .then(|| self.sim.inventory.active_slot_index());
        let slots: Vec<_> = match selected {
            SlotRef::Inv(_) | SlotRef::Armor(_) => (9..36)
                .filter(|&i| Some(i) != locked)
                .map(SlotRef::Inv)
                .collect(),
            SlotRef::Chest(_) => self.container_slots(),
            _ => return,
        };
        let mut items: Vec<_> = slots.iter().filter_map(|&slot| self.get(slot)).collect();
        items.sort_by_key(|item| item.id);
        let mut index = 0;
        while let Some(&stack) = items.get(index) {
            let target = index;
            let mut room = max_stack(self.sim, stack).saturating_sub(stack.count);
            index += 1;
            if room == 0 {
                continue;
            }
            let mut source = index;
            while let Some(&next) = items.get(source) {
                if !same(stack, next) {
                    source += 1;
                } else if room > 0 && next.count <= room {
                    items[target].count += next.count;
                    room -= next.count;
                    items.remove(source);
                } else {
                    items[target].count += room;
                    items[source].count -= room;
                    room = 0;
                    // A matching source left in the list advances the next target.
                    index += 1;
                    source += 1;
                }
            }
        }
        items.sort_by_key(|item| (item.id, item.native_damage(), std::cmp::Reverse(item.count)));
        for (i, slot) in slots.into_iter().enumerate() {
            self.set(slot, items.get(i).copied());
        }
    }

    fn gather(&mut self) {
        let Some(mut c) = self.st.cursor else { return };
        let limit = max_stack(self.sim, c);
        for s in self.all_slots() {
            if c.count >= limit {
                break;
            }
            if let Some(v) = self.get(s)
                && same(v, c)
                && v.count < max_stack(self.sim, v)
            {
                let n = (limit - c.count).min(v.count);
                c.count += n;
                self.set(
                    s,
                    Some(ItemStack {
                        count: v.count - n,
                        ..v
                    }),
                );
            }
        }
        self.st.cursor = Some(c);
    }

    fn distribute(&mut self, slots: &[SlotRef], mode: DragMode) {
        let Some(c) = self.st.cursor else { return };
        let current: Vec<(SlotRef, Option<ItemStack>)> =
            slots.iter().map(|&s| (s, self.get(s))).collect();
        let (placed, left) = drag_plan(self.st.kind, self.sim, c, &current, mode);
        for (s, v) in placed {
            if self.get(s).is_none() {
                self.insert_into_slot(s, v);
            } else {
                self.set(s, Some(v));
            }
        }
        self.st.cursor = left;
    }

    fn hotbar(&mut self, slot: SlotRef, key: u8) {
        let hb = SlotRef::Inv(usize::from(key.min(8)));
        if slot == hb {
            return;
        }
        let from_slot = self.take(slot, u16::MAX);
        let from_hotbar = self.take(hb, u16::MAX);
        if let Some(item) = from_slot
            && let Some(rest) = self.merge(item, &[hb])
        {
            self.insert_inventory(rest);
        }
        if let Some(item) = from_hotbar
            && let Some(rest) = self.merge(item, &[slot])
        {
            self.insert_inventory(rest);
        }
    }

    fn drop_slot(&mut self, slot: SlotRef, all: bool) {
        if let Some(stack) = self.take(slot, if all { 64 } else { 1 }) {
            drop_stack(self.sim, stack);
        }
    }
}

/// Throw `stack` from the player's eyes the way `EntityPlayer.dropPlayerItem` does.
pub(crate) fn drop_stack(sim: &mut Sim, stack: ItemStack) {
    sim.throw_player_stack(stack);
}

/// Apply one GUI gesture.
pub(crate) fn apply(
    st: &mut MenuState,
    op: MenuOp,
    sim: &mut Sim,
    book: &RecipeBook,
) -> Vec<MenuEvent> {
    st.refresh(book);
    let mut m = Menu {
        st,
        sim,
        book,
        events: vec![],
    };
    match op {
        MenuOp::DeleteCreative(slot) => {
            if m.st.kind == MenuKind::Creative && m.sim.player.creative() {
                m.set(slot, None);
            }
        }
        MenuOp::ClearCreative => {
            if m.st.kind == MenuKind::Creative && m.sim.player.creative() {
                m.sim.inventory.slots.fill(None);
                m.sim.player.armor.fill(None);
                m.st.craft.fill(None);
                m.st.refresh(book);
            }
        }
        MenuOp::Click {
            slot,
            button,
            shift,
        } => m.click(slot, button, shift),
        MenuOp::RepeatCraftInput { slot, count } if m.st.kind.is_controller_craft_input(slot) => {
            for _ in 0..count {
                if m.get(slot).is_none() {
                    break;
                }
                m.click(slot, Button::Left, false);
            }
        }
        MenuOp::RepeatCraftInput { .. } => {}
        MenuOp::PaletteClick {
            stack,
            button,
            shift,
            ctrl,
        } => m.click_palette(stack, button, shift, ctrl),
        MenuOp::ShiftDrag {
            slots,
            button,
            craft_amount,
        } => {
            for slot in slots {
                if slot == SlotRef::CraftOut {
                    m.st.refresh(book);
                    m.craft_to_inventory(craft_amount);
                } else if m.get(slot).is_some() {
                    m.click(slot, button, true);
                }
            }
        }
        MenuOp::ActivatorLocks(slots) => {
            if let MenuKind::Tile(pos, TileUi::Activator) = m.st.kind {
                for slot in slots {
                    m.sim.toggle_activator_lock(pos, slot);
                }
            }
        }
        MenuOp::Move { slot, action, alt } => m.move_items(slot, action, alt),
        MenuOp::Craft(amount) => m.craft_to_inventory(amount),
        MenuOp::Gather(_) => m.gather(),
        MenuOp::Distribute { slots, mode } => m.distribute(&slots, mode),
        MenuOp::Hotbar { slot, key } => m.hotbar(slot, key),
        MenuOp::Sort(slot) => m.sort(slot),
        MenuOp::Drop { slot, all } => m.drop_slot(slot, all),
        MenuOp::PaintFlag { pixels, color } => {
            if let MenuKind::Tile(p, TileUi::Flag) = m.st.kind
                && let Some(Container::Flag {
                    pixels: mut grid,
                    colors,
                    flipped,
                }) = m.sim.world.container(p)
            {
                for i in pixels {
                    if let Some(px) = grid.get_mut(i) {
                        *px = color.min(3);
                    }
                }
                m.sim.world.set_container(
                    p,
                    Container::Flag {
                        pixels: grid,
                        colors,
                        flipped,
                    },
                );
            }
        }
        MenuOp::FlipFlag => {
            if let MenuKind::Tile(p, TileUi::Flag) = m.st.kind {
                m.sim.toggle_flag_flip(p);
            }
        }
        MenuOp::DropCursor { all } => {
            if let Some(c) = m.st.cursor {
                let n = if all { c.count } else { 1 };
                drop_stack(m.sim, ItemStack { count: n, ..c });
                m.st.cursor = Some(ItemStack {
                    count: c.count - n,
                    ..c
                })
                .filter(|s| s.count > 0);
            }
        }
    }
    m.st.refresh(book);
    m.events
}

/// Closing a menu returns the crafting grid and cursor to the inventory (dropping
/// whatever does not fit), like `ContainerPlayer.onCraftGuiClosed`.
pub(crate) fn close(st: &mut MenuState, sim: &mut Sim) {
    let cursor = st.cursor.take();
    let mut items: Vec<ItemStack> = st.craft.iter_mut().filter_map(Option::take).collect();
    if let Some(cursor) = cursor {
        if st.kind == MenuKind::Player {
            items.insert(0, cursor);
        } else {
            items.push(cursor);
        }
    }
    let reg = sim.registry.clone();
    for it in items {
        let left = sim.inventory.insert(it, &reg);
        if left > 0 {
            drop_stack(sim, ItemStack { count: left, ..it });
        }
    }
    st.matched = None;
    st.matched_key = None;
}

#[cfg(test)]
mod tests;

pub(crate) fn apply_nbt(
    st: &mut MenuState,
    sim: &mut Sim,
    slot: SlotRef,
    old: ItemStack,
    draft: &bta_core::nbt::NbtTag,
) -> bool {
    let book = RecipeBook::shared(&sim.registry);
    let mut menu = Menu {
        st,
        sim,
        book: &book,
        events: vec![],
    };
    if !menu.sim.player.creative()
        || !menu
            .st
            .cursor
            .is_some_and(|s| s.id == bta_world::ids::NBT_WAND)
        || menu.is_output(slot)
        || menu.get(slot) != Some(old)
    {
        return false;
    }
    let Some(item) = bta_world::sim::nbt_editor::edited_item(old, draft) else {
        return false;
    };
    if item.count > menu.limit(slot, item) || !menu.accepts(slot, item) {
        return false;
    }
    menu.set(slot, Some(item));
    menu.st.refresh(&book);
    true
}
