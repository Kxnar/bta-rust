mod hanging;
mod import;
pub(crate) use import::known_block;
mod residency;

use crate::{
    BlockTable, WorldGenerator, WorldType,
    containers::{self, Container},
    lighting,
    storage::WorldStorage,
};
use bta_core::{
    chunk::{ChunkData, ChunkSection},
    nbt::{Compound, NbtTag as Tag},
    pos::{BlockPos, ChunkPos, Direction, SectionPos},
};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::Arc,
};

pub struct CommandBlock {
    pub id: u16,
    pub metadata: i32,
    pub data: Compound,
}

impl CommandBlock {
    pub fn matches_state(&self, id: u16, metadata: u8) -> bool {
        self.id == id && self.metadata == i32::from(metadata)
    }
}

#[derive(Clone)]
pub struct SectionNeighborhood {
    pub pos: SectionPos,
    pub revision: u64,
    /// Index is (dx+1) + 3*(dz+1) + 9*(dy+1), center at 13.
    pub sections: [Option<Arc<ChunkSection>>; 27],
    pub loaded: [bool; 27],
    /// Horizontal maps use index (dx+1) + 3*(dz+1).
    pub height_maps: [Option<Arc<[i16; 256]>>; 9],
    pub temperature_maps: [Option<Arc<[f64; 256]>>; 9],
    pub humidity_maps: [Option<Arc<[f64; 256]>>; 9],
    pub temperature_map: Arc<[f64; 256]>,
    pub humidity_map: Arc<[f64; 256]>,
    pub biome_registry: Arc<BTreeMap<String, i32>>,
}
impl SectionNeighborhood {
    pub fn get(&self, dx: i32, dy: i32, dz: i32) -> Option<&Arc<ChunkSection>> {
        if [dx, dy, dz].iter().any(|v| !(-1..=1).contains(v)) {
            return None;
        }
        self.sections[((dx + 1) + 3 * (dz + 1) + 9 * (dy + 1)) as usize].as_ref()
    }
    pub fn packed_light(&self, lx: i32, ly: i32, lz: i32) -> u8 {
        let Some(i) = Self::horizontal_index(lx, lz) else {
            return 0;
        };
        if !(-16..32).contains(&ly) {
            return 0;
        }
        let y = self.pos.y * 16 + ly;
        if y >= 256 {
            return 0xf0;
        }
        let slot = i + 9 * ((ly >> 4) + 1) as usize;
        let (x, z) = ((lx & 15) as usize, (lz & 15) as usize);
        match &self.sections[slot] {
            Some(s) => s.get_packed_light(x, (ly & 15) as usize, z),
            None if y >= 0
                && self.loaded[slot]
                && self.height_maps[i]
                    .as_ref()
                    .is_some_and(|h| y >= i32::from(h[x + 16 * z])) =>
            {
                0xf0
            }
            None => 0,
        }
    }
    pub fn temperature_at(&self, lx: i32, lz: i32) -> f64 {
        Self::climate_at(&self.temperature_maps, &self.temperature_map, lx, lz)
    }
    pub fn humidity_at(&self, lx: i32, lz: i32) -> f64 {
        Self::climate_at(&self.humidity_maps, &self.humidity_map, lx, lz)
    }
    fn horizontal_index(x: i32, z: i32) -> Option<usize> {
        ((-16..32).contains(&x) && (-16..32).contains(&z))
            .then(|| ((x >> 4) + 1 + 3 * ((z >> 4) + 1)) as usize)
    }
    fn climate_at(maps: &[Option<Arc<[f64; 256]>>; 9], center: &[f64; 256], x: i32, z: i32) -> f64 {
        if let Some(map) = Self::horizontal_index(x, z).and_then(|i| maps[i].as_ref()) {
            return map[((z & 15) + 16 * (x & 15)) as usize];
        }
        center[(z.clamp(0, 15) + 16 * x.clamp(0, 15)) as usize]
    }
}
pub(crate) struct Loaded {
    /// Loaded columns in the 5x5 around this one, itself included.
    near: u8,
    /// Sections that may hold a block with a random tick. Writes only ever set a
    /// bit, so a clear one proves that no draw there can find such a block.
    ticking: u16,
    spawn_biome: Option<(i8, crate::sim::SpawnBiome)>,
    has_sky: bool,
    resident_entities: Vec<Tag>,
    entities_loaded: bool,
    meta: ChunkData,
    sections: [Option<Arc<ChunkSection>>; 16],
    revision: [u64; 16],
    height: Arc<[i16; 256]>,
    temperature: Arc<[f64; 256]>,
    humidity: Arc<[f64; 256]>,
    biomes: Arc<BTreeMap<String, i32>>,
    dirty: bool,
}
impl Loaded {
    #[inline]
    pub(crate) fn x_pos(&self) -> i32 {
        self.meta.x_pos
    }
    #[inline]
    pub(crate) fn z_pos(&self) -> i32 {
        self.meta.z_pos
    }
    #[inline]
    pub(crate) fn terrain_populated(&self) -> bool {
        self.meta.terrain_populated
    }
    #[inline]
    pub(crate) fn height_map(&self) -> &[i16; 256] {
        &self.height
    }
    #[inline]
    pub(crate) fn height_at(&self, x: usize, z: usize) -> i16 {
        self.height[x + 16 * z]
    }
    #[inline]
    pub(crate) fn section(&self, sy: usize) -> Option<&ChunkSection> {
        self.sections[sy].as_deref()
    }
    #[inline]
    pub(crate) fn get_block(&self, x: usize, y: usize, z: usize) -> u16 {
        self.sections
            .get(y >> 4)
            .and_then(Option::as_ref)
            .map_or(0, |s| s.get_block(x, y & 15, z))
    }
    fn biome_id(&self, p: BlockPos) -> Option<i8> {
        let y = p.y.clamp(0, 255) as usize;
        let (below, above) = self.sections.split_at(y / 16 + 1);
        let slot = below
            .iter()
            .rev()
            .flatten()
            .next()
            .or_else(|| above.iter().flatten().next())?;
        Some(slot.get_biome((p.x & 15) as usize, y % 16, (p.z & 15) as usize))
    }

    fn biome_key(&self, id: i8) -> Option<&str> {
        self.biomes
            .iter()
            .find(|(_, value)| **value == i32::from(id))
            .map(|(key, _)| key.as_str())
    }

    fn direct_sky(&self, x: usize, y: usize, z: usize, blocks: &BlockTable) -> u8 {
        if !self.has_sky {
            return 0;
        }
        let h = self.height[x + 16 * z].max(0) as usize;
        if self.sections[15].is_none() && y >= h {
            return 15;
        }
        let start = if self.sections[15].is_some() {
            256
        } else {
            h.min(256)
        };
        lighting::direct_sky_at(|yy| self.block(x, yy, z), y, start, blocks)
    }
    fn packed_light(&self, x: usize, y: usize, z: usize, blocks: &BlockTable) -> u8 {
        self.sections[y >> 4].as_ref().map_or_else(
            || self.direct_sky(x, y, z, blocks) << 4,
            |s| s.get_packed_light(x, y & 15, z),
        )
    }
    fn block(&self, x: usize, y: usize, z: usize) -> u16 {
        self.sections[y >> 4]
            .as_ref()
            .map_or(0, |s| s.get_block(x, y & 15, z) & 0x3fff)
    }
    fn store_entities(&mut self, next: Vec<Tag>) {
        if next != self.resident_entities {
            self.resident_entities = next;
            self.dirty = true;
        }
    }
    fn snapshot(&self, residents: &[Tag]) -> crate::storage::PendingChunk {
        let tile_entities = if self.meta.tile_entities.is_empty() {
            Vec::new()
        } else {
            let mut tiles = self.meta.tile_entities.clone();
            for tile in &mut tiles {
                containers::strip_tile_state(tile);
            }
            tiles
        };
        crate::storage::PendingChunk {
            x_pos: self.meta.x_pos,
            z_pos: self.meta.z_pos,
            version: self.meta.version,
            average_block_height: self.meta.average_block_height,
            ticks_on_unload: self.meta.ticks_on_unload,
            terrain_populated: self.meta.terrain_populated,
            height: Arc::clone(&self.height),
            temperature: Arc::clone(&self.temperature),
            humidity: Arc::clone(&self.humidity),
            biomes: Arc::clone(&self.biomes),
            sections: self.sections.clone(),
            entities: self.meta.entities.clone(),
            residents: residents.to_vec(),
            tile_entities,
            raw_extra_level_tags: self.meta.raw_extra_level_tags.clone(),
        }
    }
    fn encode(&self, residents: &[Tag]) -> ChunkData {
        let mut chunk = ChunkData {
            height_map: *self.height,
            entities: self
                .meta
                .entities
                .iter()
                .chain(residents)
                .cloned()
                .collect(),
            sections: self
                .sections
                .each_ref()
                .map(|s| s.as_deref().cloned().map(Box::new)),
            ..self.meta.clone()
        };
        for tile in &mut chunk.tile_entities {
            containers::strip_tile_state(tile);
        }
        chunk
    }
    fn encode_zlib(&self, residents: &[Tag]) -> io::Result<Vec<u8>> {
        let sections = self.sections.each_ref().map(|s| s.as_deref());
        let stripped;
        let tiles: &[Tag] = if self.meta.tile_entities.is_empty() {
            &[]
        } else {
            let mut t = self.meta.tile_entities.clone();
            for tile in &mut t {
                containers::strip_tile_state(tile);
            }
            stripped = t;
            &stripped
        };
        bta_core::chunk::ChunkSaveParts {
            x_pos: self.meta.x_pos,
            z_pos: self.meta.z_pos,
            average_block_height: self.meta.average_block_height,
            ticks_on_unload: self.meta.ticks_on_unload,
            terrain_populated: self.meta.terrain_populated,
            height_map: &self.height,
            temperature_map: &self.temperature,
            humidity_map: &self.humidity,
            biome_registry: &self.biomes,
            sections: &sections,
            entities: &self.meta.entities,
            extra_entities: residents,
            tile_entities: tiles,
            raw_extra_level_tags: &self.meta.raw_extra_level_tags,
        }
        .to_zlib_bytes()
    }
}
/// See [`World::cursor`].
pub(crate) struct BlockCursor<'a> {
    world: &'a World,
    at: ChunkPos,
    chunk: Option<&'a Loaded>,
}
impl BlockCursor<'_> {
    /// `World::block`.
    pub(crate) fn block(&mut self, p: BlockPos) -> u16 {
        self.contains_and_block(p).unwrap_or(0)
    }
    #[inline]
    pub(crate) fn contains_and_block(&mut self, p: BlockPos) -> Option<u16> {
        if !(0..256).contains(&p.y)
            || p.x.unsigned_abs() > MAX_BLOCK.unsigned_abs()
            || p.z.unsigned_abs() > MAX_BLOCK.unsigned_abs()
        {
            return None;
        }
        let at = p.chunk();
        if at != self.at {
            (self.at, self.chunk) = (at, self.world.chunks.get(&at));
        }
        let chunk = self.chunk?;
        Some(chunk.block((p.x & 15) as usize, p.y as usize, (p.z & 15) as usize))
    }
    #[inline]
    pub(crate) fn meta(&mut self, p: BlockPos) -> u8 {
        if !(0..256).contains(&p.y) {
            return 0;
        }
        let at = p.chunk();
        if at != self.at {
            (self.at, self.chunk) = (at, self.world.chunks.get(&at));
        }
        let Some(chunk) = self.chunk else {
            return 0;
        };
        chunk.sections[(p.y >> 4) as usize].as_ref().map_or(0, |s| {
            s.get_meta(
                (p.x & 15) as usize,
                (p.y & 15) as usize,
                (p.z & 15) as usize,
            )
        })
    }
}
/// `World.MAX_BLOCK_X` and `MAX_BLOCK_Z`, the last block on either axis.
pub(crate) const MAX_BLOCK: i32 = 32_000_000;
pub struct World {
    changed: BTreeSet<BlockPos>,
    pub(crate) extended_updates: Vec<(BlockPos, crate::redstone::NeighborUpdate)>,
    // Live ownership is local to a dimension and ends on removal.
    pub(crate) owned_vents: BTreeSet<BlockPos>,
    vents: BTreeSet<BlockPos>,
    // Capture the outgoing tile before set_block replaces its NBT.
    pub(crate) removed_spawners: Vec<(BlockPos, String)>,
    furnaces: BTreeSet<BlockPos>,
    // Transient tile state, reset on replacement and chunk unload, never saved.
    jar_ticks: FxHashMap<BlockPos, i32>,
    jar_rng: bta_core::rng::JavaRandom,
    spawner_yaw: FxHashMap<BlockPos, [f64; 2]>,
    pub(crate) triggers: BTreeSet<BlockPos>,
    chunks: FxHashMap<ChunkPos, Loaded>,
    removed_chunks: u64,
    tile_entity_chunks: FxHashSet<ChunkPos>,
    unloaded_entity_chunks: Vec<ChunkPos>,
    dirty: FxHashSet<SectionPos>,
    wind_noise: std::sync::OnceLock<(
        bta_core::noise::ImprovedPerlinNoise,
        bta_core::noise::ImprovedPerlinNoise,
    )>,
    population_rng: bta_core::rng::JavaRandom,
    /// World.immediatelyUpdatedPositions: shared by every owner decorated in one tick.
    population_ticks: FxHashSet<(BlockPos, u16)>,
    population_sky: crate::worldgen::decorator::SavedSky,
    /// Blocks that far-reaching features left in chunks which have not arrived yet.
    population_spill: FxHashMap<ChunkPos, crate::worldgen::decorator::Population>,
    pending_population: std::collections::VecDeque<ChunkPos>,
    pending_population_set: FxHashSet<ChunkPos>,
    clock: u64,
    save_cursor: Option<ChunkPos>,
    pub(crate) async_eviction: bool,
    pub blocks: BlockTable,
    pub generator: WorldGenerator,
    pub storage: Option<WorldStorage>,
    pub(crate) difficulty: i32,
    /// The weather that settles over each newly decorated chunk.
    pub(crate) load_weather: Option<crate::weather::LoadWeather>,
}
fn coords(p: BlockPos) -> (usize, usize, usize) {
    (
        (p.x & 15) as usize,
        (p.y & 15) as usize,
        (p.z & 15) as usize,
    )
}
fn chunk(p: SectionPos) -> ChunkPos {
    ChunkPos { x: p.x, z: p.z }
}
impl World {
    pub fn new(seed: i64, world_type: WorldType) -> Self {
        let blocks = BlockTable::default();
        Self {
            furnaces: Default::default(),
            jar_ticks: Default::default(),
            jar_rng: bta_core::rng::JavaRandom::new(seed),
            spawner_yaw: Default::default(),
            triggers: Default::default(),
            changed: Default::default(),
            extended_updates: Vec::new(),
            owned_vents: Default::default(),
            vents: Default::default(),
            removed_spawners: Vec::new(),
            chunks: Default::default(),
            removed_chunks: 0,
            tile_entity_chunks: Default::default(),
            unloaded_entity_chunks: Vec::new(),
            dirty: Default::default(),
            wind_noise: std::sync::OnceLock::new(),
            population_rng: bta_core::rng::JavaRandom::new(seed),
            population_ticks: Default::default(),
            population_sky: Default::default(),
            population_spill: Default::default(),
            pending_population: Default::default(),
            pending_population_set: Default::default(),
            clock: 0,
            save_cursor: None,
            async_eviction: false,
            generator: WorldGenerator::with_table(seed, world_type, blocks.clone()),
            blocks,
            storage: None,
            difficulty: 2,
            load_weather: None,
        }
    }
    pub(crate) fn set_block_table(&mut self, blocks: BlockTable) {
        let relight = !self.blocks.lighting_matches(&blocks);
        self.generator.set_table(blocks.clone());
        self.blocks = blocks;
        if !relight {
            return;
        }
        let changed: Vec<_> = self.chunks.keys().copied().collect();
        for c in self.chunks.values_mut() {
            let mut data = ChunkData {
                sections: std::mem::take(&mut c.sections)
                    .map(|s| s.map(|s| Box::new(Arc::unwrap_or_clone(s)))),
                ..Default::default()
            };
            lighting::solve_chunk_lighting(&mut data, &self.blocks, c.has_sky);
            c.sections = data.sections.map(|s| s.map(Arc::from));
            c.height = Arc::new(data.height_map);
            c.meta.average_block_height = data.average_block_height;
            c.dirty = true;
        }
        for p in changed {
            for y in 0..16 {
                self.invalidate(SectionPos { x: p.x, y, z: p.z });
            }
            let seeds = self.seam_seeds(p);
            lighting::relax(self, seeds);
        }
    }
    pub fn open_save_dir(path: impl AsRef<Path>) -> io::Result<Self> {
        let home = WorldStorage::open(path)?;
        let dim = home
            .read_player()?
            .and_then(|p| p.get_int("Dimension"))
            .unwrap_or(0);
        if matches!(dim, 1 | -1) {
            Self::from_storage(home.linked_dimension(dim)?)
        } else {
            Self::from_storage(home)
        }
    }
    pub fn create_new(
        path: impl AsRef<Path>,
        name: &str,
        seed: i64,
        kind: WorldType,
    ) -> io::Result<Self> {
        Self::create_configured(path, name, seed, kind, crate::CreationSettings::default())
    }
    pub fn create_configured(
        path: impl AsRef<Path>,
        name: &str,
        seed: i64,
        kind: WorldType,
        settings: crate::CreationSettings,
    ) -> io::Result<Self> {
        let mut world = Self::from_storage(WorldStorage::create_configured(
            path, name, seed, kind, settings,
        )?)?;
        // Fixed `getInitialSpawnLocation` overrides (WORLD-14, WORLD-16).
        let fixed = match kind {
            WorldType::OverworldSkyblock => Some(BlockPos { x: 0, y: 66, z: 0 }),
            WorldType::Empty | WorldType::Debug => Some(BlockPos { x: 0, y: 1, z: 0 }),
            _ => None,
        };
        let nodes = &world.storage.as_ref().unwrap().dimension.dimension_settings;
        let requested = match (
            nodes.get("minecraft:world_settings/starting_biome/enabled"),
            nodes.get("minecraft:world_settings/starting_biome/value"),
        ) {
            (Some(Tag::Byte(1)), Some(Tag::String(id))) => Some(id),
            _ => None,
        };
        let spawn = if fixed.is_none() && kind == WorldType::OverworldIndev {
            world.indev_spawn()?
        } else if let Some(spawn) = fixed
            .or_else(|| requested.and_then(|id| world.generator.spawn_in_biome(id)))
            .or_else(|| world.generator.natural_spawn())
        {
            world.ensure_chunk(spawn.chunk())?;
            spawn
        } else {
            world.ensure_chunk(ChunkPos::default())?;
            BlockPos {
                x: 0,
                y: world.height(0, 0).unwrap_or(1),
                z: 0,
            }
        };
        let level = &mut world.storage.as_mut().unwrap().level;
        (level.spawn_x, level.spawn_y, level.spawn_z) = (spawn.x, spawn.y, spawn.z);
        world.save_dirty_chunks()?;
        Ok(world)
    }
    /// `WorldTypeOverworldIndev.getInitialSpawnLocation`: grass or sand with air
    /// above it on the island, under a starting house.
    fn indev_spawn(&mut self) -> io::Result<BlockPos> {
        use crate::ids::{GRASS, SAND};
        let mut random = bta_core::rng::JavaRandom::new(self.generator.seed);
        let spawn = loop {
            let x = random.next_int_bounded(256);
            let z = random.next_int_bounded(256);
            self.ensure_chunk(BlockPos { x, y: 0, z }.chunk())?;
            let column = |y| self.block(BlockPos { x, y, z });
            let top = self.generator.world_type.height() as i32 - 1;
            let ground = (0..=top)
                .rev()
                .find(|&y| column(y + 1) == 0 && matches!(column(y), GRASS | SAND | 201));
            if let Some(y) = ground {
                break BlockPos { x, y, z };
            }
        };
        self.build_indev_house(spawn)?;
        Ok(spawn)
    }
    /// `LevelGenerator.generateHouse`.
    fn build_indev_house(&mut self, spawn: BlockPos) -> io::Result<()> {
        use crate::ids::{PLANKS_OAK, STONE, TORCH_COAL};
        let at = |x, y, z| BlockPos {
            x: spawn.x + x,
            y: spawn.y + y,
            z: spawn.z + z,
        };
        self.ensure_chunks([
            at(-3, 0, -3).chunk(),
            at(-3, 0, 3).chunk(),
            at(3, 0, -3).chunk(),
            at(3, 0, 3).chunk(),
        ])?;
        for x in -3..=3 {
            for y in 0..=4 {
                for z in -3..=3 {
                    let block = match y {
                        0 => STONE,
                        1 | 2 if z == -3 && x == 0 => 0,
                        _ if i32::abs(x) == 3 || i32::abs(z) == 3 || y == 4 => PLANKS_OAK,
                        _ => 0,
                    };
                    self.set_block(at(x, y, z), block, 0);
                }
            }
        }
        // `onPlacedByWorld` turns each torch to the wall beside it.
        self.set_block(at(-2, 2, 0), TORCH_COAL, 1);
        self.set_block(at(2, 2, 0), TORCH_COAL, 2);
        Ok(())
    }
    pub(crate) fn from_storage(s: WorldStorage) -> io::Result<Self> {
        let mut w = Self::new(s.level.random_seed, s.dimension.world_type.parse()?);
        w.difficulty = s.level.difficulty;
        let kind = w.generator.world_type;
        let mut weather = crate::WeatherManager::new(kind);
        weather.restore(&s.dimension.weather);
        let season = kind.season_config().state(s.level.time).season();
        w.load_weather = weather.load_weather(season);
        w.storage = Some(s);
        Ok(w)
    }
    fn section(&self, p: SectionPos) -> Option<&Arc<ChunkSection>> {
        self.chunks
            .get(&chunk(p))?
            .sections
            .get(p.y as usize)?
            .as_ref()
    }
    pub fn block(&self, p: BlockPos) -> u16 {
        let (x, y, z) = coords(p);
        self.section(p.section())
            .map_or(0, |s| s.get_block(x, y, z) & 0x3fff)
    }
    /// Reads scattered blocks that mostly share a chunk with the previous read.
    pub(crate) fn cursor(&self) -> BlockCursor<'_> {
        BlockCursor {
            world: self,
            at: ChunkPos::default(),
            chunk: self.chunks.get(&ChunkPos::default()),
        }
    }
    /// Continue one chunk's random-tick draws (`updateBlocksAndPlayCaveSounds`)
    /// up to the next block with a random tick. `draw` counts the draws made so
    /// far, with `per_section` of them in each of the sixteen sections. The
    /// chunk is looked up once per call rather than once per draw.
    pub(crate) fn next_random_tick(
        &self,
        c: ChunkPos,
        per_section: i32,
        draw: &mut i32,
        lcg: &mut i32,
    ) -> Option<BlockPos> {
        let chunk = self.chunks.get(&c);
        let ticking = chunk.map_or(0, |c| c.ticking);
        while i64::from(*draw) < 16 * i64::from(per_section) {
            let section = if per_section == 4 {
                *draw >> 2
            } else {
                *draw / per_section
            };
            *draw += 1;
            *lcg = lcg.wrapping_mul(3).wrapping_add(1013904223);
            let v = *lcg >> 2;
            // The Java expression masks with (15 + section * 16).
            let (x, y, z) = (v & 15, (v / 4096) & (15 + section * 16), (v / 256) & 15);
            if ticking >> (y >> 4) & 1 == 0 {
                continue;
            }
            let id = chunk.map_or(0, |c| c.block(x as usize, y as usize, z as usize));
            if crate::sim::farming::has_random_tick(id) {
                return Some(BlockPos {
                    x: c.x * 16 + x,
                    y,
                    z: c.z * 16 + z,
                });
            }
        }
        None
    }
    pub fn meta(&self, p: BlockPos) -> u8 {
        let (x, y, z) = coords(p);
        self.section(p.section()).map_or(0, |s| s.get_meta(x, y, z))
    }
    pub(crate) fn water_current(&self, p: BlockPos) -> glam::DVec3 {
        use crate::ids::*;
        let depth = |q| match self.block(q) {
            FLUID_WATER_STILL | FLUID_WATER_FLOWING => Some(match self.meta(q) & 15 {
                n @ 0..=7 => i32::from(n),
                _ => 0,
            }),
            _ => None,
        };
        let Some(center) = depth(p) else {
            return glam::DVec3::ZERO;
        };
        let mut flow = glam::DVec3::ZERO;
        for dir in crate::Direction::HORIZONTAL {
            let q = p.offset(dir);
            let neighbor = depth(q).or_else(|| {
                if self.blocks.is_solid(self.block(q)) {
                    None
                } else {
                    depth(q.offset(crate::Direction::Down)).map(|v| v + 8)
                }
            });
            if let Some(n) = neighbor {
                flow += glam::DVec3::new((q.x - p.x).into(), 0., (q.z - p.z).into())
                    * f64::from(n - center);
            }
        }
        if self.meta(p) & 8 != 0
            && crate::Direction::HORIZONTAL
                .iter()
                .any(|&d| self.blocks.is_solid(self.block(p.offset(d))))
        {
            flow = flow.normalize_or_zero() - glam::DVec3::Y * 6.;
        }
        flow.normalize_or_zero() * 0.014
    }
    /// `World.findTopSolidBlock`: the cell above the column's highest block that
    /// blocks motion or is a liquid.
    pub(crate) fn top_surface(&self, x: i32, z: i32) -> Option<i32> {
        let p = BlockPos { x, y: 0, z };
        let chunk = self.chunks.get(&p.chunk())?;
        let (lx, _, lz) = coords(p);
        chunk
            .sections
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, s)| Some((i * 16, s.as_ref()?)))
            .flat_map(|(base, s)| {
                (0..16)
                    .rev()
                    .map(move |y| (base + y, s.get_block(lx, y, lz)))
            })
            .find(|&(y, id)| {
                let id = id & 0x3fff;
                y > 0
                    && id != 0
                    && (self.blocks.material_blocks_motion(id) || self.blocks.is_liquid(id))
            })
            .map(|(y, _)| y as i32 + 1)
    }
    pub fn packed_light(&self, p: BlockPos) -> u8 {
        if p.y >= 256 {
            return 0xf0;
        }
        if p.y < 0 {
            return 0;
        }
        self.chunks.get(&p.chunk()).map_or(0, |c| {
            let (x, _, z) = coords(p);
            c.packed_light(x, p.y as usize, z, &self.blocks)
        })
    }
    /// Native entity light lookup, including upward and lateral light at lit interior surfaces.
    pub fn entity_light(&self, p: BlockPos) -> u8 {
        let in_bounds = |p: BlockPos| {
            (0..256).contains(&p.y)
                && (-MAX_BLOCK..=MAX_BLOCK).contains(&p.x)
                && (-MAX_BLOCK..=MAX_BLOCK).contains(&p.z)
        };
        let saved_light = |p: BlockPos| {
            if !in_bounds(p) {
                0xf0
            } else {
                self.packed_light(p)
            }
        };
        if in_bounds(p) && !self.blocks.is_lit_interior_surface(self.block(p)) {
            return saved_light(p);
        }
        [
            crate::Direction::Up,
            crate::Direction::West,
            crate::Direction::East,
            crate::Direction::South,
            crate::Direction::North,
        ]
        .into_iter()
        .map(|d| saved_light(p.offset(d)))
        .fold(0, |a, b| (a & 0xf0).max(b & 0xf0) | (a & 15).max(b & 15))
    }
    /// Registry key stored in the chunk, including imported saves with remapped biome IDs.
    pub fn biome_at(&self, p: BlockPos) -> Option<&str> {
        let chunk = self.chunks.get(&p.chunk())?;
        chunk.biome_key(chunk.biome_id(p)?)
    }

    /// Loaded chunks without biome data still count towards the mob cap.
    /// Read the corner ID each time, but resolve its chunk-local registry key
    /// and spawn rules only when the ID changes.
    pub(crate) fn spawn_biome(&mut self, c: ChunkPos) -> Option<Option<crate::sim::SpawnBiome>> {
        let chunk = self.chunks.get_mut(&c)?;
        let corner = BlockPos { x: 0, y: 255, z: 0 };
        Some(chunk.biome_id(corner).and_then(|id| {
            if let Some((cached, biome)) = chunk.spawn_biome
                && cached == id
            {
                return Some(biome);
            }
            let biome = crate::sim::SpawnBiome::of(chunk.biome_key(id)?);
            chunk.spawn_biome = Some((id, biome));
            Some(biome)
        }))
    }

    /// A command query can sample an unloaded column without loading or populating it.
    pub fn command_biome_at(&self, p: BlockPos) -> Option<String> {
        if !(0..256).contains(&p.y)
            || !(-MAX_BLOCK..=MAX_BLOCK).contains(&p.x)
            || !(-MAX_BLOCK..=MAX_BLOCK).contains(&p.z)
        {
            return Some("minecraft:overworld.plains".to_owned());
        }
        let x = (p.x & 15) as usize;
        let z = (p.z & 15) as usize;
        let y = p.y as usize;
        if let Some(chunk) = self.chunks.get(&p.chunk())
            && let Some(section) = &chunk.sections[y / 16]
        {
            let id = i32::from(section.get_biome(x, y % 16, z));
            if let Some((key, _)) = chunk.biomes.iter().find(|(_, value)| **value == id) {
                return Some(key.clone());
            }
        }
        let generated = self.generator.generate_unlit(p.x >> 4, p.z >> 4);
        let y = y.min(self.generator.world_type.height() - 1);
        let section = generated.sections[y / 16].as_ref()?;
        let id = i32::from(section.get_biome(x, y % 16, z));
        generated.biome_key(id).map(str::to_owned)
    }

    pub fn set_command_chunk_biome(&mut self, pos: ChunkPos, key: &str) -> bool {
        if self.ensure_chunk(pos).is_err() {
            return false;
        }
        let Some(chunk) = self.chunks.get_mut(&pos) else {
            return false;
        };
        chunk.spawn_biome = None;
        let biomes = Arc::make_mut(&mut chunk.biomes);
        let id = match biomes.get(key).and_then(|&id| i8::try_from(id).ok()) {
            Some(id) => id,
            None => {
                let Some(id) = (0..=i8::MAX)
                    .find(|&id| !biomes.values().any(|&stored| stored == i32::from(id)))
                else {
                    return false;
                };
                biomes.insert(key.to_owned(), i32::from(id));
                chunk
                    .meta
                    .biome_registry
                    .insert(key.to_owned(), i32::from(id));
                id
            }
        };
        chunk.dirty = true;
        for y in 0..16 {
            self.edit_section(BlockPos {
                x: pos.x * 16,
                y: y * 16,
                z: pos.z * 16,
            })
            .biome_map
            .fill(id);
        }
        true
    }

    pub fn temperature_at(&self, x: i32, z: i32) -> Option<f64> {
        let c = self.chunks.get(&ChunkPos {
            x: x >> 4,
            z: z >> 4,
        })?;
        Some(c.temperature[((x & 15) * 16 + (z & 15)) as usize])
    }
    pub fn humidity_at(&self, x: i32, z: i32) -> Option<f64> {
        let c = self.chunks.get(&ChunkPos {
            x: x >> 4,
            z: z >> 4,
        })?;
        Some(c.humidity[((x & 15) * 16 + (z & 15)) as usize])
    }
    /// WindProviderGeneric scales its time samples by altitude and local terrain.
    pub fn wind_at(&self, time: i64, pos: glam::DVec3) -> [f32; 2] {
        let [dir, intensity] = self.wind_at_debug_height(time);
        let chunk = ChunkPos {
            x: (pos.x as i32) >> 4,
            z: (pos.z as i32) >> 4,
        };
        if self
            .chunks
            .get(&chunk)
            .is_some_and(|c| pos.y < f64::from(c.meta.average_block_height))
        {
            return [dir, 0.];
        }
        let h = (pos.y as f32 / self.generator.world_type.height() as f32).clamp(0., 1.);
        let weight = if h < 0.4 {
            0.25 * h / 0.4
        } else if h < 0.6 {
            0.25 + 0.5 * (h - 0.4) / 0.2
        } else {
            0.75 + 0.25 * (h - 0.6) / 0.4
        };
        [dir, intensity * weight]
    }

    /// WindProviderGeneric sampled at the F3 overlay's (0, 500, 0).
    pub fn wind_at_debug_height(&self, time: i64) -> [f32; 2] {
        use bta_core::{noise::ImprovedPerlinNoise, rng::JavaRandom};
        let (dir_noise, power_noise) = self.wind_noise.get_or_init(|| {
            let mut r1 = JavaRandom::new(self.generator.seed.wrapping_mul(16237));
            let mut r2 = JavaRandom::new(self.generator.seed.wrapping_mul(3183));
            (
                ImprovedPerlinNoise::new(&mut r1),
                ImprovedPerlinNoise::new(&mut r2),
            )
        });
        let limit = 0.75_f64.sqrt();
        // The sample is above all supported world heights, so altitude has full intensity.
        [
            (dir_noise.get_value_2d(f64::from(time as f32 / 2500.0), 0.0) / limit) as f32,
            ((power_noise.get_value_2d(f64::from(time as f32 / 150.0), 0.0) + limit)
                / (2.0 * limit)) as f32,
        ]
    }
    #[inline]
    pub(crate) fn loaded_chunk(&self, p: ChunkPos) -> Option<&Loaded> {
        self.chunks.get(&p)
    }

    pub fn height(&self, x: i32, z: i32) -> Option<i32> {
        let p = BlockPos { x, y: 0, z };
        Some(self.chunks.get(&p.chunk())?.height[((x & 15) + 16 * (z & 15)) as usize].into())
    }
    pub(crate) fn direct_sky(&self, p: BlockPos) -> u8 {
        let (x, _, z) = coords(p);
        self.chunks[&p.chunk()].direct_sky(x, p.y as usize, z, &self.blocks)
    }
    pub(crate) fn refresh_column(
        &mut self,
        p: BlockPos,
        old_col: Option<[u8; 256]>,
    ) -> Vec<BlockPos> {
        let (x, _, z) = coords(p);
        let c = self.chunks.get_mut(&p.chunk()).unwrap();
        let (col, h) = lighting::direct_column(
            |y| {
                c.sections[y / 16]
                    .as_ref()
                    .map_or(0, |s| s.get_block(x, y % 16, z) & 0x3fff)
            },
            &self.blocks,
        );
        let old_height = std::mem::replace(&mut Arc::make_mut(&mut c.height)[x + 16 * z], h);
        c.meta.average_block_height = c.height.iter().map(|&h| i32::from(h)).sum::<i32>() / 256;
        let mut seeds: Vec<_> = (0..256).map(|y| BlockPos { y, ..p }).collect();
        // An absent section reflects the new direct sky immediately. Its
        // neighbors still need to be queued even if relaxation leaves it alone.
        let omitted = c.sections.each_ref().map(Option::is_none);
        for y in 0..256 {
            if omitted[y / 16] {
                let pos = BlockPos { y: y as i32, ..p };
                let changed = old_col.map_or_else(
                    || pos.y < i32::from(old_height.max(h)),
                    |old| old[y] != col[y],
                );
                if changed {
                    seeds.extend(lighting::neighbors(pos));
                }
                if changed || (pos.y >= i32::from(h)) != (pos.y >= i32::from(old_height)) {
                    self.invalidate_block_neighbors(pos);
                }
            }
        }
        seeds
    }
    /// Move the tile out of the chunk without copying its inventory or custom tags.
    pub(crate) fn take_tile(&mut self, p: BlockPos) -> Option<Tag> {
        let cp = p.chunk();
        let chunk = self.chunks.get_mut(&cp)?;
        let tiles = &mut chunk.meta.tile_entities;
        let i = tiles
            .iter()
            .position(|t| containers::position(t) == Some(p))?;
        chunk.dirty = true;
        let removed = tiles.swap_remove(i);
        if tiles.is_empty() {
            self.tile_entity_chunks.remove(&cp);
        }
        Some(removed)
    }

    pub(crate) fn advance_piston(&mut self, p: BlockPos, lifetime: i32) {
        let chunk = self.chunks.get_mut(&p.chunk()).unwrap();
        if let Some(Tag::Compound(fields)) = chunk
            .meta
            .tile_entities
            .iter_mut()
            .find(|t| containers::position(t) == Some(p))
        {
            if let Some(age) = fields.get_mut("lifetime") {
                *age = Tag::Int(lifetime);
            } else {
                fields.insert("lifetime".into(), Tag::Int(lifetime));
            }
            chunk.dirty = true;
        }
    }
    pub(crate) fn tile_tag(&self, p: BlockPos) -> Option<&Tag> {
        self.chunks
            .get(&p.chunk())?
            .meta
            .tile_entities
            .iter()
            .find(|t| containers::position(t) == Some(p))
    }
    pub fn command_blocks_equal(&self, a: BlockPos, b: BlockPos) -> bool {
        self.block(a) == self.block(b)
            && self.meta(a) == self.meta(b)
            && Self::command_tiles_equal(&self.command_tile_data(a), &self.command_tile_data(b))
    }
    pub(crate) fn command_tile_data(&self, pos: BlockPos) -> Compound {
        let raw = self.tile_tag(pos);
        let Some(tile) = self.container(pos) else {
            return raw.and_then(Tag::as_compound).cloned().unwrap_or_default();
        };
        let Tag::Compound(mut data) = tile.encode(pos, raw) else {
            return Compound::new();
        };
        match tile {
            Container::Sign(_) => {
                data.retain(|key, _| {
                    matches!(
                        key.as_str(),
                        "id" | "x"
                            | "y"
                            | "z"
                            | "Text1"
                            | "Text2"
                            | "Text3"
                            | "Text4"
                            | "Color"
                            | "Picture"
                            | "Glowing"
                            | "Locked"
                            | "OwnerUUID_msb"
                            | "OwnerUUID_lsb"
                    )
                });
                for (key, default) in [("Color", 15), ("Picture", 0)] {
                    if !matches!(data.get(key), Some(Tag::Int(_))) {
                        data.insert(key.into(), Tag::Int(default));
                    }
                }
                for key in ["Locked", "Glowing"] {
                    let value = matches!(data.get(key), Some(Tag::Byte(n)) if *n != 0);
                    data.insert(key.into(), Tag::Byte(value.into()));
                }
            }
            Container::Chest(_) => {
                data.retain(|key, _| matches!(key.as_str(), "id" | "x" | "y" | "z" | "Items"));
                if let Some(Tag::List { items, .. }) = data.get_mut("Items") {
                    for item in items {
                        if let Tag::Compound(fields) = item {
                            fields.retain(|key, value| match key.as_str() {
                                "id" | "Damage" | "Count" | "Expanded" | "Version" | "Slot" => true,
                                "Data" => matches!(value, Tag::Compound(data) if !data.is_empty()),
                                _ => false,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
        data
    }

    pub(crate) fn command_tiles_equal(first: &Compound, second: &Compound) -> bool {
        fn equal(a: &Tag, b: &Tag) -> bool {
            let equal_float =
                |a: f64, b: f64| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan();
            match (a, b) {
                (Tag::Float(a), Tag::Float(b)) => equal_float(f64::from(*a), f64::from(*b)),
                (Tag::Double(a), Tag::Double(b)) => equal_float(*a, *b),
                (Tag::DoubleArray(a), Tag::DoubleArray(b)) => {
                    a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| equal_float(a, b))
                }
                (Tag::List { items: a, .. }, Tag::List { items: b, .. }) => {
                    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal(a, b))
                }
                (Tag::Compound(a), Tag::Compound(b)) => {
                    a.len() == b.len()
                        && a.iter()
                            .zip(b)
                            .all(|((ak, a), (bk, b))| ak == bk && equal(a, b))
                }
                _ => a == b,
            }
        }
        let is_data = |key: &str| !matches!(key, "x" | "y" | "z");
        let mut first = first.iter().filter(|(key, _)| is_data(key));
        let mut second = second.iter().filter(|(key, _)| is_data(key));
        loop {
            match (first.next(), second.next()) {
                (None, None) => return true,
                (Some((ak, a)), Some((bk, b))) if ak == bk && equal(a, b) => {}
                _ => return false,
            }
        }
    }
    pub(crate) fn restore_tile(&mut self, to: BlockPos, tile: Tag) {
        if let Tag::Compound(mut fields) = tile {
            for (key, coord) in [("x", to.x), ("y", to.y), ("z", to.z)] {
                fields.insert(key.into(), Tag::Int(coord));
            }
            let cp = to.chunk();
            let chunk = self.chunks.get_mut(&cp).unwrap();
            chunk.dirty = true;
            let tiles = &mut chunk.meta.tile_entities;
            tiles.retain(|t| containers::position(t) != Some(to));
            tiles.push(Tag::Compound(fields));
            self.tile_entity_chunks.insert(cp);
            if self.block(to) == crate::ids::BASKET {
                self.changed.insert(to);
                self.invalidate_block_neighbors(to);
            }
        }
    }
    /// BTA sets the block at metadata zero before applying metadata and tile data.
    pub fn set_command_block(
        &mut self,
        pos: BlockPos,
        id: u16,
        meta: u8,
        data: bta_core::nbt::Compound,
    ) -> bool {
        if !self.contains(pos) || id > 0x3fff {
            return false;
        }
        let replaces = (self.block(pos), self.meta(pos)) != (id, 0);
        if replaces && !self.set_block(pos, id, 0) {
            return false;
        }
        let placed = self.block(pos);
        if replaces && let Some(tile) = Container::empty(placed) {
            self.restore_tile(pos, tile.encode(pos, None));
        }
        self.set_block(pos, placed, meta);
        self.set_command_tile_data(pos, data);
        true
    }

    /// Player.pickBlock calls writeAdditionalData on a fresh compound. Save-only
    /// fields, including coordinates and Rust simulation state, must stay behind.
    pub(crate) fn pick_tile_data(&self, pos: BlockPos) -> Option<Compound> {
        use crate::ids::*;
        let block = self.block(pos);
        let keys: &[&str] = match block {
            500 | 501 | 512 | 600 | 611 | THERMAL_VENT => return Some(Compound::new()),
            DISPENSER | 680..=683 | 900 => &["Items"],
            561 => &["Items", "LockedSlots", "Selector"],
            601 => &["item", "hasItem"],
            660..=663 => &["Items", "CookTime", "BurnTime", "MaxBurnTime"],
            TROMMEL_IDLE | TROMMEL_ACTIVE => &["Items", "CookTime", "BurnTime"],
            710..=711 | 713..=714 => &[
                "Text1",
                "Text2",
                "Text3",
                "Text4",
                "Color",
                "Picture",
                "Locked",
                "Glowing",
                "OwnerUUID_msb",
                "OwnerUUID_lsb",
            ],
            712 => &["Colors", "Flip", "Items", "OwnerUUID_msb", "OwnerUUID_lsb"],
            JUKEBOX => &["Record", "Expanded"],
            874 => &["PlantedId", "PlantedData"],
            920..=923 => &["color"],
            1010 | 1012 | 1014 | 1016 | 1018 | 1020 | 1075 | 1077 | 1079 | 1081 => {
                &["Pose", "Armor", "HeldItem"]
            }
            _ => return None,
        };
        let mut data = self.command_tile_data(pos);
        if (block == 601 && !data.contains_key("item"))
            || (block == 874 && !matches!(data.get("PlantedId"), Some(Tag::Int(id)) if *id > 0))
            || (block == JUKEBOX && !data.contains_key("Record"))
        {
            return Some(Compound::new());
        }
        data.retain(|key, _| keys.contains(&key.as_str()));
        Some(data)
    }

    pub(crate) fn apply_item_tile_data(&mut self, pos: BlockPos, stack: crate::ItemStack) -> bool {
        // BlockLogicMobSpawner.onPlacedOnSide runs before IPlaceable restores
        // a copied tile. A raw world write still gets the constructor's pig.
        if stack.id == crate::ids::MOB_SPAWNER && self.block(pos) == crate::ids::MOB_SPAWNER {
            self.set_container(
                pos,
                Container::MobSpawner {
                    entity_id: "none".into(),
                    delay: 20,
                },
            );
        }
        if stack.data.is_empty() || self.tile_tag(pos).is_none() {
            return false;
        }
        let data = stack.data.get();
        let Some(Tag::Compound(tile)) = data.get("tileEntityData") else {
            return false;
        };
        self.set_command_tile_data(pos, tile.clone());
        true
    }

    fn set_command_tile_data(&mut self, pos: BlockPos, mut data: bta_core::nbt::Compound) {
        let Some(current) = self.tile_tag(pos) else {
            return;
        };
        let Some(id) = current.get_string("id") else {
            return;
        };
        // BTA accepts mixed lists while reading commands, but the binary save format
        // stores a single element type. Unknown values of that form cannot be saved.
        data.retain(|_, field| field.retain_serializable_lists());
        if matches!(id, "Sign" | "minecraft:sign") {
            data.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "Text1"
                        | "Text2"
                        | "Text3"
                        | "Text4"
                        | "Color"
                        | "Picture"
                        | "Glowing"
                        | "Locked"
                        | "Owner"
                        | "OwnerUUID_msb"
                        | "OwnerUUID_lsb"
                )
            });
            for key in ["Text1", "Text2", "Text3", "Text4"] {
                let mut line = match data.remove(key) {
                    Some(Tag::String(line)) => line,
                    _ => String::new(),
                };
                let mut units = 0;
                let end = line
                    .char_indices()
                    .find_map(|(i, ch)| {
                        units += ch.len_utf16();
                        (units > 15).then_some(i)
                    })
                    .unwrap_or(line.len());
                line.truncate(end);
                data.insert(key.into(), Tag::String(line));
            }
            for (key, default) in [("Color", 15), ("Picture", 0)] {
                if !matches!(data.get(key), Some(Tag::Int(_))) {
                    data.insert(key.into(), Tag::Int(default));
                }
            }
            for key in ["Locked", "Glowing"] {
                let value = matches!(data.get(key), Some(Tag::Byte(n)) if *n != 0);
                data.insert(key.into(), Tag::Byte(value.into()));
            }
            let owner_keys = ["OwnerUUID_msb", "OwnerUUID_lsb"];
            if !owner_keys
                .iter()
                .all(|key| matches!(data.get(*key), Some(Tag::Long(_))))
            {
                for key in owner_keys {
                    if let Some(value) = current.get_long(key) {
                        data.insert(key.into(), Tag::Long(value));
                    }
                }
            }
        }
        data.insert("id".into(), Tag::String(id.into()));
        self.restore_tile(pos, Tag::Compound(data));
    }
    pub(crate) fn bed_mate(&mut self, pos: BlockPos, meta: u8) -> io::Result<Option<BlockPos>> {
        let direction = [
            Direction::South,
            Direction::West,
            Direction::North,
            Direction::East,
        ][usize::from(meta & 3)];
        let mate = pos.offset(if meta & 8 == 0 {
            direction
        } else {
            direction.opposite()
        });
        self.ensure_chunk(mate.chunk())?;
        Ok((self.block(mate) == 610 && (self.meta(mate) ^ meta) & 11 == 8).then_some(mate))
    }

    pub fn set_block(&mut self, p: BlockPos, id: u16, meta: u8) -> bool {
        self.set_block_inner(p, id, meta, true)
    }

    /// Piston retraction and in-place type changes preserve the other half.
    pub(crate) fn set_piston_part(&mut self, p: BlockPos, id: u16, meta: u8) -> bool {
        self.set_block_inner(p, id, meta, false)
    }

    fn set_block_inner(&mut self, p: BlockPos, id: u16, meta: u8, remove_mate: bool) -> bool {
        if !self.contains(p) || id > 0x3fff {
            return false;
        }
        if id == crate::ids::FIRE && self.ignite_nether_portal(p) {
            return true;
        }
        let old = self.block(p);
        let old_meta = self.meta(p);
        if old == id && old_meta == meta {
            return false;
        }
        let paired_block = if remove_mate && old != id && matches!(old,520..=522 | 524..=525) {
            crate::redstone::piston_mate(self, p)
        } else if old == 610 && id != old {
            let Ok(mate) = self.bed_mate(p, old_meta) else {
                return false;
            };
            mate
        } else if old != id
            && let Some(bottom) = crate::block_props::statue_bottom(old)
        {
            let other = p.offset(if bottom {
                Direction::Up
            } else {
                Direction::Down
            });
            (crate::block_props::statue_bottom(self.block(other)) == Some(!bottom)).then_some(other)
        } else {
            None
        };
        let (x, y, z) = coords(p);
        let old_col = if old != id {
            let c = &self.chunks[&p.chunk()];
            Some(lighting::direct_column(|yy| c.block(x, yy, z), &self.blocks).0)
        } else {
            None
        };
        if old == crate::ids::MOB_SPAWNER
            && old != id
            && let Some(Container::MobSpawner { entity_id, .. }) = self.container(p)
        {
            self.removed_spawners.push((p, entity_id));
        }
        if let Some(update) = crate::redstone::extended_update(old, old_meta, id, meta) {
            self.extended_updates.push((p, update));
        }
        self.store_block(p, id).set_meta(x, y, z, meta);
        if old != id {
            self.changed.insert(p);
            if old == crate::ids::THERMAL_VENT {
                self.owned_vents.remove(&p);
                self.vents.remove(&p);
            }
            if id == crate::ids::THERMAL_VENT {
                self.vents.insert(p);
            }
            if crate::redstone::plate(id) || matches!(id, 500 | 501 | 512 | 542) {
                self.triggers.insert(p);
            } else {
                self.triggers.remove(&p);
            }
            if matches!(old, 920..=923) {
                self.jar_ticks.remove(&p);
            }
            if old == crate::ids::MOB_SPAWNER {
                self.spawner_yaw.remove(&p);
            }
            let new = Container::empty(id);
            if matches!(id, 523 | 600..=601 | 660..=663 | 670..=671 | 640 | 900 | 920..=923) {
                self.furnaces.insert(p);
            } else {
                self.furnaces.remove(&p);
            }
            let preserve = (old & !1 == id & !1
                && matches!(id,500..=501 | 660..=663 | 670..=671 | 680..=683))
                || matches!((old, id), (710, 713) | (711, 714));
            if !preserve {
                let cp = p.chunk();
                let c = self.chunks.get_mut(&cp).unwrap();
                c.meta
                    .tile_entities
                    .retain(|t| containers::position(t) != Some(p));
                if let Some(v) = new {
                    c.meta.tile_entities.push(v.encode(p, None));
                } else if matches!(id, 600 | crate::ids::THERMAL_VENT) {
                    c.meta
                        .tile_entities
                        .push(Tag::Compound(crate::worldgen::decorator::entity(
                            if id == 600 {
                                "minecraft:mesh"
                            } else {
                                "minecraft:thermal_vent"
                            },
                            p,
                        )));
                }
                if c.meta.tile_entities.is_empty() {
                    self.tile_entity_chunks.remove(&cp);
                } else {
                    self.tile_entity_chunks.insert(cp);
                }
            }
            lighting::update_light_at_with_old(self, p, old_col.unwrap());
        } else {
            self.changed.insert(p);
        }
        if let Some(mate) = paired_block {
            self.set_block_inner(mate, crate::ids::AIR, 0, false);
        }
        if old != id && matches!(old, 280..=287 | 290..=300 | crate::ids::LOG_SCORCHED) {
            let radius = if matches!(old, 290..=300) { 1 } else { 4 };
            let border = radius + 1;
            let x_chunks = (p.x.saturating_sub(border) >> 4)..=(p.x.saturating_add(border) >> 4);
            let z_chunks = (p.z.saturating_sub(border) >> 4)..=(p.z.saturating_add(border) >> 4);
            if !x_chunks
                .into_iter()
                .all(|x| z_chunks.clone().all(|z| self.has_chunk(ChunkPos { x, z })))
            {
                return true;
            }
            for x in -radius..=radius {
                for y in -radius..=radius {
                    for z in -radius..=radius {
                        let q = BlockPos {
                            x: p.x.wrapping_add(x),
                            y: p.y + y,
                            z: p.z.wrapping_add(z),
                        };
                        let leaf = self.block(q);
                        let m = self.meta(q);
                        if (290..=300).contains(&leaf) && m & 9 == 0 {
                            self.set_metadata_without_neighbor_updates(q, m | 8);
                        }
                    }
                }
            }
        }
        true
    }
    fn invalidate_block_neighbors(&mut self, p: BlockPos) {
        let center = p.section();
        let edge = |v: i32| match v & 15 {
            0 => -1,
            15 => 1,
            _ => 0,
        };
        let (dx, dy, dz) = (edge(p.x), edge(p.y), edge(p.z));
        for x in dx.min(0)..=dx.max(0) {
            for y in dy.min(0)..=dy.max(0) {
                for z in dz.min(0)..=dz.max(0) {
                    self.invalidate(SectionPos {
                        x: center.x + x,
                        y: center.y + y,
                        z: center.z + z,
                    });
                }
            }
        }
    }
    /// The only way to store a block ID in a resident section: it also keeps
    /// `Loaded::ticking` a superset of the sections with random ticks.
    fn store_block(&mut self, p: BlockPos, id: u16) -> &mut ChunkSection {
        let (x, y, z) = coords(p);
        self.edit_section(p).set_block(x, y, z, id);
        let c = self.chunks.get_mut(&p.chunk()).unwrap();
        c.ticking |= u16::from(crate::sim::farming::has_random_tick(id & 0x3fff)) << (p.y >> 4);
        Arc::make_mut(c.sections[(p.y >> 4) as usize].as_mut().unwrap())
    }
    /// For light, biome and metadata writes; block IDs go through `store_block`.
    fn edit_section(&mut self, p: BlockPos) -> &mut ChunkSection {
        self.invalidate_block_neighbors(p);
        let center = p.section();
        let blocks = &self.blocks;
        let c = self.chunks.get_mut(&p.chunk()).unwrap();
        c.dirty = true;
        if c.sections[center.y as usize].is_none() {
            let mut s = ChunkSection::new(center.y as u8);
            s.biome_map = crate::worldgen::biomes::omitted_section(&c.sections, center.y as usize);
            let base_y = center.y as usize * 16;
            if c.has_sky {
                for z in 0..16 {
                    for x in 0..16 {
                        let h = c.height[x + 16 * z].max(0) as usize;
                        if c.sections[15].is_none() && base_y >= h {
                            for y in 0..16 {
                                s.set_sky_light(x, y, z, 15);
                            }
                        } else {
                            let (col, _) = lighting::direct_column(|yy| c.block(x, yy, z), blocks);
                            for y in 0..16 {
                                s.set_sky_light(x, y, z, col[base_y + y]);
                            }
                        }
                    }
                }
            }
            c.sections[center.y as usize] = Some(Arc::new(s));
        }
        Arc::make_mut(c.sections[center.y as usize].as_mut().unwrap())
    }
    pub(crate) fn write_light(&mut self, p: BlockPos, sky: u8, block: u8) -> bool {
        if self.packed_light(p) == sky << 4 | block {
            return false;
        }
        let (x, y, z) = coords(p);
        let s = self.edit_section(p);
        s.set_sky_light(x, y, z, sky);
        s.set_block_light(x, y, z, block);
        true
    }
    fn invalidate(&mut self, p: SectionPos) {
        if !(0..16).contains(&p.y) {
            return;
        }
        if let Some(c) = self.chunks.get_mut(&chunk(p)) {
            self.clock += 1;
            c.revision[p.y as usize] = self.clock;
            self.dirty.insert(p);
        }
    }
    pub fn take_dirty_sections(&mut self) -> Vec<SectionPos> {
        std::mem::take(&mut self.dirty).into_iter().collect()
    }
    pub fn section_revision(&self, p: SectionPos) -> Option<u64> {
        self.chunks
            .get(&chunk(p))?
            .revision
            .get(p.y as usize)
            .copied()
    }
    pub fn snapshot_section_3x3(&self, p: SectionPos) -> Option<SectionNeighborhood> {
        let c = self.chunks.get(&chunk(p))?;
        let revision = *c.revision.get(p.y as usize)?;
        let neighbors: [Option<&Loaded>; 9] = std::array::from_fn(|i| {
            self.chunks.get(&ChunkPos {
                x: p.x + i as i32 % 3 - 1,
                z: p.z + i as i32 / 3 - 1,
            })
        });
        Some(SectionNeighborhood {
            pos: p,
            revision,
            sections: std::array::from_fn(|i| {
                let neighbor = neighbors[i % 9]?;
                let section_y = usize::try_from(p.y + i as i32 / 9 - 1).ok()?;
                let section = neighbor.sections.get(section_y)?;
                section.clone().or_else(|| {
                    // Empty skyless sections have explicit zero light in render snapshots.
                    static DARK_AIR: std::sync::LazyLock<[Arc<ChunkSection>; 16]> =
                        std::sync::LazyLock::new(|| {
                            std::array::from_fn(|i| Arc::new(ChunkSection::new(i as u8)))
                        });
                    (!neighbor.has_sky).then(|| DARK_AIR[section_y].clone())
                })
            }),
            loaded: std::array::from_fn(|i| neighbors[i % 9].is_some()),
            height_maps: neighbors.map(|c| c.map(|c| c.height.clone())),
            temperature_maps: neighbors.map(|c| c.map(|c| c.temperature.clone())),
            humidity_maps: neighbors.map(|c| c.map(|c| c.humidity.clone())),
            temperature_map: c.temperature.clone(),
            humidity_map: c.humidity.clone(),
            biome_registry: c.biomes.clone(),
        })
    }
    pub fn thermal_vents(&self) -> impl Iterator<Item = BlockPos> + '_ {
        self.vents.iter().copied()
    }

    /// BlockLogicThermalVent.animationTick skips covered openings.
    pub fn vent_smoke(&self, pos: BlockPos) -> Option<bool> {
        if self
            .blocks
            .is_opaque(self.block(pos.offset(crate::Direction::Up)))
        {
            return None;
        }
        Some(
            self.meta(pos) & 7 >= 3
                && self.block(pos.offset(crate::Direction::Down)) == crate::ids::THERMAL_VENT,
        )
    }

    pub fn loaded_tile_entity_count(&self) -> usize {
        self.tile_entity_chunks
            .iter()
            .filter_map(|cp| self.chunks.get(cp))
            .map(|chunk| chunk.meta.tile_entities.len())
            .sum()
    }

    pub fn tile_entity_tags(
        &self,
    ) -> impl Iterator<Item = (BlockPos, &bta_core::nbt::NbtTag)> + '_ {
        self.tile_entity_chunks
            .iter()
            .filter_map(|cp| self.chunks.get(cp))
            .flat_map(|c| c.meta.tile_entities.iter())
            .filter_map(|t| Some((containers::position(t)?, t)))
    }

    pub fn tile_entities_with_data(
        &self,
    ) -> impl Iterator<Item = (BlockPos, Container, &bta_core::nbt::NbtTag)> + '_ {
        self.tile_entity_tags()
            .filter_map(|(pos, t)| Some((pos, Container::decode(t)?, t)))
    }
    pub fn container(&self, p: BlockPos) -> Option<Container> {
        let c = self.chunks.get(&p.chunk())?;
        if let Some(t) = c
            .meta
            .tile_entities
            .iter()
            .find(|t| containers::position(t) == Some(p))
        {
            Container::decode(t)
        } else {
            Container::empty(self.block(p)).map(|v| match v {
                Container::NoteBlock { .. } => Container::NoteBlock {
                    note: (self.meta(p) & 63).min(24),
                },
                other => other,
            })
        }
    }
    pub fn set_container(&mut self, p: BlockPos, value: Container) -> bool {
        if Container::empty(self.block(p)).is_none_or(|expected| {
            std::mem::discriminant(&expected) != std::mem::discriminant(&value)
        }) {
            return false;
        }
        let cp = p.chunk();
        let c = self.chunks.get_mut(&cp).unwrap();
        if let Some(old) = c
            .meta
            .tile_entities
            .iter_mut()
            .find(|t| containers::position(t) == Some(p))
        {
            if Container::decode(old).is_none() {
                return false;
            }
            *old = value.encode(p, Some(old));
        } else {
            c.meta.tile_entities.push(value.encode(p, None));
            self.tile_entity_chunks.insert(cp);
        }
        c.dirty = true;
        if matches!(value, Container::Basket { .. }) {
            self.changed.insert(p);
            self.invalidate_block_neighbors(p);
        }
        true
    }
    pub(crate) fn tick_jar(&mut self, p: BlockPos) {
        let ticks = self.jar_ticks.entry(p).or_insert(0);
        if *ticks == 0 {
            *ticks = self.jar_rng.next_int_bounded(360);
        }
        *ticks = ticks.wrapping_add(1);
    }

    /// TileEntityRendererJarButterfly and MobRendererButterfly.drawButterfly.
    pub fn jar_pose(&self, p: BlockPos, partial: f32) -> (f32, f32, f32) {
        let age = self.jar_ticks.get(&p).copied().unwrap_or(0) as f32 + partial;
        let phase = f64::from(age / 500.) % std::f64::consts::TAU;
        let yaw = ((10. * phase).sin() + 2. * (10. * phase / 3.).sin() - 5. * phase.sin()
            + 2. * (10. * phase / 3.).sin()
            - 3.464 * (phase / 4.).sin())
            * 37.;
        let y = if self.meta(p) & 1 != 0 { 0.5 } else { 0.125 };
        let flap = (crate::math::trig(age, false) + 1.) * 22.5 + 5.;
        (
            y + (f64::from(age) / 20.).sin() as f32 / 16.,
            yaw as f32,
            flap,
        )
    }

    pub(crate) fn tick_spawner_yaw(&mut self, p: BlockPos, delay: i16, active: bool) {
        let [prev, yaw] = self.spawner_yaw.entry(p).or_default();
        *prev = *yaw;
        if active {
            *yaw += f64::from(1000.0 / (f32::from(delay) + 200.0));
            if *yaw > 360. {
                *yaw -= 360.;
                *prev -= 360.;
            }
        }
    }

    pub fn spawner_rotation(&self, p: BlockPos, partial: f32) -> f32 {
        let [prev, yaw] = self.spawner_yaw.get(&p).copied().unwrap_or_default();
        ((prev + (yaw - prev) * f64::from(partial)) * 10.) as f32
    }

    pub(crate) fn furnaces(&self) -> Vec<BlockPos> {
        self.furnaces.iter().copied().collect()
    }
    pub(crate) fn set_metadata_without_neighbor_updates(&mut self, p: BlockPos, data: u8) {
        let (x, y, z) = coords(p);
        self.edit_section(p).set_meta(x, y, z, data);
    }

    /// `Chunk.setBlockIDWithMetadataRaw` keeping the cell's data: redraws the section
    /// without notifications, fluid updates, light or height changes.
    pub(crate) fn set_block_raw(&mut self, p: BlockPos, id: u16) {
        self.store_block(p, id);
    }

    /// The flowing/still IDs use the same material, light and block data.
    /// A phase change redraws the section without notifying block neighbors.
    pub(crate) fn set_fluid_phase(&mut self, p: BlockPos, id: u16) {
        self.set_block_raw(p, id);
    }
    pub(crate) fn take_changes(&mut self) -> BTreeSet<BlockPos> {
        std::mem::take(&mut self.changed)
    }
}
