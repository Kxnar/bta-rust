//! Live and headless render runner: the integration point for `bta-render`.
//!
//! [`run`] dispatches a resolved [`PlayOptions`] either to the native windowed client
//! ([`crate::live`]) or to the headless Vulkan offscreen runner ([`crate::headless`]).
//! This module also holds the pieces both share: renderer configuration, camera and
//! frame input construction, frame-time statistics and process memory readings.

use crate::{
    gui::SystemInfo,
    scenario::{ScenarioWorld, TempDir},
};
use anyhow::{Context, Result};
use bta_assets::PreparedAssets;
use bta_render::{BtaRenderer, FrameDetails, MeshOptions, RenderFrameInput, RendererConfig};
use bta_world::{BlockPos, Sim, World, WorldType, ids};
use glam::{DVec3, Vec3};
use serde::Serialize;
use std::{path::PathBuf, sync::Arc};

/// Start audio for a play session (`headless` gives a silent engine).
pub fn audio_engine(
    assets: &PreparedAssets,
    headless: bool,
    volume: f32,
) -> bta_audio::AudioEngine {
    let engine = bta_audio::AudioEngine::new(assets, headless);
    engine.set_master_volume(volume);
    engine
}

/// Camera override: position plus yaw/pitch in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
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
pub struct Resolution {
    pub width: u32,
    pub height: u32,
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
pub struct PlayOptions {
    /// Existing save directory, or `None` to use `generated`.
    pub world: Option<PathBuf>,
    pub generated: (WorldType, i64),
    pub render_distance: u32,
    pub vsync: bool,
    pub force_software: bool,
    pub resolution: Resolution,
    pub headless: bool,
    pub camera: Option<Camera>,
    pub time: Option<i64>,
    pub screenshot: Option<PathBuf>,
    pub frames: Option<u32>,
    pub fov: f32,
    pub smooth_lighting: bool,
    pub greedy_meshing: bool,
    pub gpu_culling: bool,
    pub colorized_lightmap: bool,
    pub master_volume: f32,
    pub mouse_sensitivity: f32,
    /// Draw the HUD into headless screenshots.
    pub hud: bool,
    /// Also draw the F3 debug overlay into headless screenshots (implies `hud`).
    pub f3: bool,
    /// Directory for scenario checkpoint screenshots.
    pub screenshot_dir: Option<PathBuf>,
}

impl PlayOptions {
    pub fn scenario_world(&self) -> ScenarioWorld {
        match &self.world {
            Some(path) => ScenarioWorld::CopySave { path: path.clone() },
            None => ScenarioWorld::generated(self.generated.0, self.generated.1),
        }
    }
}

/// An opened world plus the temp directory backing it (for generated worlds).
pub struct OpenedWorld {
    pub sim: Sim,
    pub temp: Option<TempDir>,
    /// Save directory backing `sim` (the real save, or the temp copy).
    pub save_root: PathBuf,
}

/// Open the requested world for play. Existing saves are opened in place (this is a
/// real play session, unlike scenarios); generated worlds use a throwaway save.
pub fn open_world(opts: &PlayOptions, assets: Option<&PreparedAssets>) -> Result<OpenedWorld> {
    open_world_impl(opts, assets, false)
}

/// Like [`open_world`], but an existing save is copied to a temporary directory
/// first so headless runs never modify it.
pub fn open_world_isolated(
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
    let sim = match assets {
        Some(a) => Sim::with_registry(world, Arc::new(a.registry.clone()))?,
        None => Sim::new(world)?,
    };
    Ok(OpenedWorld {
        sim,
        temp,
        save_root,
    })
}

/// True once `bta-render` is wired in.
pub const RENDERER_AVAILABLE: bool = true;

/// Run the live window or the headless offscreen renderer.
pub fn run(opts: &PlayOptions, assets: Arc<PreparedAssets>, world: OpenedWorld) -> Result<()> {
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

/// Parameters for the GPU benchmark.
#[derive(Clone, Debug)]
pub struct RenderBenchOptions {
    pub seed: i64,
    pub world_type: WorldType,
    pub render_distance: u32,
    pub frames: u32,
    pub resolution: Resolution,
    pub flythrough: bool,
}

/// Headless Vulkan GPU benchmark (see [`crate::headless::render_bench`]).
pub fn render_bench(opts: &RenderBenchOptions) -> Result<serde_json::Value> {
    let report = crate::headless::render_bench(opts)?;
    eprintln!("{}", report.format_table());
    Ok(serde_json::to_value(report)?)
}

/// Renderer settings for a play session.
pub fn renderer_config(opts: &PlayOptions) -> RendererConfig {
    RendererConfig {
        width: opts.resolution.width,
        height: opts.resolution.height,
        force_software: opts.force_software,
        view_distance: opts.render_distance as f32 * 16.0,
        mesh_options: MeshOptions {
            greedy_meshing: opts.greedy_meshing,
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
pub fn frame_details(
    sim: &Sim,
    render_distance: u32,
    partial_tick: f32,
    show_hand: bool,
) -> FrameDetails<'_> {
    FrameDetails {
        show_hand: show_hand && !sim.player.dead,
        ..FrameDetails::from_sim(sim, render_distance, partial_tick)
    }
}

/// [`frame_details`] for a frame that also hands the renderer `extra`: the sky colour
/// is pre-compensated so rain desaturates it once (see [`crate::effects::compensate_sky`]).
pub fn frame_details_for<'a>(
    sim: &'a Sim,
    render_distance: u32,
    partial_tick: f32,
    show_hand: bool,
    extra: &bta_render::RenderExtraState,
) -> FrameDetails<'a> {
    let mut d = frame_details(sim, render_distance, partial_tick, show_hand);
    if let Some(a) = &mut d.atmosphere {
        a.sky_color = crate::effects::compensate_sky(a.sky_color, extra.weather.precipitation);
    }
    d
}

/// Unit look vector for yaw/pitch in degrees (BTA convention: yaw 0 faces +Z).
pub fn look_vector(yaw: f32, pitch: f32) -> Vec3 {
    let (sy, cy) = yaw.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    Vec3::new(-sy * cp, -sp, cy * cp)
}

/// Place the player so its eye sits at the camera position, looking along it.
pub fn apply_camera(sim: &mut Sim, cam: Camera) {
    let eye = DVec3::from(cam.pos);
    sim.player.creative = true;
    sim.player.flying = true;
    sim.player.crouched = false;
    sim.player.velocity = DVec3::ZERO;
    sim.player.position = eye - (sim.player.eye() - sim.player.position);
    sim.player.yaw = cam.yaw.rem_euclid(360.0);
    sim.player.pitch = cam.pitch.clamp(-90.0, 90.0);
}

fn block_at(p: DVec3) -> BlockPos {
    BlockPos {
        x: p.x.floor() as i32,
        y: p.y.floor() as i32,
        z: p.z.floor() as i32,
    }
}

/// Whether the eye is inside water.
pub fn eye_underwater(sim: &Sim, eye: DVec3) -> bool {
    matches!(
        sim.world.block(block_at(eye)),
        ids::FLUID_WATER_STILL | ids::FLUID_WATER_FLOWING
    )
}

/// Eye position and look direction (degrees) of the rendered camera.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: DVec3,
    pub yaw: f32,
    pub pitch: f32,
}

impl View {
    pub fn of_player(sim: &Sim) -> Self {
        Self {
            eye: sim.player.eye(),
            yaw: sim.player.yaw,
            pitch: sim.player.pitch,
        }
    }
}

/// Build the renderer input for `view`.
pub fn frame_input(
    sim: &Sim,
    view: View,
    fov_degrees: f32,
    partial_tick: f32,
    icon: impl Fn(u16) -> u16,
    show_hand: bool,
) -> RenderFrameInput {
    let eye = view.eye;
    RenderFrameInput {
        camera_pos: eye,
        forward: look_vector(view.yaw, view.pitch),
        vertical_fov_radians: fov_degrees.clamp(30.0, 110.0).to_radians(),
        near: 0.05,
        season: sim.seasons,
        partial_tick,
        gamma: 0.0,
        underwater: eye_underwater(sim, eye),
        selection: sim.target(),
        entities: sim.entities.render_states().cloned().collect(),
        held_layer: show_hand
            .then(|| sim.inventory.held().map(|s| icon(s.id)))
            .flatten(),
    }
}

/// Adapter and feature information for the title screen and F3 overlay.
pub fn system_info(r: &BtaRenderer, gpu_culling: bool) -> SystemInfo {
    let info = r.adapter_info();
    SystemInfo {
        gpu_name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        driver: info.driver.clone(),
        mdi: r.gpu.supports_mdi,
        mdi_count: r.gpu.supports_mdi_count,
        gpu_culling: gpu_culling && r.gpu.supports_mdi,
        cache: bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root()),
    }
}

/// A `/proc/self/status` memory field (e.g. `VmRSS`, `VmHWM`) in MiB.
pub fn proc_status_mib(key: &str) -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|l| {
        let rest = l.strip_prefix(key)?.strip_prefix(':')?;
        let kib: f64 = rest.trim().trim_end_matches("kB").trim().parse().ok()?;
        Some(kib / 1024.0)
    })
}

pub fn rss_mib() -> f64 {
    proc_status_mib("VmRSS").unwrap_or(0.0)
}

pub fn peak_rss_mib() -> f64 {
    proc_status_mib("VmHWM").unwrap_or(0.0)
}

/// Frame-time distribution in milliseconds.
#[derive(Clone, Debug, Default, Serialize)]
pub struct FrameSummary {
    pub frames: usize,
    pub min_ms: f64,
    pub mean_ms: f64,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub mean_fps: f64,
    /// Average FPS over the slowest 1% of frames.
    pub low_1pct_fps: f64,
}

impl FrameSummary {
    pub fn from_ms(samples: &[f64]) -> Self {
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
pub struct FrameWindow {
    samples: std::collections::VecDeque<f64>,
    cap: usize,
}

impl FrameWindow {
    pub fn new(cap: usize) -> Self {
        Self {
            samples: Default::default(),
            cap: cap.max(1),
        }
    }
    pub fn push(&mut self, ms: f64) {
        if self.samples.len() == self.cap {
            self.samples.pop_front();
        }
        self.samples.push_back(ms);
    }
    pub fn summary(&self) -> FrameSummary {
        let v: Vec<f64> = self.samples.iter().copied().collect();
        FrameSummary::from_ms(&v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_camera_and_resolution() {
        let c: Camera = "1.5,70,-3,90,-15.5".parse().unwrap();
        assert_eq!(c.pos, [1.5, 70.0, -3.0]);
        assert_eq!((c.yaw, c.pitch), (90.0, -15.5));
        assert!("1,2,3".parse::<Camera>().is_err());
        assert!("1,2,3,nan,0".parse::<Camera>().is_err());
        let r: Resolution = "1920x1080".parse().unwrap();
        assert_eq!((r.width, r.height), (1920, 1080));
        assert_eq!(r.to_string(), "1920x1080");
        assert!("1920".parse::<Resolution>().is_err());
        assert!("0x0".parse::<Resolution>().is_err());
    }

    #[test]
    fn frame_summary_and_look() {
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
        assert!(look_vector(0.0, 90.0).y < -0.99);
        assert!(rss_mib() > 0.0 && peak_rss_mib() >= rss_mib() * 0.5);
    }
}
