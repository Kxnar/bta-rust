//! World saving, chunk eviction syncing, and dimension portal travel.

use super::*;

impl Sim {
    /// Checkpoint terrain, moving entities and the active player to their native NBT records.
    pub fn save_dirty_chunks(&mut self) -> io::Result<()> {
        let destinations = self.entities.positions().map(column);
        self.world.ensure_chunks(destinations)?;
        self.world.load_entities(&mut self.entities);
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
        self.world.save_dirty_chunks()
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
