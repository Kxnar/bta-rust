//! Player raycasting, mining, block/item use, placement, and container slot clicks.

use super::*;

impl Sim {
    /// Interaction sound keys for this simulation tick.
    pub fn interaction_sounds(&self) -> &[(BlockPos, &'static str)] {
        &self.sounds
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
        physics::raycast_block(
            &self.world,
            self.player.eye(),
            self.player.look(),
            self.player.reach(),
        )
    }
    /// Item shown in first person and above the hotbar.
    pub fn displayed_item(&self) -> Option<ItemStack> {
        self.player
            .held_object
            .as_ref()
            .map(|held| ItemStack {
                id: block_item(&self.registry, held.block),
                meta: i16::from(held.meta),
                count: 1,
            })
            .or_else(|| self.inventory.held())
    }

    pub(crate) fn select_creative(&mut self, id: u16) -> bool {
        if !self.player.creative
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
        self.entities
            .spawn(EntityKind::Dropped(stack), pos, velocity);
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
            self.inventory
                .slots
                .get_mut(i as usize)
                .is_some_and(|s| crate::inventory::transfer(s, target, &self.registry))
        } else if let Some(mut item) = *target {
            let n = self.inventory.insert(item, &self.registry);
            let changed = n != item.count;
            item.count = n;
            *target = (n > 0).then_some(item);
            changed
        } else {
            false
        }
    }
    pub(super) fn mine(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) {
        let p = hit.pos;
        let mut id = self.world.block(p);
        let h = self.world.blocks.hardness(id);
        if h < 0. && !self.player.creative {
            self.mining = None;
            return;
        }
        // `PlayerController.continueDestroyBlock`: a strength of 1 breaks at once,
        // otherwise progress accumulates until it exceeds 1.
        let strength = if self.player.creative || h == 0. {
            1.
        } else {
            crate::inventory::MiningProperties::for_block(&self.registry, id, self.inventory.held())
                .progress(
                    h,
                    (if self.player.grounded { 1. } else { 5. })
                        * (if self.player.underwater(&self.world) {
                            5.
                        } else {
                            1.
                        }),
                )
        };
        let instant = strength >= 1.;
        // RED-25: PlayerController.hitBlock calls onAttacked when a
        // non-instant dig starts on a new position; redstone ore lights.
        if !instant
            && self.player.held_object.is_none()
            && self.mining.is_none_or(|s| s.pos != p)
            && matches!(id, 390..=394)
        {
            self.light_redstone(p, self.ticks);
            id = self.world.block(p);
        }
        let progress = self
            .mining
            .filter(|s| s.pos == p && s.block == id)
            .map_or(0., |s| s.progress)
            + strength;
        if !instant && progress <= 1. {
            self.mining = Some(Mining {
                pos: p,
                block: id,
                progress,
            });
            return;
        }
        self.mining = None;
        if !self.player.creative {
            // The pause before the next block can be worked on.
            self.destroy_delay = match strength {
                s if s >= 1. => 1,
                s if s > 0.5 => 2,
                s if s > 0.4 => 3,
                s if s > 0.3 => 4,
                _ => 5,
            };
        }
        let center = DVec3::new(p.x as f64 + 0.5, p.y as f64 + 0.25, p.z as f64 + 0.5);
        if let Some(container) = self.world.container(p) {
            let mut items = container.slots();
            if let Container::MeshGold { filter } = &container {
                items.push(*filter);
            }
            if let Container::Jukebox(Some(record)) = container {
                items.push(Some(ItemStack::new(record, 1)));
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
        let data = self.world.meta(p);
        if (680..=683).contains(&id) {
            self.split_chest(p);
        }
        if id == 610 {
            let dir = redstone::repeater_input(data);
            let other = p.offset(if data & 8 == 0 { dir } else { dir.opposite() });
            if self.world.block(other) == 610 {
                self.world.set_block(other, AIR, 0);
            }
        }
        if self.world.set_block(p, AIR, 0) {
            if (280..=287).contains(&id)
                && !self.player.creative
                && self.rule("treecapitator")
                && self.inventory.held().is_some_and(|s| {
                    matches!(
                        s.id,
                        TOOL_AXE_WOOD
                            | TOOL_AXE_STONE
                            | TOOL_AXE_GOLD
                            | TOOL_AXE_IRON
                            | TOOL_AXE_DIAMOND
                            | TOOL_AXE_STEEL
                    )
                })
            {
                let mut q = p.offset(Direction::Up);
                while self.world.block(q) == id {
                    let stack = ItemStack {
                        id: block_item(&self.registry, id),
                        meta: self.world.meta(q) as i16,
                        count: 1,
                    };
                    self.world.set_block(q, AIR, 0);
                    self.drop_stack(stack, effects::center(q), DVec3::Y * 0.12);
                    events.push(SimEvent::BlockBroken { pos: q, id });
                    q = q.offset(Direction::Up);
                }
            }
            self.item_stat(id, "mined", 1);
            self.particle(
                ParticleKind::BlockBreak {
                    block: id,
                    meta: data,
                },
                center,
            );
            events.push(SimEvent::BlockBroken { pos: p, id });
            if !self.player.creative {
                if let Some(stack) = crate::inventory::harvest_drop(
                    &self.registry,
                    id,
                    data,
                    self.inventory.held(),
                    &mut self.drop_rng,
                ) {
                    self.drop_mined_item(p, stack);
                }
                if id == 690 && data == 7 {
                    self.drop_stack(ItemStack::new(16424, 1), center, DVec3::Y * 0.12);
                }
                if matches!(id, TALLGRASS | TALLGRASS_FERN)
                    && self
                        .inventory
                        .held()
                        .is_some_and(|s| matches!(s.id, 16487 | 16528))
                {
                    self.damage_held(1);
                } else {
                    self.inventory.wear_tool(h, &self.registry);
                }
            }
        }
    }
    pub(super) fn use_held_item(&mut self) -> bool {
        if self.painting_picker_use() {
            return true;
        }
        if let Some(held) = self
            .inventory
            .held()
            .filter(|s| matches!(s.id, QUIVER | QUIVER_GOLD))
        {
            self.inventory.slots[self.inventory.active_slot_index()] =
                self.player.armor[1].replace(held);
            self.player.refresh_armor();
            return true;
        }
        if let Some(held) = self.inventory.held()
            && let Some(piece) = crate::inventory::armor_properties(held.id)
        {
            self.inventory.slots[self.inventory.active_slot_index()] =
                self.player.armor[piece.slot].replace(held);
            self.player.refresh_armor();
            return true;
        }
        self.eat()
    }
    fn eat(&mut self) -> bool {
        if self.player.creative
            || self.player.dead
            || self.player.health + self.player.remaining_healing() >= 20
        {
            return false;
        }
        let Some(stack) = self.inventory.held() else {
            return false;
        };
        let hp = crate::inventory::food_healing(stack.id);
        if hp == 0 {
            return false;
        }
        self.inventory.take_one();
        let instant = self.rule("doInstantHealing");
        self.player.eat_food(stack.id, instant);
        if stack.id == crate::ids::FOOD_STEW_MUSHROOM {
            let bowl = ItemStack::new(crate::ids::BOWL, 1);
            if self.inventory.held().is_none() {
                self.inventory.slots[self.inventory.active_slot_index()] = Some(bowl);
                return true;
            }
            if self.inventory.insert(bowl, &self.registry) > 0 {
                self.drop_stack(bowl, self.player.position, DVec3::ZERO);
            }
        }
        true
    }
    pub(super) fn use_block(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) {
        let p = hit.pos;
        let id = self.world.block(p);
        let meta = self.world.meta(p);
        let carrying = self.player.held_object.is_some();
        // PlayerController.useOrPlaceItemStackOnTile: Block.onInteracted runs
        // unless sneaking with an item (or while carrying a held object).
        let block_use = !self.player.crouched || !carrying && self.inventory.held().is_none();
        if self.player.crouched && self.inventory.held().is_none() && self.pickup_tile(p) {
            return;
        }
        if !carrying && (self.use_sign(p) || self.paint_block(p))
            || block_use && self.use_special_tile(p)
        {
            return;
        }
        // RED-22: BlockLogicOreRedstone.onInteracted lights the ore and
        // returns false, so the held item's use continues.
        if matches!(id, 390..=394 | 400..=404) && block_use {
            // Without a held block: swing, step sound (one world-random
            // pitch draw) and two fizzes.
            if !self.inventory.held().is_some_and(|s| s.id < 16384) {
                self.player.swing_arm();
                self.drop_rng.next_float();
                let step = if matches!(id, 394 | 404) {
                    "step.permafrost"
                } else {
                    "step.stone"
                };
                self.sounds
                    .extend([(p, step), (p, "random.fizz"), (p, "random.fizz")]);
            }
            self.light_redstone(p, self.ticks);
        }
        if id == 610 && !self.player.crouched {
            self.sleep_at(p);
            return;
        }
        if !carrying && (self.vehicle_item(p, hit.face) || self.farm_use(p, hit.face)) {
            return;
        }
        // RED-23: sneaking with an item skips the note block.
        if id == NOTE_BLOCK && block_use {
            let note = match self.world.container(p) {
                Some(Container::NoteBlock { note }) => note,
                _ => meta & 63,
            };
            let n = meta & !63 | ((note + if self.player.crouched { 24 } else { 1 }) % 25);
            self.world.set_block(p, id, n);
            self.world
                .set_container(p, Container::NoteBlock { note: n & 63 });
            self.play_note(p, n);
            return;
        }
        if !carrying
            && id == 580
            && self
                .inventory
                .held()
                .is_some_and(|s| matches!(s.id, 16387 | 16529))
        {
            self.ignite_tnt(p, false);
            self.damage_held(1);
            return;
        }
        if id == JUKEBOX
            && !(carrying && self.player.crouched)
            && let Some(Container::Jukebox(record)) = self.world.container(p)
        {
            if let Some(record) = record {
                self.drop_stack(
                    ItemStack::new(record, 1),
                    effects::center(p) + DVec3::Y,
                    DVec3::ZERO,
                );
                self.world.set_container(p, Container::Jukebox(None));
                self.sounds.push((p, "records.stop"));
                return;
            } else if !carrying
                && let Some(stack) = self
                    .inventory
                    .held()
                    .filter(|s| (18384..=18395).contains(&s.id))
            {
                self.world
                    .set_container(p, Container::Jukebox(Some(stack.id)));
                if !self.player.creative {
                    self.inventory.take_one();
                }
                self.sounds.push((
                    p,
                    [
                        "records.13",
                        "records.cat",
                        "records.blocks",
                        "records.chirp",
                        "records.far",
                        "records.mall",
                        "records.mellohi",
                        "records.stal",
                        "records.strad",
                        "records.ward",
                        "records.wait",
                        "records.dog",
                    ][usize::from(stack.id - 18384)],
                ));
                return;
            }
        }
        if !self.player.crouched {
            match id {
                CAKE | PUMPKIN_PIE if self.player.health < 20 => {
                    let (slices, hp) = if id == CAKE { (6, 3) } else { (4, 5) };
                    self.player.heal(hp);
                    if meta >= slices - 1 {
                        self.world.set_block(p, AIR, 0);
                    } else {
                        self.world.set_block(p, id, meta + 1);
                    }
                    return;
                }
                _ if self.open_tile_entity(p) => return,
                REPEATER_IDLE | REPEATER_ACTIVE => {
                    self.world
                        .set_block(p, id, meta & 3 | meta.wrapping_add(4) & 12);
                    return;
                }
                LEVER_COBBLE_STONE => {
                    self.world.set_block(p, id, meta ^ 16);
                    self.sounds.push((p, "random.click"));
                    return;
                }
                id if block_props::is_button(id) => {
                    if meta & 8 == 0 {
                        self.world.set_block(p, id, meta | 8);
                        self.button_releases.insert(
                            p,
                            self.ticks + if matches!(id, 471 | 472) { 10 } else { 20 },
                        );
                        self.sounds.push((p, "random.click"));
                    }
                    return;
                }
                90 | 91 | 570 | 572 | 573 => {
                    self.world.set_block(p, id, meta ^ 4);
                    self.sounds.push((
                        p,
                        if meta & 4 == 0 {
                            "random.door_open"
                        } else {
                            "random.door_close"
                        },
                    ));
                    return;
                }
                590 | 591 | 594..=597 => {
                    let lower = if id.is_multiple_of(2) {
                        p
                    } else {
                        p.offset(Direction::Down)
                    };
                    if self.world.block(lower) != id & !1 {
                        return;
                    }
                    let toggled = self.world.meta(lower) ^ 4;
                    self.world.set_block(lower, id & !1, toggled);
                    let upper = lower.offset(Direction::Up);
                    if self.world.block(upper) == id | 1 {
                        self.world.set_block(upper, id | 1, toggled);
                    }
                    self.sounds.push((
                        lower,
                        if self.drop_rng.next_boolean() {
                            "random.door_open"
                        } else {
                            "random.door_close"
                        },
                    ));
                    return;
                }
                _ => {}
            }
        }
        if carrying {
            let dest = p.offset(hit.face);
            if let Some(id) = self.place_held_object(dest, hit.face) {
                events.push(SimEvent::BlockPlaced { pos: dest, id });
            }
            return;
        }
        if self.place_painting(hit) || self.use_held_item() {
            return;
        }
        let Some(stack) = self.inventory.held() else {
            return;
        };
        if stack.id == AMMO_PEBBLE {
            if !self.place_pebbles(hit, events) {
                self.launch_held();
            }
            return;
        }
        if matches!(stack.id, 16387 | 16529) {
            let pos = p.offset(hit.face);
            if self.world.block(pos) == AIR && self.world.set_block(pos, FIRE, 0) {
                if !self.player.creative {
                    let limit = self
                        .registry
                        .items
                        .iter()
                        .find(|i| i.id == stack.id)
                        .map_or(64, |i| i.max_damage);
                    let i = self.inventory.active_slot_index();
                    let slot = &mut self.inventory.slots[i];
                    if let Some(s) = slot {
                        s.meta += 1;
                        if s.meta as u16 > limit {
                            *slot = None;
                        }
                    }
                }
                events.push(SimEvent::BlockPlaced {
                    pos,
                    id: self.world.block(pos),
                });
            }
            return;
        }
        self.place_held_block(hit, stack, events);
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
            && self.has_pebble_support(pos)
        {
            0
        } else {
            return false;
        };
        if !self.world.set_block(pos, OVERLAY_PEBBLES, meta) {
            return false;
        }
        if !self.player.creative {
            self.inventory.take_one();
        }
        events.push(SimEvent::BlockPlaced {
            pos,
            id: OVERLAY_PEBBLES,
        });
        true
    }

    pub(super) fn has_pebble_support(&self, pos: BlockPos) -> bool {
        let below = pos.offset(Direction::Down);
        let id = self.world.block(below);
        self.world.blocks.is_solid(id)
            && (!block_props::is_slab(id) || self.world.meta(below) & 3 != 0)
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
    pub(super) fn place_held_block(
        &mut self,
        hit: RaycastHit,
        stack: ItemStack,
        events: &mut Vec<SimEvent>,
    ) {
        let p = hit.pos;
        let meta = self.world.meta(p);
        if matches!(stack.id, 16451 | 16549) {
            self.place_sign(hit, stack, events);
            return;
        }
        let Some(mut id) = placed_block(&self.registry, stack.id) else {
            return;
        };
        if id == AIR || !self.world.blocks.palette.contains(&id) {
            return;
        }
        if (590..=599).contains(&id) {
            id &= !1;
        }
        let hit_y = self.player.eye().y + self.player.look().y * hit.distance - f64::from(p.y);
        let data = stack.meta as u8;
        if id == self.world.block(p)
            && block_props::is_slab(id)
            && meta & !3 == data
            && ((meta & 3 == 0 && hit_y >= 0.5 - 1. / 4096.)
                || (meta & 3 == 2 && hit_y <= 0.5 + 1. / 4096.))
        {
            if !physics::bounds_at(&self.world, p, id, data | 1).intersects(&self.player.bounds()) {
                self.world.set_block(p, id, data | 1);
                if !self.player.creative {
                    self.inventory.take_one();
                }
                events.push(SimEvent::BlockPlaced { pos: p, id });
            }
            return;
        }
        // IPlaceable shifts out of sugarcane, which lacks PLACE_OVERWRITES.
        let q = if self.world.block(p) != SUGARCANE
            && self.world.blocks.is_replaceable(self.world.block(p))
        {
            p
        } else {
            p.offset(hit.face)
        };
        if !self.world.contains(q)
            || !self.world.blocks.is_replaceable(self.world.block(q))
            || (id == SUGARCANE && !self.cane_can_stay(q))
        {
            return;
        }
        let yaw = self
            .placement_rotation
            .map_or(self.player.yaw, |lock| lock[0]);
        let rotation = ((yaw / 90.).round() as i32).rem_euclid(4) as u8;
        let upper = hit.face == Direction::Down
            || (Direction::HORIZONTAL.contains(&hit.face) && hit_y > 0.5);
        let place_face = self.placement_face(hit.face, rotation);
        let meta = match id {
            280..=287 => {
                data & !12
                    | match place_face {
                        Direction::East | Direction::West => 4,
                        Direction::North | Direction::South => 8,
                        _ => 0,
                    }
            }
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
            id if matches!(
                id,
                TORCH_COAL | REDSTONE_TORCH_ACTIVE | REDSTONE_TORCH_IDLE | LEVER_COBBLE_STONE
            ) || block_props::is_button(id) =>
            {
                if !self.world.blocks.is_solid(self.world.block(p)) {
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
            70 if hit.face.is_horizontal() && self.world.blocks.is_solid(self.world.block(p)) => {
                hit.face as u8
            }
            70 => return,
            512 => rotation & 1,
            550 => (hit.face as u8) << 1,
            REPEATER_IDLE | REPEATER_ACTIVE => (rotation + 2) & 3,
            290..=300 => data | 1,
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
        let collides = |p, id| {
            self.world.blocks.is_collidable(id)
                && physics::bounds_at(&self.world, p, id, meta).intersects(&self.player.bounds())
        };
        if matches!(id, CAKE | PUMPKIN_PIE)
            && !self
                .world
                .blocks
                .is_solid(self.world.block(q.offset(Direction::Down)))
        {
            return;
        }
        if collides(q, id) {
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
                || collides(up, id + 1)
            {
                return;
            }
            self.world.set_block(up, id + 1, meta);
        }
        if id == 610 {
            let h = q.offset(redstone::repeater_input(meta));
            if !self.world.blocks.is_replaceable(self.world.block(h))
                || ![q, h].into_iter().all(|b| {
                    self.world.contains(b)
                        && self
                            .world
                            .blocks
                            .is_solid(self.world.block(b.offset(Direction::Down)))
                })
            {
                return;
            }
            self.world.set_block(h, id, meta | 8);
        }
        if self.world.set_block(q, id, meta) {
            if (540..=542).contains(&id) {
                redstone::place_track(&mut self.world, q);
            }
            if (680..=683).contains(&id) {
                self.join_chest(q, id, meta);
            }
            if !self.player.creative {
                self.inventory.take_one();
            }
            events.push(SimEvent::BlockPlaced { pos: q, id });
        }
    }
}
