//! One call to step advances one authoritative 50 ms tick.
mod actors;
mod carry;
mod commands;
mod effects;
mod farming;
mod interaction;
mod matcher;
mod mechanics;
mod paintings;
mod persistence;
mod progression;
mod scheduler;
mod signs;
mod spawning;
mod tiles;

pub use effects::{ParticleEvent, ParticleKind};
pub(crate) use paintings::painting_box;
#[cfg(test)]
pub(crate) use paintings::{painting_direction, painting_position};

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
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};
pub const TICKS_PER_SECOND: u32 = 20;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SimEvent {
    BlockBroken {
        pos: BlockPos,
        id: u16,
    },
    BlockPlaced {
        pos: BlockPos,
        id: u16,
    },
    /// A step sound for block `id` at `pos`, heard from `at` (the feet).
    Footstep {
        pos: BlockPos,
        id: u16,
        at: DVec3,
    },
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
    pub(crate) portal_cooldown: u16,
    portal_request: Option<portal::PortalDestination>,
    pub weather_manager: WeatherManager,
    pub entities: Entities,
    pub registry: Arc<RegistryBundle>,
    pub mining: Option<Mining>,
    creative_attack_repeat: u8,
    pub item_clumping: bool,
    pub placement_mode: PlacementMode,
    pub placement_rotation: Option<[f32; 2]>,
    pub easy_bridge: bool,
    feedback: Vec<String>,
    pub screen: Option<Screen>,
    pub ticks: u64,
    /// `World.tickNextTickList`.
    block_ticks: scheduler::TickQueue,
    /// Falling blocks created by scheduled updates join the entity list after
    /// this step's entity pass, as `World.entityJoinedWorld` does.
    falling_spawns: Vec<(BlockPos, u16)>,
    /// `PlayerController.destroyDelay`: ticks before the next block can be mined.
    destroy_delay: u8,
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
    sign_editor: Option<BlockPos>,
    mounted: Option<u64>,
    rider_yaw_delta: f32,
    pub turn_with_vehicle: bool,
    spawn_rng: bta_core::rng::JavaRandom,
    random_lcg: i32,
    cave_sound_counter: u16,
    cave_sound: Option<(BlockPos, f32)>,
    particles: effects::ParticleQueue,
    game_rules: bta_core::nbt::Compound,
    powered_doors: BTreeSet<BlockPos>,
    button_releases: BTreeMap<BlockPos, u64>,
    original_player: bta_core::nbt::NbtTag,
}
pub(crate) fn column(p: DVec3) -> ChunkPos {
    ChunkPos {
        x: (p.x.floor() as i32) >> 4,
        z: (p.z.floor() as i32) >> 4,
    }
}
impl Sim {
    /// Make entities from newly loaded chunks available before the next simulation step.
    pub fn sync_chunk_entities(&mut self) {
        self.world.load_entities(&mut self.entities);
    }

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
        if world.storage.is_some()
            && world
                .blocks
                .is_collidable(world.block(BlockPos { x, y, z }))
        {
            // Java saves the supporting block. Older native saves stored feet Y.
            p.y += 1.;
        } else if y <= 0 {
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
            sign_editor: None,
            mounted: None,
            rider_yaw_delta: 0.0,
            turn_with_vehicle: true,
            spawn_rng: bta_core::rng::JavaRandom::new(world.generator.seed),
            random_lcg: bta_core::rng::JavaRandom::new(world.generator.seed).next_int(),
            cave_sound_counter: bta_core::rng::JavaRandom::new(world.generator.seed)
                .next_int_bounded(12000) as u16,
            cave_sound: None,
            particles: Default::default(),
            game_rules: Default::default(),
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
            placement_rotation: None,
            easy_bridge: true,
            feedback: Vec::new(),
            screen: None,
            ticks: 0,
            block_ticks: Default::default(),
            falling_spawns: Vec::new(),
            destroy_delay: 0,
        };
        if sim.dimension == 1 {
            sim.award("enter_nether");
        }
        Ok(sim)
    }
    pub fn precipitation_at(&self, position: BlockPos) -> Option<crate::Weather> {
        if position.y < self.world.height(position.x, position.z)? {
            return None;
        }
        self.weather()
            .current
            .precipitation(self.world.biome_at(position)?)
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
        let eye = BlockPos::from_coords(self.player.eye().to_array());
        let light = self.world.packed_light(eye);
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
        let eye = BlockPos::from_coords(self.player.eye().to_array());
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
        AtmosphereState {
            celestial_angle: angle,
            sky_color: sky,
            fog_color: fog,
            star_brightness: atmosphere::star_brightness(angle),
            sunrise_sunset_color: atmosphere::world_sunrise_color(kind, angle),
            cloud_offset: self.clouds.offset(),
            cloud_height: kind.cloud_height(),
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
                    let angle = f64::from(self.drop_rng.next_float() * std::f32::consts::TAU);
                    let spread = f64::from(self.drop_rng.next_float() * 0.02);
                    let lift =
                        f64::from((self.drop_rng.next_float() - self.drop_rng.next_float()) * 0.1);
                    let velocity = self.player.look() * 0.3
                        + DVec3::new(angle.cos() * spread, 0.1 + lift, angle.sin() * spread);
                    self.entities.throw_player_item(
                        s,
                        self.player.eye() - DVec3::Y * 0.3,
                        velocity,
                    );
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
    /// Block reactions and `World.tickPendingTicks` for one tick.
    ///
    /// Changes made before the world tick (player actions, entities, random
    /// ticks and machines of the previous step) happened at Java runtime
    /// `ticks - 1`, when the synchronous neighbor callbacks would have
    /// scheduled their updates. Changes made by scheduled updates happen at
    /// `ticks`.
    fn scheduled_blocks(&mut self) -> Vec<BlockPos> {
        let mut activators = Vec::new();
        self.react_to_changes(self.ticks.saturating_sub(1), &mut activators);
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
        self.tick_pending(&mut activators);
        self.react_to_changes(self.ticks, &mut activators);
        activators
    }
    /// Queue a scheduled update the way `World.scheduleBlockUpdate` does:
    /// only when every chunk within eight blocks is loaded, and never twice
    /// for the same position and block.
    pub(super) fn schedule_tick(&mut self, p: BlockPos, id: u16, deadline: u64) {
        if self.area_loaded(p, 8) {
            self.block_ticks.schedule(p, id, deadline);
        }
    }
    #[cfg(test)]
    pub(crate) fn scheduled_deadline(&self, p: BlockPos, id: u16) -> Option<u64> {
        self.block_ticks.deadline(p, id)
    }
    /// `World.areBlocksLoaded` over the columns within `radius` of `p`.
    pub(super) fn area_loaded(&self, p: BlockPos, radius: i32) -> bool {
        let (x0, x1) = ((p.x - radius) >> 4, (p.x + radius) >> 4);
        let (z0, z1) = ((p.z - radius) >> 4, (p.z + radius) >> 4);
        (x0..=x1).all(|x| (z0..=z1).all(|z| self.world.has_chunk(ChunkPos { x, z })))
    }
    /// `World.tickPendingTicks(false)`: at most 1,000 due entries in deadline
    /// and creation order, each skipped unless its neighborhood is loaded and
    /// the block is unchanged.
    fn tick_pending(&mut self, activators: &mut Vec<BlockPos>) {
        let count = self.block_ticks.len().min(scheduler::MAX_TICKS_PER_STEP);
        for _ in 0..count {
            let Some((p, id)) = self.block_ticks.pop_due(self.ticks) else {
                break;
            };
            let here = self.world.block(p);
            // Rust keeps still fluid in place until its scheduled flow, where
            // BlockLogicFluidStill would already have become the flowing block.
            let fluid = matches!(id, FLUID_WATER_FLOWING | FLUID_LAVA_FLOWING) && here == id + 1;
            if !self.area_loaded(p, 8) || here != id && !fluid {
                continue;
            }
            self.scheduled_update(p, id, activators);
        }
    }
    /// Apply neighbor callbacks for every changed block until the world
    /// settles. Java runs these synchronously inside `setBlock`.
    fn react_to_changes(&mut self, base: u64, activators: &mut Vec<BlockPos>) {
        for _ in 0..16 {
            let mut changed = self.world.take_changes();
            if changed.is_empty() {
                return;
            }
            self.circuit_reactions(&mut changed, base, activators);
            for p in changed {
                let id = self.world.block(p);
                if block_props::is_button(id) && self.world.meta(p) & 8 != 0 {
                    self.button_releases
                        .entry(p)
                        .or_insert(base + if matches!(id, 471 | 472) { 10 } else { 20 });
                } else {
                    self.button_releases.remove(&p);
                }
                for q in std::iter::once(p).chain(Direction::ALL.map(|d| p.offset(d))) {
                    self.neighbor_changed(q, base);
                }
            }
        }
    }
    /// `onNeighborChanged` (and `onPlacedByWorld` for the changed block itself).
    fn neighbor_changed(&mut self, q: BlockPos, base: u64) {
        self.check_cane_support(q);
        self.neighborhood_fluids(q);
        let id = self.world.block(q);
        match id {
            FIRE => self.schedule_tick(q, FIRE, base + 40),
            700 => {
                if !self.block_ticks.contains(q, 700) {
                    let delay = 60 - self.drop_rng.next_int_bounded(10)
                        + self.drop_rng.next_int_bounded(10);
                    self.schedule_tick(q, 700, base + delay as u64);
                }
            }
            FLUID_WATER_FLOWING | FLUID_WATER_STILL => {
                self.schedule_tick(q, FLUID_WATER_FLOWING, base + 5)
            }
            FLUID_LAVA_FLOWING | FLUID_LAVA_STILL => {
                self.schedule_tick(q, FLUID_LAVA_FLOWING, base + 30)
            }
            // BlockLogicFallingBlock.tickDelay
            SAND | GRAVEL => self.schedule_tick(q, id, base + 3),
            OVERLAY_PEBBLES if !self.has_pebble_support(q) => {
                let count = u16::from(self.world.meta(q)) + 1;
                self.world.set_block(q, AIR, 0);
                self.drop_stack(
                    ItemStack::new(AMMO_PEBBLE, count),
                    effects::center(q),
                    DVec3::ZERO,
                );
            }
            TORCH_COAL | REDSTONE_TORCH_IDLE | REDSTONE_TORCH_ACTIVE => self.torch_support(q, id),
            // RAIL-02: BlockLogicRail.onNeighborChanged drops a rail without
            // a floor and flattens a slope whose upper end lost support.
            540..=542 => {
                let solid = |w: &World, d: Direction| w.blocks.is_solid(w.block(q.offset(d)));
                if !solid(&self.world, Direction::Down) {
                    self.world.set_block(q, AIR, 0);
                    self.drop_mined_item(q, ItemStack::new(id, 1));
                    return;
                }
                let m = self.world.meta(q);
                let shape = if id == 540 { m & 15 } else { m & 7 };
                let high = match shape {
                    2 => Some(Direction::East),
                    3 => Some(Direction::West),
                    4 => Some(Direction::North),
                    5 => Some(Direction::South),
                    _ => None,
                };
                if let Some(d) = high
                    && !solid(&self.world, d)
                {
                    self.world.set_block(q, id, u8::from(shape <= 3));
                }
            }
            // BlockLogicMatcher.onNeighborChanged and onPlaced*.
            crate::redstone::MATCHER | crate::redstone::MATCHER_ACTIVE => {
                self.schedule_tick(q, id, base + 2)
            }
            REPEATER_IDLE | REPEATER_ACTIVE | 512 => {
                // BlockLogicRepeater/BlockLogicTimer.onNeighborChanged: drop
                // the device when the block below no longer supports it.
                if !self
                    .world
                    .blocks
                    .is_solid(self.world.block(q.offset(Direction::Down)))
                {
                    self.world.set_block(q, AIR, 0);
                    let item = if id == 512 { 16524 } else { 16484 };
                    self.drop_mined_item(q, ItemStack::new(item, 1));
                }
            }
            _ => {}
        }
    }
    /// `BlockLogicTorch.onNeighborChanged`: a torch whose supporting face is
    /// gone (or whose metadata names no face) drops at once.
    fn torch_support(&mut self, q: BlockPos, id: u16) {
        let dir = match self.world.meta(q) & 7 {
            1 => Direction::West,
            2 => Direction::East,
            3 => Direction::North,
            4 => Direction::South,
            5 => Direction::Down,
            // Older Rust saves wrote floor torches with metadata 0.
            0 if id == TORCH_COAL => Direction::Down,
            _ => {
                self.drop_torch(q, id);
                return;
            }
        };
        if !self.world.blocks.is_solid(self.world.block(q.offset(dir))) {
            self.drop_torch(q, id);
        }
    }
    fn drop_torch(&mut self, q: BlockPos, id: u16) {
        self.world.set_block(q, AIR, 0);
        let item = if id == TORCH_COAL {
            TORCH_COAL
        } else {
            REDSTONE_TORCH_ACTIVE
        };
        self.drop_mined_item(q, ItemStack::new(block_item(&self.registry, item), 1));
    }
    /// `BlockLogicFallingBlock.tryToFall`.
    fn try_to_fall(&mut self, p: BlockPos, id: u16) {
        let can_fall = |w: &World, q: BlockPos| {
            let below = w.block(q);
            below == AIR || w.blocks.is_replaceable(below)
        };
        if !can_fall(&self.world, p.offset(Direction::Down)) {
            return;
        }
        if self.area_loaded(p, 32) {
            self.falling_spawns.push((p, id));
            return;
        }
        // Without the 32-block neighborhood Java drops the block at once and,
        // as in BTA 8.0.1, writes it into the first cell that stops the fall.
        self.world.set_block(p, AIR, 0);
        let mut check = p.offset(Direction::Down);
        while can_fall(&self.world, check) && check.y > 0 {
            check = check.offset(Direction::Down);
        }
        if check.y > 0 {
            self.world.set_block(check, id, 0);
        }
    }
    fn spawn_falling_blocks(&mut self) {
        for (p, id) in std::mem::take(&mut self.falling_spawns) {
            if self.world.block(p) != id {
                continue;
            }
            let handle = self.entities.spawn_extended(
                entities::WorldEntityKind::FallingBlock,
                effects::center(p),
                DVec3::ZERO,
            );
            let data = self.entities.data_mut(handle).unwrap();
            data.insert("Tile".into(), bta_core::nbt::NbtTag::Short(id as i16));
            // The scheduled fall creates its entity with metadata 0.
            data.insert("TileData".into(), bta_core::nbt::NbtTag::Short(0));
            data.insert("hasRemovedBlock".into(), bta_core::nbt::NbtTag::Byte(0));
        }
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
        self.world.begin_population_tick();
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
        self.sync_chunk_entities();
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
        let old_feet = BlockPos::from_coords(old.to_array());
        let new_feet = BlockPos::from_coords(self.player.position.to_array());
        let water = |pos| {
            matches!(
                self.world.block(pos),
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
                self.destroy_delay = self.destroy_delay.saturating_sub(1);
                self.attack_actor(id, kind);
            } else if self.player.held_object.is_none()
                && let Some(hit) = hit
            {
                if self.player.creative {
                    if creative_click {
                        self.mine(hit, &mut events);
                    }
                } else if self.destroy_delay > 0 {
                    self.destroy_delay -= 1;
                } else {
                    self.mine(hit, &mut events);
                }
            } else {
                self.mining = None;
                // Carrying something over a block skips `continueDestroyBlock`
                // entirely; anything else is `stopDestroyBlock`.
                if hit.is_none() {
                    self.destroy_delay = self.destroy_delay.saturating_sub(1);
                }
            }
        } else {
            self.mining = None;
            // `stopDestroyBlock` also counts the delay down.
            self.destroy_delay = self.destroy_delay.saturating_sub(1);
        }
        if !self.player.dead && !self.player.sleeping && self.screen.is_none() && input.use_pressed
        {
            let carrying = self.player.held_object.is_some();
            let used = actor.is_some_and(|(id, kind)| self.use_actor(id, kind))
                || !carrying
                    && (self.use_bucket()
                        || (hit.is_none()
                            || !self.inventory.held().is_some_and(|s| s.id == AMMO_PEBBLE))
                            && self.launch_held());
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
        }
        // `Entity.move` only counts walking (and steps) while not sneaking or riding.
        let riding = self.mounted.is_some() || self.seated.is_some() || self.player.sleeping;
        if !riding && !(input.sneak || self.player.crouched) {
            let reg = self.registry.clone();
            let overrides = |id| {
                reg.block_props(id)
                    .is_some_and(|b| b.tags.iter().any(|t| t == "OVERRIDE_STEPSOUND"))
            };
            let moved = self.player.position - old;
            if let Some((p, id)) = self.player.advance_steps(&self.world, overrides, moved) {
                // RED-12: onEntityWalking lights redstone ore.
                self.light_redstone(p, self.ticks);
                // `onEntityWalking`: farmland may revert to dirt (or mud when wet).
                if id == 700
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
                    id,
                    at: self.player.position,
                });
            }
        }
        self.ticks += 1;
        // Keep Debug exhibits stable while the player can still move and interact.
        if self.world.generator.world_type == WorldType::Debug {
            self.mob_feedback(&mut events);
            self.update_camera_fog();
            return Ok(events);
        }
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
        let feet = BlockPos::from_coords(self.player.position.to_array());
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
        if let Some((seat, rotation)) =
            self.entities
                .tick_vehicles(&self.world, self.mounted, &input, self.player.velocity)
        {
            // Entity.rideTick accumulates turns across ticks and applies up to ten degrees.
            self.rider_yaw_delta =
                (self.rider_yaw_delta + rotation + 180.0).rem_euclid(360.0) - 180.0;
            let turn = (self.rider_yaw_delta * 0.5).clamp(-10.0, 10.0);
            self.rider_yaw_delta -= turn;
            if self.turn_with_vehicle {
                self.player.yaw += turn;
            }
            self.player.position = seat;
            self.player.velocity = DVec3::ZERO;
            self.player.fall_distance = 0.;
        } else {
            self.rider_yaw_delta = 0.0;
            self.mounted = None;
        }
        for (pos, power) in self
            .entities
            .update_hostiles(&self.world, &mut self.player, self.ticks)
        {
            self.explode_with_terrain(pos, power, self.rule_or("mobGriefing", true));
        }

        let mob_griefing = self.rule_or("mobGriefing", true);
        let sky_darkness = self.sky_darkness(0.);
        for (pos, size, from_mob) in
            self.entities
                .tick_extra(&mut self.world, &mut self.player, sky_darkness)
        {
            self.explode_with_terrain(pos, size, !from_mob || mob_griefing);
        }
        self.spawn_falling_blocks();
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
        let seen = events.len();
        self.mob_feedback(&mut events);
        // Walking mobs light redstone ore through onEntityWalking too.
        let steps: Vec<_> = events[seen..]
            .iter()
            .filter_map(|e| match *e {
                SimEvent::Footstep {
                    pos, id: 390..=394, ..
                } => Some(pos),
                _ => None,
            })
            .collect();
        for p in steps {
            self.light_redstone(p, self.ticks.saturating_sub(1));
        }
        let water_entries: Vec<_> = self.entities.water_entries().collect();
        for entry in water_entries {
            self.particle(entry.kind, entry.position);
        }
        Ok(events)
    }

    fn mob_feedback(&mut self, events: &mut Vec<SimEvent>) {
        for puff in self
            .entities
            .mob_feedback(&self.world, &self.registry, events)
        {
            self.particle(puff.kind, puff.position);
        }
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
