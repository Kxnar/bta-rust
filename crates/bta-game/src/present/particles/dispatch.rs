//! ParticleDispatcher factories shared by block animations, world events and /particle.
use super::*;
use crate::present::effects::ClientEffects;
use bta_world::Sim;

impl ParticleSystem {
    fn long_lifetime(&mut self) -> u32 {
        (4.0 / (self.rng.next_float() * 0.9 + 0.1)) as u32 * 16
    }

    pub(super) fn rubyglass(&mut self, p: DVec3, face: Direction) {
        self.push_lit(Lit::Bolt {
            p,
            face,
            seed: 0,
            age: 0,
        });
    }

    pub(super) fn item(&mut self, p: DVec3, item: u16) {
        let uv = self.rng.next_float() * 0.75;
        let vel = self.jittered(DVec3::ZERO);
        let mut l = self.base(ParticleKind::ItemFragment { item, uv }, p, vel);
        l.max_age = self.long_lifetime() / 16;
        l.size *= 0.5;
        l.gravity = 0.04;
        self.push(l);
    }

    pub(super) fn boiling(&mut self, p: DVec3, motion: DVec3, acid: bool) {
        let mut l = self.base(
            ParticleKind::Boiling {
                acid,
                popping: false,
            },
            p,
            DVec3::ZERO,
        );
        l.size *= self.rng.next_float() * 0.7 + 0.3;
        l.vel = motion * 0.2 + DVec3::from_array(std::array::from_fn(|_| self.spread(0.02)));
        l.max_age = (16. / (self.rand() * 0.4 + 0.1)) as u32;
        l.motion = Motion::Boiling {
            reverse: self.rng.next_int_bounded(2) == 0,
        };
        self.push(l);
    }

    pub(super) fn puff(&mut self, p: DVec3, v: DVec3, name: &str, data: i32) {
        let light = if name == "puffrgb" {
            data.clamp(0, 15) as u8
        } else {
            0
        };
        let mut l = self.base(ParticleKind::Puff { light }, p, DVec3::ZERO);
        l.size *= 0.75;
        l.vel = self.jittered(if name == "snowshovel" { v } else { DVec3::ZERO }) * 0.1;
        let rgb = match name {
            "arrowtrail" => {
                l.vel += v;
                l.gravity = -0.004;
                [0.8, 0.8, self.rand() as f32 * 0.3]
            }
            "snowshovel" => {
                l.vel += v;
                l.gravity = 0.03;
                l.motion = Motion::SnowShovel;
                [1. - self.rand() as f32 * 0.3; 3]
            }
            _ => {
                let n = self.rand() as f32 * 0.4 + 0.6;
                v.as_vec3()
                    .to_array()
                    .map(|c| (self.rand() as f32 * 0.2 + 0.8) * c * n)
            }
        };
        l.color[..3].copy_from_slice(&rgb);
        self.push(l);
    }
}

impl ClientEffects {
    pub(crate) fn named_particle(&mut self, sim: &Sim, name: &str, p: DVec3, v: DVec3, data: i32) {
        let pos = BlockPos::from_coords(p.to_array());
        let ps = &mut self.particles;
        match name {
            "rubyglassLightning" => {
                if let Some(&face) = Direction::ALL.get(data as usize) {
                    ps.rubyglass(p, face)
                }
            }
            "dripWater" | "dripAcid" | "dripLava" => {
                let fluid = match name {
                    "dripWater" => 271,
                    "dripAcid" => 1063,
                    _ => 273,
                };
                let tint = if fluid == 271 {
                    self.block_particle_tints(sim, pos, fluid, 0)[0]
                } else {
                    0xffffff
                };
                let ps = &mut self.particles;
                let uv = ps.rng.next_float() * 0.75;
                let mut l = ps.base(ParticleKind::Drip { fluid, uv }, p, DVec3::ZERO);
                l.size *= 0.25;
                l.max_age = ps.long_lifetime();
                l.color[..3].copy_from_slice(&rgb(tint));
                ps.push(l);
            }
            "fallingleaf" => {
                let block = sim.world.block(pos);
                if !matches!(block, 290..=300) {
                    return;
                }
                let tint = self.block_particle_tints(sim, pos, block, 0)[0];
                let ps = &mut self.particles;
                let uv = std::array::from_fn(|_| ps.rng.next_float() * 0.75);
                let mut l = ps.base(ParticleKind::Leaf { uv }, p, DVec3::ZERO);
                l.color[..3].copy_from_slice(&rgb(tint));
                l.size *= 0.5;
                l.max_age = ps.long_lifetime();
                ps.push(l);
            }
            "footstep" => {
                ps.push_lit(Lit::Footstep { p, age: 0 });
            }
            "bubbleboiling" | "acidBoiling" => ps.boiling(p, v, name == "acidBoiling"),
            "puffrgb" | "arrowtrail" | "snowshovel" => ps.puff(p, v, name, data),
            "item" => {
                if let Ok(item) = u16::try_from(data) {
                    ps.item(p, item)
                }
            }
            "block" => {
                let block = (data & 0x3fff) as u16;
                let meta = (data >> 14) as u8;
                let Some(&face) = Direction::ALL.get(((data >> 22) & 15) as usize) else {
                    return;
                };
                if !sim.registry.blocks.iter().any(|b| b.id == block) {
                    return;
                }
                let tint = self.block_particle_tints(sim, pos, block, meta)[face as usize];
                let ps = &mut self.particles;
                let vel = ps.jittered(v);
                let l = ps.block_fragment((block, meta, face), p, vel, tint);
                ps.push(l);
            }
            "smoke" | "largesmoke" | "ventsmoke" => ps.spawn_smoke(
                p,
                if name == "ventsmoke" {
                    DVec3::new(v.x, v.y, v.x)
                } else {
                    v
                },
                if name == "smoke" { 1. } else { 2.5 },
                name == "ventsmoke",
                data == 1,
            ),
            "bubble" => ps.bubble_with_velocity(p, v),
            "splash" => ps.water_drop(p, 0.04, v),
            "flame" | "blueflame" | "soulflame" => ps.typed_flame(
                p,
                v,
                match name {
                    "blueflame" => ParticleKind::BlueFlame,
                    "soulflame" => ParticleKind::SoulFlame,
                    _ => ParticleKind::Flame,
                },
            ),
            "explode" => ps.world_event(&bta_world::sim::ParticleEvent {
                position: p,
                kind: bta_world::sim::ParticleKind::DeathPuff { velocity: v },
            }),
            "lava" => ps.lava_spark(p),
            "note" => ps.note_with_velocity(p, data.rem_euclid(24) as u8, v),
            "heart" => ps.heart(p),
            "portal" => ps.portal_at(p, v, (data & 15) as u8),
            "slimechunk" if self.slime_particles => ps.slime_chunk(p),
            "reddust" => ps.dust(p, data.clamp(0, 15) as u8),
            "ashmote" => ps.ash_mote(p, v),
            "fireflyGreen" | "fireflyBlue" | "fireflyOrange" | "fireflyRed" => ps
                .firefly_with_velocity(
                    p,
                    match name {
                        "fireflyBlue" => 2,
                        "fireflyOrange" => 1,
                        "fireflyRed" => 3,
                        _ => 0,
                    },
                    v,
                ),
            _ => {}
        }
    }
}

fn rgb(tint: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| ((tint >> s) & 255u32) as f32 / 255.)
}

impl ClientEffects {
    pub(in crate::present) fn fluid_particles(&mut self, sim: &Sim, pos: BlockPos, id: u16) {
        let world = &sim.world;
        let below = pos.offset(Direction::Down);
        let base = DVec3::new(pos.x.into(), pos.y.into(), pos.z.into());
        let acid = matches!(id, 1062 | 1063);
        let lava = matches!(id, 272 | 273);
        let rng = self.particles.rng();
        if (acid || (!lava && world.generator.world_type.is_nether()))
            && (world.blocks.is_opaque(world.block(below)) || rng.next_int_bounded(16) == 0)
            && world.meta(pos) & 15 == 0
            && rng.next_int_bounded(2) == 0
        {
            let p = base + DVec3::new(rng.next_double(), 0.05, rng.next_double());
            self.particles.boiling(p, DVec3::ZERO, acid);
        }
        if self.particles.rng().next_int_bounded(4) != 0
            || !world.blocks.is_solid(world.block(below))
        {
            return;
        }
        let under = world.block(below.offset(Direction::Down));
        if world.blocks.is_solid(under) || world.blocks.is_liquid(under) {
            return;
        }
        let mut off = || f64::from(self.particles.rng().next_float() * 0.9 + 0.05);
        let p = base + DVec3::new(off(), if lava { -1. } else { -1.01 }, off());
        let name = if acid {
            "dripAcid"
        } else if lava {
            "dripLava"
        } else {
            "dripWater"
        };
        self.named_particle(sim, name, p, DVec3::ZERO, 0);
    }

    pub(in crate::present) fn surface_particles(&mut self, sim: &Sim, pos: BlockPos, id: u16) {
        use bta_world::seasons::{Season, SeasonConfig};
        let world = &sim.world;
        let base = DVec3::new(pos.x.into(), pos.y.into(), pos.z.into());
        let rng = self.particles.rng();
        if matches!(id, 231 | 233) {
            let face = Direction::ALL[rng.next_int_bounded(6) as usize];
            if face == Direction::Up || world.blocks.is_opaque(world.block(pos.offset(face))) {
                return;
            }
            let a = f64::from(rng.next_float() * 0.9 + 0.05);
            let b = f64::from(rng.next_float() * 0.9 + 0.05);
            let d = if id == 231 { 0.01 } else { 0. };
            let offset = match face {
                Direction::Down => [a, -d, b],
                Direction::North => [a, b, -d],
                Direction::South => [a, b, 1. + d],
                Direction::West => [-d, a, b],
                Direction::East => [1. + d, a, b],
                Direction::Up => return,
            };
            self.named_particle(
                sim,
                if id == 231 { "dripWater" } else { "dripLava" },
                base + DVec3::from_array(offset),
                DVec3::ZERO,
                0,
            );
        } else if world.generator.world_type.season_config() != SeasonConfig::None {
            let season = if matches!(id, 294 | 297) {
                Season::Spring
            } else {
                Season::Fall
            };
            if sim.seasons.season() != season {
                return;
            }
            let bound = if id == 290 {
                (40. + 200. * (1. - world.wind_at(sim.seasons.time, base)[1])) as i32
            } else {
                40
            };
            if rng.next_int_bounded(bound) == 0 {
                self.named_particle(sim, "fallingleaf", base - DVec3::Y * 0.1, DVec3::ZERO, 0);
            }
        }
    }
}

impl ParticleSystem {
    /// RenderGlobal event 1011 uses two rings of bubbles and an occasional splash.
    pub(crate) fn siphon(&mut self, world: &World, pos: BlockPos, face: Direction) {
        let center = DVec3::new(pos.x.into(), pos.y.into(), pos.z.into()) + DVec3::splat(0.5);
        let (x, y, z) = face.normal();
        let normal = DVec3::new(x.into(), y.into(), z.into());
        for i in 0..5 {
            if i == 2 && self.rng.next_int_bounded(2) != 0 {
                continue;
            }
            let (r, dr, d, dd) = match i {
                0 | 1 => (0.1, 0.32, 0.1, 0.8),
                2 => (0.1, 0.3, 0.15, 0.65),
                _ => (0.06, 0.32, 0.03, 0.16),
            };
            let angle = self.rand() * std::f64::consts::TAU;
            let radius = r + self.rand() * dr;
            let depth = d + self.rand() * dd;
            let a = angle.cos() * radius;
            let b = angle.sin() * radius;
            let offset = match normal.abs().max_position() {
                0 => [0., a, b],
                1 => [a, 0., b],
                _ => [a, b, 0.],
            };
            let p = center + normal * (0.5 + depth) + DVec3::from_array(offset);
            if !matches!(world.block(BlockPos::from_coords(p.to_array())), 270 | 271) {
                continue;
            }
            let kind = if i == 2 {
                ParticleKind::Splash {
                    stage: self.rng.next_int_bounded(4) as u8,
                }
            } else if world.generator.world_type.is_nether() {
                ParticleKind::Boiling {
                    acid: false,
                    popping: false,
                }
            } else {
                ParticleKind::Bubble
            };
            let mut l = self.base(kind, p, DVec3::ZERO);
            l.size *= if i == 2 {
                self.rng.next_float() * 0.3 + 0.25
            } else {
                self.rng.next_float() * 0.4 + 0.2
            };
            l.motion = Motion::Siphon {
                pos,
                face,
                phase: self.rng.next_float(),
                swirl: self.rng.next_float(),
                pull: self.rng.next_float(),
            };
            l.max_age = ((60 + self.rng.next_int_bounded(40)) as f32 / 0.75) as u32;
            self.push(l);
        }
    }
}
