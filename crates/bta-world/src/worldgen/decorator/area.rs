//! A BTA population origin can write into the four chunks to its southeast.
//! Assemble the origins which intersect a requested chunk, independent of load order.
use super::*;
use crate::{ChunkPos, WorldGenerator};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use std::{
    collections::VecDeque,
    sync::{Arc, OnceLock},
};

type Base = Arc<OnceLock<Arc<ChunkData>>>;
const TERRAIN_CACHE_CAPACITY: usize = 256;

#[derive(Default)]
struct CacheInner {
    map: FxHashMap<ChunkPos, Base>,
    order: VecDeque<ChunkPos>,
}

#[derive(Default)]
pub(in crate::worldgen) struct TerrainCache(Mutex<CacheInner>);
impl TerrainCache {
    pub(super) fn sample(&self, g: &WorldGenerator, p: ChunkPos) -> Arc<ChunkData> {
        // A fast FxHashMap-backed LRU shares pristine unlit terrain between adjacent/rayon requests.
        // Never publish an edited or decorated save chunk as the neighbor base.
        let slot = {
            let mut inner = self.0.lock();
            if let Some(existing) = inner.map.get(&p) {
                Arc::clone(existing)
            } else {
                let slot = Base::default();
                inner.map.insert(p, Arc::clone(&slot));
                inner.order.push_back(p);
                while inner.order.len() > TERRAIN_CACHE_CAPACITY {
                    if let Some(evicted) = inner.order.pop_front() {
                        inner.map.remove(&evicted);
                    }
                }
                slot
            }
        };
        slot.get_or_init(|| Arc::new(g.generate_unlit(p.x, p.z)))
            .clone()
    }
}

#[inline]
fn overlay_key(tile: usize, x: usize, y: usize, z: usize) -> u32 {
    ((tile as u32) << 16) | ((y as u32) << 8) | ((z as u32) << 4) | (x as u32)
}

pub(super) struct Area {
    tiles: [Arc<ChunkData>; 9],
    /// Sparse per-owner overlay edits so decoration never deep-clones 264 KiB `ChunkData`s.
    overlay: FxHashMap<u32, u16>,
    /// Offset of the current decoration owner within the three-by-three view.
    origin: IVec3,
    pub x_pos: i32,
    pub z_pos: i32,
    // Only changes to the center (requested) chunk are committed to it.
    writes: Vec<(usize, usize, usize, u16, u16, u8)>,
    /// Highest Y modified in the current owner overlay for fast `surface_y` lookup.
    max_overlay_y: i32,
}
impl Area {
    pub(super) fn new(tiles: [Arc<ChunkData>; 9]) -> Self {
        Self {
            tiles,
            overlay: FxHashMap::with_capacity_and_hasher(512, Default::default()),
            origin: IVec3::ZERO,
            x_pos: 0,
            z_pos: 0,
            writes: Vec::with_capacity(512),
            max_overlay_y: 0,
        }
    }
    #[inline]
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
    #[inline]
    pub fn block(&self, p: IVec3) -> u16 {
        let Some((i, x, y, z)) = self.locate(p) else {
            return AIR;
        };
        if let Some(&id) = self.overlay.get(&overlay_key(i, x, y, z)) {
            return id;
        }
        self.tiles[i].get_block(x, y, z)
    }
    #[inline]
    pub fn put(&mut self, p: IVec3, id: u16, meta: u8) {
        if let Some((i, x, y, z)) = self.locate(p) {
            let key = overlay_key(i, x, y, z);
            if i == 4 {
                let before = self
                    .overlay
                    .get(&key)
                    .copied()
                    .unwrap_or_else(|| self.tiles[i].get_block(x, y, z));
                self.writes.push((x, y, z, before, id, meta));
            }
            self.overlay.insert(key, id);
            if y as i32 > self.max_overlay_y {
                self.max_overlay_y = y as i32;
            }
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
    pub fn top_hint(&self, x: i32, z: i32, height: i32) -> i32 {
        self.base_height(x, z)
            .max(self.max_overlay_y + 1)
            .min(height)
    }
    pub(super) fn populate_target(
        mut self,
        c: &mut ChunkData,
        seed: i64,
        height: usize,
        noise: &Density,
    ) {
        let mut max_written_y: i32 = 0;
        for dz in 0..=1 {
            for dx in 0..=1 {
                self.overlay.clear();
                self.max_overlay_y = 0;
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
                        if y as i32 > max_written_y {
                            max_written_y = y as i32;
                        }
                    }
                }
            }
        }
        self.origin = IVec3::new(16, 0, 16);
        self.overlay.clear();
        self.max_overlay_y = max_written_y;
        self.tiles[4] = Arc::new(std::mem::take(c));
        snow(&mut self, height as i32);
        let mut owned = Arc::try_unwrap(std::mem::replace(
            &mut self.tiles[4],
            Arc::new(ChunkData::default()),
        ))
        .unwrap_or_else(|a| (*a).clone());
        for (x, y, z, _, after, meta) in self.writes.drain(..) {
            put(&mut owned, x, y, z, after);
            owned.sections[y / 16]
                .as_mut()
                .unwrap()
                .set_meta(x, y % 16, z, meta);
        }
        *c = owned;
    }
}
