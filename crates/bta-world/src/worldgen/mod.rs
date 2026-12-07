pub mod biomes;
mod caves;
pub mod decorator;
mod flat;
mod ice;
mod overworld;
use crate::{BlockTable, lighting::recalc_chunk_lighting};
use bta_core::chunk::{ChunkData, ChunkSection};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldType {
    Flat,
    OverworldDefault,
    OverworldExtended,
}
impl WorldType {
    pub fn key(self) -> &'static str {
        match self {
            Self::Flat => "minecraft:flat",
            Self::OverworldDefault => "minecraft:overworld.default",
            Self::OverworldExtended => "minecraft:overworld.extended",
        }
    }
    pub fn height(self) -> usize {
        match self {
            Self::Flat => 32,
            Self::OverworldDefault => 128,
            Self::OverworldExtended => 256,
        }
    }
}
impl std::str::FromStr for WorldType {
    type Err = std::io::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.strip_prefix("minecraft:").unwrap_or(s) {
            "flat" => Ok(Self::Flat),
            "overworld.default" => Ok(Self::OverworldDefault),
            "overworld.extended" => Ok(Self::OverworldExtended),
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("unsupported world type {s}"),
            )),
        }
    }
}
#[derive(Clone)]
pub struct WorldGenerator {
    pub seed: i64,
    pub world_type: WorldType,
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
            terrain: (world_type != WorldType::Flat)
                .then(|| Arc::new(overworld::Overworld::new(seed))),
            table,
        }
    }
    pub(crate) fn set_table(&mut self, table: BlockTable) {
        self.table = table;
    }
    pub fn generate(&self, cx: i32, cz: i32) -> ChunkData {
        self.generate_with_table(cx, cz, &self.table)
    }
    /// Base terrain without lighting; used by the decorator neighbor cache and
    /// `prepare` before `decorate_with_table` performs the single final light solve.
    pub(crate) fn generate_unlit(&self, cx: i32, cz: i32) -> ChunkData {
        let max_sections = (self.world_type.height() / 16).clamp(1, 16);
        let mut c = ChunkData {
            x_pos: cx,
            z_pos: cz,
            sections: std::array::from_fn(|i| {
                (i < max_sections).then(|| Box::new(ChunkSection::new(i as u8)))
            }),
            ..Default::default()
        };
        if let Some(g) = &self.terrain {
            g.fill(&mut c, self.world_type.height(), self.seed);
            // Populate height_map using light opacity so decorator `base_height` matches `direct_column`.
            let top = self.world_type.height().min(255);
            for z in 0..16 {
                for x in 0..16 {
                    let mut h = 0i16;
                    for y in (0..top).rev() {
                        let id = c.get_block(x, y, z) & 0x3fff;
                        if self.table.light_block(id) > 0 {
                            h = (y as i16) + 1;
                            break;
                        }
                    }
                    c.height_map[x + 16 * z] = h;
                }
            }
        } else {
            flat::fill(&mut c);
            c.height_map.fill(7);
        }
        c
    }
    pub(crate) fn generate_with_table(&self, cx: i32, cz: i32, table: &BlockTable) -> ChunkData {
        let mut c = self.generate_unlit(cx, cz);
        recalc_chunk_lighting(&mut c, table);
        c
    }
    pub fn decorate(&self, c: &mut ChunkData) {
        self.decorate_with_table(c, &self.table);
    }
    pub(crate) fn decorate_with_table(&self, c: &mut ChunkData, table: &BlockTable) {
        if c.terrain_populated {
            return;
        }
        if self.terrain.is_some() {
            decorator::populate_region(self, c, self.world_type.height());
            recalc_chunk_lighting(c, table);
            crate::entities::populate_animals(c, feature_seed(self.seed, c.x_pos, c.z_pos));
        } else {
            recalc_chunk_lighting(c, table);
        }
        c.terrain_populated = true;
    }
}
fn put(c: &mut ChunkData, x: usize, y: usize, z: usize, id: u16) {
    c.sections[y / 16]
        .get_or_insert_with(|| Box::new(ChunkSection::new((y / 16) as u8)))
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
