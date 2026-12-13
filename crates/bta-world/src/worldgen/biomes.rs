use super::ChunkData;
use crate::ids::*;
use bta_core::chunk::ChunkSection;
use bta_core::noise::{FractalNoise2D, SimplexNoise};
pub(crate) const RAINFOREST: i8 = 33;
pub(crate) const SWAMPLAND: i8 = 37;
pub(crate) const SEASONAL_FOREST: i8 = 35;
pub(crate) const FOREST: i8 = 15;
pub(crate) const GRASSLANDS: i8 = 17;
pub(crate) const OUTBACK: i8 = 30;
pub(crate) const SHRUBLAND: i8 = 36;
pub(crate) const TAIGA: i8 = 39;
pub(crate) const BOREAL_FOREST: i8 = 11;
pub(crate) const DESERT: i8 = 14;
pub(crate) const PLAINS: i8 = 32;
pub(crate) const GLACIER: i8 = 16;
pub(crate) const TUNDRA: i8 = 40;
pub(crate) const MEADOW: i8 = 29;
pub(crate) const BIRCH_FOREST: i8 = 10;
pub(crate) const RETRO: i8 = 34;
pub(crate) const HELL: i8 = 18;
pub(crate) const SWAMPLAND_MUDDY: i8 = 38;
pub(crate) const OUTBACK_GRASSY: i8 = 31;
pub(crate) const CAATINGA: i8 = 12;
pub(crate) const CAATINGA_PLAINS: i8 = 13;
pub(crate) const LEGACY_DESERT: i8 = 19;
pub(crate) const LEGACY_FOREST: i8 = 20;
pub(crate) const LEGACY_PLAINS: i8 = 21;
pub(crate) const LEGACY_RAINFOREST: i8 = 22;
pub(crate) const LEGACY_SAVANNA: i8 = 23;
pub(crate) const LEGACY_SEASONAL_FOREST: i8 = 24;
pub(crate) const LEGACY_SHRUBLAND: i8 = 25;
pub(crate) const LEGACY_SWAMPLAND: i8 = 26;
pub(crate) const LEGACY_TAIGA: i8 = 27;
pub(crate) const LEGACY_TUNDRA: i8 = 28;
fn key(id: i8) -> &'static str {
    match id {
        LEGACY_DESERT => "minecraft:overworld.legacy.desert",
        LEGACY_FOREST => "minecraft:overworld.legacy.forest",
        LEGACY_PLAINS => "minecraft:overworld.legacy.plains",
        LEGACY_RAINFOREST => "minecraft:overworld.legacy.rainforest",
        LEGACY_SAVANNA => "minecraft:overworld.legacy.savanna",
        LEGACY_SEASONAL_FOREST => "minecraft:overworld.legacy.seasonal_forest",
        LEGACY_SHRUBLAND => "minecraft:overworld.legacy.shrubland",
        LEGACY_SWAMPLAND => "minecraft:overworld.legacy.swampland",
        LEGACY_TAIGA => "minecraft:overworld.legacy.taiga",
        LEGACY_TUNDRA => "minecraft:overworld.legacy.tundra",
        RAINFOREST => "minecraft:overworld.rainforest",
        SWAMPLAND => "minecraft:overworld.swampland",
        SEASONAL_FOREST => "minecraft:overworld.seasonal_forest",
        FOREST => "minecraft:overworld.forest",
        GRASSLANDS => "minecraft:overworld.grasslands",
        OUTBACK => "minecraft:overworld.outback",
        SHRUBLAND => "minecraft:overworld.shrubland",
        TAIGA => "minecraft:overworld.taiga",
        BOREAL_FOREST => "minecraft:overworld.boreal_forest",
        DESERT => "minecraft:overworld.desert",
        PLAINS => "minecraft:overworld.plains",
        GLACIER => "minecraft:overworld.glacier",
        TUNDRA => "minecraft:overworld.tundra",
        MEADOW => "minecraft:overworld.meadow",
        BIRCH_FOREST => "minecraft:overworld.birch_forest",
        RETRO => "minecraft:overworld.retro",
        HELL => "minecraft:overworld.hell",
        SWAMPLAND_MUDDY => "minecraft:overworld.swampland.muddy",
        OUTBACK_GRASSY => "minecraft:overworld.outback.grassy",
        CAATINGA => "minecraft:overworld.caatinga",
        CAATINGA_PLAINS => "minecraft:overworld.caatinga.plains",
        _ => unreachable!("provider returned an unregistered biome"),
    }
}
/// Whether `Registries.BIOMES` of the pinned client holds this key.
pub(crate) fn is_registered(name: &str) -> bool {
    const NETHER: [&str; 9] = [
        "crag",
        "volcanic_islands",
        "sulfur_pools",
        "crystal_plains",
        "crystal_forest",
        "old_world",
        "old_world.desert",
        "shelf",
        "legacy.hell",
    ];
    if name == "minecraft:drift.drift" {
        return true;
    }
    if let Some(nether) = name.strip_prefix("minecraft:nether.") {
        return NETHER.contains(&nether);
    }
    (BIRCH_FOREST..=TUNDRA).any(|id| key(id) == name)
}
const RANGES: &[(i8, [f64; 6])] = &[
    (GLACIER, [0.0, 0.3, 0.0, 0.01, 0.0, 1.0]),
    (TUNDRA, [0.0, 0.3, 0.01, 0.1, 0.0, 1.0]),
    (TAIGA, [0.0, 0.3, 0.1, 1.0, 0.0, 1.0]),
    (BOREAL_FOREST, [0.3, 0.5, 0.05, 1.0, 0.0, 1.0]),
    (GRASSLANDS, [0.5, 0.98, 0.0, 0.05, 0.0, 1.0]),
    (MEADOW, [0.3, 0.5, 0.0, 0.05, 0.0, 1.0]),
    (BIRCH_FOREST, [0.5, 0.75, 0.3, 0.5, 0.0, 1.0]),
    (SHRUBLAND, [0.5, 0.75, 0.05, 0.3, 0.0, 1.0]),
    (SEASONAL_FOREST, [0.5, 0.75, 0.5, 1.0, 0.0, 1.0]),
    (SWAMPLAND, [0.75, 0.95, 0.85, 1.0, 0.0, 1.0]),
    (FOREST, [0.75, 0.95, 0.4, 0.85, 0.0, 1.0]),
    (FOREST, [0.95, 1.0, 0.4, 0.85, 0.0, 1.0]),
    (PLAINS, [0.75, 1.0, 0.1, 0.4, 0.0, 1.0]),
    (DESERT, [0.85, 1.0, 0.0, 0.01, 0.0, 1.0]),
    (OUTBACK, [0.75, 0.9, 0.0, 0.2, 0.0, 0.95]),
    (OUTBACK_GRASSY, [0.75, 0.9, 0.0, 0.2, 0.95, 1.0]),
    (CAATINGA, [0.9, 1.0, 0.01, 0.2, 0.1, 1.0]),
    (CAATINGA_PLAINS, [0.9, 1.0, 0.01, 0.2, 0.0, 0.1]),
    (RAINFOREST, [0.95, 1.0, 0.85, 1.0, 0.0, 1.0]),
];
pub(super) struct Climate {
    kind: super::WorldType,
    fields: [FractalNoise2D<SimplexNoise>; 4],
}
impl Climate {
    pub(crate) fn new(seed: i64, kind: super::WorldType) -> Self {
        let beta = kind == super::WorldType::OverworldBeta173;
        Self {
            kind,
            fields: [
                (9871, 4, 0.25),
                (39811, 4, if beta { 1. / 3. } else { 0.3 }),
                (1, 4, 0.3),
                (
                    543321,
                    if beta { 4 } else { 2 },
                    if beta {
                        1. / 1.7
                    } else if kind == super::WorldType::OverworldFloating {
                        0.025
                    } else {
                        1.
                    },
                ),
            ]
            .map(|(mult, n, l)| {
                let mut f =
                    FractalNoise2D::new(SimplexNoise::gen_octaves(seed.wrapping_mul(mult), n, 0));
                f.lacunarity = l;
                f
            }),
        }
    }
    pub(crate) fn fill(&self, c: &mut ChunkData) -> [i8; 256] {
        let origin = [c.x_pos, c.z_pos].map(|v| f64::from(v.wrapping_mul(16)));
        let ids = self.sample(origin, [16; 2], &mut c.temperature_map, &mut c.humidity_map);
        store(c, &ids);
        ids
    }

    pub(super) fn biome_at(&self, x: i32, z: i32) -> &'static str {
        let ids = self.sample([x as f64, z as f64], [1; 2], &mut [0.; 1], &mut [0.; 1]);
        key(ids[0])
    }

    fn sample<const N: usize>(
        &self,
        origin: [f64; 2],
        size: [usize; 2],
        temperatures: &mut [f64; N],
        humidity: &mut [f64; N],
    ) -> [i8; N] {
        let sample = |index: usize, scale: f64| {
            let mut out = [0.; N];
            self.fields[index].add_region_2d(&mut out, origin, size, [scale; 2], 1.);
            out
        };
        use super::WorldType::*;
        if matches!(
            self.kind,
            OverworldHell | OverworldRetro | OverworldIndev | OverworldClassic
        ) {
            temperatures.fill(1.);
            humidity.fill(1.);
            let ids = [if self.kind == OverworldHell {
                HELL
            } else {
                RETRO
            }; N];
            return ids;
        }
        if self.kind == OverworldBeta173 {
            let t = sample(0, 0.025);
            let h = sample(1, 0.05);
            let f = sample(3, 0.25);
            let ids = std::array::from_fn(|i| {
                let fuzz = f[i] * 1.1 + 0.5;
                let t =
                    (1. - (1. - ((t[i] * 0.15 + 0.7) * 0.99 + fuzz * 0.01)).powi(2)).clamp(0., 1.);
                let h = ((h[i] * 0.15 + 0.5) * 0.998 + fuzz * 0.002).clamp(0., 1.);
                temperatures[i] = t;
                humidity[i] = h;
                let wet = h * t;
                if t < 0.1 {
                    LEGACY_TUNDRA
                } else if wet < 0.2 {
                    if t < 0.5 {
                        LEGACY_TUNDRA
                    } else if t < 0.95 {
                        LEGACY_SAVANNA
                    } else {
                        LEGACY_DESERT
                    }
                } else if wet > 0.5 && t < 0.7 {
                    LEGACY_SWAMPLAND
                } else if t < 0.5 {
                    LEGACY_TAIGA
                } else if t < 0.97 {
                    if wet < 0.35 {
                        LEGACY_SHRUBLAND
                    } else {
                        LEGACY_FOREST
                    }
                } else if wet < 0.45 {
                    LEGACY_PLAINS
                } else if wet < 0.9 {
                    LEGACY_SEASONAL_FOREST
                } else {
                    LEGACY_RAINFOREST
                }
            });
            return ids;
        }
        let floating = self.kind == OverworldFloating;
        let t = sample(0, if floating { 0.00625 } else { 0.0125 });
        let h = sample(1, if floating { 0.0125 } else { 0.025 });
        let v = sample(2, 0.25);
        let fuzz = sample(3, if floating { 8. } else { 0.25 });
        std::array::from_fn(|i| {
            let f = (fuzz[i] * 1.1 + 0.5) * 0.01;
            let temp = ((t[i] * 0.15 + 0.7) * 0.99 + f).clamp(0., 1.);
            let humid = ((h[i] * 0.15 + 0.5) * 0.99 + f).clamp(0., 1.);
            temperatures[i] = temp;
            humidity[i] = humid;
            lookup(temp, humid, v[i] * 0.15 + 0.5)
        })
    }
}
fn lookup(t: f64, h: f64, v: f64) -> i8 {
    let quantize = |n: f64| (n * 50.).floor().clamp(0., 49.) / 50.;
    let [t, h, v] = [t, h * t, v].map(quantize);
    RANGES
        .iter()
        .rev()
        .find(|(_, [a, b, c, d, e, f])| {
            (*a..*b).contains(&t) && (*c..*d).contains(&h) && (*e..*f).contains(&v)
        })
        .expect("complete biome ranges")
        .0
}
/// Biomes of an omitted section. Generated sections repeat one biome map through the whole
/// column, so GEN-18 takes it from the closest stored section, below first.
pub(crate) fn omitted_section<S: std::ops::Deref<Target = ChunkSection>>(
    sections: &[Option<S>; 16],
    y: usize,
) -> [i8; 512] {
    let (below, above) = sections.split_at(y);
    let (layer, section) = match below.iter().rev().flatten().next() {
        Some(s) => (256, s),
        None => match above.iter().flatten().next() {
            Some(s) => (0, s),
            None => return [-1; 512],
        },
    };
    let mut map = [0; 512];
    map[..256].copy_from_slice(&section.biome_map[layer..layer + 256]);
    map.copy_within(..256, 256);
    map
}
pub(super) fn store(c: &mut ChunkData, ids: &[i8; 256]) {
    let mut map = [0i8; 512];
    for x in 0..16 {
        for z in 0..16 {
            let id = ids[x * 16 + z];
            map[x + 16 * z] = id;
            map[256 + x + 16 * z] = id;
            c.biome_registry.entry(key(id).into()).or_insert(id.into());
        }
    }
    for s in c.sections.iter_mut().flatten() {
        s.biome_map = map;
    }
}
pub(super) fn surface(id: i8) -> (u16, u16) {
    match id {
        RETRO => (201, DIRT),
        HELL => (DIRT_SCORCHED, DIRT_SCORCHED),
        DESERT | LEGACY_DESERT => (SAND, SAND),
        GLACIER => (BLOCK_SNOW, BLOCK_SNOW),
        OUTBACK => (DIRT_SCORCHED, DIRT_SCORCHED),
        OUTBACK_GRASSY => (GRASS_SCORCHED, DIRT_SCORCHED),
        CAATINGA | CAATINGA_PLAINS => (MUD_BAKED, MUD_BAKED),
        _ => (GRASS, DIRT),
    }
}
