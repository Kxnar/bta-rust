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
    if !e.dying() && (e.rng.next_int_bounded(50) == 0 || !was_in_water || t == [0.; 3]) {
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
    let velocity = e.trapped_motion();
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
    if e.state.kind == WorldEntityKind::Mob(MobSpecies::Butterfly) && !e.dying() {
        butterfly_course(e, world, player);
    }
    // MobFireflyCluster.updateAI is empty. Its particles move independently
    // of the cluster, which only carries existing motion through MobFlying.
    let body = e.ext_bounds();
    let drag = if let Some((_, current)) = swimming::water_contact(world, body) {
        e.velocity += current;
        0.8
    } else if swimming::in_lava(world, body) {
        0.5
    } else {
        f64::from(mob_movement_scale(world, e.state.position, e.grounded))
    };
    let velocity = e.trapped_motion();
    let movement = move_body(world, body, velocity, e.grounded, 0.5);
    e.state.position += movement.delta;
    e.grounded = movement.grounded;
    for axis in 0..3 {
        if movement.delta[axis] != velocity[axis] {
            e.velocity[axis] = 0.;
        }
    }
    e.velocity *= drag;
}

impl<K> Entity<K> {
    /// `MobSlime.tick` around `super.tick`: an impulse replaces `squish` before the decay.
    pub(super) fn tick_squish(&mut self, impulse: Option<f32>) {
        let previous = self.slime_squish[1];
        self.slime_squish = [previous, impulse.unwrap_or(previous) * 0.6];
    }
}

/// `Entity.moveRelative`.
fn relative_motion(yaw: f32, strafe: f32, forward: f32, speed: f32) -> DVec3 {
    let length = (strafe * strafe + forward * forward).sqrt();
    if length < 0.01 {
        return DVec3::ZERO;
    }
    let scale = speed / length.max(1.);
    let (strafe, forward) = (strafe * scale, forward * scale);
    let angle = yaw * std::f32::consts::PI / 180.;
    let sin = crate::math::trig(angle, false);
    let cos = crate::math::trig(angle, true);
    DVec3::new(
        f64::from(strafe * cos - forward * sin),
        0.,
        f64::from(forward * cos + strafe * sin),
    )
}

pub(super) fn tick_slime(
    e: &mut Entity<WorldEntityKind>,
    world: &World,
    player: &mut crate::Player,
    effects: &mut TickEffects,
    world_rng: &mut JavaRandom,
) {
    let p = e.state.position;
    let delta = player.position - p;
    let was_grounded = e.grounded;
    let mut squish = None;
    let mut jumping = false;
    let size = match e.original.get("Size") {
        Some(Tag::Int(n)) => n.saturating_add(1).clamp(1, 4),
        _ => 1,
    };
    let head = p + DVec3::Y * f64::from(size as f32 * 0.5 * 0.85);
    let to_eye = player.eye() - head;
    // `MobSlime.updateAI`, which `Mob.isMovementBlocked` skips for the dead.
    let near = delta.length_squared() < 256.;
    let hostile = near && !player.creative() && player.gamemode.can_interact();
    if e.dying() {
        (e.strafe, e.forward) = (0., 0.);
    } else {
        if hostile {
            // Mob.lookAt(player, 10, 20), which negates the stored pitch each tick.
            let toward = |from: f32, to: f32, limit: f32| {
                from + ((to - from + 180.).rem_euclid(360.) - 180.).clamp(-limit, limit)
            };
            let horizontal = f64::from(delta.x.hypot(delta.z) as f32);
            let degrees = |angle: f64| (angle * 180. / std::f64::consts::PI) as f32;
            let up = degrees(to_eye.y.atan2(horizontal));
            let facing = degrees(delta.z.atan2(delta.x)) - 90.;
            e.state.head_pitch = -toward(e.state.head_pitch, up, 20.);
            e.state.yaw = toward(e.state.yaw, facing, 10.);
        }
        if e.grounded && e.wander == 0 {
            if !hostile {
                e.state.yaw += (world_rng.next_float() - 0.5) * 90.;
            }
            e.wander = (e.rng.next_int_bounded(20) + 10) as u32;
            if near {
                e.wander /= 3;
            }
            jumping = true;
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
            squish = Some(1.);
            e.strafe = 1. - e.rng.next_float() * 2.;
            e.forward = size as f32;
        } else if e.grounded {
            e.wander -= 1;
            (e.strafe, e.forward) = (0., 0.);
        }
    }
    if jumping {
        // Mob.onLivingUpdate: a jump in water or lava only adds lift.
        let lava = matches!(
            world.block(BlockPos::from_coords([p.x, p.y + 0.1, p.z])),
            crate::ids::FLUID_LAVA_STILL | crate::ids::FLUID_LAVA_FLOWING
        );
        if lava || swimming::water_contact(world, e.ext_bounds()).is_some() {
            e.velocity.y += 0.04;
        } else {
            e.velocity.y = 0.42;
        }
    }
    // Input keeps fading in the air until the next landing.
    e.strafe *= 0.98;
    e.forward *= 0.98;
    let speed = mob_acceleration(world, p, e.grounded, 0.1) as f32;
    e.velocity += relative_motion(e.state.yaw, e.strafe, e.forward, speed);
    // MobSlime.playerTouch.
    if size > 1
        && !player.dead
        && f64::from(delta.length() as f32) < 0.6 * f64::from(size)
        && physics::raycast_block(world, head, to_eye, to_eye.length()).is_none()
    {
        let before = player.health;
        let by = Assailant::mob(MobSpecies::Slime, p);
        player.hurt(world.difficulty, size, DamageType::Combat, Some(by));
        if player.health < before {
            effects.attackers.push((e.state.id, MobSpecies::Slime));
            effects.sounds.push(EntitySound {
                key: "mob.slimeattack",
                position: p,
                volume: 1.,
                pitch: (e.rng.next_float() - e.rng.next_float()) * 0.2 + 1.,
            });
        }
    }
    // Only `updateAI` makes a slime jump.
    e.path_controlled = true;
    e.advance(world, e.ext_bounds(), None, false);
    if e.grounded && !was_grounded {
        squish = Some(-0.5);
        // `MobSlime.tick` landing: the item-particle rolls come first, then the
        // landing cue (AUDIO-25) for slimes above size 2, pitch divided by 0.8.
        for _ in 0..size * 8 {
            let angle = e.rng.next_float() * std::f32::consts::TAU;
            let radius = size as f64 * 0.5 * (f64::from(e.rng.next_float()) * 0.5 + 0.5);
            effects.particles.push(crate::sim::ParticleEvent {
                position: e.state.position
                    + DVec3::new(angle.sin().into(), 0., angle.cos().into()) * radius,
                kind: crate::sim::ParticleKind::ItemFragment { item: 16469 },
            });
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
    e.tick_squish(squish);
}
impl Entities {
    pub(crate) fn fluid_events(&mut self) -> impl Iterator<Item = crate::sim::ParticleEvent> + '_ {
        fn events<K>(
            e: &mut Entity<K>,
            bounds: impl FnOnce(&Entity<K>) -> Aabb,
        ) -> impl Iterator<Item = crate::sim::ParticleEvent> {
            let acid = std::mem::take(&mut e.acid_burst).then(|| {
                let b = bounds(e);
                crate::sim::ParticleEvent {
                    position: DVec3::new(e.state.position.x, b.min_y, e.state.position.z),
                    kind: crate::sim::ParticleKind::AcidBurst {
                        width: b.max_x - b.min_x,
                        height: b.max_y - b.min_y,
                    },
                }
            });
            e.water_entry.take().into_iter().chain(acid)
        }
        self.list
            .iter_mut()
            .flat_map(|e| events(e, |e| e.bounds()))
            .chain(
                self.hostiles
                    .iter_mut()
                    .flat_map(|e| events(e, |e| e.bounds())),
            )
            .chain(
                self.extra
                    .iter_mut()
                    .flat_map(|e| events(e, |e| e.ext_bounds())),
            )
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
                        let color = match e.original.get("colour") {
                            Some(Tag::Byte(c)) => *c as u8,
                            _ => 0,
                        };
                        out.push((ParticleKind::Firefly { color }, e.state.position + delta));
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
    // MobFlying.moveEntityWithHeading over 20 ticks, with no AI impulse.
    for (fluid, initial, distance) in [
        (crate::ids::AIR, 0., 0.),
        (crate::ids::AIR, 0.1, 0.942616940837),
        (crate::ids::FLUID_WATER_STILL, 0.1, 0.494235392477),
        (crate::ids::FLUID_LAVA_STILL, 0.1, 0.199999809265),
    ] {
        let start = p + DVec3::Y * 10.;
        for x in 6..=11 {
            for z in 6..=11 {
                for y in 30..=34 {
                    world.set_block(BlockPos { x, y, z }, fluid, 0);
                }
            }
        }
        let mut e = Entity::new(
            1,
            WorldEntityKind::Mob(MobSpecies::FireflyCluster),
            start,
            DVec3::Z * initial,
        );
        for _ in 0..20 {
            tick_flying_mob(&mut e, &world, p);
        }
        assert!((e.state.position - start - DVec3::Z * distance).length() < 1e-9);
    }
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

/// Feet, yaw, pitch and squish of a live pinned client's slimes after `tick`, with
/// `Entity.random` seeded to 1234, and the health of the player they chase.
#[test]
fn slime_chases_like_the_pinned_client() {
    let chase = [
        (
            1,
            40,
            [
                18.822924266153773,
                7.0,
                13.11395048622359,
                113.99814,
                -6.0235443,
                -0.038880005,
            ],
            20,
        ),
        (
            1,
            159,
            [
                9.332372399699551,
                8.252203352512,
                9.5074204479459,
                139.10837,
                2.1864696,
                0.04665601,
            ],
            20,
        ),
        (
            2,
            70,
            [
                15.10368121408553,
                7.0,
                11.985929446633527,
                117.54999,
                -5.8298593,
                -0.10800001,
            ],
            20,
        ),
        (
            2,
            159,
            [
                8.148230771513003,
                7.121296887294278,
                8.678308186666415,
                108.76306,
                -8.707591,
                0.003627972,
            ],
            18,
        ),
        (
            4,
            100,
            [
                12.327212223860318,
                7.495200905402324,
                10.059908402415028,
                112.135956,
                10.881565,
                0.0060466197,
            ],
            20,
        ),
        (
            4,
            159,
            [
                6.652950812622875,
                7.42,
                7.481172954957465,
                113.706696,
                -8.31904,
                0.6,
            ],
            8,
        ),
    ];
    let run = |size: i32, ticks: usize, creative: bool, start: DVec3| {
        let mut world = World::new(5, crate::WorldType::Flat);
        // Slimes sleep while a column within 32 blocks is unloaded.
        for (x, z) in (-4..=4).flat_map(|x| (-4..=4).map(move |z| (x, z))) {
            world.ensure_chunk(crate::ChunkPos { x, z }).unwrap();
        }
        let mut sim = crate::Sim::new(world).unwrap();
        sim.execute_command("/gamerule doMobSpawning false");
        sim.execute_command("/difficulty hard");
        sim.player.set_creative(creative);
        sim.player.position = DVec3::new(8.5, 7., 8.5);
        let kind = WorldEntityKind::Mob(MobSpecies::Slime);
        sim.entities.spawn_extended(kind, start, DVec3::ZERO);
        let e = sim.entities.extra.last_mut().unwrap();
        e.original.insert("Size".into(), Tag::Int(size - 1));
        e.rng = JavaRandom::new(1234);
        for _ in 0..=ticks {
            sim.step(crate::InputFrame::default()).unwrap();
        }
        let e = &sim.entities.extra[0];
        let p = e.state.position;
        let [yaw, pitch] = [e.state.yaw, e.state.head_pitch].map(f64::from);
        let squish = f64::from(e.slime_squish[1]);
        ([p.x, p.y, p.z, yaw, pitch, squish], sim.player.health)
    };
    let near = DVec3::new(20.5, 7.5, 12.5);
    for (size, tick, want, health) in chase {
        let (got, hp) = run(size, tick, false, near);
        assert_eq!(hp, health, "size {size} tick {tick}");
        for (got, want) in got.into_iter().zip(want) {
            assert!((got - want).abs() < 1e-4, "{size} {tick}: {got} {want}");
        }
    }
    // Creative players and those 16 blocks away are never faced, only hopped around.
    for (creative, start) in [(true, near), (false, DVec3::new(28.5, 7.5, 8.5))] {
        let (got, _) = run(4, 40, creative, start);
        assert_eq!(got[4], 0.);
        assert!(got[3] != 0. && got[3].abs() <= 135., "{got:?}");
    }
}
