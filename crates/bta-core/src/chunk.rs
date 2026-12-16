use crate::nbt::{self, Compound, NbtTag as Tag, invalid};
use std::{cell::RefCell, collections::BTreeMap, io};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkSection {
    pub(crate) y_pos: u8,
    pub blocks: [u16; 4096],
    pub data: [u8; 4096],
    pub sky_light: [u8; 2048],
    pub block_light: [u8; 2048],
    pub biome_map: [i8; 512],
}
#[inline]
fn index(x: usize, y: usize, z: usize) -> usize {
    debug_assert!(x < 16 && y < 16 && z < 16);
    x + 16 * z + 256 * y
}
#[inline]
fn nibble(a: &[u8], i: usize) -> u8 {
    (a[i >> 1] >> (4 * (i & 1))) & 15
}
#[inline]
fn set_nibble(a: &mut [u8], i: usize, v: u8) {
    let shift = 4 * (i & 1);
    a[i >> 1] = (a[i >> 1] & !(15 << shift)) | ((v & 15) << shift)
}
impl ChunkSection {
    pub fn new(y_pos: u8) -> Self {
        assert!(y_pos < 16);
        Self {
            y_pos,
            blocks: [0; 4096],
            data: [0; 4096],
            sky_light: [0; 2048],
            block_light: [0; 2048],
            biome_map: [-1; 512],
        }
    }
    #[inline]
    pub fn get_block(&self, x: usize, y: usize, z: usize) -> u16 {
        self.blocks[index(x, y, z)]
    }
    #[inline]
    pub fn set_block(&mut self, x: usize, y: usize, z: usize, v: u16) {
        self.blocks[index(x, y, z)] = v
    }
    #[inline]
    pub fn get_meta(&self, x: usize, y: usize, z: usize) -> u8 {
        self.data[index(x, y, z)]
    }
    #[inline]
    pub fn set_meta(&mut self, x: usize, y: usize, z: usize, v: u8) {
        self.data[index(x, y, z)] = v
    }
    #[inline]
    pub fn get_sky_light(&self, x: usize, y: usize, z: usize) -> u8 {
        nibble(&self.sky_light, index(x, y, z))
    }
    #[inline]
    pub fn set_sky_light(&mut self, x: usize, y: usize, z: usize, v: u8) {
        set_nibble(&mut self.sky_light, index(x, y, z), v)
    }
    #[inline]
    pub(crate) fn get_block_light(&self, x: usize, y: usize, z: usize) -> u8 {
        nibble(&self.block_light, index(x, y, z))
    }
    #[inline]
    pub fn set_block_light(&mut self, x: usize, y: usize, z: usize, v: u8) {
        set_nibble(&mut self.block_light, index(x, y, z), v)
    }
    #[inline]
    pub fn get_packed_light(&self, x: usize, y: usize, z: usize) -> u8 {
        (self.get_sky_light(x, y, z) << 4) | self.get_block_light(x, y, z)
    }
    #[inline]
    pub fn get_biome(&self, x: usize, y: usize, z: usize) -> i8 {
        self.biome_map[index(x, y >> 3, z)]
    }
    #[inline]
    pub fn set_biome(&mut self, x: usize, y: usize, z: usize, v: i8) {
        self.biome_map[index(x, y >> 3, z)] = v
    }
    pub fn is_empty(&self) -> bool {
        self.blocks.iter().all(|&v| v == 0)
    }
    /// `ChunkLoaderLegacy.loadChunkSectionFromCompound`. Metadata and biome
    /// arrays of the wrong length are replaced by empty ones (SAVE-34). Java
    /// indexes the block and light arrays, so a longer one keeps its prefix
    /// and a shorter one fails the chunk.
    fn decode(y: u8, t: &Tag) -> io::Result<Self> {
        let mut s = Self::new(y);
        if let Some(b) = t.get_short_array("Blocks") {
            // MissingBlockFixer masks every saved ID to 14 bits (SAVE-32).
            s.blocks = prefix::<_, 4096>(b)?.map(|v| v as u16 & 0x3fff)
        }
        if let Some(b) = t.get_byte_array("Data").and_then(|b| b.try_into().ok()) {
            s.data = b;
        }
        if let Some(b) = t.get_byte_array("SkyLight") {
            s.sky_light = prefix(b)?;
        }
        if let Some(b) = t.get_byte_array("BlockLight") {
            s.block_light = prefix(b)?;
        }
        if let Some(Ok(b)) = t.get_byte_array("BiomeMap").map(<[u8; 512]>::try_from) {
            s.biome_map = b.map(|v| v as i8)
        }
        Ok(s)
    }
    fn encode(&self) -> Tag {
        let mut c = Compound::from([
            ("yPos".into(), Tag::Int(self.y_pos.into())),
            (
                "BiomeMap".into(),
                Tag::ByteArray(self.biome_map.map(|v| v as u8).to_vec()),
            ),
        ]);
        if !self.is_empty() {
            c.insert(
                "Blocks".into(),
                Tag::ShortArray(self.blocks.iter().map(|&v| v as i16).collect()),
            );
        }
        for (key, a) in [
            ("Data", &self.data[..]),
            ("SkyLight", &self.sky_light[..]),
            ("BlockLight", &self.block_light[..]),
        ] {
            if a.iter().any(|&v| v != 0) {
                c.insert(key.into(), Tag::ByteArray(a.to_vec()));
            }
        }
        Tag::Compound(c)
    }
    fn write_nbt(&self, out: &mut Vec<u8>) {
        write_ascii_header(out, 3, "yPos");
        out.extend_from_slice(&i32::from(self.y_pos).to_be_bytes());
        write_ascii_header(out, 7, "BiomeMap");
        out.extend_from_slice(&(512i32).to_be_bytes());
        out.extend_from_slice(bytemuck::cast_slice(&self.biome_map));
        if !self.is_empty() {
            write_ascii_header(out, 11, "Blocks");
            out.extend_from_slice(&(4096i32).to_be_bytes());
            extend_le_u16s(out, &self.blocks);
        }
        for (key, a) in [
            ("Data", &self.data[..]),
            ("SkyLight", &self.sky_light[..]),
            ("BlockLight", &self.block_light[..]),
        ] {
            if a.iter().any(|&v| v != 0) {
                write_ascii_header(out, 7, key);
                out.extend_from_slice(&(a.len() as i32).to_be_bytes());
                out.extend_from_slice(a);
            }
        }
        out.push(0);
    }
}
#[inline]
fn extend_le_u16s(out: &mut Vec<u8>, values: &[u16]) {
    #[cfg(target_endian = "little")]
    out.extend_from_slice(bytemuck::cast_slice(values));
    #[cfg(not(target_endian = "little"))]
    {
        out.reserve(values.len() * 2);
        for &v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
}
#[inline]
fn extend_le_i16s(out: &mut Vec<u8>, values: &[i16]) {
    #[cfg(target_endian = "little")]
    out.extend_from_slice(bytemuck::cast_slice(values));
    #[cfg(not(target_endian = "little"))]
    {
        out.reserve(values.len() * 2);
        for &v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
}
#[inline]
fn extend_le_f64s(out: &mut Vec<u8>, values: &[f64]) {
    #[cfg(target_endian = "little")]
    out.extend_from_slice(bytemuck::cast_slice(values));
    #[cfg(not(target_endian = "little"))]
    {
        out.reserve(values.len() * 8);
        for &v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
}
#[inline]
fn write_ascii_header(out: &mut Vec<u8>, tag_id: u8, name: &str) {
    debug_assert!(name.bytes().all(|b| (1..=127).contains(&b)));
    out.push(tag_id);
    out.extend_from_slice(&(name.len() as u16).to_be_bytes());
    out.extend_from_slice(name.as_bytes());
}
fn write_compound_list<'a>(
    out: &mut Vec<u8>,
    name: &str,
    items: impl ExactSizeIterator<Item = &'a Tag>,
) -> io::Result<()> {
    let count = items.len();
    write_ascii_header(out, 9, name);
    out.push(if count == 0 { 1 } else { 10 });
    nbt::write_length(out, count)?;
    for tag in items {
        if tag.id() != 10 {
            return Err(invalid("invalid NBT list type"));
        }
        nbt::write_payload(out, tag, 3)?;
    }
    Ok(())
}
thread_local! {
    static CHUNK_NBT_SCRATCH: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(96 * 1024));
}
fn prefix<T: Copy, const N: usize>(s: &[T]) -> io::Result<[T; N]> {
    s.first_chunk()
        .copied()
        .ok_or_else(|| invalid("truncated chunk array"))
}
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkData {
    pub x_pos: i32,
    pub z_pos: i32,
    pub version: i32,
    pub average_block_height: i32,
    pub ticks_on_unload: i64,
    pub terrain_populated: bool,
    pub height_map: [i16; 256],
    pub temperature_map: [f64; 256],
    pub humidity_map: [f64; 256],
    pub sections: [Option<Box<ChunkSection>>; 16],
    pub biome_registry: BTreeMap<String, i32>,
    pub entities: Vec<Tag>,
    pub tile_entities: Vec<Tag>,
    pub raw_extra_level_tags: Compound,
}
impl Default for ChunkData {
    fn default() -> Self {
        Self {
            x_pos: 0,
            z_pos: 0,
            version: 3,
            average_block_height: 0,
            ticks_on_unload: -1,
            terrain_populated: false,
            height_map: [0; 256],
            temperature_map: [0.; 256],
            humidity_map: [0.; 256],
            sections: Default::default(),
            biome_registry: Default::default(),
            entities: vec![],
            tile_entities: vec![],
            raw_extra_level_tags: Default::default(),
        }
    }
}
fn list(items: Vec<Tag>) -> Tag {
    Tag::List {
        elem_tag: if items.is_empty() { 1 } else { 10 },
        items,
    }
}
impl ChunkData {
    #[inline]
    pub fn height_at(&self, x: usize, z: usize) -> i16 {
        self.height_map[x + 16 * z]
    }

    pub fn biome_key(&self, id: i32) -> Option<&str> {
        self.biome_registry
            .iter()
            .find_map(|(k, &v)| (id == v).then_some(k.as_str()))
    }
    pub fn get_block(&self, x: usize, y: usize, z: usize) -> u16 {
        self.sections
            .get(y >> 4)
            .and_then(Option::as_ref)
            .map_or(0, |s| s.get_block(x, y & 15, z))
    }
    pub fn from_nbt(root: &Tag) -> io::Result<Self> {
        let t = root
            .get("Level")
            .filter(|v| v.as_compound().is_some())
            .ok_or_else(|| invalid("missing Level compound"))?;
        // ChunkLoaderLegacy.getChunkReaderByVersion: every version other than
        // 1, 2 and 3 uses the pre-versioned dense reader (SAVE-34).
        let version = t.get_int("Version").unwrap_or(-1);
        let legacy = !matches!(version, 1..=3);
        let mut chunk = Self {
            x_pos: t.get_int("xPos").unwrap_or(0),
            z_pos: t.get_int("zPos").unwrap_or(0),
            version,
            average_block_height: if legacy {
                -1
            } else {
                t.get_int("AverageBlockHeight").unwrap_or(0)
            },
            // Unset climate cells hold Java's negative infinity marker until
            // the world asks its biome provider for them (SAVE-09).
            temperature_map: [f64::NEG_INFINITY; 256],
            humidity_map: [f64::NEG_INFINITY; 256],
            ticks_on_unload: if version == 3 {
                t.get_long("TicksOnUnload").unwrap_or_default()
            } else {
                -1
            },
            terrain_populated: t.get_byte("TerrainPopulated").unwrap_or(0) != 0,
            entities: t.get_list("Entities").unwrap_or_default().to_vec(),
            tile_entities: t.get_list("TileEntities").unwrap_or_default().to_vec(),
            ..Default::default()
        };
        if let Some(a) = t.get_short_array("HeightMap") {
            chunk.height_map = prefix(a)?
        }
        if !legacy {
            for (key, map) in [
                ("TemperatureMap", &mut chunk.temperature_map),
                ("HumidityMap", &mut chunk.humidity_map),
            ] {
                if let Some(a) = t.get_double_array(key).filter(|a| !a.is_empty()) {
                    *map = prefix(a)?
                }
            }
            if let Some(reg) = t.get("Registries").and_then(|r| r.get_compound("Biomes")) {
                for (k, v) in reg {
                    let Tag::Int(id) = v else {
                        return Err(invalid("invalid biome ID"));
                    };
                    chunk.biome_registry.insert(k.clone(), *id);
                }
            }
        }
        match version {
            2 | 3 => {
                // ChunkReaderVersion3.findSection takes the first tag with a
                // matching yPos (SAVE-33), so a section outside Y 0..16 is
                // never read and a missing yPos reads as zero (SAVE-34).
                for section in t.get_list("Sections").unwrap_or_default() {
                    if section.as_compound().is_none() {
                        continue;
                    }
                    let y = section.get_int("yPos").unwrap_or(0);
                    if let Some(slot @ None) = usize::try_from(y)
                        .ok()
                        .and_then(|y| chunk.sections.get_mut(y))
                    {
                        *slot = Some(Box::new(ChunkSection::decode(y as u8, section)?));
                    }
                }
            }
            _ => {
                // Java's native ID 0, left in sections without a biome map.
                const DRIFT: &str = "minecraft:drift.drift";
                let unset = if legacy {
                    -1
                } else {
                    let used = &mut chunk.biome_registry;
                    let free = (0..=i8::MAX)
                        .find(|&id| !used.values().any(|&v| v == i32::from(id)))
                        .unwrap_or(-1);
                    let id = *used.entry(DRIFT.into()).or_insert(free.into());
                    i8::try_from(id).unwrap_or(-1)
                };
                chunk.decode_dense(t, legacy, unset);
            }
        }
        for (k, v) in t.as_compound().unwrap() {
            // SCHED-01: ChunkReaderVersion3.getTickList returns an empty map
            // and ChunkWriter.putTickList always writes an empty list.
            if k == "TicksList" {
                continue;
            }
            if !matches!(
                k.as_str(),
                "Version"
                    | "xPos"
                    | "zPos"
                    | "AverageBlockHeight"
                    | "TicksOnUnload"
                    | "TerrainPopulated"
                    | "Entities"
                    | "TileEntities"
                    | "HeightMap"
                    | "TemperatureMap"
                    | "HumidityMap"
                    | "Registries"
                    | "Sections"
                    | "Blocks"
                    | "Data"
                    | "SkyLight"
                    | "BlockLight"
                    | "BiomeMap"
            ) {
                chunk.raw_extra_level_tags.insert(k.clone(), v.clone());
            }
        }
        Ok(chunk)
    }
    /// `ChunkReaderLegacy` and `ChunkReaderVersion1`. Each array is tested per
    /// section, so a truncated one keeps its complete lower sections (SAVE-34).
    /// The palette must be a short array; an unconverted byte array reads as
    /// absent (SAVE-35). World conversion handles those saves.
    fn decode_dense(&mut self, t: &Tag, legacy: bool, unset: i8) {
        let blocks = t.get_short_array("Blocks");
        let data = t.get_byte_array("Data");
        let sky = t.get_byte_array("SkyLight");
        let light = t.get_byte_array("BlockLight");
        let biome = t.get_byte_array("BiomeMap").filter(|_| !legacy);
        for (sy, section) in self.sections.iter_mut().enumerate() {
            let last = 15 * 4096 + 15 * 256 + sy * 16 + 15;
            let blocks = blocks.filter(|a| last < a.len());
            let data = data.filter(|a| last < a.len());
            let sky = sky.filter(|a| last < a.len() * 2);
            let light = light.filter(|a| last < a.len() * 2);
            let biome = biome.filter(|a| (sy * 2 + 1) * 256 + 255 < a.len());
            let mut s = ChunkSection::new(sy as u8);
            s.biome_map.fill(unset);
            for ly in 0..16 {
                let y = ly + 16 * sy;
                for z in 0..16 {
                    for x in 0..16 {
                        let i = y + 256 * z + 4096 * x;
                        let j = index(x, ly, z);
                        if let Some(a) = blocks {
                            s.blocks[j] = a[i] as u16 & 0x3fff
                        }
                        if let Some(a) = data {
                            s.data[j] = a[i]
                        }
                        if let Some(a) = sky {
                            set_nibble(&mut s.sky_light, j, nibble(a, i))
                        }
                        if let Some(a) = light {
                            set_nibble(&mut s.block_light, j, nibble(a, i))
                        }
                        if ly % 8 == 0
                            && let Some(a) = biome
                        {
                            s.set_biome(x, ly, z, a[z + 16 * x + 256 * (y >> 3)] as i8)
                        }
                    }
                }
            }
            *section = Some(Box::new(s));
        }
    }
    pub fn to_nbt(&self) -> Tag {
        let mut c = self.raw_extra_level_tags.clone();
        c.insert("TicksList".into(), list(vec![]));
        let biomes = self
            .biome_registry
            .iter()
            .map(|(k, &v)| (k.clone(), Tag::Int(v)))
            .collect();
        for (k, v) in [
            ("Version", Tag::Int(3)),
            ("xPos", Tag::Int(self.x_pos)),
            ("zPos", Tag::Int(self.z_pos)),
            ("AverageBlockHeight", Tag::Int(self.average_block_height)),
            ("TicksOnUnload", Tag::Long(self.ticks_on_unload)),
            ("TerrainPopulated", Tag::Byte(self.terrain_populated.into())),
            ("HeightMap", Tag::ShortArray(self.height_map.to_vec())),
            (
                "TemperatureMap",
                Tag::DoubleArray(self.temperature_map.to_vec()),
            ),
            ("HumidityMap", Tag::DoubleArray(self.humidity_map.to_vec())),
            ("Entities", list(self.entities.clone())),
            ("TileEntities", list(self.tile_entities.clone())),
            (
                "Sections",
                list(self.sections.iter().flatten().map(|s| s.encode()).collect()),
            ),
            (
                "Registries",
                Tag::compound([("Biomes", Tag::Compound(biomes))]),
            ),
        ] {
            c.insert(k.into(), v);
        }
        Tag::compound([("Level", Tag::Compound(c))])
    }
    /// Serialize directly to the same binary NBT root as [`Self::to_nbt`] without
    /// constructing intermediate `NbtTag` maps or cloning section arrays.
    pub fn write_nbt_bytes(&self, out: &mut Vec<u8>) -> io::Result<()> {
        let sections = self.sections.each_ref().map(|s| s.as_deref());
        self.write_nbt_parts(&self.height_map, &sections, &[], &self.tile_entities, out)
    }
    /// Serialize directly from borrowed height, section, entity and tile-entity slices.
    pub fn write_nbt_parts(
        &self,
        height_map: &[i16; 256],
        sections: &[Option<&ChunkSection>; 16],
        extra_entities: &[Tag],
        tile_entities: &[Tag],
        out: &mut Vec<u8>,
    ) -> io::Result<()> {
        ChunkSaveParts {
            x_pos: self.x_pos,
            z_pos: self.z_pos,
            average_block_height: self.average_block_height,
            ticks_on_unload: self.ticks_on_unload,
            terrain_populated: self.terrain_populated,
            height_map,
            temperature_map: &self.temperature_map,
            humidity_map: &self.humidity_map,
            biome_registry: &self.biome_registry,
            sections,
            entities: &self.entities,
            extra_entities,
            tile_entities,
            raw_extra_level_tags: &self.raw_extra_level_tags,
        }
        .write_nbt_bytes(out)
    }
    /// Directly serialize and zlib-compress this chunk for McRegion storage.
    pub fn to_zlib_bytes(&self) -> io::Result<Vec<u8>> {
        let sections = self.sections.each_ref().map(|s| s.as_deref());
        self.to_zlib_parts(&self.height_map, &sections, &[], &self.tile_entities)
    }
    /// Directly serialize and zlib-compress from borrowed chunk parts using a
    /// thread-local scratch buffer.
    pub fn to_zlib_parts(
        &self,
        height_map: &[i16; 256],
        sections: &[Option<&ChunkSection>; 16],
        extra_entities: &[Tag],
        tile_entities: &[Tag],
    ) -> io::Result<Vec<u8>> {
        ChunkSaveParts {
            x_pos: self.x_pos,
            z_pos: self.z_pos,
            average_block_height: self.average_block_height,
            ticks_on_unload: self.ticks_on_unload,
            terrain_populated: self.terrain_populated,
            height_map,
            temperature_map: &self.temperature_map,
            humidity_map: &self.humidity_map,
            biome_registry: &self.biome_registry,
            sections,
            entities: &self.entities,
            extra_entities,
            tile_entities,
            raw_extra_level_tags: &self.raw_extra_level_tags,
        }
        .to_zlib_bytes()
    }
}

/// Borrowed fields for zero-copy chunk NBT serialization and zlib compression.
pub struct ChunkSaveParts<'a> {
    pub x_pos: i32,
    pub z_pos: i32,
    pub average_block_height: i32,
    pub ticks_on_unload: i64,
    pub terrain_populated: bool,
    pub height_map: &'a [i16; 256],
    pub temperature_map: &'a [f64; 256],
    pub humidity_map: &'a [f64; 256],
    pub biome_registry: &'a BTreeMap<String, i32>,
    pub sections: &'a [Option<&'a ChunkSection>; 16],
    pub entities: &'a [Tag],
    pub extra_entities: &'a [Tag],
    pub tile_entities: &'a [Tag],
    pub raw_extra_level_tags: &'a Compound,
}

impl ChunkSaveParts<'_> {
    pub fn write_nbt_bytes(&self, out: &mut Vec<u8>) -> io::Result<()> {
        // Root Compound "" -> "Level" Compound
        out.extend_from_slice(&[10, 0, 0]);
        write_ascii_header(out, 10, "Level");
        for (k, v) in self.raw_extra_level_tags {
            if matches!(
                k.as_str(),
                "TicksList"
                    | "Version"
                    | "xPos"
                    | "zPos"
                    | "AverageBlockHeight"
                    | "TicksOnUnload"
                    | "TerrainPopulated"
                    | "HeightMap"
                    | "TemperatureMap"
                    | "HumidityMap"
                    | "Entities"
                    | "TileEntities"
                    | "Sections"
                    | "Registries"
            ) {
                continue;
            }
            if v.id() == 0 {
                return Err(invalid("named End tag"));
            }
            out.push(v.id());
            nbt::write_string(out, k)?;
            nbt::write_payload(out, v, 2)?;
        }
        write_ascii_header(out, 9, "TicksList");
        out.extend_from_slice(&[1, 0, 0, 0, 0]);
        write_ascii_header(out, 3, "Version");
        out.extend_from_slice(&3i32.to_be_bytes());
        write_ascii_header(out, 3, "xPos");
        out.extend_from_slice(&self.x_pos.to_be_bytes());
        write_ascii_header(out, 3, "zPos");
        out.extend_from_slice(&self.z_pos.to_be_bytes());
        write_ascii_header(out, 3, "AverageBlockHeight");
        out.extend_from_slice(&self.average_block_height.to_be_bytes());
        write_ascii_header(out, 4, "TicksOnUnload");
        out.extend_from_slice(&self.ticks_on_unload.to_be_bytes());
        write_ascii_header(out, 1, "TerrainPopulated");
        out.push(u8::from(self.terrain_populated));
        write_ascii_header(out, 11, "HeightMap");
        out.extend_from_slice(&256i32.to_be_bytes());
        extend_le_i16s(out, self.height_map);
        write_ascii_header(out, 12, "TemperatureMap");
        out.extend_from_slice(&256i32.to_be_bytes());
        extend_le_f64s(out, self.temperature_map);
        write_ascii_header(out, 12, "HumidityMap");
        out.extend_from_slice(&256i32.to_be_bytes());
        extend_le_f64s(out, self.humidity_map);
        let total_entities = self.entities.len() + self.extra_entities.len();
        write_ascii_header(out, 9, "Entities");
        out.push(if total_entities == 0 { 1 } else { 10 });
        nbt::write_length(out, total_entities)?;
        for tag in self.entities.iter().chain(self.extra_entities) {
            if tag.id() != 10 {
                return Err(invalid("invalid NBT list type"));
            }
            nbt::write_payload(out, tag, 3)?;
        }
        write_compound_list(out, "TileEntities", self.tile_entities.iter())?;
        let section_count = self.sections.iter().flatten().count();
        write_ascii_header(out, 9, "Sections");
        out.push(if section_count == 0 { 1 } else { 10 });
        out.extend_from_slice(&(section_count as i32).to_be_bytes());
        for sec in self.sections.iter().flatten() {
            sec.write_nbt(out);
        }
        write_ascii_header(out, 10, "Registries");
        write_ascii_header(out, 10, "Biomes");
        for (k, &v) in self.biome_registry {
            out.push(3);
            nbt::write_string(out, k)?;
            out.extend_from_slice(&v.to_be_bytes());
        }
        out.extend_from_slice(&[0, 0, 0, 0]);
        Ok(())
    }

    pub fn to_zlib_bytes(&self) -> io::Result<Vec<u8>> {
        CHUNK_NBT_SCRATCH.with(|cell| {
            let mut raw = cell.borrow_mut();
            raw.clear();
            self.write_nbt_bytes(&mut raw)?;
            nbt::compress_zlib_fast(&raw)
        })
    }
}
