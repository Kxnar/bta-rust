//! McRegion location table and sector allocation.
use crate::nbt::{self, NbtTag, invalid};
use flate2::read::GzDecoder;
use std::{
    borrow::Borrow,
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
const SECTOR: usize = 4096;
fn slot(x: i32, z: i32) -> usize {
    ((x & 31) + 32 * (z & 31)) as usize
}
pub struct RegionFile {
    file: File,
    locations: [u32; 1024],
    timestamps: [u32; 1024],
    used: Vec<bool>,
    writable: bool,
    header_write_failed: bool,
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
        if len < (2 * SECTOR) as u64 {
            return Err(invalid("truncated region header"));
        }
        let mut header = [0; 2 * SECTOR];
        file.read_exact(&mut header)?;
        let mut locations = std::array::from_fn(|i| {
            u32::from_be_bytes(header[4 * i..4 * i + 4].try_into().unwrap())
        });
        let timestamps = std::array::from_fn(|i| {
            u32::from_be_bytes(
                header[SECTOR + 4 * i..SECTOR + 4 * i + 4]
                    .try_into()
                    .unwrap(),
            )
        });
        let mut used = vec![
            false;
            usize::try_from(len / SECTOR as u64)
                .map_err(|_| invalid("region too large"))?
        ];
        used[..2].fill(true);
        let mut valid = [false; 1024];
        let mut overlaps = false;
        for (idx, &word) in locations.iter().enumerate() {
            let sectors = sector_range(word);
            if sectors.start >= 2
                && !sectors.is_empty()
                && let Some(range) = used.get_mut(sectors)
            {
                valid[idx] = reserve(range);
                overlaps |= !valid[idx];
            }
        }
        if overlaps {
            used[2..].fill(false);
            valid = resolve_overlaps(&mut file, &locations, &mut used);
        }
        let mut repaired = false;
        for (idx, word) in locations.iter_mut().enumerate() {
            if *word == 0 || valid[idx] {
                continue;
            }
            eprintln!(
                "warning: ignoring region slot ({}, {}): invalid or overlapping sectors {:?}",
                idx % 32,
                idx / 32,
                sector_range(*word)
            );
            *word = 0;
            if writable {
                // Clear invalid locations before their sectors can be reused or the file grows.
                file.seek(SeekFrom::Start((4 * idx) as u64))?;
                file.write_all(&0u32.to_be_bytes())?;
                repaired = true;
            }
        }
        if repaired {
            file.sync_data()?;
        }
        Ok(Self {
            file,
            locations,
            timestamps,
            used,
            writable,
            header_write_failed: false,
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
        read_record(&mut self.file, word).map(|(tag, _)| tag)
    }
    pub fn write_chunk_nbt(&mut self, x: i32, z: i32, name: &str, t: &NbtTag) -> io::Result<()> {
        self.write_chunks_batch([(x, z, name, t)])
    }

    /// Write new records before publishing their locations. When a slot occurs
    /// more than once, its final record wins.
    pub fn write_chunks_batch<'a, T: Borrow<NbtTag>>(
        &mut self,
        chunks: impl IntoIterator<Item = (i32, i32, &'a str, T)>,
    ) -> io::Result<()> {
        let mut compressed = Vec::new();
        for (x, z, name, tag) in chunks {
            compressed.push((x, z, nbt::write_zlib_bytes(name, tag.borrow())?));
        }
        self.write_compressed_chunks_batch(compressed)
    }

    /// Write pre-compressed zlib chunk records (compression type 2) before
    /// publishing their locations. When a slot occurs more than once, its final
    /// record wins.
    pub fn write_compressed_chunks_batch(
        &mut self,
        chunks: impl IntoIterator<Item = (i32, i32, Vec<u8>)>,
    ) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "read-only region",
            ));
        }
        if self.header_write_failed {
            return Err(io::Error::other("reopen region after failed header write"));
        }
        // Deduplicate slots before allocating so overwritten entries in the same
        // batch never waste sectors or I/O.
        let mut by_slot = BTreeMap::new();
        for (x, z, payload) in chunks {
            let n = (payload.len() + 5).div_ceil(SECTOR);
            if n >= 256 {
                return Err(invalid("chunk exceeds sector count limit"));
            }
            by_slot.insert(slot(x, z), (payload, n));
        }
        if by_slot.is_empty() {
            return Ok(());
        }

        let mut used = self.used.clone();
        let mut updates = BTreeMap::new();
        let mut writes = Vec::with_capacity(by_slot.len());
        for (idx, (payload, n)) in by_slot {
            // Reserve all old sectors until the replacement locations reach disk.
            let start = allocate(&mut used, n)?;
            updates.insert(idx, (start as u32) << 8 | n as u32);
            writes.push((start, n, payload));
        }

        // Coalesce contiguous sector runs into single sequential writes.
        writes.sort_unstable_by_key(|&(start, _, _)| start);
        let mut run_buf = Vec::new();
        let mut i = 0;
        while i < writes.len() {
            let run_start = writes[i].0;
            let mut run_end = run_start + writes[i].1;
            let mut j = i + 1;
            while j < writes.len() && writes[j].0 == run_end {
                run_end += writes[j].1;
                j += 1;
            }
            run_buf.clear();
            run_buf.resize((run_end - run_start) * SECTOR, 0);
            for (start, _, payload) in &writes[i..j] {
                let off = (*start - run_start) * SECTOR;
                run_buf[off..off + 4].copy_from_slice(&((payload.len() + 1) as u32).to_be_bytes());
                run_buf[off + 4] = 2;
                run_buf[off + 5..off + 5 + payload.len()].copy_from_slice(payload);
            }
            self.file
                .seek(SeekFrom::Start(run_start as u64 * SECTOR as u64))?;
            self.file.write_all(&run_buf)?;
            i = j;
        }

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as u32;
        let mut next_timestamps = self.timestamps;
        for &idx in updates.keys() {
            next_timestamps[idx] = now;
        }
        let mut sector_buf = [0u8; SECTOR];
        for (idx, &ts) in next_timestamps.iter().enumerate() {
            sector_buf[4 * idx..4 * idx + 4].copy_from_slice(&ts.to_be_bytes());
        }
        self.file.seek(SeekFrom::Start(SECTOR as u64))?;
        self.file.write_all(&sector_buf)?;
        self.file.sync_data()?;
        self.timestamps = next_timestamps;

        // If a location write or sync fails, the header may be partially updated.
        // Keep the old allocations reserved and require reopening before another write.
        self.header_write_failed = true;
        let mut next_locations = self.locations;
        for (&idx, &word) in &updates {
            next_locations[idx] = word;
        }
        for (idx, &word) in next_locations.iter().enumerate() {
            sector_buf[4 * idx..4 * idx + 4].copy_from_slice(&word.to_be_bytes());
        }
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&sector_buf)?;
        self.file.sync_data()?;
        for (idx, word) in updates {
            free(&mut used, std::mem::replace(&mut self.locations[idx], word));
        }
        self.used = used;
        self.header_write_failed = false;
        Ok(())
    }
}

fn sector_range(word: u32) -> std::ops::Range<usize> {
    let start = (word >> 8) as usize;
    start..start + (word as usize & 255)
}

fn reserve(range: &mut [bool]) -> bool {
    if range.iter().any(|&used| used) {
        return false;
    }
    range.fill(true);
    true
}

fn resolve_overlaps(file: &mut File, locations: &[u32; 1024], used: &mut [bool]) -> [bool; 1024] {
    let mut candidates: Vec<_> = locations
        .iter()
        .enumerate()
        .filter_map(|(idx, &word)| {
            let sectors = sector_range(word);
            (sectors.start >= 2 && !sectors.is_empty() && sectors.end <= used.len())
                .then_some((idx, sectors))
        })
        .collect();
    candidates.sort_unstable_by_key(|(_, sectors)| sectors.start);
    let mut first = 0;
    let mut valid = [false; 1024];
    while first < candidates.len() {
        let mut end = candidates[first].1.end;
        let mut next = first + 1;
        while next < candidates.len() && candidates[next].1.start < end {
            end = end.max(candidates[next].1.end);
            next += 1;
        }
        let group = &mut candidates[first..next];
        if group.len() > 1 {
            // Decode only overlapping records. A record whose coordinates
            // match its slot takes priority over a corrupt alias to it.
            group.sort_by_cached_key(|(idx, _)| {
                std::cmp::Reverse(record_confidence(file, locations[*idx], *idx))
            });
        }
        for (idx, sectors) in group {
            valid[*idx] = reserve(&mut used[sectors.clone()]);
        }
        first = next;
    }
    valid
}

fn record_confidence(file: &mut File, word: u32, idx: usize) -> (u8, bool) {
    let Ok(((_, tag), count)) = read_record(file, word) else {
        return (0, false);
    };
    let level = tag.get("Level").unwrap_or(&tag);
    let coordinates = match (level.get_int("xPos"), level.get_int("zPos")) {
        (Some(x), Some(z)) if slot(x, z) == idx => 2,
        (Some(_), Some(_)) => 0,
        _ => 1,
    };
    (coordinates, count == sector_range(word).len())
}

fn read_record(file: &mut File, word: u32) -> io::Result<((String, NbtTag), usize)> {
    file.seek(SeekFrom::Start(u64::from(word >> 8) * SECTOR as u64))?;
    let mut h = [0; 5];
    file.read_exact(&mut h)?;
    let len = u32::from_be_bytes(h[..4].try_into().unwrap()) as usize;
    if len == 0 || len > (word as usize & 255) * SECTOR - 4 {
        return Err(invalid("invalid chunk record length"));
    }
    let mut b = vec![0; len - 1];
    file.read_exact(&mut b)?;
    let tag = match h[4] {
        1 => nbt::read_compressed(GzDecoder::new(&b[..])),
        2 => nbt::read_zlib_bytes(&b),
        3 => nbt::read_named_root(&b[..]),
        _ => Err(invalid("unknown region compression")),
    }?;
    Ok((tag, (len + 4).div_ceil(SECTOR)))
}

fn allocate(used: &mut Vec<bool>, count: usize) -> io::Result<usize> {
    let mut run = 0;
    let mut start = used.len();
    for (i, &occupied) in used.iter().enumerate() {
        if occupied {
            run = 0;
        } else {
            run += 1;
            if run == count {
                start = i + 1 - count;
                break;
            }
        }
    }
    if start > 0xffffff {
        return Err(invalid("sector offset exceeds 24 bits"));
    }
    if start + count > used.len() {
        used.resize(start + count, false);
    }
    used[start..start + count].fill(true);
    Ok(start)
}

fn free(used: &mut [bool], word: u32) {
    used[sector_range(word)].fill(false);
}
