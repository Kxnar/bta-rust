//! Client-side particle system (BTA `EffectRenderer` + the `EntityFX` family).
//!
//! Particles are simulated at the 20 Hz game tick with BTA's motion rules (gravity
//! per tick, 0.98 air drag, 0.7 ground friction, `maxAge = 8 / (rand * 0.8 + 0.2)`)
//! and handed to the renderer as [`bta_render::Particle`]s, interpolated by the
//! partial tick. A seeded [`JavaRandom`] keeps headless captures deterministic.

use bta_core::rng::JavaRandom;
use bta_render::{Particle, ParticleKind};
use bta_world::{BlockPos, World};
use glam::DVec3;

/// `EffectRenderer` keeps at most 4000 particles per layer.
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
    /// Portal particles fly from `origin + offset` back towards `origin`.
    origin: Option<(DVec3, DVec3)>,
}

/// Owns every live particle of a session.
pub(crate) struct ParticleSystem {
    live: Vec<Live>,
    rng: JavaRandom,
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self::new(0x5eed_f00d)
    }
}

impl ParticleSystem {
    pub(crate) fn new(seed: i64) -> Self {
        Self {
            live: Vec::with_capacity(512),
            rng: JavaRandom::new(seed),
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.live.len()
    }

    pub(crate) fn clear(&mut self) {
        self.live.clear();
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

    fn push(&mut self, p: Live) {
        if self.live.len() >= MAX_PARTICLES {
            self.live.remove(0);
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
            origin: None,
        }
    }

    /// `EntityFX(world, x, y, z, vx, vy, vz)`: random jitter around the requested
    /// velocity, normalised to `0.4 * (rand * 2 + rand + 1) * 0.15`.
    fn jittered(&mut self, vel: DVec3) -> DVec3 {
        let mut v = vel + DVec3::new(self.spread(0.4), self.spread(0.4) + 0.1, self.spread(0.4));
        let speed = (self.rand() + self.rand() + 1.0) * 0.15;
        let len = v.length();
        if len > 1e-9 {
            v = v / len * speed * 0.4;
        }
        v.y += 0.1;
        v
    }

    /// `ParticleDigging` debris for a destroyed block (`addBlockDestroyEffects`, 4x4x4).
    pub(crate) fn block_destroyed(&mut self, pos: BlockPos, block: u16, meta: u8) {
        let base = DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64);
        for i in 0..4 {
            for j in 0..4 {
                for k in 0..4 {
                    let off = DVec3::new(
                        (i as f64 + 0.5) / 4.0,
                        (j as f64 + 0.5) / 4.0,
                        (k as f64 + 0.5) / 4.0,
                    );
                    let p = base + off;
                    let vel = self.jittered(off - DVec3::splat(0.5));
                    let piece = self.rng.next_int_bounded(16) as u8;
                    let mut l = self.base(ParticleKind::BlockBreak { block, meta, piece }, p, vel);
                    l.gravity = 0.04;
                    l.size *= 0.5;
                    l.color = [0.6, 0.6, 0.6, 1.0];
                    l.max_age = (4.0 / (self.rand() * 0.9 + 0.1)) as u32;
                    self.push(l);
                }
            }
        }
    }

    /// `addBlockHitEffects`: one fragment on the struck face while mining.
    pub(crate) fn block_hit(&mut self, pos: BlockPos, block: u16, meta: u8, face_normal: [i32; 3]) {
        let mut p = DVec3::new(
            pos.x as f64 + self.rand() * 0.8 + 0.1,
            pos.y as f64 + self.rand() * 0.8 + 0.1,
            pos.z as f64 + self.rand() * 0.8 + 0.1,
        );
        for (axis, n) in face_normal.iter().enumerate() {
            if *n != 0 {
                let edge = f64::from(*n).max(0.0) + if *n > 0 { 0.1 } else { -0.1 };
                p[axis] = f64::from([pos.x, pos.y, pos.z][axis]) + edge;
            }
        }
        let vel = self.jittered(DVec3::ZERO) * DVec3::new(0.2, 0.6, 0.2);
        let piece = self.rng.next_int_bounded(16) as u8;
        let mut l = self.base(ParticleKind::BlockBreak { block, meta, piece }, p, vel);
        l.gravity = 0.04;
        l.size *= 0.3;
        l.color = [0.6, 0.6, 0.6, 1.0];
        l.max_age = (4.0 / (self.rand() * 0.9 + 0.1)) as u32;
        self.push(l);
    }

    /// `ParticleFlame`: slow drift, shrinks over its life.
    pub(crate) fn flame(&mut self, p: DVec3) {
        // ParticleFlame keeps `motion * 0.01` of its (zero) spawn velocity.
        let mut l = self.base(ParticleKind::Flame, p, DVec3::ZERO);
        l.max_age = (8.0 / (self.rand() * 0.8 + 0.2)) as u32 + 4;
        l.collide = false;
        l.size = (self.rand() * 0.5 + 0.5) as f32 * 0.1;
        self.push(l);
    }

    /// `ParticleSmoke` (`scale` 1 = small, 2.5 = large).
    pub(crate) fn smoke(&mut self, p: DVec3, scale: f32) {
        let kind = if scale > 1.5 {
            ParticleKind::LargeSmoke
        } else {
            ParticleKind::Smoke
        };
        let mut l = self.base(kind, p, DVec3::ZERO);
        l.vel = DVec3::new(self.spread(0.01), self.rand() * 0.02, self.spread(0.01));
        let gray = (self.rand() * 0.3) as f32;
        l.color = [gray, gray, gray, 1.0];
        l.size = l.size * 0.75 * scale;
        l.max_age = ((8.0 / (self.rand() * 0.8 + 0.2)) * f64::from(scale)) as u32;
        l.gravity = -0.004;
        self.push(l);
    }

    /// `ParticleRain`: bounces off the ground once.
    pub(crate) fn rain_splash(&mut self, p: DVec3) {
        let mut l = self.base(ParticleKind::RainSplash, p, DVec3::ZERO);
        l.vel = DVec3::new(
            self.spread(0.03),
            self.rand() * 0.1 + 0.1,
            self.spread(0.03),
        );
        l.gravity = 0.06;
        l.size *= 0.5;
        l.max_age = (8.0 / (self.rand() * 0.8 + 0.2)) as u32;
        self.push(l);
    }

    /// `ParticleSplash` when something enters water.
    pub(crate) fn splash(&mut self, p: DVec3) {
        let mut l = self.base(ParticleKind::Splash, p, DVec3::ZERO);
        l.vel = DVec3::new(
            self.spread(0.15),
            self.rand() * 0.2 + 0.1,
            self.spread(0.15),
        );
        l.gravity = 0.04;
        l.size *= 0.6;
        self.push(l);
    }

    /// `ParticleBubble`: rises and pops at the water surface.
    pub(crate) fn bubble(&mut self, p: DVec3) {
        let mut l = self.base(ParticleKind::Bubble, p, DVec3::ZERO);
        l.vel = DVec3::new(self.spread(0.02), self.rand() * 0.02, self.spread(0.02));
        l.gravity = -0.002;
        l.size = ((self.rand() * 0.6 + 0.2) * 0.1) as f32;
        l.max_age = (8.0 / (self.rand() * 0.8 + 0.2)) as u32;
        l.collide = false;
        self.push(l);
    }

    /// `ParticlePortal`: spirals from a random offset back into the portal block.
    pub(crate) fn portal(&mut self, block_center: DVec3) {
        let offset = DVec3::new(self.spread(1.0), self.spread(1.0) * 0.5, self.spread(1.0));
        let mut l = self.base(ParticleKind::Portal, block_center + offset, DVec3::ZERO);
        let tint = (self.rand() * 0.6 + 0.4) as f32;
        l.color = [tint * 0.9, tint * 0.3, tint, 1.0];
        l.max_age = (self.rand() * 10.0) as u32 + 40;
        l.collide = false;
        l.origin = Some((block_center, offset));
        self.push(l);
    }

    pub(crate) fn lava_spark(&mut self, p: DVec3) {
        let mut l = self.base(ParticleKind::LavaSpark, p, DVec3::ZERO);
        l.vel = DVec3::new(
            self.spread(0.08),
            self.rand() * 0.4 + 0.05,
            self.spread(0.08),
        );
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
        l.vel = DVec3::new(self.spread(0.02), 0.1, self.spread(0.02));
        l.gravity = 0.0;
        l.collide = false;
        l.max_age = 16;
        self.push(l);
    }

    /// Glowing firefly that wanders around a light source.
    pub(crate) fn firefly(&mut self, p: DVec3, color: [f32; 3]) {
        let mut l = self.base(ParticleKind::Firefly, p, DVec3::ZERO);
        l.vel = DVec3::new(self.spread(0.02), self.spread(0.01), self.spread(0.02));
        l.color = [color[0], color[1], color[2], 1.0];
        l.size = 0.05;
        l.max_age = 60 + self.rng.next_int_bounded(60) as u32;
        l.collide = false;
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
            l.size = ((self.rand() * 0.5 + 0.5) * 0.4) as f32;
            l.max_age = (16.0 / (self.rand() * 0.8 + 0.2)) as u32 + 2;
            l.gravity = -0.004;
            l.collide = false;
            self.push(l);
            self.smoke(p, 2.5);
        }
    }

    /// `ParticleNote`: a coloured note rising off a note block (`pitch` 0..24).
    pub(crate) fn note(&mut self, p: DVec3, pitch: u8) {
        let mut l = self.base(ParticleKind::Note, p, DVec3::ZERO);
        let t = f32::from(pitch) / 24.0;
        let c = |o: f32| ((t + o) * std::f32::consts::TAU).sin() * 0.65 + 0.35;
        l.color = [
            c(0.0).max(0.0),
            c(1.0 / 3.0).max(0.0),
            c(2.0 / 3.0).max(0.0),
            1.0,
        ];
        l.vel = DVec3::new(0.0, 0.2, 0.0) * 0.01;
        l.size *= 0.75 * 2.0;
        l.max_age = 6;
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
            K::BlockBreak { block, meta } => {
                self.block_destroyed(BlockPos::from_coords(p.to_array()), block, meta)
            }
            K::Flame => self.flame(p),
            K::Smoke => self.smoke(p, 1.0),
            K::Explosion => self.explosion(p),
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
            K::Portal => self.portal(p),
            K::Heart => {
                for _ in 0..7 {
                    let q = p + DVec3::new(self.spread(0.5), self.rand() * 0.5, self.spread(0.5));
                    self.heart(q);
                }
            }
            K::Crit => self.crit(p),
            K::Note { pitch, .. } => self.note(p, pitch),
            K::Firefly => self.firefly(p, [0.6, 1.0, 0.3]),
        }
    }

    /// Advance every particle one game tick.
    pub(crate) fn tick(&mut self, world: &World) {
        let solid = |p: DVec3| {
            let id = world.block(BlockPos::from_coords(p.to_array()));
            id != 0 && world.blocks.is_collidable(id) && !world.blocks.is_liquid(id)
        };
        let water = |p: DVec3| {
            world
                .blocks
                .is_liquid(world.block(BlockPos::from_coords(p.to_array())))
        };
        self.live.retain_mut(|l| {
            l.prev = l.pos;
            l.age += 1;
            if l.age >= l.max_age {
                return false;
            }
            if let Some((origin, offset)) = l.origin {
                // ParticlePortal.onUpdate: pos = origin + offset * (1 - t) with a lift.
                let t = l.age as f64 / l.max_age as f64;
                let k = 1.0 - (-t + t * t * 2.0);
                l.pos = origin + offset * k + DVec3::new(0.0, 1.0 - t, 0.0);
                return true;
            }
            if l.kind == ParticleKind::Bubble && !water(l.pos) {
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
                        if axis == 1 {
                            l.vel.x *= 0.7;
                            l.vel.z *= 0.7;
                            if l.kind == ParticleKind::RainSplash && l.age > 1 {
                                return false;
                            }
                        }
                    } else {
                        p = trial;
                    }
                }
                l.pos = p;
            } else {
                l.pos = next;
            }
            l.vel *= 0.98;
            if l.kind == ParticleKind::Flame {
                l.vel *= 0.96 / 0.98;
            }
            true
        });
    }

    /// Renderer particles interpolated to `partial` (0..=1).
    pub(crate) fn render(&self, partial: f32) -> Vec<Particle> {
        let t = f64::from(partial.clamp(0.0, 1.0));
        self.live
            .iter()
            .map(|l| {
                let age = ((l.age as f32 + partial) / l.max_age.max(1) as f32).clamp(0.0, 1.0);
                let size = match l.kind {
                    // Flames shrink: scale * (1 - age^2 * 0.5).
                    ParticleKind::Flame => l.size * (1.0 - age * age * 0.5),
                    // Smoke grows: scale * clamp(age * 32, 0, 1).
                    ParticleKind::Smoke | ParticleKind::LargeSmoke => {
                        l.size * (age * 32.0).clamp(0.0, 1.0)
                    }
                    _ => l.size,
                };
                let mut color = l.color;
                if l.kind == ParticleKind::Firefly {
                    color[3] = (age * std::f32::consts::PI).sin().max(0.0);
                }
                Particle {
                    kind: l.kind,
                    pos: l.prev.lerp(l.pos, t),
                    age,
                    size,
                    color,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::WorldType;

    #[test]
    fn particles_age_out_and_are_capped() {
        let world = World::new(1, WorldType::Flat);
        let mut ps = ParticleSystem::new(7);
        ps.block_destroyed(BlockPos { x: 0, y: 100, z: 0 }, 1, 0);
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

    #[test]
    fn world_particle_events_spawn_client_particles() {
        use bta_world::sim::{ParticleEvent, ParticleKind as K};
        let mut ps = ParticleSystem::new(3);
        let at = |kind| ParticleEvent {
            position: DVec3::new(0.5, 100.5, 0.5),
            kind,
        };
        ps.world_event(&at(K::BlockBreak { block: 1, meta: 0 }));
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
        for k in [
            ParticleKind::Explosion,
            ParticleKind::LargeSmoke,
            ParticleKind::Note,
            ParticleKind::Flame,
            ParticleKind::Bubble,
            ParticleKind::Splash,
        ] {
            assert!(kinds.contains(&k), "{k:?}");
        }
    }

    #[test]
    fn deterministic_with_seed_and_portal_converges() {
        let world = World::new(1, WorldType::Flat);
        let run = || {
            let mut ps = ParticleSystem::new(42);
            ps.rain_splash(DVec3::new(0.5, 120.0, 0.5));
            ps.portal(DVec3::new(0.5, 120.5, 0.5));
            for _ in 0..3 {
                ps.tick(&world);
            }
            ps.render(0.0).iter().map(|p| p.pos).collect::<Vec<_>>()
        };
        assert_eq!(run(), run());
        let mut ps = ParticleSystem::new(1);
        let c = DVec3::new(0.5, 120.5, 0.5);
        ps.portal(c);
        let start = ps.render(0.0)[0].pos.distance(c);
        for _ in 0..30 {
            ps.tick(&world);
        }
        if let Some(p) = ps.render(0.0).first() {
            assert!(p.pos.distance(c) < start + 1.0);
        }
    }
}
