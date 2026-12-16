//! Player raycasting, mining, block/item use, placement, and container slot clicks.

use super::*;

fn armor_slot(item: ItemStack) -> Option<usize> {
    match item.id {
        QUIVER | QUIVER_GOLD => Some(1),
        ICE_SKATES => Some(3),
        id => inventory::armor_properties(id).map(|piece| piece.slot),
    }
}

pub(super) fn is_sword(id: u16) -> bool {
    matches!(id, 16395 | 16396 | 16400 | 16404 | 16411 | 16493)
}

pub(super) struct PlacementDirections {
    heading: Direction,
    look: Direction,
    pub(super) facing: Direction,
    axis: Direction,
    pub(super) horizontal: Direction,
    trapdoor: Direction,
    upper: Option<bool>,
}

impl PlacementDirections {
    pub(super) fn rotation(dir: Direction) -> u8 {
        match dir {
            Direction::South => 0,
            Direction::West => 1,
            Direction::North => 2,
            Direction::East => 3,
            _ => unreachable!("horizontal placement direction"),
        }
    }
}

pub(super) fn axis_meta(dir: Direction) -> u8 {
    match dir {
        Direction::North | Direction::South => 1,
        Direction::East | Direction::West => 2,
        _ => 0,
    }
}

impl Sim {
    /// Interaction sound keys for this simulation tick.
    pub fn interaction_sounds(&self) -> &[(BlockPos, &'static str)] {
        &self.sounds
    }

    /// Button and lever clicks, paired with the new powered state.
    pub fn switch_sounds(&self) -> &[(BlockPos, bool)] {
        &self.switch_sounds
    }

    /// WorldRenderer previews the destination itself and clicks its top at (0.5, 0.5).
    pub fn easy_bridge_target(&self) -> Option<(BlockPos, Direction)> {
        let stack = self.inventory.held()?;
        if !self.easy_bridge
            || !self.player.grounded
            || self.player.held_object.is_some()
            || self
                .placement_rotation
                .map_or(self.player.pitch, |lock| lock[1])
                <= 45.
            || matches!(stack.id, 16451 | 16549 | 16526)
            || self.target().is_some()
            || self.actor_target(None).is_some()
        {
            return None;
        }
        let id =
            Self::attachment_block(stack.id).or_else(|| placed_block(&self.registry, stack.id))?;
        let below = BlockPos::from_coords((self.player.position - DVec3::Y * 0.25).to_array());
        let target = if self.world.block(below) == AIR {
            below
        } else {
            // HudIngame.getFacingDirection uses live yaw even with rotation lock.
            let turn = (f64::from(self.player.yaw * 4. / 360.) + 0.5).floor() as i32;
            below.offset(Direction::HORIZONTAL[((turn + 2) & 3) as usize])
        };
        (id != AIR
            && self.world.blocks.palette.contains(&id)
            && self.can_place_at(target, id, Direction::Up)
            && (id != TORCH_COAL || self.coal_torch_placement(target, Direction::Up).is_some())
            && !self.placement_blocked(target, id, 0))
        .then_some((target, Direction::Up))
    }
    pub fn target(&self) -> Option<RaycastHit> {
        self.target_from(self.player.eye(), self.player.look())
    }
    pub fn target_from(&self, eye: DVec3, look: DVec3) -> Option<RaycastHit> {
        let sources = self.inventory.held().is_some_and(|stack| stack.id == ALGAE);
        physics::raycast_selection_with_sources(
            &self.world,
            eye,
            look,
            self.player.reach(),
            sources,
        )
    }

    pub fn pick_target(&self) -> Option<RaycastHit> {
        physics::raycast_selection(&self.world, self.player.eye(), self.player.look(), 256.0)
    }

    pub(super) fn pick_block(&mut self, pos: BlockPos, full: bool) {
        let Some(mut wanted) = inventory::pick_block_stack(
            &self.registry,
            self.world.block(pos),
            self.world.meta(pos),
        ) else {
            return;
        };
        if self.world.block(pos) == 712
            && let Some(data) = self.flag_item_data(pos)
        {
            wanted.data = data;
        }
        if full
            && self.player.creative()
            && let Some(tile) = self.world.pick_tile_data(pos)
        {
            let mut data = (*wanted.data.get()).clone();
            data.insert(
                "tileEntityData".into(),
                bta_core::nbt::NbtTag::Compound(tile),
            );
            wanted.data = crate::ItemData::intern(data);
        }
        let matches =
            |slot: Option<ItemStack>| slot.is_some_and(|stack| stack.can_stack_with(wanted));
        if let Some(index) = self.inventory.hotbar().iter().position(|&s| matches(s)) {
            self.inventory.select(index as u8);
            return;
        }
        let empty_hotbar = self.inventory.hotbar().iter().position(Option::is_none);
        let hotbar_index = empty_hotbar.unwrap_or(usize::from(self.inventory.selected));
        let target = (usize::from(self.inventory.hotbar_offset) + hotbar_index) % 36;
        let owned = self
            .inventory
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| matches(**slot))
            .min_by_key(|(_, slot)| slot.unwrap().count)
            .map(|(index, _)| index);
        if let Some(owned) = owned {
            self.inventory.slots.swap(target, owned);
        } else if self.player.creative() {
            if let Some(empty) = self.inventory.slots.iter().position(Option::is_none) {
                self.inventory.slots.swap(empty, target);
            }
            self.inventory.slots[target] = Some(wanted);
        } else {
            return;
        }
        self.inventory.select(hotbar_index as u8);
    }
    /// `HudComponentHealthBar.getPotentialHealing`: the held food's healing, replaced by
    /// the targeted edible block's (cake, pumpkin pie) when the ray hits one.
    /// `HudComponentVehicleHealthBar`: the ridden mob's `(health, max health, flash)`.
    /// Only the saddled pig carries a bar, and it has 10 health.
    pub fn vehicle_health(&self) -> Option<(i32, i32, u8)> {
        let id = self.mounted?;
        let (health, flash) = self.entities.health_flash(id)?;
        Some((health, 10, flash))
    }

    /// `Player.isUnderAcidOrWater`: whether the oxygen bar shows.
    pub fn head_under_water_or_acid(&self) -> bool {
        self.player.head_in_water_or_acid(&self.world)
    }

    pub fn potential_healing(&self) -> i32 {
        let mut healing = self
            .inventory
            .held()
            .map_or(0, |held| crate::inventory::food_healing(held.id));
        if let Some(hit) = self.target() {
            match self.world.block(hit.pos) {
                CAKE => healing = 3,
                PUMPKIN_PIE => healing = 5,
                _ => {}
            }
        }
        healing
    }

    pub(crate) fn select_creative(&mut self, id: u16) -> bool {
        if !self.player.creative()
            || !self.world.blocks.palette.contains(&id)
            || self.inventory.selected >= 9
        {
            return false;
        }
        let picked = if id == SUGARCANE {
            SUGARCANE_ITEM
        } else {
            block_item(&self.registry, id)
        };
        self.inventory.slots[self.inventory.active_slot_index()] = Some(ItemStack::new(picked, 64));
        true
    }
    pub(super) fn drop_stack(&mut self, stack: ItemStack, pos: DVec3, velocity: DVec3) {
        let lifetime = self.rule_integer("itemDespawnDelay", 600);
        self.entities
            .spawn_item(stack, pos, velocity, lifetime, false);
    }
    // BlockLogicMobSpawner.onRemoved runs independently of the silk-touch drop.
    pub(super) fn drop_removed_spawners(&mut self) {
        for (p, mob) in std::mem::take(&mut self.world.removed_spawners) {
            let count = self.drop_rng.next_int_bounded(10) + 10;
            for _ in 0..count {
                let rng = &mut self.drop_rng;
                let id = match mob.as_str() {
                    "minecraft:zombie" => 16504,
                    "minecraft:zombie_armored" => 16503,
                    "minecraft:skeleton" => {
                        if rng.next_int_bounded(2) == 0 {
                            16480
                        } else {
                            16390
                        }
                    }
                    "minecraft:spider" => 16415,
                    "minecraft:snowman" => AMMO_SNOWBALL,
                    _ => break,
                };
                let [x, y, z] =
                    [p.x, p.y, p.z].map(|v| f64::from(v as f32 + (rng.next_float() * 0.8 + 0.1)));
                // The stack contains one item, but Java still rolls a split size.
                rng.next_int_bounded(21);
                let [dx, dy, dz] = [(); 3].map(|_| rng.next_gaussian() as f32 * 0.05);
                let velocity = DVec3::new(f64::from(dx), f64::from(dy + 0.2), f64::from(dz));
                self.drop_stack(ItemStack::new(id, 1), DVec3::new(x, y, z), velocity);
            }
        }
    }
    // TileEntityJukebox.dropContents uses a higher spawn range than ordinary block drops.
    pub(super) fn eject_record(&mut self, p: BlockPos, record: u16) -> SimEvent {
        let [x, y, z] = [(); 3].map(|_| f64::from(self.drop_rng.next_float() * 0.7));
        let pos = DVec3::new(
            f64::from(p.x) + (x + f64::from(0.15_f32)),
            f64::from(p.y) + (y + 0.06000000238418579 + 0.6),
            f64::from(p.z) + (z + f64::from(0.15_f32)),
        );
        let velocity = crate::entities::item_throw_velocity(&mut self.drop_rng);
        self.drop_stack(ItemStack::new(record, 1), pos, velocity);
        self.world.set_container(p, Container::Jukebox(None));
        self.world.set_block(p, JUKEBOX, 0);
        SimEvent::Record {
            pos: p,
            event: None,
        }
    }

    /// Block.onRemoved runs for both player breaks and explosion destruction.
    pub(super) fn spill_removed_block(&mut self, p: BlockPos, id: u16) -> Option<SimEvent> {
        let center = DVec3::new(p.x as f64 + 0.5, p.y as f64 + 0.25, p.z as f64 + 0.5);
        let mut stop_record = None;
        if let Some(bottom) = block_props::statue_bottom(id) {
            let base = if bottom { p } else { p.offset(Direction::Down) };
            if let Some(Container::Statue { armor, held, .. }) = self.world.container(base) {
                for item in armor.into_iter().chain([held]).flatten() {
                    self.drop_stack(item, effects::center(base), DVec3::Y * 0.1);
                }
            }
        } else if id == BASKET {
            self.basket_drop_contents(p);
        } else if id != 712
            && let Some(container) = self.world.container(p)
        {
            let mut items = container.slots();
            if let Container::MeshGold { filter } = &container {
                items.push(*filter);
            }
            if let Container::Jukebox(Some(record)) = container {
                stop_record = Some(self.eject_record(p, record));
            }
            if matches!(
                container,
                Container::Furnace(_)
                    | Container::BlastFurnace(_)
                    | Container::Trommel(_)
                    | Container::Dispenser(_)
            ) {
                self.spill_machine(p, items);
            } else {
                for s in items.into_iter().flatten() {
                    self.drop_stack(s, center, DVec3::Y * 0.1);
                }
            }
        }
        if (590..=599).contains(&id) {
            let other = if id.is_multiple_of(2) {
                Direction::Up
            } else {
                Direction::Down
            };
            let q = p.offset(other);
            if self.world.block(q) == (id ^ 1) {
                self.world.set_block(q, AIR, 0);
            }
        }
        if (680..=683).contains(&id) {
            self.split_chest(p);
        }
        stop_record
    }

    /// The four machine dropContents implementations rebuild each split
    /// from native ID and damage. Chest and activator drops keep the full Data.
    fn spill_machine(&mut self, p: BlockPos, items: Vec<Option<ItemStack>>) {
        let lifetime = self.rule_integer("itemDespawnDelay", 600);
        let rng = self.machine_rng.tile(Some((self.dimension, p)));
        for stack in items.into_iter().flatten() {
            let [x, y, z] =
                [p.x, p.y, p.z].map(|v| f64::from(v as f32 + (rng.next_float() * 0.8 + 0.1)));
            let mut left = stack.count;
            while left > 0 {
                let count = left.min(10 + rng.next_int_bounded(21) as u16);
                left -= count;
                let [vx, vy, vz] = [(); 3].map(|_| rng.next_gaussian() as f32 * 0.05);
                self.entities.spawn_item(
                    ItemStack::with_meta(stack.id, count, stack.native_damage()),
                    DVec3::new(x, y, z),
                    DVec3::new(vx.into(), (vy + 0.2).into(), vz.into()),
                    lifetime,
                    false,
                );
            }
        }
        self.machine_rng.remove_tile((self.dimension, p));
    }
    pub(super) fn drop_mined_item(&mut self, p: BlockPos, stack: ItemStack) {
        let (pos, velocity) =
            crate::entities::block_drop_motion(effects::center(p), &mut self.drop_rng);
        self.drop_stack(stack, pos, velocity);
    }
    pub(super) fn container_transfer(&mut self, slot: u8, player_slot: Option<u8>) {
        if let Some(id) = self.open_cart() {
            self.click_cart_slot(id, slot, player_slot);
            return;
        }
        let pos = match self.screen {
            Some(Screen::Chest(p) | Screen::Furnace(p)) => p,
            _ => return,
        };
        self.click_container_slot(pos, slot, player_slot);
    }
    /// Move one stack between the player's inventory and the addressed native container.
    pub fn click_container_slot(
        &mut self,
        pos: BlockPos,
        slot: u8,
        player_slot: Option<u8>,
    ) -> bool {
        let (pos, slot) = self.map_container_slot(pos, slot);
        let Some(mut container) = self.world.container(pos) else {
            return false;
        };
        let output_slot = matches!(
            (&container, slot),
            (Container::Furnace(_), 2) | (Container::BlastFurnace(_), 3)
        );
        let Some(target) = container.slot_mut(usize::from(slot), player_slot.is_some()) else {
            return false;
        };
        let before = *target;
        let changed = self.transfer_slot(target, player_slot);
        if changed
            && output_slot
            && player_slot.is_none()
            && let Some(mut moved) = before
        {
            moved.count -= target.map_or(0, |s| s.count);
            self.smelted_item(moved);
        }
        if changed {
            self.world.set_container(pos, container);
        }
        changed
    }
    pub(super) fn transfer_slot(
        &mut self,
        target: &mut Option<ItemStack>,
        player_slot: Option<u8>,
    ) -> bool {
        if let Some(i) = player_slot {
            let before = self.inventory.slots.get(i as usize).copied().flatten();
            let changed = self
                .inventory
                .slots
                .get_mut(i as usize)
                .is_some_and(|s| crate::inventory::transfer(s, target, &self.registry));
            // STAT-22: ContainerInventory slots count a pickup whenever `Slot.set`
            // gives them a new item.
            if let Some(after) = self.inventory.slots.get(i as usize).copied().flatten()
                && changed
                && before.is_none_or(|old| old.id != after.id)
            {
                self.count_inventory_pickup(after.id);
            }
            changed
        } else if let Some(mut item) = *target {
            let held_slots = |inventory: &Inventory| {
                inventory
                    .slots
                    .iter()
                    .flatten()
                    .filter(|slot| slot.id == item.id)
                    .count()
            };
            let slots_before = held_slots(&self.inventory);
            let n = self.inventory.insert(item, &self.registry);
            let changed = n != item.count;
            // STAT-22: each empty inventory slot that receives the item is a `Slot.set`.
            for _ in slots_before..held_slots(&self.inventory) {
                self.count_inventory_pickup(item.id);
            }
            item.count = n;
            *target = (n > 0).then_some(item);
            changed
        } else {
            false
        }
    }
    /// `Gamemode.isProperToolNeededToMine` in `Player.getCurrentPlayerStrVsBlock`:
    /// the held item's `getStrVsBlock` must beat 1.01 (1.51 for a sword).
    fn adventure_needs_tool(&self, block: u16) -> bool {
        if !self.player.gamemode.proper_tool_needed() {
            return false;
        }
        let held = self.inventory.held();
        // BlockLogic.getStrength only asks the player on a harvestable block.
        if !crate::inventory::MiningProperties::for_block(&self.registry, block, held).harvestable {
            return false;
        }
        let sword = held.is_some_and(|s| is_sword(s.id));
        let (strength, default) = if sword {
            (if block == 620 { 15. } else { 1.5 }, 1.51) // 620: cobweb
        } else {
            let props = crate::inventory::MiningProperties::for_block(&self.registry, block, held);
            (if held.is_some() { props.speed } else { 1. }, 1.01)
        };
        strength <= default
    }
    pub(super) fn mine(&mut self, hit: RaycastHit, opening_hit: bool, events: &mut Vec<SimEvent>) {
        // PlayerController.startDestroyBlock checks PREVENT_CREATIVE_MINING
        // before any block callback. The player still swings.
        if self.player.creative() && self.inventory.held().is_some_and(|s| is_sword(s.id)) {
            return;
        }
        let p = hit.pos;
        let mut id = self.world.block(p);
        if opening_hit
            && !self
                .inventory
                .held()
                .is_some_and(|s| inventory::prevents_attack_interaction(s.id))
        {
            self.harvest_foliage(p, true);
        }
        let mut data = self.world.meta(p);
        let h = self.world.blocks.hardness(id);
        if h < 0. && !self.player.creative() {
            self.mining = None;
            return;
        }
        // `PlayerController.continueDestroyBlock`: a strength of 1 breaks at once,
        // otherwise progress accumulates until it exceeds 1.
        let strength = if self.player.creative() {
            1.
        } else if self.adventure_needs_tool(id) {
            // Player.getCurrentPlayerStrVsBlock returns 0 (WORLD-02); 0/0 stays
            // below 1 in Java too, so even hardness-0 blocks never break.
            0.
        } else if h == 0. {
            1.
        } else {
            crate::inventory::MiningProperties::for_block(&self.registry, id, self.inventory.held())
                .block_progress(
                    id,
                    data,
                    hit.face,
                    h,
                    (if self.player.grounded
                        || self.mounted.is_some()
                        || crate::physics::is_on_ladder(&self.world, self.player.position)
                    {
                        1.
                    } else {
                        5.
                    }) * (if self.player.head_in_water_or_acid(&self.world) {
                        5.
                    } else {
                        1.
                    }),
                )
        };
        let instant = strength >= 1.;
        let same_target = self.mining.filter(|s| {
            s.pos == p
                && crate::redstone::unlit_ore_id(s.block) == crate::redstone::unlit_ore_id(id)
        });
        if !instant && (opening_hit || same_target.is_none() && !(590..=599).contains(&id)) {
            self.activate_redstone_ore(p, id);
            if id == NOTE_BLOCK {
                // `BlockLogicNote.onAttacked` (AUDIO-20) plays the current note.
                self.play_note(p, data);
            }
            if !self
                .inventory
                .held()
                .is_some_and(|item| crate::inventory::prevents_attack_interaction(item.id))
            {
                self.operate_toggle(p, id, data, self.player.yaw);
            }
            if crate::redstone::REDSTONE_ORE.contains(&id) {
                id = self.world.block(p);
                data = self.world.meta(p);
            }
        }
        let progress = same_target.map_or(0., |s| s.progress) + strength;
        if !instant && progress <= 1. {
            self.mining = Some(Mining {
                pos: p,
                block: id,
                progress,
            });
            return;
        }
        self.mining = None;
        if !self.player.creative() {
            // The pause before the next block can be worked on.
            self.destroy_delay = match strength {
                s if s >= 1. => 1,
                s if s > 0.5 => 2,
                s if s > 0.4 => 3,
                s if s > 0.3 => 4,
                _ => 5,
            };
        }
        if self.chop_tree(p, id, events) {
            return;
        }
        let center = DVec3::new(p.x as f64 + 0.5, p.y as f64 + 0.25, p.z as f64 + 0.5);
        let flag_data = if id == 712 {
            self.flag_item_data(p)
        } else {
            None
        };
        events.extend(self.spill_removed_block(p, id));
        if self.world.set_block(p, AIR, 0) {
            if id == MOB_SPAWNER {
                self.drop_removed_spawners();
            }
            self.release_specimen(p, id);
            if id == 690 {
                self.harvested_wheat(p);
            }
            self.particle(
                ParticleKind::BlockBreak {
                    block: id,
                    meta: data,
                },
                center,
            );
            events.push(SimEvent::BlockBroken { pos: p, id });
            if !self.player.creative() {
                if id == ICE {
                    self.harvested_ice(p, self.inventory.held());
                }
                self.harvested_block(id);
                let hoe_seed = self.inventory.hoe_seed_drop(id, &mut self.drop_rng);
                if hoe_seed {
                    self.drop_mined_item(p, ItemStack::new(SEEDS_WHEAT, 1));
                }
                for mut stack in inventory::mined_drops(
                    &self.registry,
                    id,
                    data,
                    self.inventory.held(),
                    &mut self.drop_rng,
                )
                .into_iter()
                .flatten()
                {
                    if let Some(data) = flag_data {
                        stack.data = data;
                    }
                    self.drop_mined_item(p, stack);
                }
                if id == 690 && data == 7 {
                    self.drop_stack(ItemStack::new(16424, 1), center, DVec3::Y * 0.12);
                }
                let wear = self.inventory.wear_tool(h, id, hoe_seed, &self.registry);
                // STAT-21: ItemStack.onBlockDestroyed counts a use, damageItem a break.
                if let Some(tool) = wear.used {
                    self.item_used(tool);
                }
                if let Some(tool) = wear.broken {
                    self.item_broken(tool);
                }
            }
        }
    }
    /// `ItemWandSpawner.onUseOnBlock` (ITEM-10): a Creative player who is not
    /// sneaking spawns the wand's `monster` entity (a pig by default) half a
    /// block out from the clicked face, and the wand stays held.
    pub(super) fn use_spawner_wand(&mut self, hit: RaycastHit) -> bool {
        let Some(stack) = self.inventory.held() else {
            return false;
        };
        if stack.id != SPAWNER_WAND || !self.player.creative() || self.player.crouched {
            return false;
        }
        let center = effects::center(hit.pos);
        self.spawn_from_wand(
            stack,
            center.lerp(effects::center(hit.pos.offset(hit.face)), 0.5),
        );
        true
    }
    /// `farm_use` plus STAT-21: `Item.onUseOnBlock` returning true counts a use.
    fn counted_farm_use(
        &mut self,
        p: BlockPos,
        face: Direction,
        events: &mut Vec<SimEvent>,
    ) -> bool {
        let held = self.inventory.held().map(|stack| stack.id);
        let used = self.farm_use(p, face, events);
        if used && let Some(id) = held {
            self.item_used(id);
        }
        used
    }
    pub(super) fn use_held_item(&mut self) -> bool {
        if self.use_map() || self.painting_picker_use() || self.request_item_editor() {
            return true;
        }
        if let Some(held) = self.inventory.held()
            && let Some(slot) = armor_slot(held)
        {
            self.inventory.slots[self.inventory.active_slot_index()] =
                self.player.armor[slot].replace(held);
            self.player.refresh_armor();
            self.check_armor_sound(self.player.position);
            return true;
        }
        self.eat()
    }
    fn eat(&mut self) -> bool {
        if self.player.dead || self.player.health + self.player.remaining_healing() >= 20 {
            return false;
        }
        let Some(stack) = self.inventory.held() else {
            return false;
        };
        let hp = crate::inventory::food_healing(stack.id);
        if hp == 0 {
            return false;
        }
        if !self.player.creative() {
            self.inventory.take_one();
        }
        let instant = self.rule("doInstantHealing");
        self.player.eat_food(stack.id, instant);
        self.bite_sound(crate::inventory::ticks_per_heal(stack.id));
        if stack.id == crate::ids::FOOD_STEW_MUSHROOM && self.inventory.held().is_none() {
            self.inventory.slots[self.inventory.active_slot_index()] =
                Some(ItemStack::new(crate::ids::BOWL, 1));
        }
        true
    }

    pub(super) fn bite_sound(&mut self, ticks_per_heal: u8) {
        let rng = &mut self.sound_rng;
        self.entities.sounds.push(crate::entities::EntitySound {
            key: if ticks_per_heal >= 10 {
                "random.bite_extended"
            } else {
                "random.bite"
            },
            position: self.player.position,
            volume: 0.5 + (rng.next_float() - rng.next_float()) * 0.1,
            pitch: 1.1 + (rng.next_float() - rng.next_float()) * 0.1,
        });
    }

    pub(super) fn check_armor_sound(&mut self, position: DVec3) {
        if self.player.armor_items_changed()
            && self
                .entities
                .sounds
                .iter()
                .all(|cue| cue.key != "random.equip")
        {
            self.entities.sounds.push(crate::entities::EntitySound {
                key: "random.equip",
                position,
                volume: 2.0,
                pitch: 1.0,
            });
        }
    }
    pub(super) fn invert_lamp(&mut self, p: BlockPos, id: u16, meta: u8) {
        // BlockLogicLamp.invertLamp swaps both flags. onPlacedByWorld
        // immediately turns off an active result with the wrong signal.
        let inverted = match id {
            850 if redstone::powered(&self.world, p) => 852,
            850 => 853,
            851 => 852,
            852 if redstone::powered(&self.world, p) => 851,
            _ => 850,
        };
        self.world.set_block(p, inverted, meta);
    }

    fn switch_click(&mut self, p: BlockPos, id: u16, meta: u8, powered: bool) {
        self.world.set_metadata_without_neighbor_updates(p, meta);
        self.switch_sounds.push((p, powered));
        self.circuit_reactions(&mut [p].into(), self.ticks);
        for d in Direction::ALL {
            self.neighbor_changed(p, p.offset(d), self.ticks);
        }
        if let Some(face) = redstone::switch_mount(id, meta) {
            self.notify_through(p, face, self.ticks);
        }
    }

    pub(super) fn operate_toggle(&mut self, p: BlockPos, id: u16, meta: u8, yaw: f32) -> bool {
        let opened = match id {
            LEVER_COBBLE_STONE => {
                self.switch_click(p, id, meta ^ 16, meta & 16 == 0);
                return true;
            }
            id if block_props::is_button(id) => {
                if meta & 8 == 0 {
                    self.button_releases.insert(
                        p,
                        self.ticks + if matches!(id, 471 | 472) { 10 } else { 20 },
                    );
                    self.switch_click(p, id, meta | 8, true);
                    return true;
                }
                return false;
            }
            90 | 91 => {
                let direction = ((yaw * 4.0 / 360.0 + 0.5).floor() as i32 & 3) as u8;
                let state = if meta & 4 == 0 && meta & 3 == (direction + 2) % 4 {
                    meta & 0xf0 | direction
                } else {
                    meta
                };
                self.world.set_block(p, id, state ^ 4);
                state & 4 == 0
            }
            570 | 572 | 573 => {
                self.world.set_block(p, id, meta ^ 4);
                meta & 4 == 0
            }
            590 | 591 | 594..=597 => {
                let lower = if id.is_multiple_of(2) {
                    p
                } else {
                    p.offset(Direction::Down)
                };
                if self.world.block(lower) != id & !1 {
                    return false;
                }
                let original = self.world.meta(lower);
                let toggled = original ^ 4;
                self.world.set_block(lower, id & !1, toggled);
                let upper = lower.offset(Direction::Up);
                if self.world.block(upper) == id | 1 {
                    self.world.set_block(upper, id | 1, toggled);
                }
                // BlockLogicDoor checks support against the pre-toggle orientation.
                self.check_door_support(lower, Some(original));
                self.door_event(lower);
                return true;
            }
            _ => return false,
        };
        let _ = opened;
        self.door_event(p);
        true
    }

    pub(super) fn apply_conduit_edit(&mut self, p: BlockPos, next: u8, events: &mut Vec<SimEvent>) {
        self.world.set_block(p, redstone::CONDUIT, next);
        let at = DVec3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z));
        if next == 240 {
            let pitch = 2.6 + (self.drop_rng.next_float() - self.drop_rng.next_float()) * 0.8;
            events.push(SimEvent::WorldSound {
                key: "random.fizz",
                at,
                volume: 0.5,
                pitch,
            });
        }
        for (key, volume, pitch) in [("tile.activator.use", 1., 1.2), ("note.hat", 0.7, 0.4)] {
            events.push(SimEvent::WorldSound {
                key,
                at,
                volume,
                pitch,
            });
        }
    }

    fn use_statue(&mut self, hit: RaycastHit, bottom: bool, events: &mut Vec<SimEvent>) -> bool {
        let base = if bottom {
            hit.pos
        } else {
            hit.pos.offset(Direction::Down)
        };
        let Some(Container::Statue {
            mut armor,
            mut held,
            mut pose,
        }) = self.world.container(base)
        else {
            return false;
        };
        let y = self.player.eye().y + self.player.look().y * hit.distance - f64::from(hit.pos.y);
        let high = hit.face == Direction::Up || y >= 0.5;
        let slot = usize::from(bottom) * 2 + usize::from(!high);
        let item = self.inventory.held();
        let equip = item.and_then(armor_slot) == Some(slot);
        if self.player.crouched || (item.is_none() && held.is_none() && armor[slot].is_none()) {
            pose = (pose + 1) % 9;
            let (volume, pitch, range) = if self.player.crouched {
                (0.7, 0.2, 0.4)
            } else {
                (1., 0.15, 0.7)
            };
            events.push(SimEvent::WorldSound {
                key: "tile.scrape",
                at: effects::center(hit.pos),
                volume,
                pitch: pitch + self.drop_rng.next_float() * range,
            });
        } else {
            // BlockLogicStatue gives the hand priority over taking armor.
            let take_armor = held.is_none() && (equip || item.is_none());
            let target = if equip || take_armor {
                &mut armor[slot]
            } else {
                &mut held
            };
            let old = *target;
            let active = self.inventory.active_slot_index();
            if let Some(stack) = item {
                if stack.count == 0 {
                    return false;
                }
                if !self.player.creative() {
                    // Minecraft clears a depleted slot after the callback returns.
                    self.inventory.slots[active].as_mut().unwrap().count -= 1;
                }
            }
            *target = item.map(|stack| ItemStack { count: 1, ..stack });
            if let Some(mut returned) = old.filter(|_| !equip || take_armor) {
                let limit = returned.max_stack_size(&self.registry);
                for empty in [false, true] {
                    for i in 0..36 {
                        let index = (usize::from(self.inventory.hotbar_offset) + i) % 36;
                        let slot = &mut self.inventory.slots[index];
                        if slot.is_none() == empty {
                            inventory::put(slot, &mut returned, limit);
                        }
                    }
                }
            }
            if self.inventory.held().is_some_and(|s| s.count == 0) {
                self.inventory.slots[active] = None;
            }
        }
        self.world
            .set_container(base, Container::Statue { armor, held, pose })
    }

    #[cfg(test)]
    pub(super) fn use_block(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) -> bool {
        self.use_block_from(hit, events, (self.player.eye(), false))
    }
    pub(super) fn use_block_from(
        &mut self,
        hit: RaycastHit,
        events: &mut Vec<SimEvent>,
        launch: (DVec3, bool),
    ) -> bool {
        let p = hit.pos;
        let id = self.world.block(p);
        let meta = self.world.meta(p);
        let carrying = self.player.held_object.is_some();
        if !carrying
            && self
                .inventory
                .held()
                .is_some_and(|s| s.id == SLIMEBALL && s.count > 0)
            && redstone::make_sticky(&mut self.world, p, hit.face)
        {
            if id == 520 {
                // setBlockTypeDataNotify runs onPlacedByWorld before use returns.
                self.piston(p, 521, self.world.meta(p), true);
            }
            if !self.player.creative() {
                self.inventory.take_one();
            }
            return true;
        }
        // PlayerController.useOrPlaceItemStackOnTile: Block.onInteracted runs
        // unless sneaking with an item (or while carrying a held object).
        let can_use_tile = !self.player.crouched || !carrying && self.inventory.held().is_none();
        if self.player.crouched && self.inventory.held().is_none() && self.pickup_tile(p) {
            return true;
        }
        if can_use_tile
            && (crate::redstone::REDSTONE_ORE.contains(&id)
                || crate::redstone::GLOWING_REDSTONE_ORE.contains(&id))
        {
            let block_item = self.inventory.held().is_some_and(|stack| {
                self.registry
                    .items
                    .iter()
                    .find(|item| item.id == stack.id)
                    .map_or(stack.id < 16384, |item| item.is_block_item)
            });
            if !block_item {
                self.player.swing_arm();
                let at = DVec3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z));
                let pitch = 0.8 + self.drop_rng.next_float() * 0.1;
                let step = if matches!(id, 394 | 404) {
                    "step.permafrost"
                } else {
                    "step.stone"
                };
                for (key, volume, pitch) in [
                    (step, 1., pitch),
                    ("random.fizz", 0.1, 2.),
                    ("random.fizz", 0.1, 1.4),
                ] {
                    events.push(SimEvent::WorldSound {
                        key,
                        at,
                        volume,
                        pitch,
                    });
                }
            }
            self.activate_redstone_ore(p, id);
        }
        if id == redstone::CONDUIT
            && can_use_tile
            && !carrying
            && self
                .inventory
                .held()
                .is_none_or(|s| s.id == redstone::CONDUIT)
            && let Some(next) = redstone::conduit::edit(
                &self.world,
                p,
                hit.face,
                self.player.crouched,
                self.inventory.held().is_some(),
            )
        {
            self.apply_conduit_edit(p, next, events);
            return true;
        }
        if can_use_tile
            && let Some(bottom) = block_props::statue_bottom(id)
            && self.use_statue(hit, bottom, events)
        {
            return true;
        }
        if can_use_tile && id == MOB_SPAWNER && self.player.creative() {
            self.item_editor = Some(ItemEditor::Spawner { pos: p });
            return true;
        }
        if can_use_tile && (850..=853).contains(&id) && self.inventory.held().is_none() {
            self.invert_lamp(p, id, meta);
            return true;
        }
        if can_use_tile && self.use_block_attachment(p, id, meta) {
            return true;
        }
        if !carrying && self.use_sign(p) || can_use_tile && self.use_special_tile(p) {
            return true;
        }
        if id == 610 && can_use_tile {
            self.sleep_at(p);
            return true;
        }
        if id == NOTE_BLOCK && can_use_tile {
            // BlockLogicNote keeps the note in the block data; it has no tile.
            let note = meta & 63;
            let n = meta & !63 | ((note + if self.player.crouched { 24 } else { 1 }) % 25);
            self.world.set_block(p, id, n);
            self.play_note(p, n);
            return true;
        }
        if can_use_tile
            && id == 580
            && self
                .inventory
                .held()
                .is_some_and(|s| matches!(s.id, 16387 | 16529))
        {
            self.ignite_tnt(p, false);
            self.damage_held(1);
            return true;
        }
        if id == JUKEBOX
            && !(carrying && self.player.crouched)
            && let Some(Container::Jukebox(record)) = self.world.container(p)
        {
            if let Some(record) = record
                && (!self.player.crouched || self.inventory.held().is_none())
            {
                events.push(self.eject_record(p, record));
                return true;
            } else if !carrying
                && record.is_none()
                && meta == 0
                && let Some(stack) = self
                    .inventory
                    .held()
                    .filter(|s| (18384..=18395).contains(&s.id))
            {
                self.world
                    .set_container(p, Container::Jukebox(Some(stack.id)));
                self.world.set_block(p, JUKEBOX, 1);
                if !self.player.creative() {
                    self.inventory.take_one();
                }
                let event = [
                    "record.13",
                    "record.cat",
                    "record.blocks",
                    "record.chirp",
                    "record.far",
                    "record.mall",
                    "record.mellohi",
                    "record.stal",
                    "record.strad",
                    "record.ward",
                    "record.wait",
                    "record.dog",
                ][usize::from(stack.id - 18384)];
                events.push(SimEvent::Record {
                    pos: p,
                    event: Some(event),
                });
                return true;
            }
        }
        if matches!(id, CAKE | PUMPKIN_PIE)
            && (!self.player.crouched || !carrying && self.inventory.held().is_none())
            && self.player.health < 20
        {
            let (slices, hp) = if id == CAKE { (6, 3) } else { (4, 5) };
            self.player.heal(hp);
            if meta >= slices - 1 {
                self.world.set_block(p, AIR, 0);
            } else {
                self.world.set_block(p, id, meta + 1);
            }
            return true;
        }
        if can_use_tile {
            if self.harvest_foliage(p, true) || self.stack_flower(p, events) {
                return true;
            }
            match id {
                PUMPKIN if self.inventory.held().is_some_and(|s| is_sword(s.id)) => {
                    // Carving uses the horizontal heading as the placement side.
                    let heading = self.placement_directions(hit.face).heading;
                    let facing = self.placement_directions(heading).horizontal.opposite();
                    self.damage_held(1);
                    self.world.set_block(p, PUMPKIN_CARVED_IDLE, facing as u8);
                    return true;
                }
                _ if self.open_tile_entity(p) => return true,
                REPEATER_IDLE | REPEATER_ACTIVE => {
                    self.world
                        .set_block(p, id, meta & 3 | meta.wrapping_add(4) & 12);
                    return true;
                }
                _ if self.operate_toggle(p, id, meta, self.player.yaw) => return true,
                _ => {}
            }
        }
        if carrying {
            let dest = p.offset(hit.face);
            if let Some(id) = self.place_held_object(dest, hit.face) {
                events.push(SimEvent::BlockPlaced { pos: dest, id });
            }
            return false;
        }
        if self.request_nbt(nbt_editor::Target::Tile(p))
            || self.use_spawner_wand(hit)
            || self.paint_block(p)
            || self.vehicle_item(p, hit.face)
            || self.counted_farm_use(p, hit.face, events)
            || self.place_painting(hit)
        {
            return true;
        }
        let Some(stack) = self.inventory.held() else {
            return false;
        };
        if id == 712 && self.mark_map_flag(p, stack) {
            return true;
        }
        if stack.id == 16526 && id == 712 && !self.player.crouched {
            return self.copy_flag(p, stack, events);
        }
        if stack.id == AMMO_PEBBLE {
            if !self.place_pebbles(hit, events) {
                self.launch_held(launch);
            }
            return false;
        }
        // These are Java's item-on-air fallback, even if the ray hit a tile.
        if self.launch_held(launch) || self.use_bucket(events) || self.use_held_item() {
            return false;
        }
        if matches!(stack.id, 16387 | 16529) {
            let pos = p.offset(hit.face);
            let fire = if self.infinite_fire_fuel(id, FIRE_SULFURIC) {
                FIRE_SULFURIC
            } else {
                FIRE
            };
            if self.world.block(pos) == AIR && self.world.set_block(pos, fire, 0) {
                if self.world.block(pos) == fire && !self.can_fire_stay(pos) {
                    self.world.set_block(pos, AIR, 0);
                }
                self.entities.sounds.push(crate::entities::EntitySound {
                    key: "fire.ignite",
                    position: effects::center(pos),
                    volume: 1.0,
                    pitch: self.sound_rng.next_float() * 0.4 + 0.8,
                });
                self.damage_held(1);
                events.push(SimEvent::BlockPlaced {
                    pos,
                    id: self.world.block(pos),
                });
            }
            return false;
        }
        self.place_held_block(hit, stack, events);
        // Successful block placement emits BlockPlaced, including signs and layers.
        false
    }
    fn place_pebbles(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) -> bool {
        let accumulates = |p| self.world.block(p) == OVERLAY_PEBBLES && self.world.meta(p) < 2;
        let pos = if accumulates(hit.pos)
            || self.world.blocks.is_replaceable(self.world.block(hit.pos))
        {
            hit.pos
        } else {
            hit.pos.offset(hit.face)
        };
        let meta = if self.world.block(pos) == OVERLAY_PEBBLES {
            let count = self.world.meta(pos);
            if count >= 2 {
                return false;
            }
            count + 1
        } else if self.world.blocks.is_replaceable(self.world.block(pos))
            && self.full_support_below(pos)
        {
            0
        } else {
            return false;
        };
        if !self.world.set_block(pos, OVERLAY_PEBBLES, meta) {
            return false;
        }
        if !self.player.creative() {
            self.inventory.take_one();
        }
        events.push(SimEvent::BlockPlaced {
            pos,
            id: OVERLAY_PEBBLES,
        });
        true
    }

    /// Java Mob resolves each block's preferred mode after checking rotation lock.
    pub(super) fn placement_directions(&self, face: Direction) -> PlacementDirections {
        let [yaw, pitch] = self
            .placement_rotation
            .unwrap_or([self.player.yaw, self.player.pitch]);
        let turns = (-f64::from(yaw) / 90. + 0.5).floor() as i32;
        let heading = [
            Direction::South,
            Direction::East,
            Direction::North,
            Direction::West,
        ][turns.rem_euclid(4) as usize];
        let look = if pitch < -45. {
            Direction::Up
        } else if pitch > 45. {
            Direction::Down
        } else {
            heading
        };
        let locked = self.placement_rotation.is_some();
        let side = !locked && self.placement_mode == PlacementMode::Side;
        let facing = locked || self.placement_mode == PlacementMode::Facing;
        let from_side = if Direction::HORIZONTAL.contains(&face) {
            face.opposite()
        } else {
            heading
        };
        PlacementDirections {
            heading,
            look,
            facing: if side { face } else { look },
            axis: if facing { look } else { face },
            horizontal: if side { from_side } else { heading },
            trapdoor: if facing { heading } else { from_side },
            upper: if locked {
                Some(pitch.is_sign_negative())
            } else if facing {
                Some(pitch < 0.)
            } else {
                None
            },
        }
    }

    pub(super) fn can_place_at(&self, q: BlockPos, id: u16, face: Direction) -> bool {
        self.can_place_inside(q)
            && match id {
                522 | 523 | 525 => false,
                591 | 593 | 595 | 597 | 599 => {
                    self.world.block(q.offset(Direction::Down)) == id - 1
                }
                690 | 691 => self.world.block(q.offset(Direction::Down)) == 700,
                510..=512 | 540..=542 | OVERLAY_PEBBLES => self.full_support_below(q),
                REDSTONE_WIRE => self.center_supported(q, Direction::Down),
                id if redstone::plate(id) => self.center_supported(q, face.opposite()),
                310..=323 | 330..=335 | MUSHROOM_BROWN | MUSHROOM_RED => self.flower_soil(id, q),
                SUGARCANE => self.cane_can_stay(q),
                CACTUS => self.cactus_can_stay(q),
                ALGAE => self.world.block(q) == AIR && self.algae_support(q),
                874 => self.jar_has_support(q),
                id if block_props::statue_bottom(id) == Some(true) => {
                    self.can_place_inside(q.offset(Direction::Up))
                }
                CAKE | PUMPKIN_PIE => self.edible_has_support(q),
                _ => true,
            }
    }

    pub(super) fn placement_blocked(&self, pos: BlockPos, id: u16, meta: u8) -> bool {
        if !self.world.blocks.is_collidable(id) {
            return false;
        }
        let bounds = physics::bounds_at(&self.world, pos, id, meta);
        bounds.intersects(&self.player.bounds()) || self.entities.blocks_placement(&bounds)
    }

    pub(super) fn place_held_block(
        &mut self,
        hit: RaycastHit,
        stack: ItemStack,
        events: &mut Vec<SimEvent>,
    ) {
        let hit_y =
            self.player.eye().y + self.player.look().y * hit.distance - f64::from(hit.pos.y);
        self.place_held_block_at(hit, stack, hit_y, events);
    }

    pub(super) fn place_held_block_at(
        &mut self,
        hit: RaycastHit,
        stack: ItemStack,
        hit_y: f64,
        events: &mut Vec<SimEvent>,
    ) {
        let p = hit.pos;
        if stack.id == 16526 {
            self.place_flag(hit, stack, events);
            return;
        }
        if matches!(stack.id, 16451 | 16549) {
            self.place_sign(hit, stack, events);
            return;
        }
        let Some(mut id) =
            Self::attachment_block(stack.id).or_else(|| placed_block(&self.registry, stack.id))
        else {
            return;
        };
        if id == AIR || !self.world.blocks.palette.contains(&id) {
            return;
        }
        if self.place_layer_item(hit, stack, id, hit_y, events) {
            return;
        }
        // Raw block IDs can also be obtained with /give. Only dedicated
        // door, bed and statue items place and orient a pair of blocks.
        let paired_item = stack.id >= 16384;
        let data = stack.meta as u8;
        let q = if id == ALGAE {
            p.offset(Direction::Up)
        } else if self.world.block(p) != id && self.can_place_inside(p) {
            p
        } else {
            p.offset(hit.face)
        };
        if id == 852 && !redstone::powered(&self.world, q) {
            id = 853;
        }
        if id == 825 {
            if let Some(pos) = self.place_rubyglass(q, hit.face) {
                if !self.player.creative() {
                    self.inventory.take_one();
                }
                events.push(SimEvent::BlockPlaced { pos, id });
            }
            return;
        }
        if block_props::is_slab(id)
            && let Some(target) = [p, q].into_iter().find(|&pos| {
                let meta = self.world.meta(pos);
                let y = hit_y - f64::from(pos.y - p.y);
                self.world.block(pos) == id
                    && meta & !3 == data
                    && ((meta & 3 == 0 && y > 0.5 - 1. / 4096.)
                        || (meta & 3 == 2 && y < 0.5 + 1. / 4096.))
            })
        {
            if !self.placement_blocked(target, id, data | 1)
                && self.world.set_block(target, id, data | 1)
            {
                self.item_used(stack.id);
                if !self.player.creative() {
                    self.inventory.take_one();
                }
                events.push(SimEvent::BlockPlaced { pos: target, id });
            }
            return;
        }
        if self.place_climbable(hit, stack, id, events) {
            return;
        }
        if Self::specimen_item(id).is_some() {
            let pos = if self.can_place_inside(p) {
                p
            } else {
                p.offset(hit.face)
            };
            if self.can_place_inside(pos)
                && !self.placement_blocked(pos, id, self.world.meta(pos))
                && let Some(meta) = self.specimen_mount(pos, hit.face, hit_y)
                && self.world.set_block(pos, id, meta)
            {
                if !self.player.creative() {
                    self.inventory.take_one();
                }
                events.push(SimEvent::BlockPlaced { pos, id });
            }
            return;
        }
        if !self.can_place_at(q, id, hit.face) {
            return;
        }
        let dirs = self.placement_directions(hit.face);
        let rotation = PlacementDirections::rotation(dirs.horizontal);
        let upper = dirs.upper.unwrap_or_else(|| {
            hit.face == Direction::Down
                || (Direction::HORIZONTAL.contains(&hit.face) && hit_y > 0.5)
        });
        let meta = match id {
            20 | 280..=287 | 771 | 772 | 1072 => axis_meta(dirs.axis),
            redstone::MATCHER | redstone::MATCHER_ACTIVE => axis_meta(dirs.facing),
            90 | 91 => (data & !3) | ((rotation + 2) & 3),
            WORKBENCH => dirs.horizontal.opposite() as u8,
            261 | 500 | 501 | ACTIVATOR | DISPENSER | 790..=793 => dirs.facing.opposite() as u8,
            520 | 521 | 524 => {
                dirs.facing.opposite() as u8
                    | match id {
                        520 => 128,
                        521 => 136,
                        _ => 144,
                    }
            }
            id if block_props::is_slab(id) => data & !3 | if upper { 2 } else { 0 },
            id if block_props::is_stairs(id) => {
                (data & 0xf0) | [2, 1, 3, 0][rotation as usize] | if upper { 8 } else { 0 }
            }
            570..=574 => {
                (data & 0xf0)
                    | (match dirs.trapdoor {
                        Direction::South => 0,
                        Direction::North => 1,
                        Direction::East => 2,
                        Direction::West => 3,
                        _ => unreachable!(),
                    })
                    | if upper { 8 } else { 0 }
            }
            TORCH_COAL => {
                let Some(orientation) = self.coal_torch_placement(q, hit.face) else {
                    return;
                };
                orientation
            }
            id if matches!(
                id,
                REDSTONE_TORCH_ACTIVE | REDSTONE_TORCH_IDLE | LEVER_COBBLE_STONE
            ) || block_props::is_button(id) =>
            {
                if !self.center_supported(q, hit.face.opposite()) {
                    return;
                }
                let side = match hit.face {
                    Direction::East => 1,
                    Direction::West => 2,
                    Direction::South => 3,
                    Direction::North => 4,
                    Direction::Up if block_props::is_button(id) => 6,
                    Direction::Down if block_props::is_button(id) => 5,
                    Direction::Up if id == LEVER_COBBLE_STONE => {
                        5 + u8::from(rotation.is_multiple_of(2))
                    }
                    Direction::Up => 5,
                    Direction::Down if id == LEVER_COBBLE_STONE => {
                        7 + u8::from(rotation.is_multiple_of(2))
                    }
                    _ => return,
                };
                (data & 0xf0) | side
            }
            590..=599 if paired_item => {
                let left = Direction::HORIZONTAL[((rotation + 1) % 4) as usize];
                let right = left.opposite();
                let support = |dir| {
                    [q, q.offset(Direction::Up)]
                        .into_iter()
                        .filter(|&block| {
                            self.world
                                .blocks
                                .is_solid(self.world.block(block.offset(dir)))
                        })
                        .count()
                };
                let door_at = |dir| self.world.block(q.offset(dir)) == id;
                let mirrored = if door_at(left) && !door_at(right) {
                    self.world.meta(q.offset(left)) & 8 == 0
                } else {
                    let (l, r) = (support(left), support(right));
                    !(l > 0 && hit.face == right) && ((r > 0 && hit.face == left) || r > l)
                };
                let facing = (rotation + 1) % 4;
                let hinge = if mirrored {
                    facing.wrapping_sub(1) & 3 | 12
                } else {
                    facing
                };
                // ItemDoor writes the inverted dye nibble on every material,
                // including unpainted doors. Activators use the same encoding.
                hinge | ((15 - (data & 15)) << 4)
            }
            id if paired_item && block_props::statue_bottom(id) == Some(true) => {
                if self.placement_rotation.is_some() {
                    (PlacementDirections::rotation(dirs.heading) * 4 + 8) & 15
                } else {
                    (((f64::from(self.player.yaw) + 180.) * (16. / 360.) + 0.5).floor() as i32 & 15)
                        as u8
                }
            }
            610 if paired_item => PlacementDirections::rotation(dirs.heading),
            512 => rotation & 1,
            550 => {
                let direction = if self.placement_rotation.is_some() {
                    dirs.look
                } else {
                    hit.face.opposite()
                };
                ((direction as u8) << 1) | u8::from(redstone::powered(&self.world, q))
            }
            REPEATER_IDLE | REPEATER_ACTIVE => (rotation + 2) & 3,
            290..=300 => 1,
            310..=323 | MUSHROOM_BROWN | MUSHROOM_RED => 128,
            330..=335 | 1030 | 1031 | 1060 | 1061 => data | 128,
            id if redstone::plate(id) => (hit.face.opposite() as u8) << 1 | data & 0xf0,
            680..=683 => rotation | (data & 0xf0),
            660..=663 | 670..=671 => dirs.horizontal.opposite() as u8,
            _ => stack.meta as u8,
        };
        if matches!(id, CAKE | PUMPKIN_PIE)
            && !self
                .world
                .blocks
                .is_solid(self.world.block(q.offset(Direction::Down)))
        {
            return;
        }
        if self.placement_blocked(q, id, meta) {
            return;
        }
        if paired_item && (590..=599).contains(&id) {
            let up = q.offset(Direction::Up);
            if !self.world.contains(up)
                || !self.world.blocks.is_replaceable(self.world.block(up))
                || !self
                    .world
                    .blocks
                    .is_solid(self.world.block(q.offset(Direction::Down)))
                || self.placement_blocked(up, id + 1, meta)
            {
                return;
            }
            self.world.set_block(up, id + 1, meta);
        }
        if paired_item && id == 610 {
            let h = q.offset(redstone::repeater_input(meta));
            if !self.world.contains(h)
                || !self.world.blocks.is_replaceable(self.world.block(h))
                || self.placement_blocked(h, id, meta | 8)
            {
                return;
            }
            self.world.set_block(h, id, meta | 8);
        }
        if self.world.set_block(q, id, meta) {
            if paired_item && block_props::statue_bottom(id) == Some(true) {
                self.world.set_block(q.offset(Direction::Up), id + 1, meta);
            }
            self.world.apply_item_tile_data(q, stack);
            if id == THERMAL_VENT
                && self.dimension == 0
                && self.world.block(q.offset(Direction::Down)) == THERMAL_VENT
            {
                self.world.owned_vents.insert(q);
            }
            if id == redstone::CONDUIT {
                redstone::conduit::placed(
                    &mut self.world,
                    q,
                    hit.face.opposite(),
                    dirs.look.opposite(),
                    self.player.crouched,
                );
            }
            self.update_placed_pumice(q, id);
            if (540..=542).contains(&id) {
                redstone::place_track(&mut self.world, q);
            }
            if (680..=683).contains(&id) {
                let sneak = self.player.crouched.then_some(hit.face);
                self.join_chest(q, id, meta, sneak);
            }
            // STAT-21: ItemBlock.onUseOnBlock returned true, which counts a use.
            self.item_used(stack.id);
            if !self.player.creative() {
                self.inventory.take_one();
            }
            events.push(SimEvent::BlockPlaced { pos: q, id });
        }
    }
}
