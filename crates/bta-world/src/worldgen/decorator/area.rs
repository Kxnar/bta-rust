//! A BTA population origin can write into the four chunks to its southeast.
//! Assemble the origins which intersect a requested chunk, independent of load order.
use super::*;
use crate::{ChunkPos, WorldGenerator};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use std::{
    cell::{Cell, OnceCell},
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

/// The cells one decoration pass has written, stored densely per touched section. Ore
/// veins read tens of thousands of cells per owner, so lookups must not hash.
#[derive(Default)]
struct Overlay {
    /// `tile * 16 + y / 16` to an index in `sections` plus one, or zero when untouched.
    slots: Vec<u16>,
    sections: Vec<Box<EditedSection>>,
}
/// Indexed by `y << 8 | z << 4 | x`. Under 16 KiB, so allocators reuse freed sections.
struct EditedSection {
    ids: [u16; 4096],
    metas: [u8; 4096],
    written: [u64; 64],
}
impl Overlay {
    fn new(tiles: usize) -> Self {
        Self {
            slots: vec![0; tiles * 16],
            sections: Vec::new(),
        }
    }
    #[inline]
    fn get(&self, key: u32) -> Option<(u16, u8)> {
        let section = usize::from(self.slots[key as usize >> 12]).checked_sub(1)?;
        let section = &self.sections[section];
        let cell = key as usize & 4095;
        (section.written[cell / 64] >> (cell % 64) & 1 != 0)
            .then(|| (section.ids[cell], section.metas[cell]))
    }
    fn insert(&mut self, key: u32, id: u16, meta: u8) {
        let slot = &mut self.slots[key as usize >> 12];
        if *slot == 0 {
            self.sections.push(Box::new(EditedSection {
                ids: [0; 4096],
                metas: [0; 4096],
                written: [0; 64],
            }));
            *slot = self.sections.len() as u16;
        }
        let section = &mut self.sections[usize::from(*slot) - 1];
        let cell = key as usize & 4095;
        section.ids[cell] = id;
        section.metas[cell] = meta;
        section.written[cell / 64] |= 1 << (cell % 64);
    }
    /// Move every tile to a new index in a view of `tiles` tiles.
    fn remap(&mut self, tiles: usize, to: impl Fn(usize) -> usize) {
        let mut slots = vec![0; tiles * 16];
        for (old, sections) in self.slots.as_chunks::<16>().0.iter().enumerate() {
            slots[to(old) * 16..][..16].copy_from_slice(sections);
        }
        self.slots = slots;
    }
    /// Every written cell in ascending key order, so all cells of a section are adjacent.
    fn iter(&self) -> impl Iterator<Item = (u32, u16, u8)> + '_ {
        let touched = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| **slot != 0);
        touched.flat_map(|(at, &slot)| {
            let section = &self.sections[usize::from(slot) - 1];
            section
                .written
                .iter()
                .enumerate()
                .flat_map(move |(i, &word)| {
                    let mut word = word;
                    std::iter::from_fn(move || {
                        let bit = (word != 0).then(|| word.trailing_zeros() as usize)?;
                        word &= word - 1;
                        let cell = i * 64 + bit;
                        let key = (at << 12 | cell) as u32;
                        Some((key, section.ids[cell], section.metas[cell]))
                    })
                })
        })
    }
}

/// Skylight columns saved by `Chunk.recalcHeight`. Java queues its other light updates, so
/// decoration reads these values until the world tick ends.
#[derive(Default)]
pub(crate) struct SavedSky {
    /// Chunks published during this tick, which still hold their generated skylight.
    pub(crate) fresh: rustc_hash::FxHashSet<(i32, i32)>,
    index: FxHashMap<(i32, i32), u32>,
    columns: Vec<[u8; 256]>,
}
impl SavedSky {
    pub(crate) fn clear(&mut self) {
        self.fresh.clear();
        self.index.clear();
        self.columns.clear();
    }
}

const UNCHANGED: i16 = i16::MIN;

enum TileRef<'w> {
    Loaded(&'w crate::world::Loaded),
    Owned(Arc<ChunkData>),
}

impl<'w> TileRef<'w> {
    #[inline]
    fn x_pos(&self) -> i32 {
        match self {
            Self::Loaded(c) => c.x_pos(),
            Self::Owned(c) => c.x_pos,
        }
    }
    #[inline]
    fn z_pos(&self) -> i32 {
        match self {
            Self::Loaded(c) => c.z_pos(),
            Self::Owned(c) => c.z_pos,
        }
    }
    #[inline]
    fn terrain_populated(&self) -> bool {
        match self {
            Self::Loaded(c) => c.terrain_populated(),
            Self::Owned(c) => c.terrain_populated,
        }
    }
    #[inline]
    fn height_map(&self) -> &[i16; 256] {
        match self {
            Self::Loaded(c) => c.height_map(),
            Self::Owned(c) => &c.height_map,
        }
    }
    #[inline]
    fn height_at(&self, x: usize, z: usize) -> i16 {
        match self {
            Self::Loaded(c) => c.height_at(x, z),
            Self::Owned(c) => c.height_at(x, z),
        }
    }
    #[inline]
    fn get_block(&self, x: usize, y: usize, z: usize) -> u16 {
        match self {
            Self::Loaded(c) => c.get_block(x, y, z),
            Self::Owned(c) => c.get_block(x, y, z),
        }
    }
    #[inline]
    fn section(&self, sy: usize) -> Option<&bta_core::chunk::ChunkSection> {
        match self {
            Self::Loaded(c) => c.section(sy),
            Self::Owned(c) => c.sections[sy].as_deref(),
        }
    }
}

pub(super) struct Area<'w> {
    pub(super) swamp_seeds: VecDeque<i64>,
    pub(super) world_type: crate::WorldType,
    /// Outer tiles are read on first use, since few features reach them.
    tiles: Vec<OnceCell<TileRef<'w>>>,
    center: ChunkPos,
    side: i32,
    /// The view size `prepare_missing` last ran for.
    prepared_side: Cell<i32>,
    pub(super) generator: Option<WorldGenerator>,
    /// Per-owner edits, so decoration never deep-clones 264 KiB `ChunkData`s.
    overlay: Overlay,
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
    /// `Chunk.heightMap` columns changed by a write. `UNCHANGED` columns use their tile.
    heights: Vec<i16>,
    sky: SavedSky,
}
impl<'w> Area<'w> {
    pub(super) fn new(tiles: [Arc<ChunkData>; 9]) -> Self {
        let center = ChunkPos {
            x: tiles[4].x_pos,
            z: tiles[4].z_pos,
        };
        Self::from_tile_refs(center, tiles.map(TileRef::Owned))
    }
    fn from_tile_refs(center: ChunkPos, tiles: [TileRef<'w>; 9]) -> Self {
        Self {
            swamp_seeds: VecDeque::new(),
            world_type: crate::WorldType::OverworldDefault,
            tiles: tiles.into_iter().map(OnceCell::from).collect(),
            center,
            side: 3,
            prepared_side: Cell::new(0),
            generator: None,
            immediate_updates: true,
            disable_leaf_decay: false,
            sapling_growth: false,
            callback_rng: JavaRandom::new(0),
            immediate_ticks: Default::default(),
            overlay: Overlay::new(9),
            origin: IVec3::ZERO,
            x_pos: 0,
            z_pos: 0,
            live_world: None,
            tile_entities: Vec::new(),
            writes: Vec::with_capacity(512),
            heights: vec![UNCHANGED; 9 * 256],
            sky: SavedSky::default(),
        }
    }
    /// Labyrinth corridors and Nether pillars may extend past the usual four population tiles.
    pub(super) fn expand(&mut self) {
        self.expand_to_size(5);
    }

    /// Labyrinth corridors can continue across several chunks before they turn back.
    pub(super) fn include_structure_position(&mut self, p: IVec3) {
        self.include_margin(p, 1);
    }

    /// Extend the view until it holds every column within `margin` of a position.
    pub(super) fn include_margin(&mut self, p: IVec3, margin: i32) {
        let v = self.origin + p;
        let limit = self.side * 16;
        let needed = [
            margin - v.x,
            margin - v.z,
            v.x + margin + 1 - limit,
            v.z + margin + 1 - limit,
        ]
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
        if self.generator.is_none() {
            return;
        }
        let pad = (side - old_side) / 2;
        let remap = |old: usize| {
            let (old_side, pad) = (old_side as usize, pad as usize);
            pad + old % old_side + side as usize * (pad + old / old_side)
        };
        self.overlay.remap((side * side) as usize, remap);
        let mut heights = vec![UNCHANGED; (side * side) as usize * 256];
        for (old, columns) in self.heights.as_chunks::<256>().0.iter().enumerate() {
            let start = remap(old) * 256;
            heights[start..start + 256].copy_from_slice(columns);
        }
        self.heights = heights;
        let mut tiles: Vec<_> = (0..side * side).map(|_| OnceCell::new()).collect();
        for (old, tile) in std::mem::take(&mut self.tiles).into_iter().enumerate() {
            tiles[remap(old)] = tile;
        }
        self.tiles = tiles;
        self.side = side;
        self.origin += IVec3::new(pad * 16, 0, pad * 16);
    }
    fn tile_pos(&self, i: usize) -> ChunkPos {
        let (i, side) = (i as i32, self.side);
        ChunkPos {
            x: self.center.x.wrapping_add(i % side - side / 2),
            z: self.center.z.wrapping_add(i / side - side / 2),
        }
    }
    #[inline]
    fn tile(&self, i: usize) -> &TileRef<'w> {
        self.tiles[i].get_or_init(|| {
            let pos = self.tile_pos(i);
            // Borrow already-loaded chunks directly with zero section copies.
            if let Some(world) = self.live_world {
                if let Some(loaded) = world.loaded_chunk(pos) {
                    return TileRef::Loaded(loaded);
                }
                if let Some(chunk) = world.population_snapshot(pos) {
                    return TileRef::Owned(Arc::new(chunk));
                }
            }
            let generator = self.generator.as_ref().unwrap();
            self.prepare_missing(generator, i);
            TileRef::Owned(generator.base_cache.sample(generator, pos))
        })
    }
    /// A feature that reaches past the loaded chunks usually visits several of them. Start
    /// generating the others on worker threads, so the render thread does not produce one
    /// after another. This only fills the terrain cache: `touched` must not change.
    fn prepare_missing(&self, generator: &WorldGenerator, wanted: usize) {
        let Some(world) = self.live_world else {
            return;
        };
        if self.prepared_side.replace(self.side) == self.side {
            return;
        }
        for (i, tile) in self.tiles.iter().enumerate() {
            let pos = self.tile_pos(i);
            if i != wanted && tile.get().is_none() && !world.has_chunk(pos) {
                let generator = generator.clone();
                rayon::spawn(move || {
                    generator.base_cache.sample(&generator, pos);
                });
            }
        }
    }
    fn column_height(&self, column: usize) -> i32 {
        i32::from(match self.heights[column] {
            UNCHANGED => self.tile(column / 256).height_map()[column & 255],
            height => height,
        })
    }
    /// Feature bounds: every tile in view when missing ones can be generated, or the
    /// classic 32x32 population window.
    pub(super) fn in_view(&self, p: IVec3) -> bool {
        if self.has_neighbors() {
            self.locate(p).is_some()
        } else {
            super::inside(p)
        }
    }
    /// World.scheduleBlockUpdate while scheduledUpdatesAreImmediate: a position
    /// ticks once per world tick, and only when every chunk within eight blocks
    /// is loaded. Otherwise the block stays exactly as placed.
    pub(super) fn immediate_tick(&mut self, p: IVec3, id: u16) -> bool {
        let pos = self.world_pos(p);
        if self.immediate_ticks.contains(&(pos, id)) {
            return false;
        }
        if !self.neighborhood_loaded(p, 8) {
            return false;
        }
        self.immediate_ticks.insert((pos, id))
    }
    /// Springs and pillars tick their fluid themselves, which also ends immediate updates
    /// for the remaining features of this owner.
    pub(super) fn spring_tick(&mut self, p: IVec3, fluid: u16) {
        self.immediate_updates = true;
        self.flow(p, fluid);
        self.immediate_updates = false;
    }
    pub(super) fn has_neighbors(&self) -> bool {
        self.live_world.is_some() || self.generator.is_some()
    }
    pub(super) fn has_live_neighbors(&self) -> bool {
        self.live_world.is_some()
    }

    pub(super) fn already_populated(&self, dx: i32, dz: i32) -> bool {
        let tile = self.side / 2 + dx + (self.side / 2 + dz) * self.side;
        self.tile(tile as usize).terrain_populated()
    }

    #[inline]
    pub(super) fn locate(&self, p: IVec3) -> Option<(usize, usize, usize, usize)> {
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
        if let Some((id, _)) = self.overlay.get(overlay_key(i, x, y, z)) {
            return id;
        }
        self.tile(i).get_block(x, y, z)
    }
    pub(super) fn meta(&self, p: IVec3) -> u8 {
        self.locate(p).map_or(0, |(i, x, y, z)| {
            self.overlay.get(overlay_key(i, x, y, z)).map_or_else(
                || {
                    self.tile(i)
                        .section(y / 16)
                        .map_or(0, |s| s.get_meta(x, y % 16, z))
                },
                |(_, meta)| meta,
            )
        })
    }
    pub(super) fn neighborhood_loaded(&self, p: IVec3, radius: i32) -> bool {
        self.live_world.is_none_or(|world| {
            let pos = self.world_pos(p);
            ((pos.x - radius) >> 4..=(pos.x + radius) >> 4).all(|x| {
                ((pos.z - radius) >> 4..=(pos.z + radius) >> 4)
                    .all(|z| world.has_chunk(ChunkPos { x, z }) || self.touched(x, z))
            })
        })
    }
    /// Reading a missing chunk loads it in Java, so the rest of this owner counts it as loaded.
    fn touched(&self, x: i32, z: i32) -> bool {
        let half = self.side / 2;
        let (dx, dz) = (x - self.center.x + half, z - self.center.z + half);
        (0..self.side).contains(&dx)
            && (0..self.side).contains(&dz)
            && self.tiles[(dx + dz * self.side) as usize].get().is_some()
    }
    /// Store a block without callbacks and keep the sky column current.
    pub(super) fn write(&mut self, p: IVec3, id: u16, meta: u8) {
        if let Some((i, x, y, z)) = self.locate(p) {
            let key = overlay_key(i, x, y, z);
            if i == self.tiles.len() / 2 && self.live_world.is_none() {
                let before = self
                    .overlay
                    .get(key)
                    .map(|(id, _)| id)
                    .unwrap_or_else(|| self.tile(i).get_block(x, y, z));
                self.writes.push((x, y, z, before, id, meta));
            }
            self.overlay.insert(key, id, meta);
            let column = i * 256 + z * 16 + x;
            let height = self.column_height(column);
            if traits::has(id, traits::CASTS_SHADE) {
                if p.y >= height {
                    self.recalc_height(column, p.y + 1);
                }
            } else if p.y == height - 1 {
                self.recalc_height(column, height);
            }
        }
    }
    fn stored(&self, key: u32) -> u16 {
        self.overlay.get(key).map_or_else(
            || {
                self.tile((key >> 16) as usize).get_block(
                    (key & 15) as usize,
                    (key >> 8 & 255) as usize,
                    (key >> 4 & 15) as usize,
                )
            },
            |(id, _)| id,
        )
    }
    /// `Chunk.recalcHeight`. Worlds with a ceiling keep their generated height map.
    fn recalc_height(&mut self, column: usize, start: i32) {
        if !self.world_type.has_sky() {
            return;
        }
        let key = |y: i32| ((column as u32 >> 8) << 16) | (y as u32) << 8 | (column as u32 & 255);
        let old = self.column_height(column);
        let mut y = start;
        while y > 0 && !traits::has(self.stored(key(y - 1)), traits::CASTS_SHADE) {
            y -= 1;
        }
        if y == old {
            return;
        }
        self.heights[column] = y as i16;
        let at = self.sky_column(column);
        let mut saved = std::mem::replace(&mut self.sky.columns[at], [0; 256]);
        let uncovered = if y < old { 15 } else { 0 };
        saved[y.min(old) as usize..y.max(old).min(256) as usize].fill(uncovered);
        let mut light = 15u8;
        while y > 0 && light > 0 {
            y -= 1;
            light = light.saturating_sub(traits::light_block(self.stored(key(y))).max(1));
            saved[y as usize] = light;
        }
        self.sky.columns[at] = saved;
    }
    fn sky_key(&self, column: usize) -> (i32, i32) {
        let tile = self.tile_pos(column / 256);
        (
            tile.x.wrapping_mul(16) + (column & 15) as i32,
            tile.z.wrapping_mul(16) + (column >> 4 & 15) as i32,
        )
    }
    /// The saved light of a column, filled from its chunk on the first change.
    fn sky_column(&mut self, column: usize) -> usize {
        let key = self.sky_key(column);
        if let Some(&at) = self.sky.index.get(&key) {
            return at as usize;
        }
        let (x, z) = (column & 15, column >> 4 & 15);
        let tile = self.tile(column / 256);
        let mut saved = [0; 256];
        if self.generated_light(tile) {
            let mut light = 15u8;
            for y in (1..256).rev() {
                light = light.saturating_sub(traits::light_block(tile.get_block(x, y, z)));
                if light == 0 {
                    break;
                }
                saved[y] = light;
            }
        } else {
            for (y, light) in saved.iter_mut().enumerate() {
                *light = tile
                    .section(y / 16)
                    .map_or(15, |s| s.get_sky_light(x, y % 16, z));
            }
        }
        let at = self.sky.columns.len();
        self.sky.columns.push(saved);
        self.sky.index.insert(key, at as u32);
        at
    }
    /// Chunks from earlier ticks have finished their queued light updates.
    fn generated_light(&self, tile: &TileRef<'w>) -> bool {
        self.live_world.is_none() || self.sky.fresh.contains(&(tile.x_pos(), tile.z_pos()))
    }
    /// `World.getHeightValue`.
    pub(super) fn height(&self, x: i32, z: i32) -> i32 {
        self.locate(IVec3::new(x, 0, z))
            .map_or(0, |(i, x, _, z)| self.column_height(i * 256 + z * 16 + x))
    }
    /// The skylight at or above eight, or the visible-sky exception of `BlockLogicFlower.canStay`.
    pub(super) fn flower_light(&self, p: IVec3) -> bool {
        p.y >= self.height(p.x, p.z) || self.saved_sky(p) >= 8
    }
    /// `World.getSavedLightValue` for skylight, before the queued light updates run.
    pub(super) fn saved_sky(&self, p: IVec3) -> u8 {
        let Some((i, x, y, z)) = self.locate(p) else {
            return 0;
        };
        if !self.world_type.has_sky() {
            return 0;
        }
        if p.y >= self.column_height(i * 256 + z * 16 + x) {
            return 15;
        }
        let column = i * 256 + z * 16 + x;
        if let Some(&at) = self.sky.index.get(&self.sky_key(column)) {
            return self.sky.columns[at as usize][y];
        }
        let tile = self.tile(i);
        if !self.generated_light(tile) {
            return tile
                .section(y / 16)
                .map_or(15, |s| s.get_sky_light(x, y % 16, z));
        }
        // `Chunk.recalcHeightmapAndLightmap` charges nothing for transparent blocks.
        let mut light = 15u8;
        for y in (y..usize::from(tile.height_at(x, z).max(0) as u16)).rev() {
            light = light.saturating_sub(traits::light_block(tile.get_block(x, y, z)));
            if light == 0 {
                break;
            }
        }
        light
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
                let chunk = self.tile_pos(tile);
                IVec3::new(chunk.x * 16 + x as i32, y as i32, chunk.z * 16 + z as i32)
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
                let tile = self.tile(i);
                match tile.section(y / 16) {
                    Some(s) => Some(s.get_biome(x, y % 16, z)),
                    // Air-only sections are omitted; generated columns repeat one biome map.
                    None => tile.section(0).map(|s| s.get_biome(x, 0, z)),
                }
            })
            .unwrap_or(PLAINS)
    }
    /// Run the decorator of the owner chunk selected by `origin` and `x_pos`/`z_pos`.
    fn populate_current(&mut self, seed: i64, height: usize, noise: &Density) {
        if self.world_type.is_skyblock() {
            skyblock::populate(self);
        } else if self.world_type.is_nether() {
            nether::populate(self, seed, noise);
        } else {
            populate_owner(self, seed, height, noise);
            snow(self);
        }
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
                self.populate_current(seed, height, noise);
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
        owner: ChunkPos,
        world: &'w crate::World,
        random: &mut JavaRandom,
        immediate_ticks: &mut rustc_hash::FxHashSet<(crate::BlockPos, u16)>,
        sky: &mut SavedSky,
    ) -> Population {
        let tiles: [TileRef<'w>; 9] = std::array::from_fn(|i| {
            let p = ChunkPos {
                x: owner.x + i as i32 % 3 - 1,
                z: owner.z + i as i32 / 3 - 1,
            };
            TileRef::Loaded(
                world
                    .loaded_chunk(p)
                    .expect("3x3 loaded owner neighborhood"),
            )
        });
        let mut area = Self::from_tile_refs(owner, tiles);
        let generator = &world.generator;
        area.live_world = Some(world);
        area.world_type = generator.world_type;
        area.generator = Some(generator.clone());
        area.origin = IVec3::new(16, 0, 16);
        area.x_pos = area.center.x;
        area.z_pos = area.center.z;
        area.expand();
        area.callback_rng = random.clone();
        area.immediate_ticks = std::mem::take(immediate_ticks);
        area.sky = std::mem::take(sky);
        let noise = generator.tree_density();
        let height = generator.world_type.height();
        area.populate_current(generator.seed, height, noise);
        let positions: Vec<_> = (0..area.tiles.len()).map(|i| area.tile_pos(i)).collect();
        *random = area.callback_rng;
        *immediate_ticks = std::mem::take(&mut area.immediate_ticks);
        *sky = std::mem::take(&mut area.sky);
        let blocks = area
            .overlay
            .iter()
            .map(|(key, id, meta)| {
                let chunk = positions[(key >> 16) as usize];
                let pos = crate::BlockPos {
                    x: chunk.x * 16 + (key as i32 & 15),
                    y: ((key >> 8) & 255) as i32,
                    z: chunk.z * 16 + ((key as i32 >> 4) & 15),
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
    pub(super) fn for_growth(world: &'w crate::World, p: crate::BlockPos) -> Option<(Self, IVec3)> {
        let owner = p.chunk();
        let mut chunks = Vec::with_capacity(9);
        for z in -1..=1 {
            for x in -1..=1 {
                chunks.push(TileRef::Loaded(world.loaded_chunk(ChunkPos {
                    x: owner.x + x,
                    z: owner.z + z,
                })?));
            }
        }
        let mut area = Self::from_tile_refs(owner, chunks.try_into().ok()?);
        area.world_type = world.generator.world_type;
        area.sapling_growth = true;
        area.origin = IVec3::new(8, 0, 8);
        area.x_pos = owner.x;
        area.z_pos = owner.z;
        Some((area, IVec3::new(8 + (p.x & 15), p.y, 8 + (p.z & 15))))
    }
    pub(super) fn into_growth_changes(self) -> Vec<(crate::BlockPos, u16, u8)> {
        let positions: Vec<_> = (0..self.tiles.len()).map(|i| self.tile_pos(i)).collect();
        // Ascending keys: by chunk, then height, Z and X.
        self.overlay
            .iter()
            .map(|(key, id, meta)| {
                let chunk = positions[(key >> 16) as usize];
                (
                    crate::BlockPos {
                        x: chunk.x * 16 + (key as i32 & 15),
                        y: (key >> 8 & 255) as i32,
                        z: chunk.z * 16 + (key as i32 >> 4 & 15),
                    },
                    id,
                    meta,
                )
            })
            .collect()
    }
}

#[test]
fn generated_chest_positions_facing_and_slots() {
    use crate::containers::Container;
    {
        // Edits keep their last value and iterate in key order, also after the view grows.
        let mut overlay = Overlay::new(9);
        let mut expected = std::collections::BTreeMap::new();
        let mut rng = JavaRandom::new(7);
        for i in 0..4000 {
            let mut next = |bound| rng.next_int_bounded(bound) as usize;
            let key = overlay_key(next(9), next(16), next(256), next(16));
            // Air is a written cell too.
            let value = ((i % 5) as u16 * 0x0fff, next(256) as u8);
            assert_eq!(overlay.get(key), expected.get(&key).copied());
            overlay.insert(key, value.0, value.1);
            expected.insert(key, value);
        }
        let grown = |tile: usize| 6 + tile % 3 + 5 * (tile / 3);
        for grow in [false, true] {
            if grow {
                overlay.remap(25, grown);
                expected = expected
                    .into_iter()
                    .map(|(k, v)| ((grown(k as usize >> 16) as u32) << 16 | k & 0xffff, v))
                    .collect();
            }
            let edits = expected.iter().map(|(&key, &(id, meta))| (key, id, meta));
            assert!(overlay.iter().eq(edits), "grown={grow}");
        }
    }
    // BTA 8.0.1 WorldFeatureDungeon.place and WorldFeatureLabyrinth.generateDungeon
    // in a stone chamber centered on (8,32,8), with a two-high east opening for the former.
    for (lab, seed, expected) in [
        (
            false,
            0,
            vec!["7 32 5 2 0=16424x4/0 5=16480x1/0 13=230x3/0 15=16425x1/0 25=16457x1/0"],
        ),
        (
            false,
            1,
            vec![
                "10 32 10 0 1=16425x1/0 11=16425x1/0 12=16415x4/0 13=16480x4/0 15=16417x1/0 16=16459x2/0 19=230x4/0 22=16415x2/0",
                "11 32 9 3 0=16424x1/0 1=18389x1/0 8=16415x4/0 11=16459x2/0 17=16424x4/0 20=16562x1/0 24=16393x1/0",
            ],
        ),
        (
            true,
            0,
            vec![
                "5 31 6 1 6=16394x2/0 7=16394x2/0 10=230x4/0 13=16388x1/0 15=16432x1/119 16=16392x2/0",
            ],
        ),
        (
            true,
            3,
            vec!["7 31 5 2 6=16499x1/0 11=16417x7/0 14=16388x1/0 24=230x2/0 25=16433x1/144"],
        ),
    ] {
        let mut area = Area::new(std::array::from_fn(|_| Arc::new(ChunkData::default())));
        area.origin = IVec3::new(16, 0, 16);
        for x in 2..=14 {
            for z in 2..=14 {
                for y in 26..=37 {
                    if lab || !((11..=12).contains(&x) && z == 8 && (32..=33).contains(&y)) {
                        area.write(IVec3::new(x, y, z), STONE, 0);
                    }
                }
            }
        }
        let p = IVec3::new(8, 32, 8);
        let mut rng = JavaRandom::new(seed);
        if lab {
            labyrinth::test_dungeon(&mut area, &mut rng, p);
        } else {
            dungeon::place(&mut area, &mut rng, p, 10, 11);
        }
        let mut actual = vec![];
        for (q, id, tag) in &area.tile_entities {
            if *id != CHEST_PLANKS_OAK {
                continue;
            }
            assert_eq!(area.block(*q), *id);
            let Some(Container::Chest(slots)) = Container::decode(tag) else {
                panic!("invalid chest")
            };
            let mut row = format!("{} {} {} {}", q.x, q.y, q.z, area.meta(*q));
            for (i, s) in slots.iter().enumerate() {
                if let Some(s) = s {
                    use std::fmt::Write;
                    write!(row, " {i}={}x{}/{}", s.id, s.count, s.meta).unwrap();
                }
            }
            actual.push(row);
        }
        actual.sort();
        assert_eq!(actual, expected, "labyrinth={lab} seed={seed}");
    }
}
