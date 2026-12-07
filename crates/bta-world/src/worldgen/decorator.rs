//! Deterministic post-generation population. Ore IDs follow their host rock.
use super::{biomes::*, feature_seed, put};
use crate::ids::*;
use bta_core::noise::{FractalNoise2D, ImprovedPerlinNoise};
use glam::IVec3;
mod area;
use area::Area;
pub(super) use area::TerrainCache;
mod dungeon;
mod labyrinth;
mod lake;
mod nether;
mod plants;
mod presets;
mod skyblock;
mod trees;

pub(super) type Density = FractalNoise2D<ImprovedPerlinNoise>;
pub(super) fn density(seed: i64) -> Density {
    Density::new(ImprovedPerlinNoise::gen_octaves(seed, 8, 74))
}
fn inside(p: IVec3) -> bool {
    (0..32).contains(&p.x) && (0..256).contains(&p.y) && (0..32).contains(&p.z)
}
fn get(c: &Area, p: IVec3) -> u16 {
    c.block(p)
}
fn set(c: &mut Area, p: IVec3, id: u16) {
    c.put(p, id, 0)
}
fn neighbors(p: IVec3) -> impl Iterator<Item = IVec3> {
    [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
        .into_iter()
        .map(move |d| p + d)
}
fn is_water(id: u16) -> bool {
    matches!(id, FLUID_WATER_STILL | FLUID_WATER_FLOWING)
}
fn surface_y(c: &Area, x: i32, z: i32, height: i32) -> i32 {
    let top = c.top_hint(x, z, height);
    (0..top)
        .rev()
        .find(|&y| get(c, IVec3::new(x, y, z)) != AIR)
        .map_or(0, |y| y + 1)
}
/// Matches BTA `World.getHeightValue` (`Chunk.recalcHeightmapOnly`): top block with `lightBlock != 0`,
/// skipping transparent non-occluding plants (flowers, tall grass, sugarcane, snow layer, pebbles).
fn height_value(c: &Area, x: i32, z: i32, height: i32) -> i32 {
    let top = c.top_hint(x, z, height);
    (0..top)
        .rev()
        .find(|&y| {
            !matches!(
                get(c, IVec3::new(x, y, z)),
                AIR | LAYER_SNOW | OVERLAY_PEBBLES | SUGARCANE | 310..=345
            )
        })
        .map_or(0, |y| y + 1)
}
use bta_core::{chunk::ChunkData, rng::JavaRandom};
/// A vein is the union of a row of overlapping ellipsoids through host stone.
fn vein(c: &mut Area, r: &mut JavaRandom, start: glam::DVec3, size: i32, ore: u16) {
    use crate::math::trig;
    use glam::DVec3;
    let angle = r.next_float() * std::f32::consts::PI;
    let width = size as f32 / 8.;
    let direction = DVec3::new(
        (trig(angle, false) * width).into(),
        0.,
        (trig(angle, true) * width).into(),
    );
    let start = start + DVec3::new(8., 0., 8.);
    let from = start + direction + DVec3::Y * f64::from(2 + r.next_int_bounded(3));
    let end_offset = r.next_int_bounded(3);
    let to = start - direction
        + DVec3::Y
            * f64::from(if matches!(ore, BLOCK_CLAY | PERMAICE) {
                2 + end_offset
            } else {
                2 - end_offset
            });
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
            .min(glam::IVec3::new(31, 255, 31));
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    let d = DVec3::new(x.into(), y.into(), z.into()) + 0.5 - center;
                    if d.length_squared() >= radius * radius {
                        continue;
                    }
                    let pos = IVec3::new(x, y, z);
                    let host = get(c, pos);
                    if matches!(ore, 420 | 810 | 826 | 1098) {
                        let replace = match (ore, host) {
                            (826, 821) => 826,
                            (420, 800) => 420,
                            (420, 12) => 421,
                            (420, 1033) => 422,
                            (810, 1032 | 1033 | 741 | 6) => 810,
                            (1098, 1086 | 1085) => 1098,
                            _ => continue,
                        };
                        set(c, pos, replace);
                        continue;
                    }
                    if matches!(ore, BLOCK_CLAY | PERMAICE) {
                        if (ore == BLOCK_CLAY && host == SAND)
                            || (ore == PERMAICE && host == PERMAFROST)
                        {
                            set(c, pos, ore);
                        }
                        continue;
                    }
                    if ore == MOSS_STONE
                        && (host == PERMAFROST
                            || !neighbors(pos)
                                .chain([pos + IVec3::Y, pos - IVec3::Y])
                                .any(|q| get(c, q) == AIR))
                    {
                        continue;
                    }
                    if matches!(ore, DIRT | GRAVEL) && host == PERMAFROST {
                        continue;
                    }
                    if ore == GRAVEL && matches!(host, STONE | BASALT | LIMESTONE | GRANITE) {
                        c.put(pos, GRAVEL, 0);
                        c.tick_falling(pos);
                        continue;
                    }
                    if let Some(i) = [STONE, BASALT, LIMESTONE, GRANITE, PERMAFROST]
                        .iter()
                        .position(|&v| v == host)
                    {
                        set(
                            c,
                            pos,
                            if matches!(ore, DIRT | GRAVEL) {
                                ore
                            } else {
                                ore + i as u16
                            },
                        );
                    }
                }
            }
        }
    }
}
pub fn populate(c: &mut ChunkData, seed: i64, height: usize) {
    let ty = if height <= 128 {
        crate::WorldType::OverworldDefault
    } else {
        crate::WorldType::OverworldExtended
    };
    populate_region(
        &crate::WorldGenerator::new(seed, ty),
        c,
        height.clamp(16, 256),
        &[],
    );
}
pub(super) fn populate_region(
    g: &crate::WorldGenerator,
    c: &mut ChunkData,
    height: usize,
    seeds: &[i64],
) {
    let tiles = std::array::from_fn(|i| {
        if i == 4 {
            std::sync::Arc::new(c.clone())
        } else {
            g.base_cache.sample(
                g,
                crate::ChunkPos {
                    x: c.x_pos.wrapping_add(i as i32 % 3 - 1),
                    z: c.z_pos.wrapping_add(i as i32 / 3 - 1),
                },
            )
        }
    });
    let noise = g.tree_density.get_or_init(|| {
        if g.world_type == crate::WorldType::OverworldBeta173 {
            Density::new(ImprovedPerlinNoise::gen_octaves(g.seed, 8, 82))
        } else {
            density(g.seed)
        }
    });
    let mut area = Area::new(tiles);
    area.swamp_seeds.extend(seeds.iter().copied());
    area.callback_rng = JavaRandom::new(g.seed);
    area.world_type = g.world_type;
    area.generator = Some(g.clone());
    area.populate_target(c, g.seed, height, noise);
}
const VEINS: [(u16, i32, i32, i32); 9] = [
    (DIRT, 20, 32, 1),
    (GRAVEL, 10, 32, 1),
    (ORE_COAL_STONE, 20, 16, 1),
    (ORE_IRON_STONE, 20, 8, 2),
    (ORE_GOLD_STONE, 2, 8, 4),
    (ORE_REDSTONE_STONE, 8, 7, 8),
    (ORE_DIAMOND_STONE, 1, 7, 8),
    (MOSS_STONE, 1, 32, 2),
    (ORE_LAPIS_STONE, 1, 6, 8),
];
fn place_ore(
    c: &mut Area,
    r: &mut JavaRandom,
    height: i32,
    ore: u16,
    count: i32,
    size: i32,
    divisor: i32,
) {
    for _ in 0..count {
        let x = r.next_int_bounded(16);
        let mut y = r.next_int_bounded(height / divisor);
        if ore == ORE_LAPIS_STONE {
            y += r.next_int_bounded(height / divisor);
        }
        let p = IVec3::new(x, y, r.next_int_bounded(16));
        if ore != BLOCK_CLAY || is_water(get(c, p)) {
            vein(c, r, p.as_dvec3(), size, ore);
        }
    }
}
fn keyed_random(seed: i64, prefix: &str, key: &str) -> JavaRandom {
    let hash = prefix
        .bytes()
        .chain(key.bytes())
        .fold(0i32, |v, b| v.wrapping_mul(31).wrapping_add(i32::from(b)));
    JavaRandom::new(seed ^ i64::from(hash))
}
fn populate_owner(c: &mut Area, seed: i64, height: usize, density: &Density) {
    let height = height.clamp(16, 256) as i32;
    let mut r = JavaRandom::new(feature_seed(seed, c.x_pos, c.z_pos));
    if matches!(
        c.world_type,
        crate::WorldType::OverworldRetro
            | crate::WorldType::OverworldHell
            | crate::WorldType::OverworldClassic
            | crate::WorldType::OverworldIndev
    ) {
        let tree_noise = density.get_value_2d(f64::from(c.x_pos) * 8., f64::from(c.z_pos) * 8.);
        presets::populate(c, seed, tree_noise);
        return;
    }
    if c.world_type == crate::WorldType::OverworldBeta173 {
        let noise = density.get_value_2d(f64::from(c.x_pos) * 8., f64::from(c.z_pos) * 8.);
        presets::beta(c, &mut r, noise);
        return;
    }
    let b = c.biome(16, 16);
    lake::populate(c, &mut r, b, height);
    dungeon::populate(c, &mut r, height);
    for _ in 0..20 * height / 128 {
        let p = IVec3::new(
            r.next_int_bounded(16),
            r.next_int_bounded(height),
            r.next_int_bounded(16),
        );
        if is_water(get(c, p)) {
            vein(c, &mut r, p.as_dvec3(), 32, BLOCK_CLAY);
        }
    }
    if matches!(b, OUTBACK | OUTBACK_GRASSY) {
        let x = r.next_int_bounded(16);
        let z = r.next_int_bounded(16);
        let y = surface_y(c, x, z, height);
        for bx in x - 10..x + 10 {
            for by in y - 2..=y + 2 {
                for bz in z - 10..z + 10 {
                    let p = IVec3::new(bx, by, bz);
                    if r.next_int_bounded(8) == 0 && get(c, p) == DIRT_SCORCHED {
                        set(c, p, DIRT_SCORCHED_RICH);
                    }
                }
            }
        }
    }
    if matches!(b, GLACIER | TUNDRA) {
        for _ in 0..5 * height / 128 {
            let p = IVec3::new(
                r.next_int_bounded(16),
                r.next_int_bounded(height / 2),
                r.next_int_bounded(16),
            );
            let size = 32 + r.next_int_bounded(32);
            vein(c, &mut r, p.as_dvec3(), size, PERMAICE);
        }
    }
    for (ore, count, size, divisor) in VEINS {
        place_ore(c, &mut r, height, ore, count * height / 128, size, divisor);
    }
    let noise = density.get_value_2d(f64::from(c.x_pos) * 8., f64::from(c.z_pos) * 8.);
    trees::place(c, &mut r, height, noise, b);
    plants::populate(c, &mut r, height, b);
}
fn snow(c: &mut Area, height: i32) {
    for x in 8..24 {
        for z in 8..24 {
            let endless = c.world_type == crate::WorldType::OverworldWinter;
            if !endless
                && !matches!(
                    c.biome(x, z),
                    TAIGA | TUNDRA | GLACIER | LEGACY_TUNDRA | LEGACY_TAIGA
                )
            {
                continue;
            }
            let y = height_value(c, x, z, height);
            let p = IVec3::new(x, y, z);
            let supports_snow = |id| !matches!(id,AIR|270..=273|310..=335|340..=341|ICE|PERMAICE|LAYER_SNOW|OVERLAY_PEBBLES);
            if y > 0 && y < 256 && get(c, p) == AIR && supports_snow(get(c, p - IVec3::Y)) {
                c.set_notify(p, LAYER_SNOW);
            }
            let mut canopy = false;
            for sy in ((y - 32).max(1) + 1..y).rev().take(
                if c.world_type == crate::WorldType::OverworldBeta173 {
                    0
                } else {
                    32
                },
            ) {
                let q = IVec3::new(p.x, sy, p.z);
                match get(c, q) {
                    280..=300 => canopy = true,
                    LAYER_SNOW => {}
                    AIR => {}
                    _ => break,
                }
                if canopy
                    && get(c, q) == AIR
                    && supports_snow(get(c, q - IVec3::Y))
                    && !matches!(get(c, q - IVec3::Y), 280..=287)
                {
                    c.set_notify(q, LAYER_SNOW);
                }
            }
            let water = IVec3::new(p.x, c.world_type.ocean_y() as i32 - 1, p.z);
            if (endless || c.biome(x, z) != GLACIER) && is_water(get(c, water)) {
                c.set_notify(water, ICE);
            }
        }
    }
}

pub(crate) fn grow_sapling(
    world: &mut crate::World,
    p: crate::BlockPos,
    r: &mut bta_core::rng::JavaRandom,
) -> bool {
    let Some((mut area, at)) = Area::for_growth(world, p) else {
        return false;
    };
    let id = area.block(at);
    area.put(at, AIR, 0);
    trees::sapling(
        &mut area,
        at,
        id,
        r,
        world.generator.world_type.height() as i32,
    );
    if matches!(area.block(at), AIR | 310..=319) {
        return false;
    }
    area.apply_growth(world);
    true
}

fn entity(key: &str, p: crate::BlockPos) -> bta_core::nbt::Compound {
    use bta_core::nbt::NbtTag as Tag;
    [
        ("id".into(), Tag::String(key.into())),
        ("x".into(), Tag::Int(p.x)),
        ("y".into(), Tag::Int(p.y)),
        ("z".into(), Tag::Int(p.z)),
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    fn features(b: i8) -> BTreeSet<u16> {
        let mut found = BTreeSet::new();
        let noise = density(12345);
        let mut base = ChunkData::default();
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..8 {
                    put(
                        &mut base,
                        x,
                        y,
                        z,
                        if y == 7 {
                            super::super::biomes::surface(b).0
                        } else {
                            STONE
                        },
                    );
                }
            }
        }
        super::super::biomes::store(&mut base, &[b; 256]);
        for cx in 0..96 {
            let mut c = base.clone();
            c.x_pos = cx;
            let base = std::sync::Arc::new(c.clone());
            Area::new(std::array::from_fn(|_| base.clone()))
                .populate_target(&mut c, 12345, 128, &noise);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 8..34 {
                        found.insert(c.get_block(x, y, z));
                    }
                }
            }
        }
        found
    }
    #[test]
    fn outback_spinifex_eucalyptus_and_desert_cacti() {
        let outback = features(OUTBACK);
        for id in [SPINIFEX, LOG_EUCALYPTUS] {
            assert!(outback.contains(&id), "missing {id}");
        }
        assert!(!outback.contains(&CACTUS) && !outback.contains(&DEADBUSH));
        let desert = features(DESERT);
        assert!(desert.contains(&CACTUS) && desert.contains(&DEADBUSH));
    }
    #[test]
    fn forest_trees_and_flower_patches() {
        let forest = features(FOREST);
        for id in [LOG_OAK, LOG_BIRCH, TALLGRASS, FLOWER_YELLOW] {
            assert!(forest.contains(&id), "missing {id}");
        }
        let birch = features(BIRCH_FOREST);
        for id in [LOG_BIRCH, FLOWER_PINK, TALLGRASS] {
            assert!(birch.contains(&id), "missing {id}");
        }
        assert!(!birch.contains(&LOG_OAK));
    }
}
