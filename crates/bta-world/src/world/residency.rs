//! Chunk loading, generation, unloading, and save-before-eviction residency.

use super::*;

impl World {
    pub fn ensure_chunk(&mut self, p: ChunkPos) -> io::Result<()> {
        self.ensure_chunks([p])
    }
    /// Prepare missing chunks independently, then publish them in coordinate order.
    pub fn ensure_chunks(
        &mut self,
        positions: impl IntoIterator<Item = ChunkPos>,
    ) -> io::Result<()> {
        use rayon::prelude::*;
        let missing: BTreeSet<_> = positions
            .into_iter()
            .filter(|p| !self.chunks.contains_key(p))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        if missing.len() == 1 {
            let p = *missing.first().unwrap();
            let (c, changed) =
                Self::prepare(self.storage.as_ref(), &self.generator, &self.blocks, p)?;
            self.insert_chunk(c, changed);
            return Ok(());
        }
        for &p in &missing {
            if p.x.checked_mul(16).is_none() || p.z.checked_mul(16).is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "chunk exceeds block coordinate range",
                ));
            }
        }
        let mut loaded_map = FxHashMap::default();
        if let Some(storage) = self.storage.as_ref() {
            let missing_vec: Vec<ChunkPos> = missing.iter().copied().collect();
            for (p, c, no_height_map, relocated) in storage.load_chunks_batch(&missing_vec)? {
                loaded_map.insert(p, (c, no_height_map, relocated));
            }
        }
        let generator = &self.generator;
        let block_table = &self.blocks;
        let work: Vec<_> = missing
            .into_iter()
            .map(|p| {
                let saved = loaded_map.remove(&p);
                (p, saved)
            })
            .collect();
        let mut chunks: Vec<(ChunkData, bool)> = work
            .into_par_iter()
            .map(|(p, saved)| {
                if let Some((c, no_height_map, relocated)) = saved {
                    Ok(Self::finish_saved(
                        c,
                        no_height_map,
                        relocated,
                        generator,
                        block_table,
                    ))
                } else {
                    Ok(Self::generate_new(generator, block_table, p))
                }
            })
            .collect::<io::Result<_>>()?;
        chunks.sort_unstable_by_key(|(c, _)| (c.x_pos, c.z_pos));
        for (c, changed) in chunks {
            self.insert_chunk(c, changed);
        }
        Ok(())
    }
    /// Load or generate and populate a chunk. This can run on a worker thread.
    /// Insert the result with `dirty = true` to persist it on the next save.
    pub fn prepare_chunk_data(
        storage: Option<&WorldStorage>,
        generator: &WorldGenerator,
        block_table: &BlockTable,
        pos: ChunkPos,
    ) -> io::Result<ChunkData> {
        Self::prepare(storage, generator, block_table, pos).map(|(data, _)| data)
    }
    /// Like [`Self::prepare_chunk_data`], also returning whether the chunk is newly
    /// generated or repaired and therefore needs to be persisted (`dirty = true`).
    pub fn prepare_chunk_for_insert(
        storage: Option<&WorldStorage>,
        generator: &WorldGenerator,
        block_table: &BlockTable,
        pos: ChunkPos,
    ) -> io::Result<(ChunkData, bool)> {
        Self::prepare(storage, generator, block_table, pos)
    }
    fn finish_saved(
        mut c: ChunkData,
        no_height_map: bool,
        relocated: bool,
        generator: &WorldGenerator,
        block_table: &BlockTable,
    ) -> (ChunkData, bool) {
        if no_height_map {
            recalc_height_and_sky_light(&mut c, block_table, generator.world_type.has_ceiling());
        }
        let repaired = import::repair_chunk(&mut c, generator);
        let dirty = no_height_map || relocated || repaired;
        if generator.world_type.streamed_population() {
            return (c, dirty);
        }
        let populated = c.terrain_populated;
        generator.decorate_with_table(&mut c, block_table);
        // `insert_chunk` finishes a new population with the world's weather.
        c.terrain_populated = populated;
        (c, dirty || !populated)
    }
    fn generate_new(
        generator: &WorldGenerator,
        block_table: &BlockTable,
        pos: ChunkPos,
    ) -> (ChunkData, bool) {
        if generator.world_type.streamed_population() {
            return (generator.generate(pos.x, pos.z), true);
        }
        let mut c = generator.generate_unlit(pos.x, pos.z);
        generator.decorate_with_table(&mut c, block_table);
        c.terrain_populated = false;
        (c, true)
    }
    fn prepare(
        storage: Option<&WorldStorage>,
        generator: &WorldGenerator,
        block_table: &BlockTable,
        pos: ChunkPos,
    ) -> io::Result<(ChunkData, bool)> {
        if pos.x.checked_mul(16).is_none() || pos.z.checked_mul(16).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "chunk exceeds block coordinate range",
            ));
        }
        if let Some(storage) = storage
            && let Some((c, no_height_map, relocated)) = storage.load_chunk_checked(pos)?
        {
            return Ok(Self::finish_saved(
                c,
                no_height_map,
                relocated,
                generator,
                block_table,
            ));
        }
        Ok(Self::generate_new(generator, block_table, pos))
    }
    pub(crate) fn load_entities(&mut self, entities: &mut crate::entities::Entities) {
        if self.unloaded_entity_chunks.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.unloaded_entity_chunks);
        pending.sort_unstable();
        for p in pending {
            let Some(c) = self.chunks.get_mut(&p) else {
                continue;
            };
            if c.entities_loaded {
                continue;
            }
            let mut resident = Vec::new();
            c.meta.entities.retain(|t| {
                if entities.load(t) {
                    resident.push(t.clone());
                    false
                } else {
                    true
                }
            });
            c.resident_entities.extend(resident);
            c.entities_loaded = true;
        }
    }
    pub(crate) fn store_entities(&mut self, mut records: BTreeMap<ChunkPos, Vec<Tag>>) {
        for (&p, c) in &mut self.chunks {
            c.store_entities(records.remove(&p).unwrap_or_default());
        }
    }
    /// When enabled, `unload_chunks` hands dirty evicted chunks to the storage
    /// background writer instead of blocking the render thread on file writes.
    /// `load_chunk`, `save_dirty_chunks` and `Drop` keep reads and saves consistent.
    pub fn set_async_eviction(&mut self, enabled: bool) {
        self.async_eviction = enabled;
    }
    /// Save and remove every chunk rejected by `keep`. Returns all section
    /// coordinates of evicted chunks so consumers can release their meshes.
    pub fn unload_chunks<F: FnMut(ChunkPos) -> bool>(
        &mut self,
        keep: F,
    ) -> io::Result<Vec<SectionPos>> {
        self.unload(keep, None)
    }
    pub(crate) fn unload(
        &mut self,
        mut keep: impl FnMut(ChunkPos) -> bool,
        mut entities: Option<BTreeMap<ChunkPos, Vec<Tag>>>,
    ) -> io::Result<Vec<SectionPos>> {
        let removed: BTreeSet<_> = self.loaded_chunks().filter(|&p| !keep(p)).collect();
        if removed.is_empty() {
            return Ok(Vec::new());
        }
        // Persist changes to resident entities in kept chunks as well, since an
        // active entity may have moved from a kept chunk into an evicted one.
        let chunks = self
            .chunks
            .iter()
            .filter(|(p, _)| entities.is_some() || removed.contains(p));
        if let Err(e) = self.save_chunk_set(
            chunks.map(|(_, c)| c),
            entities.as_ref(),
            |p| removed.contains(&p),
            self.async_eviction,
        ) {
            // A preceding region may have committed before another failed.
            if self.storage.is_some() {
                for (p, c) in &mut self.chunks {
                    if entities.is_some() || removed.contains(p) {
                        c.dirty = true;
                    }
                }
            }
            return Err(e);
        }
        let mut bordering = BTreeSet::new();
        let mut unloaded = Vec::with_capacity(removed.len() * 16);
        for p in &removed {
            self.chunks.remove(p);
            self.removed_chunks += 1;
            self.tile_entity_chunks.remove(p);
            self.pending_population_set.remove(p);
            self.count_near(*p, -1);
            for y in 0..16 {
                let section = SectionPos { x: p.x, y, z: p.z };
                self.dirty.remove(&section);
                unloaded.push(section);
            }
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let neighbor = ChunkPos {
                        x: p.x + dx,
                        z: p.z + dz,
                    };
                    if !removed.contains(&neighbor) && self.chunks.contains_key(&neighbor) {
                        bordering.insert(neighbor);
                    }
                }
            }
        }
        if let Some(records) = &mut entities {
            for (p, c) in &mut self.chunks {
                if c.resident_entities != records.get(p).map(Vec::as_slice).unwrap_or_default() {
                    c.resident_entities = records.remove(p).unwrap_or_default();
                    // This chunk's terrain was included with the changed records.
                    c.dirty = false;
                }
            }
        }
        self.triggers.retain(|p| !removed.contains(&p.chunk()));
        self.furnaces.retain(|p| !removed.contains(&p.chunk()));
        self.jar_ticks.retain(|p, _| !removed.contains(&p.chunk()));
        self.spawner_yaw
            .retain(|p, _| !removed.contains(&p.chunk()));
        self.vents.retain(|p| !removed.contains(&p.chunk()));
        self.changed.retain(|p| !removed.contains(&p.chunk()));
        for p in bordering {
            for y in 0..16 {
                self.invalidate(SectionPos { x: p.x, y, z: p.z });
            }
        }
        Ok(unloaded)
    }
    pub fn chunk_data(&self, p: ChunkPos) -> Option<ChunkData> {
        self.chunks.get(&p).map(|c| c.encode(&c.resident_entities))
    }
    pub fn loaded_chunks(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.chunks.keys().copied()
    }
    pub fn undecorated_chunk_count(&self) -> usize {
        self.chunks
            .values()
            .filter(|chunk| !chunk.meta.terrain_populated)
            .count()
    }

    /// Mark every section of every loaded chunk for remeshing (a renderer was
    /// recreated, e.g. after an asset pack reload).
    pub fn invalidate_all_sections(&mut self) {
        let loaded: Vec<ChunkPos> = self.chunks.keys().copied().collect();
        for p in loaded {
            for y in 0..16 {
                self.invalidate(SectionPos { x: p.x, y, z: p.z });
            }
        }
    }
    /// World.tick clears the positions already updated immediately during population.
    pub(crate) fn begin_population_tick(&mut self) {
        self.population_ticks.clear();
        self.population_sky.clear();
    }
    /// Keeps `Loaded::near` current after the column at `p` came or went.
    fn count_near(&mut self, p: ChunkPos, change: i8) {
        let mut near = 0;
        for x in p.x - 2..=p.x + 2 {
            for z in p.z - 2..=p.z + 2 {
                if let Some(c) = self.chunks.get_mut(&ChunkPos { x, z }) {
                    near += 1;
                    if x != p.x || z != p.z {
                        c.near = c.near.wrapping_add_signed(change);
                    }
                }
            }
        }
        if let Some(c) = self.chunks.get_mut(&p) {
            c.near = near;
        }
    }
    /// Whether every column within 32 blocks of anything in `p` is loaded.
    pub(crate) fn surrounded(&self, p: ChunkPos) -> bool {
        self.chunks.get(&p).is_some_and(|c| c.near == 25)
    }
    pub fn has_chunk(&self, p: ChunkPos) -> bool {
        self.chunks.contains_key(&p)
    }
    /// How many chunks have been evicted. While it is unchanged, loaded chunks stay loaded.
    pub fn removed_chunks(&self) -> u64 {
        self.removed_chunks
    }
    /// `ChunkProviderThreaded.chunkExists` followed by `provideChunk`: load each
    /// listed chunk that is resident or saved, without generating missing ones.
    /// Returns the positions that are resident afterwards.
    pub(crate) fn load_existing_chunks(
        &mut self,
        positions: impl IntoIterator<Item = ChunkPos>,
    ) -> io::Result<Vec<ChunkPos>> {
        use rayon::prelude::*;
        let mut requested = Vec::new();
        let mut missing = Vec::new();
        let mut seen_missing = FxHashSet::default();
        for p in positions {
            requested.push(p);
            if !self.chunks.contains_key(&p) && seen_missing.insert(p) {
                missing.push(p);
            }
        }
        if !missing.is_empty()
            && let Some(storage) = self.storage.as_ref()
        {
            let loaded = storage.load_chunks_batch(&missing)?;
            let generator = &self.generator;
            let block_table = &self.blocks;
            let mut prepared: Vec<(ChunkData, bool)> = if loaded.len() <= 1 {
                loaded
                    .into_iter()
                    .map(|(_, c, no_hm, relocated)| {
                        Self::finish_saved(c, no_hm, relocated, generator, block_table)
                    })
                    .collect()
            } else {
                loaded
                    .into_par_iter()
                    .map(|(_, c, no_hm, relocated)| {
                        Self::finish_saved(c, no_hm, relocated, generator, block_table)
                    })
                    .collect()
            };
            prepared.sort_unstable_by_key(|(c, _)| (c.x_pos, c.z_pos));
            for (c, dirty) in prepared {
                self.insert_chunk(c, dirty);
            }
        }
        Ok(requested
            .into_iter()
            .filter(|p| self.chunks.contains_key(p))
            .collect())
    }
    /// `TilePos.inBounds` for a loaded column.
    pub fn contains(&self, p: BlockPos) -> bool {
        let limit = super::MAX_BLOCK.unsigned_abs();
        (0..256).contains(&p.y)
            && p.x.unsigned_abs() <= limit
            && p.z.unsigned_abs() <= limit
            && self.chunks.contains_key(&p.chunk())
    }
    pub fn insert_chunk(&mut self, c: ChunkData, dirty: bool) {
        self.insert_chunk_inner(c, dirty, false);
    }

    /// Like [`Self::insert_chunk`], but queues ready 3x3 decoration owners so live
    /// streaming can spread population work across frames via [`Self::populate_step`].
    pub fn insert_chunk_streaming(&mut self, c: ChunkData, dirty: bool) {
        self.insert_chunk_inner(c, dirty, true);
    }

    fn insert_chunk_inner(&mut self, mut c: ChunkData, mut dirty: bool, defer_population: bool) {
        let p = ChunkPos {
            x: c.x_pos,
            z: c.z_pos,
        };
        if self.chunks.contains_key(&p) {
            return;
        }
        if let Some(spill) = self.population_spill.remove(&p) {
            apply_spill(&mut c, &spill);
            // These are new placements from a neighboring decorator, just
            // like the ones applied directly by commit_population.
            for &(pos, id, _) in &spill.blocks {
                if matches!(
                    id,
                    crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_LAVA_FLOWING
                ) {
                    let (x, _, z) = coords(pos);
                    if c.get_block(x, pos.y as usize, z) == id {
                        self.changed.insert(pos);
                    }
                }
            }
            lighting::solve_chunk_lighting(
                &mut c,
                &self.blocks,
                self.generator.world_type.has_sky(),
            );
            dirty = true;
        }
        self.population_sky.fresh.insert((p.x, p.z));
        self.publish_chunk(c, dirty);
        if !self.generator.world_type.streamed_population() {
            let loaded = self.chunks.get_mut(&p);
            if let Some(loaded) = loaded.filter(|c| !c.meta.terrain_populated) {
                loaded.meta.terrain_populated = true;
                self.settle_weather(p);
            }
            return;
        }
        for dz in -1..=1 {
            for dx in -1..=1 {
                let owner = ChunkPos {
                    x: p.x + dx,
                    z: p.z + dz,
                };
                if self
                    .chunks
                    .get(&owner)
                    .is_some_and(|c| !c.meta.terrain_populated)
                {
                    if defer_population {
                        if self.pending_population_set.insert(owner) {
                            self.pending_population.push_back(owner);
                        }
                    } else {
                        self.try_populate_owner(owner);
                    }
                }
            }
        }
    }

    /// Populate queued decoration owners up to a wall-clock deadline (always runs
    /// at most one owner if the deadline is already exceeded, when `at_least_one` is true).
    pub fn populate_step(&mut self, deadline: std::time::Instant, at_least_one: bool) -> usize {
        let mut done = 0;
        while let Some(owner) = self.pending_population.pop_front() {
            if !self.pending_population_set.remove(&owner) {
                continue;
            }
            if !self
                .chunks
                .get(&owner)
                .is_some_and(|c| !c.meta.terrain_populated)
            {
                continue;
            }
            if self.try_populate_owner(owner) {
                done += 1;
                if std::time::Instant::now() >= deadline && (!at_least_one || done > 0) {
                    break;
                }
            }
        }
        done
    }

    /// Drain all deferred decoration owners synchronously (used by headless flush).
    pub fn drain_pending_population(&mut self) {
        while let Some(owner) = self.pending_population.pop_front() {
            if self.pending_population_set.remove(&owner)
                && self
                    .chunks
                    .get(&owner)
                    .is_some_and(|c| !c.meta.terrain_populated)
            {
                self.try_populate_owner(owner);
            }
        }
    }

    /// A chunk as a decorating owner sees it, or `None` for pristine terrain. Java loads
    /// chunks beyond the population window on first access.
    pub(crate) fn population_snapshot(&self, p: ChunkPos) -> Option<ChunkData> {
        if let Some(chunk) = self.chunks.get(&p) {
            return Some(chunk.encode(&[]));
        }
        let stored = self
            .storage
            .as_ref()
            .and_then(|storage| storage.load_chunk_checked(p).ok().flatten());
        let spill = self.population_spill.get(&p);
        let mut c = match stored {
            Some((c, _, _)) => c,
            None if spill.is_some() => self.generator.generate_unlit(p.x, p.z),
            None => return None,
        };
        if let Some(spill) = spill {
            apply_spill(&mut c, spill);
        }
        Some(c)
    }

    fn try_populate_owner(&mut self, owner: ChunkPos) -> bool {
        for dz in -1..=1 {
            for dx in -1..=1 {
                let p = ChunkPos {
                    x: owner.x + dx,
                    z: owner.z + dz,
                };
                if !self.chunks.contains_key(&p) {
                    return false;
                }
            }
        }
        let mut rng = self.population_rng.clone();
        let mut ticks = std::mem::take(&mut self.population_ticks);
        let mut sky = std::mem::take(&mut self.population_sky);
        let updated =
            crate::worldgen::decorator::loaded_owner(owner, self, &mut rng, &mut ticks, &mut sky);
        self.population_sky = sky;
        self.population_rng = rng;
        self.population_ticks = ticks;
        self.commit_population(owner, updated);
        true
    }

    fn commit_population(
        &mut self,
        owner: ChunkPos,
        updates: crate::worldgen::decorator::Population,
    ) {
        let mut relight = BTreeSet::new();
        let mut remove_tiles = FxHashSet::default();
        // Decoration returns all edits of a section together.
        for edits in updates
            .blocks
            .chunk_by(|a, b| a.0.section() == b.0.section())
        {
            if edits.iter().all(|&(pos, ..)| self.contains(pos)) {
                self.commit_section(edits, &mut relight, &mut remove_tiles);
                continue;
            }
            // The coordinate limit can cut through a loaded chunk.
            for edit in edits {
                if self.contains(edit.0) {
                    let edit = std::slice::from_ref(edit);
                    self.commit_section(edit, &mut relight, &mut remove_tiles);
                } else {
                    let spill = self.population_spill.entry(edit.0.chunk()).or_default();
                    spill.blocks.push(*edit);
                }
            }
        }
        for p in remove_tiles
            .iter()
            .map(|p| p.chunk())
            .collect::<BTreeSet<_>>()
        {
            let tiles = &mut self.chunks.get_mut(&p).unwrap().meta.tile_entities;
            tiles.retain(|tag| {
                !containers::position(tag).is_some_and(|p| remove_tiles.contains(&p))
            });
            if tiles.is_empty() {
                self.tile_entity_chunks.remove(&p);
            }
        }
        for (p, id, tile) in updates.tiles {
            if !self.contains(p) {
                self.population_spill
                    .entry(p.chunk())
                    .or_default()
                    .tiles
                    .push((p, id, tile));
            } else if self.block(p) == id {
                self.restore_tile(p, tile);
                if matches!(id, 600..=601 | 640 | 660..=663 | 670..=671 | 900) {
                    self.furnaces.insert(p);
                }
            }
        }
        for &p in &relight {
            let loaded = self.chunks.get_mut(&p).unwrap();
            let (height_map, average_block_height, changed_mask) =
                lighting::solve_loaded_lighting(&mut loaded.sections, &self.blocks, loaded.has_sky);
            loaded.height = Arc::new(height_map);
            loaded.meta.average_block_height = average_block_height;
            for y in 0..16i32 {
                if changed_mask & (1 << y) != 0 {
                    for dz in -1..=1 {
                        for dx in -1..=1 {
                            for dy in -1..=1 {
                                self.invalidate(SectionPos {
                                    x: p.x + dx,
                                    y: y + dy,
                                    z: p.z + dz,
                                });
                            }
                        }
                    }
                }
            }
        }
        let seeds: Vec<_> = relight
            .into_iter()
            .flat_map(|p| self.seam_seeds(p))
            .collect();
        lighting::relax(self, seeds);
        let kind = self.generator.world_type;
        let spawned = if !kind.is_nether() && !kind.is_skyblock() {
            crate::entities::populate_animals_loaded(
                &self.chunks[&owner],
                crate::worldgen::feature_seed(self.generator.seed, owner.x, owner.z),
            )
        } else {
            Vec::new()
        };
        let loaded = self.chunks.get_mut(&owner).unwrap();
        if !spawned.is_empty() {
            loaded.meta.entities.extend(spawned);
            loaded.entities_loaded = false;
            self.unloaded_entity_chunks.push(owner);
        }
        loaded.meta.terrain_populated = true;
        loaded.dirty = true;
        self.settle_weather(owner);
    }

    /// Store decoration's edits of one loaded section, looking the section up once.
    fn commit_section(
        &mut self,
        edits: &[(BlockPos, u16, u8)],
        relight: &mut BTreeSet<ChunkPos>,
        remove_tiles: &mut FxHashSet<BlockPos>,
    ) {
        let Some(&(first, ..)) = edits
            .iter()
            .find(|&&(pos, id, meta)| self.block(pos) != id || self.meta(pos) != meta)
        else {
            return;
        };
        let at = first.section();
        let tracked = |set: &BTreeSet<BlockPos>| {
            let corner = |x, end| BlockPos { x, y: end, z: end };
            set.range(corner(at.x * 16, i32::MIN)..=corner(at.x * 16 + 15, i32::MAX))
                .any(|p| p.section() == at)
        };
        let (triggers, furnaces) = (tracked(&self.triggers), tracked(&self.furnaces));
        self.edit_section(first);
        let c = self.chunks.get_mut(&chunk(at)).unwrap();
        let has_tiles = !c.meta.tile_entities.is_empty();
        let section = Arc::make_mut(c.sections[at.y as usize].as_mut().unwrap());
        // One block for each combination of section faces that an edit touches.
        let mut borders = [None; 27];
        for &(pos, id, meta) in edits {
            let (x, y, z) = coords(pos);
            let old = section.get_block(x, y, z) & 0x3fff;
            if old == id && section.get_meta(x, y, z) == meta {
                continue;
            }
            section.set_block(x, y, z, id);
            section.set_meta(x, y, z, meta);
            let side = |v: usize| usize::from(v == 0) + 2 * usize::from(v == 15);
            borders[side(x) + 3 * side(y) + 9 * side(z)] = Some(pos);
            if old == id {
                continue;
            }
            c.ticking |=
                u16::from(crate::sim::farming::has_random_tick(id & 0x3fff)) << (pos.y >> 4);
            if self.blocks.light_block(old) != self.blocks.light_block(id)
                || self.blocks.light_emission(old) != self.blocks.light_emission(id)
            {
                relight.insert(chunk(at));
            }
            if matches!(id, 270 | 272 | 460 | 461 | 630 | 700) {
                self.changed.insert(pos);
            }
            if crate::redstone::plate(id) || matches!(id, 500 | 501 | 512 | 542) {
                self.triggers.insert(pos);
            } else if triggers {
                self.triggers.remove(&pos);
            }
            if furnaces {
                self.furnaces.remove(&pos);
            }
            if id == crate::ids::THERMAL_VENT {
                self.vents.insert(pos);
            } else if old == crate::ids::THERMAL_VENT {
                self.vents.remove(&pos);
                self.owned_vents.remove(&pos);
            }
            if has_tiles {
                remove_tiles.insert(pos);
            }
        }
        for pos in borders.into_iter().flatten() {
            self.invalidate_block_neighbors(pos);
        }
    }

    /// WEATHER-02: `ChunkProviderThreaded.decorate` ends with the weather's effect.
    fn settle_weather(&mut self, p: ChunkPos) {
        if let Some(weather) = self.load_weather {
            weather.settle(self, p);
        }
    }

    fn publish_chunk(&mut self, mut c: ChunkData, mut dirty: bool) {
        let p = ChunkPos {
            x: c.x_pos,
            z: c.z_pos,
        };
        if self.chunks.contains_key(&p)
            || p.x.checked_mul(16).is_none()
            || p.z.checked_mul(16).is_none()
        {
            return;
        }
        dirty |= migrate_legacy_note_tiles(&mut c);
        for tile in &mut c.tile_entities {
            self.blocks.load_trommel(tile);
        }
        // ChunkDecoratorDebug places flowing blocks through onPlacedByWorld.
        // Only a fresh grid gets placement ticks, never a saved row on reload.
        let new_grid = self.generator.world_type == WorldType::Debug && !c.terrain_populated;
        let mut ticking = 0u16;
        for (section_y, sec) in c.sections.iter().enumerate() {
            let Some(sec) = sec else { continue };
            for (i, &block) in sec.blocks.iter().enumerate() {
                let id = block & 0x3fff;
                ticking |= u16::from(crate::sim::farming::has_random_tick(id)) << section_y;
                // Chunk.getTileEntity can recreate missing vent tiles. Index the
                // block itself for animation, including older saves without a tag.
                if id == crate::ids::THERMAL_VENT {
                    self.vents.insert(BlockPos {
                        x: p.x * 16 + (i as i32 & 15),
                        y: section_y as i32 * 16 + (i as i32 >> 8),
                        z: p.z * 16 + (i as i32 >> 4 & 15),
                    });
                }
                if crate::redstone::plate(block) || matches!(block, 500 | 501 | 512 | 542) {
                    self.triggers.insert(BlockPos {
                        x: p.x * 16 + (i as i32 & 15),
                        y: section_y as i32 * 16 + (i as i32 >> 8),
                        z: p.z * 16 + (i as i32 >> 4 & 15),
                    });
                }
                // ChunkSection.onLoad calls onChunkLoad, which is a no-op
                // for flowing fluids and repeaters. Loading is not a placement event.
                if matches!(block, 460 | 461 | 630 | 700)
                    || (new_grid
                        && matches!(
                            id,
                            crate::ids::FLUID_WATER_FLOWING
                                | crate::ids::FLUID_LAVA_FLOWING
                                | crate::ids::FLUID_ACID_FLOWING
                        ))
                    || (crate::block_props::is_button(id) && sec.data[i] & 8 != 0)
                {
                    self.changed.insert(BlockPos {
                        x: p.x * 16 + (i as i32 & 15),
                        y: section_y as i32 * 16 + (i as i32 >> 8),
                        z: p.z * 16 + (i as i32 >> 4 & 15),
                    });
                }
            }
        }
        let sections = std::mem::take(&mut c.sections).map(|s| s.map(Arc::from));
        let has_unloaded_entities = !c.entities.is_empty();
        let has_tile_entities = !c.tile_entities.is_empty();
        let loaded = Loaded {
            near: 0,
            ticking,
            spawn_biome: None,
            has_sky: self.generator.world_type.has_sky(),
            resident_entities: vec![],
            entities_loaded: !has_unloaded_entities,
            height: Arc::new(c.height_map),
            temperature: Arc::new(c.temperature_map),
            humidity: Arc::new(c.humidity_map),
            biomes: Arc::new(c.biome_registry.clone()),
            meta: c,
            sections,
            dirty,
            revision: [0; 16],
        };
        if has_unloaded_entities {
            self.unloaded_entity_chunks.push(p);
        }
        if has_tile_entities {
            self.tile_entity_chunks.insert(p);
        } else {
            self.tile_entity_chunks.remove(&p);
        }
        match self.chunks.insert(p, loaded) {
            Some(old) => self.chunks.get_mut(&p).unwrap().near = old.near,
            None => self.count_near(p, 1),
        }
        for dz in -1..=1 {
            for dx in -1..=1 {
                let q = ChunkPos {
                    x: p.x + dx,
                    z: p.z + dz,
                };
                let Some(present) = self
                    .chunks
                    .get(&q)
                    .map(|c| c.sections.each_ref().map(Option::is_some))
                else {
                    continue;
                };
                for (y, has_sec) in present.into_iter().enumerate() {
                    if has_sec {
                        self.invalidate(SectionPos {
                            x: q.x,
                            y: y as i32,
                            z: q.z,
                        });
                    }
                }
            }
        }
        let local = &self.chunks[&p];
        self.furnaces.extend(
            local
                .meta
                .tile_entities
                .iter()
                .filter(|t| {
                    matches!(
                        t.get_string("id"),
                        Some(
                            "minecraft:furnace"
                                | "minecraft:mesh"
                                | "minecraft:mesh_gold"
                                | "MeshGold"
                                | "minecraft:piston_moving"
                                | "Piston"
                                | "Furnace"
                                | "minecraft:furnace_blast"
                                | "minecraft:trommel"
                                | "minecraft:jar_butterfly"
                                | "minecraft:mob_spawner"
                                | "MobSpawner"
                                | "minecraft:basket"
                        )
                    )
                })
                .filter_map(containers::position)
                .filter(|b| {
                    b.chunk() == p
                        && (0..256).contains(&b.y)
                        && matches!(
                            local.block((b.x & 15) as usize, b.y as usize, (b.z & 15) as usize),
                            523 | 600..=601 | 660..=663 | 670..=671 | 640 | 900 | 920..=923
                        )
                }),
        );
        let seeds = self.seam_seeds(p);
        lighting::relax(self, seeds);
    }
    pub(super) fn seam_seeds(&self, p: ChunkPos) -> Vec<BlockPos> {
        let local = &self.chunks[&p];
        let mut seeds = Vec::new();
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let q = ChunkPos {
                x: p.x + dx,
                z: p.z + dz,
            };
            let Some(other) = self.chunks.get(&q) else {
                continue;
            };
            let edge = |delta, i| match delta {
                -1 => 0,
                1 => 15,
                _ => i,
            };
            let max_y = (0..16)
                .rev()
                .find(|&sy| local.sections[sy].is_some() || other.sections[sy].is_some())
                .map_or(0, |sy| (sy + 1) * 16);
            for i in 0..16 {
                let (x, z) = (edge(dx, i), edge(dz, i));
                let (nx, nz) = (edge(-dx, i), edge(-dz, i));
                for y in 0..max_y {
                    let a = local.packed_light(x, y, z, &self.blocks);
                    let b = other.packed_light(nx, y, nz, &self.blocks);
                    if a == b {
                        continue;
                    }
                    for (c, at, x, z, level, incoming) in
                        [(local, p, x, z, a, b), (other, q, nx, nz, b, a)]
                    {
                        let cost = self.blocks.light_block(c.block(x, y, z)).max(1);
                        if (incoming >> 4).saturating_sub(cost) > level >> 4
                            || (incoming & 15).saturating_sub(cost) > level & 15
                        {
                            seeds.push(BlockPos {
                                x: at.x * 16 + x as i32,
                                y: y as i32,
                                z: at.z * 16 + z as i32,
                            });
                        }
                    }
                }
            }
        }
        seeds
    }
    fn save_chunk_set<'a>(
        &self,
        chunks: impl IntoIterator<Item = &'a Loaded>,
        entities: Option<&'a BTreeMap<ChunkPos, Vec<Tag>>>,
        save_terrain: impl Fn(ChunkPos) -> bool,
        async_write: bool,
    ) -> io::Result<()> {
        use rayon::prelude::*;
        let mut to_save: Vec<(&'a Loaded, &'a [Tag])> = Vec::new();
        for c in chunks {
            let pos = ChunkPos {
                x: c.meta.x_pos,
                z: c.meta.z_pos,
            };
            let residents = entities.map_or(c.resident_entities.as_slice(), |records| {
                records.get(&pos).map_or(&[], Vec::as_slice)
            });
            if (c.dirty && save_terrain(pos)) || residents != c.resident_entities {
                to_save.push((c, residents));
            }
        }
        if to_save.is_empty() {
            return Ok(());
        }
        let storage = self.storage()?;
        if async_write {
            let mut regions = BTreeMap::<_, Vec<_>>::new();
            for (c, residents) in to_save {
                regions
                    .entry((c.meta.x_pos >> 5, c.meta.z_pos >> 5))
                    .or_default()
                    .push(c.snapshot(residents));
            }
            return storage.enqueue_regions_chunks(regions);
        }
        let compressed: Vec<(i32, i32, Vec<u8>)> = if to_save.len() == 1 {
            let (c, residents) = to_save[0];
            vec![(c.meta.x_pos, c.meta.z_pos, c.encode_zlib(residents)?)]
        } else {
            to_save
                .into_par_iter()
                .map(|(c, residents)| Ok((c.meta.x_pos, c.meta.z_pos, c.encode_zlib(residents)?)))
                .collect::<io::Result<_>>()?
        };
        let mut regions = BTreeMap::<(i32, i32), Vec<(i32, i32, Vec<u8>)>>::new();
        for (x, z, payload) in compressed {
            regions
                .entry((x >> 5, z >> 5))
                .or_default()
                .push((x, z, payload));
        }
        storage.save_compressed_regions(regions.into_iter().collect())
    }
    fn storage(&self) -> io::Result<&WorldStorage> {
        self.storage.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "world has no save directory")
        })
    }
    pub(crate) fn requeue_failed_saves(&mut self) {
        let Some(storage) = self.storage.as_ref() else {
            return;
        };
        for p in storage.take_failed_chunks() {
            if let Some(c) = self.chunks.get_mut(&p) {
                c.dirty = true;
            }
        }
    }
    /// `saveChunks(false)`: write at most `limit` dirty chunks. Like Java it reports
    /// unfinished (`false`) whenever it wrote a full batch, so exactly `limit` dirty
    /// chunks take a second, empty call to finish.
    pub fn save_dirty_chunk_batch(&mut self, limit: usize) -> io::Result<bool> {
        self.save_dirty_chunk_batch_mode(limit, false)
    }
    pub(crate) fn save_dirty_chunk_batch_mode(
        &mut self,
        limit: usize,
        async_write: bool,
    ) -> io::Result<bool> {
        self.requeue_failed_saves();
        self.storage()?;
        let mut batch: Vec<ChunkPos> = self
            .chunks
            .iter()
            .filter(|(_, c)| c.dirty)
            .map(|(&p, _)| p)
            .collect();
        if limit < usize::MAX {
            batch.sort_unstable();
            if let Some(cursor) = self.save_cursor {
                let split = batch.partition_point(|&p| p <= cursor);
                batch.rotate_left(split);
            }
            batch.truncate(limit);
        }
        if batch.is_empty() {
            if !async_write {
                self.storage()?.flush_async()?;
            }
            return Ok(true);
        }
        if let Err(e) = self.save_chunk_set(
            batch.iter().map(|p| &self.chunks[p]),
            None,
            |_| true,
            async_write,
        ) {
            self.requeue_failed_saves();
            return Err(e);
        }
        for p in &batch {
            if let Some(c) = self.chunks.get_mut(p) {
                c.dirty = false;
            }
        }
        if limit < usize::MAX {
            self.save_cursor = batch.last().copied();
            Ok(batch.len() < limit)
        } else {
            self.save_cursor = None;
            // Report unfinished on the enqueue tick so callers poll async completion.
            Ok(!async_write)
        }
    }
    pub(crate) fn save_dirty_chunks_without_metadata(&mut self) -> io::Result<()> {
        self.requeue_failed_saves();
        while !self.population_spill.is_empty() {
            let waiting: Vec<_> = self.population_spill.keys().copied().collect();
            self.ensure_chunks(waiting)?;
        }
        if let Err(e) = self.save_chunk_set(self.chunks.values(), None, |_| true, false) {
            self.requeue_failed_saves();
            return Err(e);
        }
        let storage = self.storage()?;
        storage.flush_pending_chunks()?;
        for c in self.chunks.values_mut() {
            c.dirty = false;
        }
        Ok(())
    }
    pub fn save_dirty_chunks(&mut self) -> io::Result<()> {
        self.save_dirty_chunks_without_metadata()?;
        self.storage()?.save_metadata()
    }
}

fn apply_spill(c: &mut ChunkData, spill: &crate::worldgen::decorator::Population) {
    for &(pos, id, meta) in &spill.blocks {
        let (x, y, z) = coords(pos);
        let section = pos.y as usize / 16;
        if c.sections[section].is_none() {
            let mut s = Box::new(bta_core::chunk::ChunkSection::new(section as u8));
            s.biome_map = crate::worldgen::biomes::omitted_section(&c.sections, section);
            c.sections[section] = Some(s);
        }
        let s = c.sections[section].as_mut().unwrap();
        s.set_block(x, y, z, id);
        s.set_meta(x, y, z, meta);
        c.tile_entities
            .retain(|tag| containers::position(tag) != Some(pos));
    }
    for (pos, id, tag) in &spill.tiles {
        let (x, _, z) = coords(*pos);
        if c.get_block(x, pos.y as usize, z) == *id {
            c.tile_entities.push(tag.clone());
        }
    }
}

/// `TileEntityNoteblock.tick`: a legacy note-block tile writes its clamped
/// `note` into the note block's data and invalidates itself on the first tick
/// after loading (SAVE-14). True when the chunk changed.
fn migrate_legacy_note_tiles(c: &mut ChunkData) -> bool {
    let before = c.tile_entities.len();
    let (cx, cz) = (c.x_pos, c.z_pos);
    let sections = &mut c.sections;
    c.tile_entities.retain(|t| {
        if !matches!(t.get_string("id"), Some("minecraft:noteblock" | "Music")) {
            return true;
        }
        if let Some(pos) = crate::containers::position(t)
            && pos.x >> 4 == cx
            && pos.z >> 4 == cz
            && (0..256).contains(&pos.y)
            && let Some(section) = sections[(pos.y >> 4) as usize].as_mut()
        {
            let i = ((pos.y & 15) << 8 | (pos.z & 15) << 4 | (pos.x & 15)) as usize;
            if section.blocks[i] & 0x3fff == crate::ids::NOTE_BLOCK {
                let note = t.get_byte("note").unwrap_or(0).clamp(0, 24) as u8;
                // BlockLogicNote.setNote(0, note) also clears the powered bit.
                section.data[i] = note;
            }
        }
        false
    });
    c.tile_entities.len() != before
}

/// `Chunk.recalcHeightmapAndLightmap`, run by `ChunkLoaderLegacy` for a chunk
/// saved without a height map (SAVE-07): heights from `lightBlock`, then a
/// straight-down sky light pass over the loaded light.
fn recalc_height_and_sky_light(c: &mut ChunkData, table: &BlockTable, has_ceiling: bool) {
    let block = |c: &ChunkData, x: usize, y: usize, z: usize| c.get_block(x, y, z) & 0x3fff;
    let mut acc = 0;
    for x in 0..16 {
        for z in 0..16 {
            let mut y = 255;
            while y > 0 && table.light_block(block(c, x, y - 1, z)) == 0 {
                y -= 1;
            }
            c.height_map[x + 16 * z] = y as i16;
            acc += y as i32;
        }
    }
    c.average_block_height = acc / 256;
    if has_ceiling {
        return;
    }
    for x in 0..16 {
        for z in 0..16 {
            let mut sky = 15i32;
            let mut y = 255usize;
            loop {
                sky -= i32::from(table.light_block(block(c, x, y, z)));
                if sky > 0 {
                    let section = c.sections[y >> 4].get_or_insert_with(|| {
                        Box::new(bta_core::chunk::ChunkSection::new((y >> 4) as u8))
                    });
                    section.set_sky_light(x, y & 15, z, sky as u8);
                }
                y -= 1;
                if y == 0 || sky <= 0 {
                    break;
                }
            }
        }
    }
}
