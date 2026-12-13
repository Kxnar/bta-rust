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
    pub(in crate::worldgen) fn sample(&self, g: &WorldGenerator, p: ChunkPos) -> Arc<ChunkData> {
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

pub(super) struct Area<'w> {
    pub(super) swamp_seeds: VecDeque<i64>,
    pub(super) world_type: crate::WorldType,
    tiles: Vec<Arc<ChunkData>>,
    side: i32,
    pub(super) generator: Option<WorldGenerator>,
    /// Sparse per-owner overlay edits so decoration never deep-clones 264 KiB `ChunkData`s.
    overlay: FxHashMap<u32, (u16, u8)>,
    pub(super) immediate_updates: bool,
    pub(super) disable_leaf_decay: bool,
    pub(super) sapling_growth: bool,
    pub(super) callback_rng: JavaRandom,
    immediate_ticks: rustc_hash::FxHashSet<(crate::BlockPos, u16)>,
    /// Offset of the current decoration owner within the three-by-three view.
    origin: IVec3,
    pub(crate) x_pos: i32,
    pub(crate) z_pos: i32,
    // Live population commits every visited chunk from the same generation pass.
    live_world: Option<&'w crate::World>,
    // Only changes to the center (requested) chunk are committed to it.
    tile_entities: Vec<(IVec3, u16, bta_core::nbt::NbtTag)>,
    writes: Vec<(usize, usize, usize, u16, u16, u8)>,
    /// Highest Y modified in the current owner overlay for fast `surface_y` lookup.
    max_overlay_y: i32,
}
impl<'w> Area<'w> {
    pub(super) fn new(tiles: [Arc<ChunkData>; 9]) -> Self {
        Self {
            swamp_seeds: VecDeque::new(),
            world_type: crate::WorldType::OverworldDefault,
            tiles: Vec::from(tiles),
            side: 3,
            generator: None,
            immediate_updates: true,
            disable_leaf_decay: false,
            sapling_growth: false,
            callback_rng: JavaRandom::new(0),
            immediate_ticks: Default::default(),
            overlay: FxHashMap::with_capacity_and_hasher(512, Default::default()),
            origin: IVec3::ZERO,
            x_pos: 0,
            z_pos: 0,
            live_world: None,
            tile_entities: Vec::new(),
            writes: Vec::with_capacity(512),
            max_overlay_y: 0,
        }
    }
    /// Labyrinth corridors and Nether pillars may extend past the usual four population tiles.
    pub(super) fn expand(&mut self) {
        self.expand_to_size(5);
    }

    /// Labyrinth corridors can continue across several chunks before they turn back.
    pub(super) fn include_structure_position(&mut self, p: IVec3) {
        let v = self.origin + p;
        let limit = self.side * 16;
        let needed = [1 - v.x, 1 - v.z, v.x + 2 - limit, v.z + 2 - limit]
            .into_iter()
            .max()
            .unwrap_or(0);
        if needed > 0 {
            self.expand_to_size(self.side + 2 * ((needed + 15) / 16));
        }
    }

    fn expand_to_size(&mut self, side: i32) {
        let old_side = self.side;
        if side <= old_side {
            return;
        }
        let Some(generator) = &self.generator else {
            return;
        };
        let center = &self.tiles[self.tiles.len() / 2];
        let pad = (side - old_side) / 2;
        let existing = pad..pad + old_side;
        let tiles = (0..side * side)
            .map(|i| {
                let x = i % side;
                let z = i / side;
                if existing.contains(&x) && existing.contains(&z) {
                    return self.tiles[(x - pad + old_side * (z - pad)) as usize].clone();
                }
                let pos = ChunkPos {
                    x: center.x_pos.wrapping_add(x - side / 2),
                    z: center.z_pos.wrapping_add(z - side / 2),
                };
                if let Some(world) = self.live_world {
                    // Do not replace an already populated neighbor with pristine terrain.
                    if let Some(chunk) = world.population_snapshot(pos) {
                        return Arc::new(chunk);
                    }
                }
                generator.base_cache.sample(generator, pos)
            })
            .collect();
        self.overlay = self
            .overlay
            .drain()
            .map(|(key, id)| {
                let old = key >> 16;
                let old_side = old_side as u32;
                let pad = pad as u32;
                let new = pad + old % old_side + side as u32 * (pad + old / old_side);
                ((new << 16) | (key & 0xffff), id)
            })
            .collect();
        self.tiles = tiles;
        self.side = side;
        self.origin += IVec3::new(pad * 16, 0, pad * 16);
    }
    /// Feature bounds: the classic 32x32 population window, or every loaded
    /// neighbor tile while a streamed owner decorates.
    pub(super) fn in_view(&self, p: IVec3) -> bool {
        if self.live_world.is_some() {
            self.locate(p).is_some()
        } else {
            super::inside(p)
        }
    }
    /// World.scheduleBlockUpdate while scheduledUpdatesAreImmediate: a position
    /// ticks once per world tick, and only when every chunk within eight blocks
    /// is loaded. Otherwise the block stays exactly as placed.
    fn immediate_tick(&mut self, p: IVec3, id: u16) -> bool {
        let pos = self.world_pos(p);
        if self.immediate_ticks.contains(&(pos, id)) {
            return false;
        }
        if let Some(world) = self.live_world {
            let loaded = ((pos.x - 8) >> 4..=(pos.x + 8) >> 4).all(|x| {
                ((pos.z - 8) >> 4..=(pos.z + 8) >> 4).all(|z| world.has_chunk(ChunkPos { x, z }))
            });
            if !loaded {
                return false;
            }
        }
        self.immediate_ticks.insert((pos, id))
    }
    pub(super) fn has_live_neighbors(&self) -> bool {
        self.live_world.is_some()
    }

    pub(super) fn already_populated(&self, dx: i32, dz: i32) -> bool {
        let tile = self.side / 2 + dx + (self.side / 2 + dz) * self.side;
        self.tiles[tile as usize].terrain_populated
    }

    #[inline]
    fn locate(&self, p: IVec3) -> Option<(usize, usize, usize, usize)> {
        if self.side == 3
            && self.live_world.is_none()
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
        // Live saplings run removal callbacks even on empty and superflat worlds.
        let modern = self.sapling_growth || self.world_type.shared_overworld_population();
        let decay = self.world_type.uses_retro_surface()
            || matches!(
                self.world_type,
                crate::WorldType::OverworldBeta173 | crate::WorldType::OverworldSkyblock
            )
            || (modern && !self.disable_leaf_decay);
        let previous = self.block(p);
        // Java marks a wider canopy neighborhood when a removed block was a log.
        let decay_radius = if modern && previous != id && matches!(previous, 280..=287) {
            4
        } else if decay
            && matches!(previous, 290..=300)
            && (previous != id || (!modern && self.meta(p) != meta))
        {
            1
        } else {
            0
        };
        let meta = if self.world_type.is_nether()
            && matches!(id, 801 | 1092 | 1025 | 630 | 634)
            && self.locate(p).is_some()
            && previous != id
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
                630 | 634 if self.immediate_updates && self.immediate_tick(p, id) => {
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
        if decay_radius > 0 && (!modern || self.leaf_neighborhood_loaded(p, decay_radius + 1)) {
            for x in -decay_radius..=decay_radius {
                for y in -decay_radius..=decay_radius {
                    for z in -decay_radius..=decay_radius {
                        let q = p + IVec3::new(x, y, z);
                        let leaf = self.block(q);
                        if matches!(leaf, 290..=300) {
                            let meta = self.meta(q);
                            if meta & (if modern { 9 } else { 8 }) == 0 {
                                self.write(q, leaf, meta | 8);
                            }
                        }
                    }
                }
            }
        }
    }
    fn leaf_neighborhood_loaded(&self, p: IVec3, radius: i32) -> bool {
        self.live_world.is_none_or(|world| {
            let pos = self.world_pos(p);
            ((pos.x - radius) >> 4..=(pos.x + radius) >> 4).all(|x| {
                ((pos.z - radius) >> 4..=(pos.z + radius) >> 4)
                    .all(|z| world.has_chunk(ChunkPos { x, z }))
            })
        })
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
        self.harden_overworld_fluid(p);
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
            // BlockLogicAlgae checks its water source and removes itself without notifying.
            if self.block(q) == 324 {
                let below = q - IVec3::Y;
                if !is_water(self.block(below)) || self.meta(below) != 0 {
                    self.put(q, AIR, 0);
                }
                continue;
            }
            let remove = match self.block(q) {
                320..=335 => !plants::enough_light(self, q),
                SUGARCANE => !plants::cane_can_stay(self, q),
                // A lake can carve out the support of an already populated snow layer.
                LAYER_SNOW => self.block(q - IVec3::Y) == AIR,
                _ => false,
            };
            if remove {
                self.set_notify(q, AIR);
            }
            self.tick_falling(q);
            if !self.world_type.is_nether() {
                if self.harden_overworld_fluid(q) {
                    continue;
                }
                let flowing = match self.block(q) {
                    FLUID_WATER_STILL | FLUID_WATER_FLOWING => Some(FLUID_WATER_FLOWING),
                    FLUID_LAVA_STILL | FLUID_LAVA_FLOWING => Some(FLUID_LAVA_FLOWING),
                    _ => None,
                };
                if let Some(flowing) = flowing {
                    self.update_fluid(q, flowing);
                    continue;
                }
            }
            // GEN-02: Nether lava runs the same flowing update as the Overworld,
            // with FluidLava's Nether decay step of 1.
            if matches!(self.block(q), FLUID_LAVA_STILL | FLUID_LAVA_FLOWING) {
                self.update_fluid(q, FLUID_LAVA_FLOWING);
                continue;
            }
            let flowing = match self.block(q) {
                FLUID_WATER_STILL => FLUID_WATER_FLOWING,
                1063 => 1062,
                _ => continue,
            };
            if !self.immediate_tick(q, flowing) {
                self.put(q, flowing, 0);
            }
        }
    }
    /// World.setBlockTypeNotify for a flowing fluid: onPlacedByWorld runs the
    /// immediate update before the neighbors are notified.
    pub(super) fn place_flowing(&mut self, p: IVec3, flowing: u16) {
        if self.block(p) == flowing && self.meta(p) == 0 {
            return;
        }
        self.put(p, flowing, 0);
        if !self.harden_overworld_fluid(p) {
            self.update_fluid(p, flowing);
        }
        self.notify_neighbors(p);
    }
    fn flow_into(&mut self, p: IVec3, flowing: u16, level: u8) {
        if self.locate(p).is_none()
            || matches!(self.block(p), FLUID_WATER_FLOWING..=FLUID_LAVA_STILL)
            || !Self::place_overwrites(self.block(p))
        {
            return;
        }
        if flowing == FLUID_LAVA_FLOWING && level != 8 {
            // BlockLogicFluidFlowing.flowIntoBlock: FluidLava.onFlowIntoBlock fizzes,
            // drawing the sound pitch from world.rand. Falling flow skips it.
            self.callback_rng.next_float();
            self.callback_rng.next_float();
        }
        self.put(p, flowing, level);
        // Chunk.setBlockIdData runs onPlacedByWorld before World notifies neighbors.
        if !self.harden_overworld_fluid(p) {
            self.update_fluid(p, flowing);
        }
        self.notify_neighbors(p);
    }
    fn harden_overworld_fluid(&mut self, p: IVec3) -> bool {
        if self.world_type.is_nether() {
            return false;
        }
        let is_lava = |id| matches!(id, FLUID_LAVA_FLOWING | FLUID_LAVA_STILL);
        let id = self.block(p);
        let solid = if is_lava(id)
            && neighbors(p)
                .chain([p + IVec3::Y])
                .any(|q| is_water(self.block(q)))
        {
            match self.meta(p) {
                0 => OBSIDIAN,
                1..=2 => 14,
                3..=4 => COBBLE_STONE,
                _ => 12,
            }
        } else if is_water(id) && is_lava(self.block(p + IVec3::Y)) {
            13
        } else {
            return false;
        };
        self.set_notify(p, solid);
        true
    }
    fn update_fluid(&mut self, p: IVec3, flowing: u16) {
        let still = flowing + 1;
        let water = flowing == FLUID_WATER_FLOWING;
        let step = if water || self.world_type.is_nether() {
            1
        } else {
            2
        };
        let same_fluid = |id| id == flowing || id == still;
        let original = self.meta(p);
        if self.block(p) == still {
            self.put(p, flowing, original);
        }
        if !self.immediate_updates || !self.immediate_tick(p, flowing) {
            return;
        }
        let down = p - IVec3::Y;
        let mut level = original;
        if level > 0 {
            let mut sources = 0;
            let mut lowest = 8;
            for q in neighbors(p).filter(|&q| same_fluid(self.block(q))) {
                let depth = self.meta(q);
                sources += usize::from(depth == 0);
                lowest = lowest.min(if depth >= 8 { 0 } else { depth });
            }
            let above = p + IVec3::Y;
            level = if water
                && sources >= 2
                && (!Self::place_overwrites(self.block(down))
                    || (is_water(self.block(down)) && self.meta(down) == 0))
            {
                0
            } else if same_fluid(self.block(above)) {
                self.meta(above).max(8)
            } else if lowest + step < 8 {
                lowest + step
            } else {
                self.set_notify(p, AIR);
                return;
            };
        }
        if level == original {
            self.put(p, still, level);
        } else {
            self.put(p, flowing, level);
            self.notify_neighbors(p);
        }
        if !matches!(self.block(down), FLUID_WATER_FLOWING..=FLUID_LAVA_STILL)
            && Self::place_overwrites(self.block(down))
        {
            self.flow_into(down, flowing, 8);
        } else if level == 0 || !Self::place_overwrites(self.block(down)) {
            let next = if level >= 8 { 1 } else { level + step };
            let origin = crate::BlockPos {
                x: p.x,
                y: p.y,
                z: p.z,
            };
            let local = |q: crate::BlockPos| IVec3::new(q.x, q.y, q.z);
            let dirs = crate::sim::spread_paths(
                origin,
                8u8.saturating_sub(next) / step,
                |q| {
                    let q = local(q);
                    self.locate(q).is_some()
                        && Self::place_overwrites(self.block(q))
                        && !(same_fluid(self.block(q)) && self.meta(q) == 0)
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
                    self.flow_into(p + dir, flowing, next);
                }
            }
        }
    }
    pub(super) fn tick_falling(&mut self, p: IVec3) {
        let falling = self.block(p);
        if !matches!(falling, SAND | GRAVEL) || !self.immediate_tick(p, falling) {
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
            && (self.live_world.is_some() || tile == self.tiles.len() / 2)
        {
            let local = if self.live_world.is_some() {
                let chunk = &self.tiles[tile];
                IVec3::new(
                    chunk.x_pos * 16 + x as i32,
                    y as i32,
                    chunk.z_pos * 16 + z as i32,
                )
            } else {
                IVec3::new(x as i32, y as i32, z as i32)
            };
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

impl<'w> Area<'w> {
    /// The threaded Java provider decorates an owner after its eight neighbors
    /// arrive. Keep the whole overlay so a feature crossing a seam has one RNG
    /// stream and one view of earlier owners' edits.
    pub(super) fn loaded_owner(
        tiles: [Arc<ChunkData>; 9],
        world: &'w crate::World,
        random: &mut JavaRandom,
        immediate_ticks: &mut rustc_hash::FxHashSet<(crate::BlockPos, u16)>,
    ) -> Population {
        let mut area = Self::new(tiles);
        let generator = &world.generator;
        area.live_world = Some(world);
        area.world_type = generator.world_type;
        area.generator = Some(generator.clone());
        area.origin = IVec3::new(16, 0, 16);
        area.x_pos = area.tiles[4].x_pos;
        area.z_pos = area.tiles[4].z_pos;
        area.callback_rng = random.clone();
        area.immediate_ticks = std::mem::take(immediate_ticks);
        let noise = generator
            .tree_density
            .get_or_init(|| density(generator.seed));
        let height = generator.world_type.height();
        populate_owner(&mut area, generator.seed, height, noise);
        snow(&mut area, height as i32);
        *random = area.callback_rng;
        *immediate_ticks = std::mem::take(&mut area.immediate_ticks);
        let blocks = area
            .overlay
            .into_iter()
            .map(|(key, (id, meta))| {
                let chunk = &area.tiles[(key >> 16) as usize];
                let pos = crate::BlockPos {
                    x: chunk.x_pos * 16 + (key as i32 & 15),
                    y: ((key >> 8) & 255) as i32,
                    z: chunk.z_pos * 16 + ((key as i32 >> 4) & 15),
                };
                (pos, id, meta)
            })
            .collect();
        let tiles = area
            .tile_entities
            .into_iter()
            .map(|(p, id, tag)| {
                (
                    crate::BlockPos {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                    },
                    id,
                    tag,
                )
            })
            .collect();
        Population { blocks, tiles }
    }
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
        area.sapling_growth = true;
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
