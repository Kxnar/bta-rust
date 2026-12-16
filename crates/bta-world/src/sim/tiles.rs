use super::*;
use bta_core::nbt::NbtTag as Tag;

impl Sim {
    pub fn tile_entities(&self) -> impl Iterator<Item = (BlockPos, Container)> + '_ {
        self.world.tile_entities_with_data().map(|(p, c, _)| (p, c))
    }
    pub(crate) fn open_tile_entity(&mut self, p: BlockPos) -> bool {
        self.upgrade_legacy_chest(p);
        self.screen = Some(match self.world.block(p) {
            WORKBENCH => Screen::Workbench(p),
            561 | 680..=683 | DISPENSER | 670..=671 => Screen::Chest(p),
            660..=663 => Screen::Furnace(p),
            _ => return false,
        });
        true
    }
    pub fn set_sign_lines(&mut self, p: BlockPos, lines: [String; 4]) -> bool {
        self.world.set_container(p, Container::Sign(lines))
    }
    pub fn craft_3x3(&mut self, grid: &mut [Option<ItemStack>; 9]) -> Option<ItemStack> {
        let (item, acid_conversion) = self.registry.recipes.iter().find_map(|recipe| {
            if recipe.recipe_type == "procedural:RecipeEntryMapDuplication" {
                return maps::duplicate(grid).map(|item| (item, false));
            }
            inventory::craft_grid(&self.registry, recipe, grid).map(|item| {
                (
                    item,
                    recipe
                        .name
                        .starts_with("minecraft:workbench/acid_conversion_"),
                )
            })
        })?;
        self.crafted_recipe(item, acid_conversion);
        Some(item)
    }
    /// `BlockLogicChestLegacy.updateLegacyChest`: using an old chest turns it, and
    /// an old chest beside it, into current chests with the same contents.
    fn upgrade_legacy_chest(&mut self, p: BlockPos) {
        const FACING: [Direction; 4] = [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
        ];
        let legacy = |w: &World, p| matches!(w.block(p), 680 | 681);
        if !legacy(&self.world, p) {
            return;
        }
        let w = &self.world;
        let opaque = |q| w.blocks.is_opaque(w.block(q));
        let other = [
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
        ]
        .into_iter()
        .find(|&d| legacy(w, p.offset(d)));
        let facing = match other {
            None => [
                Direction::South,
                Direction::North,
                Direction::West,
                Direction::East,
            ]
            .into_iter()
            .find(|&d| opaque(p.offset(d.opposite())) && !opaque(p.offset(d)))
            .unwrap_or(Direction::South),
            Some(o) => {
                let (front, back) = match o {
                    Direction::North | Direction::South => (Direction::East, Direction::West),
                    _ => (Direction::South, Direction::North),
                };
                if opaque(p.offset(front)) || opaque(p.offset(o).offset(front)) {
                    back
                } else {
                    front
                }
            }
        };
        let turn = FACING.iter().position(|&d| d == facing).unwrap() as u8;
        // The left half's partner lies a quarter turn back from the front.
        let left = FACING[usize::from(turn + 3) % 4];
        let half = match other {
            None => 0,
            Some(o) if o == left => 1,
            Some(_) => 2,
        };
        let contents = |w: &World, q| w.container(q).unwrap_or(Container::Chest([None; 27]));
        let mut cells = vec![(p, half, contents(w, p))];
        if let Some(o) = other {
            let q = p.offset(o);
            cells.push((q, 3 - half, contents(w, q)));
            if matches!(facing, Direction::North | Direction::East) {
                let [a, b] = &mut cells[..] else {
                    unreachable!()
                };
                std::mem::swap(&mut a.2, &mut b.2);
            }
        }
        for (q, half, items) in cells {
            let old = self.world.meta(q);
            let mut meta = old & 0xf0 | half << 2 | turn;
            let id = if self.world.block(q) == 681 {
                meta |= old << 4;
                683
            } else {
                682
            };
            self.world.set_block(q, id, meta);
            self.world.set_container(q, items);
        }
    }
    /// Both halves in Java inventory order (LEFT first), from either opening position.
    pub fn chest_pair(&self, p: BlockPos) -> Option<[BlockPos; 2]> {
        // A legacy chest's metadata says nothing about halves.
        if !(682..=683).contains(&self.world.block(p)) {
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
        if !(682..=683).contains(&self.world.block(q))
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
    /// Two half-block steps, then finalTick on the following tile update.
    fn tick_moving_block(&mut self, p: BlockPos) {
        let Some(tag) = self.world.tile_tag(p) else {
            return;
        };
        let lifetime = tag.get_int("lifetime").unwrap_or(0);
        if lifetime < 2 {
            if let Some((bounds, delta)) = crate::physics::piston_motion(&self.world, p, tag) {
                let swept = bounds.expand(delta.x, delta.y, delta.z);
                if !self.player.flying && swept.intersects(&self.player.bounds()) {
                    let motion = crate::physics::move_body(
                        &self.world,
                        self.player.bounds(),
                        delta,
                        self.player.grounded,
                        0.5,
                    );
                    self.player.position += motion.delta;
                }
                self.entities.piston_move(&self.world, swept, delta);
            }
            self.world.advance_piston(p, lifetime + 1);
        } else {
            self.finish_piston_move(p);
        }
    }

    pub(super) fn finish_piston_move(&mut self, p: BlockPos) {
        let Some(Tag::Compound(mut fields)) = self.world.take_tile(p) else {
            return;
        };
        let id = match fields.get("blockId") {
            Some(Tag::Int(n)) => u16::try_from(*n)
                .ok()
                .filter(|&id| id != 523 && crate::world::known_block(id))
                .unwrap_or(AIR),
            _ => AIR,
        };
        let data = match fields.get("blockData") {
            Some(Tag::Int(n)) => *n as u8,
            _ => 0,
        };
        self.world.set_block(p, id, data);
        if id != AIR
            && let Some(tile @ Tag::Compound(_)) = fields.remove("tileEntity")
        {
            self.world.restore_tile(p, tile);
        }
    }
    pub(super) fn tick_machines(&mut self) -> (Vec<BlockPos>, Vec<BlockPos>) {
        let mut meshes = Vec::new();
        let mut spawners = Vec::new();
        for p in self.world.furnaces() {
            if matches!(self.world.block(p), 600 | 601) {
                meshes.push(p);
                continue;
            }
            if matches!(self.world.block(p), 920..=923) {
                self.world.tick_jar(p);
                continue;
            }
            if self.world.block(p) == 523 {
                self.tick_moving_block(p);
                continue;
            }
            if self.world.block(p) == BASKET {
                self.basket_tick(p);
                continue;
            }
            let Some(mut machine) = self.world.container(p) else {
                continue;
            };
            if matches!(machine, Container::MobSpawner { .. }) {
                spawners.push(p);
                continue;
            }
            let old = machine.clone();
            let block = self.world.block(p);
            let next = self.tick_machine(&mut machine, block, Some(p));
            if next != block || old != machine {
                self.world.set_block(p, next, self.world.meta(p));
                self.world.set_container(p, machine);
            }
        }
        (spawners, meshes)
    }

    pub(super) fn tick_meshes(&mut self, positions: &[BlockPos]) {
        let claims = self
            .entities
            .siphon_items(&self.world, positions, self.player.position);
        for _ in 0..claims {
            self.award("down_the_drain");
        }
    }

    pub(super) fn tick_spawners(&mut self, spawners: Vec<BlockPos>) {
        for p in spawners {
            if self.world.block(p) != MOB_SPAWNER {
                continue;
            }
            if let Some(Container::MobSpawner {
                entity_id,
                mut delay,
            }) = self.world.container(p)
            {
                let old = delay;
                self.spawner_tick(p, &entity_id, &mut delay);
                if delay != old {
                    self.world
                        .set_container(p, Container::MobSpawner { entity_id, delay });
                }
            }
        }
    }

    pub(super) fn tick_machine(
        &mut self,
        machine: &mut Container,
        block: u16,
        pos: Option<BlockPos>,
    ) -> u16 {
        // Java tests the decremented burn timer on furnaces, but the fuel
        // duration on trommels. Cobble netherrack lights the block without heat.
        let light_empty = |fuel: &mut Option<ItemStack>, eligible: bool| {
            if eligible
                && (pos.is_none() || block & 1 == 0)
                && fuel.is_some_and(|s| s.id == COBBLE_NETHERRACK)
            {
                inventory::consume(fuel, 1);
                true
            } else {
                false
            }
        };
        let (was_burning, burning, light) = match machine {
            Container::Furnace(f) => {
                let before = f.burn_ticks;
                let light = light_empty(&mut f.fuel, before <= 1 && f.input.is_none());
                f.tick(&self.registry);
                (before > 0, f.burn_ticks > 0, light)
            }
            Container::BlastFurnace(f) => {
                let before = f.burn_ticks;
                let empty = f.slots[..2].iter().all(Option::is_none);
                let light = light_empty(&mut f.slots[2], before <= 1 && empty);
                f.tick(&self.registry);
                (before > 0, f.burn_ticks > 0, light)
            }
            Container::Trommel(t) => {
                let before = t.burn_ticks;
                let empty = t.slots[..4].iter().all(Option::is_none);
                let light = light_empty(&mut t.slots[4], t.max_burn_ticks == 0 && empty);
                if let Some(recipe) = t.advance(&self.registry) {
                    let item = self.machine_rng.roll(&self.registry, recipe);
                    self.eject_trommel(pos, item);
                }
                (before > 0, t.burn_ticks > 0, light)
            }
            _ => return block,
        };
        if was_burning != burning {
            block & !1 | u16::from(burning)
        } else if light {
            block | 1
        } else {
            block
        }
    }

    fn fill_trommel_chest(&mut self, q: BlockPos, item: &mut ItemStack) -> bool {
        let pair = self.chest_pair(q);
        let mut empty = None;
        for dest in pair
            .into_iter()
            .flatten()
            .chain(pair.is_none().then_some(q))
        {
            let Some(Container::Chest(mut slots)) = self.world.container(dest) else {
                continue;
            };
            let mut changed = false;
            for (index, slot) in slots.iter_mut().enumerate() {
                let Some(current) = slot else {
                    empty.get_or_insert((dest, index));
                    continue;
                };
                if current.id != item.id || current.meta != item.meta {
                    continue;
                }
                let limit = current.max_stack_size(&self.registry);
                // TileEntityTrommel increments the destination before testing the remainder.
                while current.count < limit {
                    current.count += 1;
                    changed = true;
                    if item.count == 0 {
                        break;
                    }
                    item.count -= 1;
                }
                if item.count == 0 {
                    break;
                }
            }
            if changed {
                self.world.set_container(dest, Container::Chest(slots));
            }
            if item.count == 0 {
                return true;
            }
        }
        if let Some((dest, index)) = empty
            && let Some(Container::Chest(mut slots)) = self.world.container(dest)
        {
            slots[index] = Some(*item);
            self.world.set_container(dest, Container::Chest(slots));
            return true;
        }
        false
    }

    fn eject_trommel(&mut self, pos: Option<BlockPos>, item: Option<ItemStack>) {
        let outlet = pos.map(|p| match self.world.meta(p) & 7 {
            2 => p.offset(Direction::West),
            3 => p.offset(Direction::East),
            4 => p.offset(Direction::South),
            5 => p.offset(Direction::North),
            _ => p,
        });
        let air = outlet.filter(|&q| self.world.block(q) == AIR);
        let p = pos.unwrap_or_else(|| BlockPos::from_coords(self.player.position.to_array()));
        let center = effects::center(p);
        let direction = air.map_or(DVec3::ZERO, |q| effects::center(q) - center);
        if let Some(mut out) = item {
            if let Some(q) = outlet
                && self.fill_trommel_chest(q, &mut out)
            {
                return;
            }
            if air.is_some() {
                let lifetime = self.rule_integer("itemDespawnDelay", 600);
                self.entities
                    .trommel_item(out, center + direction * 0.5, direction, lifetime);
            } else {
                self.drop_mined_item(p, out);
            }
        }
        let random = self.machine_rng.tile(pos.map(|p| (self.dimension, p)));
        if random.next_int_bounded(4000) == 0 {
            let [x, y, z] = [(); 3].map(|_| random.next_gaussian() as f32 * 0.05);
            let velocity = DVec3::new(x.into(), (y + 0.2).into(), z.into());
            let origin = if let Some(q) = air {
                effects::center(q)
            } else if pos.is_some() {
                center + DVec3::new(-0.375, 0.5, -0.375)
            } else {
                self.player.position + DVec3::new(0.125, 1.62, 0.125)
            };
            self.entities
                .trommel_slime(origin, velocity, direction, random.next_float() * 360.);
        }
    }
}
impl Sim {
    /// `BlockLogicChest.isChest`: both the plain and painted `BlockLogicChest` blocks.
    fn is_double_chest_block(id: u16) -> bool {
        matches!(id, 682 | 683)
    }
    /// `BlockLogicChest.isSingleChestWithDirection`.
    fn single_chest_with_direction(&self, q: BlockPos, direction: u8) -> bool {
        let meta = self.world.meta(q);
        Self::is_double_chest_block(self.world.block(q)) && meta & 12 == 0 && meta & 3 == direction
    }
    fn set_chest_type(&mut self, q: BlockPos, kind: u8) {
        let id = self.world.block(q);
        if Self::is_double_chest_block(id) {
            let meta = self.world.meta(q);
            self.world.set_block(q, id, meta & !12 | kind << 2);
        }
    }
    /// `BlockLogicChest.onPlacedByMob`. `sneak` is `Some(clicked face)` while
    /// the player is crouching, and `None` for ordinary placement.
    pub(super) fn join_chest(&mut self, p: BlockPos, id: u16, m: u8, sneak: Option<Direction>) {
        // INV-08/INV-20: only the `BlockLogicChest` blocks pair, whichever
        // of the plain and painted blocks sit on either side.
        if !Self::is_double_chest_block(id) {
            return;
        }
        let compass = [
            Direction::West,
            Direction::North,
            Direction::East,
            Direction::South,
        ];
        let mut direction = m & 3;
        let mut kind = 0;
        if let Some(face) = sneak {
            // Crouching: only a horizontal click on a single chest adopts it.
            if Direction::HORIZONTAL.contains(&face) {
                let placed_on = p.offset(face.opposite());
                let meta = self.world.meta(placed_on);
                if Self::is_double_chest_block(self.world.block(placed_on)) && meta & 12 == 0 {
                    let left = compass[usize::from(meta & 3)];
                    if face == left {
                        self.set_chest_type(placed_on, 1);
                        kind = 2;
                        direction = meta & 3;
                    } else if face == left.opposite() {
                        self.set_chest_type(placed_on, 2);
                        kind = 1;
                        direction = meta & 3;
                    }
                }
            }
        } else {
            let left = compass[usize::from(direction)];
            let a = p.offset(left);
            let b = p.offset(left.opposite());
            let a_single = self.single_chest_with_direction(a, direction);
            let b_single = self.single_chest_with_direction(b, direction);
            if a_single && !b_single {
                kind = 1;
                self.set_chest_type(a, 2);
            } else if b_single && !a_single {
                kind = 2;
                self.set_chest_type(b, 1);
            }
        }
        let meta = m & 0xf0 | kind << 2 | direction;
        if meta != self.world.meta(p) {
            self.world.set_block(p, id, meta);
        }
    }
    /// `BlockLogicChest.checkIfOtherHalfExists`, run from `onNeighborChanged`.
    pub(super) fn check_chest_other_half(&mut self, p: BlockPos) {
        let id = self.world.block(p);
        if !Self::is_double_chest_block(id) {
            return;
        }
        let meta = self.world.meta(p);
        let kind = (meta >> 2) & 3;
        if kind == 0 || kind == 3 {
            return;
        }
        let direction = meta & 3;
        let left = [
            Direction::West,
            Direction::North,
            Direction::East,
            Direction::South,
        ][usize::from(direction)];
        let other = p.offset(if kind == 1 { left } else { left.opposite() });
        let other_meta = self.world.meta(other);
        let valid = Self::is_double_chest_block(self.world.block(other))
            && other_meta & 3 == direction
            && (other_meta >> 2) & 3 == 3 - kind;
        if !valid {
            self.world.set_block(p, id, meta & !12);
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
    pub(crate) fn click_cart_slot(&mut self, id: u64, slot: u8, player_slot: Option<u8>) -> bool {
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

pub(crate) type FlagCanvas = ([u8; 384], [Option<ItemStack>; 3]);
pub(crate) type BasketItems = std::collections::BTreeMap<(u16, i16), u32>;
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
    pub(crate) fn flag_flipped(&self, p: BlockPos) -> Option<bool> {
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
    pub(crate) fn basket(&self, p: BlockPos) -> Option<BasketItems> {
        if let Container::Basket { items } = self.world.container(p)? {
            Some(items)
        } else {
            None
        }
    }
    pub(crate) fn basket_units(&self, items: &BasketItems) -> u64 {
        items
            .iter()
            .map(|(&(id, _), &n)| u64::from(n) * u64::from(self.world.blocks.basket_unit_cost(id)))
            .sum()
    }
    /// `BlockLogicBasket.onInteracted`: move everything into the player inventory,
    /// keeping leftovers. True if the basket had contents (even if none fit).
    pub(crate) fn withdraw_basket(&mut self, p: BlockPos) -> bool {
        if self.world.block(p) != BASKET {
            return false;
        }
        let Some(Tag::Compound(mut tile)) = self.world.tile_tag(p).cloned() else {
            return false;
        };
        let Some(Tag::List { items, .. }) = tile.get_mut("Items") else {
            return false;
        };
        if items.is_empty() {
            return false;
        }
        // The aggregate basket view merges entries with equal id and damage.
        // Insert each native stack in order so partial withdrawals retain its Data.
        let mut changed = false;
        items.retain_mut(|entry| {
            let (Some(id), Some(count)) = (entry.get_short("id"), entry.get_short("Count")) else {
                return true;
            };
            if count <= 0 {
                return true;
            }
            let stack = ItemStack::from_item_data(
                id as u16,
                count as u16,
                entry.get_short("Damage").unwrap_or(0),
                entry.get("Data"),
            );
            let left = self.inventory.insert(stack, &self.registry);
            if left == stack.count {
                return true;
            }
            changed = true;
            if left == 0 {
                return false;
            }
            if let Tag::Compound(fields) = entry {
                fields.insert("Count".into(), Tag::Short(left as i16));
            }
            true
        });
        if tile.remove(containers::BASKET_CACHE).is_some() || changed {
            self.world.restore_tile(p, Tag::Compound(tile));
        }
        true
    }
    /// `TileEntityBasket.dropContents`: split by max stack size, spawn at random
    /// offsets inside the tile and clear the basket.
    pub(crate) fn basket_drop_contents(&mut self, p: BlockPos) -> bool {
        if self.world.block(p) != BASKET {
            return false;
        }
        let Some(tile) = self.world.tile_tag(p).cloned() else {
            return false;
        };
        self.spill_basket(p, &tile);
        self.set_basket(p, BasketItems::new())
    }

    pub(super) fn spill_basket(&mut self, p: BlockPos, tile: &Tag) {
        for entry in tile.get_list("Items").unwrap_or_default() {
            let Some(id) = entry.get_short("id") else {
                continue;
            };
            let limit = inventory::maximum(&self.registry, id as u16).clamp(1, 127);
            let mut remaining = entry.get_short("Count").unwrap_or(0).max(0) as u16;
            while remaining > 0 {
                let count = remaining.min(limit);
                remaining -= count;
                let mut fields = entry.as_compound().unwrap().clone();
                fields.insert("Count".into(), Tag::Byte(count as i8));
                // BasketEntry IDs are native, unlike an unversioned stack's.
                fields.insert("Expanded".into(), Tag::Byte(1));
                fields.insert("Version".into(), Tag::Int(19135));
                let item = Tag::Compound(fields);
                let stack = save_state::stack(&item).unwrap();
                let r = &mut self.drop_rng;
                let mut offset =
                    |coord: i32| f64::from(coord as f32 + (0.1 + 0.8 * r.next_float()));
                let pos = DVec3::new(offset(p.x), offset(p.y), offset(p.z));
                let mut speed = || r.next_gaussian() as f32 * 0.05;
                let velocity = DVec3::new(speed().into(), (speed() + 0.25).into(), speed().into());
                self.spawn_tagged_stack(stack, &item, pos, velocity);
            }
        }
    }

    pub(super) fn basket_tick(&mut self, p: BlockPos) {
        let Some(mut tile) = self.world.tile_tag(p).cloned() else {
            return;
        };
        let origin = DVec3::new(p.x.into(), p.y.into(), p.z.into());
        if self.collect_basket(&mut tile, origin) {
            self.world.restore_tile(p, tile);
        }
    }

    pub(super) fn collect_basket(&mut self, tile: &mut Tag, origin: DVec3) -> bool {
        let Tag::Compound(fields) = tile else {
            return false;
        };
        let cached = fields.get(containers::BASKET_CACHE).and_then(|t| match t {
            Tag::Int(n) => Some(*n as u64),
            _ => None,
        });
        let Tag::List { items, elem_tag } =
            fields.entry("Items".into()).or_insert_with(|| Tag::List {
                elem_tag: 10,
                items: Vec::new(),
            })
        else {
            return false;
        };
        let mut used = containers::basket_units(items, &self.world.blocks);
        if used >= containers::BASKET_CAPACITY {
            return false;
        }
        let area = Aabb {
            min_x: origin.x,
            min_y: origin.y,
            min_z: origin.z,
            max_x: origin.x + 1.,
            max_y: origin.y + 2.,
            max_z: origin.z + 1.,
        };
        // TileEntityBasket.tick checks actual contents before each candidate,
        // but importItemStack uses the same cached capacity for the whole tick.
        let cached = cached.unwrap_or(used);
        let mut changed = false;
        let mut refresh = false;
        self.entities.absorb_dropped(area, |stack| {
            if used >= containers::BASKET_CAPACITY || stack.count == 0 {
                return 0;
            }
            let units = u64::from(self.world.blocks.basket_unit_cost(stack.id));
            let n = (containers::BASKET_CAPACITY.saturating_sub(cached) / units)
                .min(u64::from(stack.count)) as u16;
            refresh = n > 0;
            if !refresh {
                return 0;
            }
            *elem_tag = 10; // Native empty lists can have TAG_End as their element type.
            containers::add_basket_stack(items, ItemStack { count: n, ..stack });
            used += u64::from(n) * units;
            changed = true;
            n
        });
        if refresh {
            fields.remove(containers::BASKET_CACHE);
        } else if changed {
            fields.insert(containers::BASKET_CACHE.into(), Tag::Int(cached as i32));
        }
        changed
    }
    pub fn set_basket(&mut self, p: BlockPos, items: BasketItems) -> bool {
        self.basket_units(&items) <= containers::BASKET_CAPACITY
            && self.world.set_container(p, Container::Basket { items })
    }
    pub fn activator(&self, p: BlockPos) -> Option<([Option<ItemStack>; 9], u8)> {
        if let Container::Activator {
            slots,
            stack_selector,
            ..
        } = self.world.container(p)?
        {
            Some((slots, stack_selector))
        } else {
            None
        }
    }
    pub fn toggle_activator_lock(&mut self, p: BlockPos, slot: usize) -> bool {
        let Some(Container::Activator {
            slots,
            mut stack_selector,
            mut locked_slots,
        }) = self.world.container(p)
        else {
            return false;
        };
        if slots.get(slot) != Some(&None) {
            return false;
        }
        locked_slots ^= 1 << slot;
        if locked_slots & (1 << stack_selector) != 0 {
            stack_selector = next_activator_slot(stack_selector, locked_slots);
        }
        self.world.set_container(
            p,
            Container::Activator {
                slots,
                stack_selector,
                locked_slots,
            },
        )
    }
    pub(crate) fn seat(&self, p: BlockPos) -> Option<bool> {
        if let Container::Seat { occupied } = self.world.container(p)? {
            Some(occupied)
        } else {
            None
        }
    }
    pub(crate) fn set_seat(&mut self, p: BlockPos, occupied: bool) -> bool {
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
    pub(super) fn use_gold_mesh(&mut self, pos: BlockPos, held: Option<ItemStack>) -> bool {
        let Some(Container::MeshGold { filter }) = self.world.container(pos) else {
            return false;
        };
        if !self.player.creative()
            && let Some(previous) = filter
        {
            let count = self.inventory.insert(previous, &self.registry);
            if count > 0 {
                self.drop_stack(
                    ItemStack { count, ..previous },
                    self.player.position,
                    DVec3::ZERO,
                );
            }
        }
        let next = held
            .filter(|stack| stack.count > 0)
            .map(|stack| ItemStack { count: 1, ..stack });
        if next.is_some() && !self.player.creative() {
            self.inventory.take_one();
        }
        self.world
            .set_container(pos, Container::MeshGold { filter: next });
        next.is_some() || filter.is_some() || !self.player.creative()
    }
    pub(super) fn use_special_tile(&mut self, p: BlockPos) -> bool {
        match self.world.block(p) {
            712 if !self.player.crouched || self.inventory.held().is_none() => {
                if !matches!(self.world.container(p), Some(Container::Flag { .. })) {
                    return true;
                }
                if self
                    .inventory
                    .held()
                    .is_some_and(|stack| matches!(stack.id, 16486 | 16526))
                {
                    return false;
                }
                let tile = self.world.tile_tag(p);
                let owner = tile
                    .and_then(|tag| {
                        tag.get_long("OwnerUUID_msb")
                            .zip(tag.get_long("OwnerUUID_lsb"))
                    })
                    .map(|(hi, lo)| (u128::from(hi as u64) << 64) | u128::from(lo as u64));
                if owner.is_some_and(|owner| {
                    owner != crate::entities::local_owner(&self.world).unwrap_or_default()
                }) {
                    return false;
                }
                self.screen = Some(Screen::Chest(p));
                true
            }
            512 => {
                let m = self.world.meta(p);
                self.world
                    .set_block(p, 512, (m & 3) | (m.wrapping_add(4) & 12));
                true
            }
            // `BlockLogicBasket.onInteracted`: no GUI, the held stack is never
            // inserted. Sneaking with a stack bypasses the basket entirely.
            900 if self.player.crouched && self.inventory.held().is_some() => false,
            900 => self.withdraw_basket(p),
            _ => false,
        }
    }

    pub fn paint_block(&mut self, p: BlockPos) -> bool {
        let Some(brush) = self.inventory.held() else {
            return false;
        };
        let Some(dye) = brush.brush_color() else {
            return false;
        };
        let color = 15 - dye;
        let id = self.world.block(p);
        if self.player.crouched
            && matches!(id, 710 | 711 | 713 | 714)
            && matches!(self.world.container(p), Some(Container::Sign(_)))
        {
            if !self.set_sign_ink(p, color) {
                return false;
            }
            self.consume_brush_paint(brush);
            return true;
        }
        if matches!(id, PORTAL_NETHER | PORTAL_DRIFT) {
            if crate::portal::color_from_meta(self.world.meta(p)) == color {
                return false;
            }
            self.world.set_portal_color(p, color);
            self.consume_brush_paint(brush);
            return true;
        }
        if matches!(id, 590 | 591 | 594 | 595) {
            let data = self.world.meta(p);
            if id >= 594 && data >> 4 == color {
                return false;
            }
            let lower = if id & 1 == 0 {
                p
            } else {
                p.offset(Direction::Down)
            };
            let meta = (data & 15) | (color << 4);
            self.world.set_block(lower, 594, meta);
            self.world.set_block(lower.offset(Direction::Up), 595, meta);
            self.consume_brush_paint(brush);
            return true;
        }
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
        let old_color = if upper { data >> 4 } else { data & 15 };
        if id == painted && old_color == color {
            return false;
        }
        let meta = if upper {
            (data & 15) | (color << 4)
        } else {
            color
        };
        if !self.world.set_block(p, painted, meta) {
            return true;
        }
        self.consume_brush_paint(brush);
        true
    }

    pub(super) fn consume_brush_paint(&mut self, mut brush: ItemStack) {
        if brush.meta & 127 >= 64 {
            brush.set_brush_color(None);
            brush.meta = 64;
        } else if !self.player.creative() {
            brush.meta += 1;
        }
        self.inventory.slots[self.inventory.active_slot_index()] = Some(brush);
    }
}

pub(super) fn next_activator_slot(current: u8, locked: u16) -> u8 {
    (1..=9)
        .map(|n| (current + n) % 9)
        .find(|n| locked & (1 << n) == 0)
        .unwrap_or(0)
}

#[cfg(test)]
mod trommel_tests {
    use super::*;

    #[test]
    fn trommel_output_merging_and_slime_rolls() {
        {
            for blocked in [false, true] {
                let mut sim = Sim::new(World::new(845231, WorldType::Empty)).unwrap();
                let pos = BlockPos { x: 8, y: 11, z: 8 };
                sim.world.ensure_chunk(pos.chunk()).unwrap();
                sim.world.set_block(pos, TROMMEL_IDLE, 2);
                if blocked {
                    sim.world.set_block(pos.offset(Direction::West), STONE, 0);
                }
                sim.machine_rng
                    .tile(Some((sim.dimension, pos)))
                    .set_seed(2817);
                sim.eject_trommel(Some(pos), Some(ItemStack::new(16514, 3)));
                let item = sim
                    .entities
                    .render_states()
                    .find(|s| matches!(s.kind, EntityKind::Dropped(_)))
                    .unwrap();
                let slime = sim
                    .extended_entities()
                    .find(|s| {
                        s.pose.kind == entities::WorldEntityKind::Mob(entities::MobSpecies::Slime)
                    })
                    .unwrap();
                assert_eq!(slime.health, Some(1));
                if blocked {
                    assert!((item.position.x - 8.5).abs() <= 0.35);
                    assert_eq!(slime.pose.position, DVec3::new(8.125, 12., 8.125));
                } else {
                    assert_eq!(item.position, DVec3::new(8., 11.5, 8.5));
                    assert_eq!(slime.pose.position, DVec3::new(7.5, 11.5, 8.5));
                }
                let expected = DVec3::new(if blocked { 0.0322 } else { -0.7178 }, 0.2111, 0.0877);
                assert!((slime.velocity - expected).abs().max_element() < 0.00005);
            }
        }
        {
            let mut sim = Sim::new(World::new(845231, WorldType::Empty)).unwrap();
            let pos = BlockPos { x: 8, y: 11, z: 8 };
            sim.world.ensure_chunk(pos.chunk()).unwrap();
            sim.world.set_block(pos, TROMMEL_IDLE, 2);
            let chest = pos.offset(Direction::West);
            sim.world.set_block(chest, CHEST_PLANKS_OAK, 2);
            let mut slots = [None; 27];
            slots[5] = Some(ItemStack::new(16514, 5));
            sim.world.set_container(chest, Container::Chest(slots));
            sim.machine_rng
                .tile(Some((sim.dimension, pos)))
                .set_seed(2817);
            sim.eject_trommel(Some(pos), Some(ItemStack::new(16514, 3)));
            slots[5] = Some(ItemStack::new(16514, 9));
            assert_eq!(sim.world.container(chest), Some(Container::Chest(slots)));
            assert!(sim.extended_entities().next().is_none());
        }
    }
}

#[cfg(test)]
mod tests;
