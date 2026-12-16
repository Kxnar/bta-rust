//! BlockLogicActivator dispatches the selected item after advancing the selector.
use super::*;
use crate::entities::WorldEntityKind;
use bta_core::nbt::NbtTag as Tag;

impl Sim {
    pub(super) fn fire_activator(&mut self, p: BlockPos) {
        let Some(Container::Activator {
            mut slots,
            stack_selector,
            locked_slots,
        }) = self.world.container(p)
        else {
            return;
        };
        let next = tiles::next_activator_slot(stack_selector, locked_slots);
        if locked_slots & (1 << stack_selector) == 0
            && let Some(&dir) = Direction::ALL.get(usize::from(self.world.meta(p) & 7))
        {
            let target = p.offset(dir);
            let id = self.world.block(target);
            let old_meta = self.world.meta(target);
            let slot = &mut slots[usize::from(stack_selector)];
            let used = slot.is_some();
            if id == 601 {
                // The mesh reads stackSelector, which already points at the next slot.
                if let Some(Container::MeshGold { filter }) = self.world.container(target) {
                    if let Some(previous) = filter {
                        self.drop_mined_item(p, previous);
                    }
                    let next_slot = &mut slots[usize::from(next)];
                    let filter = next_slot.map(|s| ItemStack { count: 1, ..s });
                    inventory::consume(next_slot, 1);
                    self.world
                        .set_container(target, Container::MeshGold { filter });
                }
            } else if let Some(item) = *slot {
                if item.bucket_capacity() > 0 {
                    self.activate_bucket(
                        target,
                        &mut slots,
                        usize::from(stack_selector),
                        locked_slots,
                    );
                } else {
                    self.activate_item(p, dir, item, slot);
                }
            } else if id == AIR {
                self.activator_sound(p, "tile.activator.click");
            } else {
                self.activate_block(target, id, dir);
            }
            let target_id = self.world.block(target);
            if (target_id, self.world.meta(target)) != (id, old_meta)
                && redstone::signal_source(target_id)
                && self.world.block(p) == ACTIVATOR
            {
                self.update_device_signal(p, ACTIVATOR, self.world.meta(p), self.ticks);
            }
            if used {
                self.activator_sound(p, "tile.activator.use");
                // The gold mesh intercepts use without invoking the item.
                if id != 601 {
                    self.directional_smoke(p, dir);
                }
            }
        }
        if self.world.block(p) == ACTIVATOR {
            self.world.set_container(
                p,
                Container::Activator {
                    slots,
                    stack_selector: next,
                    locked_slots,
                },
            );
        }
    }

    /// Java plays these at the integer block coordinates, not the block centre.
    fn activator_sound(&mut self, p: BlockPos, key: &'static str) {
        let at = DVec3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z));
        self.world_sound(key, at, 1., 1.);
    }

    fn activate_block(&mut self, p: BlockPos, id: u16, dir: Direction) {
        let meta = self.world.meta(p);
        match id {
            BASKET => {
                if self.basket(p).is_some_and(|items| !items.is_empty()) {
                    self.basket_drop_contents(p);
                }
            }
            REPEATER_IDLE | REPEATER_ACTIVE | 512 => {
                self.world.set_block(p, id, meta.wrapping_add(4) & 15);
            }
            NOTE_BLOCK => {
                let n = meta & !63 | (((meta & 63) + 1) % 25);
                self.world.set_block(p, id, n);
                self.play_note(p, n);
            }
            632 => {
                self.world.set_block(p, 631, 0);
            }
            850..=853 => self.invert_lamp(p, id, meta),
            redstone::CONDUIT => {
                if let Some(next) =
                    redstone::conduit::edit(&self.world, p, dir.opposite(), false, false)
                {
                    let mut events = Vec::new();
                    self.apply_conduit_edit(p, next, &mut events);
                    self.pending_world_sounds.extend(events);
                }
            }
            JUKEBOX if meta != 0 => {
                if let Some(Container::Jukebox(Some(record))) = self.world.container(p) {
                    let stop = self.eject_record(p, record);
                    self.pending_world_sounds.push(stop);
                }
            }
            LEAVES_CHERRY_FLOWERING | LEAVES_CACAO => {
                self.harvest_foliage(p, false);
            }
            390..=394 | 400..=404 => self.activate_redstone_ore(p, id),
            _ => {
                if self.operate_toggle(p, id, meta, 0.) && matches!(id, 590 | 594 | 596) {
                    // A malformed lower half stacked on another lower half loses
                    // support when the door notifies its neighbors.
                    let upper = p.offset(Direction::Up);
                    if self.world.block(upper) == id {
                        self.check_block_support(upper, id);
                        self.check_block_support(p, id);
                    }
                }
            }
        }
    }

    pub(super) fn spawn_from_wand(&mut self, item: ItemStack, position: DVec3) {
        let data = item.data.get();
        let name = match data.get("monster") {
            Some(Tag::String(s)) if !s.is_empty() => s.as_str(),
            _ => "Pig",
        };
        let Some(kind) = WorldEntityKind::from_key(
            &crate::containers::spawner_mob_id(name).to_ascii_lowercase(),
        ) else {
            return;
        };
        let handle = self.entities.spawn_extended(kind, position, DVec3::ZERO);
        self.entities.spawn_init(&self.world, handle);
        if matches!(kind, WorldEntityKind::Mob(_))
            && data.get("overrideName") == Some(&Tag::Byte(1))
            && let Some(Tag::String(nick)) = data.get("name")
            && let Some(fields) = self.entities.data_mut(handle)
        {
            fields.insert("Nickname".into(), Tag::String(nick.clone()));
            if data.get("overrideColor") == Some(&Tag::Byte(1))
                && let Some(Tag::Byte(color)) = data.get("color")
            {
                fields.insert("ChatColor".into(), Tag::Byte(*color));
            }
        }
    }

    fn activate_bucket(
        &mut self,
        pos: BlockPos,
        slots: &mut [Option<ItemStack>; 9],
        index: usize,
        locked: u16,
    ) {
        use crate::bucket::BucketContent::*;
        let mut item = slots[index].unwrap();
        let current = item.bucket_contents();
        let block = self.world.block(pos);
        let meta = self.world.meta(pos);
        let milk = self
            .entities
            .first_passive_in(pos, entities::MobKind::Cow)
            .is_some()
            && current.is_none_or(|(state, n)| state == Milk && n < item.bucket_capacity());
        let source = if milk {
            Some(Milk)
        } else if meta != 0 {
            None
        } else {
            match block {
                FLUID_WATER_STILL | FLUID_WATER_FLOWING => Some(Water),
                FLUID_LAVA_STILL | FLUID_LAVA_FLOWING => Some(Lava),
                FLUID_ACID_STILL | FLUID_ACID_FLOWING => Some(Acid),
                _ => None,
            }
        };
        if let Some(state) = source
            && current.is_none_or(|(old, n)| old == state && n < item.bucket_capacity())
        {
            if item.count > 1 {
                let Some((_, slot)) = slots.iter_mut().enumerate().find(|(i, slot)| {
                    locked & (1 << i) == 0
                        && slot.is_none_or(|s| {
                            s.id == item.id
                                && s.bucket_contents().is_some_and(|(v, _)| v == state)
                                && s.count < s.max_stack_size(&self.registry)
                        })
                }) else {
                    return;
                };
                if let Some(other) = slot {
                    other.count += 1;
                } else {
                    let mut filled = ItemStack::new(item.id, 1);
                    filled.bucket_fill(state, 1);
                    *slot = Some(filled);
                }
                item.count -= 1;
            } else {
                item.bucket_fill(state, current.map_or(1, |(_, n)| n + 1));
            }
            if !milk {
                self.world.set_block(pos, AIR, 0);
            }
            self.sounds.push((pos, "item.pickup"));
            slots[index] = Some(item);
        } else if let Some((state, n)) = current {
            let fluid = match state {
                Water => FLUID_WATER_FLOWING,
                Lava => FLUID_LAVA_FLOWING,
                Acid => FLUID_ACID_FLOWING,
                _ => return,
            };
            let breakable = self
                .registry
                .block_props(block)
                .is_some_and(|b| b.tags.iter().any(|v| v == "BROKEN_BY_FLUIDS"));
            if self.can_place_inside(pos) || breakable {
                self.world.set_block(pos, fluid, 0);
                self.drop_replaced_block_items(pos, block, meta);
                item.bucket_fill(state, n - 1);
                slots[index] = Some(item);
            }
        }
    }

    fn wear_activator_tool(&self, slot: &mut Option<ItemStack>) {
        if let Some(item) = slot {
            item.meta = item.meta.saturating_add(1);
            let max = self.item_max_damage(item.id);
            if max > 0 && i32::from(item.meta) > max {
                item.meta = 0;
                inventory::consume(slot, 1);
            }
        }
    }

    fn activate_item(
        &mut self,
        base: BlockPos,
        dir: Direction,
        item: ItemStack,
        slot: &mut Option<ItemStack>,
    ) {
        let target = base.offset(dir);
        let axis = effects::center(target) - effects::center(base);
        let origin = effects::center(base) + axis * 0.6;
        let block = self.world.block(target);
        let above = target.offset(Direction::Up);
        let consumed = match item.id {
            DYE if item.meta == 15 => self.apply_bonemeal(target) == Some(true),
            id if block == PUMPKIN && super::interaction::is_sword(id) => {
                self.world
                    .set_block(target, PUMPKIN_CARVED_IDLE, dir.opposite() as u8);
                self.wear_activator_tool(slot);
                false
            }
            16487 | 16528 => {
                if let Some(id) = self
                    .entities
                    .first_passive_in(target, entities::MobKind::Sheep)
                    && self.entities.shear_sheep(id)
                {
                    self.wear_activator_tool(slot);
                }
                false
            }
            16456 | 16470 | 16471 if matches!(block, 540..=542) => {
                let handle = self.entities.spawn_extended(
                    WorldEntityKind::Minecart,
                    effects::center(target) + DVec3::Y * f64::from(0.7f32 / 2.),
                    DVec3::ZERO,
                );
                let kind = match item.id {
                    16470 => 1,
                    16471 => 2,
                    _ => 0,
                };
                self.entities
                    .data_mut(handle)
                    .unwrap()
                    .insert("Type".into(), Tag::Int(kind));
                true
            }
            ALGAE => {
                if matches!(block, FLUID_WATER_FLOWING | FLUID_WATER_STILL)
                    && self.world.meta(target) == 0
                    && self.world.block(above) == AIR
                    && self.world.set_block(above, ALGAE, 0)
                {
                    if block == FLUID_WATER_STILL {
                        self.world.set_block(target, FLUID_WATER_FLOWING, 0);
                    }
                    true
                } else {
                    false
                }
            }
            16387 | 16529 => {
                match block {
                    AIR => {
                        self.world.set_block(target, FIRE, 0);
                        self.wear_activator_tool(slot);
                    }
                    580 => self.ignite_tnt(target, true),
                    631 if Direction::HORIZONTAL.into_iter().all(|d| {
                        !self
                            .world
                            .blocks
                            .is_liquid(self.world.block(target.offset(d)))
                    }) =>
                    {
                        self.world.set_block(target, 632, 0);
                        self.wear_activator_tool(slot);
                    }
                    _ => {}
                }
                false
            }
            TOOL_SHOVEL_WOOD | TOOL_SHOVEL_STONE | TOOL_SHOVEL_IRON | TOOL_SHOVEL_DIAMOND
            | TOOL_SHOVEL_GOLD | TOOL_SHOVEL_STEEL
                if dir != Direction::Down
                    && self.world.block(above) == AIR
                    && matches!(block, GRASS | 201 | DIRT | 700) =>
            {
                self.world.set_block(target, 210, 0);
                self.wear_activator_tool(slot);
                self.pending_world_sounds
                    .push(SimEvent::BlockPlacementSound {
                        pos: target,
                        id: block,
                    });
                false
            }
            16418..=16422 | 16497
                if dir != Direction::Down
                    && self.world.block(above) == AIR
                    && matches!(block, GRASS | 201 | DIRT | 210 | MUD) =>
            {
                self.world.set_block(target, 700, u8::from(block == MUD));
                self.wear_activator_tool(slot);
                if matches!(block, GRASS | 201) && self.drop_rng.next_int_bounded(5) == 0 {
                    self.drop_mined_item(above, ItemStack::new(SEEDS_WHEAT, 1));
                }
                false
            }
            SLIMEBALL => redstone::make_sticky(&mut self.world, target, dir),
            SPAWNER_WAND => {
                self.spawn_from_wand(item, origin + axis * 0.5);
                false
            }
            AMMO_SNOWBALL | 16472 | AMMO_PEBBLE => {
                let kind = match item.id {
                    AMMO_SNOWBALL => WorldEntityKind::Snowball,
                    16472 => WorldEntityKind::Egg,
                    _ => WorldEntityKind::Pebble,
                };
                let mut v = axis * 0.6;
                v.z = f64::from(v.z as f32);
                if v.y == 0. {
                    v.y = 0.1;
                }
                let mut rng = bta_core::rng::JavaRandom::new(
                    self.ticks as i64
                        ^ i64::from(base.x) << 20
                        ^ i64::from(base.z) << 4
                        ^ i64::from(base.y),
                );
                let spread = DVec3::from_array([(); 3].map(|_| rng.next_gaussian() * 0.0075 * 6.));
                self.entities.spawn_extended(
                    kind,
                    origin,
                    (v / f64::from(v.length() as f32) + spread) * f64::from(1.1f32),
                );
                true
            }
            16461 => {
                self.entities.spawn_extended(
                    WorldEntityKind::Boat,
                    origin + axis + DVec3::Y * f64::from(0.6f32 / 2.),
                    DVec3::ZERO,
                );
                true
            }
            SEEDS_WHEAT | 16530 => {
                let pos = if self.world.block(target) == 700 {
                    target.offset(Direction::Up)
                } else {
                    target
                };
                self.world.block(pos.offset(Direction::Down)) == 700
                    && self.can_place_inside(pos)
                    && self
                        .world
                        .set_block(pos, if item.id == SEEDS_WHEAT { 690 } else { 691 }, 0)
            }
            _ => self.place_by_activator(target, dir, item),
        };
        if consumed {
            inventory::consume(slot, 1);
        }
    }

    fn place_by_activator(&mut self, pos: BlockPos, dir: Direction, item: ItemStack) -> bool {
        if matches!(item.id, 16451 | 16549 | 16526) {
            return false;
        }
        let Some(mut id) =
            Self::attachment_block(item.id).or_else(|| placed_block(&self.registry, item.id))
        else {
            return false;
        };
        let face = dir.opposite();
        if block_props::is_slab(id) && self.world.block(pos) == id {
            let data = self.world.meta(pos);
            return data & 3 != 1
                && data & 0xf0 == item.meta as u8
                && !self.placement_blocked(pos, id, data & 0xf0 | 1)
                && self.world.set_block(pos, id, data & 0xf0 | 1);
        }
        if id == AIR
            || !self.world.blocks.palette.contains(&id)
            || !self.can_place_inside(pos)
            || (!redstone::plate(id) && !self.can_place_at(pos, id, face))
            || self.placement_blocked(pos, id, 0)
        {
            return false;
        }
        let floor = self.world.block(pos.offset(Direction::Down));
        match id {
            825 if !redstone::normal_cube(&self.world, pos.offset(dir)) => return false,
            522 | 523 | 525 | 591 | 593 | 595 | 597 | 599 => return false,
            690 | 691 if floor != 700 => return false,
            id if (block_props::is_button(id) || id == LEVER_COBBLE_STONE)
                && !self.center_supported(pos, dir) =>
            {
                return false;
            }
            _ => {}
        }
        let legacy = match face {
            Direction::North => 0,
            Direction::East => 1,
            Direction::South => 2,
            Direction::West => 3,
            _ => 0,
        };
        let horizontal = if Direction::HORIZONTAL.contains(&face) {
            face
        } else {
            Direction::South
        };
        let data = item.meta as u8;
        let meta = match id {
            20 | 280..=287 | 771 | 772 | 1072 | redstone::MATCHER | redstone::MATCHER_ACTIVE => {
                interaction::axis_meta(face)
            }
            90 | 91 => data & !3 | legacy,
            WORKBENCH | 660..=663 | 670..=671 => horizontal as u8,
            261 | 500 | 501 | ACTIVATOR | DISPENSER | 790..=793 => face as u8,
            520 | 521 | 524 => redstone::piston_base_data(id, face as u8),
            510 | 511 => legacy,
            512 => legacy & 1,
            682..=683 => data & 0xf0 | if face == Direction::Down { 1 } else { legacy },
            70 => {
                let Some(d) = std::iter::once(dir).chain(Direction::HORIZONTAL).find(|d| {
                    Direction::HORIZONTAL.contains(d) && self.center_supported(pos, d.opposite())
                }) else {
                    return false;
                };
                d as u8
            }
            id if redstone::plate(id) => {
                let Some(mount) = std::iter::once(dir)
                    .chain(Direction::ALL)
                    .find(|&d| self.center_supported(pos, d))
                else {
                    return false;
                };
                data & 0xf0 | ((mount as u8) << 1)
            }
            610 if item.id == 16483 => legacy,
            590..=599 if item.id >= 16384 => {
                ((15 - (data & 15)) << 4)
                    | if Direction::HORIZONTAL.contains(&dir) {
                        (legacy + 1) & 3
                    } else {
                        3
                    }
            }
            id if block_props::statue_bottom(id) == Some(true) && item.id >= 16384 => {
                if Direction::HORIZONTAL.contains(&dir) {
                    ((legacy + 2) & 3) * 4
                } else {
                    15
                }
            }
            290..=300 => 1,
            310..=323 | 330..=335 | 340..=341 | 720 | 721 | 1030 | 1031 | 1060 | 1061 => data | 128,
            540..=542 => 0,
            570..=574 => data & 0xf0 | [0, 3, 1, 2][legacy as usize],
            TORCH_COAL | REDSTONE_TORCH_ACTIVE | REDSTONE_TORCH_IDLE => {
                let Some(m) = self.coal_torch_placement(pos, dir) else {
                    return false;
                };
                m
            }
            id if block_props::is_stairs(id) => {
                data & 0xf0
                    | [2, 1, 3, 0][if Direction::HORIZONTAL.contains(&face) {
                        legacy as usize
                    } else {
                        2
                    }]
                    | if face == Direction::Down { 8 } else { 0 }
            }
            id if block_props::is_slab(id) => {
                data & 0xf0 | if face == Direction::Down { 2 } else { 0 }
            }
            _ => data,
        };
        if matches!(id, 850..=853) {
            id = if id < 852 { 850 } else { 853 };
        }
        let pair = match item.id {
            16483 => Some((pos.offset(redstone::repeater_input(meta)), id, meta | 8)),
            16452 | 16458 | 16532 | 16533 | 16537 | 16543..=16548 | 16571..=16574 => {
                Some((pos.offset(Direction::Up), id + 1, meta))
            }
            _ => None,
        };
        if let Some((q, other, other_meta)) = pair
            && (!self.can_place_inside(q) || self.placement_blocked(q, other, other_meta))
        {
            return false;
        }
        if !self.world.set_block(pos, id, meta) {
            return false;
        }
        if let Some((q, other, other_meta)) = pair {
            self.world.set_block(q, other, other_meta);
        }
        if matches!(id, 540..=542) {
            redstone::place_track(&mut self.world, pos);
        }
        self.world.apply_item_tile_data(pos, item);
        self.update_placed_pumice(pos, id);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::{MobKind, MobSpecies};

    fn fixture(front: u16, item: Option<ItemStack>) -> (Sim, BlockPos, BlockPos) {
        let mut sim = Sim::new(World::new(391, WorldType::Empty)).unwrap();
        let p = BlockPos { x: 7, y: 40, z: 8 };
        sim.world.ensure_chunk(p.chunk()).unwrap();
        let q = p.offset(Direction::East);
        sim.world.set_block(q.offset(Direction::Down), STONE, 0);
        sim.world.set_block(p, ACTIVATOR, Direction::East as u8);
        sim.world.set_block(q, front, 0);
        let mut slots = [None; 9];
        slots[0] = item;
        sim.world.set_container(
            p,
            Container::Activator {
                slots,
                stack_selector: 0,
                locked_slots: 0,
            },
        );
        (sim, p, q)
    }

    #[test]
    fn activator_fertilizes_soil_and_matures_crops() {
        for (front, expected, meta, remaining) in [
            (700, 700, 16, 1),
            (690, 690, 7, 1),
            (691, PUMPKIN, 0, 1),
            (STONE, STONE, 0, 2),
        ] {
            let (mut sim, p, q) = fixture(front, Some(ItemStack::with_meta(DYE, 2, 15)));
            sim.world.set_block(q.offset(Direction::Down), 700, 1);
            sim.fire_activator(p);
            assert_eq!((sim.world.block(q), sim.world.meta(q)), (expected, meta));
            let Some(Container::Activator { slots, .. }) = sim.world.container(p) else {
                panic!()
            };
            assert_eq!(slots[0], Some(ItemStack::with_meta(DYE, remaining, 15)));
        }
    }

    #[test]
    fn activator_carves_pumpkin_towards_itself() {
        let (mut sim, p, q) = fixture(PUMPKIN, Some(ItemStack::new(16396, 1)));
        sim.fire_activator(p);
        assert_eq!(sim.world.block(q), PUMPKIN_CARVED_IDLE);
        assert_eq!(sim.world.meta(q), Direction::West as u8);
        let Some(Container::Activator { slots, .. }) = sim.world.container(p) else {
            panic!()
        };
        assert_eq!(slots[0], Some(ItemStack::with_meta(16396, 1, 1)));
    }

    #[test]
    fn activator_smoke_controls_and_placement() {
        {
            let (mut sim, p, q) = fixture(JUKEBOX, None);
            sim.world.set_block(q, JUKEBOX, 1);
            sim.world.set_container(q, Container::Jukebox(Some(18385)));
            sim.fire_activator(p);
            sim.fire_activator(p);
            assert_eq!(sim.world.container(q), Some(Container::Jukebox(None)));
            assert_eq!(sim.world.meta(q), 0);
            assert_eq!(sim.entities.render_states().count(), 1);
            assert_eq!(
                sim.pending_world_sounds,
                [SimEvent::Record {
                    pos: q,
                    event: None
                }]
            );
        }
        {
            // RenderGlobal.levelEvent(2000) with Random(391), hashing all ten
            // (x, y, z, xd, yd, zd) tuples as raw Java double bits.
            let hashes = [
                4509672481168728779_i64,
                8645685503236879232,
                2523165429830809076,
                -6370200915183431250,
                3508646790958520905,
                2358296151358974424,
            ];
            let bow = Some(ItemStack::new(TOOL_BOW, 2));
            for (dir, expected) in Direction::ALL.into_iter().zip(hashes) {
                let (mut sim, p, _) = fixture(AIR, bow);
                sim.world.set_block(p, ACTIVATOR, dir as u8 | 8);
                sim.drop_rng.set_seed(391);
                sim.fire_activator(p);
                assert_eq!(sim.activator(p).unwrap().0[0], bow);
                assert_eq!(sim.world.block(p.offset(dir)), AIR);
                assert!(matches!(
                    sim.pending_world_sounds[..],
                    [SimEvent::WorldSound { key: "tile.activator.use", at, volume: 1., pitch: 1. }]
                        if at == DVec3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z))
                ));
                let events = sim.drain_particles();
                assert_eq!(events.len(), 10);
                let mut hash = 0_i64;
                for event in events {
                    let ParticleKind::DirectionalSmoke { velocity } = event.kind else {
                        panic!("unexpected {event:?}")
                    };
                    for v in event
                        .position
                        .to_array()
                        .into_iter()
                        .chain(velocity.to_array())
                    {
                        hash = hash.wrapping_mul(31).wrapping_add(v.to_bits() as i64);
                    }
                }
                assert_eq!(hash, expected, "{dir:?}");
                assert_eq!(sim.drop_rng.next_long(), 7219040166181765075);
            }
        }
        {
            let bow = Some(ItemStack::new(TOOL_BOW, 2));
            for (id, item, locked) in [(AIR, None, false), (601, bow, false), (AIR, bow, true)] {
                let (mut sim, p, _) = fixture(id, item);
                if locked {
                    let mut slots = [None; 9];
                    slots[0] = bow;
                    sim.world.set_container(
                        p,
                        Container::Activator {
                            slots,
                            stack_selector: 0,
                            locked_slots: 1,
                        },
                    );
                }
                sim.fire_activator(p);
                assert!(sim.drain_particles().is_empty());
            }
        }
        {
            for (id, block, data) in [
                (90, 90, 4),
                (470, 470, 8),
                (480, 480, 16),
                (510, 510, 4),
                (512, 512, 4),
                (530, 530, 1),
                (570, 570, 4),
                (632, 631, 0),
                (850, 853, 0),
                (824, 824, 80),
            ] {
                let (mut sim, p, q) = fixture(id, None);
                sim.player.crouched = true;
                sim.player.yaw = 180.;
                sim.fire_activator(p);
                assert_eq!(
                    (sim.world.block(q), sim.world.meta(q)),
                    (block, data),
                    "control {id}"
                );
                assert_eq!(sim.activator(p).unwrap().1, 1);
            }
        }
        {
            for (id, data) in [
                (STONE, 0),
                (DISPENSER, 4),
                (520, 132),
                (TORCH_COAL, 1),
                (70, 5),
            ] {
                let (mut sim, p, q) = fixture(AIR, Some(ItemStack::new(id, 2)));
                sim.world.blocks.palette.push(id);
                sim.placement_rotation = Some([90., 60.]);
                sim.fire_activator(p);
                assert_eq!((sim.world.block(q), sim.world.meta(q)), (id, data));
                assert_eq!(sim.activator(p).unwrap().0[0], Some(ItemStack::new(id, 1)));
            }
            let stack = Some(ItemStack::new(DIRT, 2));
            let (mut sim, p, q) = fixture(STONE, stack);
            sim.fire_activator(p);
            assert_eq!(sim.world.block(q.offset(Direction::East)), AIR);
            assert_eq!(sim.activator(p).unwrap().0[0], stack);
        }
    }

    #[test]
    fn activator_buckets_filters_and_tools() {
        {
            let bucket = ItemStack::new(BUCKET_STEEL, 2);
            let (mut sim, p, q) = fixture(FLUID_WATER_STILL, Some(bucket));
            sim.toggle_activator_lock(p, 1);
            sim.fire_activator(p);
            let (slots, next) = sim.activator(p).unwrap();
            assert_eq!(next, 2);
            assert!(slots[1].is_none());
            assert_eq!(slots[0].unwrap().count, 1);
            assert_eq!(
                slots[2],
                ItemStack::new(BUCKET_STEEL, 1).filled_bucket("minecraft:water", 1)
            );
            assert_eq!(sim.world.block(q), AIR);
            sim.fire_activator(p);
            assert_eq!(sim.world.block(q), FLUID_WATER_FLOWING);
            assert_eq!(
                sim.activator(p).unwrap().0[2],
                Some(ItemStack::new(BUCKET_STEEL, 1))
            );
        }
        {
            let (mut sim, p, q) = fixture(601, Some(ItemStack::new(STONE, 2)));
            let (mut slots, _) = sim.activator(p).unwrap();
            slots[2] = Some(ItemStack::new(DIRT, 2));
            sim.world.set_container(
                p,
                Container::Activator {
                    slots,
                    stack_selector: 0,
                    locked_slots: 2,
                },
            );
            sim.fire_activator(p);
            let (result, next) = sim.activator(p).unwrap();
            assert_eq!(next, 2);
            assert_eq!(result[0], slots[0]);
            assert_eq!(result[2], Some(ItemStack::new(DIRT, 1)));
            assert_eq!(
                sim.world.container(q),
                Some(Container::MeshGold { filter: result[2] })
            );
        }
        {
            let (mut sim, p, q) = fixture(AIR, Some(ItemStack::new(16487, 1)));
            let sheep = sim.entities.spawn(
                EntityKind::Passive(MobKind::Sheep),
                effects::center(q),
                DVec3::ZERO,
            );
            sim.fire_activator(p);
            assert_eq!(
                sim.entities.actor(sheep).unwrap().data.get("Sheared"),
                Some(&Tag::Byte(1))
            );
            assert_eq!(sim.activator(p).unwrap().0[0].unwrap().meta, 1);
            let mut wand = ItemStack::new(SPAWNER_WAND, 1);
            wand.data = ItemData::intern([("monster".into(), Tag::String("Cow".into()))].into());
            let (mut sim, p, _) = fixture(AIR, Some(wand));
            sim.fire_activator(p);
            assert_eq!(sim.activator(p).unwrap().0[0], Some(wand));
            let cow = sim.extended_entities().next().unwrap();
            assert_eq!(cow.pose.kind, WorldEntityKind::Mob(MobSpecies::Cow));
            assert_eq!(cow.pose.position, DVec3::new(8.6, 40.5, 8.5));
        }
    }
}
