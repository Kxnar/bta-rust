//! Client-side particle system (BTA `EffectRenderer` + the `EntityFX` family).
//!
//! Particles are simulated at the 20 Hz game tick with BTA's motion rules (gravity
//! per tick, 0.98 air drag, 0.7 ground friction, `maxAge = 8 / (rand * 0.8 + 0.2)`)
//! and handed to the renderer as [`bta_render::Particle`]s, interpolated by the
//! partial tick. A seeded [`JavaRandom`] keeps headless captures deterministic.

mod dispatch;
mod lit;
use bta_core::rng::JavaRandom;
use bta_render::{Particle, ParticleKind};
use bta_world::{Aabb, BlockPos, Direction, World};
use glam::DVec3;
use lit::Lit;

/// `GameSettings.PARTICLES_CAP` default: `ParticleEngine` keeps at most this many
/// particles per layer.
pub(crate) const MAX_PARTICLES: usize = 4000;

#[derive(Clone, Copy, Debug)]
struct Live {
    kind: ParticleKind,
    pos: DVec3,
    prev: DVec3,
    vel: DVec3,
    age: u32,
    max_age: u32,
    size: f32,
    color: [f32; 4],
    /// Blocks per tick squared (BTA `particleGravity * 0.04`).
    gravity: f64,
    collide: bool,
    /// Older `EntityFX` slowed grounded particles to 0.7; BTA's base `Particle`
    /// (block debris and cracks) does not.
    ground_friction: bool,
    motion: Motion,
}

#[derive(Clone, Copy, Debug)]
enum Motion {
    Normal,
    Siphon {
        pos: BlockPos,
        face: Direction,
        phase: f32,
        swirl: f32,
        pull: f32,
    },
    Boiling {
        reverse: bool,
    },
    SnowShovel,
    Portal {
        origin: DVec3,
    },
    Firefly {
        reversed: bool,
        jitter: [f32; 3],
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ParticleQuality {
    None,
    Reduced,
    #[default]
    All,
}

/// Owns every live particle of a session.
pub(crate) struct ParticleSystem {
    // ParticleEngine caps the normal and entity layers independently.
    lit: Vec<Lit>,
    pub(super) time: i64,
    live: Vec<Live>,
    eviction_rng: JavaRandom,
    rng: JavaRandom,
    /// `GameSettings.PARTICLES_CAP`.
    cap: usize,
    quality: ParticleQuality,
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self::new(0x5eed_f00d)
    }
}

impl ParticleSystem {
    pub(crate) fn new(seed: i64) -> Self {
        Self {
            lit: Vec::new(),
            time: 0,
            live: Vec::with_capacity(512),
            eviction_rng: JavaRandom::new(seed),
            rng: JavaRandom::new(seed),
            cap: MAX_PARTICLES,
            quality: ParticleQuality::All,
        }
    }

    pub(crate) fn set_options(&mut self, cap: usize, quality: ParticleQuality) {
        self.cap = cap.max(1);
        self.quality = quality;
        if quality == ParticleQuality::None {
            self.clear();
        }
    }

    pub(crate) fn rain_splash_level(&self, level: f32) -> f32 {
        match self.quality {
            ParticleQuality::None => 0.0,
            ParticleQuality::Reduced => level * 0.5,
            ParticleQuality::All => level,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.live.len() + self.lit.len()
    }

    pub(crate) fn clear(&mut self) {
        self.live.clear();
        self.lit.clear();
    }

    pub(crate) fn rng(&mut self) -> &mut JavaRandom {
        &mut self.rng
    }

    fn rand(&mut self) -> f64 {
        self.rng.next_double()
    }

    /// `(rand - 0.5) * 2 * scale`
    fn spread(&mut self, scale: f64) -> f64 {
        (self.rand() * 2.0 - 1.0) * scale
    }

    fn default_age(&mut self) -> u32 {
        (8.0 / (self.rand() * 0.8 + 0.2)) as u32
    }

    fn ash_mote(&mut self, pos: DVec3, initial: DVec3) {
        let velocity = initial
            + DVec3::new(
                self.spread(f64::from(0.05_f32)),
                -(0.02 + self.rand() * 0.05),
                self.spread(f64::from(0.05_f32)),
            );
        let mut ash = self.base(ParticleKind::AshMote, pos, velocity);
        let gray = 0.2 + self.rng.next_float() * 0.3;
        ash.color = [gray, gray, gray, 1.0];
        ash.size = (self.rng.next_float() * self.rng.next_float() * 6.0 + 1.0) * 0.1;
        ash.max_age = (64.0 / (f64::from(self.rng.next_float()) * 0.8 + 0.2)) as u32 + 2;
        self.push(ash);
    }

    fn push(&mut self, p: Live) {
        if self.quality == ParticleQuality::None {
            return;
        }
        // ParticleEngine.add evicts exactly one existing particle from this
        // layer, even if the user just lowered the cap below the live count.
        if self.live.len() >= self.cap {
            let victim = self.eviction_rng.next_int_bounded(self.live.len() as i32);
            self.live.remove(victim as usize);
        }
        self.live.push(p);
    }

    fn base(&mut self, kind: ParticleKind, pos: DVec3, vel: DVec3) -> Live {
        // EntityFX: particleScale = (rand * 0.5 + 0.5) * 2, drawn at 0.1 * scale.
        let size = ((self.rand() * 0.5 + 0.5) * 2.0 * 0.1) as f32;
        let max_age = self.default_age().max(1);
        Live {
            kind,
            pos,
            prev: pos,
            vel,
            age: 0,
            max_age,
            size,
            color: [1.0; 4],
            gravity: 0.0,
            collide: true,
            ground_friction: true,
            motion: Motion::Normal,
        }
    }

    /// `Particle(world, x, y, z, xa, ya, za)`: random jitter around the requested
    /// velocity, normalised to `0.4 * (rand + rand + 1) * 0.15`, plus 0.1 upwards.
    fn jittered(&mut self, vel: DVec3) -> DVec3 {
        let mut v = vel + DVec3::new(self.spread(0.4), self.spread(0.4), self.spread(0.4));
        let speed = (self.rand() + self.rand() + 1.0) * 0.15;
        let len = v.length();
        if len > 1e-9 {
            v = v / len * speed * 0.4;
        }
        v.y += 0.1;
        v
    }

    /// `ParticleBlockBreaking` shared setup: grey tint, half size, base `Particle`
    /// lifetime `4 / (rand * 0.9 + 0.1)` (alive while `age++ < lifetime`, one tick
    /// more than `tick`'s `age >= max_age` cut) and no ground friction.
    fn block_fragment(
        &mut self,
        (block, meta, face): (u16, u8, Direction),
        p: DVec3,
        vel: DVec3,
        tint: u32,
    ) -> Live {
        let uv_offset = self.rng.next_float() * 0.75;
        let mut l = self.base(
            ParticleKind::BlockBreak {
                block,
                meta,
                face,
                uv_offset,
            },
            p,
            vel,
        );
        l.gravity = 0.04;
        l.size *= 0.5;
        for (channel, shift) in l.color.iter_mut().zip([16, 8, 0]) {
            *channel = f32::from(((tint >> shift) & 255) as u8) / 255.0 * 0.6;
        }
        l.max_age = (4.0 / (self.rand() * 0.9 + 0.1)) as u32 + 1;
        l.ground_friction = false;
        l
    }

    /// `ParticleEngine.destroy` emits a 2³ or 4³ debris grid.
    pub(crate) fn block_destroyed(&mut self, pos: BlockPos, block: u16, meta: u8, tints: [u32; 6]) {
        let count = match self.quality {
            ParticleQuality::None => return,
            ParticleQuality::Reduced => 2,
            ParticleQuality::All => 4,
        };
        let base = DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64);
        for i in 0..count {
            for j in 0..count {
                for k in 0..count {
                    let off = (DVec3::new(f64::from(i), f64::from(j), f64::from(k)) + 0.5)
                        / f64::from(count);
                    let p = base + off;
                    let vel = self.jittered(off - DVec3::splat(0.5));
                    let face = Direction::ALL[self.rng.next_int_bounded(6) as usize];
                    let l = self.block_fragment((block, meta, face), p, vel, tints[face as usize]);
                    self.push(l);
                }
            }
        }
    }

    /// `ParticleEngine.crack`: one fragment 0.1 off the struck face of the block's
    /// shape `bounds` (world space), at power 0.2 and scale 0.6.
    pub(crate) fn block_hit(
        &mut self,
        bounds: Aabb,
        block: u16,
        meta: u8,
        face: Direction,
        tint: u32,
    ) {
        const R: f64 = 0.1;
        let min = DVec3::new(bounds.min_x, bounds.min_y, bounds.min_z);
        let max = DVec3::new(bounds.max_x, bounds.max_y, bounds.max_z);
        let mut p = DVec3::ZERO;
        for axis in 0..3 {
            p[axis] = min[axis] + self.rand() * (max[axis] - min[axis] - R * 2.0) + R;
        }
        match face {
            Direction::Down => p.y = min.y - R,
            Direction::Up => p.y = max.y + R,
            Direction::North => p.z = min.z - R,
            Direction::South => p.z = max.z + R,
            Direction::West => p.x = min.x - R,
            Direction::East => p.x = max.x + R,
        }
        // setPower(0.2) keeps the constructor's +0.1 lift.
        let v = self.jittered(DVec3::ZERO);
        let vel = DVec3::new(v.x * 0.2, (v.y - 0.1) * 0.2 + 0.1, v.z * 0.2);
        let mut l = self.block_fragment((block, meta, face), p, vel, tint);
        l.size *= 0.6;
        self.push(l);
    }

    /// `ParticleFlame`: slow drift, shrinks over its life.
    pub(crate) fn flame(&mut self, p: DVec3) {
        self.flame_with_velocity(p, DVec3::ZERO);
    }

    fn flame_with_velocity(&mut self, p: DVec3, velocity: DVec3) {
        self.typed_flame(p, velocity, ParticleKind::Flame);
    }

    fn typed_flame(&mut self, p: DVec3, velocity: DVec3, kind: ParticleKind) {
        let vel = self.jittered(velocity) * 0.01 + velocity;
        let mut flame = self.base(kind, p, vel);
        for axis in 0..3 {
            flame.pos[axis] += f64::from((self.rng.next_float() - self.rng.next_float()) * 0.05);
        }
        flame.max_age = (8.0 / (self.rand() * 0.8 + 0.2)) as u32 + 4;
        flame.collide = false;
        self.push(flame);
    }

    /// `ParticleSmoke` (`scale` 1 = small, 2.5 = large).
    pub(crate) fn smoke(&mut self, p: DVec3, scale: f32) {
        self.spawn_smoke(p, DVec3::ZERO, scale, false, false);
    }

    fn vent_smoke(&mut self, p: DVec3, lift: f64, large: bool, bright: bool) {
        self.spawn_smoke(
            p,
            DVec3::Y * lift,
            if large { 2.5 } else { 1. },
            large,
            bright,
        );
    }

    fn spawn_smoke(&mut self, p: DVec3, initial: DVec3, scale: f32, vent: bool, bright: bool) {
        let velocity = self.jittered(DVec3::ZERO) * 0.1 + initial;
        let kind = if scale > 1.5 {
            ParticleKind::LargeSmoke
        } else {
            ParticleKind::Smoke
        };
        let mut smoke = self.base(kind, p, velocity);
        let gray = if bright {
            1. - self.rand() * 0.2
        } else {
            self.rand() * 0.3
        } as f32;
        smoke.color = [gray, gray, gray, 1.];
        smoke.size *= if vent { scale } else { 0.75 * scale };
        // ParticleSmoke and ParticleVentSmoke truncate both factors separately.
        let lifetime = if vent { 20. } else { 8. };
        smoke.max_age = (lifetime / (self.rand() * 0.8 + 0.2)) as u32 * scale as u32;
        smoke.gravity = -0.004;
        self.push(smoke);
    }

    /// BlockLogicEmber.animationTick draws both offsets even under a solid cover.
    pub(crate) fn ember(&mut self, world: &World, pos: BlockPos) {
        let x = f64::from(pos.x) + self.rand();
        let z = f64::from(pos.z) + self.rand();
        let above = pos.offset(Direction::Up);
        let mut y = f64::from(pos.y) + 1.1;
        match world.block(above) {
            0 => {}
            723 => y += f64::from((world.meta(above) & 7) + 1) * 0.125,
            _ => return,
        }
        let smoke = DVec3::new(x, y + 0.3, z);
        if self.rng.next_int_bounded(3) == 0 {
            self.flame_with_velocity(DVec3::new(x, y, z), DVec3::Y * f64::from(0.01_f32));
            for lift in [0.02_f32, 0.01] {
                self.spawn_smoke(smoke, DVec3::Y * f64::from(lift), 2.5, false, false);
            }
        }
        self.spawn_smoke(smoke, DVec3::Y * f64::from(0.015_f32), 2.5, false, false);
    }

    pub(crate) fn vent_plume(&mut self, p: DVec3, charged: bool) {
        self.vent_smoke(p, 0.005, true, true);
        if charged {
            for _ in 0..4 {
                self.vent_smoke(p, 0.005, true, false);
                let offset = DVec3::new(
                    f64::from(self.rng.next_float()) - 0.5,
                    0.,
                    f64::from(self.rng.next_float()) - 0.5,
                );
                self.vent_smoke(p + offset, 0.005, false, true);
            }
        }
    }

    pub(crate) fn redstone_dust(&mut self, pos: DVec3) {
        self.dust(pos, 10);
    }
    fn dust(&mut self, pos: DVec3, power: u8) {
        let velocity = self.jittered(DVec3::ZERO) * 0.1;
        let mut dust = self.base(
            ParticleKind::RedstoneDust { stage: 7, power },
            pos,
            velocity,
        );
        let tint = 0.6 + self.rand() as f32 * 0.4;
        for channel in &mut dust.color[..3] {
            *channel = (0.8 + (self.rand() * 0.2) as f32) * tint;
        }
        dust.size *= 0.75;
        self.push(dust);
    }

    pub(crate) fn rain_splash(&mut self, p: DVec3) {
        self.water_drop(p, 0.06, DVec3::ZERO);
    }

    pub(crate) fn splash(&mut self, p: DVec3) {
        self.water_drop(p, 0.04, DVec3::ZERO);
    }

    /// ParticleSplash inherits ParticleWaterDrop's sprite and initial motion.
    fn water_drop(&mut self, p: DVec3, gravity: f64, velocity: DVec3) {
        let stage = self.rng.next_int_bounded(4) as u8;
        let mut vel = self.jittered(DVec3::ZERO) * 0.3;
        vel.y = self.rand() * 0.2 + 0.1;
        if velocity.y == 0. && (velocity.x != 0. || velocity.z != 0.) {
            vel = velocity + DVec3::Y * 0.1;
        }
        let mut drop = self.base(ParticleKind::Splash { stage }, p, vel);
        drop.gravity = gravity;
        drop.max_age += 1;
        self.push(drop);
    }

    /// `ParticleBubble`: rises and pops at the water surface.
    pub(crate) fn bubble(&mut self, p: DVec3) {
        self.bubble_with_velocity(p, DVec3::ZERO);
    }

    fn bubble_with_velocity(&mut self, p: DVec3, initial: DVec3) {
        let mut bubble = self.base(ParticleKind::Bubble, p, DVec3::ZERO);
        let spread = f64::from(0.02_f32);
        bubble.vel = initial * 0.2
            + DVec3::new(
                self.spread(spread),
                self.spread(spread),
                self.spread(spread),
            );
        bubble.gravity = -0.002;
        bubble.size *= self.rng.next_float() * 0.6 + 0.2;
        self.push(bubble);
    }

    /// BlockLogicPortal.animationTick chooses a face and sends the particle out along its normal.
    pub(crate) fn portal(&mut self, center: DVec3, meta: u8) {
        let mut origin = center
            + DVec3::from_array(std::array::from_fn(|_| {
                f64::from(self.rng.next_float()) - 0.5
            }));
        let side = f64::from(self.rng.next_int_bounded(2) * 2 - 1);
        let mut offset = DVec3::from_array(std::array::from_fn(|_| self.spread(0.25)));
        let axis = if meta & 1 == 0 { 2 } else { 0 };
        origin[axis] = center[axis] + side * 0.25;
        offset[axis] = f64::from(self.rng.next_float()) * 2.0 * side;
        let dye = if meta & 8 == 0 { 10 } else { meta >> 4 };
        self.portal_at(origin, offset, dye);
    }
    fn portal_at(&mut self, origin: DVec3, offset: DVec3, dye: u8) {
        let stage = self.rng.next_int_bounded(8) as u8;
        let mut l = self.base(ParticleKind::Portal { dye, stage }, origin, offset);
        let tint = self.rng.next_float() * 0.6 + 0.4;
        l.color = [tint, tint, tint, 1.0];
        l.size = (self.rng.next_float() * 0.2 + 0.5) * 0.1;
        l.max_age = (self.rand() * 10.0) as u32 + 40;
        l.motion = Motion::Portal { origin };
        self.push(l);
    }

    pub(crate) fn lava_spark(&mut self, p: DVec3) {
        let mut l = self.base(ParticleKind::LavaSpark, p, DVec3::ZERO);
        l.vel = self.jittered(DVec3::ZERO) * 0.8;
        l.vel.y = self.rand() * 0.4 + 0.05;
        l.size *= self.rng.next_float() * 2. + 0.2;
        l.gravity = 0.03;
        l.max_age = (16.0 / (self.rand() * 0.8 + 0.2)) as u32;
        self.push(l);
    }

    /// `ParticleCrit` (critical hit) burst.
    pub(crate) fn crit(&mut self, p: DVec3) {
        for _ in 0..16 {
            let v = DVec3::new(self.spread(1.0), self.spread(1.0), self.spread(1.0));
            if v.length_squared() > 1.0 {
                continue;
            }
            let mut l = self.base(ParticleKind::Crit, p + v * 0.5, v * 0.3);
            l.gravity = 0.02;
            l.size *= 0.75;
            l.max_age = (6.0 / (self.rand() * 0.8 + 0.6)) as u32;
            self.push(l);
        }
    }

    /// `ParticleHeart`: floats upwards.
    pub(crate) fn heart(&mut self, p: DVec3) {
        let mut l = self.base(ParticleKind::Heart, p, DVec3::ZERO);
        l.vel = self.jittered(DVec3::ZERO) * 0.01 + DVec3::Y * 0.1;
        l.size *= 1.5;
        l.gravity = 0.0;
        l.collide = false;
        l.max_age = 17;
        self.push(l);
    }

    pub(crate) fn slime_chunk(&mut self, pos: DVec3) {
        let uv = [self.rand() as f32 * 0.75; 2];
        let velocity = self.jittered(DVec3::ZERO);
        let mut p = self.base(ParticleKind::SlimeChunk { uv }, pos, velocity);
        p.gravity = 0.08;
        p.size *= 0.5;
        p.max_age = 51;
        p.ground_friction = false;
        self.push(p);
    }

    pub(crate) fn firefly(&mut self, p: DVec3, color: u8) {
        self.firefly_with_velocity(p, color, DVec3::ZERO);
    }
    fn firefly_with_velocity(&mut self, p: DVec3, color: u8, v: DVec3) {
        let mut l = self.base(ParticleKind::Firefly, p, DVec3::splat(0.01) + v);
        let [r, g, b] = match color {
            1 => [1., 0.9, 0.58],
            2 => [0.67, 1., 0.99],
            3 => [1., 0.25, 0.25],
            _ => [0.7, 0.95, 0.35],
        };
        l.color = [r, g, b, 1.];
        l.size = 0.2;
        l.max_age = 24 + self.rng.next_int_bounded(6) as u32;
        l.motion = Motion::Firefly {
            reversed: self.rng.next_int_bounded(2) == 0,
            jitter: std::array::from_fn(|_| self.rng.next_float() * 0.06 - 0.03),
        };
        self.push(l);
    }

    /// `ParticleExplode` cloud of an `Explosion` (`doExplosionB`): bright puffs and
    /// large smoke scattered over the blast radius.
    pub(crate) fn explosion(&mut self, center: DVec3) {
        for _ in 0..16 {
            let off = DVec3::new(self.spread(2.0), self.spread(2.0), self.spread(2.0));
            let p = center + off;
            let mut l = self.base(ParticleKind::Explosion, p, DVec3::ZERO);
            l.vel = off.normalize_or_zero() * (0.5 / (off.length() + 0.1)) * self.rand() * 0.2;
            let gray = (self.rand() * 0.3 + 0.7) as f32;
            l.color = [gray, gray, gray, 1.0];
            l.size = ((self.rand() * self.rand() * 6. + 1.) * 0.1) as f32;
            l.max_age = (16.0 / (self.rand() * 0.8 + 0.2)) as u32 + 3;
            l.gravity = -0.004;
            l.collide = false;
            self.push(l);
            self.smoke(p, 2.5);
        }
    }

    /// `ParticleNote`: a coloured note rising off a note block (`pitch` 0..24).
    pub(crate) fn note(&mut self, p: DVec3, pitch: u8) {
        self.note_with_velocity(p, pitch, DVec3::ZERO);
    }
    fn note_with_velocity(&mut self, p: DVec3, pitch: u8, v: DVec3) {
        let mut l = self.base(ParticleKind::Note, p, DVec3::ZERO);
        let t = f32::from(pitch) / 24.0;
        let c = |o: f32| ((t + o) * std::f32::consts::TAU).sin() * 0.65 + 0.35;
        l.color = [
            c(0.0).max(0.0),
            c(1.0 / 3.0).max(0.0),
            c(2.0 / 3.0).max(0.0),
            1.0,
        ];
        l.vel = self.jittered(v) * 0.01 + DVec3::Y * 0.2;
        l.size *= 0.75 * 2.0;
        l.max_age = 7;
        l.collide = false;
        self.push(l);
    }

    /// A snowflake drifting down from above the camera (snow weather).
    pub(crate) fn snowflake(&mut self, p: DVec3) {
        let mut l = self.base(ParticleKind::Snowflake, p, DVec3::ZERO);
        l.vel = DVec3::new(
            self.spread(0.02),
            -0.12 - self.rand() * 0.06,
            self.spread(0.02),
        );
        l.gravity = 0.0;
        l.size = ((self.rand() * 0.5 + 0.5) * 0.12) as f32;
        l.max_age = 60 + self.rng.next_int_bounded(40) as u32;
        self.push(l);
    }

    /// Spawn the client particles for one `bta_world` world particle event.
    pub(crate) fn world_event(&mut self, e: &bta_world::sim::ParticleEvent) {
        use bta_world::sim::ParticleKind as K;
        let p = e.position;
        match e.kind {
            K::BlockBreak { .. } => {}
            K::VentSmoke { lift } => self.vent_smoke(p, lift, true, true),
            K::VentFlame { velocity } => {
                self.flame_with_velocity(p, velocity);
            }
            K::Flame => self.flame(p),
            K::Smoke => self.smoke(p, 1.0),
            K::DirectionalSmoke { velocity } => self.spawn_smoke(p, velocity, 1., false, false),
            K::LargeSmoke => self.smoke(p, 2.5),
            K::RedstoneDust => self.redstone_dust(p),
            K::AshMote => self.ash_mote(p, DVec3::ZERO),
            K::Explosion => self.explosion(p),
            K::DeathPuff { velocity } => {
                let mut puff = self.base(ParticleKind::DeathPuff, p, velocity);
                puff.vel += DVec3::new(self.spread(0.05), self.spread(0.05), self.spread(0.05));
                let gray = (self.rand() * 0.3 + 0.7) as f32;
                puff.color = [gray, gray, gray, 1.];
                puff.size = ((self.rand() * self.rand() * 6. + 1.) * 0.1) as f32;
                puff.max_age = (16. / (self.rand() * 0.8 + 0.2)) as u32 + 3;
                puff.gravity = -0.004;
                self.push(puff);
            }
            K::FishingBubble { velocity } => self.bubble_with_velocity(p, velocity),
            K::FishingSplash { velocity } => self.water_drop(p, 0.04, velocity),
            K::Splash => {
                for _ in 0..8 {
                    let q = p + DVec3::new(self.spread(0.5), 0.0, self.spread(0.5));
                    self.splash(q);
                }
            }
            K::WaterEntry { width, .. } => {
                for _ in 0..(1.0 + width * 20.0).ceil() as u32 {
                    let radius = f64::from(width);
                    let bubble = p + DVec3::new(self.spread(radius), -0.15, self.spread(radius));
                    let splash = p + DVec3::new(self.spread(radius), 0.0, self.spread(radius));
                    self.bubble(bubble);
                    self.splash(splash);
                }
            }
            K::Rubyglass { face } => self.rubyglass(p, face),
            K::ArrowTrail { velocity } => self.puff(p, velocity, "arrowtrail", 0),
            K::ItemFragment { item } => self.item(p, item),
            K::VentTrail { velocity } => self.spawn_smoke(
                p,
                DVec3::new(velocity.x, velocity.y, velocity.x),
                2.5,
                true,
                false,
            ),
            K::AcidBurst { width, height } => {
                for _ in 0..6 {
                    let q = p + DVec3::new(
                        self.spread(width * 0.5),
                        self.rand() * height,
                        self.spread(width * 0.5),
                    );
                    self.boiling(q, DVec3::Y * 0.02, true);
                }
            }
            K::Portal => self.portal(p, 0),
            K::Heart => {
                for _ in 0..7 {
                    let q = p + DVec3::new(self.spread(0.5), self.rand() * 0.5, self.spread(0.5));
                    self.heart(q);
                }
            }
            K::Crit => self.crit(p),
            K::Note { pitch, .. } => self.note(p, pitch),
            K::Firefly { color } => self.firefly(p, color),
        }
    }

    /// Advance every particle one game tick.
    pub(crate) fn tick(&mut self, world: &World) {
        let solid = |p: DVec3| {
            let id = world.block(BlockPos::from_coords(p.to_array()));
            id != 0 && world.blocks.is_collidable(id) && !world.blocks.is_liquid(id)
        };
        self.tick_lit();
        let mut pops = Vec::new();
        let mut trails = Vec::new();
        self.live.retain_mut(|l| {
            l.prev = l.pos;
            l.age += 1;
            if let Motion::Siphon {
                pos,
                face,
                phase,
                swirl,
                pull,
            } = l.motion
            {
                let center =
                    DVec3::new(pos.x.into(), pos.y.into(), pos.z.into()) + DVec3::splat(0.5);
                let (x, y, z) = face.normal();
                let normal = DVec3::new(x.into(), y.into(), z.into());
                let wander =
                    (f64::from(l.age - 1) * 0.15 + f64::from(phase) * std::f64::consts::TAU).sin()
                        * 0.1;
                l.pos += bta_world::entities::siphon_velocity(
                    center,
                    normal,
                    l.pos,
                    wander,
                    0.8 + f64::from(swirl) * 0.4,
                    0.85 + f64::from(pull) * 0.3,
                );
                return l.age <= l.max_age
                    && center.distance_squared(l.pos) >= 0.35 * 0.35
                    && matches!(
                        world.block(BlockPos::from_coords(l.pos.to_array())),
                        270 | 271
                    );
            }
            match l.kind {
                ParticleKind::Boiling { acid, .. } => {
                    let Motion::Boiling { reverse } = l.motion else {
                        unreachable!()
                    };
                    let cell =
                        BlockPos::from_coords(if acid { l.pos.trunc() } else { l.pos }.to_array());
                    let inside = if acid {
                        matches!(world.block(cell), 1062 | 1063)
                    } else {
                        matches!(world.block(cell), 270 | 271)
                    };
                    if inside {
                        let angle = (l.age % 101) as f32 * 0.95;
                        let d = if reverse { -30. } else { 30. };
                        l.vel =
                            DVec3::new(f64::from(angle.sin() / d), 0.2, f64::from(angle.cos() / d));
                    } else {
                        l.vel.y = l.vel.y.clamp(-0.05, if acid { 0.05 } else { 0.005 });
                        l.max_age = l.max_age.min(l.age + 7);
                    }
                    move_particle(l, world);
                    l.vel *= 0.85;
                    if l.max_age == l.age + 5 {
                        l.kind = ParticleKind::Boiling {
                            acid,
                            popping: true,
                        };
                        pops.push((l.pos, acid));
                    }
                    return l.age <= l.max_age;
                }
                ParticleKind::Drip { .. } => {
                    if l.age >= l.max_age / 4 {
                        l.vel.y -= 0.02;
                        move_particle(l, world);
                    }
                    return l.age <= l.max_age;
                }
                ParticleKind::Leaf { .. } => {
                    let [dir, power] = world.wind_at(self.time, l.pos);
                    let (sin, cos) = (f64::from(dir) * std::f64::consts::TAU).sin_cos();
                    if l.age == 1 || l.vel.y != 0. {
                        l.vel += DVec3::new(cos, 0., sin) * f64::from(power * 0.01);
                    }
                    l.vel.y -= 0.005;
                    move_particle(l, world);
                    l.vel *= 0.98;
                    return l.age <= l.max_age;
                }
                ParticleKind::ItemFragment { .. } => {
                    l.vel.y -= l.gravity;
                    move_particle(l, world);
                    l.vel *= 0.98;
                    return l.age <= l.max_age;
                }
                _ => {}
            }
            if l.kind == ParticleKind::LavaSpark
                && self.rng.next_float() > l.age as f32 / l.max_age as f32
            {
                trails.push((l.pos, l.vel));
            }
            if l.kind == ParticleKind::AshMote {
                if l.age > l.max_age {
                    return false;
                }
                move_particle(l, world);
                l.vel.x *= 0.9;
                l.vel.z *= 0.9;
                return true;
            }
            if l.kind == ParticleKind::Bubble {
                l.vel.y -= l.gravity;
                move_particle(l, world);
                l.vel *= 0.85;
                let block = world.block(BlockPos::from_coords(l.pos.to_array()));
                return l.age <= l.max_age
                    && matches!(
                        block,
                        bta_world::ids::FLUID_WATER_FLOWING | bta_world::ids::FLUID_WATER_STILL
                    );
            }
            if matches!(
                l.kind,
                ParticleKind::Puff { .. }
                    | ParticleKind::RedstoneDust { .. }
                    | ParticleKind::Smoke
                    | ParticleKind::LargeSmoke
            ) {
                if l.age > l.max_age {
                    return false;
                }
                l.vel.y -= l.gravity;
                move_particle(l, world);
                if matches!(l.motion, Motion::SnowShovel) {
                    l.vel *= 0.99;
                    return true;
                }
                if l.pos.y == l.prev.y {
                    l.vel.x *= 1.1;
                    l.vel.z *= 1.1;
                }
                l.vel *= 0.96;
                return true;
            }
            match l.motion {
                Motion::Portal { origin } => {
                    let t = (l.age - 1) as f32 / l.max_age as f32;
                    let k = 1.0 - (-t + t * t * 2.0);
                    l.pos = origin + l.vel * f64::from(k) + DVec3::Y * f64::from(1.0 - t);
                    return l.age <= l.max_age;
                }
                Motion::Firefly { reversed, .. } => {
                    if l.age > l.max_age && firefly_brightness(l.age) < 0.01 {
                        return false;
                    }
                    let angle = l.age as f32 * 0.15;
                    l.vel.x = f64::from(angle.sin() / 60.);
                    l.vel.z = f64::from(angle.cos() / 60.);
                    if reversed {
                        l.vel = -l.vel;
                    }
                    move_particle(l, world);
                    return true;
                }
                Motion::Normal
                | Motion::SnowShovel
                | Motion::Boiling { .. }
                | Motion::Siphon { .. } => {}
            }
            if l.age >= l.max_age {
                return false;
            }
            l.vel.y -= l.gravity;
            let next = l.pos + l.vel;
            if l.collide && solid(next) {
                // Stop on the face that was crossed, like Entity.moveEntity.
                let mut p = l.pos;
                for axis in [1, 0, 2] {
                    let mut trial = p;
                    trial[axis] = next[axis];
                    if solid(trial) {
                        l.vel[axis] = 0.0;
                        if axis == 1 && l.ground_friction {
                            l.vel.x *= 0.7;
                            l.vel.z *= 0.7;
                        }
                        if axis == 1
                            && matches!(l.kind, ParticleKind::Splash { .. })
                            && self.rng.next_double() < 0.5
                        {
                            return false;
                        }
                    } else {
                        p = trial;
                    }
                }
                l.pos = p;
            } else {
                l.pos = next;
            }
            l.vel *= match l.kind {
                ParticleKind::DeathPuff | ParticleKind::Explosion => 0.9,
                ParticleKind::Heart => 0.86,
                ParticleKind::Note => 0.66,
                ParticleKind::LavaSpark => 0.999,
                ParticleKind::Flame | ParticleKind::BlueFlame | ParticleKind::SoulFlame => 0.96,
                _ => 0.98,
            };
            true
        });
        for (pos, acid) in pops {
            if acid {
                self.puff(pos, DVec3::ZERO, "arrowtrail", 1)
            } else {
                self.spawn_smoke(pos, DVec3::ZERO, 1., false, true)
            }
        }
        for (pos, velocity) in trails {
            self.spawn_smoke(pos, velocity, 1., false, false);
        }
    }

    /// Renderer particles interpolated to `partial` (0..=1).
    pub(crate) fn render(&self, partial: f32) -> Vec<Particle> {
        let t = f64::from(partial.clamp(0.0, 1.0));
        self.live
            .iter()
            .filter_map(|l| {
                let kind = if let ParticleKind::RedstoneDust { power, .. } = l.kind {
                    if l.age == 0 {
                        return None;
                    }
                    ParticleKind::RedstoneDust {
                        stage: (7 - l.age * 7 / l.max_age) as u8,
                        power,
                    }
                } else {
                    l.kind
                };
                let age = ((l.age as f32 + partial) / l.max_age.max(1) as f32).clamp(0.0, 1.0);
                let size = match l.kind {
                    ParticleKind::Drip { .. } => {
                        l.size * (l.age.min(l.max_age / 4 - 1) as f32 / (l.max_age / 4) as f32)
                    }
                    ParticleKind::Portal { .. } => l.size * (1. - (1. - age).powi(2)),
                    ParticleKind::LavaSpark => l.size * (1. - age * age),
                    // Flames shrink: scale * (1 - age^2 * 0.5).
                    ParticleKind::Flame | ParticleKind::BlueFlame | ParticleKind::SoulFlame => {
                        l.size * (1.0 - age * age * 0.5)
                    }
                    // Smoke and redstone dust grow during the opening fraction.
                    ParticleKind::Puff { .. }
                    | ParticleKind::Heart
                    | ParticleKind::Note
                    | ParticleKind::Smoke
                    | ParticleKind::LargeSmoke
                    | ParticleKind::RedstoneDust { .. } => l.size * (age * 32.0).clamp(0.0, 1.0),
                    _ => l.size,
                };
                let mut color = l.color;

                if let Motion::Firefly { jitter, .. } = l.motion {
                    let pulse = firefly_brightness(l.age) * 2. - 1.;
                    for (i, min) in [96. / 255., 54. / 255., 0.].into_iter().enumerate() {
                        let mid = color[i];
                        let span = if pulse < 0. {
                            mid - min
                        } else {
                            (1. - mid).min(0.25)
                        };
                        color[i] = mid + pulse * span + jitter[i];
                    }
                }
                Some(Particle {
                    kind,
                    pos: l.prev.lerp(l.pos, t),
                    age,
                    size,
                    color,
                })
            })
            .chain(self.lit_particles(partial))
            .collect()
    }
}

fn firefly_brightness(age: u32) -> f32 {
    ((f64::from(age) * 0.25).sin() + 1.) as f32 * 0.5
}

fn move_particle(particle: &mut Live, world: &World) {
    let delta = particle.vel;
    for axis in [1, 0, 2] {
        let motion = delta[axis];
        if motion == 0.0 {
            continue;
        }
        let mut target = particle.pos;
        target[axis] += motion;
        let block = BlockPos::from_coords(target.to_array());
        if matches!(particle.kind, ParticleKind::Leaf { .. })
            && matches!(world.block(block), 290..=300)
        {
            particle.pos = target;
            continue;
        }
        let hit = bta_world::physics::collision_boxes(world, block)
            .into_iter()
            .find_map(|b| {
                let min = [b.min_x, b.min_y, b.min_z];
                let max = [b.max_x, b.max_y, b.max_z];
                let from = particle.pos[axis];
                let to = target[axis];
                let crosses_face = (0..3)
                    .filter(|&i| i != axis)
                    .all(|i| min[i] <= target[i] && target[i] <= max[i]);
                if !crosses_face {
                    return None;
                }
                if motion < 0.0 && from >= max[axis] && to <= max[axis] {
                    Some(max[axis] + 0.001)
                } else if motion > 0.0 && from <= min[axis] && to >= min[axis] {
                    Some(min[axis] - 0.001)
                } else {
                    None
                }
            });
        if let Some(face) = hit {
            target[axis] = face;
            if axis == 1 {
                if motion < 0.0 {
                    particle.vel = DVec3::ZERO;
                } else {
                    particle.vel.y = 0.0;
                }
            } else {
                particle.vel[axis] *= -0.3;
            }
        }
        particle.pos = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_physics_ash_smoke_bubbles_and_vents() {
        {
            let mut world = World::new(71_921, bta_world::WorldType::Empty);
            world
                .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
                .unwrap();
            world.set_block(BlockPos { x: 8, y: 10, z: 8 }, bta_world::ids::STONE, 0);
            world.set_block(BlockPos { x: 9, y: 13, z: 8 }, bta_world::ids::STONE, 0);
            for (from, velocity, position, after) in [
                (
                    [8.5, 17.0, 8.5],
                    [0.05, -0.06, 0.01],
                    [8.82566077995, 16.4, 8.56513215599],
                    [0.017433922005, -0.06, 0.003486784401],
                ),
                (
                    [8.5, 11.1, 8.5],
                    [0.05, -0.06, 0.01],
                    [8.595, 11.001, 8.519],
                    [0.0, 0.0, 0.0],
                ),
                (
                    [8.96, 13.7, 8.5],
                    [0.05, -0.02, 0.01],
                    [8.916301766015, 13.5, 8.56513215599],
                    [-0.0052301766015, -0.02, 0.003486784401],
                ),
            ] {
                let mut system = ParticleSystem::new(1);
                let mut mote = system.base(
                    ParticleKind::AshMote,
                    DVec3::from(from),
                    DVec3::from(velocity),
                );
                mote.max_age = 66;
                system.live.push(mote);
                for _ in 0..10 {
                    system.tick(&world);
                }
                let result = system.live[0];
                assert!(result.pos.distance(DVec3::from(position)) < 1e-12);
                assert!(result.vel.distance(DVec3::from(after)) < 1e-12);
            }
        }
        {
            use bta_world::ids::{FLUID_LAVA_STILL, FLUID_WATER_FLOWING, FLUID_WATER_STILL};
            let mut world = World::new(534, WorldType::Empty);
            world
                .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
                .unwrap();
            world.set_block(BlockPos { x: 8, y: 20, z: 8 }, FLUID_WATER_STILL, 0);
            for (above, alive) in [
                (0, false),
                (FLUID_LAVA_STILL, false),
                (1063, false),
                (FLUID_WATER_FLOWING, true),
                (FLUID_WATER_STILL, true),
            ] {
                world.set_block(BlockPos { x: 8, y: 21, z: 8 }, above, 0);
                let mut ps = ParticleSystem::new(0);
                ps.bubble(DVec3::new(8.5, 20.95, 8.5));
                ps.live[0].vel = DVec3::Y * 0.05;
                ps.tick(&world);
                assert_eq!(ps.len(), usize::from(alive), "above={above}");
                if alive {
                    assert!((ps.live[0].pos.y - 21.002).abs() < 1e-12);
                    assert!((ps.live[0].vel.y - 0.0442).abs() < 1e-12);
                }
            }
        }
        {
            let mut world = World::new(534, WorldType::Empty);
            world
                .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
                .unwrap();
            world.set_block(
                BlockPos { x: 8, y: 100, z: 8 },
                bta_world::ids::FLUID_WATER_STILL,
                0,
            );
            let mut ps = ParticleSystem::new(0);
            let pos = DVec3::new(8.5, 100., 8.5);
            ps.bubble(pos);
            ps.smoke(pos, 1.);
            ps.smoke(pos, 2.5);
            for p in &mut ps.live {
                p.max_age = 2;
                p.vel = DVec3::Y * 0.05;
            }
            ps.tick(&world);
            ps.tick(&world);
            assert_eq!(ps.len(), 3);
            for (p, (y, vy)) in ps.live.iter().zip([
                (100.0982, 0.03927),
                (100.10984, 0.0536064),
                (100.10984, 0.0536064),
            ]) {
                assert!((p.pos.y - y).abs() < 1e-12);
                assert!((p.vel.y - vy).abs() < 1e-12);
            }
            ps.tick(&world);
            assert_eq!(ps.len(), 0);
        }
        {
            use bta_world::sim::{ParticleEvent, ParticleKind as K};
            let mut ps = ParticleSystem::new(0);
            let mut large = ParticleSystem::new(0);
            for _ in 0..1024 {
                ps.smoke(DVec3::ZERO, 1.);
                large.smoke(DVec3::ZERO, 2.5);
                let small = ps.live.last().unwrap();
                let big = large.live.last().unwrap();
                assert_eq!(big.max_age, 2 * small.max_age);
                assert!((16..=78).contains(&big.max_age));
            }
            let velocity = DVec3::new(-0.3, 0.05, 0.1);
            ps.world_event(&ParticleEvent {
                position: DVec3::ZERO,
                kind: K::DirectionalSmoke { velocity },
            });
            large.smoke(DVec3::ZERO, 1.);
            let directed = ps.live.last().unwrap();
            let still = large.live.last().unwrap();
            assert_eq!(directed.kind, ParticleKind::Smoke);
            assert_eq!(directed.vel, still.vel + velocity);
        }
        {
            use bta_world::sim::{ParticleEvent, ParticleKind as K};
            let mut ps = ParticleSystem::new(5);
            let velocity = DVec3::new(0.2, 0.5, -0.15);
            for kind in [K::VentSmoke { lift: 0.75 }, K::VentFlame { velocity }] {
                ps.world_event(&ParticleEvent {
                    kind,
                    position: DVec3::ZERO,
                });
            }
            let smoke = &ps.live[0];
            assert!(smoke.kind == ParticleKind::LargeSmoke && smoke.collide);
            assert!((40..=200).contains(&smoke.max_age));
            assert!((0.8..=1.).contains(&smoke.color[0]));
            assert!((smoke.vel.y - 0.75).abs() < 0.03);
            assert!(!ps.live[1].collide);
            assert!(ps.live[1].vel.distance(velocity) < 0.004);
        }
    }
    use bta_world::WorldType;

    #[test]
    fn particle_caps_quality_and_block_fragments() {
        {
            let mut ps = ParticleSystem::new(11);
            // A bottom slab's shape: the top face is at y + 0.5.
            let bounds = Aabb {
                min_x: 4.,
                min_y: 10.,
                min_z: -2.,
                max_x: 5.,
                max_y: 10.5,
                max_z: -1.,
            };
            for _ in 0..200 {
                ps.block_hit(bounds, 1, 0, Direction::Up, 0xffffff);
            }
            ps.block_hit(bounds, 1, 0, Direction::West, 0xffffff);
            let (west, up) = ps.live.split_last().unwrap();
            assert_eq!(west.pos.x, 3.9);
            assert!((-1.9..=-1.1).contains(&west.pos.z));
            for l in up {
                assert_eq!(l.pos.y, 10.6);
                assert!((4.1..=4.9).contains(&l.pos.x) && (-1.9..=-1.1).contains(&l.pos.z));
                // |v| <= 0.45 * 0.4 before setPower(0.2); the 0.1 lift survives.
                assert!(l.vel.x.abs() <= 0.036 + 1e-9 && l.vel.z.abs() <= 0.036 + 1e-9);
                assert!(
                    (0.064 - 1e-9..=0.136 + 1e-9).contains(&l.vel.y),
                    "{}",
                    l.vel.y
                );
                assert!(!l.ground_friction);
                assert_eq!(l.color, [0.6, 0.6, 0.6, 1.0]);
                // (rand * 0.5 + 0.5) * 2 * 0.1, halved, then scale 0.6.
                assert!((0.03..=0.06).contains(&l.size));
                // Particle lifetime 4 / (rand * 0.9 + 0.1), plus the final removal tick.
                assert!((5..=41).contains(&l.max_age));
            }
        }
        {
            let world = World::new(1, WorldType::Flat);
            let mut ps = ParticleSystem::new(7);
            ps.block_destroyed(BlockPos { x: 0, y: 100, z: 0 }, 1, 0, [0xffffff; 6]);
            assert_eq!(ps.len(), 64);
            for _ in 0..200 {
                ps.tick(&world);
            }
            assert_eq!(ps.len(), 0);
            for _ in 0..(MAX_PARTICLES + 10) {
                ps.flame(DVec3::new(0.5, 100.0, 0.5));
            }
            assert_eq!(ps.len(), MAX_PARTICLES);
            let r = ps.render(0.5);
            assert_eq!(r.len(), MAX_PARTICLES);
            assert!(r.iter().all(|p| (0.0..=1.0).contains(&p.age)));
        }
        {
            let mut ps = ParticleSystem::new(1);
            ps.set_options(5, ParticleQuality::All);
            for i in 100..108 {
                ps.smoke(DVec3::Y * f64::from(i), 1.);
            }
            // Random(1).nextInt(5) gives 0, 3 and 2.
            let ys: Vec<_> = ps.live.iter().map(|p| p.pos.y as i32).collect();
            assert_eq!(ys, [101, 102, 105, 106, 107]);
        }
        {
            let mut ps = ParticleSystem::new(1);
            ps.set_options(500, ParticleQuality::All);
            for _ in 0..600 {
                ps.flame(DVec3::new(0.5, 100.0, 0.5));
            }
            assert_eq!(ps.len(), 500);
            ps.set_options(100, ParticleQuality::All);
            ps.flame(DVec3::ZERO);
            assert_eq!(ps.len(), 500);
            ps.set_options(500, ParticleQuality::None);
            assert_eq!(ps.len(), 0);
            ps.flame(DVec3::new(0.5, 100.0, 0.5));
            assert_eq!(ps.len(), 0);
        }
        {
            let mut ps = ParticleSystem::new(1);
            ps.set_options(500, ParticleQuality::Reduced);
            ps.block_destroyed(BlockPos { x: 0, y: 0, z: 0 }, 1, 0, [0xffffff; 6]);
            assert_eq!(ps.len(), 8);
            assert_eq!(ps.rain_splash_level(0.8), 0.4);
        }
        {
            let mut ps = ParticleSystem::new(3);
            let mut tints = [0x00ff00; 6];
            tints[Direction::Down as usize] = 0xffffff;
            ps.block_destroyed(BlockPos { x: 0, y: 100, z: 0 }, 200, 0, tints);
            let particles = ps.render(0.0);
            assert!(particles.iter().any(|p| p.color == [0.0, 0.6, 0.0, 1.0]));
            assert!(particles.iter().any(|p| p.color == [0.6, 0.6, 0.6, 1.0]));
            for particle in particles {
                let ParticleKind::BlockBreak { face, .. } = particle.kind else {
                    unreachable!()
                };
                assert_eq!(particle.color[0] == 0.6, face == Direction::Down);
            }
        }
        {
            use bta_world::sim::{ParticleEvent, ParticleKind as K};
            let mut ps = ParticleSystem::new(3);
            let at = |kind| ParticleEvent {
                position: DVec3::new(0.5, 100.5, 0.5),
                kind,
            };
            ps.block_destroyed(BlockPos { x: 0, y: 100, z: 0 }, 1, 0, [0xffffff; 6]);
            assert_eq!(ps.len(), 64);
            ps.world_event(&at(K::Explosion));
            ps.world_event(&at(K::Note {
                pitch: 12,
                instrument: 0,
            }));
            ps.world_event(&at(K::Flame));
            ps.world_event(&at(K::WaterEntry {
                width: 0.9,
                impact: 0.2,
            }));
            let kinds: Vec<_> = ps.render(0.0).iter().map(|p| p.kind).collect();
            assert!(
                kinds
                    .iter()
                    .any(|k| matches!(k, ParticleKind::Splash { stage: 0..=3 }))
            );
            for k in [
                ParticleKind::Explosion,
                ParticleKind::LargeSmoke,
                ParticleKind::Note,
                ParticleKind::Flame,
                ParticleKind::Bubble,
            ] {
                assert!(kinds.contains(&k), "{k:?}");
            }
        }
        {
            let world = World::new(1, WorldType::Flat);
            let run = || {
                let mut ps = ParticleSystem::new(42);
                ps.rain_splash(DVec3::new(0.5, 120.0, 0.5));
                ps.portal(DVec3::new(0.5, 120.5, 0.5), 0);
                for _ in 0..3 {
                    ps.tick(&world);
                }
                ps.render(0.0).iter().map(|p| p.pos).collect::<Vec<_>>()
            };
            assert_eq!(run(), run());
            let mut ps = ParticleSystem::new(1);
            let c = DVec3::new(0.5, 120.5, 0.5);
            for meta in 0..=255 {
                ps.clear();
                ps.portal(c, meta);
                let initial = ps.render(0.)[0];
                let ParticleKind::Portal { dye, stage } = initial.kind else {
                    panic!()
                };
                assert_eq!(dye, if meta & 8 == 0 { 10 } else { meta >> 4 });
                assert!(stage < 8);
                let axis = if meta & 1 == 0 { 2 } else { 0 };
                assert_eq!((initial.pos[axis] - c[axis]).abs(), 0.25);
                assert_eq!(initial.size, 0.);
                let lifetime = ps.live[0].max_age;
                for _ in 0..lifetime {
                    ps.tick(&world);
                }
                let last = ps.render(0.)[0];
                assert_eq!(last.kind, initial.kind);
                assert!((0.05..=0.07).contains(&last.size));
                ps.tick(&world);
                assert_eq!(ps.len(), 0);
            }
            for color in 0..4 {
                ps.firefly(c, color);
            }
            for _ in 0..6 {
                ps.tick(&world);
            }
            let bright = ps.render(0.);
            assert_eq!(bright.len(), 4);
            assert!(bright.iter().all(|p| p.size == 0.2 && p.color[3] == 1.));
            for _ in 6..19 {
                ps.tick(&world);
            }
            assert!(
                ps.render(0.)
                    .iter()
                    .all(|p| p.color[2] < 0.04 && p.color[3] == 1.)
            );
            for _ in 19..44 {
                ps.tick(&world);
            }
            assert_eq!(ps.len(), 0);
        }
    }
}
