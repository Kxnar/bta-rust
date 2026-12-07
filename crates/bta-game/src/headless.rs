//! Headless Vulkan offscreen runner: `play --headless`, rendered scenario
//! checkpoints and the `bench` GPU benchmark. No window is created.

use crate::{
    app::{self, Camera, FrameSummary, OpenedWorld, PlayOptions, RenderBenchOptions},
    config::GameConfig,
    gui::{DebugInfo, GuiContext, GuiState, SystemInfo, UiInput},
    scenario::{self, Scenario, ScenarioReport, ScreenshotRequest, TempDir},
    streaming::{self, ChunkStreamer},
};
use anyhow::{Context, Result, ensure};
use bta_assets::PreparedAssets;
use bta_render::{BtaRenderer, FrameStats, RendererConfig, UiDrawList};
use bta_world::{ChunkPos, InputFrame, Sim, World};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Draw the HUD (with F3) for a headless frame.
fn hud_list(
    renderer: &BtaRenderer,
    assets: &PreparedAssets,
    sim: &Sim,
    info: &SystemInfo,
    debug: &DebugInfo,
) -> UiDrawList {
    let (w, h) = renderer.gpu.dimensions();
    let mut list = UiDrawList::new();
    let mut gui = GuiState::default();
    gui.show_f3 = true;
    let mut config = GameConfig::default();
    let icon = |id| renderer.item_icon_layer(id);
    let mut ctx = GuiContext {
        config: &mut config,
        sim: Some(sim),
        assets,
        icon: &icon,
        info,
        debug: Some(debug),
        oxygen: None,
        preparing: false,
    };
    gui.draw(&mut list, w as f32, h as f32, &UiInput::default(), &mut ctx);
    list
}

fn debug_info(stats: Option<&FrameStats>, frames: &[f64], sim: &Sim, rd: u32) -> DebugInfo {
    let s = FrameSummary::from_ms(frames);
    DebugInfo {
        fps: s.mean_fps,
        median_ms: s.median_ms,
        p95_ms: s.p95_ms,
        p99_ms: s.p99_ms,
        cpu_submit_ms: stats.map_or(0.0, |s| s.cpu_submit_ms),
        rss_mib: app::rss_mib(),
        resident_sections: stats.map_or(0, |s| s.resident_sections),
        drawn_sections: stats.map_or(0, |s| s.drawn_sections),
        drawn_quads: stats.map_or(0, |s| s.drawn_quads),
        mesh_jobs: stats.map_or(0, |s| s.active_mesh_jobs),
        chunks_loaded: sim.world.loaded_chunks().count(),
        chunks_in_flight: 0,
        render_distance: rd,
    }
}

/// Render one frame of the player's view (optionally with HUD).
fn render_view(
    renderer: &mut BtaRenderer,
    assets: &PreparedAssets,
    sim: &Sim,
    fov: f32,
    hud: Option<(&SystemInfo, &DebugInfo)>,
) -> Result<FrameStats> {
    let input = app::frame_input(
        sim,
        app::View::of_player(sim),
        fov,
        0.0,
        |id| renderer.item_icon_layer(id),
        hud.is_some(),
    );
    let ui = match hud {
        Some((info, debug)) => hud_list(renderer, assets, sim, info, debug),
        None => UiDrawList::new(),
    };
    renderer.render_frame(&input, &ui)
}

fn write_png(renderer: &BtaRenderer, path: &Path) -> Result<u64> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    renderer
        .capture_screenshot_png(path)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(std::fs::metadata(path)?.len())
}

/// Metrics printed by `play --headless`.
#[derive(Clone, Debug, Serialize)]
pub struct HeadlessMetrics {
    pub gpu_name: String,
    pub backend: String,
    pub driver: String,
    pub mdi: bool,
    pub mdi_count: bool,
    pub gpu_culling: bool,
    pub resolution: String,
    pub render_distance: u32,
    pub asset_load_ms: f64,
    pub renderer_init_ms: f64,
    pub warm_startup_ms: f64,
    pub chunk_load_ms: f64,
    pub mesh_ms: f64,
    pub world_ready_ms: f64,
    pub chunks_loaded: usize,
    pub warmup_frames: u32,
    pub frame_ms: FrameSummary,
    pub cpu_submit_ms_mean: f64,
    pub drawn_quads: u32,
    pub drawn_sections: usize,
    pub resident_sections: usize,
    pub rss_mib: f64,
    pub peak_rss_mib: f64,
    pub camera: [f64; 5],
    pub screenshot: Option<PathBuf>,
    pub screenshot_bytes: Option<u64>,
}

impl HeadlessMetrics {
    pub fn format(&self) -> String {
        let f = &self.frame_ms;
        let mut s = format!(
            "GPU            {} ({} / {})\n\
             features       MDI {} (count {}), compute culling {}\n\
             target         {} offscreen, render distance {} chunks\n\
             camera         {:.2} {:.2} {:.2}  yaw {:.1} pitch {:.1}\n\
             warm startup   {:.1} ms (assets {:.1} ms + renderer {:.1} ms)\n\
             world ready    {:.1} ms ({} chunks in {:.1} ms, meshing {:.1} ms)\n\
             frames         {} timed (+{} warmup): min {:.2} / median {:.2} / p95 {:.2} / p99 {:.2} ms, {:.1} FPS mean, {:.1} FPS 1% low\n\
             cpu submit     {:.2} ms mean\n\
             geometry       {} quads, {} drawn / {} resident sections\n\
             memory         RSS {:.0} MiB, peak {:.0} MiB",
            self.gpu_name,
            self.backend,
            self.driver,
            yes(self.mdi),
            yes(self.mdi_count),
            yes(self.gpu_culling),
            self.resolution,
            self.render_distance,
            self.camera[0],
            self.camera[1],
            self.camera[2],
            self.camera[3],
            self.camera[4],
            self.warm_startup_ms,
            self.asset_load_ms,
            self.renderer_init_ms,
            self.world_ready_ms,
            self.chunks_loaded,
            self.chunk_load_ms,
            self.mesh_ms,
            f.frames,
            self.warmup_frames,
            f.min_ms,
            f.median_ms,
            f.p95_ms,
            f.p99_ms,
            f.mean_fps,
            f.low_1pct_fps,
            self.cpu_submit_ms_mean,
            self.drawn_quads,
            self.drawn_sections,
            self.resident_sections,
            self.rss_mib,
            self.peak_rss_mib,
        );
        if let (Some(p), Some(b)) = (&self.screenshot, self.screenshot_bytes) {
            s.push_str(&format!("\nscreenshot     {} ({b} bytes)", p.display()));
        }
        s
    }
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// `play --headless`: load the view, render `frames` offscreen frames on the GPU,
/// optionally save a PNG, and report timings.
pub fn run_headless(
    opts: &PlayOptions,
    assets: Arc<PreparedAssets>,
    world: OpenedWorld,
) -> Result<HeadlessMetrics> {
    let OpenedWorld {
        mut sim,
        temp: _temp,
        save_root,
    } = world;
    let t = Instant::now();
    let mut renderer = BtaRenderer::new_headless(assets.clone(), app::renderer_config(opts))
        .context("creating headless Vulkan renderer")?;
    let renderer_init_ms = ms_since(t);
    let asset_load_ms = assets.timings.total.as_secs_f64() * 1000.0;
    let info = app::system_info(&renderer, opts.gpu_culling);
    if let Some(cam) = opts.camera {
        app::apply_camera(&mut sim, cam);
    }
    let t = Instant::now();
    let mut streamer = ChunkStreamer::new(
        &sim.world,
        Some(&save_root),
        ChunkStreamer::default_threads(),
    )?;
    streamer.flush(&mut sim, opts.render_distance)?;
    let chunk_load_ms = ms_since(t);
    let tm = Instant::now();
    renderer.set_season(sim.seasons);
    renderer.flush_all_meshes(&mut sim.world, sim.player.eye())?;
    let mesh_ms = ms_since(tm);
    let world_ready_ms = ms_since(t);

    let frames = opts.frames.unwrap_or(10).max(1);
    let warmup = 2.min(frames - 1);
    let mut times = Vec::with_capacity(frames as usize);
    let mut submit = Vec::with_capacity(frames as usize);
    let mut last: Option<FrameStats> = None;
    for i in 0..frames {
        let debug = debug_info(last.as_ref(), &times, &sim, opts.render_distance);
        let hud = opts.hud.then_some((&info, &debug));
        let stats = render_view(&mut renderer, &assets, &sim, opts.fov, hud)?;
        if i >= warmup {
            times.push(stats.frame_time_ms);
            submit.push(stats.cpu_submit_ms);
        }
        last = Some(stats);
    }
    let last = last.expect("at least one frame");
    let (screenshot, screenshot_bytes) = match &opts.screenshot {
        Some(p) => (Some(p.clone()), Some(write_png(&renderer, p)?)),
        None => (None, None),
    };
    let p = sim.player.eye();
    Ok(HeadlessMetrics {
        gpu_name: info.gpu_name.clone(),
        backend: info.backend.clone(),
        driver: info.driver.clone(),
        mdi: info.mdi,
        mdi_count: info.mdi_count,
        gpu_culling: last.using_gpu_culling,
        resolution: opts.resolution.to_string(),
        render_distance: opts.render_distance,
        asset_load_ms,
        renderer_init_ms,
        warm_startup_ms: asset_load_ms + renderer_init_ms,
        chunk_load_ms,
        mesh_ms,
        world_ready_ms,
        chunks_loaded: sim.world.loaded_chunks().count(),
        warmup_frames: warmup,
        frame_ms: FrameSummary::from_ms(&times),
        cpu_submit_ms_mean: submit.iter().sum::<f64>() / submit.len().max(1) as f64,
        drawn_quads: last.drawn_quads,
        drawn_sections: last.drawn_sections,
        resident_sections: last.resident_sections,
        rss_mib: app::rss_mib(),
        peak_rss_mib: app::peak_rss_mib(),
        camera: [
            p.x,
            p.y,
            p.z,
            f64::from(sim.player.yaw),
            f64::from(sim.player.pitch),
        ],
        screenshot,
        screenshot_bytes,
    })
}

/// Where a scenario checkpoint image goes: only the file name of the scenario's
/// `path` is kept, placed under `dir`, so scenarios can never write into the tree.
pub fn checkpoint_path(dir: &Path, name: &str, path: &str) -> PathBuf {
    let file = Path::new(path)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| {
            let safe: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            format!("{safe}.png")
        });
    let file = if file.to_ascii_lowercase().ends_with(".png") {
        file
    } else {
        format!("{file}.png")
    };
    dir.join(file)
}

/// Default checkpoint directory when `--screenshot-dir` is not given.
pub fn default_screenshot_dir(scenario: &str) -> PathBuf {
    let safe: String = scenario
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    std::env::temp_dir().join("bta-rust-scenarios").join(safe)
}

/// Replay a scenario, rendering the player's view on the GPU at each screenshot step.
pub fn run_rendered_scenario(
    s: &Scenario,
    assets: Arc<PreparedAssets>,
    opts: &PlayOptions,
    dir: &Path,
) -> Result<ScenarioReport> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut renderer = BtaRenderer::new_headless(assets.clone(), app::renderer_config(opts))
        .context("creating headless Vulkan renderer")?;
    let info = app::system_info(&renderer, opts.gpu_culling);
    eprintln!(
        "rendering checkpoints on {} ({:?}) into {}",
        info.gpu_name,
        renderer.adapter_info().backend,
        dir.display()
    );
    let radius = opts.render_distance;
    let offsets = streaming::spiral(radius);
    let mut frame_times: Vec<f64> = vec![];
    let mut hook = |req: &mut ScreenshotRequest<'_>| -> Result<bool> {
        let sim = &mut *req.sim;
        let c = streaming::player_chunk(sim);
        let t = Instant::now();
        sim.world
            .ensure_chunks(offsets.iter().map(|&(dx, dz)| ChunkPos {
                x: c.x + dx,
                z: c.z + dz,
            }))?;
        // The save may have been reopened since the last checkpoint.
        renderer.clear_world()?;
        renderer.set_season(sim.seasons);
        renderer.flush_all_meshes(&mut sim.world, sim.player.eye())?;
        let ready_ms = ms_since(t);
        let mut stats = None;
        for _ in 0..3 {
            let debug = debug_info(stats.as_ref(), &frame_times, sim, radius);
            let hud = opts.hud.then_some((&info, &debug));
            stats = Some(render_view(&mut renderer, &assets, sim, opts.fov, hud)?);
            frame_times.push(stats.as_ref().unwrap().frame_time_ms);
        }
        let stats = stats.unwrap();
        let path = checkpoint_path(dir, req.name, req.path);
        let bytes = write_png(&renderer, &path)?;
        eprintln!(
            "  checkpoint {:?}: {} ({bytes} bytes), world ready {ready_ms:.0} ms, frame {:.2} ms, {} quads",
            req.name,
            path.display(),
            stats.frame_time_ms,
            stats.drawn_quads
        );
        req.frame_ms = Some(stats.frame_time_ms);
        req.output = Some(path.display().to_string());
        Ok(true)
    };
    scenario::run_scenario(s, Some(&assets), &mut hook)
}

/// `bench` report.
#[derive(Clone, Debug, Serialize)]
pub struct RenderBenchReport {
    pub mode: &'static str,
    pub seed: i64,
    pub world_type: &'static str,
    pub render_distance: u32,
    pub resolution: String,
    pub gpu_name: String,
    pub backend: String,
    pub driver: String,
    pub device_type: String,
    pub mdi: bool,
    pub mdi_count: bool,
    pub gpu_culling: bool,
    pub asset_load_ms: f64,
    pub renderer_init_ms: f64,
    pub warm_startup_ms: f64,
    pub chunks_initial: usize,
    pub chunk_load_ms: f64,
    pub mesh_ms: f64,
    pub world_ready_ms: f64,
    /// GPU-complete render time per frame (`FrameStats::frame_time_ms`).
    pub frame_ms: FrameSummary,
    /// Whole loop iteration: sim tick, streaming, mesh upload and render.
    pub loop_ms: FrameSummary,
    pub cpu_submit_ms_mean: f64,
    pub drawn_quads_mean: f64,
    pub drawn_quads_last: u32,
    pub drawn_sections_last: usize,
    pub resident_sections_last: usize,
    pub chunks_loaded_end: usize,
    pub chunks_streamed: usize,
    pub flythrough_blocks: f64,
    pub rss_steady_mib: f64,
    pub rss_peak_mib: f64,
}

impl RenderBenchReport {
    pub fn format_table(&self) -> String {
        let row = |name: &str, f: &FrameSummary| {
            format!(
                "  {name:<10} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>9.1} {:>9.1}\n",
                f.min_ms,
                f.mean_ms,
                f.median_ms,
                f.p95_ms,
                f.p99_ms,
                f.max_ms,
                f.mean_fps,
                f.low_1pct_fps
            )
        };
        let mut s = String::new();
        s.push_str(&format!(
            "bta-rust GPU bench ({}) - {} seed {} - render distance {} - {}\n",
            self.mode, self.world_type, self.seed, self.render_distance, self.resolution
        ));
        s.push_str(&format!(
            "  GPU        {} [{} / {} / {}]\n  features   MDI {} (count {}), compute culling {}\n",
            self.gpu_name,
            self.device_type,
            self.backend,
            self.driver,
            yes(self.mdi),
            yes(self.mdi_count),
            yes(self.gpu_culling)
        ));
        s.push_str(&format!(
            "  startup    {:.1} ms warm (assets {:.1} + renderer {:.1})\n",
            self.warm_startup_ms, self.asset_load_ms, self.renderer_init_ms
        ));
        s.push_str(&format!(
            "  world      {:.1} ms ready: {} chunks generated in {:.1} ms, meshed in {:.1} ms\n",
            self.world_ready_ms, self.chunks_initial, self.chunk_load_ms, self.mesh_ms
        ));
        s.push_str(&format!(
            "  {:<10} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>9} {:>9}\n",
            "ms", "min", "mean", "median", "p95", "p99", "max", "FPS", "1% low"
        ));
        s.push_str(&row("render", &self.frame_ms));
        s.push_str(&row("loop", &self.loop_ms));
        s.push_str(&format!(
            "  geometry   {:.0} quads mean ({} last), {} drawn / {} resident sections\n",
            self.drawn_quads_mean,
            self.drawn_quads_last,
            self.drawn_sections_last,
            self.resident_sections_last
        ));
        if self.mode == "gpu-flythrough" {
            s.push_str(&format!(
                "  streaming  {:.0} blocks flown, {} chunks streamed, {} loaded at end\n",
                self.flythrough_blocks, self.chunks_streamed, self.chunks_loaded_end
            ));
        }
        s.push_str(&format!(
            "  memory     RSS {:.0} MiB steady, {:.0} MiB peak (VmHWM)\n  cpu submit {:.2} ms mean",
            self.rss_steady_mib, self.rss_peak_mib, self.cpu_submit_ms_mean
        ));
        s
    }
}

/// Real headless Vulkan benchmark over a freshly generated world.
pub fn render_bench(opts: &RenderBenchOptions) -> Result<RenderBenchReport> {
    ensure!(opts.frames > 0, "--frames must be positive");
    ensure!(
        crate::config::RENDER_DISTANCE_RANGE.contains(&opts.render_distance),
        "render distance must be in 4..=32"
    );
    let t = Instant::now();
    let assets = crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())?
        .context("GPU bench needs prepared assets; run `bta-rust prepare` first")?;
    let asset_load_ms = ms_since(t);
    let assets = Arc::new(assets);
    let t = Instant::now();
    let config = RendererConfig {
        width: opts.resolution.width,
        height: opts.resolution.height,
        view_distance: opts.render_distance as f32 * 16.0,
        ..Default::default()
    };
    let mut renderer = BtaRenderer::new_headless(assets.clone(), config)
        .context("creating headless Vulkan renderer")?;
    let renderer_init_ms = ms_since(t);
    let info = renderer.adapter_info().clone();

    let temp = TempDir::new("bench")?;
    let save = temp.path().join("world");
    let world = World::create_new(&save, "Bench", opts.seed, opts.world_type)?;
    let mut sim = Sim::with_registry(world, Arc::new(assets.registry.clone()))?;
    let surface = sim.player.position.y;
    app::apply_camera(
        &mut sim,
        Camera {
            pos: [0.5, surface + 24.0, 0.5],
            yaw: 45.0,
            pitch: 20.0,
        },
    );
    let t = Instant::now();
    let mut streamer =
        ChunkStreamer::new(&sim.world, Some(&save), ChunkStreamer::default_threads())?;
    streamer.flush(&mut sim, opts.render_distance)?;
    let chunks_initial = sim.world.loaded_chunks().count();
    let chunk_load_ms = ms_since(t);
    let tm = Instant::now();
    renderer.set_season(sim.seasons);
    renderer.flush_all_meshes(&mut sim.world, sim.player.eye())?;
    let mesh_ms = ms_since(tm);
    let world_ready_ms = ms_since(t);
    let streamed_before = streamer.total_inserted;

    let start = sim.player.position;
    let mut frame_ms = Vec::with_capacity(opts.frames as usize);
    let mut loop_ms = Vec::with_capacity(opts.frames as usize);
    let mut submit = 0.0;
    let mut quads = 0.0;
    let mut last = None;
    for _ in 0..opts.frames {
        let t = Instant::now();
        if opts.flythrough {
            sim.step(InputFrame {
                forward: 1.0,
                sprint: true,
                yaw: Some(45.0),
                pitch: Some(20.0),
                ..Default::default()
            })?;
            streamer.update(
                &mut sim,
                opts.render_distance,
                streaming::LIVE_INSERT_BUDGET,
            )?;
            renderer.set_season(sim.seasons);
            renderer.sync_world(&mut sim.world, sim.player.eye())?;
        }
        let stats = render_view(&mut renderer, &assets, &sim, 70.0, None)?;
        loop_ms.push(ms_since(t));
        frame_ms.push(stats.frame_time_ms);
        submit += stats.cpu_submit_ms;
        quads += f64::from(stats.drawn_quads);
        last = Some(stats);
    }
    let last = last.expect("frames > 0");
    let n = f64::from(opts.frames);
    Ok(RenderBenchReport {
        mode: if opts.flythrough {
            "gpu-flythrough"
        } else {
            "gpu-stationary"
        },
        seed: opts.seed,
        world_type: opts.world_type.key(),
        render_distance: opts.render_distance,
        resolution: opts.resolution.to_string(),
        gpu_name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        driver: format!("{} {}", info.driver, info.driver_info),
        device_type: format!("{:?}", info.device_type),
        mdi: renderer.gpu.supports_mdi,
        mdi_count: renderer.gpu.supports_mdi_count,
        gpu_culling: last.using_gpu_culling,
        asset_load_ms,
        renderer_init_ms,
        warm_startup_ms: asset_load_ms + renderer_init_ms,
        chunks_initial,
        chunk_load_ms,
        mesh_ms,
        world_ready_ms,
        frame_ms: FrameSummary::from_ms(&frame_ms),
        loop_ms: FrameSummary::from_ms(&loop_ms),
        cpu_submit_ms_mean: submit / n,
        drawn_quads_mean: quads / n,
        drawn_quads_last: last.drawn_quads,
        drawn_sections_last: last.drawn_sections,
        resident_sections_last: last.resident_sections,
        chunks_loaded_end: sim.world.loaded_chunks().count(),
        chunks_streamed: streamer.total_inserted - streamed_before,
        flythrough_blocks: (sim.player.position - start).length(),
        rss_steady_mib: app::rss_mib(),
        rss_peak_mib: app::peak_rss_mib(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_paths_stay_in_dir() {
        let d = Path::new("/tmp/shots");
        assert_eq!(
            checkpoint_path(d, "spawn", "target/scenarios/overworld_spawn.png"),
            d.join("overworld_spawn.png")
        );
        assert_eq!(checkpoint_path(d, "a b", ""), d.join("a_b.png"));
        assert_eq!(checkpoint_path(d, "x", "../../evil"), d.join("evil.png"));
        assert!(default_screenshot_dir("v/../x").starts_with(std::env::temp_dir()));
    }

    /// Real offscreen render when assets and a GPU adapter exist; skipped otherwise.
    #[test]
    fn headless_flat_frame_smoke() {
        let Some(assets) =
            crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                .ok()
                .flatten()
        else {
            eprintln!("skipping: no prepared BTA assets");
            return;
        };
        let mut opts = crate::launcher::play_options(
            &GameConfig::default(),
            None,
            (bta_world::WorldType::Flat, 3),
        );
        opts.render_distance = 4;
        opts.resolution = crate::app::Resolution {
            width: 160,
            height: 90,
        };
        opts.frames = Some(3);
        opts.hud = true;
        opts.camera = Some(Camera {
            pos: [0.5, 12.0, 0.5],
            yaw: 0.0,
            pitch: 30.0,
        });
        let temp = TempDir::new("smoke").unwrap();
        opts.screenshot = Some(temp.path().join("shot.png"));
        let world = app::open_world(&opts, Some(&assets)).unwrap();
        let m = match run_headless(&opts, Arc::new(assets), world) {
            Ok(m) => m,
            Err(e) if format!("{e:#}").contains("adapter") => {
                eprintln!("skipping: {e:#}");
                return;
            }
            Err(e) => panic!("{e:#}"),
        };
        println!("{}", m.format());
        assert_eq!(m.frame_ms.frames, 1);
        assert!(m.chunks_loaded >= 81);
        assert!(m.drawn_quads > 0 && m.screenshot_bytes.unwrap() > 0);
    }

    /// Render every GUI screen offscreen (title, worlds, create, options, pause,
    /// inventory) and check each produced a varied image. Skipped without assets/GPU.
    #[test]
    fn gui_screens_render_offscreen() {
        use crate::gui::{InvTab, Screen};
        let Some(assets) =
            crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                .ok()
                .flatten()
        else {
            eprintln!("skipping: no prepared BTA assets");
            return;
        };
        let assets = Arc::new(assets);
        let config = RendererConfig {
            width: 854,
            height: 480,
            view_distance: 64.0,
            ..Default::default()
        };
        let mut r = match BtaRenderer::new_headless(assets.clone(), config) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipping: {e:#}");
                return;
            }
        };
        let mut info = app::system_info(&r, true);
        info.cache = Some("/cache/bta-rust/v8.0.1".into());
        let mut sim = Sim::with_registry(
            World::new(5, bta_world::WorldType::Flat),
            Arc::new(assets.registry.clone()),
        )
        .unwrap();
        sim.player.creative = true;
        sim.inventory.slots[0] = Some(bta_world::ItemStack::new(
            bta_world::inventory::block_item(&sim.registry, 50),
            64,
        ));
        sim.inventory.slots[12] = Some(bta_world::ItemStack::new(
            bta_world::inventory::block_item(&sim.registry, 280),
            7,
        ));
        r.flush_all_meshes(&mut sim.world, sim.player.eye())
            .unwrap();
        let dir = std::env::temp_dir().join("bta-rust-gui-test");
        std::fs::create_dir_all(&dir).unwrap();
        let screens: [(&str, Vec<Screen>, bool); 6] = [
            ("title", vec![Screen::Title], false),
            ("worlds", vec![Screen::Title, Screen::Worlds], false),
            ("create", vec![Screen::Title, Screen::Create], false),
            ("options", vec![Screen::Pause, Screen::Options], true),
            ("pause", vec![Screen::Pause], true),
            ("inventory", vec![Screen::Inventory], true),
        ];
        for (name, stack, with_sim) in screens {
            let mut gui = GuiState::default();
            gui.stack = stack;
            gui.tab = InvTab::Creative;
            let mut cfg = GameConfig::default();
            let icon = |id| r.item_icon_layer(id);
            let mut list = UiDrawList::new();
            let input = UiInput {
                mouse: [427.0, 200.0],
                ..Default::default()
            };
            let mut ctx = GuiContext {
                config: &mut cfg,
                sim: with_sim.then_some(&sim),
                assets: &assets,
                icon: &icon,
                info: &info,
                debug: None,
                oxygen: None,
                preparing: false,
            };
            gui.draw(&mut list, 854.0, 480.0, &input, &mut ctx);
            let frame = app::frame_input(
                &sim,
                app::View::of_player(&sim),
                70.0,
                0.0,
                |id| r.item_icon_layer(id),
                false,
            );
            r.render_frame(&frame, &list).unwrap();
            let path = dir.join(format!("{name}.png"));
            r.capture_screenshot_png(&path).unwrap();
            let (_, _, px) = r.capture_offscreen_rgba().unwrap();
            let distinct: std::collections::HashSet<[u8; 4]> =
                px.as_chunks::<4>().0.iter().copied().collect();
            println!("{name}: {} ({} colors)", path.display(), distinct.len());
            assert!(distinct.len() > 8, "{name} looks blank");
        }
    }
}
