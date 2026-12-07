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
    pub(super) world_type: crate::WorldType,
    tiles: [Arc<ChunkData>; 9],
    /// Sparse per-owner overlay edits so decoration never deep-clones 264 KiB `ChunkData`s.
    overlay: FxHashMap<u32, u16>,
    immediate_fluid_ticks: rustc_hash::FxHashSet<(crate::BlockPos, u16)>,
    /// Offset of the current decoration owner within the three-by-three view.
    origin: IVec3,
    pub x_pos: i32,
    pub z_pos: i32,
    // Only changes to the center (requested) chunk are committed to it.
    tile_entities: Vec<(IVec3, u16, bta_core::nbt::NbtTag)>,
    writes: Vec<(usize, usize, usize, u16, u16, u8)>,
    /// Highest Y modified in the current owner overlay for fast `surface_y` lookup.
    max_overlay_y: i32,
}
impl Area {
    pub(super) fn new(tiles: [Arc<ChunkData>; 9]) -> Self {
        Self {
            world_type: crate::WorldType::OverworldDefault,
            tiles,
            immediate_fluid_ticks: Default::default(),
            overlay: FxHashMap::with_capacity_and_hasher(512, Default::default()),
            origin: IVec3::ZERO,
            x_pos: 0,
            z_pos: 0,
            tile_entities: Vec::new(),
            writes: Vec::with_capacity(512),
            max_overlay_y: 0,
        }
    }
    #[inline]
    fn locate(&self, p: IVec3) -> Option<(usize, usize, usize, usize)> {
        if !self.world_type.is_nether() && !inside(p) {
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
    /// World.scheduleBlockUpdate runs a fluid position immediately only once
    /// during population. An enclosed source settles on its first update.
    pub fn set_notify(&mut self, p: IVec3, block: u16) {
        if self.block(p) == block {
            return;
        }
        self.put(p, block, 0);
        for q in neighbors(p).chain([p + IVec3::Y, p - IVec3::Y]) {
            let flowing = match self.block(q) {
                FLUID_LAVA_STILL => FLUID_LAVA_FLOWING,
                FLUID_WATER_STILL => FLUID_WATER_FLOWING,
                1063 => 1062,
                _ => continue,
            };
            if !self
                .immediate_fluid_ticks
                .insert((self.world_pos(q), flowing))
            {
                self.put(q, flowing, 0);
            }
        }
    }
    pub fn world_pos(&self, p: IVec3) -> crate::BlockPos {
        crate::BlockPos {
            x: self.x_pos.wrapping_mul(16).wrapping_add(p.x),
            y: p.y,
            z: self.z_pos.wrapping_mul(16).wrapping_add(p.z),
        }
    }
    pub fn tile_entity(&mut self, p: IVec3, id: u16, data: bta_core::nbt::NbtTag) {
        if let Some((4, x, y, z)) = self.locate(p) {
            self.tile_entities
                .push((IVec3::new(x as i32, y as i32, z as i32), id, data));
        }
    }
    pub fn biome(&self, x: i32, z: i32) -> i8 {
        self.biome_at(IVec3::new(x, 0, z))
    }
    pub fn biome_at(&self, p: IVec3) -> i8 {
        self.locate(p)
            .and_then(|(i, x, y, z)| {
                self.tiles[i].sections[y / 16]
                    .as_ref()
                    .map(|s| s.get_biome(x, y % 16, z))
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
                self.origin = IVec3::new(dx * 16, 0, dz * 16);
                self.x_pos = c.x_pos.wrapping_add(dx - 1);
                self.z_pos = c.z_pos.wrapping_add(dz - 1);
                if self.world_type.is_nether() {
                    nether::populate(&mut self, seed, noise);
                } else {
                    populate_owner(&mut self, seed, height, noise);
                }
                // Later origins see edits from all earlier population passes.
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
        if !self.world_type.is_nether() {
            snow(&mut self, height as i32);
        }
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
        owned.tile_entities.extend(
            self.tile_entities
                .into_iter()
                .filter_map(|(p, id, tag)| {
                    (owned.get_block(p.x as usize, p.y as usize, p.z as usize) == id).then_some(tag)
                })
                .collect::<Vec<_>>(),
        );
        *c = owned;
    }
}
