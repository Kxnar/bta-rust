//! McRegion persistence. Existing NBT fields are carried through by bta-core.
use crate::WorldType;
use bta_core::{
    chunk::ChunkData,
    level::{DimensionData, LevelData},
    nbt::{NbtTag, write_gzip_file},
    pos::ChunkPos,
    region::RegionFile,
};
use parking_lot::{Mutex, RwLock};
use std::{
    borrow::Borrow,
    collections::{BTreeMap, HashMap},
    sync::{Arc, LazyLock, Weak},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
#[derive(Default)]
struct SaveGate {
    io: RwLock<()>,
    regions: Mutex<HashMap<(i32, i32, i32), RegionFile>>,
}
/// Independent storage handles to the same save must also serialize region allocation.
fn save_gate(path: &Path) -> io::Result<Arc<SaveGate>> {
    static GATES: LazyLock<Mutex<BTreeMap<PathBuf, Weak<SaveGate>>>> =
        LazyLock::new(Default::default);
    let key = path.canonicalize()?;
    let mut gates = GATES.lock();
    if let Some(gate) = gates.get(&key).and_then(Weak::upgrade) {
        return Ok(gate);
    }
    gates.retain(|_, g| g.strong_count() > 0);
    let gate = Arc::new(SaveGate::default());
    gates.insert(key, Arc::downgrade(&gate));
    Ok(gate)
}
pub struct WorldStorage {
    io_gate: Arc<SaveGate>,
    root: PathBuf,
    dim: i32,
    pub level: LevelData,
    pub dimension: DimensionData,
}
impl WorldStorage {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::open_dimension(path, 0)
    }
    pub fn open_dimension(path: impl AsRef<Path>, dim: i32) -> io::Result<Self> {
        let root = path.as_ref().to_owned();
        Ok(Self {
            io_gate: save_gate(&root)?,
            level: LevelData::from_world_dir(&root)?,
            dimension: DimensionData::from_world_dir(&root, dim)?,
            root,
            dim,
        })
    }
    pub fn create(
        path: impl AsRef<Path>,
        name: &str,
        seed: i64,
        kind: WorldType,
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
        level.level_name = name.into();
        level.random_seed = seed;
        level.time = 75000;
        let mut dimension = DimensionData::from_nbt(&blank)?;
        dimension.world_type = kind.key().into();
        let s = Self {
            io_gate: save_gate(&root)?,
            root,
            dim: 0,
            level,
            dimension,
        };
        fs::create_dir_all(s.dim_dir().join("region"))?;
        s.save_metadata()?;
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
        if let Some(name) = self.player_name()? {
            let path = self.root.join("players").join(name);
            match bta_core::nbt::read_gzip_file(path) {
                Ok((_, t)) => return Ok(Some(t)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(self.level.player.clone().map(NbtTag::Compound))
    }
    pub(crate) fn save_player(&mut self, tag: NbtTag) -> io::Result<()> {
        let _guard = self.io_gate.io.write();
        if let Some(name) = self.player_name()? {
            let dir = self.root.join("players");
            fs::create_dir_all(&dir)?;
            write_metadata(&dir, &name, &tag)?;
        } else {
            self.level.player = tag.as_compound().cloned();
        }
        Ok(())
    }
    fn dim_dir(&self) -> PathBuf {
        self.root.join("dimensions").join(self.dim.to_string())
    }
    fn region(&self, (x, z): (i32, i32)) -> PathBuf {
        self.dim_dir().join("region").join(format!("r.{x}.{z}.mcr"))
    }
    pub fn load_chunk(&self, p: ChunkPos) -> io::Result<Option<ChunkData>> {
        let _guard = self.io_gate.io.read();
        let read = || -> io::Result<ChunkData> {
            let (_, t) = RegionFile::open_readonly(self.region((p.x >> 5, p.z >> 5)))?
                .read_chunk_nbt(p.x, p.z)?;
            let c = ChunkData::from_nbt(&t)?;
            tracing::trace!(x = p.x, z = p.z, "read region chunk");
            if (c.x_pos, c.z_pos) != (p.x, p.z) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "chunk coordinates disagree with region slot",
                ));
            }
            Ok(c)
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
    pub(crate) fn save_region_chunks(
        &self,
        (x, z): (i32, i32),
        chunks: impl IntoIterator<Item = impl Borrow<ChunkData>>,
    ) -> io::Result<()> {
        let _guard = self.io_gate.io.write();
        let mut cache = self.io_gate.regions.lock();
        let key = (self.dim, x, z);
        // Bound the number of open files as the player visits new regions.
        if cache.len() >= 64 && !cache.contains_key(&key) {
            cache.clear();
        }
        let region = match cache.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let path = self.region((x, z));
                fs::create_dir_all(path.parent().unwrap())?;
                entry.insert(RegionFile::open_or_create(path)?)
            }
        };
        let result = region.write_chunks_batch(chunks.into_iter().map(|c| {
            let c = c.borrow();
            (c.x_pos, c.z_pos, "", c.to_nbt())
        }));
        if result.is_err() {
            cache.remove(&key);
        }
        result
    }
    pub fn save_metadata(&self) -> io::Result<()> {
        let _guard = self.io_gate.io.write();
        write_metadata(&self.dim_dir(), "dimension.dat", &self.dimension.to_nbt())?;
        write_metadata(&self.root, "level.dat", &self.level.to_nbt())
    }
}
fn write_metadata(dir: &Path, name: &str, tag: &NbtTag) -> io::Result<()> {
    let path = dir.join(name);
    let staging = dir.join(format!("{name}_new"));
    write_gzip_file(&staging, "", tag)?;
    if path.exists() && bta_core::nbt::read_gzip_file(&path).is_ok() {
        let backup = dir.join(format!("{name}_old_new"));
        let mut copy = fs::File::create(&backup)?;
        io::copy(&mut fs::File::open(&path)?, &mut copy)?;
        copy.sync_all()?;
        drop(copy);
        fs::rename(backup, dir.join(format!("{name}_old")))?;
    }
    fs::rename(staging, path)?;
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}
