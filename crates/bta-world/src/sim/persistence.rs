//! World saving, chunk eviction syncing, and dimension portal travel.

use super::*;

/// `ChunkProviderThreaded.saveChunks(false)` (the default `CHUNK_PROVIDER`) returns
/// after its seventh chunk (kept exact for synchronous saves/tests).
const PAUSE_SAVE_BATCH: usize = 7;
/// In live async mode, drain dirty chunks quickly in the background so pauses and quits
/// never inherit a huge backlog of newly generated chunks.
const ASYNC_AUTOSAVE_BATCH: usize = 256;

impl Sim {
    /// The end of `Minecraft.createAndStartWorld`: the player takes the chosen
    /// game mode, and an Adventure player gets a wooden axe (WORLD-01/02).
    pub fn start_new_world(&mut self, gamemode: crate::Gamemode) {
        self.player.gamemode = gamemode;
        self.player.flying = false;
        if gamemode == crate::Gamemode::Adventure {
            self.inventory
                .insert(ItemStack::new(crate::ids::TOOL_AXE_WOOD, 1), &self.registry);
        }
    }
    /// Checkpoint terrain, moving entities and the active player to their native NBT records.
    pub fn save_dirty_chunks(&mut self) -> io::Result<()> {
        let start = std::time::Instant::now();
        let tag = self.prepare_world_data()?;
        let prepared = start.elapsed();
        self.world
            .storage
            .as_ref()
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotConnected, "world has no save directory")
            })?
            .discard_queued_metadata();
        self.world.save_dirty_chunks_without_metadata()?;
        let storage = self.world.storage.as_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "world has no save directory")
        })?;
        storage.dimension.weather = self.weather_manager.saved();
        storage.level.time = self.seasons.time;
        let chunks = start.elapsed();
        storage.save_metadata_and_player(tag.clone())?;
        tracing::debug!(
            prepare_us = prepared.as_micros() as u64,
            chunks_us = (chunks - prepared).as_micros() as u64,
            metadata_us = (start.elapsed() - chunks).as_micros() as u64,
            "final checkpoint"
        );
        self.original_player = tag;
        Ok(())
    }
    /// `World.tick` periodic autosave (`saveWorld(false, null, true)`): checkpoints
    /// world data and a batch of dirty chunks. When async eviction is enabled (live play),
    /// hands compression and file writes to `bta-save`.
    pub fn autosave_tick(&mut self) -> io::Result<()> {
        if self.world.storage.is_none() {
            return Ok(());
        }
        let async_write = self.world.async_eviction;
        self.save_world_data_and_metadata(async_write)?;
        let batch = if async_write {
            ASYNC_AUTOSAVE_BATCH
        } else {
            PAUSE_SAVE_BATCH
        };
        let _ = self.world.save_dirty_chunk_batch_mode(batch, async_write)?;
        Ok(())
    }
    /// `World.pauseScreenSave(tickCount)`, called by `ScreenPause` on open (tick 0)
    /// and every screen tick: the first call writes the world data, then each call
    /// writes dirty chunks. In async live mode, enqueues all dirty chunks at once for
    /// parallel background compression and region writes.
    pub fn pause_screen_save(&mut self, tick: u32) -> io::Result<bool> {
        if self.world.storage.is_none() {
            return Ok(true);
        }
        let async_write = self.world.async_eviction;
        if tick == 0 {
            self.save_world_data_and_metadata(async_write)?;
        }
        let batch = if async_write {
            usize::MAX
        } else {
            PAUSE_SAVE_BATCH
        };
        let done = self.world.save_dirty_chunk_batch_mode(batch, async_write)?;
        if async_write && done {
            let Some(storage) = self.world.storage.as_ref() else {
                return Ok(true);
            };
            if !storage.is_async_idle() {
                return Ok(false);
            }
            if let Err(e) = storage.flush_async() {
                self.world.requeue_failed_saves();
                return Err(e);
            }
        }
        Ok(done)
    }
    /// `SHOW_COLLISION_BOXES` input: the local player first (at its current
    /// position, head height at its eye), then every loaded entity at `partial`.
    pub fn debug_outlines(&self, partial: f32) -> Vec<crate::entities::DebugOutline> {
        let p = &self.player;
        let player = crate::entities::DebugOutline {
            bounds: p.bounds(),
            feet: p.position,
            head_height: p.eye().y - p.position.y,
            yaw: p.yaw,
            pitch: p.pitch,
        };
        std::iter::once(player)
            .chain(self.entities.debug_outlines(partial))
            .collect()
    }

    /// Collision boxes touching the local player, including the block supporting them.
    pub fn debug_contact_boxes(&self) -> Vec<Aabb> {
        let margin = 0.002;
        let contact = self
            .player
            .bounds()
            .expand(-margin, -margin, -margin)
            .expand(margin, margin, margin);
        crate::physics::obstacles(&self.world, contact)
            .into_iter()
            .filter(|bounds| bounds.intersects(&contact))
            .map(|bounds| {
                bounds
                    .expand(-margin, -margin, -margin)
                    .expand(margin, margin, margin)
            })
            .collect()
    }
    /// `World.saveWorldData`: entity records into their chunks, the player, weather
    /// and time; chunk terrain is left to [`World::save_dirty_chunks`].
    fn ridden_pig(&self) -> Option<u64> {
        self.mounted.filter(|&id| self.entities.is_pig(id))
    }
    /// Entity records by chunk. `MobPig.save` refuses while a player rides it.
    fn chunk_records(&self) -> std::collections::BTreeMap<ChunkPos, Vec<bta_core::nbt::NbtTag>> {
        self.entities.records(self.ridden_pig())
    }
    fn save_world_data_and_metadata(&mut self, async_write: bool) -> io::Result<()> {
        let tag = self.prepare_world_data()?;
        let storage = self.world.storage.as_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "world has no save directory")
        })?;
        storage.dimension.weather = self.weather_manager.saved();
        storage.level.time = self.seasons.time;
        if async_write {
            storage.enqueue_metadata_and_player(tag.clone())?;
        } else {
            storage.save_metadata_and_player(tag.clone())?;
        }
        self.original_player = tag;
        Ok(())
    }
    fn prepare_world_data(&mut self) -> io::Result<bta_core::nbt::NbtTag> {
        self.maps.save(&self.world)?;
        let destinations = self.entities.positions().map(column);
        self.world.ensure_chunks(destinations)?;
        self.sync_chunk_entities();
        self.world.store_entities(self.chunk_records());
        let mut tag =
            crate::save_state::write_player(&self.original_player, &self.player, &self.inventory);
        if let bta_core::nbt::NbtTag::Compound(fields) = &mut tag {
            self.progress.save(fields);
            for (i, key) in ["BtaRustSeatX", "BtaRustSeatY", "BtaRustSeatZ"]
                .into_iter()
                .enumerate()
            {
                if let Some(pos) = self.seated {
                    fields.insert(
                        key.into(),
                        bta_core::nbt::NbtTag::Int([pos.x, pos.y, pos.z][i]),
                    );
                } else {
                    fields.remove(key);
                }
            }
            for (point, keys) in [
                (self.bed_spawn, ["SpawnX", "SpawnY", "SpawnZ"]),
                (self.last_death, ["LastDeathX", "LastDeathY", "LastDeathZ"]),
            ] {
                for (i, key) in keys.into_iter().enumerate() {
                    if let Some(p) = point {
                        fields.insert(key.into(), bta_core::nbt::NbtTag::Int([p.x, p.y, p.z][i]));
                    } else {
                        fields.remove(key);
                    }
                }
            }
            // A ridden pig is saved with its rider, not its chunk (SAVE-04).
            if let Some(pig) = self.ridden_pig().and_then(|id| self.entities.record(id)) {
                fields.insert("Vehicle".into(), pig);
            } else {
                fields.remove("Vehicle");
            }
            fields.insert(
                "Dimension".into(),
                bta_core::nbt::NbtTag::Int(self.dimension),
            );
        }
        Ok(tag)
    }
    /// Evict chunks outside the player-centered square of the given radius.
    /// Entities are removed from the simulation only after their records are saved.
    pub fn unload_chunks_outside_radius(&mut self, radius: i32) -> io::Result<Vec<SectionPos>> {
        let center = column(self.player.position);
        let radius = radius.max(0) as u32;
        let keep = |p: ChunkPos| p.x.abs_diff(center.x).max(p.z.abs_diff(center.z)) <= radius;
        if self.world.loaded_chunks().all(keep)
            && self.entities.positions().all(|p| keep(column(p)))
        {
            return Ok(Vec::new());
        }
        let entities = self.chunk_records();
        self.world.ensure_chunks(entities.keys().copied())?;
        let unloaded = self.world.unload(keep, Some(entities))?;
        self.entities.retain_chunks(keep);
        Ok(unloaded)
    }
    /// Switch a saved simulation to the requested portal exit after checkpointing
    /// its current dimension. The caller may adjust the scaled position to the
    /// exit portal before passing it here.
    pub fn travel_to(&mut self, destination: portal::PortalDestination) -> io::Result<()> {
        self.switch_dimension(destination, true)?;
        self.save_dirty_chunks()
    }

    /// Portal travel resolves the exit before loading the arrival chunk and
    /// checkpointing the destination. Direct travel already knows the exit.
    pub(super) fn switch_dimension(
        &mut self,
        destination: portal::PortalDestination,
        ensure_arrival_chunk: bool,
    ) -> io::Result<()> {
        let dimension = if destination.dimension == -1 {
            1
        } else {
            destination.dimension
        };
        if !matches!((self.dimension, dimension), (0, 1) | (1, 0))
            || !destination.position.is_finite()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid portal destination",
            ));
        }
        self.dismount();
        self.wake_up();
        // Complete checkpoint of the departed dimension before touching the
        // destination so any failure in the destination leaves the save intact.
        self.save_dirty_chunks()?;
        let storage = self
            .world
            .storage
            .as_ref()
            .unwrap()
            .linked_dimension(dimension)?;
        let mut world = World::from_storage(storage)?;
        world.async_eviction = self.world.async_eviction;
        world.set_block_table(self.world.blocks.clone());
        if ensure_arrival_chunk {
            world.ensure_chunk(column(destination.position))?;
        }
        let kind = world.generator.world_type;
        let mut weather = WeatherManager::new(kind);
        weather.restore(&world.storage.as_ref().unwrap().dimension.weather);
        self.cart_screen = None;
        self.mounted = None;
        self.entities = Default::default();
        world.load_entities(&mut self.entities);
        self.world = world;
        self.player.position = destination.position;
        self.player.fall_distance = 0.;
        self.seasons = kind.season_config().state(self.seasons.time);
        self.weather_manager = weather;
        self.lightning.clear();
        self.dimension = dimension;
        // Minecraft.usePortal keeps the player's portal timers; only the
        // pending request is consumed.
        self.in_portal = false;
        self.portal_request = None;
        self.fog_brightness = Default::default();
        self.clouds = atmosphere::Clouds::new(self.world.generator.seed);
        self.button_releases.clear();
        self.powered_doors.clear();
        self.rubyglass_ticks.clear();
        self.block_ticks.clear();
        self.falling_spawns.clear();
        self.mining = None;
        self.screen = None;
        Ok(())
    }
}
