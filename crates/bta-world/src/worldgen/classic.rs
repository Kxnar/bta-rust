//! Height-map terrain shared by the Classic and Indev island presets.
use super::{WorldType, put};
use crate::ids::*;
use bta_core::{
    chunk::ChunkData,
    noise::{FractalNoise2D, ImprovedPerlinNoise, LegacyNoiseType},
};
type Field = FractalNoise2D<ImprovedPerlinNoise>;
struct Warp {
    base: Field,
    x: Field,
}
impl Warp {
    fn sample(&self, x: f64, z: f64) -> f64 {
        self.base.get_value_2d(x + self.x.get_value_2d(x, z), z)
    }
}
struct Shore {
    edge: Field,
    soil: Field,
    sand: Field,
    gravel: Field,
}
pub(super) struct Classic {
    height: [Warp; 2],
    erosion: [Warp; 2],
    selector: Field,
    shore: Option<Shore>,
}
impl Classic {
    pub(super) fn new(seed: i64, kind: WorldType) -> Self {
        let field = |count, skip| {
            let mut octaves = ImprovedPerlinNoise::gen_octaves(seed, count, skip);
            for o in &mut octaves {
                o.legacy_noise_type = LegacyNoiseType::Alpha;
            }
            Field::new(octaves)
        };
        let warp = |skip| Warp {
            base: field(8, skip),
            x: field(8, skip + 8),
        };
        let indev = kind == WorldType::OverworldIndev;
        Self {
            height: [warp(0), warp(16)],
            erosion: if indev {
                [warp(40), warp(56)]
            } else {
                [warp(32), warp(48)]
            },
            selector: if indev { field(6, 32) } else { field(8, 64) },
            shore: indev.then(|| Shore {
                edge: field(2, 38),
                soil: field(8, 72),
                sand: field(8, 88),
                gravel: field(8, 96),
            }),
        }
    }
    pub(super) fn fill(&self, c: &mut ChunkData) {
        for x in 0..16 {
            for z in 0..16 {
                let wx = c.x_pos.wrapping_mul(16).wrapping_add(x as i32);
                let wz = c.z_pos.wrapping_mul(16).wrapping_add(z as i32);
                let (fx, fz) = (f64::from(wx), f64::from(wz));
                let sx = f64::from(wx as f32 * 1.3);
                let sz = f64::from(wz as f32 * 1.3);
                let a = self.height[0].sample(sx, sz) / 6. - 4.;
                let b = self.height[1].sample(sx, sz) / 5. + 6.;
                let mut h = if self.selector.get_value_2d(fx, fz) > 0. {
                    a
                } else {
                    a.max(b)
                } * 0.5;
                if let Some(shore) = &self.shore {
                    let dx = (fx / 255. * 2. - 1.).abs();
                    let dz = (fz / 255. * 2. - 1.).abs();
                    let edge = shore
                        .edge
                        .get_value_2d(f64::from(wx as f32 * 0.05), f64::from(wz as f32 * 0.05))
                        / 4.
                        + 1.;
                    let distance = (dx.hypot(dz) * f64::from(1.2f32))
                        .min(edge)
                        .max(dx.max(dz))
                        .clamp(0., 1.)
                        .powi(2);
                    h = h * (1. - distance) - distance * 10. + 5.;
                    if h < 0. {
                        h -= h * h * f64::from(0.2f32);
                    }
                } else if h < 0. {
                    h *= 0.8;
                }
                let mut y0 = h as i32;
                let (tx, tz) = (f64::from(wx.wrapping_mul(2)), f64::from(wz.wrapping_mul(2)));
                if self.erosion[0].sample(tx, tz) / 8. > 2. {
                    let odd = i32::from(self.erosion[1].sample(tx, tz) > 0.);
                    y0 = (y0 - odd) / 2 * 2 + odd;
                }
                let top = y0 + 64 - i32::from(self.shore.is_none());
                for y in 0..=top.clamp(63, 127) {
                    let id = if y == 0 {
                        BEDROCK
                    } else if y <= top {
                        STONE
                    } else {
                        FLUID_WATER_STILL
                    };
                    put(c, x, y as usize, z, id);
                }
                if let Some(s) = &self.shore {
                    let surface = top
                        .max(top + (s.soil.get_value_2d(fx, fz) / 24.) as i32 - 4)
                        .clamp(1, 126);
                    if surface <= 63 {
                        let gravel = s.gravel.get_value_2d(fx, fz) > 12.;
                        if gravel {
                            put(c, x, surface as usize, z, GRAVEL);
                        }
                        if (gravel || surface <= top) && s.sand.get_value_2d(fx, fz) > -8. {
                            put(c, x, surface as usize, z, SAND);
                        }
                    }
                }
            }
        }
    }
}
