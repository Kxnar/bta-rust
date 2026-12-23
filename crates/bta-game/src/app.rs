//! Live and headless render runner: the integration point for `bta-render`.
//!
//! [`run`] dispatches a resolved [`PlayOptions`] either to the native windowed client
//! ([`crate::live`]) or to the headless Vulkan offscreen runner ([`crate::headless`]).
//! This module also holds the pieces both share: renderer configuration, camera and
//! frame input construction, frame-time statistics and process memory readings.

use crate::{
    gui::{SystemInfo, photo::PhotoCamera},
    present::{
        effects::{ClientEffects, FrameOptions},
        entities,
    },
    scenario::{ScenarioWorld, TempDir},
};
use anyhow::{Context, Result};
use bta_assets::PreparedAssets;
use bta_render::{BtaRenderer, FrameCamera, FrameWorld, MeshOptions, RendererConfig};
use bta_world::{BlockPos, Sim, World, WorldType, ids};
use glam::{DVec3, Vec3};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Start audio for a play session (`headless` gives a silent engine).
pub(crate) fn audio_engine(
    assets: &PreparedAssets,
    headless: bool,
    volume: f32,
) -> bta_audio::AudioEngine {
    let engine = bta_audio::AudioEngine::new(assets, headless);
    engine.set_master_volume(volume);
    engine
}

pub(crate) fn apply_sound_volumes(
    engine: &bta_audio::AudioEngine,
    config: &crate::config::GameConfig,
) {
    use bta_audio::SoundCategory::*;
    engine.set_category_volume(Music, config.music_volume);
    for (category, key) in [
        (World, "vol_world"),
        (Weather, "vol_weather"),
        (Entity, "vol_entities"),
        (Cave, "vol_cave"),
        (Gui, "vol_gui"),
    ] {
        engine.set_category_volume(category, config.option_value(key, config.sfx_volume));
    }
}

/// Camera override: position plus yaw/pitch in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    pub(crate) pos: [f64; 3],
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
}

impl std::str::FromStr for Camera {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let parts: Vec<_> = s.split(',').map(str::trim).collect();
        let [x, y, z, yaw, pitch] = parts.as_slice() else {
            return Err("expected x,y,z,yaw,pitch".into());
        };
        let f = |v: &str| v.parse::<f64>().map_err(|e| format!("{v:?}: {e}"));
        let cam = Self {
            pos: [f(x)?, f(y)?, f(z)?],
            yaw: f(yaw)? as f32,
            pitch: f(pitch)? as f32,
        };
        if !cam.pos.iter().all(|v| v.is_finite()) || !cam.yaw.is_finite() || !cam.pitch.is_finite()
        {
            return Err("camera values must be finite".into());
        }
        Ok(cam)
    }
}

/// Window or offscreen target size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Resolution {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Default for Resolution {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
        }
    }
}

impl std::str::FromStr for Resolution {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (w, h) = s
            .split_once(['x', 'X'])
            .ok_or_else(|| "expected WIDTHxHEIGHT, e.g. 1280x720".to_string())?;
        let parse = |v: &str| v.trim().parse::<u32>().map_err(|e| format!("{v:?}: {e}"));
        let r = Self {
            width: parse(w)?,
            height: parse(h)?,
        };
        if !(16..=16384).contains(&r.width) || !(16..=16384).contains(&r.height) {
            return Err("resolution must be between 16 and 16384 per side".into());
        }
        Ok(r)
    }
}

impl std::fmt::Display for Resolution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Fully resolved `play` request (CLI flags merged over [`crate::config::GameConfig`]).
#[derive(Clone, Debug)]
pub(crate) struct PlayOptions {
    /// Existing save directory, or `None` to use `generated`.
    pub(crate) world: Option<PathBuf>,
    pub(crate) generated: (WorldType, i64),
    pub(crate) render_distance: u32,
    pub(crate) vsync: bool,
    pub(crate) force_software: bool,
    pub(crate) resolution: Resolution,
    pub(crate) headless: bool,
    pub(crate) camera: Option<Camera>,
    pub(crate) time: Option<i64>,
    pub(crate) screenshot: Option<PathBuf>,
    pub(crate) frames: Option<u32>,
    pub(crate) fov: f32,
    pub(crate) smooth_lighting: bool,
    pub(crate) greedy_meshing: bool,
    pub(crate) gpu_culling: bool,
    pub(crate) colorized_lightmap: bool,
    /// Draw the HUD into headless screenshots.
    pub(crate) hud: bool,
    /// Also draw the F3 debug overlay into headless screenshots (implies `hud`).
    pub(crate) f3: bool,
    /// Directory for scenario checkpoint screenshots.
    pub(crate) screenshot_dir: Option<PathBuf>,
    /// Play in this dimension (0 overworld, 1 Nether), travelling there on open.
    pub(crate) dimension: Option<i32>,
    /// `WeatherManager.overrideWeather(weather, 24000, 1.0)` on open.
    pub(crate) weather: Option<bta_world::Weather>,
    /// Screen opened over the world in headless captures.
    pub(crate) screen: Option<StartScreen>,
    /// Java `GameSettings.BRIGHTNESS` (`0` Moody, `0.5` Default, `1` Bright).
    pub(crate) brightness: f32,
    /// Java `GameSettings.GAMMA` (display exponent `1.5 - gamma`).
    pub(crate) gamma: f32,
    /// Java `GameSettings.GUI_SCALE` (`0` = Auto).
    pub(crate) gui_scale: u32,
    /// Colorblind assist mode (0..=4).
    pub(crate) colorblind: u8,
}

/// A GUI screen a headless capture opens over the world (`BtaVisualOracle` `screen`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum StartScreen {
    /// `ScreenPause` (Game Menu).
    Pause,
    /// `ScreenInventory` with the 3D player preview and 2x2 crafting.
    Inventory,
    /// `ScreenInventoryCreative`.
    Creative,
    /// `ScreenOptions(null, OptionsPages.GENERAL)`.
    #[value(name = "options_general")]
    OptionsGeneral,
    /// `ScreenOptions(null, OptionsPages.VIDEO)`.
    #[value(name = "options_video")]
    OptionsVideo,
    /// `ScreenOptions(null, OptionsPages.CONTROLS)`.
    #[value(name = "options_controls")]
    OptionsControls,
    /// `ScreenGuidebook(null)` (front cover).
    Guidebook,
    /// `ScreenPhotoMode()` (isometric orthographic camera).
    #[value(name = "photo_mode")]
    PhotoMode,
    /// `ScreenCreateWorld(null)` without a world loaded.
    #[value(name = "create_world")]
    CreateWorld,
    /// `ScreenAchievements(null, statsCounter)` (Overworld page).
    Achievements,
    /// `ScreenStats(null, statsCounter)` (General tab).
    Stats,
}

impl StartScreen {
    /// Screens that fully cover the world (no world needs to be rendered).
    pub(crate) fn covers_world(self) -> bool {
        matches!(self, Self::CreateWorld)
    }
}

impl PlayOptions {
    pub(crate) fn scenario_world(&self) -> ScenarioWorld {
        match &self.world {
            Some(path) => ScenarioWorld::CopySave { path: path.clone() },
            None => ScenarioWorld::generated(self.generated.0, self.generated.1),
        }
    }
}

/// An opened world plus the temp directory backing it (for generated worlds).
pub(crate) struct OpenedWorld {
    pub(crate) sim: Sim,
    pub(crate) temp: Option<TempDir>,
    /// Save directory backing `sim` (the real save, or the temp copy).
    pub(crate) save_root: PathBuf,
}

/// Open the requested world for play. Existing saves are opened in place (this is a
/// real play session, unlike scenarios); generated worlds use a throwaway save.
pub(crate) fn open_world(
    opts: &PlayOptions,
    assets: Option<&PreparedAssets>,
) -> Result<OpenedWorld> {
    let start = std::time::Instant::now();
    tracing::info!(generated = opts.world.is_none(), "opening world");
    let world = open_world_impl(opts, assets, false)?;
    tracing::info!(elapsed_ms = ms_since(start), world_type = ?world.sim.world.generator.world_type, "world loaded");
    Ok(world)
}

/// Like [`open_world`], but an existing save is copied to a temporary directory
/// first so headless runs never modify it.
pub(crate) fn open_world_isolated(
    opts: &PlayOptions,
    assets: Option<&PreparedAssets>,
) -> Result<OpenedWorld> {
    open_world_impl(opts, assets, true)
}

fn open_world_impl(
    opts: &PlayOptions,
    assets: Option<&PreparedAssets>,
    isolate: bool,
) -> Result<OpenedWorld> {
    let (world, temp, save_root) = match &opts.world {
        Some(path) if isolate => {
            let temp = TempDir::new("headless")?;
            let copy = temp.path().join("world");
            crate::config::copy_world_tree(path, &copy)
                .with_context(|| format!("copying {}", path.display()))?;
            let w = World::open_save_dir(&copy)
                .with_context(|| format!("opening copy of {}", path.display()))?;
            (w, Some(temp), copy)
        }
        Some(path) => (
            World::open_save_dir(path).with_context(|| format!("opening {}", path.display()))?,
            None,
            path.clone(),
        ),
        None => {
            let temp = TempDir::new("play")?;
            let (kind, seed) = opts.generated;
            let root = temp.path().join("world");
            let w = World::create_new(&root, "Generated", seed, kind)?;
            (w, Some(temp), root)
        }
    };
    let mut sim = match assets {
        Some(a) => Sim::with_registry(world, Arc::new(a.registry.clone()))?,
        None => Sim::new(world)?,
    };
    apply_world_overrides(&mut sim, opts)?;
    Ok(OpenedWorld {
        sim,
        temp,
        save_root,
    })
}

/// Saved player fields the client shows but the Sim does not model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SavedPlayerInfo {
    /// `Score`, shown on `ScreenPause` (`PlayerLocal.getScore`).
    pub(crate) score: i32,
}

/// Read [`SavedPlayerInfo`] from a save (`players/<LastPlayerUUID>.dat`, else the
/// `level.dat` `Player` compound). Defaults when unreadable.
pub(crate) fn saved_player_info(root: &std::path::Path) -> SavedPlayerInfo {
    let Ok(level) = bta_core::level::LevelData::from_world_dir(root) else {
        return SavedPlayerInfo::default();
    };
    let file = level
        .last_player_uuid
        .as_deref()
        .filter(|u| u.len() == 36 && u.bytes().all(|c| c == b'-' || c.is_ascii_hexdigit()))
        .and_then(|u| {
            bta_core::nbt::read_gzip_file(root.join("players").join(format!("{u}.dat"))).ok()
        })
        .map(|(_, t)| t);
    let Some(tag) = file.or_else(|| level.player.map(bta_core::nbt::NbtTag::Compound)) else {
        return SavedPlayerInfo::default();
    };
    SavedPlayerInfo {
        score: tag.get_int("Score").unwrap_or(0),
    }
}

/// Apply `--dimension` and `--weather` to a freshly opened world.
///
/// `--dimension 1` travels through the save's linked Nether (`Minecraft.usePortal`
/// in `BtaVisualOracle`), arriving at the camera position when one is given and at
/// the scaled player position otherwise. The weather override then applies to the
/// dimension the player ends up in.
pub(crate) fn apply_world_overrides(sim: &mut Sim, opts: &PlayOptions) -> Result<()> {
    if let Some(dim) = opts.dimension
        && dim != sim.dimension
    {
        let position = match opts.camera {
            Some(c) => DVec3::from(c.pos),
            None => {
                bta_world::portal::destination(sim.dimension, sim.player.position)
                    .context("no portal link from this dimension")?
                    .position
            }
        };
        sim.travel_to(bta_world::portal::PortalDestination {
            dimension: dim,
            position,
        })
        .with_context(|| format!("travelling to dimension {dim}"))?;
    }
    if let Some(w) = opts.weather {
        sim.weather_manager.override_weather(w, 24000, 1.0);
    }
    Ok(())
}

/// Run the live window or the headless offscreen renderer.
pub(crate) fn run(
    opts: &PlayOptions,
    assets: Arc<PreparedAssets>,
    world: OpenedWorld,
) -> Result<()> {
    if opts.headless {
        let m = crate::headless::run_headless(opts, assets, world)?;
        println!("{}", m.format());
        Ok(())
    } else {
        crate::live::run_live(
            crate::live::StartMode::World(Box::new(opts.clone()), Box::new(world)),
            assets,
        )
    }
}

/// Renderer settings for a play session.
pub(crate) fn renderer_config(opts: &PlayOptions) -> RendererConfig {
    RendererConfig {
        width: opts.resolution.width,
        height: opts.resolution.height,
        force_software: opts.force_software,
        view_distance: opts.render_distance as f32 * 16.0,
        mesh_options: MeshOptions {
            greedy_meshing: opts.greedy_meshing,
            ..Default::default()
        },
        gpu_culling: opts.gpu_culling,
        smooth_lighting: opts.smooth_lighting,
        colorized_lightmap: opts.colorized_lightmap,
        vsync: opts.vsync,
        ..Default::default()
    }
}

/// Simulation-driven per-frame render state: BTA atmosphere (sky, fog, sunrise,
/// celestial bodies, stars, clouds), the first-person hand with its swing/equip/bob
/// animation and held item, the block-bounds selection outline and animated mobs.
///
/// `Sim::atmosphere` already applies BTA's single `Weather.modifySkyColor`
/// desaturation, and `bta-render` skips its own precipitation desaturation whenever
/// the caller supplies the atmosphere (`caller_supplied` in `sky::finalize`), so the
/// sky colour is passed through unchanged: rain/snow skies are desaturated exactly once.
fn frame_world(
    sim: &Sim,
    render_distance: u32,
    view: SampledView,
    show_hand: bool,
) -> FrameWorld<'_> {
    FrameWorld {
        show_hand: show_hand && !sim.player.dead,
        held_layer: view.held_layer,
        ..FrameWorld::from_sim_with_ray(
            sim,
            render_distance,
            view.partial_tick,
            view.pick_eye,
            view.pick_look,
        )
    }
}

/// Unit look vector for yaw/pitch in degrees (BTA convention: yaw 0 faces +Z).
pub(crate) fn look_vector(yaw: f32, pitch: f32) -> Vec3 {
    view_axes(yaw, pitch).0
}

fn view_axes(yaw: f32, pitch: f32) -> (Vec3, Vec3) {
    let (sy, cy) = yaw.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    // At the pitch limits f32 cos(π/2) rounds slightly negative, reversing
    // the heading for consumers that recover yaw from the horizontal vector.
    let cp = if pitch.abs() == 90. { cp.abs() } else { cp };
    (Vec3::new(-sy * cp, -sp, cy * cp), Vec3::new(-cy, 0., -sy))
}

/// Place the player so its eye sits at the camera position, looking along it.
pub(crate) fn apply_camera(sim: &mut Sim, cam: Camera) {
    let eye = DVec3::from(cam.pos);
    sim.player.set_creative(true);
    sim.player.flying = true;
    sim.player.crouched = false;
    sim.player.velocity = DVec3::ZERO;
    sim.player.position = eye - (sim.player.eye() - sim.player.position);
    sim.player.yaw = cam.yaw.rem_euclid(360.0);
    sim.player.pitch = cam.pitch.clamp(-90.0, 90.0);
}

/// Whether the eye is inside water.
pub(crate) fn eye_underwater(sim: &Sim, eye: DVec3) -> bool {
    matches!(
        sim.world.block(BlockPos::from_coords(eye.to_array())),
        ids::FLUID_WATER_STILL | ids::FLUID_WATER_FLOWING
    )
}

/// Eye position and look direction (degrees) of the rendered camera.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    pub(crate) eye: DVec3,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
}

impl View {
    pub(crate) fn of_player(sim: &Sim) -> Self {
        Self {
            eye: sim.player.eye(),
            yaw: sim.player.yaw,
            pitch: sim.player.pitch,
        }
    }
}

/// `EntityCameraIsometric` for `ScreenPhotoMode`: looks at the player from
/// `yaw = 45 + 45 * rotation`, `pitch = tilt`, offset by the screen-space pan.
pub(crate) fn photo_view(sim: &Sim, p: PhotoCamera) -> View {
    let (yaw, pitch) = (p.yaw(), p.tilt);
    let look = look_vector(yaw, pitch).as_dvec3();
    let right = look.cross(DVec3::Y).normalize_or_zero();
    let up = right.cross(look).normalize_or_zero();
    let eye = sim.player.eye() - right * f64::from(p.pan[0]) + up * f64::from(p.pan[1]);
    View { eye, yaw, pitch }
}

/// Copy the display settings into the renderer's extra state: Java `BRIGHTNESS`
/// (lightmap `k = b - 0.5`), `GAMMA` (post `pow(rgb, 1.5 - g)`) and the
/// colorblind assist mode.
pub(crate) fn apply_display_settings(
    extra: &mut bta_render::FrameEffects,
    brightness: f32,
    gamma: f32,
    colorblind: u8,
) {
    use bta_render::ColorblindMode as C;
    extra.brightness_setting = Some(brightness.clamp(0.0, 1.0));
    extra.display_gamma = gamma.clamp(0.0, 1.0);
    extra.colorblind = match colorblind {
        1 => C::Protanopia,
        2 => C::Deuteranopia,
        3 => C::Tritanopia,
        4 => C::Grayscale,
        _ => C::None,
    };
}

pub(crate) fn apply_post_settings(
    frame: &mut bta_render::Frame<'_>,
    config: &crate::config::GameConfig,
    sim: &Sim,
) {
    use bta_world::{Weather, WorldType, seasons::Season};
    let nether = frame.effects.dimension == bta_render::Dimension::Nether;
    let kind = sim.world.generator.world_type;
    let hot = nether || kind == WorldType::OverworldHell;
    let correction = config.option_value(
        if nether {
            "color_correction_nether"
        } else {
            "color_correction_overworld"
        },
        0.5,
    );
    let position = sim.player.position;
    let [x, z] = [position.x.floor() as i32, position.z.floor() as i32];
    let temp = sim.world.temperature_at(x, z).unwrap_or(0.5) as f32;
    let humidity = sim.world.humidity_at(x, z).unwrap_or(0.5) as f32;
    // PostProcessingManager divides the inclusive Y span with integer arithmetic.
    let span = kind.height() - 1;
    let start = span / 4;
    let end = span / 2;
    let altitude = ((position.y as f32 - start as f32) / (end - start) as f32).clamp(0.0, 1.0);
    let season = frame.world.season.season();
    // Seasons.NULL uses Spring as a calendar placeholder only.
    let seasonal = if frame.world.season.default_colormap {
        0.0
    } else {
        (1.0 - (frame.world.season.progress() * 2.0 - 1.0).abs()) * altitude
    };
    let mut post = bta_render::PostProcessing {
        fxaa: config.option_switch("fxaa", false),
        bloom: (config.option_value("bloom", 0.0) * 2.0).round() as u8,
        time: (sim.ticks as f32 + frame.world.partial_tick) / 20.0,
        ..Default::default()
    };
    if kind.key().starts_with("minecraft:overworld.") || kind == WorldType::Flat {
        let shifted = (temp * 2.0 - 1.0) * altitude;
        post.saturation += 0.25 * shifted;
        post.contrast -= 0.1 * shifted;
    }
    match season {
        Season::Spring if !hot => post.saturation += 0.1 * seasonal,
        Season::Summer if !hot => {
            post.channels[0] += 0.1 * seasonal;
            post.channels[1] += 0.1 * seasonal;
        }
        Season::Fall if !hot => {
            post.contrast -= 0.1 * seasonal;
            post.channels[0] += 0.1 * seasonal;
        }
        Season::Winter if !hot => {
            post.contrast -= 0.1 * seasonal;
            post.channels[2] += 0.1 * seasonal;
        }
        _ => {}
    }
    let weather = sim.weather();
    let rain = weather.intensity.powi(2) * altitude;
    match weather.current {
        Weather::Snow | Weather::WinterSnow => {
            post.contrast -= 0.125 * rain;
            post.saturation -= 0.25 * rain;
            post.channels[2] += 0.25 * rain;
        }
        Weather::Rain | Weather::Storm => {
            post.channels[2] += 0.1 * rain;
            let (saturation, brightness) = if weather.current == Weather::Rain {
                (0.125, 0.0625)
            } else {
                (0.2, 0.1)
            };
            post.saturation -= saturation * rain;
            post.brightness -= brightness * rain;
        }
        Weather::BloodRain => {
            post.channels[0] += 0.4 * rain;
            post.channels[1] += 0.1 * rain;
            post.saturation += 0.125 * rain;
            post.exposure -= 0.125 * rain;
        }
        Weather::Fog if config.option_switch("fog", true) => {
            post.saturation -= 0.4 * rain;
            post.contrast -= 0.25 * rain;
        }
        _ => {}
    }
    let mut haze = 0.0;
    if hot {
        let warmth = if nether {
            (temp * 2.0).clamp(0.0, 1.0)
        } else {
            1.0
        };
        post.saturation += 0.125 * warmth - (0.5 - temp).max(0.0);
        post.channels[0] += 1.2 * warmth;
        post.channels[1] += 0.3 * warmth;
        post.exposure -= 0.125;
        post.contrast -= 0.05;
        post.brightness -= 0.05;
        haze = warmth;
    }
    if !nether
        && matches!(season, Season::Summer | Season::Fall)
        && temp >= 0.85
        && humidity <= 0.15
    {
        haze = ((temp - 0.85) / 0.15 * (1.0 - humidity / 0.15)).clamp(0.0, 1.0);
    }
    post.heat_haze = haze * config.option_value("heat_haze", 0.5) * 3.0;
    post.brightness *= correction;
    post.contrast *= correction;
    post.exposure *= correction;
    post.saturation *= correction;
    post.channels = post.channels.map(|channel| channel * correction);
    frame.effects.post_processing = post;
}

/// Effects and extended actor poses sampled together, also reused for live screenshots.
#[derive(Clone, Default)]
pub(crate) struct SampledEffects {
    pub(crate) effects: bta_render::FrameEffects,
    actors: Vec<bta_world::entities::EntityRenderState<bta_render::EntityAppearance>>,
}

impl SampledEffects {
    pub(crate) fn sample(
        fx: &ClientEffects,
        sim: &Sim,
        partial: f32,
        options: FrameOptions,
    ) -> Self {
        let mut actors = entities::render_states(sim, partial);
        actors.extend(
            fx.particles
                .pickup_poses(fx.pickup_target(partial), partial),
        );
        Self {
            effects: fx.render_state(sim, partial, options),
            actors,
        }
    }

    pub(crate) fn world_frame(
        self,
        view: SampledView,
        sim: &Sim,
        distance: u32,
        show_hand: bool,
    ) -> bta_render::Frame<'_> {
        let world = frame_world(sim, distance, view, show_hand);
        self.assemble(view.camera, world)
    }

    pub(crate) fn menu_frame(self) -> bta_render::Frame<'static> {
        self.assemble(FrameCamera::default(), FrameWorld::default())
    }

    fn assemble(self, camera: FrameCamera, mut world: FrameWorld<'_>) -> bta_render::Frame<'_> {
        // Draw core entities (including hostiles) before the extended actor models.
        world.entities.extend(self.actors);
        bta_render::Frame {
            camera,
            world,
            effects: self.effects,
        }
    }
}

fn entity_render_scale(config: &crate::config::GameConfig) -> f32 {
    0.1 + config.option_value("entity_render_distance", 0.9 / 2.9) * 2.9
}

/// The distance test of TileEntityRenderDispatcher for a camera at `eye`.
pub(crate) fn tile_entity_visibility(
    config: &crate::config::GameConfig,
    eye: DVec3,
) -> impl Fn(BlockPos) -> bool + use<> {
    let limit = 4096. * f64::from(entity_render_scale(config));
    move |p| {
        let center = DVec3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z)) + 0.5;
        center.distance_squared(eye) <= limit
    }
}

/// RenderGlobal, ParticleEngine and TileEntityRenderDispatcher use three distinct distance tests.
pub(crate) fn apply_visibility_settings(
    frame: &mut bta_render::Frame<'_>,
    config: &crate::config::GameConfig,
    sim: Option<&Sim>,
) {
    let eye = frame.camera.camera_pos;
    let entity_scale = entity_render_scale(config);
    let mounted = sim.and_then(bta_world::Sim::mounted_entity);
    let before = frame.world.entities.len();
    frame.world.entities.retain(|e| {
        Some(e.id) == mounted
            || e.position.distance_squared(eye) < f64::from(e.render_radius * entity_scale).powi(2)
    });
    if before != frame.world.entities.len() && !frame.world.mob_labels.is_empty() {
        let visible: std::collections::HashSet<_> = frame
            .world
            .entities
            .iter()
            .map(|e| e.position.to_array().map(f64::to_bits))
            .collect();
        frame
            .world
            .mob_labels
            .retain(|(_, _, p, _)| visible.contains(&p.to_array().map(f64::to_bits)));
    }
    let particle_distance =
        16. * (1. + (config.option_value("particle_render_distance", 7. / 23.) * 23.).round());
    frame.effects.particles.retain(|p| {
        matches!(
            p.kind,
            bta_render::ParticleKind::Footstep | bta_render::ParticleKind::Rubyglass { .. }
        ) || p.pos.distance_squared(eye) <= f64::from(particle_distance).powi(2)
    });
    let visible = tile_entity_visibility(config, eye);
    frame.effects.tile_entities.retain(|te| visible(te.pos));
    frame.effects.contextual_fov = config.option_switch("fov_modification", true);
    frame.effects.fancy_sign_outlines = config.option_switch("text_outline_quality", true);
    frame.effects.outline_visibility = config.option_value("block_outline_width", 0.25);
    if !config.view_bobbing {
        frame.world.bob_velocity = 0.0;
        frame.world.bob_pitch = 0.0;
    }
}

/// View values retained across a live screenshot's offscreen mesh flush.
#[derive(Clone, Copy, Default)]
pub(crate) struct SampledView {
    pub(crate) camera: FrameCamera,
    pub(crate) partial_tick: f32,
    pub(crate) held_layer: Option<u16>,
    pick_eye: DVec3,
    pick_look: DVec3,
}

/// Sample the camera and first-person item layer for this view.
pub(crate) fn sample_view(
    sim: &Sim,
    view: View,
    fov_degrees: f32,
    partial_tick: f32,
    icon: impl Fn(u16) -> u16,
    show_hand: bool,
) -> SampledView {
    sample_view_from(
        sim,
        view,
        View::of_player(sim),
        fov_degrees,
        partial_tick,
        icon,
        show_hand,
    )
}

/// WorldRenderer.getMouseOver casts from the interpolated player even
/// when a third-person camera has been displaced or rotated.
pub(crate) fn sample_view_from(
    sim: &Sim,
    view: View,
    player: View,
    fov_degrees: f32,
    partial_tick: f32,
    icon: impl Fn(u16) -> u16,
    show_hand: bool,
) -> SampledView {
    let eye = view.eye;
    let (forward, right) = view_axes(view.yaw, view.pitch);
    SampledView {
        camera: FrameCamera {
            camera_pos: eye,
            forward,
            right: Some(right),
            // 30..=130 from the options; the `KEY_ZOOM` curve spans 5..=160.
            vertical_fov_radians: fov_degrees.clamp(1.0, 170.0).to_radians(),
            near: 0.05,
            underwater: eye_underwater(sim, eye),
        },
        partial_tick,
        pick_eye: player.eye,
        pick_look: look_vector(player.yaw, player.pitch).as_dvec3(),
        held_layer: show_hand
            .then(|| sim.inventory.held().map(|s| icon(s.id)))
            .flatten(),
    }
}

/// Adapter and feature information for the title screen and F3 overlay.
pub(crate) fn system_info(r: &BtaRenderer, gpu_culling: bool) -> SystemInfo {
    let info = r.adapter_info();
    SystemInfo {
        gpu_name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        driver: info.driver.clone(),
        driver_info: info.driver_info.clone(),
        gpu_pci_path: gpu_pci_path(&info.device_pci_bus_id),
        mdi: r.gpu.supports_mdi,
        mdi_count: r.gpu.supports_mdi_count,
        gpu_culling: gpu_culling && r.gpu.supports_mdi,
        cache: bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root()),
    }
}

fn gpu_pci_path(bus_id: &str) -> Option<PathBuf> {
    if !cfg!(target_os = "linux") || bus_id.is_empty() {
        return None;
    }
    let path = Path::new("/sys/bus/pci/devices").join(bus_id);
    path.join("mem_info_vram_total").is_file().then_some(path)
}

/// A `/proc/self/status` memory field (e.g. `VmRSS`, `VmHWM`) in MiB.
pub(crate) fn proc_status_mib(key: &str) -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|l| {
        let rest = l.strip_prefix(key)?.strip_prefix(':')?;
        let kib: f64 = rest.trim().trim_end_matches("kB").trim().parse().ok()?;
        Some(kib / 1024.0)
    })
}

pub(crate) fn rss_mib() -> f64 {
    proc_status_mib("VmRSS").unwrap_or(0.0)
}

pub(crate) fn peak_rss_mib() -> f64 {
    proc_status_mib("VmHWM").unwrap_or(0.0)
}

/// Frame-time distribution in milliseconds.
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct FrameSummary {
    pub(crate) frames: usize,
    pub(crate) min_ms: f64,
    pub(crate) mean_ms: f64,
    pub(crate) median_ms: f64,
    pub(crate) p95_ms: f64,
    pub(crate) p99_ms: f64,
    pub(crate) max_ms: f64,
    pub(crate) mean_fps: f64,
    /// Average FPS over the slowest 1% of frames.
    pub(crate) low_1pct_fps: f64,
}

impl FrameSummary {
    pub(crate) fn from_ms(samples: &[f64]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        let mut v = samples.to_vec();
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        let worst = v.len().div_ceil(100);
        let worst_mean = v[v.len() - worst..].iter().sum::<f64>() / worst as f64;
        Self {
            frames: v.len(),
            min_ms: v[0],
            mean_ms: mean,
            median_ms: at(0.5),
            p95_ms: at(0.95),
            p99_ms: at(0.99),
            max_ms: v[v.len() - 1],
            mean_fps: if mean > 0.0 { 1000.0 / mean } else { 0.0 },
            low_1pct_fps: if worst_mean > 0.0 {
                1000.0 / worst_mean
            } else {
                0.0
            },
        }
    }
}

/// Rolling window of recent frame times for the live F3 overlay.
#[derive(Clone, Debug)]
pub(crate) struct FrameWindow {
    samples: std::collections::VecDeque<f64>,
    cap: usize,
}

impl FrameWindow {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            samples: Default::default(),
            cap: cap.max(1),
        }
    }
    pub(crate) fn push(&mut self, ms: f64) {
        if self.samples.len() == self.cap {
            self.samples.pop_front();
        }
        self.samples.push_back(ms);
    }
    pub(crate) fn summary(&self) -> FrameSummary {
        let v: Vec<f64> = self.samples.iter().copied().collect();
        FrameSummary::from_ms(&v)
    }
}

/// Milliseconds elapsed since `t`.
pub(crate) fn ms_since(t: std::time::Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// `"yes"` / `"no"` for report and overlay lines.
pub(crate) fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_visibility_hand_and_saved_player() {
        for (kind, y, red) in [
            (WorldType::Flat, 7., 0.0),
            (WorldType::Flat, 11., 0.025),
            (WorldType::Flat, 15., 0.05),
            (WorldType::Empty, 128., 0.0),
        ] {
            let mut sim = Sim::new(World::new(0, kind)).unwrap();
            sim.player.position.y = y;
            let mut frame = bta_render::Frame {
                world: FrameWorld::from_sim(&sim, 8, 0.),
                ..Default::default()
            };
            apply_post_settings(&mut frame, &crate::config::GameConfig::default(), &sim);
            let post = frame.effects.post_processing;
            assert_eq!(post.channels, [red, red, 0.0]);
            assert_eq!(post.saturation, 0.0);
        }
        // MOVE-06: the camera and current tick pose are both in other columns.
        {
            let mut sim = Sim::new(World::new(0, WorldType::Empty)).unwrap();
            sim.player.position = DVec3::new(9.5, 10., 7.5);
            let pos = bta_world::BlockPos { x: 8, y: 11, z: 9 };
            sim.world.ensure_chunk(pos.chunk()).unwrap();
            sim.world.set_block(pos, ids::STONE, 0);
            let camera = View::of_player(&sim);
            let head = View {
                eye: camera.eye - DVec3::X,
                yaw: 0.,
                pitch: 0.,
            };
            let sample = sample_view_from(&sim, camera, head, 70., 0.5, |id| id, true);
            assert!(sim.target().is_none());
            assert_eq!(
                frame_world(&sim, 4, sample, true).selection.unwrap().pos,
                pos
            );
            // The tick ray misses, then hits stone. Neither may supply the sampled outline.
            sim.world.set_block(pos, 570, 4);
            for tick_block in [0, ids::STONE] {
                sim.world
                    .set_block(bta_world::BlockPos { x: 9, ..pos }, tick_block, 0);
                let frame = SampledEffects::default().world_frame(sample, &sim, 4, true);
                assert_eq!(frame.world.selection.unwrap().pos, pos);
                assert_eq!(
                    frame.world.selected_bounds,
                    Some([0., 0., 0.8125, 1., 1., 1.])
                );
            }
        }
        {
            use bta_render::{Frame, Particle, ParticleKind, TileEntityKind, TileEntityRender};
            use bta_world::entities::{EntityKind, MobKind};
            let mut sim = Sim::new(World::new(1, WorldType::Flat)).unwrap();
            for x in [3., 30.] {
                sim.entities.spawn(
                    EntityKind::Passive(MobKind::Pig),
                    DVec3::new(x, 0., 0.),
                    DVec3::ZERO,
                );
            }
            let mut frame = Frame {
                world: FrameWorld::from_sim(&sim, 8, 0.),
                ..Default::default()
            };
            frame.camera.camera_pos = DVec3::ZERO;
            for x in [16., 17.] {
                frame.effects.particles.push(Particle {
                    kind: ParticleKind::Smoke,
                    pos: DVec3::X * x,
                    age: 0.,
                    size: 0.1,
                    color: [1.; 4],
                });
            }
            for x in [18, 23] {
                frame.effects.tile_entities.push(TileEntityRender {
                    pos: BlockPos { x, y: 0, z: 0 },
                    kind: TileEntityKind::Chest {
                        lid_angle: 0.,
                        facing: 2,
                        double: false,
                    },
                });
            }
            let mut cfg = crate::config::GameConfig::default();
            cfg.extra.insert("entity_render_distance".into(), 0.);
            cfg.extra.insert("particle_render_distance".into(), 0.);
            apply_visibility_settings(&mut frame, &cfg, Some(&sim));
            assert_eq!(frame.world.entities.len(), 1);
            assert_eq!(frame.effects.particles.len(), 1);
            assert_eq!(frame.effects.tile_entities.len(), 1);
            assert_eq!(frame.effects.particles[0].pos.x, 16.);
            assert_eq!(frame.effects.tile_entities[0].pos.x, 18);
        }
        {
            let mut sim = Sim::new(World::new(0, WorldType::Empty)).unwrap();
            sim.player.held_object = Some(bta_world::HeldObject {
                block: ids::BASKET,
                meta: 0,
                entity: None,
            });
            let frame =
                |show_hand| sample_view(&sim, View::of_player(&sim), 70., 0., |id| id, show_hand);
            assert_eq!(frame(true).held_layer, None);
            assert_eq!(frame(false).held_layer, None);
            let view = frame(true);
            let details = frame_world(&sim, 4, view, true);
            // MODEL-04: a selected item hides the carried block in first person.
            assert_eq!(details.carried, Some((ids::BASKET, 0)));
            assert_eq!(details.held_item_id, None);
            sim.inventory.slots[0] = Some(bta_world::ItemStack::new(ids::STONE, 16));
            let details = frame_world(&sim, 4, view, true);
            assert_eq!(details.held_item_id, Some(ids::STONE));
        }
        {
            use bta_core::nbt::{NbtTag, write_gzip_file};
            let compound = |pairs: Vec<(&str, NbtTag)>| {
                NbtTag::Compound(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
            };
            let dir = TempDir::new("saved-player").unwrap();
            let root = dir.path();
            assert_eq!(saved_player_info(root), SavedPlayerInfo::default());

            let embedded = compound(vec![
                ("Score", NbtTag::Int(7)),
                ("HotbarOffset", NbtTag::Int(20)),
            ]);
            let level = compound(vec![("Data", compound(vec![("Player", embedded)]))]);
            write_gzip_file(root.join("level.dat"), "", &level).unwrap();
            let info = saved_player_info(root);
            assert_eq!(info.score, 7);

            let uuid = "ed0f6908-5beb-4eb2-aa18-ae2afbc984d5";
            let level = compound(vec![(
                "Data",
                compound(vec![("LastPlayerUUID", NbtTag::String(uuid.into()))]),
            )]);
            write_gzip_file(root.join("level.dat"), "", &level).unwrap();
            std::fs::create_dir_all(root.join("players")).unwrap();
            let player = compound(vec![
                ("Score", NbtTag::Int(120)),
                ("HotbarOffset", NbtTag::Int(9)),
            ]);
            write_gzip_file(
                root.join("players").join(format!("{uuid}.dat")),
                "",
                &player,
            )
            .unwrap();
            let info = saved_player_info(root);
            assert_eq!(info.score, 120);
        }
        {
            let samples: Vec<f64> = (1..=200).map(f64::from).collect();
            let s = FrameSummary::from_ms(&samples);
            assert_eq!(s.frames, 200);
            assert_eq!(s.min_ms, 1.0);
            assert_eq!(s.max_ms, 200.0);
            assert!((s.median_ms - 100.0).abs() <= 1.0);
            // Slowest 1% = the two 199/200 ms frames.
            assert!((s.low_1pct_fps - 1000.0 / 199.5).abs() < 1e-9);
            let f = look_vector(0.0, 0.0);
            assert!((f - Vec3::Z).length() < 1e-6);
            let f = look_vector(90.0, 0.0);
            assert!((f - Vec3::NEG_X).length() < 1e-6);
            for pitch in [-90., -89.5, -89., 89., 89.5, 90.] {
                for yaw in [0., 90., 137., -45.] {
                    let (forward, right) = view_axes(yaw, pitch);
                    let heading = look_vector(yaw, 0.);
                    assert!(forward.dot(heading) > 0.);
                    assert!(right.abs_diff_eq(heading.cross(Vec3::Y), 1e-6));
                    assert!((forward.y + pitch.signum()).abs() < 0.001);
                }
            }
            #[cfg(target_os = "linux")]
            assert!(rss_mib() > 0.0 && peak_rss_mib() >= rss_mib() * 0.5);
            #[cfg(windows)]
            assert_eq!((rss_mib(), peak_rss_mib()), (0., 0.));
        }
    }
}
