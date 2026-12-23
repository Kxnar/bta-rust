//! One call to step advances one authoritative 50 ms tick.
mod activator;
mod actors;
mod beds;
mod blocks;
pub use blocks::debug_face_support;
mod carry;
pub mod clone_blocks;
mod commands;
mod effects;
pub(crate) mod farming;
mod fluids;
mod interaction;
mod item_editor;
pub mod maps;
pub mod nbt_editor;
pub use item_editor::ItemEditor;
mod layers;
mod lightning;
mod matcher;
mod mechanics;
mod paintings;
mod persistence;
mod portals;
mod progression;
mod scheduler;
mod signs;
mod spawning;
pub(crate) use spawning::SpawnBiome;
mod tiles;
mod treecapitator;
mod vents;
#[cfg(test)]
mod weather_tests;
#[cfg(test)]
mod world_rule_tests;

pub(crate) use blocks::ember_fling;
pub use commands::FillMode;
pub use effects::{ParticleEvent, ParticleKind};
pub(crate) use layers::has_layer_support;
pub use lightning::VisibleBolt;
pub use paintings::{PAINTING_BORDERS, painting_border_texture};
pub(crate) use paintings::{painting_border, painting_box, painting_has_wall, painting_normal};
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
    /// Entity.moveTo resets the rider's previous position as well.
    CartEjected,
    BlockBroken {
        pos: BlockPos,
        id: u16,
    },
    BlockPlaced {
        pos: BlockPos,
        id: u16,
    },
    /// Play the placement sound of a block a tool just changed.
    BlockPlacementSound {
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
    WorldSound {
        key: &'static str,
        at: DVec3,
        volume: f32,
        pitch: f32,
    },
    LandingSound {
        id: u16,
        at: DVec3,
    },
    PlayerHurtSound {
        at: DVec3,
        pitch: f32,
        fatal: bool,
    },
    StatusMessage {
        key: &'static str,
    },
    PlayerDeath {
        key: &'static str,
    },
    Record {
        pos: BlockPos,
        event: Option<&'static str>,
    },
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
    Facing,
    Side,
}
pub struct Sim {
    maps: maps::Maps,
    pub world: World,
    pub player: Player,
    pub inventory: Inventory,
    pub seasons: SeasonState,
    pub dimension: i32,
    /// `Player.timeUntilPortal`: standing in a portal keeps it at 10.
    pub(crate) portal_cooldown: u16,
    /// `Player.inPortal`, set by `handlePortal` during collision checks.
    in_portal: bool,
    /// `Player.portalColor` as a `DyeColor.blockMeta`.
    portal_color: u8,
    /// `Player.timeInPortal`/`prevTimeInPortal`: the 80-tick portal charge.
    pub time_in_portal: f32,
    pub prev_time_in_portal: f32,
    /// The target dimension once the charge completes (`Minecraft.usePortal`).
    portal_request: Option<i32>,
    portal_charging: bool,
    /// `PortalHandler.rand` (unseeded in Java) for new portal orientation.
    portal_rng: bta_core::rng::JavaRandom,
    pub weather_manager: WeatherManager,
    lightning: lightning::Lightning,
    pub entities: Entities,
    pub registry: Arc<RegistryBundle>,
    pub mining: Option<Mining>,
    attack_was_held: bool,
    creative_attack_repeat: u8,
    /// `PlayerController.swingCooldown`: ticks before an unforced swing.
    swing_cooldown: u8,
    pub item_clumping: bool,
    pub placement_mode: PlacementMode,
    pub placement_rotation: Option<[f32; 2]>,
    pub easy_bridge: bool,
    feedback: Vec<String>,
    pub screen: Option<Screen>,
    pub ticks: u64,
    smoothed_sky_darkness: [f32; 2],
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
    machine_rng: machines::MachineRandom,
    item_rng: bta_core::rng::JavaRandom,
    drop_rng: bta_core::rng::JavaRandom,
    tnt_launch_rng: bta_core::rng::JavaRandom,
    sounds: Vec<(BlockPos, &'static str)>,
    pending_world_sounds: Vec<SimEvent>,
    switch_sounds: Vec<(BlockPos, bool)>,
    sound_rng: bta_core::rng::JavaRandom,
    projectile_sound_rng: bta_core::rng::JavaRandom,
    progress: progression::Progress,
    bed_spawn: Option<BlockPos>,
    /// `Player.lastDeathPoint` (SAVE-12).
    last_death: Option<BlockPos>,
    seated: Option<BlockPos>,
    cart_screen: Option<u64>,
    /// Index into [`crate::art::ART`] used by the next placed painting (synched
    /// player data in BTA, not saved).
    pub selected_painting_art: u8,
    painting_picker: bool,
    item_editor: Option<ItemEditor>,
    sign_editor: Option<BlockPos>,
    pub(crate) mounted: Option<u64>,
    rider_yaw_delta: f32,
    pub turn_with_vehicle: bool,
    spawn_rng: bta_core::rng::JavaRandom,
    random_lcg: i32,
    cave_sound_counter: u16,
    cave_sound: Option<(BlockPos, f32)>,
    particles: effects::ParticleQueue,
    pub(crate) game_rules: bta_core::nbt::Compound,
    rubyglass_ticks: BTreeMap<BlockPos, u64>,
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
        let seed = world.generator.seed;
        // The Player constructor stands on the saved supporting block.
        let mut p = DVec3::new(x as f64 + 0.5, (y + 1) as f64, z as f64 + 0.5);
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
        if let Some(tile) = player
            .held_object
            .as_mut()
            .and_then(|held| held.entity.as_mut())
        {
            world.blocks.load_trommel(tile);
        }
        world.ensure_chunk(column(player.position))?;
        let mut entities = Entities::default();
        world.load_entities(&mut entities);
        let kind = world.generator.world_type;
        let mut weather_manager = WeatherManager::new(kind);
        if let Some(storage) = &world.storage {
            weather_manager.restore(&storage.dimension.weather);
        }
        let point = |[x, y, z]: [&str; 3]| {
            Some(BlockPos {
                x: original_player.get_int(x)?,
                y: original_player.get_int(y)?,
                z: original_player.get_int(z)?,
            })
        };
        let bed_spawn = point(["SpawnX", "SpawnY", "SpawnZ"]);
        let last_death = point(["LastDeathX", "LastDeathY", "LastDeathZ"]);
        // Player.tick spawns the pig saved with its rider and mounts it (SAVE-04).
        let mounted = original_player
            .get("Vehicle")
            .filter(|t| matches!(t.get_string("id"), Some("minecraft:pig" | "Pig")))
            .filter(|t| entities.load(t))
            .map(|_| entities.last_id());
        let mut sim = Self {
            maps: maps::Maps::default(),
            bed_spawn,
            last_death,
            fog_brightness: Default::default(),
            clouds: atmosphere::Clouds::new(world.generator.seed),
            spawn_position: p,
            death_processed: false,
            machine_rng: machines::MachineRandom::new(world.generator.seed),
            item_rng: bta_core::rng::JavaRandom::new(world.generator.seed),
            drop_rng: bta_core::rng::JavaRandom::new(world.generator.seed),
            tnt_launch_rng: bta_core::rng::JavaRandom::new(world.generator.seed),
            sounds: Vec::new(),
            pending_world_sounds: Vec::new(),
            switch_sounds: Vec::new(),
            sound_rng: bta_core::rng::JavaRandom::new(world.generator.seed ^ 0x5eed),
            projectile_sound_rng: bta_core::rng::JavaRandom::new(world.generator.seed ^ 0x5eed),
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
            item_editor: None,
            sign_editor: None,
            mounted,
            rider_yaw_delta: 0.0,
            turn_with_vehicle: true,
            spawn_rng: bta_core::rng::JavaRandom::new(world.generator.seed),
            random_lcg: bta_core::rng::JavaRandom::new(world.generator.seed).next_int(),
            cave_sound_counter: bta_core::rng::JavaRandom::new(world.generator.seed)
                .next_int_bounded(12000) as u16,
            cave_sound: None,
            particles: Default::default(),
            game_rules: Default::default(),
            rubyglass_ticks: Default::default(),
            powered_doors: Default::default(),
            button_releases: Default::default(),
            world,
            player,
            inventory,
            original_player,
            seasons: kind.season_config().state(time),
            dimension: kind.dimension(),
            portal_cooldown: 10,
            in_portal: false,
            portal_color: portal::PURPLE,
            time_in_portal: 0.,
            prev_time_in_portal: 0.,
            portal_request: None,
            portal_charging: false,
            portal_rng: bta_core::rng::JavaRandom::new(seed ^ 0x5DEECE66D),
            weather_manager,
            lightning: lightning::Lightning::new(seed),
            entities,
            registry,
            mining: None,
            creative_attack_repeat: 0,
            swing_cooldown: 0,
            attack_was_held: false,
            item_clumping: true,
            placement_mode: PlacementMode::Default,
            placement_rotation: None,
            easy_bridge: true,
            feedback: Vec::new(),
            screen: None,
            ticks: 0,
            smoothed_sky_darkness: [0.; 2],
            block_ticks: Default::default(),
            falling_spawns: Vec::new(),
            destroy_delay: 0,
        };
        sim.player.dwarf = sim.rule("dwarfMode");
        if sim.original_player.get("Pos").is_none() {
            // Minecraft.changeWorld: a new player starts clear of any block.
            sim.raise_player();
        }
        sim.wake_loaded_player()?;
        sim.tick_maps(false)?;
        Ok(sim)
    }
    pub fn precipitation_at(&self, position: BlockPos) -> Option<crate::Weather> {
        self.weather()
            .current
            .precipitation_at(&self.world, position)
    }
    /// `WeatherManager.overrideWeather`; an omitted duration or power is rolled.
    pub fn override_weather(
        &mut self,
        weather: crate::Weather,
        duration: Option<i64>,
        power: Option<f32>,
    ) {
        self.weather_manager
            .override_from_command(weather, duration, power, &mut self.drop_rng);
    }
    pub fn weather(&self) -> WeatherSnapshot {
        self.weather_manager.snapshot()
    }
    /// World state for living-mob updates this tick.
    pub(crate) fn mob_env(&self) -> crate::entities::MobEnv {
        let kind = self.world.generator.world_type;
        let weather = self.weather();
        crate::entities::MobEnv {
            sky_darkness: self.sky_darkness(0.),
            weather: weather.current,
            weather_power: weather.power,
            has_sky: kind.has_sky(),
            nether: kind.is_nether(),
        }
    }
    pub fn sky_darkness(&self, partial: f32) -> u8 {
        self.sky_darkness_at(self.seasons, partial)
    }
    pub fn sky_darkness_at(&self, season: SeasonState, partial: f32) -> u8 {
        let kind = self.world.generator.world_type;
        let angle = kind.celestial_angle(&season, partial);
        let weather = self.weather();
        let reduction =
            f32::from(weather.current.light_subtracted()) * weather.intensity * weather.power;
        atmosphere::sky_darkness(kind, angle, reduction)
    }
    pub fn ambient_brightness(&self, partial: f32) -> f32 {
        let partial = if self.rule_or("doDaylightCycle", true) {
            partial
        } else {
            1.
        };
        let angle = self
            .world
            .generator
            .world_type
            .celestial_angle(&self.seasons, partial);
        let cos = crate::math::trig(angle * std::f32::consts::PI * 2., true);
        let mut sunlight = 1. - (1. - (cos * 2. + 0.2)).clamp(0., 1.);
        let weather = self.weather();
        let rain_fade = 1. - f64::from(weather.strength() * 5.) / 16.;
        if matches!(
            weather.current,
            crate::Weather::Rain | crate::Weather::Storm
        ) {
            sunlight = (f64::from(sunlight) * rain_fade) as f32;
        }
        if weather.current == crate::Weather::Storm {
            sunlight = (f64::from(sunlight) * rain_fade) as f32;
        }
        sunlight * 0.8 + 0.2
    }
    pub fn smoothed_sky_darkness(&self, partial: f32) -> f32 {
        let [previous, current] = self.smoothed_sky_darkness;
        previous + (current - previous) * partial
    }
    /// Skip the lightmap transition after a still capture jumps the clock.
    pub fn settle_sky_darkness(&mut self) {
        self.smoothed_sky_darkness = [f32::from(self.sky_darkness(1.)); 2];
    }
    fn tick_smoothed_sky_darkness(&mut self) {
        let target = f32::from(self.sky_darkness(1.));
        let current = self.smoothed_sky_darkness[1];
        self.smoothed_sky_darkness = if (current - target).abs() > 1.5 {
            [target; 2]
        } else {
            [current, target + (current - target) * 0.99]
        };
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
        self.atmosphere_at(self.seasons, render_distance_chunks)
    }
    pub fn atmosphere_at(
        &self,
        season: SeasonState,
        render_distance_chunks: u32,
    ) -> AtmosphereState {
        let eye = BlockPos::from_coords(self.player.eye().to_array());
        let kind = self.world.generator.world_type;
        let angle = kind.celestial_angle(&season, 0.);
        let temperature = self.world.temperature_at(eye.x, eye.z).unwrap_or(0.5) as f32;
        let weather = self.weather();
        let mut sky = atmosphere::sky_color(angle, temperature, season.season());
        sky = weather.current.modify_sky_color(sky, weather.strength());
        if self.lightning.flicker > 0 {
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
    /// `PlayerController.swingItem`.
    fn swing_item(&mut self, force: bool) {
        if self.swing_cooldown != 0 && !force {
            return;
        }
        self.player.swing_arm();
        self.swing_cooldown = 5;
    }
    fn command(&mut self, cmd: InputCommand) -> io::Result<()> {
        if self.player.dead && !matches!(cmd, InputCommand::Respawn | InputCommand::SetTime(_)) {
            return Ok(());
        }
        match cmd {
            InputCommand::Respawn => {
                if self.player.dead {
                    self.respawn()?;
                }
            }
            InputCommand::PickCreative(id) => {
                self.select_creative(id);
            }
            InputCommand::PickBlock { pos: [x, y, z] } => {
                self.pick_block(BlockPos { x, y, z }, false)
            }
            InputCommand::PickBlockWithData { pos: [x, y, z] } => {
                self.pick_block(BlockPos { x, y, z }, true)
            }
            InputCommand::StoreItem {
                player_slot,
                container_slot,
            } => self.container_transfer(container_slot, Some(player_slot)),
            InputCommand::TakeItem { container_slot } => {
                self.container_transfer(container_slot, None)
            }
            InputCommand::SelectHotbar(i) => {
                if self.player.held_object.is_none() {
                    self.inventory.select(i);
                }
            }
            InputCommand::SetGamemode(mode) => {
                self.player.gamemode = mode;
                if !mode.has_player_flight() {
                    self.player.flying = false;
                }
            }
            InputCommand::ToggleGamemode => {
                self.player.set_creative(!self.player.creative());
                if !self.player.creative() {
                    self.player.flying = false;
                }
            }
            InputCommand::CycleHotbarRow { reverse } => {
                if self.player.held_object.is_none() {
                    self.inventory.cycle_hotbar_row(reverse);
                }
            }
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
                // Player.setNoclip refuses takeoff while riding. Enabling it
                // adds a small lift to the existing motion, disabling preserves it.
                if self.player.gamemode.has_player_flight()
                    && (self.player.flying || !self.is_riding())
                {
                    self.player.flying = !self.player.flying;
                    if self.player.flying {
                        self.player.velocity.y += 0.07900000363588333;
                    }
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
                    self.crafted_recipe(
                        out,
                        name.starts_with("minecraft:workbench/acid_conversion_"),
                    );
                }
            }
            InputCommand::DropItem | InputCommand::DropStack => {
                if self.player.held_object.is_some() {
                    self.drop_held_object();
                } else if let Some(s) = match cmd {
                    InputCommand::DropStack => {
                        let index = self.inventory.active_slot_index();
                        self.inventory.slots[index].take()
                    }
                    _ => self.inventory.take_one(),
                } {
                    self.throw_player_stack(s);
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
                if crate::save_state::in_world(pos) {
                    self.wake_up();
                    self.dismount();
                    self.player.fall_distance = 0.;
                    self.player.position = pos;
                    self.player.velocity = DVec3::ZERO;
                    self.player.grounded = false;
                }
            }
        }
        Ok(())
    }
    fn rule(&self, name: &str) -> bool {
        self.rule_or(name, false)
    }
    fn emit_player_death(&mut self, events: &mut Vec<SimEvent>) {
        if let Some(key) = self.player.death_message.take() {
            events.push(SimEvent::PlayerDeath { key });
        }
    }

    fn emit_player_hurt_sound(&mut self, events: &mut Vec<SimEvent>) {
        if let Some((at, fatal)) = self.player.pending_hurt_sound.take() {
            let base = if self.rule("dwarfMode") { 2.0 } else { 1.0 };
            let pitch = (self.sound_rng.next_float() - self.sound_rng.next_float()) * 0.2 + base;
            events.push(SimEvent::PlayerHurtSound { at, pitch, fatal });
        }
    }

    fn on_death(&mut self) {
        if !self.player.dead || self.death_processed {
            return;
        }
        // Commands can mark the player dead without going through hurt.
        self.player.begin_death(None, false);
        // Player.onDeath: permanent death turns Hardcore into Spectator (WORLD-01).
        if self.player.gamemode.has_perma_death() {
            self.player.gamemode = crate::Gamemode::Spectator;
        }
        self.wake_up();
        self.dismount();
        self.last_death = Some(BlockPos::from_coords(self.player.position.to_array()));
        self.drop_held_object();
        self.death_processed = true;
        // STAT-20: Player.onDeath adds one to the death statistic.
        self.count_stat("minecraft:deaths", 1);
        self.screen = None;
        self.mining = None;
        if !self.rule("keepInventory") {
            let lifetime = self.rule_integer("playerItemDespawnDelay", 720);
            for item in std::mem::take(&mut self.inventory)
                .slots
                .into_iter()
                .chain(std::mem::take(&mut self.player.armor))
                .flatten()
            {
                // STAT-20: each dropItem call adds to the drop statistic.
                self.count_stat("minecraft:drop", 1);
                let angle = f64::from(self.drop_rng.next_float()) * std::f64::consts::TAU;
                let speed = f64::from(self.drop_rng.next_float()) * 0.5;
                self.entities.spawn_item(
                    item,
                    self.player.eye(),
                    DVec3::new(-angle.sin() * speed, 0.2, angle.cos() * speed),
                    lifetime,
                    true,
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
        self.react_to_changes(self.ticks.saturating_sub(1));
        self.button_releases.retain(|&p, deadline| {
            if *deadline > self.ticks {
                return true;
            }
            let id = self.world.block(p);
            if block_props::is_button(id) && self.world.meta(p) & 8 != 0 {
                self.world.set_block(p, id, self.world.meta(p) & !8);
                self.switch_sounds.push((p, false));
            }
            false
        });
        self.tick_pending(&mut activators);
        self.react_to_changes(self.ticks);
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
            if here != id || !self.area_loaded(p, 8) {
                continue;
            }
            self.scheduled_update(p, id, activators);
        }
    }
    /// Apply neighbor callbacks for every changed block until the world
    /// settles. Java runs these synchronously inside `setBlock`.
    fn react_to_changes(&mut self, base: u64) {
        for _ in 0..16 {
            self.drop_removed_spawners();
            let updates = std::mem::take(&mut self.world.extended_updates);
            let mut changed = self.world.take_changes();
            if changed.is_empty() && updates.is_empty() {
                return;
            }
            self.circuit_reactions(&mut changed, base);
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
                    self.neighbor_changed(p, q, base);
                }
            }
            for (p, update) in updates {
                use crate::redstone::NeighborUpdate;
                match update {
                    NeighborUpdate::Through(face) => self.notify_through(p, face, base),
                    NeighborUpdate::Vertical => {
                        self.notify_through(p, Direction::Up, base);
                        self.notify_through(p, Direction::Down, base);
                    }
                    NeighborUpdate::Shell => {
                        // diamondD2Shell: six axial and twelve diagonal cells, once each.
                        for (i, face) in Direction::ALL.into_iter().enumerate() {
                            for &d in &Direction::ALL[i..] {
                                if d != face.opposite() {
                                    self.neighbor_changed(p, p.offset(face).offset(d), base);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Second half of NeighborUpdates.diamondD2SingleDir. The first six
    /// neighbors are handled by the normal change or the synchronous click.
    fn notify_through(&mut self, p: BlockPos, face: Direction, base: u64) {
        let center = p.offset(face);
        for d in Direction::ALL {
            if d != face.opposite() {
                self.neighbor_changed(p, center.offset(d), base);
            }
        }
    }

    /// `onNeighborChanged` of `q` after `p` changed (`onPlacedByWorld` when they
    /// are the same cell).
    fn neighbor_changed(&mut self, p: BlockPos, q: BlockPos, base: u64) {
        let id = self.world.block(q);
        if id == AIR {
            return;
        }
        if id == THERMAL_VENT {
            self.update_vent_stack(q, p == q);
        } else if id == SUGARCANE {
            self.check_cane_support(q);
        } else if id == CACTUS && p == q {
            // Growth can put a new segment beside a pre-existing solid block.
            self.check_plant_support(q);
        } else if id == PORTAL_NETHER && q != p {
            // PORTAL-03: BlockLogicPortal.onNeighborChanged.
            self.world.portal_neighbor_changed(q);
        }
        if q != p {
            self.check_block_support_at(q, id, |w| w.block(p));
            if matches!(
                id,
                CACTUS | ALGAE | MUSHROOM_BROWN | MUSHROOM_RED | 310..=323 | 330..=335 | 690..=691
            ) {
                self.check_plant_support(q);
            }
            if matches!(id, 210 | 700) {
                self.check_farmland_cover(q);
            }
        }
        if matches!(
            id,
            FLUID_WATER_FLOWING
                | FLUID_WATER_STILL
                | FLUID_LAVA_FLOWING
                | FLUID_LAVA_STILL
                | FLUID_ACID_FLOWING
                | FLUID_ACID_STILL
                | 230
                | SPONGE_WET
        ) {
            self.neighborhood_fluids(q, q != p);
        }
        let id = self.world.block(q);
        if matches!(
            id,
            FLUID_WATER_FLOWING
                | FLUID_WATER_STILL
                | FLUID_LAVA_FLOWING
                | FLUID_LAVA_STILL
                | FLUID_ACID_FLOWING
                | FLUID_ACID_STILL
        ) && self.schedule_fluid_from(q, base)
        {
            return;
        }
        match id {
            FIRE | FIRE_COLD | FIRE_SULFURIC => self.schedule_tick(q, id, base + 40),
            700 => {
                if !self.block_ticks.contains(q, 700) {
                    let delay = 60 - self.drop_rng.next_int_bounded(10)
                        + self.drop_rng.next_int_bounded(10);
                    self.schedule_tick(q, 700, base + delay as u64);
                }
            }
            MAGMA | BRIMTHAW => {
                // Placement and neighbor callbacks both draw the delay, even
                // when the scheduler already has an entry for this position.
                let delay =
                    20 + self.drop_rng.next_int_bounded(5) - self.drop_rng.next_int_bounded(5);
                self.schedule_tick(q, id, base + delay as u64);
            }
            MUD | MUD_BAKED => self.schedule_tick(q, id, base + 5),
            // INV-21: BlockLogicChest.onNeighborChanged.
            682 | 683 if q != p => self.check_chest_other_half(q),
            // BlockLogicFallingBlock.tickDelay
            SAND | GRAVEL => self.schedule_tick(q, id, base + 3),
            // BlockLogicMatcher.onNeighborChanged and onPlaced*.
            crate::redstone::MATCHER | crate::redstone::MATCHER_ACTIVE => {
                self.schedule_tick(q, id, base + 2)
            }
            _ => {}
        }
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
    fn tick_player_body(
        &mut self,
        input: &InputFrame,
        dwarf: bool,
        old: DVec3,
        events: &mut Vec<SimEvent>,
    ) {
        if !self.player.sleeping && self.seated.is_none() {
            // Entity.rideTick clears the previous motion before Player.tick.
            if self.mounted.is_some() {
                self.player.velocity = DVec3::ZERO;
            }
            self.player.allow_sprinting = self.allows_sprinting();
            let travel = if self.world.generator.world_type.is_hot()
                && self
                    .mounted
                    .and_then(|id| self.entities.rider_stats(id))
                    .is_some_and(|(kind, _, _)| kind == entities::WorldEntityKind::Boat)
            {
                crate::player::Travel::Boat
            } else {
                crate::player::Travel::Normal
            };
            self.player.tick_body(
                &self.world,
                input,
                self.weather_manager.snapshot().current,
                travel,
                dwarf,
            );
            self.player_block_contacts();
            self.emit_player_hurt_sound(events);
            if self.mounted.is_none() && self.player.movement_stats.landed > 3.0 {
                let at = self.player.position;
                let below = BlockPos::from_coords((at - DVec3::Y * 0.2).to_array());
                let id = self.world.block(below);
                if id != AIR {
                    events.push(SimEvent::LandingSound { id, at });
                }
            }
            self.record_player_movement();
            self.tick_last_death();
        } else {
            self.player.tick_body(
                &self.world,
                &InputFrame::default(),
                self.weather_manager.snapshot().current,
                crate::player::Travel::Stationary,
                dwarf,
            );
            if std::mem::take(&mut self.player.startled) {
                self.wake_up();
            }
            self.emit_player_hurt_sound(events);
        }
        if self.player.acid_wear != 0 {
            self.particle(
                ParticleKind::AcidBurst {
                    width: 0.6,
                    height: 1.8,
                },
                self.player.position,
            );
            for index in 0..self.inventory.slots.len() {
                if let Some(id) = crate::inventory::corrode_tool(
                    &mut self.inventory.slots[index],
                    self.player.acid_wear,
                    &self.registry,
                ) {
                    self.item_stat(id, "broken", 1);
                }
            }
        }
        self.on_death();
        self.emit_player_death(events);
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
    }

    pub fn step(&mut self, mut input: InputFrame) -> io::Result<Vec<SimEvent>> {
        self.world.begin_population_tick();
        // Load all chunks needed by this input before mutating player or clock state.
        let mut dest = self.player.position;
        for cmd in &input.commands {
            if let InputCommand::Teleport(p) = cmd {
                let v = DVec3::from(*p);
                if crate::save_state::in_world(v) {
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
        let mut events = Vec::new();
        self.emit_player_hurt_sound(&mut events);
        self.on_death();
        self.emit_player_death(&mut events);
        self.sounds.clear();
        self.switch_sounds.clear();
        let deferred = input.defer_hotbar_controls;
        for cmd in input
            .commands
            .clone()
            .into_iter()
            .filter(|cmd| !deferred || !cmd.selects_hotbar())
        {
            let respawned = self.player.dead && matches!(cmd, InputCommand::Respawn);
            self.command(cmd)?;
            if respawned {
                // The new player's view replaces the one this frame captured.
                (input.yaw, input.pitch) = (None, None);
            }
        }
        let dwarf = self.rule("dwarfMode");
        // Mob.baseTick removes the body on death tick 21, before travel.
        if self.player.death_ticks() == Some(20) {
            for puff in self.player.death_puffs() {
                if self.particles.len() == 4096 {
                    self.particles.pop_front();
                }
                self.particles.push_back(puff);
            }
        }
        let was_sleeping = self.player.sleeping;
        let old = self.player.position;
        // Minecraft.runTick processes clicks before the local player's travel.
        let launch = (self.player.eye(), input.left_handed);
        self.check_armor_sound(old);
        if self.dimension == 1 {
            self.award("enter_nether");
        }
        // STAT-20: Player.tick adds one to the play time statistic.
        self.count_stat("minecraft:playtime", 1);
        if self.seated.is_some_and(|p| self.world.block(p) != 611) {
            self.seated = None;
        }
        // World.updateEntity updates a vehicle before recursively ticking its
        // rider. Keep the rider's previous motion available to EntityMinecart.
        // Entity.rideTick checks the preceding Player.tick's sneak state.
        // The cart still moves with its passenger before that check.
        let sneaking_cart = self.mounted.filter(|&id| {
            (input.sneak || self.player.crouched)
                && self
                    .entities
                    .rider_stats(id)
                    .is_some_and(|(kind, _, _)| kind == entities::WorldEntityKind::Minecart)
        });
        let can_ride = (!input.sneak || sneaking_cart.is_some())
            && !self.player.dead
            && !self.player.sleeping
            && self.seated.is_none();
        // A seat skips travel, so move_player never applies the camera's turn.
        if self.seated.is_some() || (can_ride && (self.mounted.is_some() || input.use_pressed)) {
            self.player.apply_look(&input);
            input.yaw = None;
            input.pitch = None;
            input.look_delta = [0.; 2];
        }
        // The click that starts riding also precedes travel. Cache the pick so
        // that a use press still performs only one block and one entity ray.
        let clicked = (can_ride && input.use_pressed).then(|| {
            let hit = self.target();
            (hit, self.actor_target(hit))
        });
        let mount_click = clicked
            .and_then(|(_, actor)| actor)
            .is_some_and(|(_, kind)| {
                use entities::WorldEntityKind::{Boat, Minecart, Mob};
                matches!(kind, Boat | Minecart | Mob(entities::MobSpecies::Pig))
            });
        let defer_rider_tick = can_ride && (self.mounted.is_some() || mount_click);
        if !defer_rider_tick {
            self.tick_player_body(&input, dwarf, old, &mut events);
        }
        // `PlayerController.tick` decrements the swing cooldown first.
        self.swing_cooldown = self.swing_cooldown.saturating_sub(1);
        // BTA repeats a held click at ticksPerSecond / 5.
        let creative_click = input
            .attack_click
            .map_or(self.creative_attack_repeat == 0, |click| {
                click != AttackClick::Inactive
            });
        let opening_hit = input.attack_held && !self.attack_was_held;
        if !input.attack_suppressed {
            self.attack_was_held = input.attack_held;
            self.creative_attack_repeat = if input.attack_held && self.screen.is_none() {
                if creative_click {
                    3
                } else {
                    self.creative_attack_repeat.saturating_sub(1)
                }
            } else {
                0
            };
        }
        let (hit, actor) = clicked.unwrap_or_else(|| {
            let hit = self.target();
            let actor = if input.attack_held || input.use_pressed {
                self.actor_target(hit)
            } else {
                None
            };
            (hit, actor)
        });
        let attacking = !input.attack_suppressed
            && !self.player.dead
            && !self.player.sleeping
            && self.screen.is_none()
            && input.attack_held;
        if attacking {
            // `Minecraft.clickMouse` force-swings on a tile with empty arms, and on an
            // entity or miss when Auto Hit is on, even while carrying a block. Windowed
            // input encodes Auto Hit as `AttackClick::Any`; tests that omit
            // `attack_click` keep the default.
            let auto_hit = input
                .attack_click
                .is_none_or(|click| click == AttackClick::Any);
            let swing = if hit.is_some() && actor.is_none() {
                self.player.held_object.is_none()
            } else {
                auto_hit
            };
            if creative_click && swing {
                self.swing_item(true);
            }
        }
        // PlayerController: a Spectator (`!canInteract`) swings but neither attacks nor mines.
        let interact = self.player.gamemode.can_interact();
        if interact && attacking {
            if let Some((id, kind)) = actor {
                self.mining = None;
                self.destroy_delay = self.destroy_delay.saturating_sub(1);
                if input
                    .attack_click
                    .is_none_or(|click| click == AttackClick::Any)
                {
                    self.attack_actor(id, kind);
                }
            } else if self.player.held_object.is_none()
                && let Some(hit) = hit
            {
                if self.player.creative() {
                    if creative_click {
                        self.mine(hit, opening_hit, &mut events);
                    }
                } else {
                    // `continueDestroyBlock` attempts `swingItem(false)` before
                    // the destroy-delay countdown.
                    self.swing_item(false);
                    if self.destroy_delay > 0 {
                        self.destroy_delay -= 1;
                    } else {
                        self.mine(hit, opening_hit, &mut events);
                    }
                }
            } else if hit.is_none() {
                self.mining = None;
                self.destroy_delay = self.destroy_delay.saturating_sub(1);
            }
            // A held attack over a block leaves progress and delay intact while carrying.
        } else if !input.attack_suppressed {
            self.mining = None;
            // `stopDestroyBlock` also counts the delay down.
            self.destroy_delay = self.destroy_delay.saturating_sub(1);
        }
        if interact
            && !self.player.dead
            && !self.player.sleeping
            && self.screen.is_none()
            && input.use_pressed
            && !actor.is_some_and(|(id, kind)| {
                // `Player.useCurrentItemOnEntity` swings after a successful interact or item use.
                let used = self.use_actor(id, kind);
                if used {
                    self.player.swing_arm();
                }
                used
            })
        {
            let held_before = self.inventory.held();
            let events_before = events.len();
            let mut tile_used = false;
            if let Some(hit) = hit.filter(|_| actor.is_none()) {
                if self.use_block_from(hit, &mut events, launch) {
                    self.player.swing_arm();
                    tile_used = true;
                }
            } else if self.player.held_object.is_none()
                && !self.launch_held(launch)
                && !self.use_bucket(&mut events)
            {
                if actor.is_none()
                    && let Some((pos, face)) = self.easy_bridge_target()
                    && let Some(stack) = self.inventory.held()
                {
                    let hit = RaycastHit {
                        pos,
                        face,
                        distance: self.player.eye().distance(effects::center(pos)),
                    };
                    self.place_held_block_at(hit, stack, 0.5, &mut events);
                } else {
                    self.use_held_item();
                }
            }
            // `Minecraft.clickMouse` (MODEL-13): after a use on a tile, a surviving stack
            // whose count changed snaps the hand down. After the use-on-nothing
            // fallback, any changed or consumed stack does.
            tile_used |= events[events_before..]
                .iter()
                .any(|event| matches!(event, SimEvent::BlockPlaced { .. }));
            let held_after = self.inventory.held();
            let changed = |a: Option<ItemStack>, b: Option<ItemStack>| {
                a.map(|s| (s.id, s.count)) != b.map(|s| (s.id, s.count))
            };
            if let Some(before) = held_before
                && if tile_used {
                    held_after.is_some_and(|after| after.count != before.count)
                } else {
                    changed(held_before, held_after)
                }
            {
                self.player.reset_equip_progress();
            }
        }
        if events
            .iter()
            .any(|event| matches!(event, SimEvent::BlockPlaced { .. }))
        {
            self.player.swing_arm();
        }
        if input.defer_hotbar_controls {
            for cmd in input
                .commands
                .iter()
                .filter(|cmd| cmd.selects_hotbar())
                .cloned()
            {
                self.command(cmd)?;
            }
        }
        self.tick_maps(true)?;
        let displayed = self.inventory.held();
        // The registry lookup runs only when the held stack's damage changed.
        let slot = self.inventory.active_slot_index();
        let damageable = displayed.is_some_and(|d| {
            self.player.equip_damage_changed(d, slot) && self.item_max_damage(d.id) > 0
        });
        self.player.update_equip(displayed, slot, damageable);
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
                if id == 723 {
                    self.walk_on_ash(p);
                }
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
                self.activate_redstone_ore(p, id);
            }
        }
        self.ticks += 1;
        // WorldRenderer updates its lightmap before the world clock and weather tick.
        self.tick_smoothed_sky_darkness();
        self.record_nether_progress();
        if self.rule_or("doDaylightCycle", true) {
            self.seasons.time = self.seasons.time.wrapping_add(1);
        }
        if let Some(s) = &mut self.world.storage {
            s.level.time = self.seasons.time;
            s.level.total_time = s.level.total_time.wrapping_add(1);
        }
        if was_sleeping {
            self.tick_sleep_with_events(&mut events);
        }
        let cycling = self.rule_or("doWeatherCycle", true);
        self.tick_lightning();
        self.weather_manager.tick(
            self.world.generator.world_type,
            self.seasons.season(),
            cycling,
            &mut self.drop_rng,
        );
        self.world.load_weather = self.weather_manager.load_weather(self.seasons.season());
        self.update_camera_fog();
        self.tick_portal();
        self.clouds.tick(self.seasons.time);
        self.tick_held_object();
        self.update_sensors();
        let activators = self.scheduled_blocks();
        self.update_rubyglass_weight(&mut events);
        self.grow_random_blocks();
        self.weather_manager
            .update_day(self.seasons.time, &mut self.drop_rng);
        let (spawners, meshes) = self.tick_machines();
        // Items emitted by a pulse enter the next basket collection pass.
        for p in activators {
            self.fire_activator(p);
        }
        if (input.sneak && sneaking_cart.is_none()) || self.player.dead {
            self.dismount();
        }
        let env = self.mob_env();
        self.entities
            .tick_residency(&self.world, &env, self.player.position, self.mounted);
        let rider_pose = self.entities.tick_vehicles(
            &mut self.world,
            self.mounted.map(|id| (id, self.player.riding_height())),
            &input,
            self.player.velocity,
            &mut events,
        );
        for i in 0..self.entities.cart_smoke.len() {
            self.particle(ParticleKind::LargeSmoke, self.entities.cart_smoke[i]);
        }
        self.entities.cart_smoke.clear();
        if let Some(id) = sneaking_cart
            && self.mounted == Some(id)
            && self.player.crouched
            && let Some(pos) = self.entities.entity_position(id)
        {
            self.dismount();
            self.player.position = entities::Entities::cart_exit(&self.world, pos);
            events.push(SimEvent::CartEjected);
        } else if defer_rider_tick {
            self.tick_player_body(&input, dwarf, old, &mut events);
        }
        // Clicks and mining swing before `Player.updateAI`, matching `runTick`.
        self.player.advance_swing();
        if let Some((seat, rotation)) = rider_pose.filter(|_| self.mounted.is_some()) {
            // Entity.rideTick accumulates turns across ticks and applies up to ten degrees.
            self.rider_yaw_delta =
                (self.rider_yaw_delta + rotation + 180.0).rem_euclid(360.0) - 180.0;
            let turn = (self.rider_yaw_delta * 0.5).clamp(-10.0, 10.0);
            self.rider_yaw_delta -= turn;
            if self.turn_with_vehicle {
                self.player.yaw += turn;
            }
            self.record_mounted_travel(old, seat);
            // positionRider calls setPos and preserves the motion produced by
            // this ride tick for the next vehicle update.
            self.player.position = seat;
        } else {
            self.rider_yaw_delta = 0.0;
            self.mounted = None;
            self.end_riding();
        }
        self.entities.living_tick(&self.world, &env);
        for (pos, power) in self.entities.update_hostiles(
            &self.world,
            &mut self.player,
            self.ticks,
            env.sky_darkness,
        ) {
            let creeper = entities::Blast {
                source: entities::BlastSource::Mob(Some(crate::player::Assailant::mob(
                    entities::MobSpecies::Creeper,
                    pos,
                ))),
                flaming: false,
            };
            self.explode_from(pos, power, creeper);
        }

        let fishing = self.inventory.held().is_some_and(|s| s.id == FISHING_ROD);
        let effects = self.entities.tick_extra_with_rng(
            &mut self.world,
            &mut self.player,
            &env,
            fishing,
            &mut self.drop_rng,
            Some((&mut self.inventory, &self.registry)),
        );
        if effects.hit_fireball {
            self.award("hit_fireball");
        }
        if effects.triple_hit {
            self.award("triple_hit");
        }
        for stack in effects.pickups {
            self.picked_up_item(stack, true);
            events.push(SimEvent::Pickup(stack));
        }
        for hit in effects.ignitions {
            self.flaming_arrow_hit(hit);
        }
        for event in effects.particles {
            self.particle(event.kind, event.position);
        }
        for species in effects.player_kills {
            self.record_mob_kill(species);
        }
        for (pos, size, blast) in effects.blasts {
            self.explode_from(pos, size, blast);
        }
        self.spawn_falling_blocks();
        for (kind, pos) in self.entities.ambient_particles() {
            self.particle(kind, pos);
        }
        self.entities
            .tick_fireflies(&self.world, &env, &mut self.spawn_rng);
        self.entities.animals(&mut self.world, &mut events);
        self.natural_spawning();
        self.record_contacts();
        if !self.player.dead {
            for (stack, fully_collected) in self.entities.pickup_drops(
                self.player.bounds(),
                &mut self.inventory,
                &self.registry,
            ) {
                self.picked_up_item(stack, fully_collected);
                events.push(SimEvent::Pickup(stack));
            }
        }
        self.entities.tick_actors_with_player(
            &self.world,
            &mut self.player,
            self.item_clumping,
            self.inventory.held().map(|s| s.id),
            env.sky_darkness,
        );
        self.entities.cart_contacts(&mut self.player, self.mounted);
        self.entity_block_contacts();
        // Java ticks these tiles after all actors have finished moving.
        self.tick_meshes(&meshes);
        self.tick_spawners(spawners);
        self.recolor_portals_with_dye();
        self.mob_feedback(&mut events);
        if std::mem::take(&mut self.player.startled) {
            self.wake_up();
        }
        let fluid_events: Vec<_> = self.entities.fluid_events().collect();
        for entry in fluid_events {
            self.particle(entry.kind, entry.position);
        }
        self.emit_player_hurt_sound(&mut events);
        self.on_death();
        self.emit_player_death(&mut events);
        self.flush_player_stats();
        events.append(&mut self.pending_world_sounds);
        Ok(events)
    }

    /// Throw a stack from the player's hand or inventory cursor.
    pub fn throw_player_stack(&mut self, stack: ItemStack) {
        // Player.dropItem checks interaction before spawning an item entity.
        if stack.count == 0 || !self.player.gamemode.can_interact() {
            return;
        }
        self.count_stat("minecraft:drop", 1);
        let angle = f64::from(self.drop_rng.next_float() * std::f32::consts::TAU);
        let spread = f64::from(self.drop_rng.next_float() * 0.02);
        let lift = f64::from((self.drop_rng.next_float() - self.drop_rng.next_float()) * 0.1);
        let velocity = self.player.look() * 0.3
            + DVec3::new(angle.cos() * spread, 0.1 + lift, angle.sin() * spread);
        let lifetime = self.rule_integer("playerItemDespawnDelay", 720);
        self.entities.spawn_item(
            stack,
            self.player.eye() - DVec3::Y * 0.3,
            velocity,
            lifetime,
            true,
        );
    }

    fn mob_feedback(&mut self, events: &mut Vec<SimEvent>) {
        let first = events.len();
        for puff in self
            .entities
            .mob_feedback(&self.world, &self.registry, events)
        {
            self.particle(puff.kind, puff.position);
        }
        for event in &events[first..] {
            if let SimEvent::Footstep { pos, id, .. } = *event {
                self.activate_redstone_ore(pos, id);
            }
        }
    }
}
