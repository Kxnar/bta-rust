//! McRegion persistence. Existing NBT fields are carried through by bta-core.
use crate::WorldType;
use bta_core::{
    chunk::ChunkData,
    level::{DimensionData, LevelData},
    nbt::{NbtTag, write_gzip_file},
    pos::ChunkPos,
    region::RegionFile,
};
use parking_lot::{Condvar, Mutex, RwLock, RwLockReadGuard};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
    borrow::Borrow,
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{
        Arc, LazyLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
    thread::JoinHandle,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub(crate) struct PendingChunk {
    pub(crate) x_pos: i32,
    pub(crate) z_pos: i32,
    pub(crate) version: i32,
    pub(crate) average_block_height: i32,
    pub(crate) ticks_on_unload: i64,
    pub(crate) terrain_populated: bool,
    pub(crate) height: Arc<[i16; 256]>,
    pub(crate) temperature: Arc<[f64; 256]>,
    pub(crate) humidity: Arc<[f64; 256]>,
    pub(crate) biomes: Arc<BTreeMap<String, i32>>,
    pub(crate) sections: [Option<Arc<bta_core::chunk::ChunkSection>>; 16],
    pub(crate) entities: Vec<NbtTag>,
    pub(crate) residents: Vec<NbtTag>,
    pub(crate) tile_entities: Vec<NbtTag>,
    pub(crate) raw_extra_level_tags: bta_core::nbt::Compound,
}

impl PendingChunk {
    pub(crate) fn to_zlib_bytes(&self) -> io::Result<Vec<u8>> {
        let sections = self.sections.each_ref().map(|s| s.as_deref());
        bta_core::chunk::ChunkSaveParts {
            x_pos: self.x_pos,
            z_pos: self.z_pos,
            average_block_height: self.average_block_height,
            ticks_on_unload: self.ticks_on_unload,
            terrain_populated: self.terrain_populated,
            height_map: &self.height,
            temperature_map: &self.temperature,
            humidity_map: &self.humidity,
            biome_registry: &self.biomes,
            sections: &sections,
            entities: &self.entities,
            extra_entities: &self.residents,
            tile_entities: &self.tile_entities,
            raw_extra_level_tags: &self.raw_extra_level_tags,
        }
        .to_zlib_bytes()
    }

    pub(crate) fn to_chunk_data(&self) -> ChunkData {
        ChunkData {
            x_pos: self.x_pos,
            z_pos: self.z_pos,
            version: self.version,
            average_block_height: self.average_block_height,
            ticks_on_unload: self.ticks_on_unload,
            terrain_populated: self.terrain_populated,
            height_map: *self.height,
            temperature_map: *self.temperature,
            humidity_map: *self.humidity,
            biome_registry: (*self.biomes).clone(),
            entities: self
                .entities
                .iter()
                .chain(&self.residents)
                .cloned()
                .collect(),
            tile_entities: self.tile_entities.clone(),
            raw_extra_level_tags: self.raw_extra_level_tags.clone(),
            sections: self
                .sections
                .each_ref()
                .map(|s| s.as_deref().cloned().map(Box::new)),
        }
    }
}

struct ChunkSaveJob {
    root: PathBuf,
    dim: i32,
    region: (i32, i32),
    chunks: BTreeMap<(i32, i32), Arc<PendingChunk>>,
}

struct MetadataSaveJob {
    root: PathBuf,
    dim: i32,
    player_file: Option<(String, NbtTag)>,
    dimension_nbt: NbtTag,
    level_nbt: NbtTag,
}

enum SaveJob {
    Chunks(ChunkSaveJob),
    Metadata(MetadataSaveJob),
}

#[derive(Default)]
struct AsyncQueue {
    pending: FxHashMap<(i32, ChunkPos), Arc<PendingChunk>>,
    failed_chunks: Vec<(i32, ChunkPos)>,
    queue: VecDeque<SaveJob>,
    in_flight: usize,
    last_err: Option<io::Error>,
    closed: bool,
}

/// `LevelStorageBase.lockSession`: opening a save stamps `session.lock`, and
/// every later write first checks that the stamp is still this session's
/// (SAVE-39). Handles opened within this process share one stamp.
struct SessionLock {
    path: PathBuf,
    token: i64,
}

impl SessionLock {
    fn acquire(root: &Path) -> io::Result<Self> {
        let path = root.join("session.lock");
        let token = unix_millis();
        fs::write(&path, token.to_be_bytes())?;
        Ok(Self { path, token })
    }
    fn check(&self) -> io::Result<()> {
        let held = fs::read(&self.path)
            .ok()
            .and_then(|bytes| bytes.first_chunk().copied().map(i64::from_be_bytes))
            .ok_or_else(|| io::Error::other("Failed to check session lock, aborting"))?;
        if held != self.token {
            return Err(io::Error::other(
                "The save is being accessed from another location, aborting",
            ));
        }
        Ok(())
    }
}

fn unix_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub(crate) type CompressedChunk = (i32, i32, Vec<u8>);
pub(crate) type CompressedRegionBatch = ((i32, i32), Vec<CompressedChunk>);
type PendingRegions = BTreeMap<(i32, i32), BTreeMap<(i32, i32), Arc<PendingChunk>>>;
type RegionHandle = Arc<Mutex<RegionFile>>;
type RegionCache = HashMap<(i32, i32, i32), RegionHandle>;

struct SaveGateInner {
    session: SessionLock,
    io: RwLock<()>,
    regions: Mutex<RegionCache>,
    async_q: Mutex<AsyncQueue>,
    cv: Condvar,
}

impl SaveGateInner {
    fn open_region_locked(
        cache: &mut RegionCache,
        root: &Path,
        dim: i32,
        (x, z): (i32, i32),
    ) -> io::Result<RegionHandle> {
        let key = (dim, x, z);
        if let Some(region) = cache.get(&key) {
            return Ok(Arc::clone(region));
        }
        // Bound the number of open files as the player visits new regions.
        if cache.len() >= 64 {
            cache.clear();
        }
        let path = root
            .join("dimensions")
            .join(dim.to_string())
            .join("region")
            .join(format!("r.{x}.{z}.mcr"));
        fs::create_dir_all(path.parent().unwrap())?;
        let region = Arc::new(Mutex::new(RegionFile::open_or_create(path)?));
        cache.insert(key, Arc::clone(&region));
        Ok(region)
    }

    fn write_regions_pending_sync(
        &self,
        root: &Path,
        dim: i32,
        regions: &PendingRegions,
    ) -> io::Result<()> {
        use rayon::prelude::*;
        let items: Vec<&PendingChunk> = regions
            .values()
            .flat_map(|chunks| chunks.values().map(Arc::as_ref))
            .collect();
        if items.is_empty() {
            return Ok(());
        }
        let compressed: Vec<(i32, i32, Vec<u8>)> = if items.len() == 1 {
            let c = items[0];
            vec![(c.x_pos, c.z_pos, c.to_zlib_bytes()?)]
        } else {
            items
                .into_par_iter()
                .map(|c| Ok((c.x_pos, c.z_pos, c.to_zlib_bytes()?)))
                .collect::<io::Result<_>>()?
        };
        let mut by_region: BTreeMap<(i32, i32), Vec<CompressedChunk>> = BTreeMap::new();
        for (x, z, payload) in compressed {
            by_region
                .entry((x >> 5, z >> 5))
                .or_default()
                .push((x, z, payload));
        }
        self.write_compressed_regions_sync(root, dim, by_region.into_iter().collect())
    }

    fn write_region_sync<T: Borrow<ChunkData>>(
        &self,
        root: &Path,
        dim: i32,
        region_pos: (i32, i32),
        chunks: impl IntoIterator<Item = T>,
    ) -> io::Result<()> {
        use rayon::prelude::*;
        let items: Vec<T> = chunks.into_iter().collect();
        if items.is_empty() {
            return Ok(());
        }
        let compressed: Vec<(i32, i32, Vec<u8>)> = if items.len() == 1 {
            let c = items[0].borrow();
            vec![(c.x_pos, c.z_pos, c.to_zlib_bytes()?)]
        } else {
            let refs: Vec<&ChunkData> = items.iter().map(Borrow::borrow).collect();
            refs.into_par_iter()
                .map(|c| Ok((c.x_pos, c.z_pos, c.to_zlib_bytes()?)))
                .collect::<io::Result<_>>()?
        };
        self.write_compressed_regions_sync(root, dim, vec![(region_pos, compressed)])
    }

    fn write_compressed_regions_sync(
        &self,
        root: &Path,
        dim: i32,
        regions: Vec<CompressedRegionBatch>,
    ) -> io::Result<()> {
        use rayon::prelude::*;
        if regions.is_empty() {
            return Ok(());
        }
        tracing::debug!(
            regions = regions.len(),
            chunks = regions
                .iter()
                .map(|(_, chunks)| chunks.len())
                .sum::<usize>(),
            "writing region batches"
        );
        let _guard = self.io.write();
        self.session.check()?;
        let handles: Vec<((i32, i32), RegionHandle, Vec<CompressedChunk>)> = {
            let mut cache = self.regions.lock();
            if cache.len() + regions.len() > 64 {
                cache.clear();
            }
            let mut out = Vec::with_capacity(regions.len());
            for (pos, chunks) in regions {
                let handle = Self::open_region_locked(&mut cache, root, dim, pos)?;
                out.push((pos, handle, chunks));
            }
            out
        };
        if handles.len() == 1 {
            let (pos, handle, chunks) = handles.into_iter().next().unwrap();
            let result = handle.lock().write_compressed_chunks_batch(chunks);
            if result.is_err() {
                self.regions.lock().remove(&(dim, pos.0, pos.1));
            }
            return result;
        }
        let results: Vec<((i32, i32), io::Result<()>)> = handles
            .into_par_iter()
            .map(|(pos, handle, chunks)| {
                let res = handle.lock().write_compressed_chunks_batch(chunks);
                (pos, res)
            })
            .collect();
        let mut first_err = None;
        for (pos, res) in results {
            if let Err(e) = res {
                self.regions.lock().remove(&(dim, pos.0, pos.1));
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

struct SaveGate {
    inner: Arc<SaveGateInner>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl SaveGate {
    fn open(root: &Path) -> io::Result<Self> {
        Ok(Self {
            inner: Arc::new(SaveGateInner {
                session: SessionLock::acquire(root)?,
                io: Default::default(),
                regions: Default::default(),
                async_q: Default::default(),
                cv: Default::default(),
            }),
            worker: Default::default(),
        })
    }
    fn ensure_worker(&self) {
        let mut slot = self.worker.lock();
        if slot.is_some() {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let handle = std::thread::Builder::new()
            .name("bta-save".into())
            .spawn(move || {
                enum WorkerBatch {
                    Chunks {
                        root: PathBuf,
                        dim: i32,
                        regions: PendingRegions,
                    },
                    Metadata(MetadataSaveJob),
                }
                loop {
                    let batch = {
                        let mut q = inner.async_q.lock();
                        while q.queue.is_empty() && !q.closed {
                            inner.cv.wait(&mut q);
                        }
                        match q.queue.pop_front() {
                            Some(SaveJob::Chunks(first)) => {
                                let root = first.root;
                                let dim = first.dim;
                                let mut regions = BTreeMap::new();
                                regions.insert(first.region, first.chunks);
                                while let Some(SaveJob::Chunks(next)) = q.queue.front()
                                    && next.dim == dim
                                    && next.root == root
                                {
                                    let Some(SaveJob::Chunks(next)) = q.queue.pop_front() else {
                                        unreachable!()
                                    };
                                    regions.entry(next.region).or_default().extend(next.chunks);
                                }
                                q.in_flight += 1;
                                WorkerBatch::Chunks { root, dim, regions }
                            }
                            Some(SaveJob::Metadata(job)) => {
                                q.in_flight += 1;
                                WorkerBatch::Metadata(job)
                            }
                            None => break,
                        }
                    };
                    match batch {
                        WorkerBatch::Chunks { root, dim, regions } => {
                            let res = inner.write_regions_pending_sync(&root, dim, &regions);
                            let mut q = inner.async_q.lock();
                            if let Err(e) = res {
                                // Keep failed snapshots in `pending` so reads see the
                                // latest state and a later save can retry them.
                                for c in regions.values().flat_map(|m| m.values()) {
                                    q.failed_chunks.push((
                                        dim,
                                        ChunkPos {
                                            x: c.x_pos,
                                            z: c.z_pos,
                                        },
                                    ));
                                }
                                if q.last_err.is_none() {
                                    q.last_err = Some(e);
                                }
                            } else {
                                for c in regions.values().flat_map(|m| m.values()) {
                                    let key = (
                                        dim,
                                        ChunkPos {
                                            x: c.x_pos,
                                            z: c.z_pos,
                                        },
                                    );
                                    if q.pending.get(&key).is_some_and(|cur| Arc::ptr_eq(cur, c)) {
                                        q.pending.remove(&key);
                                    }
                                }
                            }
                            q.in_flight -= 1;
                            if q.queue.is_empty() && q.in_flight == 0 {
                                inner.cv.notify_all();
                            }
                        }
                        WorkerBatch::Metadata(job) => {
                            let res = (|| -> io::Result<()> {
                                let _guard = inner.io.write();
                                inner.session.check()?;
                                if let Some((name, tag)) = &job.player_file {
                                    let dir = job.root.join("players");
                                    fs::create_dir_all(&dir)?;
                                    write_metadata(&dir, name, tag)?;
                                }
                                let dim_dir = job.root.join("dimensions").join(job.dim.to_string());
                                write_metadata(&dim_dir, "dimension.dat", &job.dimension_nbt)?;
                                write_metadata(&job.root, "level.dat", &job.level_nbt)
                            })();
                            let mut q = inner.async_q.lock();
                            if let Err(e) = res
                                && q.last_err.is_none()
                            {
                                q.last_err = Some(e);
                            }
                            q.in_flight -= 1;
                            if q.queue.is_empty() && q.in_flight == 0 {
                                inner.cv.notify_all();
                            }
                        }
                    }
                }
            })
            .expect("spawning bta-save thread");
        *slot = Some(handle);
    }

    fn is_idle(&self) -> bool {
        let q = self.inner.async_q.lock();
        q.queue.is_empty() && q.in_flight == 0
    }
    fn flush(&self) -> io::Result<()> {
        let mut q = self.inner.async_q.lock();
        if !q.queue.is_empty() || q.in_flight > 0 {
            let start = std::time::Instant::now();
            let queued = q.queue.len();
            while !q.queue.is_empty() || q.in_flight > 0 {
                self.inner.cv.wait(&mut q);
            }
            tracing::debug!(
                queued,
                elapsed_us = start.elapsed().as_micros() as u64,
                "save queue drained"
            );
        }
        if let Some(err) = q.last_err.take() {
            return Err(err);
        }
        Ok(())
    }
}

impl Drop for SaveGate {
    fn drop(&mut self) {
        {
            let mut q = self.inner.async_q.lock();
            q.closed = true;
            self.inner.cv.notify_all();
        }
        if let Some(handle) = self.worker.lock().take() {
            let _ = handle.join();
        }
    }
}
static SAVE_GATES: LazyLock<Mutex<BTreeMap<PathBuf, Weak<SaveGate>>>> =
    LazyLock::new(Default::default);

/// Flush any already-open in-process save gate for `path` without touching `session.lock`.
fn flush_existing_gate(path: &Path) -> io::Result<()> {
    let Ok(key) = path.canonicalize() else {
        return Ok(());
    };
    let existing = SAVE_GATES.lock().get(&key).and_then(Weak::upgrade);
    if let Some(gate) = existing {
        gate.flush()?;
    }
    Ok(())
}

/// Independent storage handles to the same save must also serialize region allocation.
fn save_gate(path: &Path) -> io::Result<Arc<SaveGate>> {
    let key = path.canonicalize()?;
    let mut gates = SAVE_GATES.lock();
    if let Some(gate) = gates.get(&key).and_then(Weak::upgrade) {
        return Ok(gate);
    }
    gates.retain(|_, g| g.strong_count() > 0);
    let gate = Arc::new(SaveGate::open(&key)?);
    gates.insert(key, Arc::downgrade(&gate));
    Ok(gate)
}
/// Values supplied by the creation screen before the first level.dat is written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CreationSettings {
    pub cheats_enabled: bool,
    pub game_rules: bta_core::nbt::Compound,
    pub spawn_config: bta_core::nbt::Compound,
    pub overworld_settings: bta_core::nbt::Compound,
    pub nether_settings: bta_core::nbt::Compound,
}

/// Read-only batch scanner scoped to a single `io.read()` hold, reusing open
/// `RegionFile` handles from the initial slot-presence pass across waves.
pub(crate) struct SavedChunkScanner<'a> {
    storage: &'a WorldStorage,
    _guard: RwLockReadGuard<'a, ()>,
    pending: FxHashMap<ChunkPos, Arc<PendingChunk>>,
    pool: Mutex<FxHashMap<(i32, i32), Vec<RegionFile>>>,
}

impl SavedChunkScanner<'_> {
    /// Scan one distance-ordered wave in parallel, skipping any chunk whose
    /// lower-bound squared distance strictly exceeds `best_d_sq_bits`.
    pub(crate) fn scan_wave<T: Send>(
        &self,
        wave: &[(ChunkPos, f64)],
        best_d_sq_bits: &AtomicU64,
        hit_d_sq: impl Fn(&T) -> Option<f64> + Sync,
        scan_pending: impl Fn(ChunkPos, &ChunkData) -> T + Sync,
        scan_nbt: impl Fn(ChunkPos, &NbtTag) -> io::Result<T> + Sync,
    ) -> io::Result<Vec<T>> {
        use rayon::prelude::*;
        if wave.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut disk = Vec::new();
        for &(p, min_d_sq) in wave {
            if min_d_sq > f64::from_bits(best_d_sq_bits.load(Ordering::Relaxed)) {
                continue;
            }
            if let Some(cached) = self.pending.get(&p) {
                let chunk = cached.to_chunk_data();
                let res = scan_pending(p, &chunk);
                if let Some(d_sq) = hit_d_sq(&res) {
                    best_d_sq_bits.fetch_min(d_sq.to_bits(), Ordering::Relaxed);
                }
                out.push(res);
            } else {
                disk.push((p, min_d_sq));
            }
        }
        if disk.is_empty() {
            return Ok(out);
        }
        let scan_one = |(p, min_d_sq): (ChunkPos, f64)| -> io::Result<Option<T>> {
            if min_d_sq > f64::from_bits(best_d_sq_bits.load(Ordering::Relaxed)) {
                return Ok(None);
            }
            let key = (p.x >> 5, p.z >> 5);
            let mut rf = {
                let mut pool = self.pool.lock();
                pool.get_mut(&key).and_then(Vec::pop)
            };
            if rf.is_none() {
                match RegionFile::open_readonly(self.storage.region(key)) {
                    Ok(opened) => rf = Some(opened),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                    Err(e) => return Err(e),
                }
            }
            let mut rf = rf.unwrap();
            let read = rf.read_chunk_nbt(p.x, p.z);
            self.pool.lock().entry(key).or_default().push(rf);
            match read {
                Ok((_, t)) => {
                    let res = scan_nbt(p, &t)?;
                    if let Some(d_sq) = hit_d_sq(&res) {
                        best_d_sq_bits.fetch_min(d_sq.to_bits(), Ordering::Relaxed);
                    }
                    Ok(Some(res))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        };
        if disk.len() == 1 {
            if let Some(res) = scan_one(disk[0])? {
                out.push(res);
            }
            return Ok(out);
        }
        let scanned: Vec<Option<T>> = disk
            .into_par_iter()
            .map(scan_one)
            .collect::<io::Result<_>>()?;
        out.extend(scanned.into_iter().flatten());
        Ok(out)
    }
}

pub struct WorldStorage {
    io_gate: Arc<SaveGate>,
    root: PathBuf,
    dim: i32,
    pub level: LevelData,
    pub(crate) dimension: DimensionData,
}
impl WorldStorage {
    pub(crate) fn map_directory(&self) -> PathBuf {
        self.root.join("data")
    }

    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::open_dimension(path, 0)
    }
    pub fn open_dimension(path: impl AsRef<Path>, dim: i32) -> io::Result<Self> {
        let root = path.as_ref().to_owned();
        flush_existing_gate(&root)?;
        let level = LevelData::from_world_dir(&root)?;
        // Chunks older than this hold byte block IDs, which Java converts
        // before loading. Reading them unconverted would erase the terrain.
        if level.version < 19133 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("save version {} must be converted first", level.version),
            ));
        }
        let dim = Self::stored_dimension(&root, dim)?;
        let mut dimension = DimensionData::from_world_dir(&root, dim)?;
        // Java `DimensionData.fromCompoundTag` replaces an unregistered type
        // with `WorldTypeGroups.DEFAULT` for the dimension (SAVE-21).
        if dimension.world_type.parse::<WorldType>().is_err() {
            let kind = if dim == 0 {
                WorldType::OverworldExtended
            } else {
                WorldType::Nether
            };
            dimension.world_type = kind.key().into();
        }
        Ok(Self {
            io_gate: save_gate(&root)?,
            level,
            dimension,
            root,
            dim,
        })
    }
    fn stored_dimension(root: &Path, dim: i32) -> io::Result<i32> {
        if !matches!(dim, 1 | -1) {
            return Ok(dim);
        }
        // BTA migrates the old player Dimension value -1 to 1. Keep reading
        // an existing legacy directory if the save has never been migrated.
        for id in [1, -1] {
            let dir = root.join("dimensions").join(id.to_string());
            if dir.join("dimension.dat").try_exists()?
                || dir.join("dimension.dat_old").try_exists()?
            {
                return Ok(id);
            }
        }
        Ok(1)
    }
    pub(crate) fn linked_dimension(&self, dim: i32) -> io::Result<Self> {
        self.io_gate.flush()?;
        let dim = Self::stored_dimension(&self.root, dim)?;
        let dir = self.root.join("dimensions").join(dim.to_string());
        {
            let _guard = self.io_gate.inner.io.write();
            if dim == 1
                && !dir.join("dimension.dat").try_exists()?
                && !dir.join("dimension.dat_old").try_exists()?
            {
                fs::create_dir_all(dir.join("region"))?;
                let kind = linked_nether(self.dimension.world_type.parse::<WorldType>()?);
                let record = Self::new_dimension(kind)?;
                write_metadata(&dir, "dimension.dat", &record.to_nbt())?;
            }
        }
        let mut dimension = DimensionData::from_world_dir(&self.root, dim)?;
        // Java `DimensionData.fromCompoundTag` replaces an unregistered type
        // with `WorldTypeGroups.DEFAULT` for the dimension (SAVE-21).
        if dimension.world_type.parse::<WorldType>().is_err() {
            let kind = if dim == 0 {
                WorldType::OverworldExtended
            } else {
                WorldType::Nether
            };
            dimension.world_type = kind.key().into();
        }
        Ok(Self {
            io_gate: Arc::clone(&self.io_gate),
            root: self.root.clone(),
            dim,
            level: self.level.clone(),
            dimension,
        })
    }
    fn new_dimension(kind: WorldType) -> io::Result<DimensionData> {
        let blank = NbtTag::compound([("Data", NbtTag::Compound(Default::default()))]);
        let mut data = DimensionData::from_nbt(&blank)?;
        data.world_type = kind.key().into();
        data.weather = crate::WeatherManager::new(kind).saved();
        Ok(data)
    }
    pub fn create(
        path: impl AsRef<Path>,
        name: &str,
        seed: i64,
        kind: WorldType,
    ) -> io::Result<Self> {
        Self::create_configured(path, name, seed, kind, CreationSettings::default())
    }
    pub(crate) fn create_configured(
        path: impl AsRef<Path>,
        name: &str,
        seed: i64,
        kind: WorldType,
        settings: CreationSettings,
    ) -> io::Result<Self> {
        let root = path.as_ref().to_owned();
        fs::create_dir_all(&root)?;
        if fs::read_dir(&root)?.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "save directory must be empty",
            ));
        }
        fs::create_dir(root.join("dimensions"))?;
        let blank = NbtTag::compound([("Data", NbtTag::Compound(Default::default()))]);
        let mut level = LevelData::from_nbt(&blank)?;
        level.cheats_enabled = settings.cheats_enabled;
        level.game_rules = settings.game_rules;
        level.spawn_config = settings.spawn_config;
        level.level_name = name.into();
        level.random_seed = seed;
        level.time = creation_time(kind);
        let mut dimension = Self::new_dimension(kind)?;
        let dim = kind.dimension();
        if dim == 0 {
            dimension.dimension_settings = settings.overworld_settings;
        }
        if dim != 0 {
            let home = root.join("dimensions/0");
            fs::create_dir_all(home.join("region"))?;
            write_metadata(
                &home,
                "dimension.dat",
                &Self::new_dimension(WorldType::OverworldDefault)?.to_nbt(),
            )?;
            level.player = Some([("Dimension".into(), NbtTag::Int(dim))].into());
        }
        let s = Self {
            io_gate: save_gate(&root)?,
            root,
            dim,
            level,
            dimension,
        };
        fs::create_dir_all(s.dim_dir().join("region"))?;
        s.save_metadata()?;
        // Minecraft.createAndStartWorld writes a header for every dimension, so
        // the linked types are known before the first visit (SAVE-38).
        if dim == 0 {
            let mut nether = Self::new_dimension(linked_nether(kind))?;
            let mut drift = nether.clone();
            nether.dimension_settings = settings.nether_settings;
            drift.world_type = "minecraft:drift.default".into();
            for (id, header) in [(1, nether), (2, drift)] {
                let dir = s.root.join("dimensions").join(id.to_string());
                fs::create_dir_all(&dir)?;
                write_metadata(&dir, "dimension.dat", &header.to_nbt())?;
            }
        }
        Ok(s)
    }
    fn player_name(&self) -> io::Result<Option<String>> {
        let Some(uuid) = self.level.last_player_uuid.as_deref() else {
            return Ok(None);
        };
        if uuid.len() != 36
            || !uuid.bytes().enumerate().all(|(i, c)| {
                if [8, 13, 18, 23].contains(&i) {
                    c == b'-'
                } else {
                    c.is_ascii_hexdigit()
                }
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid LastPlayerUUID",
            ));
        }
        Ok(Some(format!("{uuid}.dat")))
    }
    pub(crate) fn read_player(&self) -> io::Result<Option<NbtTag>> {
        self.io_gate.flush()?;
        if let Some(name) = self.player_name()? {
            let path = self.root.join("players").join(name);
            // Java `LevelStorageBase.getPlayerData` logs any read failure and
            // falls back to the `level.dat` player (SAVE-41).
            if let Ok((_, t)) = bta_core::nbt::read_gzip_file(path) {
                return Ok(Some(t));
            }
        }
        Ok(self.level.player.clone().map(NbtTag::Compound))
    }
    /// Non-blocking metadata + player checkpoint for live autosave / pause saves.
    /// Keeps in-memory `level.player` immediately up to date and writes metadata on `bta-save`.
    pub(crate) fn enqueue_metadata_and_player(&mut self, tag: NbtTag) -> io::Result<()> {
        let player_file = if let Some(name) = self.player_name()? {
            Some((name, tag))
        } else {
            self.level.player = tag.as_compound().cloned();
            None
        };
        let dimension_nbt = self.dimension.to_nbt();
        let mut level_nbt = self.level.to_nbt();
        if let NbtTag::Compound(root) = &mut level_nbt
            && let Some(NbtTag::Compound(data)) = root.get_mut("Data")
        {
            data.insert("LastPlayed".into(), NbtTag::Long(unix_millis()));
        }
        self.io_gate.ensure_worker();
        let mut q = self.io_gate.inner.async_q.lock();
        if let Some(err) = q.last_err.take() {
            return Err(err);
        }
        // Coalesce any older queued metadata snapshot for this dimension.
        let dim = self.dim;
        q.queue
            .retain(|job| !matches!(job, SaveJob::Metadata(m) if m.dim == dim));
        q.queue.push_back(SaveJob::Metadata(MetadataSaveJob {
            root: self.root.clone(),
            dim: self.dim,
            player_file,
            dimension_nbt,
            level_nbt,
        }));
        self.io_gate.inner.cv.notify_one();
        Ok(())
    }
    fn dim_dir(&self) -> PathBuf {
        self.root.join("dimensions").join(self.dim.to_string())
    }
    fn region(&self, (x, z): (i32, i32)) -> PathBuf {
        self.dim_dir().join("region").join(format!("r.{x}.{z}.mcr"))
    }
    /// Open a scoped read-only scanner for `positions`, checking region headers
    /// once and keeping any newly opened read-only `RegionFile`s pooled for
    /// immediate reuse across subsequent waves.
    pub(crate) fn open_chunk_scanner(
        &self,
        positions: &[ChunkPos],
    ) -> io::Result<(SavedChunkScanner<'_>, FxHashSet<ChunkPos>)> {
        let mut present = FxHashSet::default();
        let mut pending = FxHashMap::default();
        let mut by_region: FxHashMap<(i32, i32), Vec<ChunkPos>> = FxHashMap::default();
        if !positions.is_empty() {
            let q = self.io_gate.inner.async_q.lock();
            for &p in positions {
                if let Some(cached) = q.pending.get(&(self.dim, p)) {
                    present.insert(p);
                    pending.insert(p, Arc::clone(cached));
                } else {
                    by_region.entry((p.x >> 5, p.z >> 5)).or_default().push(p);
                }
            }
        }
        let guard = self.io_gate.inner.io.read();
        let mut pool: FxHashMap<(i32, i32), Vec<RegionFile>> = FxHashMap::default();
        let mark_present = |rf: &RegionFile, chunks: &[ChunkPos], out: &mut FxHashSet<ChunkPos>| {
            let mut bits = [0u64; 16];
            for (lx, lz) in rf.list_present_slots() {
                let idx = (lx + 32 * lz) as usize;
                bits[idx >> 6] |= 1u64 << (idx & 63);
            }
            for &p in chunks {
                let idx = ((p.x & 31) + 32 * (p.z & 31)) as usize;
                if bits[idx >> 6] & (1u64 << (idx & 63)) != 0 {
                    out.insert(p);
                }
            }
        };
        for (region_pos, chunks) in by_region {
            let cached = self
                .io_gate
                .inner
                .regions
                .lock()
                .get(&(self.dim, region_pos.0, region_pos.1))
                .cloned();
            if let Some(handle) = cached {
                let rf = handle.lock();
                mark_present(&rf, &chunks, &mut present);
                continue;
            }
            match RegionFile::open_readonly(self.region(region_pos)) {
                Ok(rf) => {
                    mark_present(&rf, &chunks, &mut present);
                    pool.entry(region_pos).or_default().push(rf);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok((
            SavedChunkScanner {
                storage: self,
                _guard: guard,
                pending,
                pool: Mutex::new(pool),
            },
            present,
        ))
    }

    /// Decode a saved chunk NBT record into `(ChunkData, no_height_map, relocated)` using
    /// the exact SAVE-07 / SAVE-31 rules.
    fn decode_loaded_chunk(p: ChunkPos, t: &NbtTag) -> io::Result<(ChunkData, bool, bool)> {
        let mut c = ChunkData::from_nbt(t)?;
        let no_height_map = t
            .get("Level")
            .is_none_or(|l| l.get_short_array("HeightMap").is_none());
        tracing::trace!(x = p.x, z = p.z, "read region chunk");
        // ChunkLoaderRegion.loadChunk relocates a chunk whose embedded
        // coordinates disagree with its region slot (SAVE-31).
        let relocated = (c.x_pos, c.z_pos) != (p.x, p.z);
        if relocated {
            tracing::warn!(
                x = p.x,
                z = p.z,
                got_x = c.x_pos,
                got_z = c.z_pos,
                "relocating chunk"
            );
            (c.x_pos, c.z_pos) = (p.x, p.z);
        }
        Ok((c, no_height_map, relocated))
    }

    /// Load all existing saved chunks among `positions` in parallel, opening
    /// each touched region file at most once per worker thread and skipping
    /// missing regions/slots via a header pass.
    pub(crate) fn load_chunks_batch(
        &self,
        positions: &[ChunkPos],
    ) -> io::Result<Vec<(ChunkPos, ChunkData, bool, bool)>> {
        if positions.is_empty() {
            return Ok(Vec::new());
        }
        let (scanner, existing) = self.open_chunk_scanner(positions)?;
        let wave: Vec<(ChunkPos, f64)> = positions
            .iter()
            .copied()
            .filter(|p| existing.contains(p))
            .map(|p| (p, 0.0))
            .collect();
        let inf = AtomicU64::new(f64::INFINITY.to_bits());
        scanner.scan_wave(
            &wave,
            &inf,
            |_| None,
            |p, c| (p, c.clone(), false, false),
            |p, t| {
                let (c, no_hm, relocated) = Self::decode_loaded_chunk(p, t)?;
                Ok((p, c, no_hm, relocated))
            },
        )
    }

    pub fn load_chunk(&self, p: ChunkPos) -> io::Result<Option<ChunkData>> {
        Ok(self.load_chunk_checked(p)?.map(|(c, _, _)| c))
    }
    /// [`Self::load_chunk`], also reporting whether the saved chunk had no
    /// `HeightMap` (SAVE-07) and whether its coordinates were relocated (SAVE-31).
    pub(crate) fn load_chunk_checked(
        &self,
        p: ChunkPos,
    ) -> io::Result<Option<(ChunkData, bool, bool)>> {
        if let Some(cached) = self
            .io_gate
            .inner
            .async_q
            .lock()
            .pending
            .get(&(self.dim, p))
            .cloned()
        {
            return Ok(Some((cached.to_chunk_data(), false, false)));
        }
        let _guard = self.io_gate.inner.io.read();
        let read = || -> io::Result<(ChunkData, bool, bool)> {
            let (_, t) = RegionFile::open_readonly(self.region((p.x >> 5, p.z >> 5)))?
                .read_chunk_nbt(p.x, p.z)?;
            Self::decode_loaded_chunk(p, &t)
        };
        match read() {
            Ok(c) => Ok(Some(c)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub fn save_chunk(&self, c: &ChunkData) -> io::Result<()> {
        self.save_region_chunks((c.x_pos >> 5, c.z_pos >> 5), [c])
    }
    pub(crate) fn enqueue_regions_chunks(
        &self,
        regions: BTreeMap<(i32, i32), Vec<PendingChunk>>,
    ) -> io::Result<()> {
        if regions.is_empty() {
            return Ok(());
        }
        self.io_gate.ensure_worker();
        let mut q = self.io_gate.inner.async_q.lock();
        if let Some(err) = q.last_err.take() {
            return Err(err);
        }
        let mut pushed = false;
        for (region, chunks) in regions {
            if chunks.is_empty() {
                continue;
            }
            pushed = true;
            let wrapped: Vec<Arc<PendingChunk>> = chunks.into_iter().map(Arc::new).collect();
            for c in &wrapped {
                q.pending.insert(
                    (
                        self.dim,
                        ChunkPos {
                            x: c.x_pos,
                            z: c.z_pos,
                        },
                    ),
                    Arc::clone(c),
                );
            }
            // Coalesce into any already-queued job for the same region so repeated
            // pause-save or eviction ticks avoid rewriting the same chunks.
            if let Some(SaveJob::Chunks(existing)) = q.queue.iter_mut().find(|job| {
                matches!(
                    job,
                    SaveJob::Chunks(j) if j.dim == self.dim && j.region == region && j.root == self.root
                )
            }) {
                for c in wrapped {
                    existing.chunks.insert((c.x_pos, c.z_pos), c);
                }
            } else {
                let chunks = wrapped
                    .into_iter()
                    .map(|c| ((c.x_pos, c.z_pos), c))
                    .collect();
                q.queue.push_back(SaveJob::Chunks(ChunkSaveJob {
                    root: self.root.clone(),
                    dim: self.dim,
                    region,
                    chunks,
                }));
            }
        }
        if pushed {
            self.io_gate.inner.cv.notify_one();
        }
        Ok(())
    }
    /// Drop any queued (not yet running) async metadata job for this dimension when
    /// an authoritative synchronous save is about to write newer player + level metadata.
    pub(crate) fn discard_queued_metadata(&self) {
        let mut q = self.io_gate.inner.async_q.lock();
        let dim = self.dim;
        q.queue
            .retain(|job| !matches!(job, SaveJob::Metadata(m) if m.dim == dim));
    }
    pub(crate) fn is_async_idle(&self) -> bool {
        self.io_gate.is_idle()
    }
    pub(crate) fn flush_async(&self) -> io::Result<()> {
        self.io_gate.flush()
    }
    pub(crate) fn take_failed_chunks(&self) -> Vec<ChunkPos> {
        let mut q = self.io_gate.inner.async_q.lock();
        let dim = self.dim;
        let mut out = Vec::new();
        q.failed_chunks.retain(|&(d, p)| {
            if d == dim {
                out.push(p);
                false
            } else {
                true
            }
        });
        out
    }
    /// Retry writing any evicted chunks whose previous async write failed.
    pub(crate) fn flush_pending_chunks(&self) -> io::Result<()> {
        self.io_gate.flush()?;
        let dim = self.dim;
        let pending: Vec<(ChunkPos, Arc<PendingChunk>)> = {
            let q = self.io_gate.inner.async_q.lock();
            q.pending
                .iter()
                .filter(|&(&(d, _), _)| d == dim)
                .map(|(&(_, p), c)| (p, Arc::clone(c)))
                .collect()
        };
        if pending.is_empty() {
            return Ok(());
        }
        let mut by_region: PendingRegions = BTreeMap::new();
        for (p, c) in &pending {
            by_region
                .entry((p.x >> 5, p.z >> 5))
                .or_default()
                .insert((p.x, p.z), Arc::clone(c));
        }
        self.io_gate
            .inner
            .write_regions_pending_sync(&self.root, dim, &by_region)?;
        let mut q = self.io_gate.inner.async_q.lock();
        for (p, c) in pending {
            if q.pending
                .get(&(dim, p))
                .is_some_and(|cur| Arc::ptr_eq(cur, &c))
            {
                q.pending.remove(&(dim, p));
            }
        }
        Ok(())
    }
    pub(crate) fn save_region_chunks(
        &self,
        region: (i32, i32),
        chunks: impl IntoIterator<Item = impl Borrow<ChunkData>>,
    ) -> io::Result<()> {
        self.io_gate.flush()?;
        let mut saved = Vec::new();
        self.io_gate.inner.write_region_sync(
            &self.root,
            self.dim,
            region,
            chunks.into_iter().inspect(|c| {
                let b = c.borrow();
                saved.push(ChunkPos {
                    x: b.x_pos,
                    z: b.z_pos,
                });
            }),
        )?;
        if !saved.is_empty() {
            let mut q = self.io_gate.inner.async_q.lock();
            for p in saved {
                q.pending.remove(&(self.dim, p));
            }
        }
        Ok(())
    }
    pub(crate) fn save_compressed_regions(
        &self,
        regions: Vec<CompressedRegionBatch>,
    ) -> io::Result<()> {
        if regions.is_empty() {
            return Ok(());
        }
        self.io_gate.flush()?;
        let saved: Vec<ChunkPos> = regions
            .iter()
            .flat_map(|(_, chunks)| chunks.iter().map(|&(x, z, _)| ChunkPos { x, z }))
            .collect();
        self.io_gate
            .inner
            .write_compressed_regions_sync(&self.root, self.dim, regions)?;
        if !saved.is_empty() {
            let mut q = self.io_gate.inner.async_q.lock();
            for p in saved {
                q.pending.remove(&(self.dim, p));
            }
        }
        Ok(())
    }
    /// SaveFormatBase.renameWorld edits only Data.LevelName. Retain unknown
    /// tags and LastPlayed instead of serializing the in-game level model.
    pub fn rename_world(dir: &Path, name: &str) -> io::Result<()> {
        let gate = save_gate(dir)?;
        gate.flush()?;
        let _guard = gate.inner.io.write();
        let (_, mut level) = bta_core::nbt::read_gzip_file(dir.join("level.dat"))?;
        if let NbtTag::Compound(root) = &mut level
            && let Some(NbtTag::Compound(data)) = root.get_mut("Data")
        {
            data.insert("LevelName".into(), NbtTag::String(name.into()));
            write_metadata(dir, "level.dat", &level)
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing level Data compound",
            ))
        }
    }

    pub fn save_metadata(&self) -> io::Result<()> {
        self.save_metadata_with_player(None)
    }

    pub(crate) fn save_metadata_and_player(&mut self, tag: NbtTag) -> io::Result<()> {
        let player_file = if let Some(name) = self.player_name()? {
            Some((name, tag))
        } else {
            self.level.player = tag.as_compound().cloned();
            None
        };
        self.save_metadata_with_player(player_file)
    }

    fn save_metadata_with_player(&self, player_file: Option<(String, NbtTag)>) -> io::Result<()> {
        {
            let mut q = self.io_gate.inner.async_q.lock();
            let dim = self.dim;
            q.queue.retain(|job| {
                !matches!(
                    job,
                    SaveJob::Metadata(m)
                        if m.dim == dim && (player_file.is_some() || m.player_file.is_none())
                )
            });
        }
        self.io_gate.flush()?;
        let _guard = self.io_gate.inner.io.write();
        self.io_gate.inner.session.check()?;
        let dim = self.dim_dir();
        let dimension = self.dimension.to_nbt();
        // LevelData.serialize writes System.currentTimeMillis() (SAVE-11).
        let mut level = self.level.to_nbt();
        if let NbtTag::Compound(root) = &mut level
            && let Some(NbtTag::Compound(data)) = root.get_mut("Data")
        {
            data.insert("LastPlayed".into(), NbtTag::Long(unix_millis()));
        }
        let players_dir = self.root.join("players");
        if player_file.is_some() {
            fs::create_dir_all(&players_dir)?;
        }
        // Stage independent files in parallel under the save gate, then publish
        // in the original order only after every write has succeeded.
        let (player_backup, dim_backup, level_backup) =
            std::thread::scope(|scope| -> io::Result<_> {
                let player_task = player_file.as_ref().map(|(name, tag)| {
                    let dir = &players_dir;
                    std::thread::Builder::new().spawn_scoped(scope, move || -> io::Result<bool> {
                        write_gzip_file(dir.join(format!("{name}_new")), "", tag)?;
                        stage_backup(dir, name)
                    })
                });
                let dim_write = std::thread::Builder::new().spawn_scoped(scope, || {
                    write_gzip_file(dim.join("dimension.dat_new"), "", &dimension)
                })?;
                let dim_old = std::thread::Builder::new()
                    .spawn_scoped(scope, || stage_backup(&dim, "dimension.dat"))?;
                let level_old = std::thread::Builder::new()
                    .spawn_scoped(scope, || stage_backup(&self.root, "level.dat"))?;
                write_gzip_file(self.root.join("level.dat_new"), "", &level)?;
                dim_write.join().expect("dimension writer panicked")?;
                let player_backup = match player_task {
                    Some(h) => h?.join().expect("player writer panicked")?,
                    None => false,
                };
                Ok((
                    player_backup,
                    dim_old.join().expect("dimension backup panicked")?,
                    level_old.join().expect("level backup panicked")?,
                ))
            })?;
        if let Some((name, _)) = &player_file {
            publish_metadata(&players_dir, name, player_backup)?;
        }
        publish_metadata(&dim, "dimension.dat", dim_backup)?;
        publish_metadata(&self.root, "level.dat", level_backup)
    }
}
fn write_metadata(dir: &Path, name: &str, tag: &NbtTag) -> io::Result<()> {
    write_gzip_file(dir.join(format!("{name}_new")), "", tag)?;
    publish_metadata(dir, name, stage_backup(dir, name)?)
}

fn stage_backup(dir: &Path, name: &str) -> io::Result<bool> {
    let path = dir.join(name);
    let Ok(bytes) = fs::read(&path) else {
        return Ok(false);
    };
    if bta_core::nbt::read_gzip_bytes(&bytes).is_ok() {
        fs::write(dir.join(format!("{name}_old_new")), &bytes)?;
        return Ok(true);
    }
    Ok(false)
}

fn publish_metadata(dir: &Path, name: &str, backup: bool) -> io::Result<()> {
    if backup {
        fs::rename(
            dir.join(format!("{name}_old_new")),
            dir.join(format!("{name}_old")),
        )?;
    }
    fs::rename(dir.join(format!("{name}_new")), dir.join(name))?;
    Ok(())
}

/// `WorldTypeGroups.Group.get(Dimension.NETHER)`.
const fn linked_nether(overworld: WorldType) -> WorldType {
    match overworld {
        WorldType::OverworldSkyblock => WorldType::NetherSkyblock,
        WorldType::OverworldBeta173 => WorldType::NetherBeta173,
        _ => WorldType::Nether,
    }
}

/// `WorldType.onWorldCreation` for the created dimension's type: the base type
/// leaves the clock at zero, `WorldTypeOverworld` sets 75000, `WorldTypeNether`
/// 72000 and `WorldTypeOverworldHell` 576000 (WORLD-10, WORLD-16).
pub(crate) const fn creation_time(kind: WorldType) -> i64 {
    match kind {
        WorldType::Nether | WorldType::NetherBeta173 | WorldType::NetherSkyblock => 72_000,
        WorldType::OverworldHell => 576_000,
        WorldType::Empty | WorldType::Debug => 0,
        _ => 75_000,
    }
}
