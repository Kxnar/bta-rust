use crate::nbt::{Compound, NbtTag as Tag, invalid};
use std::{collections::BTreeMap, io};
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
    fn decode(t: &Tag) -> io::Result<Self> {
        let y = t
            .get_int("yPos")
            .filter(|v| (0..16).contains(v))
            .ok_or_else(|| invalid("invalid section yPos"))?;
        let mut s = Self::new(y as u8);
        if let Some(b) = t.get_short_array("Blocks") {
            // MissingBlockFixer masks every saved ID to 14 bits (SAVE-32).
            s.blocks = fixed::<_, 4096>(b)?.map(|v| v as u16 & 0x3fff)
        }
        for (key, dst) in [
            ("Data", &mut s.data[..]),
            ("SkyLight", &mut s.sky_light[..]),
            ("BlockLight", &mut s.block_light[..]),
        ] {
            if let Some(b) = t.get_byte_array(key) {
                if b.len() != dst.len() {
                    return Err(invalid("invalid section array length"));
                }
                dst.copy_from_slice(b)
            }
        }
        if let Some(b) = t.get_byte_array("BiomeMap") {
            s.biome_map = fixed::<_, 512>(b)?.map(|v| v as i8)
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
}
fn fixed<T: Copy, const N: usize>(s: &[T]) -> io::Result<[T; N]> {
    s.try_into()
        .map_err(|_| invalid("unexpected chunk array length"))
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
        let version = t.get_int("Version").unwrap_or(-1);
        let mut chunk = Self {
            x_pos: t.get_int("xPos").unwrap_or(0),
            z_pos: t.get_int("zPos").unwrap_or(0),
            version,
            average_block_height: t.get_int("AverageBlockHeight").unwrap_or(if version < 1 {
                -1
            } else {
                0
            }),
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
            chunk.height_map = fixed(a)?
        } else if let Some(a) = t.get_byte_array("HeightMap") {
            chunk.height_map = fixed::<_, 256>(a)?.map(i16::from)
        }
        if let Some(a) = t.get_double_array("TemperatureMap") {
            chunk.temperature_map = fixed(a)?
        }
        if let Some(a) = t.get_double_array("HumidityMap") {
            chunk.humidity_map = fixed(a)?
        }
        if let Some(reg) = t.get("Registries").and_then(|r| r.get_compound("Biomes")) {
            for (k, v) in reg {
                let Tag::Int(id) = v else {
                    return Err(invalid("invalid biome ID"));
                };
                chunk.biome_registry.insert(k.clone(), *id);
            }
        }
        match version {
            2 | 3 => {
                // ChunkReaderVersion3.findSection takes the first tag with a
                // matching yPos (SAVE-33).
                for section in t.get_list("Sections").unwrap_or_default() {
                    let s = ChunkSection::decode(section)?;
                    let y = s.y_pos as usize;
                    if chunk.sections[y].is_none() {
                        chunk.sections[y] = Some(Box::new(s));
                    }
                }
            }
            -1..=1 => chunk.decode_dense(t)?,
            _ => return Err(invalid("unsupported chunk version")),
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
    fn decode_dense(&mut self, t: &Tag) -> io::Result<()> {
        let short = t.get_short_array("Blocks");
        let byte = t.get_byte_array("Blocks");
        let data = t.get_byte_array("Data");
        let sky = t.get_byte_array("SkyLight");
        let light = t.get_byte_array("BlockLight");
        let biome = t.get_byte_array("BiomeMap");
        for (len, n) in [
            (short.map(<[_]>::len), 65536),
            (byte.map(<[_]>::len), 65536),
            (data.map(<[_]>::len), 65536),
            (sky.map(<[_]>::len), 32768),
            (light.map(<[_]>::len), 32768),
            (biome.map(<[_]>::len), 8192),
        ] {
            if len.is_some_and(|len| len != n) {
                return Err(invalid("invalid dense chunk array length"));
            }
        }
        for (sy, section) in self.sections.iter_mut().enumerate() {
            let mut s = ChunkSection::new(sy as u8);
            if self.version == 1 && biome.is_none() {
                s.biome_map.fill(0);
            }
            for ly in 0..16 {
                let y = ly + 16 * sy;
                for z in 0..16 {
                    for x in 0..16 {
                        let i = y + 256 * z + 4096 * x;
                        let j = index(x, ly, z);
                        s.blocks[j] = short
                            .map_or_else(|| byte.map_or(0, |a| u16::from(a[i])), |a| a[i] as u16)
                            & 0x3fff;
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
        Ok(())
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
}
