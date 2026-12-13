//! Biome.getBiomeCoords and the biome-specific branch of WorldType.getInitialSpawnLocation.
use super::{WorldGenerator, WorldType};
use crate::BlockPos;
use bta_core::rng::JavaRandom;

impl WorldGenerator {
    fn matches_starting_biome(&self, biome: &str, x: i32, z: i32) -> bool {
        self.terrain
            .as_ref()
            .map_or("minecraft:overworld.plains", |g| g.climate.biome_at(x, z))
            == biome
    }

    fn biome_origin(&self, biome: &str) -> Option<(i32, i32)> {
        if self.matches_starting_biome(biome, 0, 0) {
            return Some((0, 0));
        }
        // Each square starts and ends at (-1,-1) in chunk coordinates.
        let (mut x, mut z) = (-16, -16);
        for length in 2..1026 {
            for (dx, dz) in [(0, 16), (16, 0), (0, -16), (-16, 0)] {
                for _ in 0..length {
                    x += dx;
                    z += dz;
                    if self.matches_starting_biome(biome, x, z) {
                        return Some((x, z));
                    }
                }
            }
        }
        None
    }

    pub(crate) fn spawn_in_biome(&self, biome: &str) -> Option<BlockPos> {
        if self.world_type.is_nether()
            || matches!(
                self.world_type,
                WorldType::OverworldIndev
                    | WorldType::OverworldSkyblock
                    | WorldType::Debug
                    | WorldType::Empty
            )
        {
            return None;
        }
        let (mut x, mut z) = self.biome_origin(biome)?;
        let mut random = JavaRandom::new(self.seed);
        let mut visited = rustc_hash::FxHashSet::default();
        let mut attempts = 10_000;
        while attempts > 0 {
            x += random.next_int_bounded(64) - random.next_int_bounded(64);
            z += random.next_int_bounded(64) - random.next_int_bounded(64);
            // Java charges an attempt only for a column in the requested biome.
            if !self.matches_starting_biome(biome, x, z) {
                continue;
            }
            attempts -= 1;
            let p = BlockPos { x, y: 0, z };
            // World.getHeightValue returns 0 for an unloaded chunk. Only the
            // subsequent block lookup at y=0 loads it, after the biome check.
            if visited.insert(p.chunk()) {
                continue;
            }
            let chunk = self.base_cache.sample(self, p.chunk());
            let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
            let height = chunk.height_at(lx, lz) as usize;
            if height == 0 {
                continue;
            }
            let above = chunk.get_block(lx, height, lz);
            if self.table.is_opaque(chunk.get_block(lx, height - 1, lz))
                && !self.table.is_solid(above)
                && !self.table.is_liquid(above)
            {
                return Some(BlockPos {
                    x,
                    y: height as i32 - 1,
                    z,
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use WorldType::*;

    // Separate RealHeadlessWorld per row, seed 42. Reusing a world changes
    // which chunks World.getHeightValue can see at the start of the walk.
    type Case = (WorldType, &'static str, (i32, i32), (i32, i32, i32));
    #[rustfmt::skip]
    const CASES: &[Case] = &[
        (OverworldExtended, "minecraft:overworld.taiga", (2304, 944), (3151, 125, 1819)),
        (OverworldExtended, "minecraft:overworld.boreal_forest", (1888, 1296), (2818, 127, 2199)),
        (OverworldExtended, "minecraft:overworld.birch_forest", (176, 16), (-678, 132, 518)),
        (OverworldExtended, "minecraft:overworld.seasonal_forest", (80, -16), (119, 137, 25)),
        (OverworldExtended, "minecraft:overworld.forest", (0, 0), (39, 136, 41)),
        (OverworldExtended, "minecraft:overworld.plains", (224, 112), (263, 135, 153)),
        (OverworldExtended, "minecraft:overworld.desert", (208, 608), (-407, 135, 1187)),
        (OverworldExtended, "minecraft:overworld.caatinga.plains", (64, 400), (137, 141, 1027)),
        (OverworldExtended, "minecraft:overworld.rainforest", (16, 96), (525, 131, 684)),
        (OverworldDefault, "minecraft:overworld.taiga", (2304, 944), (3151, 65, 1819)),
        (OverworldDefault, "minecraft:overworld.boreal_forest", (1888, 1296), (2818, 63, 2199)),
        (OverworldDefault, "minecraft:overworld.birch_forest", (176, 16), (-678, 67, 518)),
        (OverworldDefault, "minecraft:overworld.seasonal_forest", (80, -16), (119, 81, 25)),
        (OverworldDefault, "minecraft:overworld.forest", (0, 0), (39, 85, 41)),
        (OverworldDefault, "minecraft:overworld.plains", (224, 112), (263, 69, 153)),
        (OverworldDefault, "minecraft:overworld.desert", (208, 608), (-407, 69, 1187)),
        (OverworldDefault, "minecraft:overworld.caatinga.plains", (64, 400), (137, 67, 1027)),
        (OverworldDefault, "minecraft:overworld.rainforest", (16, 96), (525, 68, 684)),
        (Flat, "minecraft:overworld.plains", (0, 0), (39, 6, 41)),
        (OverworldBeta173, "minecraft:overworld.legacy.desert", (48, 160), (496, 64, 447)),
        (OverworldBeta173, "minecraft:overworld.legacy.taiga", (1120, 544), (1159, 87, 585)),
        (OverworldBeta173, "minecraft:overworld.legacy.forest", (0, 16), (212, 69, 53)),
        (OverworldBeta173, "minecraft:overworld.legacy.seasonal_forest", (16, 48), (55, 71, 89)),
        (OverworldBeta173, "minecraft:overworld.legacy.rainforest", (0, 0), (292, 63, 82)),
        (OverworldFloating, "minecraft:overworld.taiga", (4592, 1888), (5013, 174, 2133)),
        (OverworldFloating, "minecraft:overworld.boreal_forest", (3776, 2592), (4323, 91, 3155)),
        (OverworldFloating, "minecraft:overworld.birch_forest", (336, -16), (375, 82, 25)),
        (OverworldFloating, "minecraft:overworld.seasonal_forest", (64, 64), (276, 203, 101)),
        (OverworldFloating, "minecraft:overworld.forest", (0, 0), (263, 222, 167)),
        (OverworldFloating, "minecraft:overworld.plains", (448, 448), (673, 233, 1195)),
        (OverworldFloating, "minecraft:overworld.desert", (464, 1200), (566, 218, 1986)),
        (OverworldFloating, "minecraft:overworld.caatinga.plains", (208, 784), (442, 188, 1558)),
        (OverworldFloating, "minecraft:overworld.rainforest", (0, 176), (39, 221, 217)),
    ];

    #[test]
    fn biome_start_matches_java_seed_42() {
        for &(kind, biome, origin, spawn) in CASES {
            let generator = WorldGenerator::new(42, kind);
            assert_eq!(
                generator.biome_origin(biome),
                Some(origin),
                "{kind:?} {biome}"
            );
            let p = generator.spawn_in_biome(biome).unwrap();
            assert_eq!((p.x, p.y, p.z), spawn, "{kind:?} {biome}");
        }
    }
}
