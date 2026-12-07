//! Container interaction model (`Container.slotClick` / `transferStackInSlot`): the
//! item on the cursor, the client crafting grid, and every BTA click gesture -- left
//! and right clicks, shift-click quick moves, drag-distribute, 1-9 hotbar swaps, `Q`
//! drops, double-click gathering and the creative palette/trash slots.
//!
//! The GUI only reads a [`MenuState`] while drawing and emits [`MenuOp`]s; the app
//! applies them with [`apply`] against the live [`Sim`], whose native tile entities
//! (chests, furnaces, blast furnaces, trommels, dispensers) are authoritative.

use crate::gui::recipes::{Category, RecipeBook, fuel_ticks};
use crate::tiles::{self, MachineKind};
use bta_world::{BlockPos, ItemStack, Sim, containers::Container, entities::EntityKind};
use glam::DVec3;

/// Which container screen is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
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
pub enum TileUi {
    /// `ScreenActivator`: 9 slots.
    Activator,
    /// `ScreenFlag`: the 24x16 canvas and 3 dye slots.
    Flag,
}

impl TileUi {
    pub fn of_container(c: &Container) -> Option<Self> {
        match c {
            Container::Activator { .. } => Some(Self::Activator),
            Container::Flag { .. } => Some(Self::Flag),
            _ => None,
        }
    }

    pub fn slots(self) -> usize {
        match self {
            Self::Activator => 9,
            Self::Flag => 3,
        }
    }
}

/// Read a tile-container slot (`TileUi` screens).
pub fn tile_slot(sim: &Sim, p: BlockPos, i: usize) -> Option<ItemStack> {
    match sim.world.container(p)? {
        Container::Activator { slots, .. } => slots.get(i).copied().flatten(),
        Container::Flag { colors, .. } => colors.get(i).copied().flatten(),
        _ => None,
    }
}

impl MenuKind {
    pub fn grid_cells(self) -> &'static [usize] {
        match self {
            Self::Player | Self::Creative => &[0, 1, 3, 4],
            Self::Workbench(_) => &[0, 1, 2, 3, 4, 5, 6, 7, 8],
            _ => &[],
        }
    }
}

/// One slot of the open menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotRef {
    /// Player inventory, 0..9 hotbar then 9..36 main.
    Inv(usize),
    /// `player.armor` index (0 boots .. 3 helmet).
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
    Trash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuOp {
    Click {
        slot: SlotRef,
        button: Button,
        shift: bool,
    },
    /// Double-click with a stack on the cursor: gather matching items.
    Gather(SlotRef),
    /// Mouse-drag across slots with a stack: split evenly (left) or one each (right).
    Distribute { slots: Vec<SlotRef>, right: bool },
    /// Number key over a slot: swap with that hotbar slot.
    Hotbar { slot: SlotRef, key: u8 },
    /// `Q` over a slot (Ctrl: the whole stack).
    Drop { slot: SlotRef, all: bool },
    /// Click outside the window.
    DropCursor { all: bool },
    /// Paint flag canvas pixels (`index` into the 24x16 grid) with colour slot
    /// `color` (0 = blank, 1..=3 = the dye slots).
    PaintFlag { pixels: Vec<usize>, color: u8 },
    /// `ScreenFlagEditor` button 50: toggle the flag's `Flip`.
    FlipFlag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    Crafted(ItemStack),
    /// Taken out of a furnace/blast furnace output.
    Smelted(ItemStack),
}

#[derive(Clone, Debug)]
pub struct MenuState {
    pub kind: MenuKind,
    pub cursor: Option<ItemStack>,
    pub craft: [Option<ItemStack>; 9],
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
    pub fn refresh(&mut self, book: &RecipeBook) {
        if self.matched_key == Some(self.craft) {
            return;
        }
        self.matched_key = Some(self.craft);
        self.matched = book.match_grid(&self.craft);
    }

    pub fn output(&self) -> Option<ItemStack> {
        self.matched.map(|m| m.1)
    }

    pub fn matched_recipe(&self) -> Option<usize> {
        self.matched.map(|m| m.0)
    }
}

pub fn max_stack(sim: &Sim, id: u16) -> u16 {
    sim.registry
        .items
        .iter()
        .find(|i| i.id == id)
        .map_or(64, |i| i.max_stack_size.clamp(1, 64))
}

fn same(a: ItemStack, b: ItemStack) -> bool {
    a.id == b.id && a.meta == b.meta
}

/// Armor slot index (`player.armor`, 0 boots .. 3 helmet) an item is worn in.
pub fn armor_index(sim: &Sim, id: u16) -> Option<usize> {
    let slot = sim.registry.item_props(id)?.armor_slot?;
    (slot < 4).then(|| 3 - usize::from(slot))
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
                tiles::machine(self.sim, p)?.slots.get(i).copied().flatten()
            }
            SlotRef::Tile(i) => {
                let MenuKind::Tile(p, _) = self.st.kind else {
                    return None;
                };
                tile_slot(self.sim, p, i)
            }
            SlotRef::Palette(s) => Some(s),
            SlotRef::Trash => None,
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
                    tiles::set_machine_slot(self.sim, p, i, v);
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
            SlotRef::CraftOut | SlotRef::Palette(_) | SlotRef::Trash => {}
        }
    }

    /// Output slots are take-only.
    fn is_output(&self, slot: SlotRef) -> bool {
        match slot {
            SlotRef::CraftOut | SlotRef::Furnace(2) | SlotRef::Palette(_) => true,
            SlotRef::Machine(i) => match self.st.kind {
                MenuKind::Machine(_, k) => k.is_output(i),
                _ => false,
            },
            _ => false,
        }
    }

    fn accepts(&self, slot: SlotRef, item: ItemStack) -> bool {
        match slot {
            SlotRef::Armor(i) => armor_index(self.sim, item.id) == Some(i),
            s if self.is_output(s) => false,
            _ => true,
        }
    }

    fn limit(&self, slot: SlotRef, item: ItemStack) -> u16 {
        match slot {
            SlotRef::Armor(_) => 1,
            _ => max_stack(self.sim, item.id),
        }
    }

    fn take_output(&mut self, slot: SlotRef) -> Option<ItemStack> {
        match slot {
            SlotRef::CraftOut => {
                let (idx, expected) = self.st.matched?;
                // Authoritative crafting: `Sim::craft_3x3` consumes the grid and records
                // the crafted-item stats and achievements in the world save. The client
                // recipe book is the fallback for recipes the simulation does not match.
                let mut grid = self.st.craft;
                let out = match self.sim.craft_3x3(&mut grid) {
                    Some(out) if same(out, expected) && out.count == expected.count => {
                        self.st.craft = grid;
                        out
                    }
                    _ => self.book.craft(idx, &mut self.st.craft)?,
                };
                self.st.refresh(self.book);
                self.events.push(MenuEvent::Crafted(out));
                Some(out)
            }
            SlotRef::Palette(s) => Some(s),
            _ => {
                let s = self.get(slot)?;
                self.set(slot, None);
                if matches!(slot, SlotRef::Furnace(2) | SlotRef::Machine(_)) {
                    self.events.push(MenuEvent::Smelted(s));
                }
                Some(s)
            }
        }
    }

    fn click(&mut self, slot: SlotRef, button: Button, shift: bool) {
        if button == Button::Right
            && self.st.cursor.is_none()
            && let (MenuKind::Tile(p, TileUi::Activator), SlotRef::Tile(i)) = (self.st.kind, slot)
            && self.sim.toggle_activator_lock(p, i)
        {
            return;
        }
        match slot {
            SlotRef::Trash => {
                if self.st.cursor.take().is_none() && shift {
                    self.sim.inventory.slots = [None; 36];
                }
                return;
            }
            SlotRef::Palette(s) => {
                if self.st.cursor.is_some() {
                    self.st.cursor = None;
                    return;
                }
                let full = ItemStack {
                    count: max_stack(self.sim, s.id),
                    ..s
                };
                if shift {
                    self.insert_inventory(full);
                } else {
                    self.st.cursor = Some(match button {
                        Button::Right => ItemStack { count: 1, ..s },
                        _ => full,
                    });
                }
                return;
            }
            _ => {}
        }
        if button == Button::Middle {
            if self.sim.player.creative
                && self.st.cursor.is_none()
                && let Some(s) = self.get(slot)
            {
                self.st.cursor = Some(ItemStack {
                    count: max_stack(self.sim, s.id),
                    ..s
                });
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
                None => self.st.cursor = self.take_output(slot),
                Some(c) if same(c, out) && c.count + out.count <= max_stack(self.sim, c.id) => {
                    if let Some(t) = self.take_output(slot) {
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
                self.set(slot, Some(ItemStack { count: n, ..c }));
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
                    self.set(slot, Some(c));
                    self.st.cursor = Some(s);
                }
            }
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
                        self.set(t, Some(ItemStack { count: n, ..item }));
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
        let order: Vec<SlotRef> = (0..36).map(SlotRef::Inv).collect();
        if let Some(rest) = self.merge(item, &order) {
            drop_stack(self.sim, rest);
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
                } else if fuel_ticks(&self.sim.registry, item.id) > 0 {
                    vec![SlotRef::Furnace(1)]
                } else {
                    vec![]
                }
            }
            MenuKind::Machine(_, MachineKind::BlastFurnace) => {
                if self.book.smelt(Category::Blast, item).is_some() {
                    vec![SlotRef::Machine(0), SlotRef::Machine(1)]
                } else if crate::gui::recipes::blast_fuel_ticks(&self.sim.registry, item.id) > 0 {
                    vec![SlotRef::Machine(2)]
                } else {
                    vec![]
                }
            }
            MenuKind::Machine(_, MachineKind::Trommel) => {
                if self.book.trommel(item).is_some() {
                    (0..4).map(SlotRef::Machine).collect()
                } else if fuel_ticks(&self.sim.registry, item.id) > 0 {
                    vec![SlotRef::Machine(4)]
                } else {
                    vec![]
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

    fn quick_move(&mut self, slot: SlotRef) {
        if slot == SlotRef::CraftOut {
            // Craft as many as fit, straight into the inventory.
            let Some((idx, _)) = self.st.matched else {
                return;
            };
            for _ in 0..64 {
                if self.st.matched.map(|m| m.0) != Some(idx) {
                    break;
                }
                let Some(out) = self.take_output(slot) else {
                    break;
                };
                let targets = Self::player_slots_reversed();
                if let Some(rest) = self.merge(out, &targets) {
                    drop_stack(self.sim, rest);
                    break;
                }
            }
            return;
        }
        let Some(item) = self.get(slot) else { return };
        let targets: Vec<SlotRef> = match slot {
            SlotRef::Inv(i) => {
                let mut t = self.container_targets(item);
                if t.is_empty() {
                    if let Some(a) = armor_index(self.sim, item.id)
                        && self.sim.player.armor[a].is_none()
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
                if matches!(
                    self.st.kind,
                    MenuKind::Chest(..)
                        | MenuKind::Cart(_)
                        | MenuKind::Machine(..)
                        | MenuKind::Tile(..)
                ) {
                    t = Self::player_slots_reversed();
                }
                t
            }
        };
        if targets.is_empty() {
            return;
        }
        let taken = if self.is_output(slot) {
            match self.take_output(slot) {
                Some(s) => s,
                None => return,
            }
        } else {
            self.set(slot, None);
            item
        };
        let rest = self.merge(taken, &targets);
        if let Some(rest) = rest {
            if self.is_output(slot) {
                drop_stack(self.sim, rest);
            } else {
                self.set(slot, Some(rest));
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

    fn gather(&mut self) {
        let Some(mut c) = self.st.cursor else { return };
        let limit = max_stack(self.sim, c.id);
        for s in self.all_slots() {
            if c.count >= limit {
                break;
            }
            if let Some(v) = self.get(s)
                && same(v, c)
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

    fn distribute(&mut self, slots: &[SlotRef], right: bool) {
        let Some(c) = self.st.cursor else { return };
        let ok: Vec<SlotRef> = slots
            .iter()
            .copied()
            .filter(|&s| self.accepts(s, c) && self.get(s).is_none_or(|v| same(v, c)))
            .collect();
        if ok.is_empty() {
            return;
        }
        let per = if right {
            1
        } else {
            (c.count / ok.len() as u16).max(1)
        };
        let mut left = c.count;
        for s in ok {
            if left == 0 {
                break;
            }
            let have = self.get(s).map_or(0, |v| v.count);
            let n = per.min(left).min(self.limit(s, c).saturating_sub(have));
            if n == 0 {
                continue;
            }
            self.set(
                s,
                Some(ItemStack {
                    count: have + n,
                    ..c
                }),
            );
            left -= n;
        }
        self.st.cursor = (left > 0).then_some(ItemStack { count: left, ..c });
    }

    fn hotbar(&mut self, slot: SlotRef, key: u8) {
        let hb = SlotRef::Inv(usize::from(key.min(8)));
        if slot == hb {
            return;
        }
        let held = self.get(hb);
        if self.is_output(slot) {
            if held.is_none()
                && self.get(slot).is_some()
                && let Some(s) = self.take_output(slot)
            {
                self.set(hb, Some(s));
            }
            return;
        }
        let cur = self.get(slot);
        if held.is_some_and(|h| !self.accepts(slot, h)) {
            return;
        }
        self.set(slot, held);
        self.set(hb, cur);
    }

    fn drop_slot(&mut self, slot: SlotRef, all: bool) {
        if self.is_output(slot) {
            if let Some(s) = self.get(slot).and(self.take_output(slot)) {
                drop_stack(self.sim, s);
            }
            return;
        }
        let Some(s) = self.get(slot) else { return };
        let n = if all { s.count } else { 1 };
        self.set(
            slot,
            Some(ItemStack {
                count: s.count - n,
                ..s
            }),
        );
        drop_stack(self.sim, ItemStack { count: n, ..s });
    }
}

/// Throw `stack` from the player's eyes the way `EntityPlayer.dropPlayerItem` does.
pub fn drop_stack(sim: &mut Sim, stack: ItemStack) {
    if stack.count == 0 {
        return;
    }
    let p = &sim.player;
    let look = crate::app::look_vector(p.yaw, p.pitch).as_dvec3();
    let pos = p.eye() - DVec3::new(0.0, 0.3, 0.0);
    let vel = look * 0.3 + DVec3::new(0.0, 0.1, 0.0);
    sim.entities.spawn(EntityKind::Dropped(stack), pos, vel);
}

/// Apply one GUI gesture.
pub fn apply(st: &mut MenuState, op: MenuOp, sim: &mut Sim, book: &RecipeBook) -> Vec<MenuEvent> {
    st.refresh(book);
    let mut m = Menu {
        st,
        sim,
        book,
        events: vec![],
    };
    match op {
        MenuOp::Click {
            slot,
            button,
            shift,
        } => m.click(slot, button, shift),
        MenuOp::Gather(_) => m.gather(),
        MenuOp::Distribute { slots, right } => m.distribute(&slots, right),
        MenuOp::Hotbar { slot, key } => m.hotbar(slot, key),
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
pub fn close(st: &mut MenuState, sim: &mut Sim) {
    let items: Vec<ItemStack> = st
        .craft
        .iter_mut()
        .filter_map(Option::take)
        .chain(st.cursor.take())
        .collect();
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
mod tests {
    use super::*;
    use bta_world::{World, WorldType};

    fn sim() -> Sim {
        let mut s = Sim::new(World::new(1, WorldType::Empty)).unwrap();
        s.inventory.slots = [None; 36];
        s
    }

    fn click(st: &mut MenuState, s: &mut Sim, slot: SlotRef, button: Button, shift: bool) {
        let book = RecipeBook::build(&s.registry);
        apply(
            st,
            MenuOp::Click {
                slot,
                button,
                shift,
            },
            s,
            &book,
        );
    }

    #[test]
    fn left_right_clicks_split_merge_and_swap() {
        let mut s = sim();
        let mut st = MenuState::default();
        s.inventory.slots[9] = Some(ItemStack::new(5, 10));
        click(&mut st, &mut s, SlotRef::Inv(9), Button::Right, false);
        assert_eq!(st.cursor, Some(ItemStack::new(5, 5)));
        assert_eq!(s.inventory.slots[9], Some(ItemStack::new(5, 5)));
        click(&mut st, &mut s, SlotRef::Inv(10), Button::Right, false);
        assert_eq!(s.inventory.slots[10], Some(ItemStack::new(5, 1)));
        click(&mut st, &mut s, SlotRef::Inv(9), Button::Left, false);
        assert_eq!(s.inventory.slots[9], Some(ItemStack::new(5, 9)));
        assert_eq!(st.cursor, None);
        // Swap differing stacks.
        s.inventory.slots[11] = Some(ItemStack::new(6, 2));
        click(&mut st, &mut s, SlotRef::Inv(9), Button::Left, false);
        click(&mut st, &mut s, SlotRef::Inv(11), Button::Left, false);
        assert_eq!(s.inventory.slots[11], Some(ItemStack::new(5, 9)));
        assert_eq!(st.cursor, Some(ItemStack::new(6, 2)));
        // Shift-click moves main -> hotbar.
        st.cursor = None;
        click(&mut st, &mut s, SlotRef::Inv(11), Button::Left, true);
        assert_eq!(s.inventory.slots[11], None);
        assert_eq!(s.inventory.slots[0], Some(ItemStack::new(5, 9)));
    }

    #[test]
    fn activator_right_click_toggles_empty_slot_lock_and_updates_selector() {
        let mut s = sim();
        let p = BlockPos { x: 1, y: 8, z: 1 };
        s.world.set_block(p, bta_world::ids::ACTIVATOR, 0);
        let mut st = MenuState {
            kind: MenuKind::Tile(p, TileUi::Activator),
            ..Default::default()
        };
        click(&mut st, &mut s, SlotRef::Tile(0), Button::Right, false);
        assert!(matches!(
            s.world.container(p),
            Some(Container::Activator {
                locked_slots: 1,
                stack_selector: 1,
                ..
            })
        ));
        click(&mut st, &mut s, SlotRef::Tile(0), Button::Right, false);
        assert!(matches!(
            s.world.container(p),
            Some(Container::Activator {
                locked_slots: 0,
                ..
            })
        ));
        st.cursor = Some(ItemStack::new(5, 2));
        click(&mut st, &mut s, SlotRef::Tile(1), Button::Right, false);
        assert_eq!(s.activator(p).unwrap().0[1], Some(ItemStack::new(5, 1)));
        assert_eq!(st.cursor, Some(ItemStack::new(5, 1)));
    }

    #[test]
    fn storage_minecart_27_slot_clicks_and_shift_click() {
        let mut s = sim();
        let id = s.spawn_storage_minecart(glam::DVec3::new(0.5, 1.0, 0.5));
        let mut st = MenuState {
            kind: MenuKind::Cart(id),
            ..Default::default()
        };
        // Put a stack into the last cart slot from the cursor.
        st.cursor = Some(ItemStack::new(4, 20));
        click(&mut st, &mut s, SlotRef::Chest(26), Button::Left, false);
        assert_eq!(st.cursor, None);
        assert_eq!(s.cart_slots(id).unwrap()[26], Some(ItemStack::new(4, 20)));
        // Right-click picks up half.
        click(&mut st, &mut s, SlotRef::Chest(26), Button::Right, false);
        assert_eq!(st.cursor, Some(ItemStack::new(4, 10)));
        click(&mut st, &mut s, SlotRef::Chest(0), Button::Left, false);
        let slots = s.cart_slots(id).unwrap();
        assert_eq!(
            (slots[0], slots[26]),
            (Some(ItemStack::new(4, 10)), Some(ItemStack::new(4, 10)))
        );
        // Shift-click cart -> player (hotbar last, reversed), and back.
        click(&mut st, &mut s, SlotRef::Chest(0), Button::Left, true);
        assert_eq!(s.cart_slots(id).unwrap()[0], None);
        let held: u16 = s.inventory.slots.iter().flatten().map(|i| i.count).sum();
        assert_eq!(held, 10);
        let at = s.inventory.slots.iter().position(Option::is_some).unwrap();
        click(&mut st, &mut s, SlotRef::Inv(at), Button::Left, true);
        assert!(s.inventory.slots.iter().all(Option::is_none));
        let total: u16 = s
            .cart_slots(id)
            .unwrap()
            .iter()
            .flatten()
            .map(|i| i.count)
            .sum();
        assert_eq!(total, 20, "the stack merged back into the cart");
    }

    #[test]
    fn distribute_gather_and_close() {
        let mut s = sim();
        let book = RecipeBook::build(&s.registry);
        let mut st = MenuState {
            cursor: Some(ItemStack::new(3, 9)),
            ..Default::default()
        };
        let slots = vec![SlotRef::Inv(9), SlotRef::Inv(10), SlotRef::Craft(0)];
        apply(
            &mut st,
            MenuOp::Distribute {
                slots,
                right: false,
            },
            &mut s,
            &book,
        );
        assert_eq!(st.cursor, None);
        assert_eq!(s.inventory.slots[9], Some(ItemStack::new(3, 3)));
        assert_eq!(st.craft[0], Some(ItemStack::new(3, 3)));
        st.cursor = Some(ItemStack::new(3, 1));
        apply(&mut st, MenuOp::Gather(SlotRef::Inv(9)), &mut s, &book);
        assert_eq!(st.cursor, Some(ItemStack::new(3, 10)));
        st.craft[4] = Some(ItemStack::new(8, 2));
        close(&mut st, &mut s);
        assert!(st.cursor.is_none() && st.craft.iter().all(Option::is_none));
        let total: u16 = s.inventory.slots.iter().flatten().map(|i| i.count).sum();
        assert_eq!(total, 12);
    }

    #[test]
    fn creative_palette_and_trash() {
        let mut s = sim();
        let mut st = MenuState::default();
        click(
            &mut st,
            &mut s,
            SlotRef::Palette(ItemStack::new(4, 1)),
            Button::Left,
            false,
        );
        assert_eq!(st.cursor.map(|c| c.count), Some(64));
        click(&mut st, &mut s, SlotRef::Trash, Button::Left, false);
        assert_eq!(st.cursor, None);
        click(
            &mut st,
            &mut s,
            SlotRef::Palette(ItemStack::new(4, 1)),
            Button::Left,
            true,
        );
        assert_eq!(s.inventory.slots[0].map(|c| c.count), Some(64));
        click(&mut st, &mut s, SlotRef::Trash, Button::Left, true);
        assert!(s.inventory.slots.iter().all(Option::is_none));
    }
}
