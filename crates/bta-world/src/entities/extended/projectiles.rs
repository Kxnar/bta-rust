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
            e.age = e.age.saturating_add(1);
            return e.age < 1200;
        }
    }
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
    let block = if arrow {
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
        if arrow {
            let margin = f64::from(0.3f32);
            bounds.min_x -= margin;
            bounds.min_y -= margin;
            bounds.min_z -= margin;
            bounds.max_x += margin;
            bounds.max_y += margin;
            bounds.max_z += margin;
        }
        physics::ray_box(p, dir, bounds, reach).map(|hit| hit.0)
    };
    let actor = targets
        .iter()
        .filter(|(id, _, _)| Some(*id) != owner || e.age >= 5)
        .filter_map(|(id, k, b)| Some((clip(*b)?, *id, *k)))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let player_hit = (!player.creative() && !player.dead && (owner != Some(0) || e.age >= 5))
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
    let strike =
        if let Some(distance) = player_hit.filter(|d| actor.is_none_or(|(a, _, _)| *d <= a)) {
            let before = player.health;
            // ProjectileArrow passes the owner to hurt, or itself if ownerless.
            let by = match owner {
                Some(0) => Some(Assailant::player(player.position)),
                // Java keeps the reference to a shooter that has left the world.
                Some(_) => owner_mob(owner)
                    .or_else(|| arrow.then(|| Assailant::mob(MobSpecies::Skeleton, p))),
                None => arrow.then(|| Assailant {
                    key: kind.key(),
                    at: p,
                    scaled: true,
                }),
            };
            let accepted = player.hurt(world.difficulty, damage, DamageType::Combat, by);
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
            effects.hits.push(HitEffect {
                id,
                species: k,
                hurt: Hurt {
                    damage,
                    kind: Some(DamageType::Combat),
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
        }
        return true;
    }
    if strike.is_some() || block.is_some() {
        if arrow && strike.is_none() {
            // The callback sounds before the grounded arrow advances to the hit.
            let motion = (dir * reach).as_vec3().as_dvec3();
            let speed = f64::from(motion.length() as f32);
            let origin = if speed == 0.0 {
                p
            } else {
                p - motion / speed * 0.05
            };
            if kind == FlamingArrow {
                effects.sounds.push(EntitySound {
                    key: "random.fizz",
                    position: origin,
                    volume: 0.1,
                    pitch: e.rng.next_float() * 1.4 + 0.8,
                });
            }
            effects.sounds.push(e.arrow_impact_sound(origin));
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
                source: crate::entities::BlastSource::of_owner(owner, owner_mob(owner)),
                flaming: kind == Fireball,
            };
            effects
                .blasts
                .push((e.state.position + DVec3::Y * 0.5, 1.5, blast));
        }
        if !arrow || strike.is_some() || owner.is_some_and(|id| id != 0) {
            return false;
        }
        e.state.position -= dir * 0.05;
        e.update_arrow_rotation();
        e.original.insert("inGround".into(), Tag::Byte(1));
        e.original.insert("shake".into(), Tag::Byte(7));
        e.age = 0;
        e.velocity = DVec3::ZERO;
    } else {
        e.state.position += e.velocity;
        if arrow {
            e.update_arrow_rotation();
        }
        let pos = BlockPos::from_coords(e.state.position.to_array());
        let id = world.block(pos);
        let drag = if matches!(
            id,
            crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_WATER_STILL
        ) {
            0.8f32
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
    fn projectile_flight_collision_and_impact_audio() {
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
}
