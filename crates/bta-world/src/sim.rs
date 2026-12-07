//! One call to step advances one authoritative 50 ms tick.
mod actors;
mod carry;
mod commands;
mod effects;
mod farming;
mod mechanics;
mod paintings;
pub use paintings::{painting_box, painting_direction, painting_position};
mod progression;
pub use effects::{ParticleEvent, ParticleKind};
mod spawning;
mod tiles;
use crate::{
    containers::Container,
    entities::{Entities, EntityKind},
    ids::*,
    inventory::{block_item, placed_block},
    physics::{self, RaycastHit},
    *,
};
use bta_core::registry::RegistryBundle;
use glam::DVec3;
use std::{collections::BTreeSet, io, sync::Arc};
pub use tiles::{BasketItems, FlagCanvas};
pub const TICKS_PER_SECOND: u32 = 20;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SimEvent {
    BlockBroken { pos: BlockPos, id: u16 },
    BlockPlaced { pos: BlockPos, id: u16 },
    Footstep { pos: BlockPos, id: u16 },
    Pickup(ItemStack),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Inventory,
    Workbench(BlockPos),
    Chest(BlockPos),
    Furnace(BlockPos),
}
#[derive(Clone, Copy, Debug)]
pub struct Mining {
    pub pos: BlockPos,
    pub block: u16,
    pub progress: f32,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum PlacementMode {
    #[default]
    Default,
    Auto,
    Horizontal,
    Vertical,
}
pub struct Sim {
    pub world: World,
    pub player: Player,
    pub inventory: Inventory,
    pub seasons: SeasonState,
    pub dimension: i32,
    pub portal_cooldown: u16,
    portal_request: Option<portal::PortalDestination>,
    pub weather_manager: WeatherManager,
    pub entities: Entities,
    pub registry: Arc<RegistryBundle>,
    pub mining: Option<Mining>,
    creative_attack_repeat: u8,
    pub item_clumping: bool,
    pub placement_mode: PlacementMode,
    pub easy_bridge: bool,
    feedback: Vec<String>,
    pub screen: Option<Screen>,
    pub ticks: u64,
    pending: BTreeSet<BlockPos>,
    fluid_ticks: std::collections::BTreeMap<(BlockPos, u16), u64>,
    walked: f64,
    clouds: atmosphere::Clouds,
    fog_brightness: atmosphere::FogBrightness,
    spawn_position: DVec3,
    death_processed: bool,
    drop_rng: bta_core::rng::JavaRandom,
    sounds: Vec<(BlockPos, &'static str)>,
    progress: progression::Progress,
    bed_spawn: Option<BlockPos>,
    seated: Option<BlockPos>,
    cart_screen: Option<u64>,
    /// Index into [`crate::art::ART`] used by the next placed painting (synched
    /// player data in BTA, not saved).
    pub selected_painting_art: u8,
    painting_picker: bool,
    mounted: Option<u64>,
    spawn_rng: bta_core::rng::JavaRandom,
    random_lcg: i32,
    particles: effects::ParticleQueue,
    game_rules: bta_core::nbt::Compound,
    circuit_ticks: std::collections::BTreeMap<(BlockPos, u16), u64>,
    powered_doors: BTreeSet<BlockPos>,
    button_releases: std::collections::BTreeMap<BlockPos, u64>,
    original_player: bta_core::nbt::NbtTag,
}
pub(crate) fn column(p: DVec3) -> ChunkPos {
    ChunkPos {
        x: (p.x.floor() as i32) >> 4,
        z: (p.z.floor() as i32) >> 4,
    }
}
impl Sim {
    pub fn new(world: World) -> io::Result<Self> {
        Self::with_registry(world, Arc::new(crate::inventory::fallback_registry()))
    }
    pub fn with_registry(mut world: World, registry: Arc<RegistryBundle>) -> io::Result<Self> {
        world.set_block_table(BlockTable::from_registry(&registry));
        let (x, y, z, time) = world.storage.as_ref().map_or((0, 0, 0, 75000), |s| {
            (
                s.level.spawn_x,
                s.level.spawn_y,
                s.level.spawn_z,
                s.level.time,
            )
        });
        let mut p = DVec3::new(x as f64 + 0.5, y as f64, z as f64 + 0.5);
        world.ensure_chunk(column(p))?;
        if y <= 0 {
            p.y = world.height(x, z).unwrap_or(1) as f64;
        }
        let mut player = Player::new(p);
        let mut inventory = Inventory::default();
        let original_player = world
            .storage
            .as_ref()
            .map(|s| s.read_player())
            .transpose()?
            .flatten()
            .unwrap_or_else(|| bta_core::nbt::NbtTag::Compound(Default::default()));
        crate::save_state::read_player(&original_player, &mut player, &mut inventory);
        world.ensure_chunk(column(player.position))?;
        let mut entities = Entities::default();
        world.load_entities(&mut entities);
        let kind = world.generator.world_type;
        let mut weather_manager = WeatherManager::new(world.generator.seed, kind);
        if let Some(storage) = &world.storage {
            weather_manager.restore(&storage.dimension.weather);
        }
        let bed_spawn = original_player
            .get_int("SpawnX")
            .zip(original_player.get_int("SpawnY"))
            .zip(original_player.get_int("SpawnZ"))
            .map(|((x, y), z)| BlockPos { x, y, z });
        let mut sim = Self {
            bed_spawn,
            fog_brightness: Default::default(),
            clouds: atmosphere::Clouds::new(world.generator.seed),
            spawn_position: p,
            death_processed: false,
            drop_rng: bta_core::rng::JavaRandom::new(world.generator.seed),
            sounds: Vec::new(),
            progress: progression::Progress::read(&original_player),
            seated: original_player
                .get_int("BtaRustSeatX")
                .zip(original_player.get_int("BtaRustSeatY"))
                .zip(original_player.get_int("BtaRustSeatZ"))
                .map(|((x, y), z)| BlockPos { x, y, z })
                .filter(|&p| world.block(p) == 611),
            cart_screen: None,
            selected_painting_art: 0,
            painting_picker: false,
            mounted: None,
            spawn_rng: bta_core::rng::JavaRandom::new(world.generator.seed),
            random_lcg: bta_core::rng::JavaRandom::new(world.generator.seed).next_int(),
            particles: Default::default(),
            game_rules: Default::default(),
            circuit_ticks: Default::default(),
            powered_doors: Default::default(),
            button_releases: Default::default(),
            world,
            player,
            inventory,
            original_player,
            seasons: kind.season_config().state(time),
            dimension: kind.dimension(),
            portal_cooldown: 0,
            portal_request: None,
            weather_manager,
            entities,
            registry,
            mining: None,
            creative_attack_repeat: 0,
            item_clumping: true,
            placement_mode: PlacementMode::Default,
            easy_bridge: true,
            feedback: Vec::new(),
            screen: None,
            ticks: 0,
            pending: Default::default(),
            fluid_ticks: Default::default(),
            walked: 0.,
        };
        if sim.dimension == 1 {
            sim.award("enter_nether");
        }
        Ok(sim)
    }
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
    pub fn precipitation_at(&self, position: BlockPos) -> Option<crate::Weather> {
        if position.y < self.world.height(position.x, position.z)? {
            return None;
        }
        self.weather()
            .current
            .precipitation(self.world.biome_at(position)?)
    }
    /// Calendar day modulo eight. The pinned renderer uses one moon texture.
    pub fn moon_phase(&self) -> u8 {
        self.seasons.time.div_euclid(24000).rem_euclid(8) as u8
    }
    pub fn weather(&self) -> WeatherSnapshot {
        self.weather_manager.snapshot()
    }
    pub fn sky_darkness(&self, partial: f32) -> u8 {
        let kind = self.world.generator.world_type;
        let angle = kind.celestial_angle(&self.seasons, partial);
        let weather = self.weather();
        let reduction =
            f32::from(weather.current.light_subtracted()) * weather.intensity * weather.power;
        atmosphere::sky_darkness(kind, angle, reduction)
    }
    /// Advance the fog adaptation when the camera time or position changes.
    pub fn update_camera_fog(&mut self) {
        let eye = self.player.eye().floor().as_ivec3();
        let light = self.world.packed_light(BlockPos {
            x: eye.x,
            y: eye.y,
            z: eye.z,
        });
        let kind = self.world.generator.world_type;
        let sky = if kind.has_sky() { light >> 4 } else { 0 };
        let raw = sky.saturating_sub(self.sky_darkness(0.)).max(light & 15);
        self.fog_brightness.tick(
            lighting::ramp_with_min(raw, if kind.is_nether() { 0.15 } else { 0.05 }),
            self.weather().fog_distance(),
        );
    }
    /// Converge `FogManager` brightness to the current eye-position lighting immediately
    /// (for headless/instant camera captures without stepping 60 simulation ticks).
    pub fn settle_fog_brightness(&mut self) {
        for _ in 0..100 {
            self.update_camera_fog();
        }
    }
    pub fn atmosphere(&self, render_distance_chunks: u32) -> AtmosphereState {
        let eye = self.player.eye().floor().as_ivec3();
        let kind = self.world.generator.world_type;
        let angle = kind.celestial_angle(&self.seasons, 0.);
        let temperature = self.world.temperature_at(eye.x, eye.z).unwrap_or(0.5) as f32;
        let weather = self.weather();
        let mut sky = atmosphere::sky_color(angle, temperature, self.seasons.season());
        sky = weather.current.modify_sky_color(sky, weather.strength());
        if weather.lightning_flash > 0 {
            sky = std::array::from_fn(|i| sky[i] * 0.55 + [0.8, 0.8, 1.][i] * 0.45);
        }
        let fog = if self.player.underwater(&self.world) {
            [0.02, 0.02, 0.2]
        } else {
            let mixed = atmosphere::mix_fog(
                atmosphere::world_fog_color(kind, angle, temperature),
                sky,
                render_distance_chunks,
            );
            weather.current.modify_fog_color(mixed, weather.strength())
        }
        .map(|v| v * self.fog_brightness.at(render_distance_chunks));
        let (sin, cos) = (angle * std::f32::consts::TAU).sin_cos();
        AtmosphereState {
            celestial_angle: angle,
            sun_direction: [-sin, cos, 0.],
            moon_direction: [sin, -cos, 0.],
            sky_color: sky,
            fog_color: fog,
            star_brightness: atmosphere::star_brightness(angle),
            sunrise_sunset_color: atmosphere::world_sunrise_color(kind, angle),
            cloud_offset: self.clouds.offset(),
            cloud_height: kind.cloud_height(),
        }
    }
    /// Interaction sound keys for this simulation tick.
    pub fn interaction_sounds(&self) -> &[(BlockPos, &'static str)] {
        &self.sounds
    }

    /// Supporting block and outward face for the bridge placement preview.
    pub fn easy_bridge_target(&self) -> Option<(BlockPos, Direction)> {
        if !self.inventory.held().is_some_and(|s| {
            placed_block(&self.registry, s.id)
                .is_some_and(|id| self.world.blocks.palette.contains(&id))
        }) || self.player.held_object.is_some()
            || !self.easy_bridge
            || !self.player.grounded
            || self.player.pitch <= 45.
            || self.target().is_some()
        {
            return None;
        }
        let look = self.player.look();
        let face = if look.x.abs() > look.z.abs() {
            if look.x > 0. {
                Direction::East
            } else {
                Direction::West
            }
        } else if look.z > 0. {
            Direction::South
        } else {
            Direction::North
        };
        let feet = self.player.position;
        let below = entities::tile(feet - DVec3::Y * 0.25);
        let target = if self.world.block(below) == AIR {
            below
        } else {
            below.offset(face)
        };
        let support = target.offset(face.opposite());
        (self.world.contains(target)
            && self.world.blocks.is_solid(self.world.block(support))
            && self.world.blocks.is_replaceable(self.world.block(target)))
        .then_some((support, face))
    }
    pub fn target(&self) -> Option<RaycastHit> {
        physics::raycast_block(
            &self.world,
            self.player.eye(),
            self.player.look(),
            self.player.reach(),
        )
    }
    /// Item shown in first person and above the hotbar.
    pub fn displayed_item(&self) -> Option<ItemStack> {
        self.player
            .held_object
            .as_ref()
            .map(|held| ItemStack {
                id: block_item(&self.registry, held.block),
                meta: i16::from(held.meta),
                count: 1,
            })
            .or_else(|| self.inventory.held())
    }

    pub fn select_creative(&mut self, id: u16) -> bool {
        if !self.player.creative
            || !self.world.blocks.palette.contains(&id)
            || self.inventory.selected >= 9
        {
            return false;
        }
        self.inventory.slots[self.inventory.active_slot_index()] =
            Some(ItemStack::new(block_item(&self.registry, id), 64));
        true
    }
    fn drop_stack(&mut self, stack: ItemStack, pos: DVec3, velocity: DVec3) {
        self.entities
            .spawn(EntityKind::Dropped(stack), pos, velocity);
    }
    fn container_transfer(&mut self, slot: u8, player_slot: Option<u8>) {
        if let Some(id) = self.open_cart() {
            self.click_cart_slot(id, slot, player_slot);
            return;
        }
        let pos = match self.screen {
            Some(Screen::Chest(p) | Screen::Furnace(p)) => p,
            _ => return,
        };
        self.click_container_slot(pos, slot, player_slot);
    }
    /// Move one stack between the player's inventory and the addressed native container.
    pub fn click_container_slot(
        &mut self,
        pos: BlockPos,
        slot: u8,
        player_slot: Option<u8>,
    ) -> bool {
        let (pos, slot) = self.map_container_slot(pos, slot);
        let Some(mut container) = self.world.container(pos) else {
            return false;
        };
        let output_slot = matches!(
            (&container, slot),
            (Container::Furnace(_), 2) | (Container::BlastFurnace(_), 3)
        );
        let Some(target) = container.slot_mut(usize::from(slot), player_slot.is_some()) else {
            return false;
        };
        let before = *target;
        let changed = self.transfer_slot(target, player_slot);
        if changed
            && output_slot
            && player_slot.is_none()
            && let Some(mut moved) = before
        {
            moved.count -= target.map_or(0, |s| s.count);
            self.smelted_item(moved);
        }
        if changed {
            self.world.set_container(pos, container);
        }
        changed
    }
    fn transfer_slot(&mut self, target: &mut Option<ItemStack>, player_slot: Option<u8>) -> bool {
        if let Some(i) = player_slot {
            self.inventory
                .slots
                .get_mut(i as usize)
                .is_some_and(|s| crate::inventory::transfer(s, target, &self.registry))
        } else if let Some(mut item) = *target {
            let n = self.inventory.insert(item, &self.registry);
            let changed = n != item.count;
            item.count = n;
            *target = (n > 0).then_some(item);
            changed
        } else {
            false
        }
    }
    fn command(&mut self, cmd: InputCommand) {
        if self.player.dead && !matches!(cmd, InputCommand::Respawn | InputCommand::SetTime(_)) {
            return;
        }
        match cmd {
            InputCommand::Respawn => {
                if self.player.dead {
                    let armor = self.player.armor;
                    self.player = Player::new(self.respawn_position());
                    if self.rule("keepInventory") {
                        self.player.armor = armor;
                        self.player.refresh_armor();
                    }
                    self.death_processed = false;
                    self.screen = None;
                    self.mining = None;
                    self.walked = 0.;
                }
            }
            InputCommand::PickCreative(id) => {
                self.select_creative(id);
            }
            InputCommand::StoreItem {
                player_slot,
                container_slot,
            } => self.container_transfer(container_slot, Some(player_slot)),
            InputCommand::TakeItem { container_slot } => {
                self.container_transfer(container_slot, None)
            }
            InputCommand::SelectHotbar(i) => self.inventory.select(i),
            InputCommand::ToggleGamemode => {
                self.player.creative = !self.player.creative;
                if !self.player.creative {
                    self.player.flying = false;
                }
            }
            InputCommand::CycleHotbarRow { reverse } => self.inventory.cycle_hotbar_row(reverse),
            InputCommand::SetFlightSpeed(v) => {
                if v.is_finite() {
                    self.player.flight_speed = v.clamp(0., 5.);
                }
            }
            InputCommand::SetFlightSmoothness(s) => {
                if s.is_finite() {
                    self.player.flight_smoothness = s.clamp(0., 1.);
                }
            }
            InputCommand::FireBouncyCannonball => {
                self.fire_bouncy_cannonball();
            }
            InputCommand::WakeUp => self.wake_up(),
            InputCommand::ToggleFly | InputCommand::ToggleNoclip => {
                if self.player.creative {
                    self.player.flying = !self.player.flying;
                    self.player.velocity.y = 0.;
                }
            }
            InputCommand::Craft(name) => {
                if self.inventory.craft(&name, &self.registry)
                    && let Some(out) = self
                        .registry
                        .recipes
                        .iter()
                        .find(|r| r.name == name)
                        .and_then(|r| inventory::resolve(&self.registry, r.output.as_ref()?))
                {
                    self.receive_item(out, true);
                }
            }
            InputCommand::DropItem => {
                if self.player.held_object.is_some() {
                    self.drop_held_object();
                } else if let Some(s) = self.inventory.take_one() {
                    self.drop_stack(s, self.player.eye(), self.player.look() * 0.3);
                }
            }
            InputCommand::OpenInventory => {
                self.cart_screen = None;
                if self.screen.is_none() {
                    self.award("open_inventory");
                }
                self.screen = if self.screen.is_some() {
                    None
                } else {
                    Some(Screen::Inventory)
                }
            }
            InputCommand::SetTime(time) => self.seasons.time = time,
            InputCommand::Teleport(p) => {
                let pos = DVec3::from(p);
                if pos.is_finite() && pos.abs().max_element() < 30_000_000. {
                    self.wake_up();
                    self.dismount();
                    self.player.fall_distance = 0.;
                    self.player.position = pos;
                    self.player.velocity = DVec3::ZERO;
                    self.player.grounded = false;
                }
            }
        }
    }
    fn mine(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) {
        let p = hit.pos;
        let id = self.world.block(p);
        let h = self.world.blocks.hardness(id);
        if h < 0. && !self.player.creative {
            self.mining = None;
            return;
        }
        let progress = if self.player.creative || h == 0. {
            1.
        } else {
            self.mining
                .filter(|s| s.pos == p && s.block == id)
                .map_or(0., |s| s.progress)
                + crate::inventory::MiningProperties::for_block(
                    &self.registry,
                    id,
                    self.inventory.held(),
                )
                .progress(
                    h,
                    (if self.player.grounded { 1. } else { 5. })
                        * (if self.player.underwater(&self.world) {
                            5.
                        } else {
                            1.
                        }),
                )
        };
        if progress < 1. {
            self.mining = Some(Mining {
                pos: p,
                block: id,
                progress,
            });
            return;
        }
        self.mining = None;
        let center = DVec3::new(p.x as f64 + 0.5, p.y as f64 + 0.25, p.z as f64 + 0.5);
        if let Some(container) = self.world.container(p) {
            let mut items = container.slots();
            if let Container::MeshGold { filter } = &container {
                items.push(*filter);
            }
            if let Container::Jukebox(Some(record)) = container {
                items.push(Some(ItemStack::new(record, 1)));
            }
            for s in items.into_iter().flatten() {
                self.drop_stack(s, center, DVec3::Y * 0.1);
            }
        }
        if (590..=599).contains(&id) {
            let other = if id.is_multiple_of(2) {
                Direction::Up
            } else {
                Direction::Down
            };
            let q = p.offset(other);
            if self.world.block(q) == (id ^ 1) {
                self.world.set_block(q, AIR, 0);
            }
        }
        let data = self.world.meta(p);
        if (680..=683).contains(&id) {
            self.split_chest(p);
        }
        if id == 610 {
            let dir = redstone::repeater_input(data);
            let other = p.offset(if data & 8 == 0 { dir } else { dir.opposite() });
            if self.world.block(other) == 610 {
                self.world.set_block(other, AIR, 0);
            }
        }
        if self.world.set_block(p, AIR, 0) {
            if (280..=287).contains(&id)
                && !self.player.creative
                && self.rule("treecapitator")
                && self.inventory.held().is_some_and(|s| {
                    matches!(
                        s.id,
                        TOOL_AXE_WOOD
                            | TOOL_AXE_STONE
                            | TOOL_AXE_GOLD
                            | TOOL_AXE_IRON
                            | TOOL_AXE_DIAMOND
                            | TOOL_AXE_STEEL
                    )
                })
            {
                let mut q = p.offset(Direction::Up);
                while self.world.block(q) == id {
                    let stack = ItemStack {
                        id: block_item(&self.registry, id),
                        meta: self.world.meta(q) as i16,
                        count: 1,
                    };
                    self.world.set_block(q, AIR, 0);
                    self.drop_stack(stack, effects::center(q), DVec3::Y * 0.12);
                    events.push(SimEvent::BlockBroken { pos: q, id });
                    q = q.offset(Direction::Up);
                }
            }
            self.item_stat(id, "mined", 1);
            self.particle(
                ParticleKind::BlockBreak {
                    block: id,
                    meta: data,
                },
                center,
            );
            events.push(SimEvent::BlockBroken { pos: p, id });
            if !self.player.creative {
                if let Some(stack) = crate::inventory::harvest_drop(
                    &self.registry,
                    id,
                    data,
                    self.inventory.held(),
                    &mut self.drop_rng,
                ) {
                    self.drop_stack(stack, center, DVec3::Y * 0.12);
                }
                if id == 690 && data == 7 {
                    self.drop_stack(ItemStack::new(16424, 1), center, DVec3::Y * 0.12);
                }
                self.inventory.wear_tool(h, &self.registry);
            }
        }
    }
    fn rule(&self, name: &str) -> bool {
        self.rule_or(name, false)
    }
    fn on_death(&mut self) {
        if !self.player.dead || self.death_processed {
            return;
        }
        self.wake_up();
        self.dismount();
        self.drop_held_object();
        self.death_processed = true;
        self.screen = None;
        self.mining = None;
        if !self.rule("keepInventory") {
            for item in std::mem::take(&mut self.inventory)
                .slots
                .into_iter()
                .chain(std::mem::take(&mut self.player.armor))
                .flatten()
            {
                let angle = f64::from(self.drop_rng.next_float()) * std::f64::consts::TAU;
                let speed = f64::from(self.drop_rng.next_float()) * 0.5;
                self.drop_stack(
                    item,
                    self.player.eye(),
                    DVec3::new(-angle.sin() * speed, 0.2, angle.cos() * speed),
                );
            }
        }
    }
    fn use_held_item(&mut self) -> bool {
        if self.painting_picker_use() {
            return true;
        }
        if let Some(held) = self
            .inventory
            .held()
            .filter(|s| matches!(s.id, QUIVER | QUIVER_GOLD))
        {
            self.inventory.slots[self.inventory.active_slot_index()] =
                self.player.armor[1].replace(held);
            self.player.refresh_armor();
            return true;
        }
        if let Some(held) = self.inventory.held()
            && let Some(piece) = crate::inventory::armor_properties(held.id)
        {
            self.inventory.slots[self.inventory.active_slot_index()] =
                self.player.armor[piece.slot].replace(held);
            self.player.refresh_armor();
            return true;
        }
        self.eat()
    }
    fn eat(&mut self) -> bool {
        if self.player.creative
            || self.player.dead
            || self.player.health + self.player.remaining_healing() >= 20
        {
            return false;
        }
        let Some(stack) = self.inventory.held() else {
            return false;
        };
        let hp = crate::inventory::food_healing(stack.id);
        if hp == 0 {
            return false;
        }
        self.inventory.take_one();
        let instant = self.rule("doInstantHealing");
        self.player.eat_food(stack.id, instant);
        if stack.id == crate::ids::FOOD_STEW_MUSHROOM {
            let bowl = ItemStack::new(crate::ids::BOWL, 1);
            if self.inventory.held().is_none() {
                self.inventory.slots[self.inventory.active_slot_index()] = Some(bowl);
                return true;
            }
            if self.inventory.insert(bowl, &self.registry) > 0 {
                self.drop_stack(bowl, self.player.position, DVec3::ZERO);
            }
        }
        true
    }
    fn use_block(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) {
        let p = hit.pos;
        let id = self.world.block(p);
        let meta = self.world.meta(p);
        let carrying = self.player.held_object.is_some();
        if self.player.crouched && self.inventory.held().is_none() && self.pickup_tile(p) {
            return;
        }
        if !carrying && self.paint_block(p)
            || (!carrying || !self.player.crouched) && self.use_special_tile(p)
        {
            return;
        }
        if id == 610 && !self.player.crouched {
            self.sleep_at(p);
            return;
        }
        if !carrying && (self.vehicle_item(p, hit.face) || self.farm_use(p, hit.face)) {
            return;
        }
        if id == NOTE_BLOCK && !(carrying && self.player.crouched) {
            let note = match self.world.container(p) {
                Some(Container::NoteBlock { note }) => note,
                _ => meta & 63,
            };
            let n = meta & !63 | ((note + if self.player.crouched { 24 } else { 1 }) % 25);
            self.world.set_block(p, id, n);
            self.world
                .set_container(p, Container::NoteBlock { note: n & 63 });
            self.play_note(p, n);
            return;
        }
        if !carrying
            && id == 580
            && self
                .inventory
                .held()
                .is_some_and(|s| matches!(s.id, 16387 | 16529))
        {
            self.ignite_tnt(p, false);
            self.damage_held(1);
            return;
        }
        if id == JUKEBOX
            && !(carrying && self.player.crouched)
            && let Some(Container::Jukebox(record)) = self.world.container(p)
        {
            if let Some(record) = record {
                self.drop_stack(
                    ItemStack::new(record, 1),
                    effects::center(p) + DVec3::Y,
                    DVec3::ZERO,
                );
                self.world.set_container(p, Container::Jukebox(None));
                self.sounds.push((p, "records.stop"));
                return;
            } else if !carrying
                && let Some(stack) = self
                    .inventory
                    .held()
                    .filter(|s| (18384..=18395).contains(&s.id))
            {
                self.world
                    .set_container(p, Container::Jukebox(Some(stack.id)));
                if !self.player.creative {
                    self.inventory.take_one();
                }
                self.sounds.push((
                    p,
                    [
                        "records.13",
                        "records.cat",
                        "records.blocks",
                        "records.chirp",
                        "records.far",
                        "records.mall",
                        "records.mellohi",
                        "records.stal",
                        "records.strad",
                        "records.ward",
                        "records.wait",
                        "records.dog",
                    ][usize::from(stack.id - 18384)],
                ));
                return;
            }
        }
        if !self.player.crouched {
            match id {
                CAKE | PUMPKIN_PIE if self.player.health < 20 => {
                    let (slices, hp) = if id == CAKE { (6, 3) } else { (4, 5) };
                    self.player.heal(hp);
                    if meta >= slices - 1 {
                        self.world.set_block(p, AIR, 0);
                    } else {
                        self.world.set_block(p, id, meta + 1);
                    }
                    return;
                }
                _ if self.open_tile_entity(p) => return,
                REPEATER_IDLE | REPEATER_ACTIVE => {
                    self.world
                        .set_block(p, id, meta & 3 | meta.wrapping_add(4) & 12);
                    return;
                }
                LEVER_COBBLE_STONE => {
                    self.world.set_block(p, id, meta ^ 16);
                    self.sounds.push((p, "random.click"));
                    return;
                }
                id if block_props::is_button(id) => {
                    if meta & 8 == 0 {
                        self.world.set_block(p, id, meta | 8);
                        self.button_releases.insert(
                            p,
                            self.ticks + if matches!(id, 471 | 472) { 10 } else { 20 },
                        );
                        self.sounds.push((p, "random.click"));
                    }
                    return;
                }
                90 | 91 | 570 | 572 | 573 => {
                    self.world.set_block(p, id, meta ^ 4);
                    self.sounds.push((
                        p,
                        if meta & 4 == 0 {
                            "random.door_open"
                        } else {
                            "random.door_close"
                        },
                    ));
                    return;
                }
                590 | 591 | 594..=597 => {
                    let lower = if id.is_multiple_of(2) {
                        p
                    } else {
                        p.offset(Direction::Down)
                    };
                    if self.world.block(lower) != id & !1 {
                        return;
                    }
                    let toggled = self.world.meta(lower) ^ 4;
                    self.world.set_block(lower, id & !1, toggled);
                    let upper = lower.offset(Direction::Up);
                    if self.world.block(upper) == id | 1 {
                        self.world.set_block(upper, id | 1, toggled);
                    }
                    self.sounds.push((
                        lower,
                        if self.drop_rng.next_boolean() {
                            "random.door_open"
                        } else {
                            "random.door_close"
                        },
                    ));
                    return;
                }
                _ => {}
            }
        }
        if carrying {
            let dest = p.offset(hit.face);
            if let Some(id) = self.place_held_object(dest, hit.face) {
                events.push(SimEvent::BlockPlaced { pos: dest, id });
            }
            return;
        }
        if self.place_painting(hit) || self.use_held_item() {
            return;
        }
        let Some(stack) = self.inventory.held() else {
            return;
        };
        if matches!(stack.id, 16387 | 16529) {
            let pos = p.offset(hit.face);
            if self.world.block(pos) == AIR && self.world.set_block(pos, FIRE, 0) {
                if !self.player.creative {
                    let limit = self
                        .registry
                        .items
                        .iter()
                        .find(|i| i.id == stack.id)
                        .map_or(64, |i| i.max_damage);
                    let i = self.inventory.active_slot_index();
                    let slot = &mut self.inventory.slots[i];
                    if let Some(s) = slot {
                        s.meta += 1;
                        if s.meta as u16 > limit {
                            *slot = None;
                        }
                    }
                }
                events.push(SimEvent::BlockPlaced {
                    pos,
                    id: self.world.block(pos),
                });
            }
            return;
        }
        self.place_held_block(hit, stack, events);
    }
    fn placement_face(&self, face: Direction, rotation: u8) -> Direction {
        match self.placement_mode {
            PlacementMode::Default => face,
            PlacementMode::Auto if self.player.pitch.abs() > 45. => {
                if self.player.pitch > 0. {
                    Direction::Up
                } else {
                    Direction::Down
                }
            }
            PlacementMode::Horizontal | PlacementMode::Auto => [
                Direction::North,
                Direction::East,
                Direction::South,
                Direction::West,
            ][rotation as usize],
            PlacementMode::Vertical => {
                if self.player.pitch >= 0. {
                    Direction::Up
                } else {
                    Direction::Down
                }
            }
        }
    }
    fn place_held_block(&mut self, hit: RaycastHit, stack: ItemStack, events: &mut Vec<SimEvent>) {
        let p = hit.pos;
        let meta = self.world.meta(p);
        let Some(mut id) = placed_block(&self.registry, stack.id) else {
            return;
        };
        if stack.id == 16451 {
            id = if hit.face == Direction::Up {
                710
            } else if hit.face == Direction::Down {
                return;
            } else {
                711
            };
        }
        if id == AIR || !self.world.blocks.palette.contains(&id) {
            return;
        }
        if (590..=599).contains(&id) {
            id &= !1;
        }
        let hit_y = self.player.eye().y + self.player.look().y * hit.distance - f64::from(p.y);
        let data = stack.meta as u8;
        if id == self.world.block(p)
            && block_props::is_slab(id)
            && meta & !3 == data
            && ((meta & 3 == 0 && hit_y >= 0.5 - 1. / 4096.)
                || (meta & 3 == 2 && hit_y <= 0.5 + 1. / 4096.))
        {
            if !physics::bounds_at(&self.world, p, id, data | 1).intersects(&self.player.bounds()) {
                self.world.set_block(p, id, data | 1);
                if !self.player.creative {
                    self.inventory.take_one();
                }
                events.push(SimEvent::BlockPlaced { pos: p, id });
            }
            return;
        }
        let q = if self.world.blocks.is_replaceable(self.world.block(p)) {
            p
        } else {
            p.offset(hit.face)
        };
        if !self.world.contains(q) || !self.world.blocks.is_replaceable(self.world.block(q)) {
            return;
        }
        let rotation = ((self.player.yaw / 90.).round() as i32).rem_euclid(4) as u8;
        let upper = hit.face == Direction::Down
            || (Direction::HORIZONTAL.contains(&hit.face) && hit_y > 0.5);
        let place_face = self.placement_face(hit.face, rotation);
        let meta = match id {
            280..=287 => {
                data & !12
                    | match place_face {
                        Direction::East | Direction::West => 4,
                        Direction::North | Direction::South => 8,
                        _ => 0,
                    }
            }
            id if block_props::is_slab(id) => data & !3 | if upper { 2 } else { 0 },
            id if block_props::is_stairs(id) => {
                [2, 1, 3, 0][rotation as usize] | if upper { 8 } else { 0 }
            }
            570..=574 => {
                (match hit.face {
                    Direction::South => 1,
                    Direction::North => 0,
                    Direction::East => 3,
                    Direction::West => 2,
                    _ => [0, 3, 1, 2][rotation as usize],
                }) | if upper { 8 } else { 0 }
            }
            id if matches!(
                id,
                TORCH_COAL | REDSTONE_TORCH_ACTIVE | REDSTONE_TORCH_IDLE | LEVER_COBBLE_STONE
            ) || block_props::is_button(id) =>
            {
                if !self.world.blocks.is_solid(self.world.block(p)) {
                    return;
                }
                match hit.face {
                    Direction::East => 1,
                    Direction::West => 2,
                    Direction::South => 3,
                    Direction::North => 4,
                    Direction::Up if block_props::is_button(id) => 6,
                    Direction::Down if block_props::is_button(id) => 5,
                    Direction::Up if id == LEVER_COBBLE_STONE => {
                        5 + u8::from(rotation.is_multiple_of(2))
                    }
                    Direction::Up => 5,
                    Direction::Down if id == LEVER_COBBLE_STONE => {
                        7 + u8::from(rotation.is_multiple_of(2))
                    }
                    _ => return,
                }
            }
            590..=599 => {
                let left = Direction::HORIZONTAL[((rotation + 1) % 4) as usize];
                let right = left.opposite();
                let support = |dir| {
                    [q, q.offset(Direction::Up)]
                        .into_iter()
                        .filter(|&block| {
                            self.world
                                .blocks
                                .is_solid(self.world.block(block.offset(dir)))
                        })
                        .count()
                };
                let door_at = |dir| self.world.block(q.offset(dir)) == id;
                let mirrored = if door_at(left) && !door_at(right) {
                    self.world.meta(q.offset(left)) & 8 == 0
                } else {
                    let (l, r) = (support(left), support(right));
                    !(l > 0 && hit.face == right) && ((r > 0 && hit.face == left) || r > l)
                };
                let facing = (rotation + 1) % 4;
                let hinge = if mirrored {
                    facing.wrapping_sub(1) & 3 | 12
                } else {
                    facing
                };
                hinge
                    | if id == 594 {
                        (15 - (data & 15)) << 4
                    } else {
                        0
                    }
            }
            610 => rotation,
            70 if hit.face.is_horizontal() && self.world.blocks.is_solid(self.world.block(p)) => {
                hit.face as u8
            }
            70 => return,
            512 => rotation & 1,
            550 => (hit.face as u8) << 1,
            REPEATER_IDLE | REPEATER_ACTIVE => (rotation + 2) & 3,
            290..=300 => data | 1,
            id if redstone::plate(id) => (hit.face.opposite() as u8) << 1 | data & 0xf0,
            500 | 520 | 521 | 561 | DISPENSER => {
                place_face as u8
                    | if id == 521 {
                        136
                    } else if id == 520 {
                        128
                    } else {
                        0
                    }
            }
            680..=683 => rotation | (data & 0xf0),
            790..=793 if self.player.pitch < -45. => Direction::Down as u8,
            790..=793 if self.player.pitch > 45. => Direction::Up as u8,
            790..=793 | 660..=663 | 670..=671 => [2, 5, 3, 4][rotation as usize],
            _ => stack.meta as u8,
        };
        let collides = |p, id| {
            self.world.blocks.is_collidable(id)
                && physics::bounds_at(&self.world, p, id, meta).intersects(&self.player.bounds())
        };
        if matches!(id, CAKE | PUMPKIN_PIE)
            && !self
                .world
                .blocks
                .is_solid(self.world.block(q.offset(Direction::Down)))
        {
            return;
        }
        if collides(q, id) {
            return;
        }
        if (590..=599).contains(&id) {
            let up = q.offset(Direction::Up);
            if !self.world.contains(up)
                || !self.world.blocks.is_replaceable(self.world.block(up))
                || !self
                    .world
                    .blocks
                    .is_solid(self.world.block(q.offset(Direction::Down)))
                || collides(up, id + 1)
            {
                return;
            }
            self.world.set_block(up, id + 1, meta);
        }
        if id == 610 {
            let h = q.offset(redstone::repeater_input(meta));
            if !self.world.blocks.is_replaceable(self.world.block(h))
                || ![q, h].into_iter().all(|b| {
                    self.world.contains(b)
                        && self
                            .world
                            .blocks
                            .is_solid(self.world.block(b.offset(Direction::Down)))
                })
            {
                return;
            }
            self.world.set_block(h, id, meta | 8);
        }
        if self.world.set_block(q, id, meta) {
            if (540..=542).contains(&id) {
                redstone::place_track(&mut self.world, q);
            }
            if (680..=683).contains(&id) {
                self.join_chest(q, id, meta);
            }
            if !self.player.creative {
                self.inventory.take_one();
            }
            events.push(SimEvent::BlockPlaced { pos: q, id });
        }
    }
    fn scheduled_blocks(&mut self) -> Vec<BlockPos> {
        let mut changed = self.world.take_changes();
        let activators = self.update_circuits(&mut changed);
        for p in changed {
            let id = self.world.block(p);
            if block_props::is_button(id) && self.world.meta(p) & 8 != 0 {
                self.button_releases
                    .entry(p)
                    .or_insert(self.ticks + if matches!(id, 471 | 472) { 10 } else { 20 });
            } else {
                self.button_releases.remove(&p);
            }
            for q in std::iter::once(p).chain(Direction::ALL.map(|d| p.offset(d))) {
                self.neighborhood_fluids(q);
                if self.world.block(q) == FIRE {
                    self.circuit_ticks
                        .entry((q, FIRE))
                        .or_insert(self.ticks + 40);
                }
                if self.world.block(q) == 700 {
                    let delay = 60 - self.drop_rng.next_int_bounded(10)
                        + self.drop_rng.next_int_bounded(10);
                    self.circuit_ticks
                        .entry((q, 700))
                        .or_insert(self.ticks + delay as u64);
                }
                let id = self.world.block(q);
                let (flow, delay) = match id {
                    FLUID_WATER_FLOWING | FLUID_WATER_STILL => (FLUID_WATER_FLOWING, 5),
                    FLUID_LAVA_FLOWING | FLUID_LAVA_STILL => (FLUID_LAVA_FLOWING, 30),
                    _ => {
                        self.pending.insert(q);
                        continue;
                    }
                };
                self.fluid_ticks
                    .entry((q, flow))
                    .or_insert(self.ticks + delay - 1);
            }
        }
        self.button_releases.retain(|&p, deadline| {
            if *deadline > self.ticks {
                return true;
            }
            let id = self.world.block(p);
            if block_props::is_button(id) && self.world.meta(p) & 8 != 0 {
                self.world.set_block(p, id, self.world.meta(p) & !8);
                self.sounds.push((p, "random.click"));
            }
            false
        });
        let due: Vec<_> = self
            .fluid_ticks
            .extract_if(.., |_, tick| *tick <= self.ticks)
            .map(|(key, _)| key)
            .collect();
        for (p, flow) in due {
            let id = self.world.block(p);
            if id == flow || id == flow + 1 {
                self.flow(p, flow);
            }
        }
        if !self.ticks.is_multiple_of(4) {
            return activators;
        }
        for p in std::mem::take(&mut self.pending) {
            let id = self.world.block(p);
            let down = p.offset(Direction::Down);
            match id {
                SAND | GRAVEL
                    if self.world.contains(down)
                        && self.world.blocks.is_replaceable(self.world.block(down)) =>
                {
                    let m = self.world.meta(p);
                    self.world.set_block(p, AIR, 0);
                    let handle = self.entities.spawn_extended(
                        entities::WorldEntityKind::FallingBlock,
                        effects::center(p),
                        DVec3::ZERO,
                    );
                    let data = self.entities.data_mut(handle).unwrap();
                    data.insert("Tile".into(), bta_core::nbt::NbtTag::Short(id as i16));
                    data.insert(
                        "TileData".into(),
                        bta_core::nbt::NbtTag::Short(i16::from(m)),
                    );
                    data.insert("hasRemovedBlock".into(), bta_core::nbt::NbtTag::Byte(1));
                }
                TORCH_COAL => {
                    let dir = match self.world.meta(p) & 7 {
                        1 => Direction::West,
                        2 => Direction::East,
                        3 => Direction::North,
                        4 => Direction::South,
                        _ => Direction::Down,
                    };
                    if !self.world.blocks.is_solid(self.world.block(p.offset(dir))) {
                        self.world.set_block(p, AIR, 0);
                        self.drop_stack(
                            ItemStack::new(block_item(&self.registry, TORCH_COAL), 1),
                            DVec3::new(p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5),
                            DVec3::ZERO,
                        );
                    }
                }
                _ => {}
            }
        }
        activators
    }
    fn flow(&mut self, p: BlockPos, flowing: u16) {
        let still = flowing + 1;
        let water = flowing == FLUID_WATER_FLOWING;
        let step = if water { 1 } else { 2 };
        let level = |w: &World, p| match w.block(p) {
            id if id == still || id == flowing => w.meta(p) & 15,
            _ => 16,
        };
        let mut depth = level(&self.world, p);
        let down = p.offset(Direction::Down);
        if depth > 0
            && water
            && (self.world.blocks.is_solid(self.world.block(down)) || level(&self.world, down) == 0)
            && Direction::HORIZONTAL
                .iter()
                .filter(|&&d| level(&self.world, p.offset(d)) == 0)
                .count()
                >= 2
        {
            self.world.set_block(p, still, 0);
            depth = 0;
        }
        if depth > 0 {
            let above = level(&self.world, p.offset(Direction::Up));
            let feed = if above < 16 {
                8
            } else {
                Direction::HORIZONTAL
                    .into_iter()
                    .map(|d| {
                        let n = level(&self.world, p.offset(d));
                        if (8..16).contains(&n) { 0 } else { n }
                    })
                    .min()
                    .unwrap()
                    + step
            };
            if feed > 7 && above >= 16 {
                self.world.set_block(p, AIR, 0);
                return;
            }
            if feed != depth {
                self.world.set_block(p, flowing, feed);
                depth = feed;
            }
        }
        let can_replace = |w: &World, q| {
            w.contains(q) && w.blocks.is_replaceable(w.block(q)) && !w.blocks.is_liquid(w.block(q))
        };
        if can_replace(&self.world, down) {
            self.world.set_block(down, flowing, 8);
            return;
        }
        if depth > 0 && self.world.blocks.is_liquid(self.world.block(down)) {
            return;
        }
        let depth = if depth >= 8 { 1 } else { depth + step };
        if depth > 7 {
            return;
        }
        let directions = spread_directions(&self.world, p, flowing, (8 - depth) / step);
        for (i, d) in Direction::HORIZONTAL.into_iter().enumerate() {
            let q = p.offset(d);
            if directions & (1 << i) != 0 && can_replace(&self.world, q) {
                self.world.set_block(q, flowing, depth);
            }
        }
    }
    pub fn step(&mut self, input: InputFrame) -> io::Result<Vec<SimEvent>> {
        // Load all chunks needed by this input before mutating player or clock state.
        let mut dest = self.player.position;
        for cmd in &input.commands {
            if matches!(cmd, InputCommand::Respawn) && self.player.dead {
                dest = self.bed_spawn.map_or(self.spawn_position, effects::center);
            }
            if let InputCommand::Teleport(p) = cmd {
                let v = DVec3::from(*p);
                if v.is_finite() && v.abs().max_element() < 30_000_000. {
                    dest = v;
                }
            }
        }
        let center = column(dest);
        self.world.ensure_chunks((-1..=1).flat_map(|z| {
            (-1..=1).map(move |x| ChunkPos {
                x: center.x + x,
                z: center.z + z,
            })
        }))?;
        self.world.load_entities(&mut self.entities);
        self.entities.begin_tick();
        self.on_death();
        self.sounds.clear();
        for cmd in input.commands.iter().cloned() {
            self.command(cmd)
        }
        let was_sleeping = self.player.sleeping;
        let old = self.player.position;
        if self.seated.is_some_and(|p| self.world.block(p) != 611) {
            self.seated = None;
        }
        if !self.player.sleeping && self.seated.is_none() {
            self.player.tick(&self.world, &input);
        }
        self.on_death();
        let mut events = Vec::new();
        let old_feet = old.floor().as_ivec3();
        let new_feet = self.player.position.floor().as_ivec3();
        let water = |v: glam::IVec3| {
            matches!(
                self.world.block(BlockPos {
                    x: v.x,
                    y: v.y,
                    z: v.z
                }),
                FLUID_WATER_FLOWING | FLUID_WATER_STILL
            )
        };
        if old_feet != new_feet && !water(old_feet) && water(new_feet) {
            self.particle(ParticleKind::Splash, self.player.position);
        }
        // BTA repeats a held creative click at ticksPerSecond / 5.
        let creative_click = self.creative_attack_repeat == 0;
        self.creative_attack_repeat =
            if self.player.creative && input.attack_held && self.screen.is_none() {
                if creative_click {
                    3
                } else {
                    self.creative_attack_repeat - 1
                }
            } else {
                0
            };
        let hit = self.target();
        let actor = if input.attack_held || input.use_pressed {
            self.actor_target(hit)
        } else {
            None
        };
        if !self.player.dead && !self.player.sleeping && self.screen.is_none() && input.attack_held
        {
            if let Some((id, kind)) = actor {
                self.mining = None;
                self.attack_actor(id, kind);
            } else if self.player.held_object.is_none()
                && let Some(hit) = hit
            {
                if !self.player.creative || creative_click {
                    self.mine(hit, &mut events);
                }
            } else {
                self.mining = None;
            }
        } else {
            self.mining = None;
        }
        if !self.player.dead && !self.player.sleeping && self.screen.is_none() && input.use_pressed
        {
            let carrying = self.player.held_object.is_some();
            let used = actor.is_some_and(|(id, kind)| self.use_actor(id, kind))
                || !carrying && (self.use_bucket() || self.launch_held());
            if !used {
                if let Some(hit) = hit {
                    self.use_block(hit, &mut events);
                } else if !carrying
                    && let Some((pos, face)) = self.easy_bridge_target()
                    && let Some(stack) = self.inventory.held()
                {
                    let hit = RaycastHit {
                        pos,
                        face,
                        distance: self.player.eye().distance(effects::center(pos)),
                    };
                    self.place_held_block(hit, stack, &mut events);
                } else if !carrying {
                    self.use_held_item();
                }
            }
        }
        if events
            .iter()
            .any(|event| matches!(event, SimEvent::BlockPlaced { .. }))
        {
            self.player.swing_arm();
        }
        self.player.update_equip(self.displayed_item());
        if self.player.grounded {
            let d = self.player.position - old;
            self.count_stat(
                "minecraft:travel_walk",
                (d.x.hypot(d.z) * 100.).round() as i64,
            );
            self.walked += d.x.hypot(d.z);
            if self.walked >= 1. {
                self.walked %= 1.;
                let p = self.player.position - DVec3::Y * 0.01;
                let p = BlockPos {
                    x: p.x.floor() as i32,
                    y: p.y.floor() as i32,
                    z: p.z.floor() as i32,
                };
                if self.world.block(p) == 700
                    && self.drop_rng.next_int_bounded(4) == 0
                    && !self.player.armor[3].is_some_and(|i| i.id == 16429)
                {
                    self.world.set_block(
                        p,
                        if self.world.meta(p) & 15 != 0 {
                            MUD
                        } else {
                            DIRT
                        },
                        0,
                    );
                }
                events.push(SimEvent::Footstep {
                    pos: p,
                    id: self.world.block(p),
                });
            }
        }
        self.ticks += 1;
        if self.rule_or("doDaylightCycle", true) {
            self.seasons.time = self.seasons.time.wrapping_add(1);
        }
        if let Some(s) = &mut self.world.storage {
            s.level.time = self.seasons.time;
            s.level.total_time = s.level.total_time.wrapping_add(1);
        }
        if was_sleeping {
            self.tick_sleep();
        }
        let cycling = self.rule_or("doWeatherCycle", true);
        self.weather_manager.tick(
            self.world.generator.world_type,
            self.seasons.season(),
            cycling,
        );
        self.weather_manager.environmental_tick(
            &mut self.world,
            self.seasons.season(),
            &self.entities,
            self.player.bounds(),
        );
        self.weather_manager.update_day(self.seasons.time);
        self.update_camera_fog();
        let feet = self.player.position.floor().as_ivec3();
        let feet = BlockPos {
            x: feet.x,
            y: feet.y,
            z: feet.z,
        };
        if self.world.block(feet) == PORTAL_NETHER
            || self.world.block(feet.offset(Direction::Up)) == PORTAL_NETHER
        {
            self.particle(ParticleKind::Portal, self.player.position);
            if self.portal_cooldown == 0 {
                self.portal_request = portal::destination(self.dimension, self.player.position);
            }
            self.portal_cooldown = 10;
        } else {
            self.portal_cooldown = self.portal_cooldown.saturating_sub(1);
        }
        self.clouds.tick(self.seasons.time);
        self.tick_held_object();
        self.update_sensors();
        let activators = self.scheduled_blocks();
        self.grow_random_blocks();
        self.tick_machines();
        // Items emitted by a pulse enter the next basket collection pass.
        for p in activators {
            self.fire_activator(p);
        }
        if input.sneak || self.player.dead {
            self.dismount();
        }
        if let Some(seat) =
            self.entities
                .tick_vehicles(&self.world, self.mounted, &input, self.player.velocity)
        {
            self.player.position = seat;
            self.player.velocity = DVec3::ZERO;
            self.player.fall_distance = 0.;
        } else {
            self.mounted = None;
        }
        for (pos, power) in self
            .entities
            .update_hostiles(&self.world, &mut self.player, self.ticks)
        {
            self.explode_with_terrain(pos, power, self.rule_or("mobGriefing", true));
        }

        let mob_griefing = self.rule_or("mobGriefing", true);
        for (pos, size, from_mob) in self.entities.tick_extra(&mut self.world, &mut self.player) {
            self.explode_with_terrain(pos, size, !from_mob || mob_griefing);
        }
        for (kind, pos) in self.entities.ambient_particles() {
            self.particle(kind, pos);
        }
        self.entities.animals(&mut self.world, mob_griefing);
        self.natural_spawning();
        let pickup_position = if self.player.dead {
            DVec3::splat(f64::INFINITY)
        } else {
            self.player.position
        };
        if self.item_clumping {
            self.entities.clump_drops(&self.registry);
        }
        for stack in self.entities.tick(
            &self.world,
            pickup_position,
            &mut self.inventory,
            &self.registry,
        ) {
            self.receive_item(stack, false);
            events.push(SimEvent::Pickup(stack));
        }
        Ok(events)
    }
}

/// Propagate the direction of each shortest path to an outlet. Where there
/// is no reachable outlet all unblocked horizontal neighbors receive fluid.
fn spread_directions(world: &World, p: BlockPos, flowing: u16, radius: u8) -> u8 {
    spread_paths(
        p,
        radius,
        |q| {
            let id = world.block(q);
            world.contains(q)
                && (world.blocks.is_replaceable(id) || world.blocks.is_liquid(id))
                && !((id == flowing || id == flowing + 1) && world.meta(q) == 0)
        },
        |q| world.contains(q) && world.blocks.is_replaceable(world.block(q)),
    )
}

pub(crate) fn spread_paths(
    p: BlockPos,
    radius: u8,
    open: impl Fn(BlockPos) -> bool,
    drain: impl Fn(BlockPos) -> bool,
) -> u8 {
    if radius == 0 {
        return 0;
    }
    let mut visited = BTreeSet::from([p]);
    let mut frontier = std::collections::BTreeMap::from([(p, 0u8)]);
    let mut adjacent = 0;
    for distance in 1..=radius {
        let mut next = std::collections::BTreeMap::new();
        for (from, path) in frontier {
            for (i, dir) in Direction::HORIZONTAL.into_iter().enumerate() {
                let q = from.offset(dir);
                if visited.contains(&q) || !open(q) {
                    continue;
                }
                let mask = if distance == 1 { 1 << i } else { path };
                *next.entry(q).or_insert(0u8) |= mask;
                if distance == 1 {
                    adjacent |= mask;
                }
            }
        }
        let mut drains = 0;
        for (&q, &path) in &next {
            let down = q.offset(Direction::Down);
            if drain(down) {
                drains |= path;
            }
        }
        if drains != 0 {
            return drains;
        }
        visited.extend(next.keys().copied());
        frontier = next;
    }
    adjacent
}
