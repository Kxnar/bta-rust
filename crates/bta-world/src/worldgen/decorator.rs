//! Deterministic post-generation population. Ore IDs follow their host rock.
use super::{biomes::*, feature_seed, put};
use crate::ids::*;
use bta_core::noise::{FractalNoise2D, ImprovedPerlinNoise};
use glam::IVec3;
mod area;
use area::Area;
#[derive(Default)]
pub(crate) struct Population {
    pub(crate) blocks: Vec<(crate::BlockPos, u16, u8)>,
    pub(crate) tiles: Vec<(crate::BlockPos, u16, bta_core::nbt::NbtTag)>,
}
pub(crate) fn loaded_owner(
    owner: crate::ChunkPos,
    world: &crate::World,
    rng: &mut JavaRandom,
    immediate_ticks: &mut rustc_hash::FxHashSet<(crate::BlockPos, u16)>,
    sky: &mut SavedSky,
) -> Population {
    Area::loaded_owner(owner, world, rng, immediate_ticks, sky)
}
pub(crate) use area::SavedSky;
pub(super) use area::TerrainCache;
mod dungeon;
mod labyrinth;
mod lake;
mod nether;
mod plants;
mod presets;
mod skyblock;
mod traits;
mod trees;
mod update;

pub(super) type Density = FractalNoise2D<ImprovedPerlinNoise>;
pub(super) fn density(seed: i64) -> Density {
    Density::new(ImprovedPerlinNoise::gen_octaves(seed, 8, 74))
}
impl crate::WorldGenerator {
    /// `ChunkDecoratorOverworldB173.forestNoise` skips 82 octaves, the others 74.
    fn tree_density(&self) -> &Density {
        self.tree_density.get_or_init(|| {
            if self.world_type == crate::WorldType::OverworldBeta173 {
                Density::new(ImprovedPerlinNoise::gen_octaves(self.seed, 8, 82))
            } else {
                density(self.seed)
            }
        })
    }
}
fn inside(p: IVec3) -> bool {
    (0..32).contains(&p.x) && (0..256).contains(&p.y) && (0..32).contains(&p.z)
}
fn get(c: &Area, p: IVec3) -> u16 {
    c.block(p)
}
fn set(c: &mut Area, p: IVec3, id: u16) {
    c.put(p, id, 0);
}
fn neighbors(p: IVec3) -> impl Iterator<Item = IVec3> {
    [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
        .into_iter()
        .map(move |d| p + d)
}
fn is_water(id: u16) -> bool {
    matches!(id, FLUID_WATER_STILL | FLUID_WATER_FLOWING)
}
/// `BlockTags.PLACE_OVERWRITES`.
fn overwrites(id: u16) -> bool {
    traits::has(id, traits::OVERWRITE)
}
/// The generated height map counts blocks with a nonzero `lightBlock`.
pub(super) fn casts_shade(id: u16) -> bool {
    traits::has(id, traits::CASTS_SHADE)
}
/// `World.getHeightValue`: one above the top block with a nonzero `lightBlock`.
fn height_value(c: &Area, x: i32, z: i32) -> i32 {
    c.height(x, z)
}
use bta_core::{chunk::ChunkData, rng::JavaRandom};
/// A vein is the union of a row of overlapping ellipsoids through host stone.
fn vein(c: &mut Area, r: &mut JavaRandom, start: glam::DVec3, size: i32, ore: u16) {
    use crate::math::trig;
    use glam::DVec3;
    let angle = r.next_float() * std::f32::consts::PI;
    let width = size as f32 / 8.;
    let start = start + DVec3::new(8., 0., 8.);
    let world_x = f64::from(c.x_pos) * 16.;
    let world_z = f64::from(c.z_pos) * 16.;
    let x = (start.x + world_x) as f32;
    let z = (start.z + world_z) as f32;
    let dx = trig(angle, false) * width;
    let dz = trig(angle, true) * width;
    // WorldFeatureOre adds the offsets to absolute world coordinates in float precision.
    let from = DVec3::new(
        f64::from(x + dx) - world_x,
        start.y + f64::from(2 + r.next_int_bounded(3)),
        f64::from(z + dz) - world_z,
    );
    let end_offset = r.next_int_bounded(3);
    let to = DVec3::new(
        f64::from(x - dx) - world_x,
        start.y
            + f64::from(if matches!(ore, BLOCK_CLAY | PERMAICE) {
                2 + end_offset
            } else {
                2 - end_offset
            }),
        f64::from(z - dz) - world_z,
    );
    for i in 0..=size {
        let center = from + (to - from) * f64::from(i) / f64::from(size);
        let amplitude = r.next_double() * f64::from(size) / 16.;
        let radius = (f64::from(trig(i as f32 * std::f32::consts::PI / size as f32, false) + 1.)
            * amplitude
            + 1.)
            * 0.5;
        // Nether pockets of a streamed owner reach eight blocks past its neighbors.
        let (min, max) = if c.has_neighbors() {
            (glam::IVec3::new(-32, 0, -32), glam::IVec3::new(47, 255, 47))
        } else {
            (glam::IVec3::ZERO, glam::IVec3::new(31, 255, 31))
        };
        let lo = (center - radius).floor().as_ivec3().max(min);
        let hi = (center + radius).floor().as_ivec3().min(max);
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    let d = DVec3::new(x.into(), y.into(), z.into()) + 0.5 - center;
                    if (d / radius).length_squared() >= 1. {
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
                        set(c, pos, GRAVEL);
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
    let noise = g.tree_density();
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
        let y = height_value(c, x, z);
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
    // Java suppresses leaf-removal callbacks during tree placement.
    c.disable_leaf_decay = true;
    trees::place(c, &mut r, noise, b);
    c.disable_leaf_decay = false;
    plants::populate(c, &mut r, height, b);
}
fn snow(c: &mut Area) {
    for x in 8..24 {
        for z in 8..24 {
            snow_column(c, x, z);
        }
    }
    if c.has_live_neighbors() {
        // After its normal 16x16 pass, BTA revisits spillover columns whose
        // original snow owner was already populated before this decoration.
        for x in 0..32 {
            for z in 0..32 {
                if (!(8..24).contains(&x) || !(8..24).contains(&z))
                    && c.already_populated((x - 8) >> 4, (z - 8) >> 4)
                {
                    snow_column(c, x, z);
                }
            }
        }
    }
}

/// `ChunkDecoratorOverworld.applySnowAndIceForColumn`. The Beta preset has no canopy scan.
fn snow_column(c: &mut Area, x: i32, z: i32) {
    const WOOD: std::ops::RangeInclusive<u16> = 280..=287;
    const LEAVES: std::ops::RangeInclusive<u16> = 290..=300;
    const BOOKSHELF: u16 = 100;
    let y = height_value(c, x, z);
    let p = IVec3::new(x, y, z);
    let endless = c.world_type == crate::WorldType::OverworldWinter;
    let biome = c.biome_at(p);
    if !endless
        && !matches!(
            biome,
            TAIGA | TUNDRA | GLACIER | LEGACY_TUNDRA | LEGACY_TAIGA
        )
    {
        return;
    }
    let holds = |id| traits::has(id, traits::SOLID) && !matches!(id, ICE | PERMAICE);
    if y > 0 && y < 256 {
        if get(c, p) == AIR && holds(get(c, p - IVec3::Y)) {
            c.set_notify(p, LAYER_SNOW);
        }
        // GEN-08: below a tree, snow settles on every leaf layer and then on the first floor.
        let bottom = if c.world_type == crate::WorldType::OverworldBeta173 {
            y
        } else {
            (y - 32).max(1)
        };
        let mut canopy = false;
        for y in (bottom + 1..y).rev() {
            let q = IVec3::new(x, y, z);
            let here = get(c, q);
            if LEAVES.contains(&here) || WOOD.contains(&here) || here == BOOKSHELF {
                canopy = true;
                continue;
            }
            if here == LAYER_SNOW {
                continue;
            }
            if here != AIR {
                break;
            }
            let below = get(c, q - IVec3::Y);
            if !canopy || matches!(below, AIR | LAYER_SNOW) {
                continue;
            }
            if LEAVES.contains(&below) {
                c.set_notify(q, LAYER_SNOW);
            } else if holds(below) && !WOOD.contains(&below) && below != BOOKSHELF {
                c.set_notify(q, LAYER_SNOW);
                break;
            }
        }
    }
    let water = IVec3::new(x, c.world_type.ocean_y() as i32 - 1, z);
    if (endless || biome != GLACIER) && is_water(get(c, water)) {
        c.set_notify(water, ICE);
    }
}

pub(crate) fn grow_sapling(
    world: &mut crate::World,
    p: crate::BlockPos,
    r: &mut bta_core::rng::JavaRandom,
) -> bool {
    let changes = {
        let Some((mut area, at)) = Area::for_growth(world, p) else {
            return false;
        };
        let id = area.block(at);
        area.put(at, AIR, 0);
        trees::sapling(&mut area, at, id, r);
        if matches!(area.block(at), AIR | 310..=319) {
            drop(area);
            if matches!(id, 312 | 315) {
                // Both saplings are removed before testing clearance and reset on failure.
                world.set_block(p, id, 0);
            }
            return false;
        }
        area.into_growth_changes()
    };
    for (pos, id, meta) in changes {
        world.set_block(pos, id, meta);
    }
    true
}

pub(crate) fn entity(key: &str, p: crate::BlockPos) -> bta_core::nbt::Compound {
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
        base.height_map.fill(8);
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
    fn decorator_plant_light_and_substrate_rules() {
        {
            let base = std::sync::Arc::new(ChunkData::default());
            let mut area = Area::new(std::array::from_fn(|_| base.clone()));
            let algae = IVec3::new(8, 75, 8);
            let water = algae - IVec3::Y;
            set(&mut area, water, FLUID_WATER_STILL);
            set(&mut area, algae, 324);
            set(&mut area, algae + IVec3::Y, STONE);
            area.set_notify(algae + IVec3::X, STONE);
            assert_eq!(area.block(algae), 324);
            assert_eq!(area.block(water), FLUID_WATER_STILL);

            area.put(water, FLUID_WATER_FLOWING, 1);
            area.set_notify(algae + IVec3::X, AIR);
            assert_eq!(area.block(algae), AIR);
        }
        {
            // GEN-23
            let mut area = floor(SAND);
            let bush = IVec3::new(24, 71, 24);
            assert!(plants::can_stay(&area, bush, DEADBUSH));
            for x in 8..40 {
                for z in 8..40 {
                    set(&mut area, IVec3::new(x, 74, z), STONE);
                }
            }
            assert!(!plants::can_stay(&area, bush, DEADBUSH));
        }
        {
            // GEN-24: at world X 2 the radius-two rows can lose a leaf outside the corners.
            let full = |x: i32| {
                (0..32).all(|seed| {
                    let mut area = floor(GRASS);
                    let p = IVec3::new(24, 71, 24);
                    let p = p + IVec3::X * (x - area.world_pos(p).x);
                    trees::sapling(&mut area, p, 316, &mut JavaRandom::new(seed));
                    assert_eq!(area.block(p), LOG_OAK);
                    area.block(p + IVec3::Z * 2) != AIR && area.block(p - IVec3::Z * 2) != AIR
                })
            };
            assert!(full(9));
            assert!(!full(2));
        }
        {
            // GEN-25
            let p = IVec3::new(24, 71, 24);
            for (ground, grows) in [(GRASS, true), (DIRT_SCORCHED_RICH, false)] {
                for sapling in [310, 316] {
                    let mut area = floor(ground);
                    trees::sapling(&mut area, p, sapling, &mut JavaRandom::new(4));
                    assert_eq!(area.block(p) == LOG_OAK, grows, "{sapling} on {ground}");
                }
            }
        }
    }
    /// A level floor of one block with open sky above it.
    fn floor(id: u16) -> Area<'static> {
        let mut base = ChunkData::default();
        for x in 0..16 {
            for z in 0..16 {
                put(&mut base, x, 70, z, id);
            }
        }
        base.height_map.fill(71);
        let base = std::sync::Arc::new(base);
        Area::new(std::array::from_fn(|_| base.clone()))
    }
    #[test]
    fn biome_trees_cacti_and_flower_patches() {
        {
            let outback = features(OUTBACK);
            for id in [SPINIFEX, LOG_EUCALYPTUS] {
                assert!(outback.contains(&id), "missing {id}");
            }
            assert!(!outback.contains(&CACTUS) && !outback.contains(&DEADBUSH));
            let desert = features(DESERT);
            assert!(desert.contains(&CACTUS) && desert.contains(&DEADBUSH));
        }
        {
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
}
