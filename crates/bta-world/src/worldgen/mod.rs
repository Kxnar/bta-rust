pub mod biomes;
mod caves;
mod classic;
pub(crate) mod decorator;
mod flat;
mod ice;
mod nether;
mod overworld;
mod skyblock;
mod starting_biome;
use crate::{BlockTable, lighting::solve_chunk_lighting};
use bta_core::chunk::{ChunkData, ChunkSection};
use std::sync::Arc;

mod world_type;
pub use world_type::WorldType;
#[derive(Clone)]
pub struct WorldGenerator {
    pub seed: i64,
    pub world_type: WorldType,
    nether: Option<Arc<nether::Nether>>,
    terrain: Option<Arc<overworld::Overworld>>,
    base_cache: Arc<decorator::TerrainCache>,
    tree_density: Arc<std::sync::OnceLock<decorator::Density>>,
    table: BlockTable,
}
impl WorldGenerator {
    pub fn new(seed: i64, world_type: WorldType) -> Self {
        Self::with_table(seed, world_type, BlockTable::default())
    }
    pub(crate) fn with_table(seed: i64, world_type: WorldType, table: BlockTable) -> Self {
        Self {
            seed,
            world_type,
            base_cache: Default::default(),
            tree_density: Default::default(),
            nether: world_type
                .is_nether()
                .then(|| Arc::new(nether::Nether::new(seed, world_type))),
            terrain: (!matches!(
                world_type,
                WorldType::Flat
                    | WorldType::Empty
                    | WorldType::Debug
                    | WorldType::Nether
                    | WorldType::NetherBeta173
                    | WorldType::NetherSkyblock
            ))
            .then(|| Arc::new(overworld::Overworld::new(seed, world_type))),
            table,
        }
    }
    pub(crate) fn set_table(&mut self, table: BlockTable) {
        self.table = table;
    }
    /// The modern Nether provider returns raw downfall noise for unloaded-point queries.
    /// Generated chunks store a normalized humidity map instead.
    pub fn provider_humidity(&self, x: i32, z: i32, chunk: &ChunkData) -> f64 {
        if self.world_type == WorldType::Nether {
            return self.nether.as_ref().unwrap().point_humidity(x, z);
        }
        chunk.humidity_map[((x & 15) * 16 + (z & 15)) as usize]
    }
    /// WorldType.getInitialSpawnLocation walks seeded columns, testing from the
    /// top down. The saved coordinate is the supporting block, including when
    /// an exposed cave floor is the first valid sand in the column.
    pub(crate) fn natural_spawn(&self) -> Option<crate::BlockPos> {
        use crate::{
            BlockPos, ChunkPos,
            ids::{GRASS, SAND},
        };
        use WorldType::*;
        if matches!(
            self.world_type,
            Empty
                | Debug
                | Nether
                | NetherBeta173
                | NetherSkyblock
                | OverworldIndev
                | OverworldSkyblock
        ) {
            return None;
        }
        let mut random = bta_core::rng::JavaRandom::new(self.seed);
        let (mut x, mut z) = (0, 0);
        for remaining in (1..=10_000).rev() {
            x += random.next_int_bounded(64) - random.next_int_bounded(64);
            z += random.next_int_bounded(64) - random.next_int_bounded(64);
            let base = self.base_cache.sample(
                self,
                ChunkPos {
                    x: x >> 4,
                    z: z >> 4,
                },
            );
            let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
            for y in (0..self.world_type.height()).rev() {
                let ground = base.get_block(lx, y, lz);
                let valid = match self.world_type {
                    // WorldTypeFlat.isValidSpawn (WORLD-13).
                    OverworldInland | Flat => ground == GRASS,
                    OverworldFloating => self.table.is_opaque(ground) && base.height_at(lx, lz) > 0,
                    _ => ground == SAND,
                };
                if valid || (remaining < 2500 && self.table.is_opaque(ground)) {
                    let above = base.get_block(lx, y + 1, lz);
                    if !self.table.is_collidable(above) && !self.table.is_liquid(above) {
                        return Some(BlockPos { x, y: y as i32, z });
                    }
                }
            }
        }
        let origin = self.base_cache.sample(self, ChunkPos::default());
        Some(BlockPos {
            x: 0,
            y: i32::from(origin.height_at(0, 0)) - 1,
            z: 0,
        })
    }
    /// What the world type's biome provider answers for one column of chunk
    /// sections, without generating terrain.
    pub(crate) fn climate(&self, cx: i32, cz: i32) -> ChunkData {
        use WorldType::*;
        let mut c = ChunkData {
            x_pos: cx,
            z_pos: cz,
            sections: std::array::from_fn(|i| Some(Box::new(ChunkSection::new(i as u8)))),
            ..Default::default()
        };
        match self.world_type {
            NetherBeta173 => nether::beta_climate(&mut c),
            Flat => {
                c.temperature_map.fill(0.5);
                biomes::store(&mut c, &[biomes::PLAINS; 256]);
            }
            Empty | Debug | OverworldSkyblock => {
                c.temperature_map.fill(1.);
                c.humidity_map.fill(1.);
                biomes::store(&mut c, &[biomes::PLAINS; 256]);
            }
            _ => {
                if let Some(nether) = &self.nether {
                    nether.biomes(&mut c);
                } else if let Some(terrain) = &self.terrain {
                    terrain.climate(&mut c);
                }
            }
        }
        c
    }
    pub fn generate(&self, cx: i32, cz: i32) -> ChunkData {
        let mut c = self.generate_unlit(cx, cz);
        solve_chunk_lighting(&mut c, &self.table, self.world_type.has_sky());
        c
    }
    /// Base terrain as observed by BTA's seed viewer, whose chunk provider
    /// returns blank chunks for world-level biome lookups during generation.
    pub fn generate_seed_viewer(&self, cx: i32, cz: i32) -> ChunkData {
        let mut c = self.base(cx, cz, true);
        solve_chunk_lighting(&mut c, &self.table, self.world_type.has_sky());
        c
    }
    /// Base terrain without lighting; used by the decorator neighbor cache and
    /// `prepare` before `decorate_with_table` performs the single final light solve.
    pub(crate) fn generate_unlit(&self, cx: i32, cz: i32) -> ChunkData {
        self.base(cx, cz, false)
    }
    fn base(&self, cx: i32, cz: i32, seed_viewer: bool) -> ChunkData {
        let max_sections = (self.world_type.height() / 16).clamp(1, 16);
        let mut c = ChunkData {
            x_pos: cx,
            z_pos: cz,
            sections: std::array::from_fn(|i| {
                (i < max_sections).then(|| Box::new(ChunkSection::new(i as u8)))
            }),
            ..Default::default()
        };
        if self.world_type.is_skyblock() {
            if let Some(nether) = &self.nether {
                nether.biomes(&mut c);
            } else {
                c.temperature_map.fill(1.);
                c.humidity_map.fill(1.);
                biomes::store(&mut c, &[biomes::PLAINS; 256]);
            }
            skyblock::fill(&mut c, self.world_type.is_nether());
        } else if let Some(nether) = &self.nether {
            nether.fill(&mut c, self.seed, seed_viewer);
        } else if let Some(g) = &self.terrain {
            g.fill(&mut c, self.world_type.height(), self.seed, seed_viewer);
        } else if matches!(self.world_type, WorldType::Empty | WorldType::Debug) {
            c.temperature_map.fill(1.);
            c.humidity_map.fill(1.);
            biomes::store(&mut c, &[biomes::PLAINS; 256]);
        } else {
            flat::fill(&mut c);
            c.height_map.fill(7);
        }
        if self.nether.is_some() || self.terrain.is_some() || self.world_type.is_skyblock() {
            // Chunk.recalcHeightmapAndLightmap runs before decoration.
            let top = self.world_type.height().min(255);
            for z in 0..16 {
                for x in 0..16 {
                    let mut h = 0i16;
                    for y in (0..top).rev() {
                        let id = c.get_block(x, y, z) & 0x3fff;
                        if decorator::casts_shade(id) {
                            h = (y as i16) + 1;
                            break;
                        }
                    }
                    c.height_map[x + 16 * z] = h;
                }
            }
        }
        c
    }
    pub fn decorate(&self, c: &mut ChunkData) {
        self.decorate_with_table(c, &self.table);
    }
    pub(crate) fn decorate_with_table(&self, c: &mut ChunkData, table: &BlockTable) {
        self.decorate_using_seeds(c, table, &[]);
    }
    /// Replay the independent java.util.Random constructors used by swamp trees.
    /// Seeds follow population order across the four origins contributing to this
    /// chunk. Missing entries use the ordinary native position seed.
    pub fn decorate_with_swamp_seeds(&self, c: &mut ChunkData, seeds: &[i64]) {
        self.decorate_using_seeds(c, &self.table, seeds);
    }
    fn decorate_using_seeds(&self, c: &mut ChunkData, table: &BlockTable, seeds: &[i64]) {
        if c.terrain_populated {
            return;
        }
        if self.terrain.is_some() || self.nether.is_some() {
            decorator::populate_region(self, c, self.world_type.height(), seeds);
            solve_chunk_lighting(c, table, self.world_type.has_sky());
            if self.nether.is_none() && !self.world_type.is_skyblock() {
                crate::entities::populate_animals(c, feature_seed(self.seed, c.x_pos, c.z_pos));
            }
        } else {
            if self.world_type == WorldType::Debug {
                fill_debug_grid(c, self.seed);
            }
            if self.world_type == WorldType::Empty && (c.x_pos, c.z_pos) == (0, 0) {
                put(c, 0, 0, 0, crate::ids::BEDROCK);
            }
            solve_chunk_lighting(c, table, self.world_type.has_sky());
        }
        c.terrain_populated = true;
    }
}
/// GEN-05: IDs registered by the pinned build. Live block tables only hold blocks with
/// loaded assets. Air belongs to the grid too and keeps the metadata of its row.
const fn registered_block(id: u16) -> bool {
    matches!(id,
        0..=7 | 10..=18 | 20..=21 | 30 | 40..=46 | 50..=51 | 60 | 70 | 80..=81 | 90..=91 | 100
        | 110..=111 | 120..=137 | 140..=177 | 180 | 190..=192 | 200..=202 | 210 | 220..=222
        | 225..=226 | 230..=233 | 240..=243 | 250..=251 | 260..=261 | 270..=273 | 280..=287
        | 290..=300 | 310..=324 | 330..=335 | 340..=341 | 350..=354 | 360..=364 | 370..=374
        | 380..=384 | 390..=394 | 400..=404 | 410..=414 | 420..=422 | 430..=440 | 450
        | 460..=461 | 470..=472 | 480 | 490..=493 | 500..=501 | 510..=512 | 520..=525 | 530
        | 540..=542 | 550 | 560..=561 | 570..=574 | 580 | 590..=601 | 610..=611 | 620
        | 630..=634 | 640..=641 | 650 | 660..=663 | 670..=671 | 680..=683 | 690..=691 | 700
        | 710..=714 | 720..=723 | 730..=731 | 740..=741 | 750 | 760 | 770..=772 | 780
        | 790..=793 | 800..=811 | 820..=827 | 830..=831 | 840..=841 | 850..=853 | 860..=867
        | 870..=874 | 880 | 890..=892 | 900 | 910 | 920..=923 | 998..=1021 | 1025
        | 1030..=1041 | 1048..=1055 | 1060..=1063 | 1065 | 1070..=1072 | 1075..=1082
        | 1085..=1092 | 1098 | 1100..=1105 | 1110..=1129)
}
fn fill_debug_grid(c: &mut ChunkData, seed: i64) {
    use bta_core::nbt::{Compound, NbtTag as Tag};

    let mut rng = bta_core::rng::JavaRandom::new(feature_seed(seed, c.x_pos, c.z_pos));
    let section = c.sections[0].get_or_insert_with(|| Box::new(ChunkSection::new(0)));
    for x in (0..16).step_by(2) {
        let id = i64::from(c.x_pos) * 8 + x as i64 / 2;
        let Ok(id) = u16::try_from(id) else { continue };
        if id == crate::ids::REDSTONE_WIRE || !registered_block(id) {
            continue;
        }
        // ChunkDecoratorDebug places through Chunk.setBlockIDWithMetadata.
        // Fire dies without a drop. Unsupported torches, cactus and powered
        // rails drop items, including active torches from the idle row.
        if matches!(id, 630 | 633 | 634) {
            continue;
        }
        for z in (0..16).step_by(2) {
            let metadata = (i64::from(c.z_pos) * 8 + z as i64 / 2) as u8;
            let pos = crate::BlockPos {
                x: c.x_pos * 16 + x as i32,
                y: 0,
                z: c.z_pos.wrapping_mul(16).wrapping_add(z as i32),
            };
            let (block, data) = match id {
                60 | 460 | 461 | 541 | 750 => {
                    let item = if id == 460 { 461 } else { id };
                    c.entities.push(crate::entities::generated_drop(
                        crate::ItemStack::new(item, 1),
                        glam::DVec3::new(f64::from(pos.x) + 0.5, 0.5, f64::from(pos.z) + 0.5),
                        &mut rng,
                    ));
                    continue;
                }
                520 | 521 | 524 => {
                    let base = crate::redstone::piston_base_data(id, metadata);
                    if base & 64 == 0 {
                        (id, metadata)
                    } else {
                        // The retracting head is part of the moving tile.
                        // Its stored base has the extended bit cleared.
                        c.tile_entities.push(Tag::Compound(Compound::from([
                            ("id".into(), Tag::String("minecraft:piston_moving".into())),
                            ("x".into(), Tag::Int(pos.x)),
                            ("y".into(), Tag::Int(pos.y)),
                            ("z".into(), Tag::Int(pos.z)),
                            ("blockId".into(), Tag::Int(id.into())),
                            ("blockData".into(), Tag::Int((base & !64).into())),
                            ("facing".into(), Tag::Int((base & 7).into())),
                            ("lifetime".into(), Tag::Int(0)),
                            ("extending".into(), Tag::Byte(0)),
                        ])));
                        (523, base)
                    }
                }
                // Isolated rails turn east-west.
                540 => (id, 1),
                542 => (id, 1 | (metadata & 8)),
                561 => {
                    let tile = crate::containers::Container::empty(id).unwrap();
                    c.tile_entities.push(tile.encode(pos, None));
                    (id, metadata & !8)
                }
                851 => (850, metadata),
                _ => (id, metadata),
            };
            section.set_block(x, 0, z, block);
            section.set_meta(x, 0, z, data);
        }
    }
    ensure_debug_display_tiles(c);
}

// Chunk.setBlockIDWithMetadata creates these tiles, and Chunk.getTileEntity
// recreates missing ones on lookup. Rust enumerates tags for rendering, so
// also check the original grid cells when importing older Debug chunks.
pub(crate) fn ensure_debug_display_tiles(c: &mut ChunkData) -> bool {
    let before = c.tile_entities.len();
    for x in (0..16).step_by(2) {
        let column = i64::from(c.x_pos) * 8 + x as i64 / 2;
        if !matches!(column, 640 | 710..=714 | 874 | 920..=923 | 1010..=1021 | 1025 | 1075..=1082) {
            continue;
        }
        let tile = crate::containers::Container::empty(column as u16);
        if tile.is_none() && column != i64::from(crate::ids::THERMAL_VENT) {
            continue; // Upper statue halves have no tile.
        };
        for z in (0..16).step_by(2) {
            if c.get_block(x, 0, z) != column as u16 {
                continue;
            }
            let pos = crate::BlockPos {
                x: column as i32 * 2,
                y: 0,
                z: c.z_pos.wrapping_mul(16) + z as i32,
            };
            if !c.tile_entities[..before]
                .iter()
                .any(|tag| crate::containers::position(tag) == Some(pos))
            {
                c.tile_entities.push(match &tile {
                    Some(tile) => tile.encode(pos, None),
                    None => bta_core::nbt::NbtTag::Compound(decorator::entity(
                        "minecraft:thermal_vent",
                        pos,
                    )),
                });
            }
        }
    }
    c.tile_entities.len() != before
}

fn put(c: &mut ChunkData, x: usize, y: usize, z: usize, id: u16) {
    if c.sections[y / 16].is_none() {
        let mut section = Box::new(ChunkSection::new((y / 16) as u8));
        section.biome_map = biomes::omitted_section(&c.sections, y / 16);
        c.sections[y / 16] = Some(section);
    }
    c.sections[y / 16]
        .as_mut()
        .unwrap()
        .set_block(x, y % 16, z, id);
}
fn chunk_seed(x: i32, z: i32) -> i64 {
    i64::from(x)
        .wrapping_mul(341873128712)
        .wrapping_add(i64::from(z).wrapping_mul(132897987541))
}
pub(super) fn feature_seed(seed: i64, x: i32, z: i32) -> i64 {
    let mut r = bta_core::rng::JavaRandom::new(seed);
    let [a, b] = std::array::from_fn(|_| (r.next_long() / 2 * 2).wrapping_add(1));
    (i64::from(x)
        .wrapping_mul(a)
        .wrapping_add(i64::from(z).wrapping_mul(b)))
        ^ seed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{BEDROCK, REDSTONE_WIRE};

    #[test]
    fn debug_grid_matches_java_coordinate_and_byte_layout() {
        let generator = WorldGenerator::new(801, WorldType::Debug);
        let cx = i32::from(BEDROCK / 8);
        let x = usize::from(BEDROCK % 8) * 2;
        let mut chunk = generator.generate(cx, 31);
        assert_eq!(chunk.get_block(x, 0, 14), 0);
        generator.decorate(&mut chunk);
        let section = chunk.sections[0].as_ref().unwrap();
        assert_eq!(section.get_block(x, 0, 14), BEDROCK);
        assert_eq!(section.get_meta(x, 0, 14), 255);
        assert_eq!(section.get_block(x, 0, 15), 0);

        let mut negative_z = generator.generate(cx, -1);
        generator.decorate(&mut negative_z);
        assert_eq!(
            negative_z.sections[0].as_ref().unwrap().get_meta(x, 0, 14),
            255
        );

        // GEN-05: variants without loaded assets and the air row belong to the grid too.
        let mut origin = generator.generate(0, 0);
        generator.decorate(&mut origin);
        assert_eq!(origin.get_block(10, 0, 0), 5);
        let section = origin.sections[0].as_ref().unwrap();
        let blocks = (0..256).filter(|i| section.get_block(i & 15, 0, i >> 4) != 0);
        assert_eq!(blocks.count(), 56);
        assert_eq!(section.get_meta(0, 0, 2), 1);

        for (cz, detector) in [(0, 1), (1, 9), (-1, 9)] {
            let mut rails = generator.generate(540 / 8, cz);
            generator.decorate(&mut rails);
            let section = rails.sections[0].as_ref().unwrap();
            for z in (0..16).step_by(2) {
                assert_eq!(section.get_meta(8, 0, z), 1);
                assert_eq!(section.get_block(10, 0, z), 0);
                assert_eq!(section.get_meta(12, 0, z), detector);
            }
            assert_eq!(rails.entities.len(), 8);
        }

        for (ids, item) in [
            (60..=60, 60),
            (460..=461, 461),
            (630..=630, 0),
            (633..=634, 0),
            (750..=750, 750),
        ] {
            let mut chunk = generator.generate(*ids.start() / 8, 0);
            generator.decorate(&mut chunk);
            let section = chunk.sections[0].as_ref().unwrap();
            let count = if item == 0 {
                0
            } else {
                ids.clone().count() * 8
            };
            for id in ids {
                let x = id as usize % 8 * 2;
                for z in (0..16).step_by(2) {
                    assert_eq!(
                        (section.get_block(x, 0, z), section.get_meta(x, 0, z)),
                        (0, 0)
                    );
                }
            }
            assert_eq!(chunk.entities.len(), count);
            for drop in &chunk.entities {
                let stack = drop.get("Item").and_then(crate::save_state::stack).unwrap();
                assert_eq!(stack, crate::ItemStack::new(item, 1));
            }
        }

        for cz in [0, 1] {
            let mut lamps = generator.generate(851 / 8, cz);
            generator.decorate(&mut lamps);
            let section = lamps.sections[0].as_ref().unwrap();
            for z in (0..16).step_by(2) {
                assert_eq!(section.get_block(6, 0, z), 850);
                assert_eq!(section.get_meta(6, 0, z), (cz * 8) as u8 + z as u8 / 2);
            }
        }

        for id in (640..=641)
            .chain(710..=714)
            .chain([874])
            .chain(920..=923)
            .chain(1010..=1021)
            .chain(1075..=1082)
        {
            use crate::containers::{Container, position};
            let mut grid = generator.generate(id / 8, 0);
            generator.decorate(&mut grid);
            let expected = Container::empty(id as u16);
            let mut tiles = grid.tile_entities.iter().filter_map(|tag| {
                let p = position(tag)?;
                (p.x == id * 2).then_some((p, tag))
            });
            if expected.is_some() {
                for z in (0..16).step_by(2) {
                    let (p, tag) = tiles.next().unwrap();
                    assert_eq!((p.y, p.z), (0, z));
                    assert_eq!(Container::decode(tag), expected, "block {id}");
                }
            }
            assert!(tiles.next().is_none(), "block {id}");
            if id == 710 {
                let pos = position(&grid.tile_entities[0]).unwrap();
                let sign =
                    Container::Sign(["keep".into(), String::new(), String::new(), String::new()]);
                grid.tile_entities[0] = sign.encode(pos, None);
                let saved = grid.tile_entities.clone();
                grid.tile_entities.pop();
                assert!(ensure_debug_display_tiles(&mut grid));
                assert!(!ensure_debug_display_tiles(&mut grid));
                assert_eq!(grid.tile_entities, saved);
            }
        }

        let mut vents = generator.generate(i32::from(crate::ids::THERMAL_VENT) / 8, 0);
        generator.decorate(&mut vents);
        assert_eq!(vents.tile_entities.len(), 8);
        vents.tile_entities.pop();
        assert!(ensure_debug_display_tiles(&mut vents));
        assert_eq!(vents.tile_entities.len(), 8);
        assert!(!ensure_debug_display_tiles(&mut vents));

        let mut activators = generator.generate(561 / 8, 1);
        generator.decorate(&mut activators);
        let section = activators.sections[0].as_ref().unwrap();
        assert_eq!(section.get_meta(2, 0, 10), 5);
        assert_eq!(activators.tile_entities.len(), 8);
        assert_eq!(
            activators.tile_entities[0].get_string("id"),
            Some("minecraft:activator")
        );

        let mut pistons = generator.generate(520 / 8, 1);
        generator.decorate(&mut pistons);
        let section = pistons.sections[0].as_ref().unwrap();
        assert_eq!(pistons.tile_entities.len(), 24);
        for (id, data) in [(520, 192), (521, 200), (524, 208)] {
            let x = (id as usize % 8) * 2;
            assert_eq!(section.get_block(x, 0, 0), 523);
            assert_eq!(section.get_meta(x, 0, 0), data);
            let tile = pistons
                .tile_entities
                .iter()
                .find(|t| t.get_int("x") == Some(id * 2) && t.get_int("z") == Some(16))
                .unwrap();
            assert_eq!(tile.get_int("blockId"), Some(id));
            assert_eq!(tile.get_int("blockData"), Some(i32::from(data & !64)));
            assert_eq!(tile.get_int("facing"), Some(0));
            assert_eq!(tile.get_byte("extending"), Some(0));
        }

        let mut wire = generator.generate(i32::from(REDSTONE_WIRE / 8), 0);
        generator.decorate(&mut wire);
        assert_eq!(wire.get_block(usize::from(REDSTONE_WIRE % 8) * 2, 0, 0), 0);
    }
}
