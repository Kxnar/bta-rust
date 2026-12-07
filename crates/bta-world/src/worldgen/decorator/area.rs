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
    pub(super) swamp_seeds: VecDeque<i64>,
    pub(super) world_type: crate::WorldType,
    tiles: Vec<Arc<ChunkData>>,
    side: i32,
    pub(super) generator: Option<WorldGenerator>,
    /// Sparse per-owner overlay edits so decoration never deep-clones 264 KiB `ChunkData`s.
    overlay: FxHashMap<u32, (u16, u8)>,
    pub(super) immediate_updates: bool,
    pub(super) callback_rng: JavaRandom,
    immediate_ticks: rustc_hash::FxHashSet<(crate::BlockPos, u16)>,
    /// Offset of the current decoration owner within the three-by-three view.
    origin: IVec3,
    pub(crate) x_pos: i32,
    pub(crate) z_pos: i32,
    // Only changes to the center (requested) chunk are committed to it.
    tile_entities: Vec<(IVec3, u16, bta_core::nbt::NbtTag)>,
    writes: Vec<(usize, usize, usize, u16, u16, u8)>,
    /// Highest Y modified in the current owner overlay for fast `surface_y` lookup.
    max_overlay_y: i32,
}
impl Area {
    pub(super) fn new(tiles: [Arc<ChunkData>; 9]) -> Self {
        Self {
            swamp_seeds: VecDeque::new(),
            world_type: crate::WorldType::OverworldDefault,
            tiles: Vec::from(tiles),
            side: 3,
            generator: None,
            immediate_updates: true,
            callback_rng: JavaRandom::new(0),
            immediate_ticks: Default::default(),
            overlay: FxHashMap::with_capacity_and_hasher(512, Default::default()),
            origin: IVec3::ZERO,
            x_pos: 0,
            z_pos: 0,
            tile_entities: Vec::new(),
            writes: Vec::with_capacity(512),
            max_overlay_y: 0,
        }
    }
    /// Labyrinth corridors and Nether pillars may extend past the usual four population tiles.
    pub(super) fn expand(&mut self) {
        if self.side != 3 {
            return;
        }
        let Some(generator) = &self.generator else {
            return;
        };
        let center = (self.tiles[4].x_pos, self.tiles[4].z_pos);
        let tiles = (0..25)
            .map(|i| {
                let x = i % 5;
                let z = i / 5;
                if (1..=3).contains(&x) && (1..=3).contains(&z) {
                    return self.tiles[(x - 1 + 3 * (z - 1)) as usize].clone();
                }
                generator.base_cache.sample(
                    generator,
                    ChunkPos {
                        x: center.0.wrapping_add(x - 2),
                        z: center.1.wrapping_add(z - 2),
                    },
                )
            })
            .collect();
        self.overlay = self
            .overlay
            .drain()
            .map(|(key, id)| {
                let old = key >> 16;
                let new = 1 + old % 3 + 5 * (1 + old / 3);
                ((new << 16) | (key & 0xffff), id)
            })
            .collect();
        self.tiles = tiles;
        self.side = 5;
        self.origin += IVec3::new(16, 0, 16);
    }
    #[inline]
    fn locate(&self, p: IVec3) -> Option<(usize, usize, usize, usize)> {
        if self.side == 3
            && !self.world_type.is_nether()
            && !self.world_type.is_skyblock()
            && !inside(p)
        {
            return None;
        }
        let v = self.origin + p;
        let limit = 16 * self.side;
        if !(0..limit).contains(&v.x) || !(0..limit).contains(&v.z) || !(0..256).contains(&v.y) {
            return None;
        }
        Some((
            (v.x / 16 + self.side * (v.z / 16)) as usize,
            (v.x & 15) as usize,
            v.y as usize,
            (v.z & 15) as usize,
        ))
    }
    #[inline]
    pub(crate) fn block(&self, p: IVec3) -> u16 {
        let Some((i, x, y, z)) = self.locate(p) else {
            return AIR;
        };
        if let Some(&(id, _)) = self.overlay.get(&overlay_key(i, x, y, z)) {
            return id;
        }
        self.tiles[i].get_block(x, y, z)
    }
    pub(super) fn meta(&self, p: IVec3) -> u8 {
        self.locate(p).map_or(0, |(i, x, y, z)| {
            self.overlay.get(&overlay_key(i, x, y, z)).map_or_else(
                || {
                    self.tiles[i].sections[y / 16]
                        .as_ref()
                        .map_or(0, |s| s.get_meta(x, y % 16, z))
                },
                |&(_, meta)| meta,
            )
        })
    }
    #[inline]
    pub(crate) fn put(&mut self, p: IVec3, id: u16, meta: u8) {
        let decay = self.world_type.uses_retro_surface()
            || matches!(
                self.world_type,
                crate::WorldType::OverworldBeta173 | crate::WorldType::OverworldSkyblock
            );
        let removed = decay
            && matches!(self.block(p), 290..=300)
            && (self.block(p) != id || self.meta(p) != meta);
        let meta = if self.world_type.is_nether()
            && matches!(id, 801 | 1092 | 1025 | 630 | 634)
            && self.locate(p).is_some()
            && self.block(p) != id
        {
            match id {
                801 | 1092 => {
                    self.callback_rng.next_int_bounded(5);
                    self.callback_rng.next_int_bounded(5);
                    meta
                }
                1025 if self.block(p - IVec3::Y) == 1025 => {
                    self.callback_rng.next_int_bounded(4) as u8
                }
                630 | 634
                    if self.immediate_updates
                        && self.immediate_ticks.insert((self.world_pos(p), id)) =>
                {
                    let age = self.callback_rng.next_int_bounded(3) / 2;
                    let soil = self.block(p - IVec3::Y);
                    if nether::infinite_burn(soil, id) {
                        for bound in [300, 300, 250, 250, 300, 300] {
                            self.callback_rng.next_int_bounded(bound);
                        }
                    }
                    age as u8
                }
                _ => meta,
            }
        } else {
            meta
        };
        self.write(p, id, meta);
        if id == 1025 {
            let tag = bta_core::nbt::NbtTag::Compound(entity(
                "minecraft:thermal_vent",
                self.world_pos(p),
            ));
            self.tile_entity(p, id, tag);
        }
        if removed {
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        let q = p + IVec3::new(x, y, z);
                        let leaf = self.block(q);
                        if matches!(leaf, 290..=300) && self.meta(q) & 8 == 0 {
                            self.write(q, leaf, self.meta(q) | 8);
                        }
                    }
                }
            }
        }
    }
    fn write(&mut self, p: IVec3, id: u16, meta: u8) {
        if let Some((i, x, y, z)) = self.locate(p) {
            let key = overlay_key(i, x, y, z);
            if i == self.tiles.len() / 2 {
                let before = self
                    .overlay
                    .get(&key)
                    .map(|&(id, _)| id)
                    .unwrap_or_else(|| self.tiles[i].get_block(x, y, z));
                self.writes.push((x, y, z, before, id, meta));
            }
            self.overlay.insert(key, (id, meta));
            if y as i32 > self.max_overlay_y {
                self.max_overlay_y = y as i32;
            }
        }
    }
    /// World.scheduleBlockUpdate runs a fluid position immediately only once
    /// during population. An enclosed source settles on its first update.
    pub(crate) fn set_notify(&mut self, p: IVec3, block: u16) {
        if self.block(p) == block && self.meta(p) == 0 {
            return;
        }
        self.put(p, block, 0);
        self.tick_falling(p);
        self.notify_neighbors(p);
    }
    fn notify_neighbors(&mut self, p: IVec3) {
        // NeighborUpdates.diamondD1 order is observable during immediate population ticks.
        for offset in [
            IVec3::NEG_X,
            IVec3::X,
            IVec3::NEG_Y,
            IVec3::Y,
            IVec3::NEG_Z,
            IVec3::Z,
        ] {
            let q = p + offset;
            if matches!(self.block(q), 320..=335) && !plants::enough_light(self, q) {
                self.set_notify(q, AIR);
            }
            self.tick_falling(q);
            if is_water(self.block(q)) && !self.world_type.is_nether() {
                self.update_water(q);
                continue;
            }
            let flowing = match self.block(q) {
                FLUID_LAVA_STILL => FLUID_LAVA_FLOWING,
                FLUID_WATER_STILL => FLUID_WATER_FLOWING,
                1063 => 1062,
                _ => continue,
            };
            if !self.immediate_ticks.insert((self.world_pos(q), flowing)) {
                self.put(q, flowing, 0);
            }
        }
    }
    fn flow_into(&mut self, p: IVec3, level: u8) {
        if self.locate(p).is_none()
            || is_water(self.block(p))
            || !Self::place_overwrites(self.block(p))
        {
            return;
        }
        self.put(p, FLUID_WATER_FLOWING, level);
        // Chunk.setBlockIdData runs onPlacedByWorld before World notifies neighbors.
        self.update_water(p);
        self.notify_neighbors(p);
    }
    fn update_water(&mut self, p: IVec3) {
        let original = self.meta(p);
        if self.block(p) == FLUID_WATER_STILL {
            self.put(p, FLUID_WATER_FLOWING, original);
        }
        if !self.immediate_updates
            || !self
                .immediate_ticks
                .insert((self.world_pos(p), FLUID_WATER_FLOWING))
        {
            return;
        }
        let down = p - IVec3::Y;
        let mut level = original;
        if level > 0 {
            let mut sources = 0;
            let mut lowest = 8;
            for q in neighbors(p).filter(|&q| is_water(self.block(q))) {
                let depth = self.meta(q);
                sources += usize::from(depth == 0);
                lowest = lowest.min(if depth >= 8 { 0 } else { depth });
            }
            let above = p + IVec3::Y;
            level = if sources >= 2
                && (!Self::place_overwrites(self.block(down))
                    || (is_water(self.block(down)) && self.meta(down) == 0))
            {
                0
            } else if is_water(self.block(above)) {
                self.meta(above).max(8)
            } else if lowest < 7 {
                lowest + 1
            } else {
                self.set_notify(p, AIR);
                return;
            };
        }
        if level == original {
            self.put(p, FLUID_WATER_STILL, level);
        } else {
            self.put(p, FLUID_WATER_FLOWING, level);
            self.notify_neighbors(p);
        }
        if !is_water(self.block(down)) && Self::place_overwrites(self.block(down)) {
            self.flow_into(down, 8);
        } else if level == 0 || !Self::place_overwrites(self.block(down)) {
            let next = if level >= 8 { 1 } else { level + 1 };
            let origin = crate::BlockPos {
                x: p.x,
                y: p.y,
                z: p.z,
            };
            let local = |q: crate::BlockPos| IVec3::new(q.x, q.y, q.z);
            let dirs = crate::sim::spread_paths(
                origin,
                8 - next,
                |q| {
                    let q = local(q);
                    self.locate(q).is_some()
                        && Self::place_overwrites(self.block(q))
                        && !(is_water(self.block(q)) && self.meta(q) == 0)
                },
                |q| Self::place_overwrites(self.block(local(q))),
            );
            for (dir, mask) in [
                (IVec3::NEG_X, 8),
                (IVec3::X, 2),
                (IVec3::NEG_Z, 1),
                (IVec3::Z, 4),
            ] {
                if dirs & mask != 0 {
                    self.flow_into(p + dir, next);
                }
            }
        }
    }
    pub(super) fn tick_falling(&mut self, p: IVec3) {
        let falling = self.block(p);
        if !matches!(falling, SAND | GRAVEL)
            || !self.immediate_ticks.insert((self.world_pos(p), falling))
        {
            return;
        }
        let mut landing = p - IVec3::Y;
        if Self::place_overwrites(self.block(landing)) {
            self.set_notify(p, AIR);
            while landing.y > 0 && Self::place_overwrites(self.block(landing)) {
                landing.y -= 1;
            }
            if landing.y > 0 {
                self.set_notify(landing, falling);
            }
        }
    }
    pub(super) fn place_overwrites(block: u16) -> bool {
        matches!(block, 0 | 270..=273 | 320..=324 | 630 | 633..=634 | 720..=721 | 723 | 1030..=1031 | 1062..=1063)
    }
    pub(crate) fn world_pos(&self, p: IVec3) -> crate::BlockPos {
        crate::BlockPos {
            x: self.x_pos.wrapping_mul(16).wrapping_add(p.x),
            y: p.y,
            z: self.z_pos.wrapping_mul(16).wrapping_add(p.z),
        }
    }
    pub(crate) fn tile_entity(&mut self, p: IVec3, id: u16, data: bta_core::nbt::NbtTag) {
        if let Some((tile, x, y, z)) = self.locate(p)
            && tile == self.tiles.len() / 2
        {
            let local = IVec3::new(x as i32, y as i32, z as i32);
            self.tile_entities.retain(|(p, _, _)| *p != local);
            self.tile_entities.push((local, id, data));
        }
    }
    pub(crate) fn biome(&self, x: i32, z: i32) -> i8 {
        self.biome_at(IVec3::new(x, 0, z))
    }
    pub(crate) fn biome_at(&self, p: IVec3) -> i8 {
        self.locate(p)
            .and_then(|(i, x, y, z)| {
                self.tiles[i].sections[y / 16]
                    .as_ref()
                    .map(|s| s.get_biome(x, y % 16, z))
            })
            .unwrap_or(PLAINS)
    }
    pub(crate) fn base_height(&self, x: i32, z: i32) -> i32 {
        self.locate(IVec3::new(x, 0, z))
            .map_or(0, |(i, x, _, z)| i32::from(self.tiles[i].height_at(x, z)))
    }
    pub(crate) fn top_hint(&self, x: i32, z: i32, height: i32) -> i32 {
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
        for dz in 0..=1 {
            for dx in 0..=1 {
                let pad = self.side / 2 - 1;
                self.origin = IVec3::new((dx + pad) * 16, 0, (dz + pad) * 16);
                self.x_pos = c.x_pos.wrapping_add(dx - 1);
                self.z_pos = c.z_pos.wrapping_add(dz - 1);
                if self.world_type.is_skyblock() {
                    skyblock::populate(&mut self);
                } else if self.world_type.is_nether() {
                    nether::populate(&mut self, seed, noise);
                } else {
                    populate_owner(&mut self, seed, height, noise);
                    snow(&mut self, height as i32);
                }
                // Later origins see edits from all earlier population passes.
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
        c.tile_entities.extend(
            self.tile_entities
                .into_iter()
                .filter_map(|(p, id, tag)| {
                    (c.get_block(p.x as usize, p.y as usize, p.z as usize) == id).then_some(tag)
                })
                .collect::<Vec<_>>(),
        );
    }
}

impl Area {
    // Gameplay growth commits every touched chunk, including branches spanning a seam.
    pub(super) fn for_growth(world: &crate::World, p: crate::BlockPos) -> Option<(Self, IVec3)> {
        let owner = p.chunk();
        let mut chunks = Vec::with_capacity(9);
        for z in -1..=1 {
            for x in -1..=1 {
                chunks.push(Arc::new(world.chunk_data(ChunkPos {
                    x: owner.x + x,
                    z: owner.z + z,
                })?));
            }
        }
        let mut area = Self::new(chunks.try_into().ok()?);
        area.world_type = world.generator.world_type;
        area.origin = IVec3::new(8, 0, 8);
        area.x_pos = owner.x;
        area.z_pos = owner.z;
        Some((area, IVec3::new(8 + (p.x & 15), p.y, 8 + (p.z & 15))))
    }
    pub(super) fn apply_growth(self, w: &mut crate::World) {
        let mut changes: Vec<_> = self.overlay.into_iter().collect();
        changes.sort_unstable();
        for (key, (id, meta)) in changes {
            let chunk = &self.tiles[(key >> 16) as usize];
            w.set_block(
                crate::BlockPos {
                    x: chunk.x_pos * 16 + (key as i32 & 15),
                    y: (key >> 8 & 255) as i32,
                    z: chunk.z_pos * 16 + (key as i32 >> 4 & 15),
                },
                id,
                meta,
            );
        }
    }
}
