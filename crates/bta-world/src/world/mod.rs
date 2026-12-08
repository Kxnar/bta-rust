mod residency;

use crate::{
    BlockTable, WorldGenerator, WorldType,
    containers::{self, Container},
    lighting,
    storage::WorldStorage,
};
use bta_core::{
    chunk::{ChunkData, ChunkSection},
    nbt::NbtTag as Tag,
    pos::{BlockPos, ChunkPos, SectionPos},
};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::Arc,
};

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
struct Loaded {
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
    fn encode(&self, residents: &[Tag]) -> ChunkData {
        ChunkData {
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
        }
    }
}
pub struct World {
    changed: BTreeSet<BlockPos>,
    furnaces: BTreeSet<BlockPos>,
    pub(crate) triggers: BTreeSet<BlockPos>,
    chunks: FxHashMap<ChunkPos, Loaded>,
    dirty: FxHashSet<SectionPos>,
    population_rng: bta_core::rng::JavaRandom,
    /// World.immediatelyUpdatedPositions: shared by every owner decorated in one tick.
    population_ticks: FxHashSet<(BlockPos, u16)>,
    clock: u64,
    async_eviction: bool,
    pub blocks: BlockTable,
    pub generator: WorldGenerator,
    pub storage: Option<WorldStorage>,
    pub(crate) difficulty: i32,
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
            triggers: Default::default(),
            changed: Default::default(),
            chunks: Default::default(),
            dirty: Default::default(),
            population_rng: bta_core::rng::JavaRandom::new(seed),
            population_ticks: Default::default(),
            clock: 0,
            async_eviction: false,
            generator: WorldGenerator::with_table(seed, world_type, blocks.clone()),
            blocks,
            storage: None,
            difficulty: 2,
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
        let mut world = Self::from_storage(WorldStorage::create(path, name, seed, kind)?)?;
        // Fixed `getInitialSpawnLocation` overrides (WORLD-14, WORLD-16).
        let fixed = match kind {
            WorldType::OverworldSkyblock => Some(BlockPos { x: 0, y: 66, z: 0 }),
            WorldType::Empty | WorldType::Debug => Some(BlockPos { x: 0, y: 1, z: 0 }),
            _ => None,
        };
        let spawn = if let Some(spawn) = fixed {
            world.ensure_chunk(spawn.chunk())?;
            spawn
        } else if let Some(spawn) = world.generator.natural_spawn() {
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
    pub(crate) fn from_storage(s: WorldStorage) -> io::Result<Self> {
        let mut w = Self::new(s.level.random_seed, s.dimension.world_type.parse()?);
        w.difficulty = s.level.difficulty;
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
    /// Registry key stored in the chunk, including imported saves with remapped biome IDs.
    pub fn biome_at(&self, p: BlockPos) -> Option<&str> {
        let chunk = self.chunks.get(&p.chunk())?;
        let y = p.y.clamp(0, 255) as usize;
        let slot = chunk.sections[y / 16]
            .as_ref()
            .or_else(|| chunk.sections.iter().rev().flatten().next())?;
        let id = i32::from(slot.get_biome((p.x & 15) as usize, y % 16, (p.z & 15) as usize));
        chunk
            .biomes
            .iter()
            .find(|(_, value)| **value == id)
            .map(|(key, _)| key.as_str())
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
    /// Transfer a piston-carried block with its complete tile NBT, including unknown fields.
    pub(crate) fn move_block(&mut self, from: BlockPos, to: BlockPos) {
        let (id, meta) = (self.block(from), self.meta(from));
        let tiles = &mut self
            .chunks
            .get_mut(&from.chunk())
            .unwrap()
            .meta
            .tile_entities;
        let tile = tiles
            .iter()
            .position(|t| containers::position(t) == Some(from))
            .map(|i| tiles.swap_remove(i));
        self.set_block(from, crate::ids::AIR, 0);
        self.set_block(to, id, meta);
        if let Some(tile) = tile {
            self.restore_tile(to, tile);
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
    pub(crate) fn restore_tile(&mut self, to: BlockPos, tile: Tag) {
        if let Tag::Compound(mut fields) = tile {
            for (key, coord) in [("x", to.x), ("y", to.y), ("z", to.z)] {
                fields.insert(key.into(), Tag::Int(coord));
            }
            let chunk = self.chunks.get_mut(&to.chunk()).unwrap();
            chunk.dirty = true;
            let tiles = &mut chunk.meta.tile_entities;
            tiles.retain(|t| containers::position(t) != Some(to));
            tiles.push(Tag::Compound(fields));
            if self.block(to) == crate::ids::BASKET {
                self.changed.insert(to);
                self.invalidate_block_neighbors(to);
            }
        }
    }
    pub fn set_block(&mut self, p: BlockPos, id: u16, meta: u8) -> bool {
        if !self.contains(p) || id > 0x3fff {
            return false;
        }
        if id == crate::ids::FIRE && self.ignite_nether_portal(p) {
            return true;
        }
        let old = self.block(p);
        if old == id && self.meta(p) == meta {
            return false;
        }
        let (x, y, z) = coords(p);
        let old_col = if old != id {
            let c = &self.chunks[&p.chunk()];
            Some(lighting::direct_column(|yy| c.block(x, yy, z), &self.blocks).0)
        } else {
            None
        };
        let s = self.edit_section(p);
        s.set_block(x, y, z, id);
        s.set_meta(x, y, z, meta);
        if old != id {
            self.changed.insert(p);
            if crate::redstone::plate(id) || matches!(id, 500 | 501 | 512 | 542) {
                self.triggers.insert(p);
            } else {
                self.triggers.remove(&p);
            }
            let new = Container::empty(id);
            if matches!(id, 660..=663 | 670..=671 | 640 | 900) {
                self.furnaces.insert(p);
            } else {
                self.furnaces.remove(&p);
            }
            let preserve = (old & !1 == id & !1
                && matches!(id,500..=501 | 660..=663 | 670..=671 | 680..=683))
                || matches!((old, id), (710, 713) | (711, 714));
            if !preserve {
                let c = self.chunks.get_mut(&p.chunk()).unwrap();
                c.meta
                    .tile_entities
                    .retain(|t| containers::position(t) != Some(p));
                if let Some(v) = new {
                    c.meta.tile_entities.push(v.encode(p, None));
                }
            }
            lighting::update_light_at_with_old(self, p, old_col.unwrap());
        } else {
            self.changed.insert(p);
        }
        if old != id && matches!(old,280..=287|290..=300) {
            let radius = if old < 290 { 4 } else { 1 };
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
                            self.set_block(q, leaf, m | 8);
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
    fn edit_section(&mut self, p: BlockPos) -> &mut ChunkSection {
        self.invalidate_block_neighbors(p);
        let center = p.section();
        let blocks = &self.blocks;
        let c = self.chunks.get_mut(&p.chunk()).unwrap();
        c.dirty = true;
        if c.sections[center.y as usize].is_none() {
            let mut s = ChunkSection::new(center.y as u8);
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
    pub fn tile_entities_with_data(
        &self,
    ) -> impl Iterator<Item = (BlockPos, Container, &bta_core::nbt::NbtTag)> + '_ {
        self.chunks
            .values()
            .flat_map(|c| c.meta.tile_entities.iter())
            .filter_map(|t| Some((containers::position(t)?, Container::decode(t)?, t)))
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
        let c = self.chunks.get_mut(&p.chunk()).unwrap();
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
        }
        c.dirty = true;
        if matches!(value, Container::Basket { .. }) {
            self.changed.insert(p);
            self.invalidate_block_neighbors(p);
        }
        true
    }
    pub(crate) fn furnaces(&self) -> Vec<BlockPos> {
        self.furnaces.iter().copied().collect()
    }
    pub(crate) fn take_changes(&mut self) -> BTreeSet<BlockPos> {
        std::mem::take(&mut self.changed)
    }
}
