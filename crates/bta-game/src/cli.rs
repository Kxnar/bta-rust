//! Command-line interface for the `bta-rust` binary.

#[cfg(target_os = "linux")]
use crate::desktop::DesktopInstall;
use crate::{
    app::{self, Camera, Resolution},
    bench::{self, RenderBenchOptions, SimBenchOptions},
    config::{GameConfig, RENDER_DISTANCE_RANGE, WorldManager},
    headless,
    launcher::{self, Launcher, LauncherPaths},
    live,
    probe::{self, ProbeCommand},
    scenario::{self, Scenario, ScenarioWorld},
};
use anyhow::{Context, Result, bail, ensure};
use bta_prepare::PrepareOptions;
use bta_world::WorldType;
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::{path::PathBuf, process::ExitCode, sync::Arc};

#[derive(Debug, Parser)]
#[command(
    name = "bta-rust",
    version,
    about = "Native Rust client for Better than Adventure! 8.0.1",
    propagate_version = true
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Extract and prepare BTA 8.0.1 assets into the cache.
    Prepare(PrepareArgs),
    /// Play a world (live window or headless), or replay a scripted scenario.
    Play(PlayArgs),
    /// Standalone launcher: worlds, Prism imports and asset preparation.
    Launcher(LauncherArgs),
    /// Benchmarks: GPU (needs bta-render) or `--sim-only` generation and tick latency.
    Bench(BenchArgs),
    /// Differential parity probes for tools/parity/run_parity.py (JSON on stdout).
    Probe {
        #[command(subcommand)]
        command: ProbeCommand,
    },
    /// Install a desktop menu entry and a ~/.local/bin/bta-rust symlink.
    #[cfg(target_os = "linux")]
    InstallDesktop(InstallDesktopArgs),
}

#[derive(Debug, Args)]
pub(crate) struct PrepareArgs {
    /// BTA 8.0.1 client `.jar`, `.mmc.zip`, or Prism instance directory.
    #[arg(long)]
    pub(crate) source: Option<PathBuf>,
    /// Rebuild even if a valid cache exists.
    #[arg(long)]
    pub(crate) force: bool,
    /// Cache root (default `$XDG_CACHE_HOME/bta-rust/v8.0.1`).
    #[arg(long)]
    pub(crate) cache: Option<PathBuf>,
}

/// A BTA 8.0.1 world type on the command line: a short name (`flat`, `overworld`,
/// `extended`, `winter`, `woods`, `paradise`, `hell`, `floating`, `amplified`,
/// `inland`, `islands`, `retro`, `classic`, `indev`, `skyblock`, `empty`, `nether`),
/// an alias (`alpha` = retro, `beta` = beta 1.7.3, `nether-beta`, `nether-skyblock`),
/// or a full registry key (`overworld.winter`, `minecraft:nether.default`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorldTypeArg(pub(crate) WorldType);

impl std::str::FromStr for WorldTypeArg {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let lower = s.trim().to_ascii_lowercase().replace('-', "_");
        let k = lower.strip_prefix("minecraft:").unwrap_or(&lower);
        let t = match k {
            "flat" | "superflat" => WorldType::Flat,
            "overworld" | "default" | "normal" => WorldType::OverworldDefault,
            "extended" => WorldType::OverworldExtended,
            "winter" => WorldType::OverworldWinter,
            "woods" => WorldType::OverworldWoods,
            "paradise" => WorldType::OverworldParadise,
            "hell" => WorldType::OverworldHell,
            "floating" => WorldType::OverworldFloating,
            "amplified" => WorldType::OverworldAmplified,
            "inland" => WorldType::OverworldInland,
            "islands" => WorldType::OverworldIslands,
            "retro" | "alpha" => WorldType::OverworldRetro,
            "classic" => WorldType::OverworldClassic,
            "indev" => WorldType::OverworldIndev,
            "beta" | "beta_173" | "beta173" => WorldType::OverworldBeta173,
            "skyblock" => WorldType::OverworldSkyblock,
            "empty" | "void" => WorldType::Empty,
            "debug" => WorldType::Debug,
            "nether" => WorldType::Nether,
            "nether_beta" | "nether_beta_173" | "nether_beta173" => WorldType::NetherBeta173,
            "nether_skyblock" => WorldType::NetherSkyblock,
            other => other.parse::<WorldType>().map_err(|_| {
                format!(
                    "unknown world type {s:?} (try flat, overworld, extended, winter, woods, \
                     paradise, hell, floating, amplified, inland, islands, retro, alpha, beta, \
                     classic, indev, skyblock, empty, nether, nether-beta or a full key such \
                     as overworld.winter)"
                )
            })?,
        };
        Ok(Self(t))
    }
}

impl From<WorldTypeArg> for WorldType {
    fn from(v: WorldTypeArg) -> Self {
        v.0
    }
}

/// `--weather`: `WeatherManager.overrideWeather` with BTA's overworld weathers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum WeatherArg {
    Clear,
    Rain,
    Snow,
    Storm,
    BloodRain,
    Fog,
}

impl From<WeatherArg> for bta_world::Weather {
    fn from(v: WeatherArg) -> Self {
        match v {
            WeatherArg::Clear => Self::Clear,
            WeatherArg::Rain => Self::Rain,
            WeatherArg::Snow => Self::Snow,
            WeatherArg::Storm => Self::Storm,
            WeatherArg::BloodRain => Self::BloodRain,
            WeatherArg::Fog => Self::Fog,
        }
    }
}

fn dimension(s: &str) -> Result<i32, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "0" | "overworld" => Ok(0),
        "1" | "-1" | "nether" => Ok(1),
        other => Err(format!(
            "unknown dimension {other:?} (0 = overworld, 1 = nether)"
        )),
    }
}

fn fov_arg(s: &str) -> Result<f32, String> {
    let v: f32 = s.trim().parse().map_err(|e| format!("{e}"))?;
    if v.is_finite() && (30.0..=130.0).contains(&v) {
        Ok(v)
    } else {
        Err("must be in 30..=130 degrees".into())
    }
}

fn unit_arg(s: &str) -> Result<f32, String> {
    let v: f32 = s.trim().parse().map_err(|e| format!("{e}"))?;
    if v.is_finite() && (0.0..=1.0).contains(&v) {
        Ok(v)
    } else {
        Err("must be in 0.0..=1.0".into())
    }
}

fn render_distance(s: &str) -> Result<u32, String> {
    let v: u32 = s.parse().map_err(|e| format!("{e}"))?;
    if RENDER_DISTANCE_RANGE.contains(&v) {
        Ok(v)
    } else {
        Err(format!(
            "must be in {}..={}",
            RENDER_DISTANCE_RANGE.start(),
            RENDER_DISTANCE_RANGE.end()
        ))
    }
}

#[derive(Debug, Args)]
pub(crate) struct PlayArgs {
    /// Save directory, native world directory name, or level name.
    #[arg(long)]
    pub(crate) world: Option<String>,
    /// Seed for a generated world (or overrides a scenario's generated seed).
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) seed: Option<i64>,
    /// World type for a generated world (see `WorldTypeArg`: flat, overworld, winter,
    /// nether, overworld.paradise, debug, ...).
    #[arg(long)]
    pub(crate) world_type: Option<WorldTypeArg>,
    /// Dimension to play in: 0 overworld, 1 Nether (travels through the save's link).
    #[arg(long, value_parser = dimension, allow_hyphen_values = true)]
    pub(crate) dimension: Option<i32>,
    /// Override the weather (`WeatherManager.overrideWeather`, full strength).
    #[arg(long, value_enum)]
    pub(crate) weather: Option<WeatherArg>,
    /// Open this screen over the world in headless captures (pause, inventory,
    /// creative, options_general, options_video, options_controls, guidebook,
    /// photo_mode, create_world, stats).
    #[arg(long, value_enum)]
    pub(crate) screen: Option<app::StartScreen>,
    /// Vertical world field of view in degrees (30..=130; the hand stays at 70).
    #[arg(long, value_parser = fov_arg)]
    pub(crate) fov: Option<f32>,
    /// Java `GameSettings.BRIGHTNESS` 0.0 (Moody) .. 0.5 (Default) .. 1.0 (Bright).
    #[arg(long, value_parser = unit_arg)]
    pub(crate) brightness: Option<f32>,
    /// Java `GameSettings.GAMMA` 0.0..=1.0 (0.5 = 100%).
    #[arg(long, value_parser = unit_arg)]
    pub(crate) gamma: Option<f32>,
    /// Java `GameSettings.GUI_SCALE` (0 = Auto, else capped by the window).
    #[arg(long)]
    pub(crate) gui_scale: Option<u32>,
    /// Chunk render distance (4..=32); defaults to the config value.
    #[arg(long, value_parser = render_distance)]
    pub(crate) render_distance: Option<u32>,
    #[arg(long)]
    pub(crate) vsync: bool,
    /// Force a software (CPU) GPU adapter.
    #[arg(long)]
    pub(crate) software: bool,
    /// Output size. Graphical play defaults to the configured window size.
    #[arg(long)]
    pub(crate) resolution: Option<Resolution>,
    /// Render offscreen without a window.
    #[arg(long)]
    pub(crate) headless: bool,
    /// Camera override `x,y,z,yaw,pitch`.
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) camera: Option<Camera>,
    /// Override world time in ticks (e.g. 6000 = noon, 12800 = sunset/dusk).
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) time: Option<i64>,
    /// Write a PNG of the final frame (requires the renderer).
    #[arg(long)]
    pub(crate) screenshot: Option<PathBuf>,
    /// Render scenario screenshot checkpoints into this directory (implies rendering).
    #[arg(long)]
    pub(crate) screenshot_dir: Option<PathBuf>,
    /// Draw the in-game HUD into headless screenshots.
    #[arg(long)]
    pub(crate) hud: bool,
    /// Draw the F3 debug overlay into headless screenshots (implies --hud).
    #[arg(long)]
    pub(crate) f3: bool,
    /// Frames (render) or ticks (simulation-only) to run before exiting.
    #[arg(long)]
    pub(crate) frames: Option<u32>,
    /// JSON scenario to replay. With --headless/--screenshot-dir its screenshot steps
    /// render on the GPU; otherwise it runs as a pure simulation.
    #[arg(long)]
    pub(crate) scenario: Option<PathBuf>,
    /// Write the scenario report as JSON.
    #[arg(long, requires = "scenario")]
    pub(crate) report: Option<PathBuf>,
    /// Use the built-in fallback registry even if prepared assets exist.
    #[arg(long)]
    pub(crate) fallback_registry: bool,
}

#[derive(Debug, Args)]
pub(crate) struct LauncherArgs {
    /// List native and Prism worlds and exit.
    #[arg(long)]
    pub(crate) list_worlds: bool,
    /// Import a Prism world (`instance/world`) into native saves.
    #[arg(long, value_name = "INSTANCE/WORLD", requires = "as_name")]
    pub(crate) import_prism: Option<String>,
    /// Native name for --import-prism.
    #[arg(long = "as", value_name = "NAME", requires = "import_prism")]
    pub(crate) as_name: Option<String>,
    /// Prepare assets with the configured BTA source.
    #[arg(long)]
    pub(crate) prepare: bool,
    /// With --prepare: rebuild the cache.
    #[arg(long, requires = "prepare")]
    pub(crate) force: bool,
    /// Create a new native world with this directory name.
    #[arg(long, value_name = "NAME")]
    pub(crate) create: Option<String>,
    #[arg(long, allow_hyphen_values = true, requires = "create")]
    pub(crate) seed: Option<i64>,
    #[arg(long, requires = "create")]
    pub(crate) world_type: Option<WorldTypeArg>,
    /// Generate a fresh BTA Debug Gallery in native saves.
    #[arg(long)]
    pub(crate) create_debug_gallery: bool,
    /// Delete a native world (permanent).
    #[arg(long, value_name = "NAME")]
    pub(crate) delete: Option<String>,
    /// Remember a BTA source (`.jar`, `.mmc.zip`, or instance dir) in the config.
    #[arg(long, value_name = "PATH")]
    pub(crate) set_source: Option<PathBuf>,
    /// Prism Launcher data directory (default `$XDG_DATA_HOME/PrismLauncher`).
    #[arg(long, value_name = "DIR")]
    pub(crate) prism_root: Option<PathBuf>,
    /// Print status as JSON.
    #[arg(long)]
    pub(crate) json: bool,
    /// Print the status as text instead of opening the graphical launcher.
    #[arg(long)]
    pub(crate) status: bool,
}

#[derive(Debug, Args)]
pub(crate) struct BenchArgs {
    #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
    pub(crate) seed: i64,
    #[arg(long, default_value = "overworld")]
    pub(crate) world_type: WorldTypeArg,
    #[arg(long, default_value_t = 8)]
    pub(crate) render_distance: u32,
    /// Frames (GPU) or ticks (`--sim-only`).
    #[arg(long, default_value_t = 600)]
    pub(crate) frames: u32,
    #[arg(long, default_value = "1280x720")]
    pub(crate) resolution: Resolution,
    #[arg(long)]
    pub(crate) flythrough: bool,
    /// Benchmark chunk generation and simulation ticks only (no GPU).
    #[arg(long)]
    pub(crate) sim_only: bool,
    /// Write results as JSON.
    #[arg(long)]
    pub(crate) output: Option<PathBuf>,
}

#[cfg(target_os = "linux")]
#[derive(Debug, Args)]
pub(crate) struct InstallDesktopArgs {
    /// Binary to launch (default: this executable).
    #[arg(long)]
    pub(crate) bin: Option<PathBuf>,
    /// Print what would be written without changing anything.
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// Override the applications directory.
    #[arg(long)]
    pub(crate) applications_dir: Option<PathBuf>,
    /// Override the directory for the `bta-rust` symlink.
    #[arg(long)]
    pub(crate) bin_dir: Option<PathBuf>,
    /// Skip the symlink and point the entry at the binary directly.
    #[arg(long)]
    pub(crate) no_symlink: bool,
}

pub(crate) fn run(cli: Cli) -> Result<ExitCode> {
    match cli.command {
        Command::Prepare(a) => prepare(a),
        Command::Play(a) => play(a),
        Command::Launcher(a) => launcher(a),
        Command::Bench(a) => bench(a),
        Command::Probe { command } => {
            probe::run(&command)?;
            Ok(ExitCode::SUCCESS)
        }
        #[cfg(target_os = "linux")]
        Command::InstallDesktop(a) => install_desktop(a),
    }
}

fn prepare(a: PrepareArgs) -> Result<ExitCode> {
    let config = GameConfig::load()?;
    let outcome = bta_prepare::prepare(&PrepareOptions {
        source: a.source.or(config.selected_bta_source),
        cache_root: a.cache,
        force: a.force,
        ..Default::default()
    })?;
    println!("{}", launcher::format_prepare(&outcome));
    Ok(ExitCode::SUCCESS)
}

fn write_json(path: &std::path::Path, value: &impl serde::Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    crate::config::write_atomic(path, &bytes)
}

fn play(a: PlayArgs) -> Result<ExitCode> {
    let config = GameConfig::load()?;
    let world_path = a
        .world
        .as_deref()
        .map(|w| WorldManager::open_default().resolve(w))
        .transpose()?;
    let kind: WorldType = a.world_type.map_or(WorldType::OverworldDefault, Into::into);
    let mut opts = launcher::play_options(&config, world_path.clone(), (kind, a.seed.unwrap_or(0)));
    opts.render_distance = a.render_distance.unwrap_or(opts.render_distance);
    opts.vsync |= a.vsync;
    opts.force_software |= a.software;
    if let Some(resolution) = a.resolution {
        opts.resolution = resolution;
    } else if a.headless || a.scenario.is_some() {
        opts.resolution = Resolution::default();
    }
    opts.headless = a.headless;
    opts.camera = a.camera;
    opts.time = a.time;
    opts.screenshot = a.screenshot.clone();
    opts.frames = a.frames;
    opts.hud = a.hud || a.f3;
    opts.f3 = a.f3;
    opts.screenshot_dir = a.screenshot_dir.clone();
    opts.dimension = a.dimension;
    opts.weather = a.weather.map(Into::into);
    opts.screen = a.screen;
    if let Some(v) = a.fov {
        opts.fov = v;
    }
    if let Some(v) = a.brightness {
        opts.brightness = v;
    }
    if let Some(v) = a.gamma {
        opts.gamma = v;
    }
    if let Some(v) = a.gui_scale {
        opts.gui_scale = v;
    }
    if a.headless
        && a.screen.is_some_and(app::StartScreen::covers_world)
        && world_path.is_none()
        && a.seed.is_none()
    {
        // `ScreenCreateWorld` without a loaded world: a tiny flat world backs the
        // frame, fully covered by the dirt background.
        opts.generated = (WorldType::Flat, 0);
        opts.render_distance = *RENDER_DISTANCE_RANGE.start();
    }

    let load_assets = || -> Result<Option<bta_assets::PreparedAssets>> {
        if a.fallback_registry {
            return Ok(None);
        }
        launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
    };

    if let Some(path) = &a.scenario {
        let mut s = Scenario::load(path)?;
        apply_world_overrides(&mut s, &a, world_path)?;
        scenario::validate(&s)?;
        let rendered = a.headless || a.screenshot_dir.is_some() || a.screenshot.is_some();
        let report = if rendered {
            // Screenshot steps render the player's view (with HUD) on the GPU.
            let assets = load_assets()?.context("rendered scenarios need prepared assets")?;
            let dir = a
                .screenshot_dir
                .clone()
                .unwrap_or_else(|| headless::default_screenshot_dir(&s.name));
            opts.hud = true;
            headless::run_rendered_scenario(&s, Arc::new(assets), &opts, &dir)?
        } else {
            let assets = load_assets()?;
            scenario::run_scenario(&s, assets.as_ref(), &mut scenario::no_renderer)?
        };
        println!("{}", scenario::format_report(&report));
        if let Some(out) = &a.report {
            write_json(out, &report)?;
        }
        return Ok(if report.passed {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }

    if opts.headless {
        let assets = load_assets()?;
        if let Some(assets) = assets {
            // Real offscreen Vulkan frames; an existing save is copied, never modified.
            let world = app::open_world_isolated(&opts, Some(&assets))?;
            app::run(&opts, crate::gui::sheets::shared(assets), world)?;
            return Ok(ExitCode::SUCCESS);
        }
        ensure!(
            opts.screenshot.is_none(),
            "--screenshot needs prepared assets; run `bta-rust prepare` first"
        );
        // Simulation-only headless session: tick the world and report its state.
        let ticks = opts.frames.unwrap_or(200);
        let mut s = Scenario {
            name: "headless".into(),
            world: opts.scenario_world(),
            initial_player: opts.camera.map(|c| scenario::InitialPlayer {
                pos: c.pos,
                yaw: c.yaw,
                pitch: c.pitch,
                creative: true,
                flying: true,
            }),
            steps: vec![scenario::ScenarioStep::Tick {
                count: ticks,
                input: Default::default(),
            }],
        };
        s.steps.push(scenario::ScenarioStep::Screenshot {
            name: "final".into(),
            path: String::new(),
        });
        let report = scenario::run_scenario(&s, None, &mut scenario::no_renderer)?;
        println!("{}", scenario::format_report(&report));
        return Ok(ExitCode::SUCCESS);
    }

    let assets = gui_assets()?;
    if a.world.is_none() && a.seed.is_none() && a.world_type.is_none() && a.camera.is_none() {
        // No world requested: open the standalone launcher / title screen.
        live::run_live(live::StartMode::Title(a.resolution), assets)?;
        return Ok(ExitCode::SUCCESS);
    }
    let world = app::open_world(&opts, Some(&assets))?;
    app::run(&opts, assets, world)?;
    Ok(ExitCode::SUCCESS)
}

/// Prepared assets for the graphical client, preparing them first if needed (the
/// GUI itself is drawn with BTA's textures and font).
/// The selected asset packs and language pack are applied on top.
fn gui_assets() -> Result<Arc<bta_assets::PreparedAssets>> {
    let root = bta_assets::paths::version_root();
    let config = crate::config::GameConfig::load().unwrap_or_else(|e| {
        tracing::warn!("{e:#}");
        crate::config::GameConfig::default()
    });
    if let Some(base) = bta_assets::paths::current_cache_dir(&root) {
        return Ok(crate::gui::sheets::shared(crate::packs::load_with_packs(
            &base, &config,
        )?));
    }
    eprintln!("No prepared BTA 8.0.1 assets yet; preparing them now...");
    let l = Launcher::open_default()?;
    let outcome = l.prepare(false).context(
        "preparing BTA 8.0.1 assets (set a source with `bta-rust launcher --set-source <jar>`)",
    )?;
    eprintln!("{}", launcher::format_prepare(&outcome));
    let base = bta_assets::paths::current_cache_dir(&root)
        .context("assets still missing after prepare")?;
    crate::packs::load_with_packs(&base, &config).map(crate::gui::sheets::shared)
}

/// `--world`, `--seed` and `--world-type` override the scenario's world source.
fn apply_world_overrides(
    s: &mut Scenario,
    a: &PlayArgs,
    world_path: Option<PathBuf>,
) -> Result<()> {
    if let Some(path) = world_path {
        ensure!(
            a.seed.is_none() && a.world_type.is_none(),
            "--world cannot be combined with --seed or --world-type"
        );
        s.world = ScenarioWorld::CopySave { path };
        return Ok(());
    }
    if a.seed.is_none() && a.world_type.is_none() {
        return Ok(());
    }
    let (kind, seed) = match &s.world {
        ScenarioWorld::Flat { seed } => (WorldType::Flat, *seed),
        ScenarioWorld::Overworld { seed } => (WorldType::OverworldDefault, *seed),
        ScenarioWorld::Extended { seed } => (WorldType::OverworldExtended, *seed),
        ScenarioWorld::Preset { world_type, seed } => (world_type.parse()?, *seed),
        ScenarioWorld::CopySave { .. } => {
            bail!("--seed/--world-type cannot override a copy_save scenario")
        }
    };
    s.world = ScenarioWorld::generated(
        a.world_type.map_or(kind, Into::into),
        a.seed.unwrap_or(seed),
    );
    Ok(())
}

fn launcher(a: LauncherArgs) -> Result<ExitCode> {
    let mut paths = LauncherPaths::default();
    if let Some(root) = &a.prism_root {
        paths.prism_root = Some(root.clone());
    }
    let mut l = Launcher::open(paths)?;
    let mut acted = false;
    if let Some(src) = &a.set_source {
        ensure!(src.exists(), "{} does not exist", src.display());
        l.config.selected_bta_source = Some(src.canonicalize()?);
        l.save_config()?;
        println!("BTA source set to {}", src.display());
        acted = true;
    }
    if a.prepare {
        let outcome = l.prepare(a.force)?;
        println!("{}", launcher::format_prepare(&outcome));
        acted = true;
    }
    if let (Some(reference), Some(name)) = (&a.import_prism, &a.as_name) {
        let w = l.import_prism(reference, name)?;
        println!(
            "imported {reference:?} as {:?} (seed {}, {}) into {}",
            w.dir_name,
            w.seed,
            w.world_type,
            w.path.display()
        );
        acted = true;
    }
    if let Some(name) = &a.create {
        let kind = a.world_type.map_or(WorldType::OverworldDefault, Into::into);
        let seed = a.seed.unwrap_or_else(random_seed);
        let w = l.create_world(name, seed, kind)?;
        println!(
            "created {:?} (seed {}, {}) at {}",
            w.dir_name,
            w.seed,
            w.world_type,
            w.path.display()
        );
        acted = true;
    }
    if a.create_debug_gallery {
        let world = l.create_debug_gallery()?;
        println!("created {:?} at {}", world.name, world.path.display());
        acted = true;
    }
    if let Some(name) = &a.delete {
        l.delete_world(name)?;
        println!("deleted {name:?}");
        acted = true;
    }
    if !acted && !a.list_worlds && !a.json && !a.status && live::display_available() {
        drop(l);
        live::run_live(live::StartMode::Title(None), gui_assets()?)?;
        return Ok(ExitCode::SUCCESS);
    }
    if a.list_worlds || !acted {
        let status = l.status()?;
        if a.json {
            println!("{}", serde_json::to_string_pretty(&status)?);
        } else {
            print!("{}", launcher::format_status(&status, a.list_worlds));
            if !a.list_worlds {
                println!(
                    "\nRun `bta-rust launcher` in a graphical session for the launcher window, \
                     or `bta-rust play --world <name>` to play directly."
                );
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn random_seed() -> i64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    // SplitMix64 finalizer over the clock for a well-spread seed.
    let mut z = nanos.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as i64
}

fn bench(a: BenchArgs) -> Result<ExitCode> {
    let value = if a.sim_only {
        let report = bench::run_sim_bench(&SimBenchOptions {
            seed: a.seed,
            world_type: a.world_type.into(),
            render_distance: a.render_distance,
            ticks: a.frames,
            flythrough: a.flythrough,
        })?;
        eprintln!(
            "{} chunks: single-thread gen {:.1} chunks/s, world load {:.1} chunks/s ({} threads); \
             {} ticks: mean {:.3} ms, p99 {:.3} ms, max {:.3} ms ({:.1}% of 50 ms budget)",
            report.chunks,
            report.generate_single_thread_chunks_per_sec,
            report.world_load_chunks_per_sec,
            report.threads,
            report.ticks,
            report.tick_ms.mean,
            report.tick_ms.p99,
            report.tick_ms.max,
            report.tick_budget_used * 100.0
        );
        serde_json::to_value(report)?
    } else {
        bench::render_bench(&RenderBenchOptions {
            seed: a.seed,
            world_type: a.world_type.into(),
            render_distance: a.render_distance,
            frames: a.frames,
            resolution: a.resolution,
            flythrough: a.flythrough,
        })?
    };
    match &a.output {
        Some(path) => write_json(path, &value)?,
        None => println!("{}", serde_json::to_string_pretty(&value)?),
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(target_os = "linux")]
fn install_desktop(a: InstallDesktopArgs) -> Result<ExitCode> {
    let exec = match a.bin {
        Some(p) => p
            .canonicalize()
            .with_context(|| format!("{} not found", p.display()))?,
        None => std::env::current_exe()?.canonicalize()?,
    };
    let mut install = DesktopInstall::user_default(exec)?;
    if let Some(d) = a.applications_dir {
        install.applications_dir = d;
    }
    if let Some(d) = a.bin_dir {
        install.bin_dir = Some(d);
    }
    if a.no_symlink {
        install.bin_dir = None;
    }
    install.dry_run = a.dry_run;
    let report = install.install()?;
    let verb = if report.dry_run {
        "would write"
    } else {
        "wrote"
    };
    println!("{verb} {}", report.desktop_file.display());
    if let Some(link) = &report.symlink {
        println!(
            "{} {} -> {}",
            if report.dry_run {
                "would link"
            } else {
                "linked"
            },
            link.display(),
            install.exec.display()
        );
    }
    if report.dry_run {
        print!("{}", report.contents);
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn probe_args_match_run_parity() {
        // Exactly the argument vectors tools/parity/run_parity.py sends.
        for args in [
            vec!["probe", "rng", "-123456789", "16"],
            vec!["probe", "rng", "9223372036854775807", "16"],
            vec!["probe", "noise", "-123456789"],
            vec!["probe", "chunk-gen", "overworld.extended", "0", "-1", "-1"],
            vec!["probe", "lightmap", "4", "0.65", "0.25", "true"],
            vec!["probe", "chunk-read", "/tmp/r.0.2.mcr", "11", "68"],
        ] {
            let cli = Cli::try_parse_from(std::iter::once("bta-rust").chain(args.iter().copied()))
                .unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert!(matches!(cli.command, Command::Probe { .. }));
        }
    }

    #[test]
    fn play_and_launcher_flags_parse() {
        let cli = Cli::try_parse_from([
            "bta-rust",
            "play",
            "--seed",
            "-5",
            "--world-type",
            "extended",
            "--render-distance",
            "16",
            "--camera",
            "0,80,0,-90,10",
            "--resolution",
            "1920x1080",
            "--headless",
            "--frames",
            "3",
        ])
        .unwrap();
        let Command::Play(p) = cli.command else {
            panic!()
        };
        assert_eq!(p.seed, Some(-5));
        assert_eq!(
            p.world_type,
            Some(WorldTypeArg(WorldType::OverworldExtended))
        );
        assert_eq!(p.camera.unwrap().yaw, -90.0);
        assert_eq!(
            p.resolution,
            Some(Resolution {
                width: 1920,
                height: 1080
            })
        );
        assert!(Cli::try_parse_from(["bta-rust", "play", "--render-distance", "64"]).is_err());
        assert!(
            Cli::try_parse_from(["bta-rust", "launcher", "--import-prism", "a/b"]).is_err(),
            "--import-prism requires --as"
        );
        Cli::try_parse_from(["bta-rust", "launcher", "--import-prism", "a/b", "--as", "c"])
            .unwrap();
        Cli::try_parse_from(["bta-rust", "bench", "--sim-only", "--frames", "10"]).unwrap();
    }

    #[test]
    fn full_ui_parity_flags_parse() {
        // What `run_visual_parity.py --full-ui` passes.
        let parse = |extra: &[&str]| {
            let args = ["bta-rust", "play", "--headless"]
                .iter()
                .chain(extra.iter())
                .copied();
            match Cli::try_parse_from(args).map(|c| c.command) {
                Ok(Command::Play(p)) => Ok(p),
                Ok(_) => panic!("not play"),
                Err(e) => Err(e),
            }
        };
        let p = parse(&[
            "--fov",
            "103",
            "--brightness",
            "0",
            "--gamma",
            "0.5",
            "--gui-scale",
            "2",
        ])
        .unwrap();
        assert_eq!(
            (p.fov, p.brightness, p.gamma, p.gui_scale),
            (Some(103.0), Some(0.0), Some(0.5), Some(2))
        );
        for screen in [
            "pause",
            "inventory",
            "creative",
            "options_general",
            "options_video",
            "options_controls",
            "guidebook",
            "photo_mode",
            "create_world",
            "stats",
        ] {
            assert!(
                parse(&["--screen", screen]).unwrap().screen.is_some(),
                "{screen}"
            );
        }
        assert!(parse(&["--fov", "200"]).is_err());
        assert_eq!(parse(&["--fov", "130"]).unwrap().fov, Some(130.0));
        assert!(parse(&["--fov", "131"]).is_err());
        assert!(parse(&["--fov", "29"]).is_err());
        assert!(parse(&["--brightness", "1.5"]).is_err());
        assert!(parse(&["--screen", "nope"]).is_err());
    }

    #[test]
    fn every_world_type_and_visual_parity_flag_parses() {
        // Exactly what tools/parity/run_visual_parity.py passes for the extended shots.
        let cli = Cli::try_parse_from([
            "bta-rust",
            "play",
            "--headless",
            "--seed",
            "12345",
            "--world-type",
            "overworld",
            "--dimension",
            "1",
            "--weather",
            "rain",
            "--screen",
            "inventory",
        ])
        .unwrap();
        let Command::Play(p) = cli.command else {
            panic!()
        };
        assert_eq!(p.dimension, Some(1));
        assert_eq!(p.weather, Some(WeatherArg::Rain));
        assert_eq!(p.screen, Some(app::StartScreen::Inventory));
        for (name, want) in [
            ("flat", WorldType::Flat),
            ("overworld", WorldType::OverworldDefault),
            ("extended", WorldType::OverworldExtended),
            ("winter", WorldType::OverworldWinter),
            ("woods", WorldType::OverworldWoods),
            ("paradise", WorldType::OverworldParadise),
            ("hell", WorldType::OverworldHell),
            ("floating", WorldType::OverworldFloating),
            ("amplified", WorldType::OverworldAmplified),
            ("inland", WorldType::OverworldInland),
            ("retro", WorldType::OverworldRetro),
            ("alpha", WorldType::OverworldRetro),
            ("beta", WorldType::OverworldBeta173),
            ("skyblock", WorldType::OverworldSkyblock),
            ("empty", WorldType::Empty),
            ("nether", WorldType::Nether),
            ("nether-beta", WorldType::NetherBeta173),
            ("overworld.winter", WorldType::OverworldWinter),
            ("minecraft:nether.default", WorldType::Nether),
            ("Overworld.Islands", WorldType::OverworldIslands),
        ] {
            assert_eq!(
                name.parse::<WorldTypeArg>(),
                Ok(WorldTypeArg(want)),
                "{name}"
            );
        }
        for t in WorldType::ALL {
            assert_eq!(t.key().parse::<WorldTypeArg>(), Ok(WorldTypeArg(t)));
        }
        assert!("moon".parse::<WorldTypeArg>().is_err());
        assert!(Cli::try_parse_from(["bta-rust", "play", "--dimension", "7"]).is_err());
        assert!(Cli::try_parse_from(["bta-rust", "play", "--weather", "hail"]).is_err());
    }

    #[test]
    fn scenario_world_overrides() {
        let parse = |args: &[&str]| {
            let cli = Cli::try_parse_from(
                ["bta-rust", "play", "--scenario", "x.json"]
                    .iter()
                    .chain(args),
            )
            .unwrap();
            let Command::Play(p) = cli.command else {
                panic!()
            };
            p
        };
        let mut s = Scenario {
            name: "s".into(),
            world: ScenarioWorld::Flat { seed: 1 },
            initial_player: None,
            steps: vec![],
        };
        apply_world_overrides(&mut s, &parse(&["--seed", "9"]), None).unwrap();
        assert_eq!(s.world, ScenarioWorld::Flat { seed: 9 });
        apply_world_overrides(&mut s, &parse(&["--world-type", "overworld"]), None).unwrap();
        assert_eq!(s.world, ScenarioWorld::Overworld { seed: 9 });
        apply_world_overrides(&mut s, &parse(&[]), Some("/w".into())).unwrap();
        assert_eq!(s.world, ScenarioWorld::CopySave { path: "/w".into() });
    }
}
