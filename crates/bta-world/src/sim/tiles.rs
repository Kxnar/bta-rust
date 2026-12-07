use super::*;

impl Sim {
    pub fn tile_entities(&self) -> impl Iterator<Item = (BlockPos, Container)> + '_ {
        self.world.tile_entities()
    }
    pub fn open_tile_entity(&mut self, p: BlockPos) -> bool {
        self.screen = Some(match self.world.block(p) {
            WORKBENCH => Screen::Workbench(p),
            561 | 712 | 680..=683 | DISPENSER | 670..=671 => Screen::Chest(p),
            660..=663 => Screen::Furnace(p),
            _ => return false,
        });
        true
    }
    pub fn set_sign_lines(&mut self, p: BlockPos, lines: [String; 4]) -> bool {
        self.world.set_container(p, Container::Sign(lines))
    }
    pub fn craft_3x3(&mut self, grid: &mut [Option<ItemStack>; 9]) -> Option<ItemStack> {
        let result = self
            .registry
            .recipes
            .iter()
            .find_map(|r| inventory::craft_grid(&self.registry, r, grid));
        if let Some(item) = result {
            self.receive_item(item, true);
        }
        result
    }
    fn chest_pair(&self, p: BlockPos) -> Option<[BlockPos; 2]> {
        if !(680..=683).contains(&self.world.block(p)) {
            return None;
        }
        let meta = self.world.meta(p);
        let kind = (meta >> 2) & 3;
        let dir = [
            Direction::West,
            Direction::North,
            Direction::East,
            Direction::South,
        ][usize::from(meta & 3)];
        let q = match kind {
            1 => p.offset(dir),
            2 => p.offset(dir.opposite()),
            _ => return None,
        };
        if !(680..=683).contains(&self.world.block(q))
            || self.world.meta(q) & 15 != ((3 - kind) << 2 | meta & 3)
        {
            return None;
        }
        Some(if kind == 1 { [p, q] } else { [q, p] })
    }
    pub fn container_slots(&self, p: BlockPos) -> Vec<Option<ItemStack>> {
        if let Some(pair) = self.chest_pair(p) {
            return pair
                .into_iter()
                .filter_map(|q| self.world.container(q))
                .flat_map(|c| c.slots())
                .collect();
        }
        self.world.container(p).map_or_else(Vec::new, |c| c.slots())
    }
    pub(super) fn map_container_slot(&self, p: BlockPos, i: u8) -> (BlockPos, u8) {
        if i < 54
            && let Some(pair) = self.chest_pair(p)
        {
            return (pair[usize::from(i / 27)], i % 27);
        }
        (p, i)
    }
    pub(super) fn tick_machines(&mut self) {
        for p in self.world.furnaces() {
            let Some(mut machine) = self.world.container(p) else {
                continue;
            };
            let old = machine.clone();
            let active = match &mut machine {
                Container::Furnace(f) => {
                    f.tick(&self.registry);
                    f.burn_ticks > 0
                }
                Container::BlastFurnace(f) => {
                    f.tick(&self.registry);
                    f.burn_ticks > 0
                }
                Container::Trommel(t) => {
                    if let Some(out) = t.tick(&self.registry, &mut self.drop_rng) {
                        self.eject_trommel(p, out);
                    }
                    t.burn_ticks > 0
                }
                Container::Basket { .. } => {
                    self.basket_tick(p);
                    continue;
                }
                Container::MobSpawner { entity_id, delay } => {
                    self.spawner_tick(p, entity_id, delay);
                    if old != machine {
                        self.world.set_container(p, machine);
                    }
                    continue;
                }
                _ => continue,
            };
            if old != machine {
                let id = self.world.block(p) & !1 | u16::from(active);
                self.world.set_block(p, id, self.world.meta(p));
                self.world.set_container(p, machine);
            }
        }
    }
    fn eject_trommel(&mut self, p: BlockPos, mut item: ItemStack) {
        let dir = match self.world.meta(p) & 7 {
            2 => Direction::West,
            3 => Direction::East,
            4 => Direction::South,
            5 => Direction::North,
            _ => Direction::Up,
        };
        let q = p.offset(dir);
        let limit = inventory::maximum(&self.registry, item.id);
        let pair = self.chest_pair(q);
        for dest in pair
            .into_iter()
            .flatten()
            .chain(pair.is_none().then_some(q))
        {
            if let Some(Container::Chest(mut slots)) = self.world.container(dest) {
                for slot in &mut slots {
                    inventory::put(slot, &mut item, limit);
                    if item.count == 0 {
                        break;
                    }
                }
                self.world.set_container(dest, Container::Chest(slots));
            }
            if item.count == 0 {
                return;
            }
        }
        self.drop_stack(
            item,
            DVec3::new(q.x as f64 + 0.5, q.y as f64 + 0.5, q.z as f64 + 0.5),
            DVec3::ZERO,
        );
    }
}
impl Sim {
    pub(super) fn join_chest(&mut self, p: BlockPos, id: u16, m: u8) {
        let left = [
            Direction::West,
            Direction::North,
            Direction::East,
            Direction::South,
        ][usize::from(m & 3)];
        for (d, kind) in [(left, 1), (left.opposite(), 2)] {
            let q = p.offset(d);
            if self.world.block(q) == id && self.world.meta(q) & 15 == m & 3 {
                self.world.set_block(p, id, m | kind << 2);
                self.world
                    .set_block(q, id, self.world.meta(q) | (3 - kind) << 2);
                return;
            }
        }
    }
    pub(super) fn split_chest(&mut self, p: BlockPos) {
        if let Some(pair) = self.chest_pair(p) {
            let q = if pair[0] == p { pair[1] } else { pair[0] };
            self.world
                .set_block(q, self.world.block(q), self.world.meta(q) & !12);
        }
    }
}

impl Sim {
    pub fn open_cart(&self) -> Option<u64> {
        self.cart_screen
            .filter(|_| self.screen == Some(Screen::Inventory))
    }
    /// Spawn an empty storage minecart (`EntityMinecart` type 1) at `pos`.
    pub fn spawn_storage_minecart(&mut self, pos: DVec3) -> u64 {
        let id = self.entities.spawn_extended(
            crate::entities::WorldEntityKind::Minecart,
            pos,
            DVec3::ZERO,
        );
        if let Some(d) = self.entities.data_mut(id) {
            d.insert("Type".into(), bta_core::nbt::NbtTag::Int(1));
        }
        id
    }
    pub fn cart_slots(&self, id: u64) -> Option<[Option<ItemStack>; 27]> {
        let data = self.entities.cart_data(id)?;
        Some(containers::decode_slots(&bta_core::nbt::NbtTag::Compound(
            data.clone(),
        )))
    }
    /// Overwrite all 27 slots of a storage minecart (`ScreenContainer` clicks).
    pub fn set_cart_slots(&mut self, id: u64, slots: [Option<ItemStack>; 27]) -> bool {
        let Some(data) = self.entities.cart_data(id) else {
            return false;
        };
        let old = bta_core::nbt::NbtTag::Compound(data.clone());
        let encoded = Container::Chest(slots).encode(BlockPos { x: 0, y: 0, z: 0 }, Some(&old));
        match encoded.get("Items") {
            Some(items) => self.entities.set_cart_items(id, items.clone()),
            None => false,
        }
    }
    /// Sneaking with an empty hand on a storage minecart takes its chest: the cart
    /// becomes a plain minecart, the chest goes to the inventory and the contents
    /// follow it (whatever does not fit is dropped at the cart).
    pub(super) fn pickup_cart_chest(&mut self, id: u64) -> bool {
        let Some(slots) = self.cart_slots(id) else {
            return false;
        };
        let at = self
            .entities
            .entity_position(id)
            .unwrap_or(self.player.position)
            + DVec3::Y * 0.5;
        if let Some(data) = self.entities.data_mut(id) {
            data.insert("Type".into(), bta_core::nbt::NbtTag::Int(0));
            data.remove("Items");
        }
        if self.cart_screen == Some(id) {
            self.cart_screen = None;
            self.screen = None;
        }
        let chest = ItemStack::new(CART_CHEST, 1);
        for stack in std::iter::once(chest).chain(slots.into_iter().flatten()) {
            let left = self.inventory.insert(stack, &self.registry);
            if left > 0 {
                self.drop_stack(
                    ItemStack {
                        count: left,
                        ..stack
                    },
                    at,
                    DVec3::Y * 0.1,
                );
            }
        }
        true
    }
    pub fn click_cart_slot(&mut self, id: u64, slot: u8, player_slot: Option<u8>) -> bool {
        let Some(mut slots) = self.cart_slots(id) else {
            return false;
        };
        let Some(target) = slots.get_mut(usize::from(slot)) else {
            return false;
        };
        if !self.transfer_slot(target, player_slot) {
            return false;
        }
        let data = self.entities.data_mut(id).unwrap();
        let old = bta_core::nbt::NbtTag::Compound(data.clone());
        let encoded = Container::Chest(slots).encode(BlockPos { x: 0, y: 0, z: 0 }, Some(&old));
        data.insert("Items".into(), encoded.get("Items").unwrap().clone());
        true
    }
}

/// `minecraft:block/chest_planks_oak`, the chest a storage minecart carries.
const CART_CHEST: u16 = 682;
pub type FlagCanvas = ([u8; 384], [Option<ItemStack>; 3]);
pub type BasketItems = std::collections::BTreeMap<(u16, i16), u32>;
impl Sim {
    pub fn flag(&self, p: BlockPos) -> Option<FlagCanvas> {
        if let Container::Flag { pixels, colors, .. } = self.world.container(p)? {
            Some((pixels, colors))
        } else {
            None
        }
    }
    pub fn set_flag(
        &mut self,
        p: BlockPos,
        pixels: [u8; 384],
        colors: [Option<ItemStack>; 3],
    ) -> bool {
        let flipped = self.flag_flipped(p).unwrap_or(true);
        pixels.iter().all(|&v| v < 4)
            && self.world.set_container(
                p,
                Container::Flag {
                    pixels,
                    colors,
                    flipped,
                },
            )
    }
    /// `TileEntityFlag.flipped`.
    pub fn flag_flipped(&self, p: BlockPos) -> Option<bool> {
        match self.world.container(p)? {
            Container::Flag { flipped, .. } => Some(flipped),
            _ => None,
        }
    }
    /// Toggle `TileEntityFlag.flipped` (`ScreenFlagEditor` flip button).
    pub fn toggle_flag_flip(&mut self, p: BlockPos) -> bool {
        match self.world.container(p) {
            Some(Container::Flag {
                pixels,
                colors,
                flipped,
            }) => self.world.set_container(
                p,
                Container::Flag {
                    pixels,
                    colors,
                    flipped: !flipped,
                },
            ),
            _ => false,
        }
    }
    pub fn basket(&self, p: BlockPos) -> Option<BasketItems> {
        if let Container::Basket { items } = self.world.container(p)? {
            Some(items)
        } else {
            None
        }
    }
    fn basket_units(&self, items: &BasketItems) -> u64 {
        items
            .iter()
            .map(|(&(id, _), &n)| {
                u64::from(n) * u64::from(64 / inventory::maximum(&self.registry, id).clamp(1, 64))
            })
            .sum()
    }
    /// Units a basket's contents occupy (`64 / maxStack` per item, out of 1728).
    pub fn basket_used_units(&self, items: &BasketItems) -> u64 {
        self.basket_units(items)
    }
    /// `BlockLogicBasket.onInteracted`: move everything into the player inventory,
    /// keeping leftovers. True if the basket had contents (even if none fit).
    pub fn withdraw_basket(&mut self, p: BlockPos) -> bool {
        let Some(items) = self.basket(p) else {
            return false;
        };
        if items.is_empty() {
            return false;
        }
        let mut left = BasketItems::new();
        for (&(id, meta), &count) in &items {
            let limit = u32::from(inventory::maximum(&self.registry, id).max(1));
            let mut remaining = count;
            while remaining > 0 {
                let n = remaining.min(limit) as u16;
                let rest = self
                    .inventory
                    .insert(ItemStack { id, meta, count: n }, &self.registry);
                remaining -= u32::from(n - rest);
                if rest > 0 {
                    break;
                }
            }
            if remaining > 0 {
                left.insert((id, meta), remaining);
            }
        }
        self.set_basket(p, left);
        true
    }
    /// `TileEntityBasket.dropContents`: split by max stack size, spawn at random
    /// offsets inside the tile and clear the basket.
    pub fn basket_drop_contents(&mut self, p: BlockPos) -> bool {
        let Some(items) = self.basket(p) else {
            return false;
        };
        for (&(id, meta), &count) in &items {
            let limit = u32::from(inventory::maximum(&self.registry, id).max(1));
            let mut remaining = count;
            while remaining > 0 {
                let n = remaining.min(limit);
                remaining -= n;
                let r = &mut self.drop_rng;
                let pos = DVec3::new(
                    f64::from(p.x) + 0.1 + 0.8 * f64::from(r.next_float()),
                    f64::from(p.y) + 0.1 + 0.8 * f64::from(r.next_float()),
                    f64::from(p.z) + 0.1 + 0.8 * f64::from(r.next_float()),
                );
                let vel = DVec3::new(
                    r.next_gaussian() * 0.05,
                    r.next_gaussian() * 0.05 + 0.25,
                    r.next_gaussian() * 0.05,
                );
                self.drop_stack(
                    ItemStack {
                        id,
                        meta,
                        count: n as u16,
                    },
                    pos,
                    vel,
                );
            }
        }
        self.set_basket(p, BasketItems::new())
    }
    /// `TileEntityBasket.tick`: absorb dropped items in `[p, p + (1, 2, 1)]` up to
    /// 1728 units.
    pub(super) fn basket_tick(&mut self, p: BlockPos) {
        let Some(mut items) = self.basket(p) else {
            return;
        };
        let mut used = self.basket_units(&items);
        let area = Aabb {
            min_x: f64::from(p.x),
            min_y: f64::from(p.y),
            min_z: f64::from(p.z),
            max_x: f64::from(p.x) + 1.0,
            max_y: f64::from(p.y) + 2.0,
            max_z: f64::from(p.z) + 1.0,
        };
        let reg = self.registry.clone();
        let mut changed = false;
        self.entities.absorb_dropped(area, |s| {
            let units = u64::from(64 / inventory::maximum(&reg, s.id).clamp(1, 64));
            let n = (1728u64.saturating_sub(used) / units).min(u64::from(s.count)) as u16;
            if n > 0 {
                *items.entry((s.id, s.meta)).or_default() += u32::from(n);
                used += u64::from(n) * units;
                changed = true;
            }
            n
        });
        if changed {
            self.set_basket(p, items);
        }
    }
    pub fn set_basket(&mut self, p: BlockPos, items: BasketItems) -> bool {
        self.basket_units(&items) <= 1728
            && self.world.set_container(p, Container::Basket { items })
    }
    pub fn activator(&self, p: BlockPos) -> Option<([Option<ItemStack>; 9], u8)> {
        if let Container::Activator {
            slots,
            stack_selector,
        } = self.world.container(p)?
        {
            Some((slots, stack_selector))
        } else {
            None
        }
    }
    pub fn set_activator(
        &mut self,
        p: BlockPos,
        slots: [Option<ItemStack>; 9],
        stack_selector: u8,
    ) -> bool {
        stack_selector < 9
            && self.world.set_container(
                p,
                Container::Activator {
                    slots,
                    stack_selector,
                },
            )
    }
    pub fn seat(&self, p: BlockPos) -> Option<bool> {
        if let Container::Seat { occupied } = self.world.container(p)? {
            Some(occupied)
        } else {
            None
        }
    }
    pub fn set_seat(&mut self, p: BlockPos, occupied: bool) -> bool {
        if self.seat(p).is_none() {
            return false;
        }
        if occupied {
            if self.seated != Some(p) {
                self.dismount();
            }
            self.seated = Some(p);
            self.player.position = effects::center(p);
            self.player.velocity = DVec3::ZERO;
        } else if self.seated == Some(p) {
            self.dismount();
        }
        self.world.set_container(p, Container::Seat { occupied })
    }
    pub(super) fn use_special_tile(&mut self, p: BlockPos) -> bool {
        match self.world.block(p) {
            512 => {
                let m = self.world.meta(p);
                self.world
                    .set_block(p, 512, (m & 3) | (m.wrapping_add(4) & 12));
                true
            }
            611 => self.set_seat(p, self.seated != Some(p)),
            // `BlockLogicBasket.onInteracted`: no GUI, the held stack is never
            // inserted. Sneaking with a stack bypasses the basket entirely.
            900 if self.player.crouched && self.inventory.held().is_some() => false,
            900 => self.withdraw_basket(p),
            _ => false,
        }
    }

    pub fn paint_block(&mut self, p: BlockPos) -> bool {
        let Some(mut brush) = self.inventory.held() else {
            return false;
        };
        let Some(dye) = brush.brush_color() else {
            return false;
        };
        let color = 15 - dye;
        let id = self.world.block(p);
        let (painted, upper) = match id {
            50 | 51 => (51, false),
            80 | 81 => (81, false),
            90 | 91 => (91, true),
            110 => (110, false),
            140 | 154 => (154, true),
            160 | 171 => (171, true),
            471 | 472 => (472, true),
            491 | 493 => (493, true),
            570 | 573 => (573, true),
            682 | 683 => (683, true),
            710 | 713 => (713, true),
            711 | 714 => (714, true),
            850..=853 => (id, false),
            _ => return false,
        };
        let data = self.world.meta(p);
        let meta = if upper {
            (data & 15) | (color << 4)
        } else {
            (data & 0xf0) | color
        };
        if !self.world.set_block(p, painted, meta) {
            return true;
        }
        if !self.player.creative {
            if brush.meta & 127 >= 64 {
                brush.set_brush_color(None);
            } else {
                brush.meta += 1;
            }
            self.inventory.slots[self.inventory.active_slot_index()] = Some(brush);
        }
        true
    }
}
