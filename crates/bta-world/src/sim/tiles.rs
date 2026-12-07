use super::*;

impl Sim {
    pub fn tile_entities(&self) -> impl Iterator<Item = (BlockPos, Container)> + '_ {
        self.world.tile_entities()
    }
    pub fn open_tile_entity(&mut self, p: BlockPos) -> bool {
        self.screen = Some(match self.world.block(p) {
            WORKBENCH => Screen::Workbench(p),
            680..=683 | DISPENSER | 670..=671 => Screen::Chest(p),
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
    pub fn cart_slots(&self, id: u64) -> Option<[Option<ItemStack>; 27]> {
        let data = self.entities.cart_data(id)?;
        Some(containers::decode_slots(&bta_core::nbt::NbtTag::Compound(
            data.clone(),
        )))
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
