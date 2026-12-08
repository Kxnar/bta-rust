//! Passive, hostile, slime, and special creature tick behaviors.

use super::*;

pub(super) fn tick_squid(e: &mut Entity<WorldEntityKind>, world: &World) {
    let p = e.state.position;
    let is_water = |pos| {
        matches!(
            world.block(pos),
            crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_WATER_STILL
        )
    };
    let tile = BlockPos::from_coords((p + DVec3::Y * 0.25).to_array());
    let in_water = is_water(tile);
    let mut rot_vel = match e.original.get("BtaRustSquidRotVel") {
        Some(Tag::Float(v)) => *v,
        _ => 1.0 / (e.rng.next_float() + 1.0) * 0.2,
    };
    let mut phase = match e.original.get("BtaRustSquidPhase") {
        Some(Tag::Float(v)) => *v,
        _ => e.rng.next_float() * std::f32::consts::TAU,
    };
    let mut speed = match e.original.get("BtaRustSquidSpeed") {
        Some(Tag::Float(v)) => *v,
        _ => 0.0,
    };
    phase += rot_vel;
    if phase > std::f32::consts::TAU {
        phase -= std::f32::consts::TAU;
        if e.rng.next_int_bounded(10) == 0 {
            rot_vel = 1.0 / (e.rng.next_float() + 1.0) * 0.2;
        }
    }
    let mut dir = match (
        e.original.get("BtaRustSquidDx"),
        e.original.get("BtaRustSquidDy"),
        e.original.get("BtaRustSquidDz"),
    ) {
        (Some(Tag::Float(x)), Some(Tag::Float(y)), Some(Tag::Float(z))) => {
            DVec3::new(f64::from(*x), f64::from(*y), f64::from(*z))
        }
        _ => DVec3::ZERO,
    };
    if in_water {
        let tentacle = if phase < std::f32::consts::PI {
            let f = phase / std::f32::consts::PI;
            if f > 0.75 {
                speed = 1.0;
            }
            (f * f * std::f32::consts::PI).sin() * std::f32::consts::PI * 0.25
        } else {
            speed *= 0.9;
            0.0
        };
        e.state.limb_swing_amount = tentacle;
        if e.wander == 0 || dir.length_squared() < 1e-6 {
            let a = e.rng.next_float() * std::f32::consts::TAU;
            let mut dy = -0.1 + e.rng.next_float() * 0.2;
            if !is_water(tile.offset(crate::Direction::Up)) && dy > 0.0 {
                dy = -0.08;
            }
            dir = DVec3::new(
                f64::from(a.cos() * 0.2),
                f64::from(dy),
                f64::from(a.sin() * 0.2),
            );
            e.wander = 40 + e.rng.next_int_bounded(40) as u32;
        }
        e.wander = e.wander.saturating_sub(1);
        if !is_water(tile.offset(crate::Direction::Up)) && dir.y > 0.0 {
            dir.y = -0.05;
        }
        e.velocity = dir * f64::from(speed);
        let m = move_body(world, e.ext_bounds(), e.velocity, false, 0.);
        e.state.position += m.delta;
        e.grounded = m.grounded;
        if (m.delta.x - e.velocity.x).abs() > 1e-5
            || (m.delta.y - e.velocity.y).abs() > 1e-5
            || (m.delta.z - e.velocity.z).abs() > 1e-5
        {
            e.wander = 0;
        }
        let horiz = e.velocity.x.hypot(e.velocity.z);
        if horiz > 1e-4 || e.velocity.y.abs() > 1e-4 {
            let wrap = |angle: f32| (angle + 180.).rem_euclid(360.) - 180.;
            let target_yaw = (-e.velocity.x).atan2(e.velocity.z).to_degrees() as f32;
            e.state.body_yaw += wrap(target_yaw - e.state.body_yaw) * 0.1;
            e.state.yaw = e.state.body_yaw;
            e.state.head_yaw = e.state.body_yaw;
            let target_pitch = -horiz.atan2(e.velocity.y).to_degrees() as f32;
            e.state.head_pitch += (target_pitch - e.state.head_pitch) * 0.1;
        }
    } else {
        e.state.limb_swing_amount = phase.sin().abs() * std::f32::consts::PI * 0.25;
        e.velocity.x = 0.0;
        e.velocity.z = 0.0;
        e.velocity.y = (e.velocity.y - 0.08) * 0.98;
        let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.);
        e.state.position += m.delta;
        e.grounded = m.grounded;
        if m.delta.y != e.velocity.y {
            e.velocity.y = 0.0;
        }
        e.state.head_pitch += (-90.0 - e.state.head_pitch) * 0.02;
    }
    e.state.hurt_ticks = e.state.hurt_ticks.saturating_sub(1);
    e.original
        .insert("BtaRustSquidRotVel".into(), Tag::Float(rot_vel));
    e.original
        .insert("BtaRustSquidPhase".into(), Tag::Float(phase));
    e.original
        .insert("BtaRustSquidSpeed".into(), Tag::Float(speed));
    e.original
        .insert("BtaRustSquidDx".into(), Tag::Float(dir.x as f32));
    e.original
        .insert("BtaRustSquidDy".into(), Tag::Float(dir.y as f32));
    e.original
        .insert("BtaRustSquidDz".into(), Tag::Float(dir.z as f32));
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
            let dir = (delta * DVec3::new(1., 0., 1.)).normalize_or_zero();
            e.velocity = dir * 0.1 * f64::from(size) + DVec3::Y * 0.42;
        } else {
            e.wander -= 1;
        }
    }
    if size > 1 && delta.length() < 0.6 * f64::from(size) {
        let before = player.health;
        player.damage(size);
        if player.health < before {
            effects.attackers.push((e.state.id, MobSpecies::Slime));
        }
    }
    e.advance(world, player.position, e.ext_bounds(), true, false);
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
        for e in &mut self.extra {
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
