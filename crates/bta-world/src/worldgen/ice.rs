use super::{biomes::GLACIER, put};
use crate::ids::*;
use bta_core::{
    chunk::ChunkData,
    noise::{FractalNoise2D, ImprovedPerlinNoise},
    rng::JavaRandom,
};
use glam::DVec2;
pub(super) struct Floes {
    p: [usize; 256],
    jitter: [DVec2; 256],
    pub(super) gaps: FractalNoise2D<ImprovedPerlinNoise>,
}
impl Floes {
    pub(crate) fn new(seed: i64) -> Self {
        let mut r = JavaRandom::new(seed);
        for _ in 0..3 {
            r.next_double();
        }
        let mut p = std::array::from_fn(|i| i);
        for i in 0..256 {
            p.swap(i, i + r.next_int_bounded(256 - i as i32) as usize);
        }
        let jitter = std::array::from_fn(|_| {
            let v = DVec2::new(r.next_double(), r.next_double());
            r.next_double();
            v
        });
        Self {
            p,
            jitter,
            gaps: FractalNoise2D::new(ImprovedPerlinNoise::gen_octaves(seed, 4, 0)),
        }
    }
    pub(super) fn cell(&self, point: DVec2) -> (i32, f64) {
        let base = point.floor();
        let delta = point - base;
        let mut near = DVec2::ZERO;
        let mut center = (0, 0);
        let mut dist = f64::INFINITY;
        let mut index = 0;
        let jitter = |x: i32, z: i32| {
            let ix = (base.x as i32).wrapping_add(x) as usize & 255;
            let iz = (base.y as i32).wrapping_add(z) as usize & 255;
            self.jitter[self.p[(ix + self.p[iz]) & 255]]
        };
        for x in -1..=1 {
            for z in -1..=1 {
                let j = jitter(x, z);
                let r = DVec2::new(x.into(), z.into()) + j - delta;
                if r.length_squared() < dist {
                    dist = r.length_squared();
                    near = r;
                    center = (x, z);
                    index = (j.x * 10.) as i32 + (j.y * 10.) as i32;
                }
            }
        }
        let mut edge = f64::INFINITY;
        for x in center.0 - 2..=center.0 + 2 {
            for z in center.1 - 2..=center.1 + 2 {
                let r = DVec2::new(x.into(), z.into()) + jitter(x, z) - delta;
                let d = r - near;
                if d.length_squared() > 1e-5 {
                    edge = edge.min(((r + near) * 0.5).dot(d.normalize()));
                }
            }
        }
        (index, 1. - edge)
    }
    pub(crate) fn apply(&self, c: &mut ChunkData, sea: usize, b: &[i8; 256]) {
        for x in 0..16 {
            for z in 0..16 {
                if b[x * 16 + z] != GLACIER {
                    continue;
                }
                let p = DVec2::new(
                    c.x_pos as f64 + x as f64 / 16.,
                    c.z_pos as f64 + z as f64 / 16.,
                );
                let (index, dist) = self.cell(p);
                let gap = self.gaps.get_value_2d(p.x * 16. / 10., p.y * 16. / 10.) / 2. + 0.5;
                if index % 15 != 0 && dist <= 0.9 + gap * 0.05 {
                    for y in sea - 3..=sea {
                        if matches!(c.get_block(x, y, z), AIR | FLUID_WATER_STILL) {
                            put(c, x, y, z, if y == sea { BLOCK_SNOW } else { PERMAICE });
                        }
                    }
                }
            }
        }
    }
}
