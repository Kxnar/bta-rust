//! McRegion location table and sector allocation.
use crate::nbt::{self, NbtTag, invalid};
use flate2::read::GzDecoder;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
const SECTOR: usize = 4096;
pub fn region_coords(cx: i32, cz: i32) -> (i32, i32) {
    (cx >> 5, cz >> 5)
}
fn slot(x: i32, z: i32) -> usize {
    ((x & 31) + 32 * (z & 31)) as usize
}
pub struct RegionFile {
    file: File,
    locations: [u32; 1024],
    used: Vec<bool>,
    writable: bool,
}
impl RegionFile {
    pub fn open_readonly(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::load(File::open(path)?, false)
    }
    pub fn open_or_create(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::load(
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)?,
            true,
        )
    }
    fn load(mut file: File, writable: bool) -> io::Result<Self> {
        if writable && file.metadata()?.len() == 0 {
            file.set_len((2 * SECTOR) as u64)?
        }
        let len = file.metadata()?.len();
        if len < 8192 {
            return Err(invalid("truncated region header"));
        }
        let mut table = [0; SECTOR];
        file.read_exact(&mut table)?;
        let locations = std::array::from_fn(|i| {
            u32::from_be_bytes(table[4 * i..4 * i + 4].try_into().unwrap())
        });
        let mut used =
            vec![false; usize::try_from(len / 4096).map_err(|_| invalid("region too large"))?];
        used[..2].fill(true);
        for &word in &locations {
            if word == 0 {
                continue;
            }
            let start = (word >> 8) as usize;
            let n = (word & 255) as usize;
            let range = used
                .get_mut(start..start + n)
                .ok_or_else(|| invalid("location outside region"))?;
            if n == 0 || range.iter().any(|v| *v) {
                return Err(invalid("invalid or overlapping sector allocation"));
            }
            range.fill(true);
        }
        Ok(Self {
            file,
            locations,
            used,
            writable,
        })
    }
    pub fn list_present_slots(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.locations
            .iter()
            .enumerate()
            .filter(|(_, w)| **w != 0)
            .map(|(i, _)| ((i % 32) as i32, (i / 32) as i32))
    }
    pub fn read_chunk_nbt(&mut self, x: i32, z: i32) -> io::Result<(String, NbtTag)> {
        let word = self.locations[slot(x, z)];
        if word == 0 {
            return Err(io::Error::new(io::ErrorKind::NotFound, "empty chunk slot"));
        }
        self.file
            .seek(SeekFrom::Start(u64::from(word >> 8) * 4096))?;
        let mut h = [0; 5];
        self.file.read_exact(&mut h)?;
        let len = u32::from_be_bytes(h[..4].try_into().unwrap()) as usize;
        if len == 0 || len > (word as usize & 255) * SECTOR - 4 {
            return Err(invalid("invalid chunk record length"));
        }
        let mut b = vec![0; len - 1];
        self.file.read_exact(&mut b)?;
        match h[4] {
            1 => nbt::read_compressed(GzDecoder::new(&b[..])),
            2 => nbt::read_zlib_bytes(&b),
            3 => nbt::read_named_root(&b[..]),
            _ => Err(invalid("unknown region compression")),
        }
    }
    pub fn write_chunk_nbt(&mut self, x: i32, z: i32, name: &str, t: &NbtTag) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "read-only region",
            ));
        }
        let b = nbt::write_zlib_bytes(name, t)?;
        let n = (b.len() + 5) / SECTOR + 1;
        if n >= 256 {
            return Err(invalid("chunk exceeds sector count limit"));
        }
        // Keep the old allocation readable until the new record has reached disk.
        let mut run = 0;
        let mut start = self.used.len();
        for (i, &used) in self.used.iter().enumerate() {
            if used {
                run = 0
            } else {
                run += 1;
                if run == n {
                    start = i + 1 - n;
                    break;
                }
            }
        }
        if start > 0xffffff {
            return Err(invalid("sector offset exceeds 24 bits"));
        }
        let mut record = vec![0; n * SECTOR];
        record[..4].copy_from_slice(&((b.len() + 1) as u32).to_be_bytes());
        record[4] = 2;
        record[5..5 + b.len()].copy_from_slice(&b);
        self.file.seek(SeekFrom::Start(start as u64 * 4096))?;
        self.file.write_all(&record)?;
        let idx = slot(x, z);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as u32;
        self.file.seek(SeekFrom::Start((SECTOR + 4 * idx) as u64))?;
        self.file.write_all(&now.to_be_bytes())?;
        self.file.sync_data()?;
        let word = (start as u32) << 8 | n as u32;
        self.file.seek(SeekFrom::Start((4 * idx) as u64))?;
        self.file.write_all(&word.to_be_bytes())?;
        let old = std::mem::replace(&mut self.locations[idx], word);
        let old_start = (old >> 8) as usize;
        self.used[old_start..old_start + (old as usize & 255)].fill(false);
        if self.used.len() < start + n {
            self.used.resize(start + n, false)
        }
        self.used[start..start + n].fill(true);
        self.file.sync_data()
    }
}
