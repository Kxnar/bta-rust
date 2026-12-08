//! World saving, chunk eviction syncing, and dimension portal travel.

use super::*;

/// `ChunkProviderThreaded.saveChunks(false)` (the default `CHUNK_PROVIDER`) returns
/// after its seventh chunk.
const PAUSE_SAVE_BATCH: usize = 7;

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
        self.save_world_data()?;
        self.world.save_dirty_chunks()
    }
    /// `World.pauseScreenSave(tickCount)`, called by `ScreenPause` on open (tick 0)
    /// and every screen tick: the first call writes the world data, then each call
    /// writes one `ChunkProviderThreaded.saveChunks(false)` batch. `false` while
    /// chunks remain (the pause screen shows "Saving..."); unsaved worlds report
    /// done (`canSave() == false`).
    pub fn pause_screen_save(&mut self, tick: u32) -> io::Result<bool> {
        if self.world.storage.is_none() {
            return Ok(true);
        }
        if tick == 0 {
            self.save_world_data()?;
            if let Some(storage) = &self.world.storage {
                storage.save_metadata()?;
            }
        }
        self.world.save_dirty_chunk_batch(PAUSE_SAVE_BATCH)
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
    fn save_world_data(&mut self) -> io::Result<()> {
        let destinations = self.entities.positions().map(column);
        self.world.ensure_chunks(destinations)?;
        self.sync_chunk_entities();
        self.world.store_entities(self.entities.records());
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
            if let Some(p) = self.bed_spawn {
                for (k, n) in [("SpawnX", p.x), ("SpawnY", p.y), ("SpawnZ", p.z)] {
                    fields.insert(k.into(), bta_core::nbt::NbtTag::Int(n));
                }
            }
            fields.insert(
                "Dimension".into(),
                bta_core::nbt::NbtTag::Int(self.dimension),
            );
        }
        let storage = self.world.storage.as_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "world has no save directory")
        })?;
        storage.dimension.weather = self.weather_manager.saved();
        storage.level.time = self.seasons.time;
        storage.save_player(tag.clone())?;
        self.original_player = tag;
        Ok(())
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
        let entities = self.entities.records();
        self.world.ensure_chunks(entities.keys().copied())?;
        let unloaded = self.world.unload(keep, Some(entities))?;
        self.entities.retain_chunks(keep);
        Ok(unloaded)
    }
    pub fn take_portal_destination(&mut self) -> Option<portal::PortalDestination> {
        self.portal_request.take()
    }
    /// Switch a saved simulation to the requested portal exit after checkpointing
    /// its current dimension. The caller may adjust the scaled position to the
    /// exit portal before passing it here.
    pub fn travel_to(&mut self, destination: portal::PortalDestination) -> io::Result<()> {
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
        self.save_dirty_chunks()?;
        let storage = self
            .world
            .storage
            .as_ref()
            .unwrap()
            .linked_dimension(dimension)?;
        let mut world = World::from_storage(storage)?;
        world.set_block_table(self.world.blocks.clone());
        world.ensure_chunk(column(destination.position))?;
        let kind = world.generator.world_type;
        let mut weather = WeatherManager::new(world.generator.seed, kind);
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
        self.dimension = dimension;
        if dimension == 1 {
            self.award("enter_nether");
        }
        self.portal_cooldown = 10;
        self.portal_request = None;
        self.fog_brightness = Default::default();
        self.clouds = atmosphere::Clouds::new(self.world.generator.seed);
        self.button_releases.clear();
        self.powered_doors.clear();
        self.circuit_ticks.clear();
        self.pending.clear();
        self.fluid_ticks.clear();
        self.mining = None;
        self.screen = None;
        self.save_dirty_chunks()
    }
}
