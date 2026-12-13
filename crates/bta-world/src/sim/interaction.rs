//! Player raycasting, mining, block/item use, placement, and container slot clicks.

use super::*;

impl Sim {
    /// Interaction sound keys for this simulation tick.
    pub fn interaction_sounds(&self) -> &[(BlockPos, &'static str)] {
        &self.sounds
    }

    /// Button and lever clicks, paired with the new powered state.
    pub fn switch_sounds(&self) -> &[(BlockPos, bool)] {
        &self.switch_sounds
    }

    /// Supporting block and outward face for the bridge placement preview.
    pub fn easy_bridge_target(&self) -> Option<(BlockPos, Direction)> {
        if !self.inventory.held().is_some_and(|s| {
            placed_block(&self.registry, s.id)
                .is_some_and(|id| self.world.blocks.palette.contains(&id))
        }) || self.player.held_object.is_some()
            || !self.easy_bridge
            || !self.player.grounded
            || self.player.pitch <= 45.
            || self.target().is_some()
        {
            return None;
        }
        let look = self.player.look();
        let face = if look.x.abs() > look.z.abs() {
            if look.x > 0. {
                Direction::East
            } else {
                Direction::West
            }
        } else if look.z > 0. {
            Direction::South
        } else {
            Direction::North
        };
        let feet = self.player.position;
        let below = BlockPos::from_coords((feet - DVec3::Y * 0.25).to_array());
        let target = if self.world.block(below) == AIR {
            below
        } else {
            below.offset(face)
        };
        let support = target.offset(face.opposite());
        (self.world.contains(target)
            && self.world.blocks.is_solid(self.world.block(support))
            && self.world.blocks.is_replaceable(self.world.block(target)))
        .then_some((support, face))
    }
    pub fn target(&self) -> Option<RaycastHit> {
        physics::raycast_selection(
            &self.world,
            self.player.eye(),
            self.player.look(),
            self.player.reach(),
        )
    }

    pub fn pick_target(&self) -> Option<RaycastHit> {
        physics::raycast_selection(&self.world, self.player.eye(), self.player.look(), 256.0)
    }

    pub(super) fn pick_block(&mut self, pos: BlockPos) {
        let Some(wanted) = inventory::pick_block_stack(
            &self.registry,
            self.world.block(pos),
            self.world.meta(pos),
        ) else {
            return;
        };
        let matches = |slot: Option<ItemStack>| {
            slot.is_some_and(|stack| stack.id == wanted.id && stack.meta == wanted.meta)
        };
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
    /// Item shown in first person and above the hotbar.
    pub fn displayed_item(&self) -> Option<ItemStack> {
        self.player
            .held_object
            .as_ref()
            .map(|held| {
                ItemStack::with_meta(
                    block_item(&self.registry, held.block),
                    1,
                    i16::from(held.meta),
                )
            })
            .or_else(|| self.inventory.held())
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
    pub(super) fn drop_mined_item(&mut self, p: BlockPos, stack: ItemStack) {
        // World.dropItem(TilePosc, ItemStack) and EntityItem's initial throw.
        let pos = effects::center(p)
            + DVec3::new(
                (self.drop_rng.next_double() - 0.5) * 0.7,
                self.drop_rng.next_double() * 0.175,
                (self.drop_rng.next_double() - 0.5) * 0.7,
            );
        let velocity = DVec3::new(
            (self.drop_rng.next_double() * 0.2 - 0.1) as f32 as f64,
            0.2,
            (self.drop_rng.next_double() * 0.2 - 0.1) as f32 as f64,
        );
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
        let sword =
            held.is_some_and(|s| matches!(s.id, 16395 | 16396 | 16400 | 16404 | 16411 | 16493));
        let (strength, default) = if sword {
            (if block == 620 { 15. } else { 1.5 }, 1.51) // 620: cobweb
        } else {
            let props = crate::inventory::MiningProperties::for_block(&self.registry, block, held);
            (if held.is_some() { props.speed } else { 1. }, 1.01)
        };
        strength <= default
    }
    pub(super) fn mine(&mut self, hit: RaycastHit, opening_hit: bool, events: &mut Vec<SimEvent>) {
        let p = hit.pos;
        let mut id = self.world.block(p);
        if opening_hit
            && !self
                .inventory
                .held()
                .is_some_and(|s| inventory::prevents_attack_interaction(s.id))
        {
            self.harvest_foliage(p);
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
                self.operate_toggle(p, id, data);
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
        if let Some(container) = self.world.container(p) {
            let mut items = container.slots();
            if let Container::MeshGold { filter } = &container {
                items.push(*filter);
            }
            if let Container::Jukebox(Some(record)) = container {
                items.push(Some(ItemStack::new(record, 1)));
                events.push(SimEvent::Record {
                    pos: p,
                    event: None,
                });
            }
            for s in items.into_iter().flatten() {
                self.drop_stack(s, center, DVec3::Y * 0.1);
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
        if self.world.set_block(p, AIR, 0) {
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
                for stack in inventory::mined_drops(
                    &self.registry,
                    id,
                    data,
                    self.inventory.held(),
                    &mut self.drop_rng,
                )
                .into_iter()
                .flatten()
                {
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
        use crate::entities::WorldEntityKind;
        let Some(stack) = self.inventory.held() else {
            return false;
        };
        if stack.id != 16536 || !self.player.creative() || self.player.crouched {
            return false;
        }
        let key = match stack.data.get().get("monster") {
            Some(bta_core::nbt::NbtTag::String(id)) if !id.is_empty() => id.clone(),
            _ => "Pig".to_owned(),
        };
        // Entity ids may be stored in the legacy dispatcher spelling ("Pig").
        let kind = WorldEntityKind::from_key(&crate::containers::spawner_mob_id(&key));
        if let Some(kind) = kind {
            let (nx, ny, nz) = hit.face.normal();
            let at = DVec3::new(
                f64::from(hit.pos.x) + 0.5 + f64::from(nx) * 0.5,
                f64::from(hit.pos.y) + 0.5 + f64::from(ny) * 0.5,
                f64::from(hit.pos.z) + 0.5 + f64::from(nz) * 0.5,
            );
            let id = self.entities.spawn_extended(kind, at, DVec3::ZERO);
            self.entities.spawn_init(&self.world, id);
        }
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
        if self.painting_picker_use() {
            return true;
        }
        if let Some(held) = self.inventory.held()
            && let Some(slot) = match held.id {
                QUIVER | QUIVER_GOLD => Some(1),
                ICE_SKATES => Some(3),
                id => crate::inventory::armor_properties(id).map(|piece| piece.slot),
            }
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
    fn operate_toggle(&mut self, p: BlockPos, id: u16, meta: u8) -> bool {
        let opened = match id {
            LEVER_COBBLE_STONE => {
                self.world.set_block(p, id, meta ^ 16);
                self.switch_sounds.push((p, meta & 16 == 0));
                return true;
            }
            id if block_props::is_button(id) => {
                if meta & 8 == 0 {
                    self.world.set_block(p, id, meta | 8);
                    self.button_releases.insert(
                        p,
                        self.ticks + if matches!(id, 471 | 472) { 10 } else { 20 },
                    );
                    self.switch_sounds.push((p, true));
                    return true;
                }
                return false;
            }
            90 | 91 => {
                let direction = ((self.player.yaw * 4.0 / 360.0 + 0.5).floor() as i32 & 3) as u8;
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
                let toggled = self.world.meta(lower) ^ 4;
                self.world.set_block(lower, id & !1, toggled);
                let upper = lower.offset(Direction::Up);
                if self.world.block(upper) == id | 1 {
                    self.world.set_block(upper, id | 1, toggled);
                }
                self.door_event(lower);
                return true;
            }
            _ => return false,
        };
        let _ = opened;
        self.door_event(p);
        true
    }

    pub(super) fn use_block(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) -> bool {
        let p = hit.pos;
        let id = self.world.block(p);
        let meta = self.world.meta(p);
        let carrying = self.player.held_object.is_some();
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
                self.drop_stack(
                    ItemStack::new(record, 1),
                    effects::center(p) + DVec3::Y,
                    DVec3::ZERO,
                );
                self.world.set_container(p, Container::Jukebox(None));
                self.world.set_block(p, JUKEBOX, 0);
                events.push(SimEvent::Record {
                    pos: p,
                    event: None,
                });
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
            if self.harvest_foliage(p) || self.stack_flower(p, events) {
                return true;
            }
            match id {
                _ if self.open_tile_entity(p) => return true,
                REPEATER_IDLE | REPEATER_ACTIVE => {
                    self.world
                        .set_block(p, id, meta & 3 | meta.wrapping_add(4) & 12);
                    return true;
                }
                _ if self.operate_toggle(p, id, meta) => return true,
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
        if self.use_spawner_wand(hit)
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
        if stack.id == AMMO_PEBBLE {
            if !self.place_pebbles(hit, events) {
                self.launch_held();
            }
            return false;
        }
        // These are Java's item-on-air fallback, even if the ray hit a tile.
        if self.launch_held() || self.use_bucket(events) || self.use_held_item() {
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

    pub(super) fn placement_face(&self, face: Direction, rotation: u8) -> Direction {
        let pitch = self
            .placement_rotation
            .map_or(self.player.pitch, |lock| lock[1]);
        match self.placement_mode {
            PlacementMode::Default => face,
            PlacementMode::Auto if pitch.abs() > 45. => {
                if pitch > 0. {
                    Direction::Up
                } else {
                    Direction::Down
                }
            }
            PlacementMode::Horizontal | PlacementMode::Auto => [
                Direction::North,
                Direction::East,
                Direction::South,
                Direction::West,
            ][rotation as usize],
            PlacementMode::Vertical => {
                if pitch >= 0. {
                    Direction::Up
                } else {
                    Direction::Down
                }
            }
        }
    }

    fn placement_blocked(&self, pos: BlockPos, id: u16, meta: u8) -> bool {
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
        let p = hit.pos;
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
        if self.place_layer_item(hit, stack, id, events) {
            return;
        }
        if (590..=599).contains(&id) {
            id &= !1;
        }
        let hit_y = self.player.eye().y + self.player.look().y * hit.distance - f64::from(p.y);
        let data = stack.meta as u8;
        let q = if self.world.block(p) != id && self.can_place_inside(p) {
            p
        } else {
            p.offset(hit.face)
        };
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
        if !self.can_place_inside(q)
            || (matches!(id, 510..=512 | 540..=542 | OVERLAY_PEBBLES)
                && !self.full_support_below(q))
            || (id == REDSTONE_WIRE && !self.center_supported(q, Direction::Down))
            || (redstone::plate(id) && !self.center_supported(q, hit.face.opposite()))
            || (id == SUGARCANE && !self.cane_can_stay(q))
            || (id == CACTUS && !self.cactus_can_stay(q))
            || (id == 874 && !self.jar_has_support(q))
            || (matches!(id, CAKE | PUMPKIN_PIE) && !self.edible_has_support(q))
        {
            return;
        }
        let [yaw, pitch] = self
            .placement_rotation
            .unwrap_or([self.player.yaw, self.player.pitch]);
        let rotation = ((yaw / 90.).round() as i32).rem_euclid(4) as u8;
        let heading = (-f64::from(yaw) / 90. + 0.5).floor() as i32;
        let horizontal = [
            Direction::South,
            Direction::East,
            Direction::North,
            Direction::West,
        ][heading.rem_euclid(4) as usize];
        let upper = hit.face == Direction::Down
            || (Direction::HORIZONTAL.contains(&hit.face) && hit_y > 0.5);
        let place_face = self.placement_face(hit.face, rotation);
        let meta = match id {
            20 | 280..=287 | 771 | 772 | 1072 => match place_face {
                Direction::North | Direction::South => 1,
                Direction::East | Direction::West => 2,
                _ => 0,
            },
            90 | 91 => (data & !3) | [2, 1, 0, 3][heading.rem_euclid(4) as usize],
            WORKBENCH => horizontal.opposite() as u8,
            261 => match pitch {
                p if p < -45.0 => Direction::Down as u8,
                p if p > 45.0 => Direction::Up as u8,
                _ => horizontal.opposite() as u8,
            },
            id if block_props::is_slab(id) => data & !3 | if upper { 2 } else { 0 },
            id if block_props::is_stairs(id) => {
                (data & 0xf0) | [2, 1, 3, 0][rotation as usize] | if upper { 8 } else { 0 }
            }
            570..=574 => {
                (data & 0xf0)
                    | (match hit.face {
                        Direction::South => 1,
                        Direction::North => 0,
                        Direction::East => 3,
                        Direction::West => 2,
                        _ => [0, 3, 1, 2][rotation as usize],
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
            590..=599 => {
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
                hinge
                    | if id == 594 {
                        (15 - (data & 15)) << 4
                    } else {
                        0
                    }
            }
            610 => rotation,
            512 => rotation & 1,
            550 => {
                let direction = match self.placement_rotation {
                    Some([_, pitch]) if pitch < -45. => Direction::Up,
                    Some([_, pitch]) if pitch > 45. => Direction::Down,
                    Some([yaw, _]) => {
                        let turns = (-f64::from(yaw) / 90. + 0.5).floor() as i32;
                        [
                            Direction::South,
                            Direction::East,
                            Direction::North,
                            Direction::West,
                        ][turns.rem_euclid(4) as usize]
                    }
                    None => hit.face.opposite(),
                };
                ((direction as u8) << 1) | u8::from(redstone::powered(&self.world, q))
            }
            REPEATER_IDLE | REPEATER_ACTIVE => (rotation + 2) & 3,
            290..=300 => 1,
            310..=323 | MUSHROOM_BROWN | MUSHROOM_RED => 128,
            330..=335 => data | 128,
            id if redstone::plate(id) => (hit.face.opposite() as u8) << 1 | data & 0xf0,
            500 | 520 | 521 | 561 | DISPENSER => {
                place_face as u8
                    | if id == 521 {
                        136
                    } else if id == 520 {
                        128
                    } else {
                        0
                    }
            }
            680..=683 => rotation | (data & 0xf0),
            790..=793 if self.player.pitch < -45. => Direction::Down as u8,
            790..=793 if self.player.pitch > 45. => Direction::Up as u8,
            790..=793 | 660..=663 | 670..=671 => [2, 5, 3, 4][rotation as usize],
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
        if (590..=599).contains(&id) {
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
        if id == 610 {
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
