pub mod biomes;
mod caves;
pub mod decorator;
mod flat;
mod ice;
mod overworld;
use crate::{BlockTable, lighting::recalc_chunk_lighting};
use bta_core::chunk::{ChunkData, ChunkSection};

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
pub struct WorldGenerator {
    pub seed: i64,
    pub world_type: WorldType,
    terrain: Option<Box<overworld::Overworld>>,
    table: BlockTable,
}
impl WorldGenerator {
    pub fn new(seed: i64, world_type: WorldType) -> Self {
        Self {
            seed,
            world_type,
            terrain: (world_type != WorldType::Flat)
                .then(|| Box::new(overworld::Overworld::new(seed))),
            table: BlockTable::default(),
        }
    }
    pub fn generate(&self, cx: i32, cz: i32) -> ChunkData {
        let mut c = ChunkData {
            x_pos: cx,
            z_pos: cz,
            sections: std::array::from_fn(|i| Some(Box::new(ChunkSection::new(i as u8)))),
            ..Default::default()
        };
        if let Some(g) = &self.terrain {
            g.fill(&mut c, self.world_type.height(), self.seed)
        } else {
            flat::fill(&mut c)
        }
        recalc_chunk_lighting(&mut c, &self.table);
        c
    }
    pub fn decorate(&self, c: &mut ChunkData) {
        if c.terrain_populated {
            return;
        }
        if self.terrain.is_some() {
            decorator::populate(c, self.seed, self.world_type.height());
            recalc_chunk_lighting(c, &self.table);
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
