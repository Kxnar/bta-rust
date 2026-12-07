use crate::{BlockTable, WorldGenerator, WorldType, lighting, storage::WorldStorage};
use bta_core::{
    chunk::{ChunkData, ChunkSection},
    pos::{BlockPos, ChunkPos, SectionPos},
};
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
}
use bta_core::nbt::NbtTag as Tag;
struct Loaded {
    resident_entities: Vec<Tag>,
    entities_loaded: bool,
    meta: ChunkData,
    sections: [Option<Arc<ChunkSection>>; 16],
    revision: [u64; 16],
    direct: Vec<[u8; 256]>,
    temperature: Arc<[f64; 256]>,
    humidity: Arc<[f64; 256]>,
    biomes: Arc<BTreeMap<String, i32>>,
    dirty: bool,
}
impl Loaded {
    fn encode(&self) -> ChunkData {
        ChunkData {
            entities: self
                .meta
                .entities
                .iter()
                .chain(&self.resident_entities)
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
use crate::containers::{self, Container};
pub struct World {
    changed: BTreeSet<BlockPos>,
    chunks: BTreeMap<ChunkPos, Loaded>,
    dirty: BTreeSet<SectionPos>,
    clock: u64,
    pub blocks: BlockTable,
    pub generator: WorldGenerator,
    pub storage: Option<WorldStorage>,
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
        Self {
            changed: Default::default(),
            chunks: Default::default(),
            dirty: Default::default(),
            clock: 0,
            blocks: Default::default(),
            generator: WorldGenerator::new(seed, world_type),
            storage: None,
        }
    }
    pub fn open_save_dir(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::from_storage(WorldStorage::open(path)?)
    }
    pub fn create_new(
        path: impl AsRef<Path>,
        name: &str,
        seed: i64,
        kind: WorldType,
    ) -> io::Result<Self> {
        let mut world = Self::from_storage(WorldStorage::create(path, name, seed, kind)?)?;
        world.ensure_chunk(ChunkPos::default())?;
        let y = world.height(0, 0).unwrap_or(1);
        world.storage.as_mut().unwrap().level.spawn_y = y;
        world.save_dirty_chunks()?;
        Ok(world)
    }
    fn from_storage(s: WorldStorage) -> io::Result<Self> {
        let mut w = Self::new(s.level.random_seed, s.dimension.world_type.parse()?);
        w.storage = Some(s);
        Ok(w)
    }
    pub fn ensure_chunk(&mut self, p: ChunkPos) -> io::Result<()> {
        self.ensure_chunks([p])
    }
    /// Prepare missing chunks independently, then publish them in coordinate order.
    pub fn ensure_chunks(
        &mut self,
        positions: impl IntoIterator<Item = ChunkPos>,
    ) -> io::Result<()> {
        use rayon::prelude::*;
        let missing: BTreeSet<_> = positions
            .into_iter()
            .filter(|p| !self.chunks.contains_key(p))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let load = |p: ChunkPos| -> io::Result<_> {
            if [p.x, p.z]
                .into_iter()
                .any(|v| !(i32::MIN >> 4..=i32::MAX >> 4).contains(&v))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "chunk exceeds block coordinate range",
                ));
            }
            if let Some(storage) = &self.storage
                && let Some(c) = storage.load_chunk(p)?
            {
                return Ok((c, false));
            }
            let mut c = self.generator.generate(p.x, p.z);
            self.generator.decorate(&mut c);
            Ok((c, true))
        };
        let mut chunks: Vec<_> = if missing.len() == 1 {
            vec![load(*missing.first().unwrap())?]
        } else {
            missing
                .into_par_iter()
                .map(load)
                .collect::<io::Result<_>>()?
        };
        chunks.sort_unstable_by_key(|(c, _)| (c.x_pos, c.z_pos));
        for (c, changed) in chunks {
            self.insert_chunk(c, changed);
        }
        Ok(())
    }
    pub(crate) fn load_entities(&mut self, entities: &mut crate::entities::Entities) {
        for c in self.chunks.values_mut().filter(|c| !c.entities_loaded) {
            let mut resident = Vec::new();
            c.meta.entities.retain(|t| {
                if entities.load(t) {
                    resident.push(t.clone());
                    false
                } else {
                    true
                }
            });
            c.resident_entities = resident;
            c.entities_loaded = true;
        }
    }
    pub(crate) fn store_entities(&mut self, mut records: BTreeMap<ChunkPos, Vec<Tag>>) {
        for (p, c) in &mut self.chunks {
            let next = records.remove(p).unwrap_or_default();
            if next != c.resident_entities {
                c.resident_entities = next;
                c.dirty = true;
            }
        }
    }
    pub fn chunk_data(&self, p: ChunkPos) -> Option<ChunkData> {
        self.chunks.get(&p).map(Loaded::encode)
    }
    pub fn loaded_chunks(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.chunks.keys().copied()
    }
    pub fn contains(&self, p: BlockPos) -> bool {
        (0..256).contains(&p.y) && self.chunks.contains_key(&p.chunk())
    }
    pub fn insert_chunk(&mut self, mut c: ChunkData, dirty: bool) {
        let p = ChunkPos {
            x: c.x_pos,
            z: c.z_pos,
        };
        let mut direct = Vec::with_capacity(256);
        for z in 0..16 {
            for x in 0..16 {
                direct.push(
                    lighting::direct_column(|y| c.get_block(x, y, z) & 0x3fff, &self.blocks).0,
                );
            }
        }
        let sections = std::mem::take(&mut c.sections).map(|s| s.map(Arc::from));
        let biomes = Arc::new(c.biome_registry.clone());
        self.chunks.insert(
            p,
            Loaded {
                resident_entities: vec![],
                entities_loaded: false,
                temperature: Arc::new(c.temperature_map),
                humidity: Arc::new(c.humidity_map),
                meta: c,
                sections,
                dirty,
                direct,
                biomes,
                revision: [0; 16],
            },
        );
        for dz in -1..=1 {
            for dx in -1..=1 {
                for y in 0..16 {
                    self.invalidate(SectionPos {
                        x: p.x + dx,
                        y,
                        z: p.z + dz,
                    });
                }
            }
        }
        // Reconcile both sides of a newly loaded seam, including persisted light.
        let mut seeds = Vec::new();
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            if !self.chunks.contains_key(&ChunkPos {
                x: p.x + dx,
                z: p.z + dz,
            }) {
                continue;
            }
            for y in 0..256 {
                for i in 0..16 {
                    let x = p.x * 16
                        + match dx {
                            -1 => 0,
                            1 => 15,
                            _ => i,
                        };
                    let z = p.z * 16
                        + match dz {
                            -1 => 0,
                            1 => 15,
                            _ => i,
                        };
                    seeds.extend([
                        BlockPos { x, y, z },
                        BlockPos {
                            x: x.wrapping_add(dx),
                            y,
                            z: z.wrapping_add(dz),
                        },
                    ]);
                }
            }
        }
        lighting::relax(self, seeds);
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
    pub fn packed_light(&self, p: BlockPos) -> u8 {
        if p.y >= 256 {
            return 0xf0;
        }
        let (x, y, z) = coords(p);
        self.section(p.section())
            .map_or(0, |s| s.get_packed_light(x, y, z))
    }
    pub fn height(&self, x: i32, z: i32) -> Option<i32> {
        let p = BlockPos { x, y: 0, z };
        Some(
            self.chunks.get(&p.chunk())?.meta.height_map[((x & 15) + 16 * (z & 15)) as usize]
                .into(),
        )
    }
    pub(crate) fn direct_sky(&self, p: BlockPos) -> u8 {
        self.chunks[&p.chunk()].direct[((p.x & 15) + 16 * (p.z & 15)) as usize][p.y as usize]
    }
    pub(crate) fn refresh_column(&mut self, p: BlockPos) {
        let (x, _, z) = coords(p);
        let Some(c) = self.chunks.get_mut(&p.chunk()) else {
            return;
        };
        let (col, h) = lighting::direct_column(
            |y| {
                c.sections[y / 16]
                    .as_ref()
                    .map_or(0, |s| s.get_block(x, y % 16, z) & 0x3fff)
            },
            &self.blocks,
        );
        c.direct[x + 16 * z] = col;
        c.meta.height_map[x + 16 * z] = h;
        c.meta.average_block_height =
            c.meta.height_map.iter().map(|&h| i32::from(h)).sum::<i32>() / 256;
    }
    pub fn set_block(&mut self, p: BlockPos, id: u16, meta: u8) -> bool {
        if !self.contains(p) || id > 0x3fff {
            return false;
        }
        let old = self.block(p);
        if old == id && self.meta(p) == meta {
            return false;
        }
        let (x, y, z) = coords(p);
        let s = self.edit_section(p);
        s.set_block(x, y, z, id);
        s.set_meta(x, y, z, meta);
        if old != id {
            self.changed.insert(p);
            let new = Container::empty(id);
            let preserve = matches!(
                old,
                crate::ids::FURNACE_STONE_IDLE | crate::ids::FURNACE_STONE_ACTIVE
            ) && matches!(new, Some(Container::Furnace(_)));
            if !preserve {
                let c = self.chunks.get_mut(&p.chunk()).unwrap();
                c.meta
                    .tile_entities
                    .retain(|t| containers::position(t) != Some(p));
                if let Some(v) = new {
                    c.meta.tile_entities.push(v.encode(p, None));
                }
            }
            lighting::update_light_at(self, p);
        } else {
            self.changed.insert(p);
        }
        true
    }
    fn edit_section(&mut self, p: BlockPos) -> &mut ChunkSection {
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
        let c = self.chunks.get_mut(&p.chunk()).unwrap();
        c.dirty = true;
        Arc::make_mut(
            c.sections[center.y as usize]
                .get_or_insert_with(|| Arc::new(ChunkSection::new(center.y as u8))),
        )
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
        Some(SectionNeighborhood {
            pos: p,
            revision,
            sections: std::array::from_fn(|i| {
                self.section(SectionPos {
                    x: p.x + i as i32 % 3 - 1,
                    y: p.y + i as i32 / 9 - 1,
                    z: p.z + i as i32 / 3 % 3 - 1,
                })
                .cloned()
            }),
            temperature_map: c.temperature.clone(),
            humidity_map: c.humidity.clone(),
            biome_registry: c.biomes.clone(),
        })
    }
    pub fn container(&self, p: BlockPos) -> Option<Container> {
        let c = self.chunks.get(&p.chunk())?;
        let t = c
            .meta
            .tile_entities
            .iter()
            .find(|t| containers::position(t) == Some(p))?;
        Container::decode(t)
    }
    pub fn set_container(&mut self, p: BlockPos, value: Container) -> bool {
        if !matches!(
            (Container::empty(self.block(p)), &value),
            (Some(Container::Chest(_)), Container::Chest(_))
                | (Some(Container::Furnace(_)), Container::Furnace(_))
        ) {
            return false;
        }
        let c = self.chunks.get_mut(&p.chunk()).unwrap();
        if let Some(old) = c
            .meta
            .tile_entities
            .iter_mut()
            .find(|t| containers::position(t) == Some(p))
        {
            *old = value.encode(p, Some(old));
        } else {
            c.meta.tile_entities.push(value.encode(p, None));
        }
        c.dirty = true;
        true
    }
    pub(crate) fn furnaces(&self) -> Vec<BlockPos> {
        self.chunks
            .values()
            .flat_map(|c| &c.meta.tile_entities)
            .filter(|t| matches!(t.get_string("id"), Some("minecraft:furnace" | "Furnace")))
            .filter_map(containers::position)
            .collect()
    }
    pub(crate) fn take_changes(&mut self) -> BTreeSet<BlockPos> {
        std::mem::take(&mut self.changed)
    }
    pub fn save_dirty_chunks(&mut self) -> io::Result<()> {
        let s = self.storage.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "world has no save directory")
        })?;
        for c in self.chunks.values_mut().filter(|c| c.dirty) {
            s.save_chunk(&c.encode())?;
            c.dirty = false;
        }
        s.save_metadata()
    }
}
