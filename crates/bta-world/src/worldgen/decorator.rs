//! Deterministic post-generation population. Ore IDs follow their host rock.
use super::{biomes::*, feature_seed, put};
use crate::ids::*;
use bta_core::{chunk::ChunkData, rng::JavaRandom};
/// A vein is the union of a row of overlapping ellipsoids through host stone.
fn vein(c: &mut ChunkData, r: &mut JavaRandom, start: glam::DVec3, size: i32, ore: u16) {
    use crate::math::trig;
    use glam::DVec3;
    let angle = r.next_float() * std::f32::consts::PI;
    let width = size as f32 / 8.;
    let direction = DVec3::new(
        (trig(angle, false) * width).into(),
        0.,
        (trig(angle, true) * width).into(),
    );
    let from = start + direction + DVec3::Y * f64::from(2 + r.next_int_bounded(3));
    let to = start - direction + DVec3::Y * f64::from(2 - r.next_int_bounded(3));
    for i in 0..=size {
        let t = f64::from(i) / f64::from(size);
        let center = from + (to - from) * t;
        let amplitude = r.next_double() * f64::from(size) / 16.;
        let radius = (f64::from(trig(i as f32 * std::f32::consts::PI / size as f32, false) + 1.)
            * amplitude
            + 1.)
            * 0.5;
        let lo = (center - radius).floor().as_ivec3().max(glam::IVec3::ZERO);
        let hi = (center + radius)
            .floor()
            .as_ivec3()
            .min(glam::IVec3::new(15, 255, 15));
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    let d = DVec3::new(x.into(), y.into(), z.into()) + 0.5 - center;
                    if d.length_squared() >= radius * radius {
                        continue;
                    }
                    let (x, y, z) = (x as usize, y as usize, z as usize);
                    let host = c.get_block(x, y, z);
                    if let Some(i) = [STONE, BASALT, LIMESTONE, GRANITE, PERMAFROST]
                        .iter()
                        .position(|&v| v == host)
                    {
                        put(c, x, y, z, ore + i as u16);
                    }
                }
            }
        }
    }
}
pub fn populate(c: &mut ChunkData, seed: i64, height: usize) {
    let mut r = JavaRandom::new(feature_seed(seed, c.x_pos, c.z_pos));
    for (ore, count, size, divisor) in [
        (ORE_COAL_STONE, 20, 16, 1),
        (ORE_IRON_STONE, 20, 8, 2),
        (ORE_GOLD_STONE, 2, 8, 4),
        (ORE_REDSTONE_STONE, 8, 7, 8),
        (ORE_DIAMOND_STONE, 1, 7, 8),
    ] {
        for _ in 0..count * height / 128 {
            let origin = glam::DVec3::new(
                r.next_int_bounded(16).into(),
                r.next_int_bounded(height as i32 / divisor).into(),
                r.next_int_bounded(16).into(),
            );
            vein(c, &mut r, origin, size, ore);
        }
    }
    for _ in 0..8 {
        let x = 2 + r.next_int_bounded(12) as usize;
        let z = 2 + r.next_int_bounded(12) as usize;
        let y = c.height_at(x, z) as usize;
        if y == 0 || y >= 246 || c.get_block(x, y - 1, z) != GRASS {
            continue;
        }
        let Some(biomes) = &c.sections[0] else {
            continue;
        };
        let biome = biomes.get_biome(x, 0, z);
        let forest = matches!(
            biome,
            FOREST
                | SEASONAL_FOREST
                | BIRCH_FOREST
                | TAIGA
                | BOREAL_FOREST
                | RAINFOREST
                | SWAMPLAND
        );
        if !forest && r.next_int_bounded(24) != 0 {
            continue;
        }
        let (log, leaves) = match biome {
            BIRCH_FOREST => (LOG_BIRCH, LEAVES_BIRCH),
            TAIGA | BOREAL_FOREST => (LOG_PINE, LEAVES_PINE),
            _ => (LOG_OAK, LEAVES_OAK),
        };
        let h = 4 + r.next_int_bounded(3) as usize + usize::from(log == LOG_PINE) * 2;
        if (y..=y + h).any(|by| c.get_block(x, by, z) != AIR) {
            continue;
        }
        put(c, x, y - 1, z, DIRT);
        for by in y + h - 3..=y + h {
            let radius = if by >= y + h - 1 { 1 } else { 2 };
            for bx in x - radius..=x + radius {
                for bz in z - radius..=z + radius {
                    if bx.abs_diff(x) == radius
                        && bz.abs_diff(z) == radius
                        && (by == y + h || r.next_boolean())
                    {
                        continue;
                    }
                    if c.get_block(bx, by, bz) == AIR {
                        put(c, bx, by, bz, leaves);
                    }
                }
            }
        }
        for by in y..y + h {
            put(c, x, by, z, log);
        }
    }
    for _ in 0..32 {
        let x = r.next_int_bounded(16) as usize;
        let z = r.next_int_bounded(16) as usize;
        let y = c.height_at(x, z) as usize;
        if y > 0 && y < 256 && c.get_block(x, y, z) == AIR && c.get_block(x, y - 1, z) == GRASS {
            let id = match r.next_int_bounded(16) {
                0 => FLOWER_YELLOW,
                1 => FLOWER_RED,
                _ => TALLGRASS,
            };
            put(c, x, y, z, id);
        }
    }
    for x in 0..16 {
        for z in 0..16 {
            let Some(biomes) = &c.sections[0] else {
                continue;
            };
            let biome = biomes.get_biome(x, 0, z);
            if !matches!(biome, TAIGA | TUNDRA | GLACIER) {
                continue;
            }
            if let Some(y) = (0..255).rev().find(|&y| c.get_block(x, y, z) != AIR) {
                if c.get_block(x, y, z) == FLUID_WATER_STILL {
                    put(c, x, y, z, ICE);
                } else {
                    put(c, x, y + 1, z, LAYER_SNOW);
                }
            }
        }
    }
}
