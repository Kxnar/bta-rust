//! Passive, hostile, slime, and special creature tick behaviors.

use super::*;

/// `MobSquid.updateAI`, `Mob.onLivingUpdate`'s move and `MobSquid.onLivingUpdate`'s
/// tentacle and swimming update, in Java's order.
pub(super) fn tick_squid(e: &mut Entity<WorldEntityKind>, world: &World) {
    use std::f32::consts::{PI, TAU};
    let float = |e: &Entity<WorldEntityKind>, key: &str| match e.original.get(key) {
        Some(Tag::Float(v)) => Some(*v),
        _ => None,
    };
    // Constructor: tentacleSpeed = 1 / (nextFloat + 1) * 0.2; tentacleMovement starts at 0.
    let mut tentacle_speed = match float(e, "BtaRustSquidRotVel") {
        Some(v) => v,
        None => 1.0 / (e.rng.next_float() + 1.0) * 0.2,
    };
    let mut movement = float(e, "BtaRustSquidPhase").unwrap_or(0.);
    let mut speed = float(e, "BtaRustSquidSpeed").unwrap_or(0.);
    let mut rotate = float(e, "BtaRustSquidRotate").unwrap_or(0.);
    let mut t = [
        float(e, "BtaRustSquidDx").unwrap_or(0.),
        float(e, "BtaRustSquidDy").unwrap_or(0.),
        float(e, "BtaRustSquidDz").unwrap_or(0.),
    ];
    // Entity.baseTick: checkOnWater(true) adds the current and sets wasInWater.
    let was_in_water = if let Some((_, current)) = swimming::water_contact(world, e.ext_bounds()) {
        e.velocity += current;
        true
    } else {
        false
    };
    let block = |x: i32, y: i32, z: i32| world.block(BlockPos { x, y, z });
    let water = |id: u16| {
        matches!(
            id,
            crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_WATER_STILL
        )
    };
    // MobSquid.updateAI.
    if e.rng.next_int_bounded(50) == 0 || !was_in_water || t == [0.; 3] {
        let f = e.rng.next_float() * PI * 2.0;
        t[0] = crate::math::trig(f, true) * 0.2;
        let p = e.state.position;
        let (x, y, z) = (p.x as i32, p.y as i32, p.z as i32);
        let up = block(x, y + 3, z);
        let down = block(x, y - 3, z);
        let body = e.ext_bounds();
        let touching = touching_non_water(world, body);
        t[1] = if touching
            && was_in_water
            && block(x, (p.y + 1.) as i32, z) != crate::ids::AIR
            && block(x, (p.y + 2.) as i32, z) != crate::ids::AIR
        {
            e.rng.next_float() * 0.2
        } else if !water(up) {
            -0.15 + e.rng.next_float() * 0.2
        } else if !water(down) {
            -0.05 + e.rng.next_float() * 0.4
        } else {
            -0.1 + e.rng.next_float() * 0.2
        };
        t[2] = crate::math::trig(f, false) * 0.2;
    }
    // MobSquid.moveEntityWithHeading: a plain Entity.move.
    let velocity = e.spike_motion();
    let m = move_body(world, e.ext_bounds(), velocity, e.grounded, 0.5);
    e.state.position += m.delta;
    e.grounded = m.grounded;
    if m.delta.x != e.velocity.x {
        e.velocity.x = 0.;
    }
    if m.delta.y != e.velocity.y {
        e.velocity.y = 0.;
    }
    if m.delta.z != e.velocity.z {
        e.velocity.z = 0.;
    }
    // Entity.move: checkOnWater(false).
    let in_water = swimming::water_contact(world, e.ext_bounds()).is_some();
    e.was_in_water = Some(in_water);
    // MobSquid.onLivingUpdate after super.onLivingUpdate.
    movement += tentacle_speed;
    if movement > TAU {
        movement = 0.0;
        if e.rng.next_int_bounded(10) == 9 {
            tentacle_speed = 1.0 / (e.rng.next_float() + 1.0) * 0.2;
        }
    }
    let wrap = |angle: f32| (angle + 180.).rem_euclid(360.) - 180.;
    if in_water {
        let angle = if movement < PI {
            let f = movement / PI;
            if f > 0.75 {
                speed = 1.0;
                rotate = 1.0;
            } else {
                rotate *= 0.8;
            }
            crate::math::trig(f * f * PI, false) * PI * 0.25
        } else {
            speed *= 0.9;
            rotate *= 0.99;
            0.0
        };
        e.state.limb_swing_amount = angle;
        e.velocity = DVec3::new(
            f64::from(t[0] * speed),
            f64::from(t[1] * speed),
            f64::from(t[2] * speed),
        );
        let horizontal = e.velocity.x.hypot(e.velocity.z) as f32;
        let yaw = -(e.velocity.x.atan2(e.velocity.z) as f32) * 180.0 / PI;
        e.state.body_yaw += wrap(yaw - e.state.body_yaw) * 0.1;
        e.state.yaw = e.state.body_yaw;
        e.state.head_yaw = e.state.body_yaw;
        let pitch = -(horizontal.atan2(e.velocity.y as f32)) * 180.0 / PI;
        e.state.head_pitch += (pitch - e.state.head_pitch) * 0.1;
    } else {
        e.state.limb_swing_amount = crate::math::trig(movement, false).abs() * PI * 0.25;
        e.velocity.x = 0.0;
        e.velocity.y = (e.velocity.y - 0.08) * 0.98;
        e.velocity.z = 0.0;
        e.state.head_pitch += (-90.0 - e.state.head_pitch) * 0.02;
    }
    for (key, value) in [
        ("BtaRustSquidRotVel", tentacle_speed),
        ("BtaRustSquidPhase", movement),
        ("BtaRustSquidSpeed", speed),
        ("BtaRustSquidRotate", rotate),
        ("BtaRustSquidDx", t[0]),
        ("BtaRustSquidDy", t[1]),
        ("BtaRustSquidDz", t[2]),
    ] {
        e.original.insert(key.into(), Tag::Float(value));
    }
}

/// `MobSquid.isTouchingBlock`: a non-water block within a quarter block of the body.
fn touching_non_water(world: &World, b: Aabb) -> bool {
    let min = BlockPos::from_coords([b.min_x - 0.25, b.min_y - 0.25, b.min_z - 0.25]);
    let max = BlockPos::from_coords([b.max_x + 0.25, b.max_y + 0.25, b.max_z + 0.25]);
    for x in min.x..=max.x {
        for y in min.y..=max.y {
            for z in min.z..=max.z {
                let id = world.block(BlockPos { x, y, z });
                if id != crate::ids::AIR
                    && !matches!(
                        id,
                        crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_WATER_STILL
                    )
                {
                    return true;
                }
            }
        }
    }
    false
}

impl Entity<WorldEntityKind> {
    /// MobGhast.updateAI computes the impulse from the *previous* waypoint,
    /// even when this tick selects a replacement for the traversal check.
    pub(in crate::entities) fn ghast_course(&mut self, world: &World) {
        let p = self.state.position;
        let delta = self.flight_waypoint - p;
        let squared = delta.length_squared();
        if !(1.0..=3600.0).contains(&squared) {
            let mut offset = || f64::from((self.rng.next_float() * 2. - 1.) * 16.);
            self.flight_waypoint = p + DVec3::new(offset(), offset(), offset());
        }
        if self.wander > 0 {
            self.wander -= 1;
            return;
        }
        // courseChangeCooldown-- <= 0, then += nextInt(5) + 2.
        self.wander = self.rng.next_int_bounded(5) as u32 + 1;
        let distance = f64::from(squared.sqrt() as f32);
        let step = (self.flight_waypoint - p) / distance;
        let mut body = self.ext_bounds();
        for _ in 1..distance.ceil() as usize {
            body = body.offset(step.x, step.y, step.z);
            let min = BlockPos::from_coords([body.min_x, body.min_y, body.min_z]).chunk();
            let max = BlockPos::from_coords([body.max_x, body.max_y, body.max_z]).chunk();
            // A ghast spans at most two chunks along each horizontal axis.
            let loaded = [min.x, max.x].into_iter().all(|x| {
                [min.z, max.z]
                    .into_iter()
                    .all(|z| world.has_chunk(crate::ChunkPos { x, z }))
            });
            if !loaded || !physics::obstacles(world, body).is_empty() {
                self.flight_waypoint = p;
                return;
            }
        }
        self.velocity += delta / distance * 0.1;
    }
}

// MobButterfly.updateAI accelerates before considering a new course.
fn butterfly_course(e: &mut Entity<WorldEntityKind>, world: &World, player: DVec3) {
    let p = e.state.position;
    let toward = player - p;
    if toward.length_squared() < 4. {
        let horizontal = toward.x.hypot(toward.z);
        e.flight_waypoint = p + DVec3::new(
            toward.x / horizontal * (-5.),
            4.,
            toward.z / horizontal * (-5.),
        );
    }
    let delta = e.flight_waypoint - p;
    let distance = f64::from(delta.length() as f32);
    if distance > 32. {
        e.flight_waypoint = p;
        return;
    }
    if distance > 1. {
        e.velocity += delta / distance * 0.01;
        e.state.yaw =
            (e.velocity.x.atan2(e.velocity.z) * 180. / f64::from(std::f32::consts::PI)) as f32;
    }
    if e.wander > 0 {
        e.wander -= 1;
        return;
    }
    e.wander = e.rng.next_int_bounded(40) as u32 + 19;
    if distance > 1. {
        let step = delta / distance;
        let mut body = e.ext_bounds();
        if (0..distance.ceil() as usize).all(|_| {
            body = body.offset(step.x, step.y, step.z);
            physics::obstacles(world, body).is_empty()
        }) {
            return;
        }
    }
    let mut offset = |scale| f64::from((e.rng.next_float() * 2. - 1.) * scale);
    let next = p + DVec3::new(offset(16.), offset(5.), offset(16.));
    let at = BlockPos::from_coords(next.to_array());
    let supported = (0..3).any(|dy| world.block(BlockPos { y: at.y - dy, ..at }) != 0);
    e.flight_waypoint = if next.y > p.y && !supported { p } else { next };
}

pub(super) fn tick_flying_mob(e: &mut Entity<WorldEntityKind>, world: &World, player: DVec3) {
    e.state.hurt_ticks = e.state.hurt_ticks.saturating_sub(1);
    if e.state.kind == WorldEntityKind::Mob(MobSpecies::Butterfly) {
        butterfly_course(e, world, player);
    }
    if matches!(
        e.state.kind,
        WorldEntityKind::Mob(MobSpecies::Ghast | MobSpecies::Butterfly)
    ) {
        let drag = f64::from(mob_movement_scale(world, e.state.position, e.grounded));
        let velocity = e.spike_motion();
        let movement = move_body(world, e.ext_bounds(), velocity, e.grounded, 0.5);
        e.state.position += movement.delta;
        e.grounded = movement.grounded;
        for axis in 0..3 {
            if movement.delta[axis] != velocity[axis] {
                e.velocity[axis] = 0.;
            }
        }
        e.velocity *= drag;
        return;
    }
    if e.wander == 0 {
        let v = DVec3::new(
            f64::from(e.rng.next_float() * 2. - 1.),
            f64::from(e.rng.next_float() * 2. - 1.),
            f64::from(e.rng.next_float() * 2. - 1.),
        );
        e.velocity += v.normalize_or_zero() * 0.1;
        e.wander = e.rng.next_int_bounded(5) as u32 + 2;
    }
    e.wander -= 1;
    let velocity = e.spike_motion();
    e.state.position += move_body(world, e.ext_bounds(), velocity, false, 0.).delta;
    e.velocity *= 0.91;
}

pub(super) fn tick_slime(
    e: &mut Entity<WorldEntityKind>,
    world: &World,
    player: &mut crate::Player,
    effects: &mut TickEffects,
) {
    let p = e.state.position;
    let delta = player.position - p;
    let was_grounded = e.grounded;
    let size = match e.original.get("Size") {
        Some(Tag::Int(n)) => n.saturating_add(1).clamp(1, 4),
        _ => 1,
    };
    if e.grounded {
        if e.wander == 0 {
            e.wander = (e.rng.next_int_bounded(20) + 10) as u32;
            if delta.length() < 16. {
                e.wander /= 3;
            }
            if size > 1 {
                // AUDIO-25: `MobSlime.updateAI`'s jump cue, pitch scaled by 0.8.
                let pitch = ((e.rng.next_float() - e.rng.next_float()) * 0.2 + 1.) * 0.8;
                effects.sounds.push(EntitySound {
                    key: "mob.slime",
                    position: p,
                    volume: 0.6,
                    pitch,
                });
            }
            let dir = (delta * DVec3::new(1., 0., 1.)).normalize_or_zero();
            e.velocity = dir * 0.1 * f64::from(size) + DVec3::Y * 0.42;
        } else {
            e.wander -= 1;
        }
    }
    if size > 1 && delta.length() < 0.6 * f64::from(size) {
        let before = player.health;
        let by = Assailant::mob(MobSpecies::Slime, e.state.position);
        player.hurt(world.difficulty, size, DamageType::Combat, Some(by));
        if player.health < before {
            effects.attackers.push((e.state.id, MobSpecies::Slime));
        }
    }
    e.advance(world, player.position, e.ext_bounds(), true, false);
    if e.grounded && !was_grounded {
        // `MobSlime.tick` landing: the item-particle rolls come first, then the
        // landing cue (AUDIO-25) for slimes above size 2, pitch divided by 0.8.
        for _ in 0..size * 8 {
            let _ = (e.rng.next_float(), e.rng.next_float());
        }
        if size > 2 {
            let pitch = ((e.rng.next_float() - e.rng.next_float()) * 0.2 + 1.) / 0.8;
            effects.sounds.push(EntitySound {
                key: "mob.slime",
                position: e.state.position,
                volume: 0.6,
                pitch,
            });
        }
    }
}
impl Entities {
    pub(crate) fn water_entries(&mut self) -> impl Iterator<Item = crate::sim::ParticleEvent> + '_ {
        self.list
            .iter_mut()
            .filter_map(|e| e.water_entry.take())
            .chain(
                self.hostiles
                    .iter_mut()
                    .filter_map(|e| e.water_entry.take()),
            )
            .chain(self.extra.iter_mut().filter_map(|e| e.water_entry.take()))
    }

    pub(crate) fn ambient_particles(&mut self) -> Vec<(crate::sim::ParticleKind, DVec3)> {
        use crate::sim::ParticleKind;
        let mut out = Vec::new();
        for e in self.extra.iter_mut().filter(|e| !e.asleep) {
            match e.state.kind {
                WorldEntityKind::Mob(MobSpecies::FireflyCluster) => {
                    let n = match e.original.get("FireflyCount") {
                        Some(Tag::Int(n)) => (*n).clamp(0, 10),
                        _ => 3,
                    };
                    let b = e.ext_bounds();
                    let delta = DVec3::new(
                        (e.rng.next_double() * 2. - 1.) * (b.max_x - b.min_x),
                        (e.rng.next_double() * 2. - 1.) * (b.max_y - b.min_y),
                        (e.rng.next_double() * 2. - 1.) * (b.max_z - b.min_z),
                    );
                    if e.rng.next_int_bounded((10 - n).max(1)) == 0 {
                        out.push((ParticleKind::Firefly, e.state.position + delta));
                    }
                }
                WorldEntityKind::PrimedTnt => {
                    out.push((ParticleKind::Smoke, e.state.position + DVec3::Y * 0.5))
                }
                _ => {}
            }
        }
        out
    }
}

#[test]
fn butterfly_flight_matches_near_and_far_player_offsets() {
    let mut world = World::new(123, crate::WorldType::Empty);
    world.ensure_chunk(crate::ChunkPos { x: 0, z: 0 }).unwrap();
    let p = DVec3::new(8.5, 21.5, 8.5);
    for dx in [-3_f64, -1., -0.5, 0.5, 1., 3.] {
        for seed in 0..24 {
            let mut e = Entity::new(
                1,
                WorldEntityKind::Mob(MobSpecies::Butterfly),
                p,
                DVec3::ZERO,
            );
            e.wander = 10;
            e.rng = JavaRandom::new(seed);
            butterfly_course(&mut e, &world, p + DVec3::new(dx, -1.5, 0.));
            if dx.abs() <= 1. {
                assert_eq!(e.flight_waypoint, p + DVec3::new(-dx.signum() * 5., 4., 0.));
                assert_eq!(
                    e.velocity,
                    DVec3::new(
                        -dx.signum() * 0.0078086879785825855,
                        0.006246950382866069,
                        0.
                    )
                );
            } else {
                assert_eq!(e.flight_waypoint, DVec3::ZERO);
                assert_eq!(
                    e.velocity,
                    DVec3::new(
                        -0.0034507543004070568,
                        -0.008728378524559027,
                        -0.0034507543004070568
                    )
                );
            }
        }
    }
}
