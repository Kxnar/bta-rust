use super::*;
use crate::entities::{MobSpecies, WorldEntityKind, local_owner, owned_wolf, tamed_wolf};
use bta_core::nbt::NbtTag as Tag;

impl Sim {
    /// Positional sounds made by an entity during this simulation tick.
    pub fn entity_sounds(&self) -> &[crate::entities::EntitySound] {
        &self.entities.sounds
    }
    pub fn mounted_entity(&self) -> Option<u64> {
        self.mounted
    }
    /// The player sits on a mob, a vehicle or a seat block.
    pub fn is_riding(&self) -> bool {
        self.mounted.is_some() || self.seated.is_some()
    }
    /// MODEL-10: the block and metadata `ItemRenderer.renderOverlays` fills the view
    /// with while the player's head is in a wall.
    pub fn view_obstruction(&self, camera: DVec3) -> Option<(u16, u8)> {
        let p = &self.player;
        let cell = |pos: BlockPos| (self.world.block(pos), self.world.meta(pos));
        let cube = |(id, meta): (u16, u8)| id != 0 && self.world.blocks.is_normal_cube(id, meta);
        // BlockLogic.suffocatesEntities, overridden by dirt paths, farmland, permaice
        // and conduits.
        let suffocates = |(id, meta)| matches!(id, 210 | 700 | 731 | 824) || cube((id, meta));
        let corners = |at: DVec3, spread: DVec3| {
            (0..8).map(move |i| {
                let sign = |bit: i32| f64::from((i >> bit & 1) * 2 - 1);
                let corner = at + spread * DVec3::new(sign(0), sign(1), sign(2));
                BlockPos::from_coords(corner.to_array())
            })
        };
        let side = f64::from(0.6_f32 * 0.45);
        // Flying is Java's noclip, whose `hasNoPhysics` skips the overlay.
        if p.sleeping || p.flying || p.gamemode == crate::Gamemode::Spectator {
            return None;
        }
        if !crate::player::head_in_wall(&self.world, p.eye(), 0.6) {
            return None;
        }
        let tile = BlockPos::from_coords(camera.to_array());
        let inside = cell(tile);
        if suffocates(inside) {
            return Some(inside);
        }
        // Java offsets the whole block coordinate, so only each lower neighbor counts.
        let corner = DVec3::new(f64::from(tile.x), f64::from(tile.y), f64::from(tile.z));
        corners(corner, DVec3::new(side, 0.18, side))
            .map(cell)
            .find(|&block| cube(block))
    }
    /// `Player.getNextArrow` (MODEL-14): the arrow a held bow shows and shoots.
    pub fn next_arrow(&self) -> Option<u16> {
        match self.player.armor[1] {
            Some(q) if q.id == QUIVER && q.meta < 192 => return Some(16390),
            Some(q) if q.id == QUIVER_GOLD => return Some(16517),
            _ => {}
        }
        let slots = &self.inventory.slots;
        [16568, 16507, 16390]
            .into_iter()
            .find(|&id| slots.iter().flatten().any(|s| s.id == id))
    }
    pub(crate) fn dismount(&mut self) {
        self.mounted = None;
        if let Some(pos) = self.seated.take() {
            self.world
                .set_container(pos, Container::Seat { occupied: false });
            self.player.position = effects::center(pos) + DVec3::Y * 0.5;
        }
    }
    pub(super) fn actor_target(&self, hit: Option<RaycastHit>) -> Option<(u64, WorldEntityKind)> {
        self.hovered_entity(hit, 1.).map(|(id, kind, _)| (id, kind))
    }

    /// Entity selected by the player and its unexpanded, interpolated bounds.
    pub fn hovered_entity(
        &self,
        hit: Option<RaycastHit>,
        partial: f32,
    ) -> Option<(u64, WorldEntityKind, Aabb)> {
        self.hovered_entity_from(self.player.eye(), self.player.look(), hit, partial)
    }

    pub fn hovered_entity_from(
        &self,
        eye: DVec3,
        look: DVec3,
        hit: Option<RaycastHit>,
        partial: f32,
    ) -> Option<(u64, WorldEntityKind, Aabb)> {
        let reach: f64 = match self.player.gamemode {
            crate::Gamemode::Spectator => 5000.,
            crate::Gamemode::Creative => 4.5,
            _ => 3.,
        };
        self.entities.target_entity(
            eye,
            look,
            hit.map_or(reach, |h| reach.min(h.distance)),
            self.inventory.held().map(|s| s.id),
            self.mounted,
            partial,
        )
    }
    pub(crate) fn attack_actor(&mut self, id: u64, k: WorldEntityKind) {
        // Player.attackTargetEntityWithCurrentItem counts even zero-damage attacks.
        self.count_encounter(k.key());
        let mut damage = self
            .inventory
            .held()
            .and_then(|s| self.registry.item_props(s.id))
            .map_or(1, |p| p.attack_damage);
        if damage <= 0 {
            return;
        }
        // A falling attack adds one point after checking the held item's attack damage.
        if self.player.velocity.y < 0. {
            damage += 1;
        }
        if matches!(k, WorldEntityKind::Boat | WorldEntityKind::Minecart) {
            let lifetime = self.rule_integer("itemDespawnDelay", 600);
            if let Some(exit) = self.entities.hurt_vehicle(
                &self.world,
                id,
                damage,
                entities::VehicleHit::Player {
                    creative: self.player.creative(),
                },
                lifetime,
                &mut self.drop_rng,
            ) && self.mounted == Some(id)
            {
                self.dismount();
                self.player.position = exit;
            }
            return;
        }
        if k == WorldEntityKind::Painting {
            self.entities.break_painting(id, !self.player.creative());
            return;
        }
        if k == WorldEntityKind::Fireball {
            if let Some((at, pitches)) = self.entities.deflect(id, self.player.look()) {
                for (key, pitch) in ["random.drr", "random.bow"].into_iter().zip(pitches) {
                    self.pending_world_sounds.push(SimEvent::WorldSound {
                        key,
                        at,
                        volume: 1.0,
                        pitch,
                    });
                }
            }
            return;
        }
        let WorldEntityKind::Mob(species) = k else {
            return;
        };
        // STAT-20: every Mob attack with positive damage adds to damage dealt.
        self.count_stat("minecraft:damage_dealt", i64::from(damage));
        let push = self.player.look() * DVec3::new(0.4, 0., 0.4) + DVec3::Y * 0.4;
        if species == MobSpecies::Wolf {
            self.entities.anger_wolves(id);
        }
        let outcome = self.entities.hurt_actor_result(id, species, damage, push);
        if outcome.is_some()
            && let Some((wear, _)) = self
                .inventory
                .held()
                .and_then(|item| inventory::attack_tool_wear(item.id))
        {
            // STAT-21: ItemTool.hitEntity returns true, which counts a use.
            self.item_used(self.inventory.held().map_or(0, |s| s.id));
            self.damage_held(wear);
        }
        if outcome == Some(true) {
            self.record_mob_kill(species);
        } else {
            self.entities
                .alert_wolves(&self.world, self.player.position, id, species, true);
        }
    }
    /// `Player.useCurrentItemOnEntity`: `Entity.interact`, then the held item's
    /// `useOnEntity`.
    pub(crate) fn use_actor(&mut self, id: u64, k: WorldEntityKind) -> bool {
        if matches!(k, WorldEntityKind::Mob(_)) && self.request_nbt(nbt_editor::Target::Mob(id)) {
            return true;
        }
        if k == WorldEntityKind::Painting {
            return self.use_painting(id);
        }
        let held = self.inventory.held();
        // Mob.interact returns false after naming, so subclass interactions still run.
        if matches!(k, WorldEntityKind::Mob(_))
            && let Some(label) = held.filter(|s| s.id == 16518)
        {
            let tags = label.data.get();
            if matches!(tags.get("overrideName"), Some(Tag::Byte(n)) if *n != 0)
                && let Some(fields) = self.entities.data_mut(id)
            {
                let name = match tags.get("name") {
                    Some(Tag::String(name)) => name.as_str(),
                    _ => "",
                };
                let units: Vec<_> = name.encode_utf16().take(32).collect();
                let color = match (tags.get("overrideColor"), tags.get("color")) {
                    (Some(Tag::Byte(n)), Some(Tag::Byte(color))) if *n != 0 => *color,
                    _ => 0,
                };
                fields.insert(
                    "Nickname".into(),
                    Tag::String(String::from_utf16_lossy(&units)),
                );
                fields.insert("ChatColor".into(), Tag::Byte(color));
            }
        }
        if k == WorldEntityKind::Minecart
            && self.player.crouched
            && !self.entities.cart_occupied(id)
            && self.transfer_cart_chest(id)
        {
            return true;
        }
        let owner = local_owner(&self.world);
        let shears = held.is_some_and(|s| matches!(s.id, 16487 | 16528));
        match k {
            WorldEntityKind::Mob(MobSpecies::Cow) => {
                return self.fill_bucket(crate::bucket::BucketContent::Milk);
            }
            WorldEntityKind::Mob(MobSpecies::Pig) => return self.use_pig(id, held),
            WorldEntityKind::Mob(MobSpecies::Sheep) => {
                let Some(actor) = self.entities.actor(id) else {
                    return false;
                };
                if shears && actor.data.get("Sheared") != Some(&Tag::Byte(1)) {
                    self.entities.shear_sheep(id);
                    self.damage_held(1);
                } else if let Some(s) = held.filter(|s| s.id == DYE) {
                    // ItemDye.useOnEntity: only a colour change uses the dye.
                    let color = 15 - (s.meta as i8 & 15);
                    if actor.data.get("Color") == Some(&Tag::Byte(color)) {
                        return false;
                    }
                    actor.data.insert("Color".into(), Tag::Byte(color));
                    if !self.player.creative() {
                        self.inventory.take_one();
                    }
                } else if let Some(brush) = held
                    && let Some(color) = brush.brush_color()
                {
                    let color = (15 - color) as i8;
                    let current = match actor.data.get("Color") {
                        Some(Tag::Byte(value)) => *value & 15,
                        _ => 0,
                    };
                    if current == color {
                        return false;
                    }
                    actor.data.insert("Color".into(), Tag::Byte(color));
                    self.consume_brush_paint(brush);
                } else {
                    return false;
                }
            }
            WorldEntityKind::Mob(MobSpecies::Chicken) => {
                // MobChicken.interact: shears take one or two feathers and hurt the chicken.
                let Some(actor) = self.entities.actor(id) else {
                    return false;
                };
                if !shears || actor.health().is_none_or(|h| h <= 0) || actor.hurt_ticks > 0 {
                    return false;
                }
                let count = 1 + actor.rng.next_int_bounded(2);
                self.entities
                    .shear_drops(id, ItemStack::new(16416, 1), count);
                self.damage_held(1);
                let push = self.player.look() * DVec3::new(0.4, 0., 0.4) + DVec3::Y * 0.4;
                self.entities.hurt_actor(id, MobSpecies::Chicken, 1, push);
            }
            WorldEntityKind::Mob(MobSpecies::Wolf) => return self.use_wolf(id, held, owner),
            WorldEntityKind::Mob(MobSpecies::Butterfly | MobSpecies::FireflyCluster)
                if held.is_some_and(|s| s.id == 16519) =>
            {
                // ItemJar.useOnEntity.
                let Some(item) = self.entities.capture_in_jar(id) else {
                    return false;
                };
                if !self.player.creative() {
                    self.inventory.take_one();
                }
                let left = self
                    .inventory
                    .insert(ItemStack::new(item, 1), &self.registry);
                if left > 0 {
                    let at = self.player.position + DVec3::Y * 1.8;
                    self.drop_stack(ItemStack::new(item, left), at, DVec3::ZERO);
                }
            }
            WorldEntityKind::Minecart => {
                let cart = self.entities.actor(id).map(|a| a.position);
                let Some(data) = self.entities.data_mut(id) else {
                    return false;
                };
                match data.get("Type") {
                    Some(Tag::Int(2)) => {
                        // EntityMinecart.interact: fuel, then push away from the player.
                        let fuel = held.map_or(0, |s| inventory::fuel_ticks(&self.registry, s.id));
                        if fuel > 0 {
                            let n = match data.get("Fuel") {
                                Some(Tag::Int(n)) => *n,
                                Some(Tag::Short(n)) => i32::from(*n),
                                _ => 0,
                            };
                            data.insert(
                                "Fuel".into(),
                                Tag::Int(n.saturating_add((f32::from(fuel) * 0.75).round() as i32)),
                            );
                            if !self.player.creative() {
                                self.inventory.take_one();
                            }
                        }
                        if let Some(cart) = cart {
                            data.insert(
                                "PushX".into(),
                                Tag::Double(cart.x - self.player.position.x),
                            );
                            data.insert(
                                "PushZ".into(),
                                Tag::Double(cart.z - self.player.position.z),
                            );
                        }
                    }
                    Some(Tag::Int(1)) => {
                        self.cart_screen = Some(id);
                        self.screen = Some(Screen::Inventory);
                    }
                    _ => self.mounted = Some(id),
                }
            }
            WorldEntityKind::Boat => {
                if let Some(flag) = held.filter(|s| s.id == 16526)
                    && let Some(data) = self.entities.data_mut(id)
                    && !data.contains_key("Flag")
                {
                    data.insert(
                        "Flag".into(),
                        Tag::Compound(crate::save_state::write_stack(flag)),
                    );
                    self.inventory.slots[self.inventory.active_slot_index()] = None;
                } else {
                    self.mounted = Some(id);
                }
            }
            _ => return false,
        }
        true
    }
    /// `MobPig.interact`, then the saddle's `useOnEntity`.
    fn use_pig(&mut self, id: u64, held: Option<ItemStack>) -> bool {
        let Some(mut actor) = self.entities.actor(id) else {
            return false;
        };
        if held.is_some_and(|s| matches!(s.id, 340 | 341)) && actor.health().is_some_and(|h| h < 10)
        {
            if !self.player.creative() {
                self.inventory.take_one();
            }
            actor.heal(4, 10);
            let volume = 0.2 + (actor.rng.next_float() - actor.rng.next_float()) * 0.1;
            let pitch = 0.8 + (actor.rng.next_float() - actor.rng.next_float()) * 0.1;
            let position = actor.position;
            self.entities.sounds.push(crate::entities::EntitySound {
                key: "random.bite",
                position,
                volume,
                pitch,
            });
            return true;
        }
        if self.mounted == Some(id) {
            return false;
        }
        if actor.data.get("Saddle") != Some(&Tag::Byte(1)) {
            if held.is_some_and(|s| s.id == 16457) {
                actor.data.insert("Saddle".into(), Tag::Byte(1));
                if !self.player.creative() {
                    self.inventory.take_one();
                }
                return true;
            }
            return false;
        }
        if self.player.crouched {
            actor.data.insert("Saddle".into(), Tag::Byte(0));
            let position = actor.position;
            let left = self
                .inventory
                .insert(ItemStack::new(16457, 1), &self.registry);
            if left > 0 {
                self.drop_stack(ItemStack::new(16457, left), position, DVec3::Y * 0.2);
            }
        } else {
            self.mounted = Some(id);
        }
        true
    }
    /// `MobWolf.interact`.
    fn use_wolf(&mut self, id: u64, held: Option<ItemStack>, owner: Option<u128>) -> bool {
        let creative = self.player.creative();
        let crouched = self.player.crouched;
        let Some(mut actor) = self.entities.actor(id) else {
            return false;
        };
        let position = actor.position;
        if !tamed_wolf(actor.data) {
            if !held.is_some_and(|s| s.id == 16480)
                || actor.data.get("Angry") == Some(&Tag::Byte(1))
            {
                return false;
            }
            if !creative {
                self.inventory.take_one();
            }
            let tamed = actor.rng.next_int_bounded(3) == 0 || creative;
            if tamed {
                if let Some(uuid) = owner {
                    actor
                        .data
                        .insert("OwnerUUID_msb".into(), Tag::Long((uuid >> 64) as i64));
                    actor
                        .data
                        .insert("OwnerUUID_lsb".into(), Tag::Long(uuid as i64));
                } else {
                    actor.data.insert("BtaRustTamed".into(), Tag::Byte(1));
                }
                actor.data.insert("Sitting".into(), Tag::Byte(1));
                actor.data.insert("Health".into(), Tag::Short(20));
            }
            // MobWolf.showHeartsOrSmokeFX: seven particles around the wolf.
            let kind = if tamed {
                ParticleKind::Heart
            } else {
                ParticleKind::Smoke
            };
            let (width, height) = (0.8f32, 0.8f32);
            let mut points = [DVec3::ZERO; 7];
            for p in &mut points {
                for _ in 0..3 {
                    actor.rng.next_gaussian();
                }
                *p = position
                    + DVec3::new(
                        f64::from(actor.rng.next_float() * width * 2. - width),
                        0.5 + f64::from(actor.rng.next_float() * height),
                        f64::from(actor.rng.next_float() * width * 2. - width),
                    );
            }
            for p in points {
                self.particle(kind, p);
            }
            return true;
        }
        let is_owner = owned_wolf(actor.data, owner);
        if let Some(item) = held.filter(|s| {
            matches!(
                s.id,
                FOOD_PORKCHOP_RAW | FOOD_PORKCHOP_COOKED | 16550 | 16551
            )
        }) && actor.health().is_some_and(|h| h < 20)
        {
            let heal = match item.id {
                16550 => 3,
                16551 => 12,
                _ => inventory::food_healing(item.id) as i16,
            };
            if !creative {
                self.inventory.take_one();
            }
            actor.heal(heal, 20);
            return true;
        }
        if let Some(item) = held.filter(|s| crate::entities::wolf_armor_material(s.id).is_some())
            && is_owner
        {
            // Equip body armor, dropping the old piece.
            let old = actor.data.remove("Armor");
            let tag = save_state::write_stack(ItemStack { count: 1, ..item });
            actor.data.insert("Armor".into(), Tag::Compound(tag));
            if !creative {
                self.inventory.take_one();
            }
            if let Some(stack) = old.as_ref().and_then(save_state::stack) {
                self.drop_stack(stack, position, DVec3::Y * 0.2);
            }
            return true;
        }
        if held.is_none() && crouched && is_owner && actor.data.contains_key("Armor") {
            let old = actor.data.remove("Armor");
            if let Some(stack) = old.as_ref().and_then(save_state::stack) {
                self.drop_stack(stack, position, DVec3::Y * 0.2);
            }
            return true;
        }
        if !is_owner {
            return false;
        }
        let sitting = actor.data.get("Sitting") == Some(&Tag::Byte(1));
        let carried = actor.data.get("HeldItem").and_then(save_state::stack);
        if sitting
            && !crouched
            && let Some(stack) = carried
        {
            // The owner takes the carried item; the wolf keeps sitting.
            let left = self.inventory.insert(stack, &self.registry);
            let Some(actor) = self.entities.actor(id) else {
                return true;
            };
            if left == 0 {
                actor.data.remove("HeldItem");
            } else {
                let tag = save_state::write_stack(ItemStack {
                    count: left,
                    ..stack
                });
                actor.data.insert("HeldItem".into(), Tag::Compound(tag));
            }
        } else {
            actor
                .data
                .insert("Sitting".into(), Tag::Byte(i8::from(!sitting)));
        }
        true
    }
    pub(super) fn vehicle_item(&mut self, p: BlockPos, face: Direction) -> bool {
        let Some(item) = self.inventory.held() else {
            return false;
        };
        let (kind, cart) = match item.id {
            16456 | 16470 | 16471 if matches!(self.world.block(p), 540..=542) => (
                WorldEntityKind::Minecart,
                match item.id {
                    16470 => 1,
                    16471 => 2,
                    _ => 0,
                },
            ),
            16461 => (WorldEntityKind::Boat, 0),
            _ => return false,
        };
        let q = if kind == WorldEntityKind::Boat {
            p.offset(face)
        } else {
            p
        };
        let id = self
            .entities
            .spawn_extended(kind, effects::center(q), DVec3::ZERO);
        if cart != 0 {
            self.entities
                .data_mut(id)
                .unwrap()
                .insert("Type".into(), Tag::Int(cart));
        }
        if !self.player.creative() {
            self.inventory.take_one();
        }
        true
    }
}

impl Sim {
    /// Fire the optional bouncing projectile using the same loaded cannon and wear rules.
    pub(crate) fn fire_bouncy_cannonball(&mut self) -> bool {
        !self.player.dead
            && self
                .inventory
                .held()
                .is_some_and(|s| s.id == HANDCANNON_LOADED)
            && self.launch_projectile(true, (self.player.eye(), false))
    }
    pub(super) fn launch_held(&mut self, launch: (DVec3, bool)) -> bool {
        self.launch_projectile(false, launch)
    }
    fn launch_projectile(&mut self, bouncy: bool, (eye, left): (DVec3, bool)) -> bool {
        use WorldEntityKind::*;
        let Some(item) = self.inventory.held() else {
            return false;
        };
        let kind = match item.id {
            16460 => Snowball,
            16472 => Egg,
            AMMO_PEBBLE => Pebble,
            HANDCANNON_UNLOADED => {
                if let Some(i) = self
                    .inventory
                    .slots
                    .iter()
                    .position(|s| s.is_some_and(|s| s.id == CHARGE_EXPLOSIVE))
                {
                    // ContainerInventory.consumeInventoryItem still requires a
                    // charge, then decrements only when hasBlockConsumption.
                    if self.player.gamemode.has_block_consumption() {
                        inventory::consume(&mut self.inventory.slots[i], 1);
                    }
                    self.inventory.slots[self.inventory.active_slot_index()] = Some(ItemStack {
                        id: HANDCANNON_LOADED,
                        ..item
                    });
                    self.sounds.push((
                        BlockPos::from_coords(self.player.position.to_array()),
                        "random.click",
                    ));
                }
                return true;
            }
            HANDCANNON_LOADED => {
                self.damage_held(1);
                self.inventory.slots[self.inventory.active_slot_index()] =
                    self.inventory.held().map(|remaining| ItemStack {
                        id: HANDCANNON_UNLOADED,
                        count: 1,
                        ..remaining
                    });
                Cannonball
            }
            16389 => {
                let creative = self.player.creative();
                let quiver = self.player.armor[1]
                    .as_mut()
                    .filter(|s| s.id == QUIVER_GOLD || (s.id == QUIVER && s.meta < 192));
                if let Some(q) = quiver {
                    let arrow = if q.id == QUIVER_GOLD {
                        PurpleArrow
                    } else {
                        if !creative {
                            q.meta += 1;
                        }
                        Arrow
                    };
                    self.damage_held(1);
                    arrow
                } else {
                    let Some((index, kind)) =
                        [(16568, FlamingArrow), (16507, GoldenArrow), (16390, Arrow)]
                            .into_iter()
                            .find_map(|(id, k)| {
                                self.inventory
                                    .slots
                                    .iter()
                                    .position(|s| s.is_some_and(|s| s.id == id))
                                    .map(|i| (i, k))
                            })
                    else {
                        return true;
                    };
                    if !self.player.creative() {
                        inventory::consume(&mut self.inventory.slots[index], 1);
                        self.damage_held(1);
                    }
                    kind
                }
            }
            FISHING_ROD => {
                self.player.swing_arm();
                if let Some((wear, caught)) = self.entities.reel_bobber(&mut self.player) {
                    if caught {
                        self.count_stat("minecraft:caught_fish", 1);
                    }
                    self.damage_held(wear);
                    return true;
                }
                FishingBobber
            }
            _ => return false,
        };
        use crate::math::trig;
        let yaw = self.player.yaw / 180. * std::f32::consts::PI;
        let pitch = self.player.pitch / 180. * std::f32::consts::PI;
        let side = if left { -0.16 } else { 0.16 };
        let from = eye
            - DVec3::new(
                f64::from(trig(yaw, true) * side),
                0.1,
                f64::from(trig(yaw, false) * side),
            );
        let scatter = DVec3::new(
            self.drop_rng.next_gaussian(),
            self.drop_rng.next_gaussian(),
            self.drop_rng.next_gaussian(),
        ) * 0.0075;
        let heading = DVec3::new(
            f64::from(-trig(yaw, false) * trig(pitch, true) * 0.4),
            f64::from(-trig(pitch, false) * 0.4),
            f64::from(trig(yaw, true) * trig(pitch, true) * 0.4),
        );
        let direction = heading / f64::from(heading.length() as f32) + scatter;
        let (from, velocity) = if bouncy {
            (
                from + direction * 0.88,
                direction.normalize_or_zero() * 0.75,
            )
        } else {
            (from, direction * 1.5)
        };
        let id = if bouncy {
            self.entities.spawn_bouncy_cannonball(from, velocity)
        } else {
            self.entities.spawn_extended(kind, from, velocity)
        };
        self.entities
            .data_mut(id)
            .unwrap()
            .insert("BtaRustOwner".into(), Tag::Long(0));
        if !self.player.creative() && matches!(kind, Snowball | Egg | Pebble) {
            self.inventory.take_one();
        }
        let rng = &mut self.projectile_sound_rng;
        let mix = match kind {
            FishingBobber | Snowball | Egg => Some((0.5, 0.4 / (rng.next_float() * 0.4 + 0.8))),
            Arrow | GoldenArrow | PurpleArrow | FlamingArrow => {
                Some((0.3, 1.0 / (rng.next_float() * 0.4 + 0.8)))
            }
            Cannonball => Some((0.3, 1.0 / (rng.next_float() * -0.2 - 0.4))),
            _ => None,
        };
        if let Some((volume, pitch)) = mix {
            self.entities.sounds.push(crate::entities::EntitySound {
                key: "random.bow",
                position: self.player.position,
                volume,
                pitch,
            });
        } else {
            self.sounds
                .push((BlockPos::from_coords(from.to_array()), "random.bow"));
        }
        true
    }
    pub(super) fn item_max_damage(&self, id: u16) -> i32 {
        self.registry
            .item_props(id)
            .map(|v| v.max_damage)
            .or_else(|| {
                self.registry
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i32::from(i.max_damage))
            })
            .or_else(|| (id == FISHING_ROD).then_some(196))
            .or_else(|| inventory::attack_tool_wear(id).map(|(_, durability)| durability))
            .unwrap_or(0)
    }

    pub(super) fn damage_held(&mut self, damage: i16) {
        if self.player.creative() {
            return;
        }
        let Some(held) = self.inventory.held() else {
            return;
        };
        let max = self.item_max_damage(held.id);
        if max > 0 {
            let i = self.inventory.active_slot_index();
            let Some(s) = &mut self.inventory.slots[i] else {
                return;
            };
            s.meta = s.meta.saturating_add(damage);
            if i32::from(s.meta) > max {
                s.meta = 0;
                // STAT-21: ItemStack.damageItem counts a broken tool.
                self.inventory.take_one();
                self.item_broken(held.id);
            }
        }
    }
}

#[cfg(test)]
mod targeting_tests {
    use super::*;

    fn at_eye() -> Sim {
        let mut world = World::new(12345, crate::WorldType::Empty);
        world.ensure_chunk(ChunkPos::default()).unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.player.position = DVec3::new(8.5, 10., 8.5);
        sim
    }

    #[test]
    fn player_entity_targeting_reach_and_interactions() {
        {
            let mut sim = at_eye();
            let kind = WorldEntityKind::Mob(MobSpecies::Cow);
            let cow = sim
                .entities
                .spawn_extended(kind, DVec3::new(8.5, 11., 24.), DVec3::ZERO);
            let wall = BlockPos { x: 8, y: 11, z: 15 };
            sim.world.set_block(wall, STONE, 0);
            sim.player.gamemode = crate::Gamemode::Spectator;
            assert_eq!(sim.actor_target(None), Some((cow, kind)));
            assert_eq!(sim.target().unwrap().pos, wall);
            assert_eq!(sim.actor_target(sim.target()), None);
        }
        {
            let mut sim = at_eye();
            crate::tests::load_rings(&mut sim.world);
            // MECH-04: include the registered StatList.fishCaughtStat in this fixture.
            let key = "minecraft:caught_fish";
            sim.progress = progression::Progress::read(&Tag::Compound(
                [(
                    "BtaRustStats".into(),
                    Tag::Compound([(key.into(), Tag::Long(0))].into()),
                )]
                .into(),
            ));
            sim.inventory.slots[0] = Some(ItemStack::new(FISHING_ROD, 1));
            assert!(sim.launch_held((sim.player.eye(), false)));
            let hook = sim
                .extended_entities()
                .find(|e| e.pose.kind == WorldEntityKind::FishingBobber)
                .unwrap()
                .pose
                .id;
            sim.entities
                .data_mut(hook)
                .unwrap()
                .insert("Catchable".into(), Tag::Short(5));
            assert!(sim.launch_held((sim.player.eye(), false)));
            assert_eq!(sim.inventory.held().unwrap().meta, 1);
            assert_eq!(sim.stats()[key], 1);
            assert!(sim.launch_held((sim.player.eye(), false)));
            sim.inventory.select(1);
            sim.step(Default::default()).unwrap();
            assert!(
                sim.extended_entities()
                    .all(|e| e.pose.kind != WorldEntityKind::FishingBobber)
            );
        }
        {
            let mut sim = at_eye();
            sim.player.grounded = true;
            sim.placement_rotation = Some([0., 60.]);
            sim.inventory.slots[0] = Some(ItemStack::new(STONE, 2));
            assert!(sim.easy_bridge_target().is_some());
            sim.entities.spawn_extended(
                WorldEntityKind::Mob(MobSpecies::Cow),
                DVec3::new(8.5, 11., 10.),
                DVec3::ZERO,
            );
            assert!(sim.actor_target(None).is_some());
            assert_eq!(sim.easy_bridge_target(), None);
        }
        {
            let mut sim = at_eye();
            let kind = WorldEntityKind::Mob(MobSpecies::Cow);
            let cow = sim
                .entities
                .spawn_extended(kind, DVec3::new(7.97, 11., 12.2), DVec3::ZERO);
            assert_eq!(sim.actor_target(None), None);
            sim.player.gamemode = crate::player::Gamemode::Creative;
            assert_eq!(sim.actor_target(None), Some((cow, kind)));
            sim.world
                .set_block(BlockPos { x: 8, y: 11, z: 11 }, STONE, 0);
            assert_eq!(sim.actor_target(sim.target()), None);
        }
        {
            let mut sim = at_eye();
            let kind = WorldEntityKind::Mob(MobSpecies::Butterfly);
            let butterfly =
                sim.entities
                    .spawn_extended(kind, DVec3::new(8.5, 11.4, 10.), DVec3::ZERO);
            assert_eq!(sim.actor_target(None), None);
            sim.inventory.slots[0] = Some(ItemStack::new(16519, 1));
            assert_eq!(sim.actor_target(None), Some((butterfly, kind)));

            let mut sim = at_eye();
            let kind = WorldEntityKind::Mob(MobSpecies::Pig);
            let pig = sim
                .entities
                .spawn_extended(kind, DVec3::new(8.5, 11., 10.), DVec3::ZERO);
            sim.mounted = Some(pig);
            for health in [10, 1] {
                sim.entities
                    .data_mut(pig)
                    .unwrap()
                    .insert("Health".into(), Tag::Short(health));
                for held in [None, Some(MUSHROOM_BROWN), Some(MUSHROOM_RED), Some(16400)] {
                    sim.inventory.slots[0] = held.map(|id| ItemStack::new(id, 1));
                    let feeds = health < 10 && matches!(held, Some(MUSHROOM_BROWN | MUSHROOM_RED));
                    assert_eq!(sim.actor_target(None), feeds.then_some((pig, kind)));
                }
            }

            let mut sim = at_eye();
            let kind = WorldEntityKind::Boat;
            let boat = sim
                .entities
                .spawn_extended(kind, DVec3::new(8.5, 11.5, 9.5), DVec3::ZERO);
            // VEH-02: preserve the entire held stack on first use, then mount.
            let flag = ItemStack::with_meta(16526, 2, 7);
            sim.inventory.slots[0] = Some(flag);
            assert!(sim.use_actor(boat, kind));
            assert!(sim.mounted.is_none() && sim.inventory.held().is_none());
            let data = sim.entities.data_mut(boat).unwrap();
            assert_eq!(crate::save_state::stack(&data["Flag"]), Some(flag));
            sim.inventory.slots[0] = Some(flag);
            assert!(sim.use_actor(boat, kind));
            assert_eq!(sim.mounted, Some(boat));
            assert_eq!(sim.inventory.held(), Some(flag));
            assert_eq!(sim.actor_target(None), Some((boat, kind)));
        }
        {
            let mut sim = at_eye();
            let kind = WorldEntityKind::Mob(MobSpecies::Sheep);
            let sheep = sim.entities.spawn_extended(kind, DVec3::ZERO, DVec3::ZERO);
            for creative in [false, true] {
                sim.player.set_creative(creative);
                for color in -1_i16..16 {
                    for old in [0, 15 - color.max(0)] {
                        for wear in [0, 63, 64] {
                            for sheared in [false, true] {
                                let data = sim.entities.data_mut(sheep).unwrap();
                                data.insert("Color".into(), Tag::Byte(old as i8));
                                data.insert("Sheared".into(), Tag::Byte(i8::from(sheared)));
                                let mut brush = ItemStack::new(PAINTBRUSH, 1);
                                brush.meta = wear;
                                brush.set_brush_color(u8::try_from(color).ok());
                                sim.inventory.slots[0] = Some(brush);
                                let handled = sim.use_actor(sheep, kind);
                                let brush = sim.inventory.held().unwrap();
                                let data = sim.entities.data_mut(sheep).unwrap();
                                let next = data["Color"].clone();
                                let Tag::Byte(next) = next else {
                                    unreachable!()
                                };
                                let next_wear = brush.meta & 127;
                                let next_color = brush.brush_color().map_or(-1, i16::from);
                                println!(
                                    "brush-case {creative} {color} {old} {wear} {sheared} {handled} {next} {next_wear} {next_color}"
                                );
                                assert_eq!(data["Sheared"], Tag::Byte(i8::from(sheared)));
                                assert_eq!(handled, color >= 0 && old != 15 - color);
                                assert_eq!(i16::from(next), if handled { 15 - color } else { old });
                                assert_eq!(
                                    next_wear,
                                    wear + i16::from(handled && !creative && wear < 64)
                                );
                                assert_eq!(
                                    next_color,
                                    if handled && wear == 64 { -1 } else { color }
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn projectile_release_reflection_and_swat_audio() {
        // PROJ-08/09/10/16: initial velocity precedes drag, and the shooter
        // moves independently of the release position.
        for left in [false, true] {
            let mut sim = at_eye();
            sim.inventory.slots[0] = Some(ItemStack::new(HANDCANNON_LOADED, 1));
            sim.player.velocity = DVec3::X * 0.2;
            let eye = sim.player.eye();
            assert!(sim.launch_held((eye, left)));
            assert_eq!(sim.player.velocity, DVec3::X * 0.2);
            let shot = sim.extended_entities().next().unwrap();
            assert!((shot.velocity.length() - 1.5).abs() < 0.1);
            assert_eq!(
                shot.pose.position,
                eye + DVec3::new(
                    if left {
                        0.16f32 as f64
                    } else {
                        -0.16f32 as f64
                    },
                    -0.1,
                    0.
                )
            );

            let mut sim = at_eye();
            crate::tests::load_rings(&mut sim.world);
            sim.inventory.slots[0] = Some(ItemStack::new(16472, 1));
            sim.player.velocity = DVec3::X * 0.2;
            sim.step(InputFrame {
                use_pressed: true,
                left_handed: left,
                ..Default::default()
            })
            .unwrap();
            let egg = sim
                .extended_entities()
                .find(|e| e.pose.kind == WorldEntityKind::Egg)
                .unwrap();
            let origin = egg.pose.position.x - egg.velocity.x / f64::from(0.99f32);
            assert!((origin - shot.pose.position.x).abs() < 1e-9);
        }
        {
            let feet = DVec3::new(6.375, 10.25, 7.625);
            let cases = [
                (16389, None, None),
                (16389, Some(16390), None),
                (16389, Some(16507), None),
                (16389, Some(16568), None),
                (16389, None, Some((QUIVER, 0))),
                (16389, None, Some((QUIVER_GOLD, 0))),
                (16389, None, Some((QUIVER, 192))),
                (16472, None, None),
                (HANDCANNON_LOADED, None, None),
            ];
            for seed in [1, 887, 34419] {
                for creative in [false, true] {
                    for (i, (item, ammo, quiver)) in cases.into_iter().enumerate() {
                        let mut sim = at_eye();
                        sim.player.position = feet;
                        sim.player.set_creative(creative);
                        sim.projectile_sound_rng = bta_core::rng::JavaRandom::new(seed);
                        sim.inventory.slots[0] = Some(ItemStack::new(item, 1));
                        sim.inventory.slots[1] = ammo.map(|id| ItemStack::new(id, 3));
                        sim.player.armor[1] = quiver.map(|(id, meta)| ItemStack {
                            meta,
                            ..ItemStack::new(id, 1)
                        });
                        let events = sim
                            .step(InputFrame {
                                use_pressed: true,
                                ..Default::default()
                            })
                            .unwrap();
                        assert!(sim.sounds.is_empty());
                        assert!(!events.iter().any(|event| matches!(
                            event,
                            SimEvent::WorldSound {
                                key: "random.bow",
                                ..
                            }
                        )));
                        let sounds: Vec<_> = sim
                            .entity_sounds()
                            .iter()
                            .filter(|sound| sound.key == "random.bow")
                            .collect();
                        let label = format!("launch.{seed}.{creative}.{i}");
                        if matches!(i, 0 | 6) {
                            assert!(sounds.is_empty());
                            println!("cue {label} silent");
                        } else {
                            let [sound] = sounds.as_slice() else {
                                panic!("expected one release cue, got {sounds:?}");
                            };
                            assert_eq!(sound.key, "random.bow");
                            assert_eq!(sound.volume, if i == 7 { 0.5 } else { 0.3 });
                            assert_eq!(sound.pitch.is_sign_negative(), i == 8);
                            assert_eq!(sound.position, sim.player.position);
                            let DVec3 { x, y, z } = sound.position;
                            println!(
                                "cue {label} entity {} {} {} {x:.6} {y:.6} {z:.6}",
                                sound.key,
                                sound.volume.to_bits(),
                                sound.pitch.to_bits(),
                            );
                        }
                    }
                }
            }
        }
        {
            let kind = WorldEntityKind::Fireball;
            for seed in [1, 2, 3] {
                for ahead in [false, true] {
                    for hit in [false, true] {
                        let mut sim = at_eye();
                        let at = DVec3::new(6.375, 10.25, if ahead { 8.875 } else { 6.375 });
                        for _ in 1..seed {
                            sim.entities.spawn_extended(kind, DVec3::ZERO, DVec3::ZERO);
                        }
                        let id = sim.entities.spawn_extended(kind, at, DVec3::Z);
                        assert_eq!(id, seed);
                        for attack in 0..2 {
                            if hit {
                                sim.attack_actor(id, kind);
                            }
                            let label = format!("reflect.{seed}.{ahead}.{hit}.{attack}");
                            assert!(sim.entity_sounds().is_empty());
                            let events = std::mem::take(&mut sim.pending_world_sounds);
                            assert_eq!(events.len(), if hit { 2 } else { 0 });
                            if events.is_empty() {
                                println!("cue {label} silent");
                            }
                            for event in events {
                                let SimEvent::WorldSound {
                                    key,
                                    at: DVec3 { x, y, z },
                                    volume,
                                    pitch,
                                } = event
                                else {
                                    panic!("unexpected reflection event: {event:?}");
                                };
                                println!(
                                    "cue {label} world {key} {} {} {x:.6} {y:.6} {z:.6}",
                                    volume.to_bits(),
                                    pitch.to_bits(),
                                );
                            }
                        }
                    }
                }
            }
        }
        {
            for ahead in [false, true] {
                let mut sim = at_eye();
                let at = sim.player.eye() + DVec3::Z * if ahead { 1.25 } else { -2.0 };
                sim.entities
                    .spawn_extended(WorldEntityKind::Fireball, at, DVec3::ZERO);
                let events = sim
                    .step(InputFrame {
                        attack_held: true,
                        ..Default::default()
                    })
                    .unwrap();
                let keys: Vec<_> = events
                    .into_iter()
                    .filter_map(|event| match event {
                        SimEvent::WorldSound {
                            key,
                            at: origin,
                            volume: 1.0,
                            pitch,
                        } => {
                            assert_eq!(origin, at);
                            assert!((1.3..=1.7).contains(&pitch));
                            Some(key)
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    keys.as_slice(),
                    if ahead {
                        &["random.drr", "random.bow"][..]
                    } else {
                        &[]
                    }
                );
            }
        }
    }

    #[test]
    fn melee_wear_crit_and_creative_vehicle_break() {
        {
            let mut sim = at_eye();
            let kind = WorldEntityKind::Mob(MobSpecies::Cow);
            let cow = sim
                .entities
                .spawn_extended(kind, DVec3::new(8.5, 11., 10.), DVec3::ZERO);
            let sword = 16396;
            let mut sword_props = bta_core::registry::ItemProperties::default();
            sword_props.attack_damage = 4;
            sword_props.max_damage = 64;
            Arc::make_mut(&mut sim.registry)
                .item_properties
                .insert(sword, sword_props);
            let zero_damage = 16666;
            Arc::make_mut(&mut sim.registry)
                .item_properties
                .insert(zero_damage, Default::default());
            sim.player.velocity.y = -0.08;
            sim.inventory.slots[0] = Some(ItemStack::new(zero_damage, 1));
            sim.attack_actor(cow, kind);
            assert_eq!(
                sim.entities.data_mut(cow).unwrap().get("Health"),
                Some(&Tag::Short(10))
            );

            sim.inventory.slots[0] = Some(ItemStack::new(sword, 1));
            sim.attack_actor(cow, kind);
            assert_eq!(sim.inventory.held().unwrap().meta, 1);
            assert_eq!(
                sim.entities.data_mut(cow).unwrap().get("Health"),
                Some(&Tag::Short(5))
            );
            sim.attack_actor(cow, kind);
            assert_eq!(sim.inventory.held().unwrap().meta, 1);
        }
        {
            for kind in [WorldEntityKind::Boat, WorldEntityKind::Minecart] {
                let mut sim = at_eye();
                sim.player.gamemode = crate::player::Gamemode::Creative;
                let id = sim
                    .entities
                    .spawn_extended(kind, DVec3::new(8.5, 11.6, 10.), DVec3::ZERO);
                let target = sim.actor_target(sim.target());
                assert_eq!(target, Some((id, kind)));
                sim.step(InputFrame {
                    attack_held: true,
                    ..Default::default()
                })
                .unwrap();
                assert!(sim.entities.entity_position(id).is_none());
            }
        }
    }

    #[test]
    fn hand_cannon_reload_respects_block_consumption() {
        use crate::entities::WorldEntityKind;
        let use_item = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        for gamemode in [
            crate::Gamemode::Survival,
            crate::Gamemode::Creative,
            crate::Gamemode::Hardcore,
            crate::Gamemode::Adventure,
        ] {
            let mut sim = at_eye();
            sim.player.gamemode = gamemode;
            sim.inventory.slots[0] = Some(ItemStack::new(HANDCANNON_UNLOADED, 1));
            sim.inventory.slots[1] = Some(ItemStack::new(CHARGE_EXPLOSIVE, 4));
            sim.step(use_item.clone()).unwrap();
            assert_eq!(
                sim.inventory.held().map(|s| s.id),
                Some(HANDCANNON_LOADED),
                "{gamemode:?} loads when a charge is present"
            );
            let remaining = if gamemode.has_block_consumption() {
                3
            } else {
                4
            };
            assert_eq!(
                sim.inventory.slots[1].map(|s| s.count),
                Some(remaining),
                "{gamemode:?} charge count"
            );
            sim.step(use_item.clone()).unwrap();
            assert_eq!(
                sim.inventory.held().map(|s| s.id),
                Some(HANDCANNON_UNLOADED),
                "{gamemode:?} firing returns the unloaded cannon"
            );
            assert!(
                sim.extended_entities()
                    .any(|e| e.pose.kind == WorldEntityKind::Cannonball)
            );
            sim.step(use_item.clone()).unwrap();
            assert_eq!(sim.inventory.held().map(|s| s.id), Some(HANDCANNON_LOADED));
            let remaining = if gamemode.has_block_consumption() {
                2
            } else {
                4
            };
            assert_eq!(sim.inventory.slots[1].map(|s| s.count), Some(remaining));
        }
        {
            let mut sim = at_eye();
            sim.player.set_creative(true);
            sim.inventory.slots[0] = Some(ItemStack::new(HANDCANNON_UNLOADED, 1));
            sim.step(use_item).unwrap();
            assert_eq!(
                sim.inventory.held().map(|s| s.id),
                Some(HANDCANNON_UNLOADED),
                "creative still needs a charge in the inventory"
            );
        }
    }
}
