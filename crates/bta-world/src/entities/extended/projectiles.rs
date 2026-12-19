//! Arrow, snowball, egg, fireball, pebble, and cannonball projectile physics.

use super::*;

impl Entities {
    pub fn spawn_bouncy_cannonball(&mut self, pos: DVec3, velocity: DVec3) -> u64 {
        let id = self.spawn_extended(WorldEntityKind::Cannonball, pos, velocity);
        self.data_mut(id)
            .unwrap()
            .insert("BtaRustBounceFuse".into(), Tag::Byte(50));
        id
    }
}
impl Entity<WorldEntityKind> {
    pub(in crate::entities) fn snowball_damage(&self) -> i32 {
        i32::from(self.original.get("BtaRustGravel") == Some(&Tag::Byte(1)))
    }

    pub(super) fn recover_arrow(
        &mut self,
        reach: Aabb,
        inv: &mut crate::Inventory,
        reg: &RegistryBundle,
        effects: &mut TickEffects,
    ) -> bool {
        let ammo = match self.state.kind {
            WorldEntityKind::Arrow => 16390,
            WorldEntityKind::GoldenArrow => 16507,
            _ => return false,
        };
        if self.original.get("inGround") != Some(&Tag::Byte(1))
            || self.original.get("player") != Some(&Tag::Byte(1))
            || matches!(self.original.get("shake"),Some(Tag::Byte(n)) if *n!=0)
            || !reach.intersects(&self.ext_bounds())
        {
            return false;
        }
        let stack = crate::ItemStack::new(ammo, 1);
        if inv.insert(stack, reg) != 0 {
            return false;
        }
        effects.pickups.push(stack);
        effects.sounds.push(EntitySound {
            key: "item.pickup",
            position: self.state.position,
            volume: 1.,
            pitch: ((self.rng.next_float() - self.rng.next_float()) * 0.7 + 1.) * 4.,
        });
        true
    }

    fn arrow_impact_sound(&mut self, position: DVec3) -> EntitySound {
        EntitySound {
            key: "random.drr",
            position,
            volume: 1.0,
            pitch: 1.2 / (self.rng.next_float() * 0.2 + 0.9),
        }
    }

    pub(in crate::entities) fn init_arrow_rotation(&mut self) {
        let v = self.velocity;
        self.state.yaw = v.x.atan2(v.z).to_degrees() as f32;
        self.state.head_pitch = v.y.atan2(v.x.hypot(v.z)).to_degrees() as f32;
    }

    fn update_arrow_rotation(&mut self) {
        let yaw = self.state.yaw;
        let pitch = self.state.head_pitch;
        self.init_arrow_rotation();
        let wrap = |d: f32| (d + 180.).rem_euclid(360.) - 180.;
        self.state.yaw = yaw + wrap(self.state.yaw - yaw) * 0.2;
        self.state.head_pitch = pitch + wrap(self.state.head_pitch - pitch) * 0.2;
    }
}

pub(super) fn tick_projectile(
    e: &mut Entity<WorldEntityKind>,
    world: &World,
    player: &mut crate::Player,
    targets: &[(u64, MobSpecies, Aabb)],
    effects: &mut TickEffects,
) -> bool {
    use WorldEntityKind::*;
    let kind = e.state.kind;
    let p = e.state.position;
    if kind == Fireball {
        use crate::sim::{ParticleEvent, ParticleKind};
        // ProjectileFireball.tick emits twice before Projectile.tick. Its
        // afterTick callback still runs when onHit has removed the entity.
        let velocity = e.velocity * 0.05 - DVec3::Y * 0.1;
        for position in [p, p + e.velocity * 0.5] {
            effects.particles.push(ParticleEvent {
                position,
                kind: ParticleKind::VentFlame { velocity },
            });
        }
        effects.particles.push(ParticleEvent {
            position: p + e.velocity,
            kind: ParticleKind::LargeSmoke,
        });
    }
    let arrow = matches!(kind, Arrow | FlamingArrow | GoldenArrow | PurpleArrow);
    if arrow {
        if let Some(Tag::Byte(shake)) = e.original.get_mut("shake") {
            *shake = shake.saturating_sub(1).max(0);
        }
        if e.original.get("inGround") == Some(&Tag::Byte(1)) {
            let coord = |old: &str, new: &str| match (e.original.get(old), e.original.get(new)) {
                (Some(Tag::Short(v)), _) => Some(i32::from(*v)),
                (_, Some(Tag::Int(v))) => Some(*v),
                _ => None,
            };
            if let (Some(x), Some(y), Some(z)) = (
                coord("xTile", "tilePosX"),
                coord("yTile", "tilePosY"),
                coord("zTile", "tilePosZ"),
            ) {
                let tile = BlockPos { x, y, z };
                let unchanged = matches!(e.original.get("inTile"),Some(Tag::Short(v)) if *v as u16 & 0x3fff == world.block(tile))
                    && matches!(e.original.get("inData"),Some(Tag::Byte(v)) if *v as u8 == world.meta(tile));
                if !unchanged {
                    e.original.insert("inGround".into(), Tag::Byte(0));
                    for axis in 0..3 {
                        e.velocity[axis] *= f64::from(e.rng.next_float()) * 0.2;
                    }
                    e.age = 0;
                    return true;
                }
                e.age = e.age.saturating_add(1);
                return e.age < 1200;
            }
        }
    }
    // Entity.baseTick checks the inset body before tracing this tick's path.
    let (wet, current) = crate::player::liquid::water_contact(world, e.ext_bounds(), true);
    e.velocity += current;
    if wet {
        e.fall_distance = 0.;
        e.fire = 0;
    }
    // Entity.baseTick checks lava after water. A lit arrow keeps its original
    // impact damage and only calls fireHurt after a successful combat hit.
    if arrow {
        if swimming::in_lava(world, e.ext_bounds()) {
            e.fire = 600;
        } else if e.fire > 0 {
            e.fire -= 1;
        }
    }
    if kind == FlamingArrow {
        use crate::sim::{ParticleEvent, ParticleKind};
        let velocity = e.velocity * 0.05 - DVec3::Y * 0.1;
        for kind in [
            ParticleKind::VentFlame { velocity },
            ParticleKind::DirectionalSmoke { velocity },
        ] {
            for _ in 0..2 {
                effects.particles.push(ParticleEvent { position: p, kind });
            }
        }
    }
    if kind == GoldenArrow {
        let velocity = e.velocity * 0.05 - DVec3::Y * 0.1;
        for position in [p, p + e.velocity * 0.5] {
            effects.particles.push(crate::sim::ParticleEvent {
                position,
                kind: crate::sim::ParticleKind::ArrowTrail { velocity },
            });
        }
    }
    let burning_arrow = arrow && e.fire > 0;
    let owner_mob = |owner: Option<u64>| {
        let id = owner?;
        let (_, species, b) = targets.iter().find(|(i, _, _)| *i == id)?;
        let feet = DVec3::new(
            (b.min_x + b.max_x) * 0.5,
            b.min_y,
            (b.min_z + b.max_z) * 0.5,
        );
        Some(Assailant::mob(*species, feet))
    };
    let bouncy = kind == Cannonball && e.original.contains_key("BtaRustBounceFuse");
    if bouncy && let Some(Tag::Byte(fuse)) = e.original.get_mut("BtaRustBounceFuse") {
        if *fuse <= 0 {
            let owner = match e.original.get("BtaRustOwner") {
                Some(Tag::Long(id)) => Some(*id as u64),
                _ => None,
            };
            let blast = crate::entities::Blast {
                source: crate::entities::BlastSource::of_owner(owner, owner_mob(owner)),
                flaming: false,
            };
            effects.blasts.push((p + DVec3::Y * 0.25, 1.5, blast));
            return false;
        }
        *fuse -= 1;
    }
    let speed = e.velocity.length();
    let mut block = if arrow {
        physics::raycast_colliders(world, p, e.velocity, speed)
    } else {
        physics::raycast_block(world, p, e.velocity, speed)
    };
    let reach = block.as_ref().map_or(speed, |h| h.distance);
    let dir = e.velocity.normalize_or_zero();
    let owner = match e.original.get("BtaRustOwner") {
        Some(Tag::Long(id)) => Some(*id as u64),
        _ => None,
    };
    e.age = e.age.saturating_add(1);
    let clip = |mut bounds: Aabb| {
        let margin = f64::from(0.3f32);
        bounds.min_x -= margin;
        bounds.min_y -= margin;
        bounds.min_z -= margin;
        bounds.max_x += margin;
        bounds.max_y += margin;
        bounds.max_z += margin;
        physics::ray_box(p, dir, bounds, reach).map(|hit| hit.0)
    };
    let grace = kind == Fireball && e.age <= 5;
    if grace {
        block = None;
    }
    let actor = targets
        .iter()
        .filter(|(id, _, _)| !grace && (Some(*id) != owner || e.age >= 5))
        .filter_map(|(id, k, b)| Some((clip(*b)?, *id, *k)))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let player_hit = (!grace
        && player.gamemode.can_interact()
        && !player.dead
        && (owner != Some(0) || e.age >= 5))
        .then(|| clip(player.bounds()))
        .flatten();
    let damage = match kind {
        Arrow => 5,
        FlamingArrow => 6,
        GoldenArrow | PurpleArrow => 2,
        Pebble => 1,
        Snowball => e.snowball_damage(),
        _ => 0,
    };
    // ProjectileCannonball.onHit only responds to a tile. An entity
    // intercepting the segment supersedes the tile for this tick.
    let strike = if kind == Cannonball && !bouncy && (actor.is_some() || player_hit.is_some()) {
        block = None;
        None
    } else if let Some(distance) = player_hit.filter(|d| actor.is_none_or(|(a, _, _)| *d <= a)) {
        let before = player.health;
        // ProjectileArrow passes the owner to hurt, or itself if ownerless.
        let by = match owner {
            Some(0) => Some(Assailant::player(player.position)),
            // Java keeps the reference to a shooter that has left the world.
            Some(_) => {
                owner_mob(owner).or_else(|| arrow.then(|| Assailant::mob(MobSpecies::Skeleton, p)))
            }
            None => arrow.then(|| Assailant {
                key: kind.key(),
                at: p,
                scaled: true,
            }),
        };
        let accepted = if kind == FlamingArrow {
            let accepted = player.hurt(world.difficulty, damage, DamageType::Fire, by);
            if accepted {
                player.fire_hurt(world);
            }
            // ProjectileArrowFlaming calls super.onHit after its fire pass.
            player.hurt(world.difficulty, damage, DamageType::Combat, by);
            accepted
        } else {
            player.hurt(world.difficulty, damage, DamageType::Combat, by)
        };
        if accepted && burning_arrow && kind != FlamingArrow {
            player.fire_hurt(world);
        }
        if arrow && accepted {
            effects.sounds.push(e.arrow_impact_sound(p));
        }
        if player.health < before
            && let Some(id) = owner
            && let Some((_, species, _)) = targets.iter().find(|(i, _, _)| *i == id)
        {
            effects.attackers.push((id, *species));
        }
        Some(distance)
    } else if let Some((distance, id, k)) = actor {
        // Projectiles hurt with their owner as the attacker.
        let attacker = match owner {
            Some(0) => Attacker::Player,
            Some(owner) => targets
                .iter()
                .find(|(i, _, _)| *i == owner)
                .map_or(Attacker::None, |(_, s, _)| Attacker::Mob(*s)),
            None if arrow => Attacker::Arrow,
            None => Attacker::None,
        };
        if kind == Fireball && owner == Some(0) {
            effects.hit_fireball = true;
        }
        let flaming = kind == FlamingArrow && k != MobSpecies::ZombiePigman;
        effects.hits.push(HitEffect {
            golden: (kind == GoldenArrow && owner == Some(0)).then_some(effects.shot_index),
            flaming: flaming || burning_arrow,
            id,
            species: k,
            hurt: Hurt {
                damage: if kind == Fireball && k == MobSpecies::Ghast {
                    20
                } else {
                    damage
                },
                kind: Some(if flaming {
                    DamageType::Fire
                } else {
                    DamageType::Combat
                }),
                attacker,
                push: dir * 0.4,
            },
            sound: (arrow && (kind != FlamingArrow || k != MobSpecies::ZombiePigman))
                .then(|| e.arrow_impact_sound(p)),
        });
        Some(distance)
    } else {
        None
    };
    if bouncy
        && strike.is_none()
        && let Some(hit) = block
    {
        let (x, y, z) = hit.face.normal();
        let normal = DVec3::new(x.into(), y.into(), z.into());
        let incident = e.velocity.dot(normal);
        e.state.position += dir * hit.distance + normal * 0.001;
        e.velocity = (e.velocity - normal * incident) * 0.6 - normal * incident * 0.4;
        if hit.face == crate::Direction::Up && incident.abs() < 0.25 {
            e.velocity = DVec3::ZERO;
            // ProjectileCannonballBouncy.tick returns before largesmoke.
            return true;
        }
        effects.particles.push(crate::sim::ParticleEvent {
            position: e.state.position,
            kind: crate::sim::ParticleKind::LargeSmoke,
        });
        return true;
    }
    if (strike.is_some() || block.is_some()) && !(kind == GoldenArrow && strike.is_some()) {
        if arrow && strike.is_none() {
            // The callback sounds before the grounded arrow advances to the hit.
            let motion = (dir * reach).as_vec3().as_dvec3();
            let speed = f64::from(motion.length() as f32);
            let origin = if speed == 0.0 {
                p
            } else {
                p - motion / speed * 0.05
            };
            if kind == PurpleArrow
                || (kind != FlamingArrow
                    && !(owner == Some(0) || e.original.get("player") == Some(&Tag::Byte(1))))
            {
                let item = if kind == PurpleArrow { 16517 } else { 16390 };
                for _ in 0..4 {
                    effects.particles.push(crate::sim::ParticleEvent {
                        position: origin,
                        kind: crate::sim::ParticleKind::ItemFragment { item },
                    });
                }
            }
            if kind == FlamingArrow {
                use crate::sim::{ParticleEvent, ParticleKind};
                let velocity = motion * 0.05 - DVec3::Y * 0.1;
                for kind in [
                    ParticleKind::DeathPuff { velocity },
                    ParticleKind::VentTrail { velocity },
                ] {
                    for _ in 0..2 {
                        effects.particles.push(ParticleEvent {
                            position: origin,
                            kind,
                        });
                    }
                }
                effects.ignitions.push(block.unwrap());
                effects.sounds.push(EntitySound {
                    key: "random.fizz",
                    position: origin,
                    volume: 0.1,
                    pitch: e.rng.next_float() * 1.4 + 0.8,
                });
            }
            effects.sounds.push(e.arrow_impact_sound(origin));
            if matches!(kind, FlamingArrow | PurpleArrow)
                || !(owner == Some(0) || e.original.get("player") == Some(&Tag::Byte(1)))
            {
                return false;
            }
            let tile = block.unwrap().pos;
            for (key, value) in [
                ("tilePosX", tile.x),
                ("tilePosY", tile.y),
                ("tilePosZ", tile.z),
            ] {
                e.original.insert(key.into(), Tag::Int(value));
            }
            e.original
                .insert("inTile".into(), Tag::Short(world.block(tile) as i16));
            e.original
                .insert("inData".into(), Tag::Byte(world.meta(tile) as i8));
            e.original.insert("player".into(), Tag::Byte(1));
            e.original.insert("inGround".into(), Tag::Byte(1));
            e.original.insert("shake".into(), Tag::Byte(7));
            e.state.position = origin;
            e.velocity = motion;
            e.age = 0;
        }
        if !arrow || strike.is_some() {
            if matches!(kind, Snowball | Egg) {
                let item = if kind == Egg {
                    16472
                } else {
                    crate::ids::AMMO_SNOWBALL
                };
                for _ in 0..8 {
                    effects.particles.push(crate::sim::ParticleEvent {
                        position: p,
                        kind: crate::sim::ParticleKind::ItemFragment { item },
                    });
                }
            }
            if kind == Pebble {
                // ProjectilePebble.onHit runs before Projectile.afterTick moves.
                effects
                    .drops
                    .push((crate::ItemStack::new(crate::ids::AMMO_PEBBLE, 1), p));
            }
            e.state.position += dir * strike.unwrap_or(reach);
            if kind == Egg && e.rng.next_int_bounded(8) == 0 {
                let count = if e.rng.next_int_bounded(32) == 0 {
                    4
                } else {
                    1
                };
                effects
                    .hatch
                    .extend(std::iter::repeat_n(e.state.position, count));
            }
            if kind == Fireball || kind == Cannonball && (block.is_some() || bouncy) {
                // ProjectileFireball explodes flaming; both blame their owner.
                let blast = crate::entities::Blast {
                    source: if kind == Cannonball && !bouncy {
                        BlastSource::Cannonball {
                            player: owner == Some(0),
                            mob: owner_mob(owner),
                        }
                    } else {
                        BlastSource::of_owner(owner, owner_mob(owner))
                    },
                    flaming: kind == Fireball,
                };
                effects.blasts.push((
                    p + DVec3::Y * if kind == Fireball { 0.5 } else { 0.125 },
                    1.5,
                    blast,
                ));
            }
            // Projectile.tick still runs afterTick after onHit removes a
            // regular cannonball, which moves then spawns largesmoke.
            if kind == Cannonball && !bouncy {
                effects.particles.push(crate::sim::ParticleEvent {
                    position: p + e.velocity,
                    kind: crate::sim::ParticleKind::LargeSmoke,
                });
            }
            return false;
        }
    }
    {
        if kind == Pebble && wet {
            let horizontal = e.velocity.x.abs() + e.velocity.z.abs();
            if horizontal > 0.5 {
                let modifier = if e.projectile_hits == 0 {
                    e.projectile_hits = 1;
                    1. + e.rng.next_float() * 0.75
                } else {
                    1.
                };
                e.velocity.y = horizontal / 8. * f64::from(modifier);
            }
        }
        e.state.position += e.velocity;
        if arrow || kind == Cannonball {
            e.update_arrow_rotation();
        }
        if kind == Cannonball {
            // Regular afterTick smokes after super.afterTick; the bouncy
            // override smokes after the move and before drag. Both land on
            // the post-move position.
            effects.particles.push(crate::sim::ParticleEvent {
                position: e.state.position,
                kind: crate::sim::ParticleKind::LargeSmoke,
            });
        }
        if wet {
            for _ in 0..4 {
                effects.particles.push(crate::sim::ParticleEvent {
                    position: e.state.position - e.velocity * 0.25,
                    kind: crate::sim::ParticleKind::FishingBubble {
                        velocity: e.velocity,
                    },
                });
            }
        }
        let drag = if wet {
            0.8f32
        } else if kind == Cannonball && !bouncy {
            0.88
        } else if matches!(kind, GoldenArrow | Fireball) {
            1.
        } else {
            0.99
        };
        e.velocity *= f64::from(drag);
        e.velocity.y -= f64::from(match kind {
            GoldenArrow => 0.02f32,
            Cannonball if bouncy => 0.06,
            Cannonball => 0.09,
            Fireball => 0.,
            _ => 0.03,
        });
    }
    e.state.position.y >= -64.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_lava_ignition_and_water_extinguishing() {
        use crate::ids::*;
        for (fluid, initial, expected) in [
            (FLUID_LAVA_STILL, 0, 300),
            (FLUID_WATER_STILL, 600, 0),
            (AIR, 2, 300),
            (AIR, 1, 0),
        ] {
            let mut world = World::new(887, crate::WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            world.set_block(BlockPos { x: 5, y: 10, z: 5 }, fluid, 0);
            let mut entities = Entities::default();
            entities.spawn_extended(
                WorldEntityKind::Arrow,
                DVec3::new(5.5, 10.25, 5.25),
                DVec3::X,
            );
            entities.extra[0].fire = initial;
            let target = DVec3::new(6.45, 9.8, 5.25);
            let mut player = crate::Player::new(target);
            entities.tick_extra(&mut world, &mut player, &Default::default(), false);
            assert_eq!(player.health, 15);
            assert_eq!(
                player.fire_ticks, expected,
                "fluid {fluid}, initial {initial}"
            );

            let mut mobs = Entities::default();
            mobs.spawn(EntityKind::Passive(MobKind::Cow), target, DVec3::ZERO);
            mobs.spawn_extended(
                WorldEntityKind::Arrow,
                DVec3::new(5.5, 10.25, 5.25),
                DVec3::X,
            );
            mobs.extra[0].fire = initial;
            player.position = DVec3::ZERO;
            mobs.tick_extra(&mut world, &mut player, &Default::default(), false);
            assert_eq!(mobs.list[0].fire, i32::from(expected));
        }
    }

    #[test]
    fn projectile_flight_collision_and_impact_audio() {
        use crate::ids::*;
        use WorldEntityKind::*;
        // PROJ-01: accepted strikes count per golden arrow, including
        // when a removed projectile changes its index in the retained list.
        {
            let mut w = World::new(17, crate::WorldType::Empty);
            w.ensure_chunk(ChunkPos::default()).unwrap();
            let mut es = Entities::default();
            let mut player = crate::Player::new(DVec3::ZERO);
            for x in [4.5, 6.5, 8.5] {
                es.spawn(
                    EntityKind::Passive(MobKind::Pig),
                    DVec3::new(x, 11., 6.),
                    DVec3::ZERO,
                );
            }
            es.spawn_extended(Snowball, DVec3::new(3.5, 9., 6.), DVec3::X);
            w.set_block(BlockPos { x: 4, y: 9, z: 6 }, STONE, 0);
            let id = es.spawn_extended(GoldenArrow, DVec3::new(3.5, 11.3, 6.), DVec3::X * 2.);
            es.data_mut(id)
                .unwrap()
                .insert("BtaRustOwner".into(), Tag::Long(0));
            for t in 1..=3 {
                let fx = es.tick_extra(&mut w, &mut player, &Default::default(), false);
                assert_eq!(fx.triple_hit, t == 3);
                assert_eq!(es.extra[0].projectile_hits, t);
            }
        }
        // PROJ-04/17: an old reflected shot can hit immediately. Young
        // fireballs pass through the same target without a blast.
        for age in [4, 5, 21] {
            let mut w = World::new(17, crate::WorldType::Empty);
            w.ensure_chunk(ChunkPos::default()).unwrap();
            let mut es = Entities::default();
            let p = DVec3::new(6., 11., 6.);
            let id = es.spawn_extended(Fireball, p, DVec3::ZERO);
            es.extra[0].age = age;
            es.deflect(id, DVec3::X).unwrap();
            assert_eq!(es.extra[0].age, age);
            let target = crate::Player::new(p + DVec3::X).bounds();
            let mut fx = TickEffects::default();
            let kept = tick_projectile(
                &mut es.extra[0],
                &w,
                &mut crate::Player::new(DVec3::ZERO),
                &[(2, MobSpecies::Ghast, target)],
                &mut fx,
            );
            assert_eq!(kept, age < 5);
            assert_eq!(fx.hit_fireball, !kept);
            assert_eq!(fx.blasts.len(), usize::from(!kept));
            if !kept {
                assert_eq!(fx.hits[0].hurt.damage, 20);
            }
        }
        // PROJ-03/06/07: shake, full inventory, metadata and support loss.
        for change in [None, Some(AIR), Some(STONE)] {
            let mut w = World::new(17, crate::WorldType::Empty);
            let tile = BlockPos { x: 6, y: 10, z: 5 };
            w.ensure_chunk(ChunkPos::default()).unwrap();
            w.set_block(tile, STONE, 0);
            let mut player = crate::Player::new(DVec3::ZERO);
            let mut fx = TickEffects::default();
            let mut arrow = Entity::new(1, Arrow, DVec3::new(5.5, 10.25, 5.5), DVec3::X);
            arrow.original.insert("BtaRustOwner".into(), Tag::Long(0));
            assert!(tick_projectile(&mut arrow, &w, &mut player, &[], &mut fx));
            let reach = arrow.ext_bounds();
            let mut inv = Inventory::default();
            let reg = RegistryBundle::default();
            assert!(!arrow.recover_arrow(reach, &mut inv, &reg, &mut fx));
            if let Some(block) = change {
                w.set_block(tile, block, 1);
                let pos = arrow.state.position;
                assert!(tick_projectile(&mut arrow, &w, &mut player, &[], &mut fx));
                assert_eq!(arrow.state.position, pos);
                assert_eq!(arrow.original.get("inGround"), Some(&Tag::Byte(0)));
                assert!(arrow.velocity.x > 0. && arrow.velocity.x < 0.1);
            } else {
                for _ in 0..7 {
                    assert!(tick_projectile(&mut arrow, &w, &mut player, &[], &mut fx));
                }
                inv.slots.fill(Some(crate::ItemStack::new(STONE, 64)));
                assert!(!arrow.recover_arrow(reach, &mut inv, &reg, &mut fx));
                inv.slots[0] = None;
                assert!(arrow.recover_arrow(reach, &mut inv, &reg, &mut fx));
                assert_eq!(inv.held().unwrap().id, 16390);
            }
        }
        // PROJ-11/13: the 0.3 margin also applies to thrown items.
        for kind in [Pebble, Egg, Snowball] {
            for wall in [true, false] {
                let mut w = World::new(17, crate::WorldType::Empty);
                w.ensure_chunk(ChunkPos::default()).unwrap();
                let mut es = Entities::default();
                if wall {
                    w.set_block(BlockPos { x: 8, y: 11, z: 9 }, STONE, 0);
                } else {
                    es.spawn(
                        EntityKind::Passive(MobKind::Pig),
                        DVec3::new(8.5, 11., 8.5),
                        DVec3::ZERO,
                    );
                }
                let start = DVec3::new(7., 11.4, 9.15);
                let id = es.spawn_extended(kind, start, DVec3::X * 1.5);
                es.tick_extra(
                    &mut w,
                    &mut crate::Player::new(DVec3::ZERO),
                    &Default::default(),
                    false,
                );
                assert!(es.entity_position(id).is_none());
                assert_eq!(
                    es.list.iter().any(|e| e.state.kind
                        == EntityKind::Dropped(crate::ItemStack::new(AMMO_PEBBLE, 1))
                        && e.state.position == start),
                    kind == Pebble
                );
            }
        }
        // PROJ-12/14, BLAST-06: pre-move immersion, first skip and double flow.
        {
            let mut w = World::new(17, crate::WorldType::Empty);
            w.ensure_chunk(ChunkPos::default()).unwrap();
            for x in 3..12 {
                for z in 3..12 {
                    w.set_block(BlockPos { x, y: 11, z }, FLUID_WATER_STILL, 0);
                }
            }
            let mut player = crate::Player::new(DVec3::ZERO);
            for (y, drag) in [(11.95, 0.99f32), (11.2, 0.8)] {
                let mut egg = Entity::new(2, Egg, DVec3::new(5.5, y, 5.5), DVec3::X * 1.5);
                assert!(tick_projectile(
                    &mut egg,
                    &w,
                    &mut player,
                    &[],
                    &mut TickEffects::default()
                ));
                assert_eq!(egg.velocity.x, 1.5 * f64::from(drag));
            }
            let start = DVec3::new(5.5, 11.2, 5.5);
            let mut shot = Entity::new(2, Pebble, start, DVec3::X);
            let mut rng = shot.rng.clone();
            let boost = f64::from(1. + rng.next_float() * 0.75);
            for factor in [boost, 1.] {
                let y = shot.state.position.y + shot.velocity.x / 8. * factor;
                assert!(tick_projectile(
                    &mut shot,
                    &w,
                    &mut player,
                    &[],
                    &mut TickEffects::default()
                ));
                assert_eq!(shot.state.position.y, y);
            }
            w.set_block(BlockPos { x: 6, y: 11, z: 5 }, FLUID_WATER_FLOWING, 4);
            let mut es = Entities::default();
            es.spawn_extended(PrimedTnt, start, DVec3::ZERO);
            es.extra[0].fall_distance = 5.;
            es.tick_extra(&mut w, &mut player, &Default::default(), false);
            assert_eq!(es.extra[0].fall_distance, 0.);
            assert_eq!(es.extra[0].state.position.x, start.x + 0.028);
        }
        {
            use crate::sim::ParticleKind;
            let mut world = World::new(17, crate::WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            let mut player = crate::Player::new(DVec3::ZERO);
            for speed in [1., 2.] {
                let start = DVec3::new(1., 9., 5.);
                let velocity = DVec3::X * speed;
                let mut ball = Entity::new(2, WorldEntityKind::Fireball, start, velocity);
                let mut effects = TickEffects::default();
                for i in 0..5 {
                    assert!(tick_projectile(
                        &mut ball,
                        &world,
                        &mut player,
                        &[],
                        &mut effects
                    ));
                    assert_eq!(effects.particles.len(), 3 * (i + 1));
                    let frame = &effects.particles[i * 3..];
                    for (j, flame) in frame[..2].iter().enumerate() {
                        assert_eq!(
                            flame.kind,
                            ParticleKind::VentFlame {
                                velocity: velocity * 0.05 - DVec3::Y * 0.1
                            }
                        );
                        assert_eq!(
                            flame.position,
                            start + velocity * (i as f64 + j as f64 * 0.5)
                        );
                    }
                    assert_eq!(frame[2].kind, ParticleKind::LargeSmoke);
                    assert_eq!(frame[2].position, ball.state.position);
                }
            }
        }
        {
            let mut world = World::new(17, crate::WorldType::Flat);
            world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
            world.set_block(BlockPos { x: 5, y: 9, z: 5 }, crate::ids::TALLGRASS, 0);
            let start = DVec3::new(5., 9., 5.95);
            let motion = DVec3::new(0.6, 0., 0.);
            let mut arrow = Entity::new(2, WorldEntityKind::Arrow, start, motion);
            arrow.init_arrow_rotation();
            arrow.original.insert("BtaRustOwner".into(), Tag::Long(1));
            let mut player = crate::Player::new(DVec3::new(6.5, 7.7, 5.5));
            let mut effects = TickEffects::default();
            assert!(tick_projectile(
                &mut arrow,
                &world,
                &mut player,
                &[],
                &mut effects
            ));
            assert_eq!(arrow.state.position, start + motion);
            assert_eq!(arrow.state.yaw, 90.);
            assert_eq!(
                arrow.velocity,
                motion * f64::from(0.99f32) - DVec3::Y * f64::from(0.03f32),
            );
            let before = player.health;
            assert!(!tick_projectile(
                &mut arrow,
                &world,
                &mut player,
                &[],
                &mut effects
            ));
            assert_eq!(player.health, before - 5);
        }
        {
            let mut world = World::new(17, crate::WorldType::Flat);
            world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
            world.set_block(BlockPos { x: 6, y: 9, z: 5 }, crate::ids::STONE, 0);
            let mut arrow = Entity::new(
                2,
                WorldEntityKind::Arrow,
                DVec3::new(5.7, 9.1, 5.5),
                DVec3::X * 0.6,
            );
            arrow.original.insert("BtaRustOwner".into(), Tag::Long(1));
            let mut player = crate::Player::new(DVec3::new(7., 7.7, 5.5));
            let before = player.health;
            assert!(!tick_projectile(
                &mut arrow,
                &world,
                &mut player,
                &[],
                &mut TickEffects::default()
            ));
            assert_eq!(player.health, before);
        }
        {
            let mut world = World::new(887, crate::WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            let origin = DVec3::new(5.5, 10.25, 5.25);
            for protected in [false, true] {
                let mut player = crate::Player::new(DVec3::new(6.5, 10.0, origin.z));
                if protected {
                    assert!(player.damage(5));
                }
                let mut arrow = Entity::new(2, WorldEntityKind::Arrow, origin, DVec3::X);
                arrow.original.insert("BtaRustOwner".into(), Tag::Long(99));
                let mut effects = TickEffects::default();
                tick_projectile(&mut arrow, &world, &mut player, &[], &mut effects);
                assert_eq!(effects.sounds.len(), usize::from(!protected));
                if let Some(cue) = effects.sounds.first() {
                    assert_eq!(cue.key, "random.drr");
                    assert_eq!(cue.position, origin);
                }
            }
        }
        {
            for (name, kind) in [
                ("normal", WorldEntityKind::Arrow),
                ("gold", WorldEntityKind::GoldenArrow),
                ("purple", WorldEntityKind::PurpleArrow),
                ("flaming", WorldEntityKind::FlamingArrow),
            ] {
                for player_owned in [false, true] {
                    for diagonal in [false, true] {
                        for outcome in ["wall", "accepted", "rejected"] {
                            let mut world = World::new(887, crate::WorldType::Empty);
                            world.ensure_chunk(ChunkPos::default()).unwrap();
                            let mut entities = Entities::default();
                            if outcome == "wall" {
                                world.set_block(
                                    BlockPos { x: 6, y: 10, z: 5 },
                                    crate::ids::STONE,
                                    0,
                                );
                            } else {
                                entities.spawn(
                                    EntityKind::Passive(MobKind::Cow),
                                    DVec3::new(6.45, 9.8, 5.4),
                                    DVec3::ZERO,
                                );
                                if outcome == "rejected" {
                                    entities.list[0].hearts_flash = 20;
                                    entities.list[0].last_damage = i32::MAX;
                                }
                            }
                            let pos = DVec3::new(5.5, 10.25, 5.25);
                            let motion = if diagonal {
                                DVec3::new(1., 0.25, 0.5)
                            } else {
                                DVec3::X
                            };
                            let arrow = entities.spawn_extended(kind, pos, motion);
                            let e = entities.extra.last_mut().unwrap();
                            e.rng = JavaRandom::new(887);
                            e.original.insert(
                                "BtaRustOwner".into(),
                                Tag::Long(if player_owned { 0 } else { 99 }),
                            );
                            let mut player = crate::Player::new(DVec3::new(12., 10., 12.));
                            entities.tick_extra(
                                &mut world,
                                &mut player,
                                &Default::default(),
                                false,
                            );
                            if outcome == "wall" {
                                // PROJ-02/07: these variants never remain embedded.
                                assert_eq!(
                                    entities.entity_position(arrow).is_some(),
                                    player_owned && matches!(kind, Arrow | GoldenArrow)
                                );
                            }
                            if outcome == "accepted" && kind == FlamingArrow {
                                assert_eq!(entities.list[0].fire, 300);
                            }
                            let cues: Vec<_> = entities
                                .sounds
                                .iter()
                                .filter(|sound| matches!(sound.key, "random.drr" | "random.fizz"))
                                .collect();
                            let label = format!("{name}.{player_owned}.{diagonal}.{outcome}");
                            if cues.is_empty() {
                                println!("arrow {label} silent");
                            }
                            for cue in &cues {
                                println!(
                                    "arrow {label} {} {} {} {:.9} {:.9} {:.9}",
                                    cue.key,
                                    cue.volume.to_bits(),
                                    cue.pitch.to_bits(),
                                    cue.position.x,
                                    cue.position.y,
                                    cue.position.z
                                );
                            }
                            assert_eq!(
                                cues.iter()
                                    .filter(|sound| sound.key == "random.drr")
                                    .count(),
                                usize::from(outcome != "rejected")
                            );
                            entities.begin_tick();
                            if entities.entity_position(arrow).is_some() {
                                entities.tick_extra(
                                    &mut world,
                                    &mut player,
                                    &Default::default(),
                                    false,
                                );
                                assert!(
                                    !entities
                                        .sounds
                                        .iter()
                                        .any(|sound| sound.key == "random.drr")
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn cannonball_after_tick_spawns_largesmoke() {
        use crate::sim::ParticleKind;
        let mut world = World::new(17, crate::WorldType::Empty);
        world.ensure_chunk(ChunkPos::default()).unwrap();
        let mut player = crate::Player::new(DVec3::ZERO);
        for bouncy in [false, true] {
            let start = DVec3::new(2., 12., 5.);
            let velocity = DVec3::X * 0.6;
            let mut ball = Entity::new(3, WorldEntityKind::Cannonball, start, velocity);
            ball.init_arrow_rotation();
            if bouncy {
                ball.original
                    .insert("BtaRustBounceFuse".into(), Tag::Byte(50));
            }
            let mut effects = TickEffects::default();
            for i in 0..5 {
                assert!(tick_projectile(
                    &mut ball,
                    &world,
                    &mut player,
                    &[],
                    &mut effects
                ));
                let smoke: Vec<_> = effects
                    .particles
                    .iter()
                    .filter(|p| p.kind == ParticleKind::LargeSmoke)
                    .collect();
                assert_eq!(smoke.len(), i + 1, "bouncy={bouncy}");
                assert_eq!(smoke[i].position, ball.state.position);
            }
        }
    }
}
