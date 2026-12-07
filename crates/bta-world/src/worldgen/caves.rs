use super::{biomes, feature_seed, put};
use crate::ids::*;
use crate::math::trig;
use bta_core::{chunk::ChunkData, rng::JavaRandom};
use glam::DVec3;
use std::f32::consts::{FRAC_PI_2, PI};
struct Target<'a> {
    c: &'a mut ChunkData,
    origin: DVec3,
    min_y: i32,
    kind: super::WorldType,
    biomes: &'a [i8; 256],
}
struct Tunnel {
    p: DVec3,
    radius: f32,
    yaw: f32,
    pitch: f32,
    start: i32,
    end: i32,
    flatten: f64,
}
impl Target<'_> {
    fn tunnel(&mut self, owner: &mut JavaRandom, seed: i64, t: Tunnel) {
        let Tunnel {
            mut p,
            radius,
            mut yaw,
            mut pitch,
            start,
            end,
            flatten,
        } = t;
        let mut r = JavaRandom::new(seed);
        let end = if end <= 0 {
            112 - r.next_int_bounded(28)
        } else {
            end
        };
        let room = start < 0;
        let start = if room { end / 2 } else { start };
        let split = r.next_int_bounded(end / 2) + end / 4;
        let damp = if r.next_int_bounded(6) == 0 {
            0.92
        } else {
            0.7
        };
        let (mut turn, mut tilt) = (0., 0.);
        for step in start..end {
            let w = 1.5 + f64::from(trig(step as f32 * PI / end as f32, false) * radius);
            let cp = trig(pitch, true);
            p += DVec3::new(
                (trig(yaw, true) * cp).into(),
                trig(pitch, false).into(),
                (trig(yaw, false) * cp).into(),
            );
            pitch = pitch * damp + tilt * 0.1;
            yaw += turn * 0.1;
            tilt = tilt * 0.9 + (r.next_float() - r.next_float()) * r.next_float() * 2.;
            turn = turn * 0.75 + (r.next_float() - r.next_float()) * r.next_float() * 4.;
            if !room && step == split && radius > 1. {
                for direction in [-1., 1.] {
                    let (seed, radius) = if matches!(
                        self.kind,
                        super::WorldType::OverworldRetro | super::WorldType::OverworldBeta173
                    ) {
                        (owner.next_long(), r.next_float() * 0.5 + 0.5)
                    } else {
                        (r.next_long(), r.next_float() * 0.5 + 0.5)
                    };
                    self.tunnel(
                        owner,
                        seed,
                        Tunnel {
                            p,
                            radius,
                            yaw: yaw + direction * FRAC_PI_2,
                            pitch: pitch / 3.,
                            start: step,
                            end,
                            flatten: 1.,
                        },
                    );
                }
                return;
            }
            if !room && r.next_int_bounded(4) == 0 {
                continue;
            }
            let local = p - self.origin;
            let dx = local.x - 8.;
            let dz = local.z - 8.;
            if dx * dx + dz * dz - f64::from(end - step).powi(2) > f64::from(radius + 18.).powi(2) {
                return;
            }
            if dx.abs() > 16. + 2. * w || dz.abs() > 16. + 2. * w {
                continue;
            }
            if self.cut(local, w, w * flatten) && room {
                return;
            }
        }
    }
    fn cut(&mut self, p: DVec3, w: f64, h: f64) -> bool {
        let span = |v: f64, r: f64, lo: i32, hi: i32| {
            ((v - r).floor() as i32 - 1).max(lo)..((v + r).floor() as i32 + 1).min(hi)
        };
        let xs = span(p.x, w, 0, 16);
        let zs = span(p.z, w, 0, 16);
        let ys = span(
            p.y,
            h,
            self.min_y + 1,
            if matches!(
                self.kind,
                super::WorldType::OverworldRetro | super::WorldType::OverworldBeta173
            ) {
                120
            } else {
                248
            },
        );
        if ys.is_empty() {
            return false;
        }
        for x in xs.clone() {
            for z in zs.clone() {
                let edge = x == xs.start || x + 1 == xs.end || z == zs.start || z + 1 == zs.end;
                for y in ys.start - 1..=ys.end + 1 {
                    if (edge || y == ys.start - 1 || y == ys.end + 1)
                        && match (
                            self.kind,
                            self.c.get_block(x as usize, y as usize, z as usize),
                        ) {
                            (
                                super::WorldType::Nether | super::WorldType::OverworldHell,
                                FLUID_LAVA_STILL,
                            ) => true,
                            (
                                super::WorldType::OverworldInland | super::WorldType::OverworldHell,
                                _,
                            ) => false,
                            (_, FLUID_WATER_STILL) => true,
                            _ => false,
                        }
                    {
                        return false;
                    }
                }
            }
        }
        for x in xs {
            for z in zs.clone() {
                let dx = (x as f64 + 0.5 - p.x) / w;
                let dz = (z as f64 + 0.5 - p.z) / w;
                if dx * dx + dz * dz >= 1. {
                    continue;
                }
                let (x, z) = (x as usize, z as usize);
                let mut surface = false;
                for y in ys.clone().rev() {
                    let dy = (f64::from(y) + 0.5 - p.y) / h;
                    if dy <= -0.7 || dx * dx + dy * dy + dz * dz >= 1. {
                        continue;
                    }
                    let by = y as usize + 1;
                    let id = self.c.get_block(x, by, z);
                    surface |= matches!(id, GRASS | 201 | GRASS_SCORCHED);
                    if matches!(
                        self.kind,
                        super::WorldType::OverworldRetro | super::WorldType::OverworldBeta173
                    ) && !matches!(id, STONE | DIRT | GRASS)
                    {
                        continue;
                    }
                    if !matches!(
                        id,
                        STONE
                            | BASALT
                            | GRANITE
                            | LIMESTONE
                            | PERMAFROST
                            | 800
                            | 803
                            | 1032
                            | 1033
                            | 823
                            | 201
                            | 222
                            | 741
                            | 810
                            | 1065
                            | 1085
                            | 1086
                            | 1089
                            | 1098
                            | SANDSTONE
                            | GRASS
                            | GRASS_SCORCHED
                            | DIRT
                            | DIRT_SCORCHED
                            | MUD
                            | MUD_BAKED
                            | SAND
                            | BLOCK_SNOW
                    ) {
                        continue;
                    }
                    put(
                        self.c,
                        x,
                        by,
                        z,
                        if y < 10 { FLUID_LAVA_STILL } else { AIR },
                    );
                    if y >= 10 && surface {
                        let (top, fill) = biomes::surface(self.biomes[x * 16 + z]);
                        if self.c.get_block(x, by - 1, z) == fill {
                            put(self.c, x, by - 1, z, top)
                        }
                    }
                }
            }
        }
        true
    }
}
pub(super) fn carve(c: &mut ChunkData, seed: i64, biomes: &[i8; 256], kind: super::WorldType) {
    let min_y = if kind == super::WorldType::Nether {
        64
    } else {
        0
    };
    let (cx, cz) = (c.x_pos, c.z_pos);
    let origin = DVec3::new(
        f64::from(cx.wrapping_mul(16)),
        0.,
        f64::from(cz.wrapping_mul(16)),
    );
    let mut target = Target {
        c,
        origin,
        biomes,
        min_y,
        kind,
    };
    for dx in -8..=8 {
        for dz in -8..=8 {
            let (x, z) = (cx.wrapping_add(dx), cz.wrapping_add(dz));
            let mut r = JavaRandom::new(feature_seed(seed, x, z));
            let a = r.next_int_bounded(40) + 1;
            let b = r.next_int_bounded(a) + 1;
            let count = r.next_int_bounded(b);
            if r.next_int_bounded(15) != 0 {
                continue;
            }
            for _ in 0..count {
                let px = x.wrapping_mul(16).wrapping_add(r.next_int_bounded(16));
                let max_y = if matches!(
                    kind,
                    super::WorldType::OverworldRetro | super::WorldType::OverworldBeta173
                ) {
                    128
                } else {
                    256
                };
                let max = r.next_int_bounded(max_y - 8 - min_y) + 8;
                let py = min_y + r.next_int_bounded(max);
                let pz = z.wrapping_mul(16).wrapping_add(r.next_int_bounded(16));
                let p = DVec3::new(px.into(), py.into(), pz.into());
                let mut branches = 1;
                if r.next_int_bounded(4) == 0 {
                    let (s, radius) = if matches!(
                        kind,
                        super::WorldType::OverworldRetro | super::WorldType::OverworldBeta173
                    ) {
                        let radius = 1. + r.next_float() * 6.;
                        (r.next_long(), radius)
                    } else {
                        (r.next_long(), 1. + r.next_float() * 6.)
                    };
                    target.tunnel(
                        &mut r,
                        s,
                        Tunnel {
                            p,
                            radius,
                            yaw: 0.,
                            pitch: 0.,
                            start: -1,
                            end: -1,
                            flatten: 0.5,
                        },
                    );
                    branches += r.next_int_bounded(4);
                }
                for _ in 0..branches {
                    let yaw = r.next_float() * PI * 2.;
                    let pitch = (r.next_float() - 0.5) * 0.25;
                    let radius = r.next_float() * 2. + r.next_float();
                    let seed = r.next_long();
                    target.tunnel(
                        &mut r,
                        seed,
                        Tunnel {
                            p,
                            radius,
                            yaw,
                            pitch,
                            start: 0,
                            end: 0,
                            flatten: 1.,
                        },
                    );
                }
            }
        }
    }
}
