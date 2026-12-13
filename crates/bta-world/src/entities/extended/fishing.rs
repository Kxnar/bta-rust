//! EntityFishingBobber.tick and yoink.
use super::*;
use crate::ids::{ALGAE, FLUID_WATER_FLOWING, FLUID_WATER_STILL, FOOD_FISH_RAW};

const ROPE: u16 = 111;

pub(super) enum Hook {
    Contact(u64, u64, MobSpecies),
    Pull(u64, DVec3),
}

fn pull(d: DVec3) -> DVec3 {
    let distance = d.length() as f32;
    d * 0.1 + DVec3::Y * f64::from(distance.sqrt()) * 0.08
}

#[derive(Clone, Copy)]
enum Motion {
    KnockBack { owner: DVec3 },
    Pull(DVec3),
}

impl Entities {
    fn move_hooked(&mut self, id: u64, motion: Motion) {
        fn apply<K>(entity: &mut Entity<K>, motion: Motion) {
            match motion {
                Motion::Pull(force) => {
                    entity.fall_distance = 0.;
                    entity.push.impulse(&mut entity.velocity, force);
                }
                Motion::KnockBack { owner } => {
                    // Mob.hurt still applies knockBack for an accepted zero-damage hook.
                    let mut d = (entity.state.position - owner) * DVec3::new(1., 0., 1.);
                    while d.length_squared() < 1e-4 {
                        let mut offset =
                            || (entity.rng.next_double() - entity.rng.next_double()) * 0.01;
                        d = DVec3::new(offset(), 0., offset());
                    }
                    let speed = f64::from(0.4f32);
                    entity.velocity =
                        entity.velocity * 0.5 + d / f64::from(d.length() as f32) * speed;
                    entity.velocity.y = (entity.velocity.y + speed).min(speed);
                }
            }
        }
        if let Some(e) = self.list.iter_mut().find(|e| e.state.id == id) {
            apply(e, motion);
        } else if let Some(e) = self.hostiles.iter_mut().find(|e| e.state.id == id) {
            apply(e, motion);
        } else if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) {
            apply(e, motion);
        }
    }

    pub(super) fn apply_hooks(&mut self, hooks: Vec<Hook>, owner: DVec3) {
        for hook in hooks {
            match hook {
                Hook::Pull(id, force) => self.move_hooked(id, Motion::Pull(force)),
                Hook::Contact(bobber, id, kind) => {
                    if self.hurt_actor_result(id, kind, 0, DVec3::ZERO).is_some()
                        && let Some(e) = self.extra.iter_mut().find(|e| e.state.id == bobber)
                    {
                        e.target = Some(id);
                        self.move_hooked(id, Motion::KnockBack { owner });
                    }
                }
            }
        }
    }

    pub(crate) fn reel_bobber(&mut self, player: &mut crate::Player) -> Option<(i16, bool)> {
        let i = self.extra.iter().position(|e| {
            e.state.kind == WorldEntityKind::FishingBobber
                && e.original.get("BtaRustOwner") == Some(&Tag::Long(0))
        })?;
        let e = self.extra.remove(i);
        let delta = player.position - e.state.position;
        let anchored = e.original.contains_key("Rope");
        if anchored && delta.length_squared() > 0. {
            let direction = -delta / f64::from(delta.length() as f32);
            player.velocity += direction.clamp(DVec3::splat(-0.6), DVec3::splat(0.6)) * 2.;
        }
        let caught =
            e.target.is_none() && matches!(e.original.get("Catchable"),Some(Tag::Short(n)) if *n>0);
        if let Some(id) = e.target {
            self.move_hooked(id, Motion::Pull(pull(delta)));
        } else if caught {
            self.spawn(
                EntityKind::Dropped(ItemStack::new(FOOD_FISH_RAW, 1)),
                e.state.position,
                pull(delta),
            );
        }
        Some((
            if anchored {
                2
            } else if e.target.is_some() {
                3
            } else {
                i16::from(caught)
            },
            caught,
        ))
    }
}

// World.isAABBInMaterial uses the level in eighths, including the top boundary.
fn submerged(w: &World, b: Aabb) -> f64 {
    let mut fraction = 0.;
    for i in 0..5 {
        let low = b.min_y + (b.max_y - b.min_y) * f64::from(i) / 5.;
        let high = b.min_y + (b.max_y - b.min_y) * f64::from(i + 1) / 5.;
        'slice: for y in low.floor() as i32..=high.floor() as i32 {
            for x in b.min_x.floor() as i32..=b.max_x.floor() as i32 {
                for z in b.min_z.floor() as i32..=b.max_z.floor() as i32 {
                    let p = BlockPos { x, y, z };
                    if matches!(w.block(p), FLUID_WATER_STILL | FLUID_WATER_FLOWING) {
                        let level = w.meta(p);
                        let surface =
                            f64::from(y) + 1. - if level < 8 { f64::from(level) / 8. } else { 0. };
                        if surface >= low {
                            fraction += 0.2;
                            break 'slice;
                        }
                    }
                }
            }
        }
    }
    fraction
}

pub(super) fn tick(
    e: &mut Entity<WorldEntityKind>,
    w: &World,
    player: &crate::Player,
    env: Option<&MobEnv>,
    targets: &[(u64, MobSpecies, Aabb)],
    hooks: &mut Vec<Hook>,
    effects: &mut TickEffects,
) -> bool {
    let p = e.state.position;
    if e.original.get("BtaRustOwner") == Some(&Tag::Long(0))
        && (env.is_none() || player.dead || player.position.distance_squared(p) > 1024.)
    {
        return false;
    }
    if let Some(id) = e.target {
        if let Some((_, _, b)) = targets.iter().find(|t| t.0 == id) {
            e.state.position = DVec3::new(
                (b.min_x + b.max_x) / 2.,
                b.min_y + f64::from((b.max_y - b.min_y) as f32) * 0.8,
                (b.min_z + b.max_z) / 2.,
            );
            let delta = player.position - e.state.position;
            if delta.length() as f32 > 10. {
                hooks.push(Hook::Pull(id, delta * 0.01));
            }
            return true;
        }
        e.target = None;
    }
    if let Some(pos) = e.original.get("Rope").and_then(crate::containers::position) {
        if w.block(pos) == ROPE {
            e.state.position =
                DVec3::new(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
            return true;
        }
        e.original.remove("Rope");
        for axis in 0..3 {
            e.velocity[axis] *= f64::from(e.rng.next_float() * 0.2);
        }
        e.original.remove("Catchable");
    }
    let speed = e.velocity.length();
    if speed > 0. {
        let hit = physics::raycast_selection(w, p, e.velocity, speed);
        let reach = hit.map_or(speed, |h| h.distance);
        if let Some(h) = hit
            && w.block(h.pos) == ROPE
        {
            e.original.insert(
                "Rope".into(),
                Tag::Compound(
                    [
                        ("x".into(), Tag::Int(h.pos.x)),
                        ("y".into(), Tag::Int(h.pos.y)),
                        ("z".into(), Tag::Int(h.pos.z)),
                    ]
                    .into(),
                ),
            );
        }
        let dir = e.velocity / speed;
        let closest = targets
            .iter()
            .filter_map(|&(id, kind, mut bounds)| {
                let margin = f64::from(0.3f32);
                bounds.min_x -= margin;
                bounds.min_y -= margin;
                bounds.min_z -= margin;
                bounds.max_x += margin;
                bounds.max_y += margin;
                bounds.max_z += margin;
                let (dist, _) = physics::ray_box(p, dir, bounds, reach)?;
                Some((dist, id, kind))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, id, kind)) = closest {
            hooks.push(Hook::Contact(e.state.id, id, kind));
        }
    }
    let moved = move_body(w, e.ext_bounds(), e.velocity, e.grounded, 0.);
    e.state.position += moved.delta;
    e.grounded = moved.grounded;
    let wall = moved.delta.x != e.velocity.x || moved.delta.z != e.velocity.z;
    for axis in 0..3 {
        if e.velocity[axis] != moved.delta[axis] {
            e.velocity[axis] = 0.;
        }
    }
    let mut scale: f32 = if e.grounded || wall { 0.5 } else { 0.92 };
    let wet = submerged(w, e.ext_bounds());
    let mut catch = match e.original.get("Catchable") {
        Some(Tag::Short(n)) => *n,
        _ => 0,
    };
    if wet > 0. {
        if catch > 0 {
            catch -= 1;
        } else {
            let above = BlockPos::from_coords((e.state.position + DVec3::Y).to_array());
            let rain = env.is_some_and(|env| env.rained_on(w, above));
            let rate = 500 - 200 * i32::from(rain) - 100 * i32::from(w.block(above) == ALGAE);
            if e.rng.next_int_bounded(rate) == 0 {
                catch = 10 + e.rng.next_int_bounded(30) as i16;
                e.velocity.y -= 0.2;
                effects.sounds.push(EntitySound {
                    key: "random.splash",
                    position: e.state.position,
                    volume: 0.25,
                    pitch: 1. + (e.rng.next_float() - e.rng.next_float()) * 0.4,
                });
                use crate::sim::{ParticleEvent, ParticleKind};
                for bubble in [true, false] {
                    for _ in 0..6 {
                        let mut offset = || f64::from((e.rng.next_float() * 2. - 1.) * 0.25);
                        let position = DVec3::new(
                            e.state.position.x + offset(),
                            e.state.position.y.floor() + 1.,
                            e.state.position.z + offset(),
                        );
                        let mut velocity = e.velocity;
                        let kind = if bubble {
                            velocity.y -= f64::from(e.rng.next_float() * 0.2);
                            ParticleKind::FishingBubble { velocity }
                        } else {
                            ParticleKind::FishingSplash { velocity }
                        };
                        effects.particles.push(ParticleEvent { position, kind });
                    }
                }
            }
        }
        e.original.insert("Catchable".into(), Tag::Short(catch));
    }
    if catch > 0 {
        e.velocity.y -=
            f64::from(e.rng.next_float() * e.rng.next_float() * e.rng.next_float()) * 0.2;
    }
    e.velocity.y += 0.04 * (wet * 2. - 1.);
    if wet > 0. {
        scale = (f64::from(scale) * 0.9) as f32;
        e.velocity.y *= 0.8;
    }
    e.velocity *= f64::from(scale);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkPos, Sim, Weather, WorldType};

    fn fixture(pos: DVec3, velocity: DVec3) -> Sim {
        let mut world = World::new(845231, WorldType::Empty);
        world.ensure_chunk(ChunkPos::default()).unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.player.position = DVec3::new(8.5, 10., 5.5);
        let id = sim
            .entities
            .spawn_extended(WorldEntityKind::FishingBobber, pos, velocity);
        sim.entities
            .data_mut(id)
            .unwrap()
            .insert("BtaRustOwner".into(), Tag::Long(0));
        sim
    }

    #[test]
    fn fishing_bobber_buoyancy_anchor_and_bites() {
        {
            let mut sim = fixture(DVec3::new(8.5, 10., 8.5), DVec3::ZERO);
            let water = BlockPos { x: 8, y: 10, z: 8 };
            for (level, y, expected) in [
                (0, 9.75, -0.015897600173950),
                (0, 9.9, 0.015897600173950),
                (0, 10.0, 0.026496000289917),
                (0, 10.9, -0.005299200057983),
                (0, 11.0, -0.036800000667572),
                (8, 10.0, 0.026496000289917),
            ] {
                sim.world.set_block(water, FLUID_WATER_STILL, level);
                let env = sim.mob_env();
                let e = &mut sim.entities.extra[0];
                e.state.position.y = y;
                e.velocity = DVec3::ZERO;
                e.rng.set_seed(0);
                sim.entities
                    .tick_extra(&mut sim.world, &mut sim.player, &env, true);
                assert!((sim.entities.extra[0].velocity.y - expected).abs() < 1e-12);
            }
        }
        {
            let mut sim = fixture(DVec3::new(8.5, 10.5, 7.8), DVec3::Z);
            let env = sim.mob_env();
            sim.world.set_block(BlockPos { x: 8, y: 10, z: 8 }, ROPE, 0);
            for _ in 0..2 {
                sim.entities
                    .tick_extra(&mut sim.world, &mut sim.player, &env, true);
            }
            assert_eq!(
                sim.entities.extra[0].state.position,
                DVec3::new(8.5, 10.5, 8.5)
            );
            assert_eq!(sim.entities.reel_bobber(&mut sim.player), Some((2, false)));
            assert!(
                (sim.player.velocity - DVec3::new(0., 0.328797964453825, 1.2)).length() < 1e-12
            );
        }
        {
            let mut sim = fixture(DVec3::new(8.5, 10.5, 7.6), DVec3::Z);
            let env = sim.mob_env();
            sim.entities.spawn_extended(
                WorldEntityKind::Mob(MobSpecies::Cow),
                DVec3::new(8.5, 10., 8.8),
                DVec3::ZERO,
            );
            for _ in 0..2 {
                sim.entities
                    .tick_extra(&mut sim.world, &mut sim.player, &env, true);
            }
            let pos = sim.entities.extra[0].state.position;
            assert!(
                (pos - DVec3::new(8.5, 11.039999961853027, 8.8)).length() < 1e-8,
                "{pos:?}"
            );
            assert_eq!(sim.entities.list[0].velocity.y, f64::from(0.4f32));
            assert_eq!(sim.entities.reel_bobber(&mut sim.player), Some((3, false)));
            assert!((sim.entities.list[0].velocity.y - 0.4448086130619049).abs() < 1e-12);
        }
        {
            for (weather, above, seed, remaining, vy) in [
                (Weather::Clear, 0, 61, 25, -0.10619735974455878),
                (Weather::Clear, ALGAE, 465, 35, -0.1272509270801588),
                (Weather::Rain, 0, 180, 38, -0.12962062006110486),
                (Weather::Rain, ALGAE, 180, 38, -0.12962062006110486),
            ] {
                let mut sim = fixture(DVec3::new(8.5, 10.25, 8.5), DVec3::ZERO);
                let mut env = sim.mob_env();
                env.weather = weather;
                sim.world
                    .set_block(BlockPos { x: 8, y: 10, z: 8 }, FLUID_WATER_STILL, 0);
                sim.world
                    .set_block(BlockPos { x: 8, y: 11, z: 8 }, above, 0);
                sim.entities.extra[0].rng.set_seed(seed);
                let events = sim
                    .entities
                    .tick_extra(&mut sim.world, &mut sim.player, &env, true);
                let hook = &sim.entities.extra[0];
                assert_eq!(hook.original.get("Catchable"), Some(&Tag::Short(remaining)));
                assert!((hook.velocity.y - vy).abs() < 1e-12, "{}", hook.velocity.y);
                assert_eq!(events.particles.len(), 12);
                assert_eq!(sim.entities.reel_bobber(&mut sim.player), Some((1, true)));
            }
        }
    }
}
