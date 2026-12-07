use super::*;
use crate::entities::{MobSpecies, WorldEntityKind};
use bta_core::nbt::NbtTag as Tag;
impl Sim {
    pub fn mounted_entity(&self) -> Option<u64> {
        self.mounted
    }
    pub fn dismount(&mut self) {
        self.mounted = None;
    }
    pub(super) fn actor_target(&self, hit: Option<RaycastHit>) -> Option<(u64, WorldEntityKind)> {
        self.entities.target_entity(
            self.player.eye(),
            self.player.look(),
            hit.map_or(self.player.reach(), |h| h.distance),
        )
    }
    pub(super) fn attack_actor(&mut self, id: u64, k: WorldEntityKind) {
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
        if self.player.velocity.y < 0. {
            damage += 1;
            self.particle(ParticleKind::Crit, self.player.eye() + self.player.look());
        }
        let push = self.player.look() * DVec3::new(0.4, 0., 0.4) + DVec3::Y * 0.4;
        if matches!(species, MobSpecies::Wolf | MobSpecies::ZombiePigman) {
            let pos = self.player.position;
            let nearby: Vec<_> = self
                .extended_entities()
                .filter(|e| e.pose.kind == k && e.pose.position.distance_squared(pos) < 32. * 32.)
                .map(|e| e.pose.id)
                .collect();
            for i in nearby {
                if let Some(data) = self.entities.data_mut(i) {
                    if species == MobSpecies::Wolf {
                        data.insert("Angry".into(), Tag::Byte(1));
                    } else {
                        data.insert(
                            "Anger".into(),
                            Tag::Short(400 + self.drop_rng.next_int_bounded(400) as i16),
                        );
                    }
                }
            }
        }
        if self.entities.hurt_actor(id, species, damage, push) {
            self.count_stat("minecraft:kills_mob", 1);
            if (species as u8) < 30 {
                self.award("kill_enemy");
            } else if species == MobSpecies::Cow {
                self.award("kill_cow");
            }
        }
    }
    pub(super) fn use_actor(&mut self, id: u64, k: WorldEntityKind) -> bool {
        let held = self.inventory.held();
        let Some(data) = self.entities.data_mut(id) else {
            return false;
        };
        match k {
            WorldEntityKind::Mob(MobSpecies::Cow) => {
                return self.fill_bucket(crate::bucket::BucketContent::Milk);
            }
            WorldEntityKind::Mob(MobSpecies::Pig) => {
                if data.get("Saddle") == Some(&Tag::Byte(1)) {
                    self.mounted = Some(id);
                } else if held.is_some_and(|s| s.id == 16457) {
                    data.insert("Saddle".into(), Tag::Byte(1));
                    if !self.player.creative {
                        self.inventory.take_one();
                    }
                } else {
                    return false;
                }
            }
            WorldEntityKind::Mob(MobSpecies::Sheep) => {
                if held.is_some_and(|s| matches!(s.id, 16487 | 16528))
                    && data.get("Sheared") != Some(&Tag::Byte(1))
                {
                    data.insert("Sheared".into(), Tag::Byte(1));
                    let meta = match data.get("Color") {
                        Some(Tag::Byte(n)) => i16::from(*n & 15),
                        _ => 0,
                    };
                    let count = (2 + self.drop_rng.next_int_bounded(3)) as u16;
                    self.drop_stack(
                        ItemStack {
                            id: 110,
                            meta,
                            count,
                        },
                        self.player.eye() + self.player.look(),
                        DVec3::Y * 0.1,
                    );
                } else if let Some(s) = held.filter(|s| s.id == DYE) {
                    data.insert("Color".into(), Tag::Byte(15 - (s.meta as i8 & 15)));
                    if !self.player.creative {
                        self.inventory.take_one();
                    }
                } else {
                    return false;
                }
            }
            WorldEntityKind::Mob(MobSpecies::Wolf) => {
                if held.is_some_and(|s| s.id == 16480) && data.get("Angry") != Some(&Tag::Byte(1)) {
                    if self.player.creative || self.drop_rng.next_int_bounded(3) == 0 {
                        data.insert("BtaRustTamed".into(), Tag::Byte(1));
                        data.insert("Sitting".into(), Tag::Byte(1));
                        data.insert("Health".into(), Tag::Short(20));
                        self.particle(ParticleKind::Heart, self.player.eye() + self.player.look());
                    }
                    if !self.player.creative {
                        self.inventory.take_one();
                    }
                } else if data.get("BtaRustTamed") == Some(&Tag::Byte(1)) {
                    let sit = data.get("Sitting") != Some(&Tag::Byte(1));
                    data.insert("Sitting".into(), Tag::Byte(i8::from(sit)));
                } else {
                    return false;
                }
            }
            WorldEntityKind::Minecart if data.get("Type") == Some(&Tag::Int(2)) => {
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
                    data.insert("PushX".into(), Tag::Double(self.player.look().x));
                    data.insert("PushZ".into(), Tag::Double(self.player.look().z));
                    if !self.player.creative {
                        self.inventory.take_one();
                    }
                }
            }
            WorldEntityKind::Minecart if data.get("Type") == Some(&Tag::Int(1)) => {
                self.cart_screen = Some(id);
                self.screen = Some(Screen::Inventory);
            }
            WorldEntityKind::Minecart | WorldEntityKind::Boat => self.mounted = Some(id),
            _ => return false,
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
    pub(super) fn launch_held(&mut self) -> bool {
        use WorldEntityKind::*;
        let Some(item) = self.inventory.held() else {
            return false;
        };
        let kind = match item.id {
            16460 => Snowball,
            16472 => Egg,
            16514 => Pebble,
            16389 => {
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
        let id = self
            .entities
            .spawn_extended(kind, from, (self.player.look() + scatter) * 1.5);
        self.entities
            .data_mut(id)
            .unwrap()
            .insert("BtaRustOwner".into(), Tag::Long(0));
        if !self.player.creative && matches!(kind, Snowball | Egg | Pebble) {
            self.inventory.take_one();
        }
        self.sounds.push((
            BlockPos {
                x: from.x.floor() as i32,
                y: from.y.floor() as i32,
                z: from.z.floor() as i32,
            },
            "random.bow",
        ));
        true
    }
    pub(super) fn damage_held(&mut self, damage: i16) {
        if self.player.creative {
            return;
        }
        let Some(Some(s)) = self
            .inventory
            .slots
            .get_mut(usize::from(self.inventory.selected))
        else {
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
