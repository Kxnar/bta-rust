//! A BTA population origin can write into the four chunks to its southeast.
//! Assemble the origins which intersect a requested chunk, independent of load order.
use super::*;
use crate::{ChunkPos, WorldGenerator};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    sync::{Arc, OnceLock},
};

type Base = Arc<OnceLock<Arc<ChunkData>>>;
#[derive(Default)]
pub(in crate::worldgen) struct TerrainCache(Mutex<VecDeque<(ChunkPos, Base)>>);
impl TerrainCache {
    pub(super) fn sample(&self, g: &WorldGenerator, p: ChunkPos) -> Arc<ChunkData> {
        // A short LRU shares pristine terrain between adjacent/rayon requests.
        // Never publish an edited or decorated save chunk as the neighbor base.
        let slot = {
            let mut queue = self.0.lock();
            let slot = queue
                .iter()
                .position(|(q, _)| *q == p)
                .and_then(|i| queue.remove(i))
                .map(|(_, v)| v)
                .unwrap_or_default();
            queue.push_back((p, Arc::clone(&slot)));
            if queue.len() > 48 {
                queue.pop_front();
            }
            slot
        };
        slot.get_or_init(|| Arc::new(g.generate(p.x, p.z))).clone()
    }
}

pub(super) struct Area {
    tiles: [Arc<ChunkData>; 9],
    /// Offset of the current decoration owner within the three-by-three view.
    origin: IVec3,
    pub x_pos: i32,
    pub z_pos: i32,
    // Only changes to the center (requested) chunk are committed to it.
    writes: Vec<(usize, usize, usize, u16, u16, u8)>,
}
impl Area {
    pub(super) fn new(tiles: [Arc<ChunkData>; 9]) -> Self {
        Self {
            tiles,
            origin: IVec3::ZERO,
            x_pos: 0,
            z_pos: 0,
            writes: Vec::new(),
        }
    }
    fn locate(&self, p: IVec3) -> Option<(usize, usize, usize, usize)> {
        if !inside(p) {
            return None;
        }
        let v = self.origin + p;
        if !(0..48).contains(&v.x) || !(0..48).contains(&v.z) || !(0..256).contains(&v.y) {
            return None;
        }
        Some((
            (v.x / 16 + 3 * (v.z / 16)) as usize,
            (v.x & 15) as usize,
            v.y as usize,
            (v.z & 15) as usize,
        ))
    }
    pub fn block(&self, p: IVec3) -> u16 {
        self.locate(p)
            .map_or(AIR, |(i, x, y, z)| self.tiles[i].get_block(x, y, z))
    }
    pub fn put(&mut self, p: IVec3, id: u16, meta: u8) {
        if let Some((i, x, y, z)) = self.locate(p) {
            if i == 4 {
                self.writes
                    .push((x, y, z, self.tiles[i].get_block(x, y, z), id, meta));
            }
            let c = Arc::make_mut(&mut self.tiles[i]);
            put(c, x, y, z, id);
            c.sections[y / 16]
                .as_mut()
                .unwrap()
                .set_meta(x, y % 16, z, meta);
        }
    }
    pub fn biome(&self, x: i32, z: i32) -> i8 {
        self.locate(IVec3::new(x, 0, z))
            .and_then(|(i, x, _, z)| {
                self.tiles[i].sections[0]
                    .as_ref()
                    .map(|s| s.get_biome(x, 0, z))
            })
            .unwrap_or(PLAINS)
    }
    pub fn base_height(&self, x: i32, z: i32) -> i32 {
        self.locate(IVec3::new(x, 0, z))
            .map_or(0, |(i, x, _, z)| i32::from(self.tiles[i].height_at(x, z)))
    }
    pub(super) fn populate_target(
        mut self,
        c: &mut ChunkData,
        seed: i64,
        height: usize,
        noise: &Density,
    ) {
        let base = self.tiles.clone();
        for dz in 0..=1 {
            for dx in 0..=1 {
                self.tiles.clone_from(&base);
                self.origin = IVec3::new(dx * 16, 0, dz * 16);
                self.x_pos = c.x_pos.wrapping_add(dx - 1);
                self.z_pos = c.z_pos.wrapping_add(dz - 1);
                populate_owner(&mut self, seed, height, noise);
                // Each origin sees the same pristine terrain when rendered from
                // either side of a seam. Earlier features keep occupied cells.
                for (x, y, z, before, after, meta) in self.writes.drain(..) {
                    if c.get_block(x, y, z) == before {
                        put(c, x, y, z, after);
                        c.sections[y / 16]
                            .as_mut()
                            .unwrap()
                            .set_meta(x, y % 16, z, meta);
                    }
                }
            }
        }
        self.origin = IVec3::new(16, 0, 16);
        self.tiles[4] = Arc::new(std::mem::take(c));
        snow(&mut self, height as i32);
        *c = std::mem::take(Arc::make_mut(&mut self.tiles[4]));
    }
}
