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
    let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.5);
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

pub(super) fn tick_flying_mob(e: &mut Entity<WorldEntityKind>, world: &World) {
    e.state.hurt_ticks = e.state.hurt_ticks.saturating_sub(1);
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
    if e.state.kind == WorldEntityKind::Mob(MobSpecies::Butterfly)
        && (e.velocity.x != 0. || e.velocity.z != 0.)
    {
        // MobButterfly.updateAI and MobRendererButterfly use positive yaw toward +X.
        e.state.yaw = e.velocity.x.atan2(e.velocity.z).to_degrees() as f32;
    }
    e.state.position += move_body(world, e.ext_bounds(), e.velocity, false, 0.).delta;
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
        player.damage_from(size, Some(MobSpecies::Slime.key()));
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
                WorldEntityKind::Fireball => out.push((ParticleKind::Flame, e.state.position)),
                _ => {}
            }
        }
        out
    }
}
