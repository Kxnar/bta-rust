use super::*;
use crate::entities::{MobSpecies, WorldEntityKind, local_owner, owned_wolf, tamed_wolf};
use bta_core::nbt::NbtTag as Tag;
impl Sim {
    /// Mob hurt and death sounds made during this simulation tick.
    pub fn entity_sounds(&self) -> &[crate::entities::EntitySound] {
        &self.entities.sounds
    }
    pub fn mounted_entity(&self) -> Option<u64> {
        self.mounted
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
        self.entities.target_entity(
            self.player.eye(),
            self.player.look(),
            hit.map_or(self.player.reach(), |h| h.distance),
            self.inventory.held().is_some_and(|s| s.id == 16519),
        )
    }
    pub(crate) fn attack_actor(&mut self, id: u64, k: WorldEntityKind) {
        if k == WorldEntityKind::Fireball {
            self.entities.deflect(id, self.player.look());
            self.award("hit_fireball");
            return;
        }
        let WorldEntityKind::Mob(species) = k else {
            return;
        };
        let mut damage = self
            .inventory
            .held()
            .and_then(|s| self.registry.item_props(s.id))
            .map_or(1, |p| p.attack_damage.max(1));
        // `attackTargetEntityWithCurrentItem`: falling adds a point of damage, with
        // no particles (BTA 8.0.1 has no crit particle).
        if self.player.velocity.y < 0. {
            damage += 1;
        }
        let push = self.player.look() * DVec3::new(0.4, 0., 0.4) + DVec3::Y * 0.4;
        if species == MobSpecies::Wolf {
            self.entities.anger_wolves(id);
        }
        if self.entities.hurt_actor(id, species, damage, push) {
            self.player.score = self.player.score.saturating_add(species.kill_score());
            self.count_stat("minecraft:kills_mob", 1);
            if matches!(
                species,
                MobSpecies::Zombie
                    | MobSpecies::ArmoredZombie
                    | MobSpecies::ZombiePigman
                    | MobSpecies::Creeper
                    | MobSpecies::Skeleton
                    | MobSpecies::Spider
                    | MobSpecies::Giant
                    | MobSpecies::Scorpion
            ) {
                self.award("kill_enemy");
            }
        } else {
            self.entities
                .alert_wolves(&self.world, self.player.position, id, species, true);
        }
    }
    /// `Player.useCurrentItemOnEntity`: `Entity.interact`, then the held item's
    /// `useOnEntity`.
    pub(crate) fn use_actor(&mut self, id: u64, k: WorldEntityKind) -> bool {
        let held = self.inventory.held();
        if k == WorldEntityKind::Minecart && self.player.crouched && self.transfer_cart_chest(id) {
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
                    // MobSheep.interact.
                    actor.data.insert("Sheared".into(), Tag::Byte(1));
                    let meta = match actor.data.get("Color") {
                        Some(&Tag::Byte(n)) => i16::from(n & 15),
                        _ => 0,
                    };
                    let count = 2 + actor.rng.next_int_bounded(3);
                    self.entities.shear_drops(
                        id,
                        ItemStack {
                            id: 110,
                            meta,
                            count: 1,
                        },
                        count,
                    );
                    self.damage_held(1);
                } else if let Some(s) = held.filter(|s| s.id == DYE) {
                    // ItemDye.useOnEntity: only a colour change uses the dye.
                    let color = 15 - (s.meta as i8 & 15);
                    if actor.data.get("Color") == Some(&Tag::Byte(color)) {
                        return false;
                    }
                    actor.data.insert("Color".into(), Tag::Byte(color));
                    if !self.player.creative {
                        self.inventory.take_one();
                    }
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
                if !self.player.creative {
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
                                _ => 0,
                            };
                            data.insert(
                                "Fuel".into(),
                                Tag::Int(n.saturating_add((f32::from(fuel) * 0.75).round() as i32)),
                            );
                            if !self.player.creative {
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
            WorldEntityKind::Boat => self.mounted = Some(id),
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
            if !self.player.creative {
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
                if !self.player.creative {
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
        let creative = self.player.creative;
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
            let tag = save_state::write_stack(ItemStack { count: 1, ..item }, None);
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
                let tag = save_state::write_stack(
                    ItemStack {
                        count: left,
                        ..stack
                    },
                    actor.data.get("HeldItem"),
                );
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
        if !self.player.creative {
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
            && self.launch_projectile(true)
    }
    pub(super) fn launch_held(&mut self) -> bool {
        self.launch_projectile(false)
    }
    fn launch_projectile(&mut self, bouncy: bool) -> bool {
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
                    inventory::consume(&mut self.inventory.slots[i], 1);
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
                let wear = item.meta.saturating_add(i16::from(!self.player.creative));
                self.inventory.slots[self.inventory.active_slot_index()] =
                    (wear <= 100).then_some(ItemStack {
                        id: HANDCANNON_UNLOADED,
                        meta: wear,
                        ..item
                    });
                self.player.velocity -= self.player.look() * 0.25;
                Cannonball
            }
            16389 => {
                let quiver = self.player.armor[1]
                    .iter_mut()
                    .chain(self.inventory.slots.iter_mut().flatten())
                    .find(|s| s.id == QUIVER_GOLD || (s.id == QUIVER && s.meta < 192));
                if let Some(q) = quiver {
                    let arrow = if q.id == QUIVER_GOLD {
                        PurpleArrow
                    } else {
                        if !self.player.creative {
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
                    if !self.player.creative {
                        inventory::consume(&mut self.inventory.slots[index], 1);
                        self.damage_held(1);
                    }
                    kind
                }
            }
            16474 => {
                if self.entities.reel_bobber(self.player.position) {
                    return true;
                }
                FishingBobber
            }
            _ => return false,
        };
        let yaw = f64::from(self.player.yaw).to_radians();
        let from = self.player.eye() - DVec3::new(yaw.cos() * 0.16, 0.1, yaw.sin() * 0.16);
        let scatter = DVec3::new(
            self.drop_rng.next_gaussian(),
            self.drop_rng.next_gaussian(),
            self.drop_rng.next_gaussian(),
        ) * 0.0075;
        let direction = self.player.look() + scatter;
        let (from, velocity) = if bouncy {
            (
                from + direction * 0.88,
                direction.normalize_or_zero() * 0.75,
            )
        } else {
            (
                from,
                direction * if kind == Cannonball { 0.88 } else { 1.5 },
            )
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
        if !self.player.creative && matches!(kind, Snowball | Egg | Pebble) {
            self.inventory.take_one();
        }
        self.sounds
            .push((BlockPos::from_coords(from.to_array()), "random.bow"));
        true
    }
    pub(super) fn damage_held(&mut self, damage: i16) {
        if self.player.creative {
            return;
        }
        let i = self.inventory.active_slot_index();
        let Some(Some(s)) = self.inventory.slots.get_mut(i) else {
            return;
        };
        let max = self
            .registry
            .item_props(s.id)
            .map(|v| v.max_damage)
            .or_else(|| {
                self.registry
                    .items
                    .iter()
                    .find(|i| i.id == s.id)
                    .map(|i| i32::from(i.max_damage))
            })
            .unwrap_or(0);
        if max > 0 {
            s.meta = s.meta.saturating_add(damage);
            if i32::from(s.meta) > max {
                self.inventory.take_one();
            }
        }
    }
}
