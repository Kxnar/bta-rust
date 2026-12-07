//! Headless Vulkan offscreen runner: `play --headless`, rendered scenario
//! checkpoints and the `bench` GPU benchmark. No window is created.

use crate::{
    app::{self, Camera, FrameSummary, OpenedWorld, PlayOptions, RenderBenchOptions},
    config::GameConfig,
    effects::{self, ClientEffects, FrameOptions},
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

/// HUD settings for a headless frame.
#[derive(Clone, Copy)]
struct Hud<'a> {
    info: &'a SystemInfo,
    debug: &'a DebugInfo,
    f3: bool,
    /// Screen drawn over the HUD (`BtaVisualOracle` `screen`).
    screen: Option<app::StartScreen>,
    /// Saved player fields (pause-screen score, inventory hotbar page).
    saved: app::SavedPlayerInfo,
    /// Settings shown on Options pages and used for the GUI scale.
    config: &'a GameConfig,
}

/// The settings a headless capture runs with (the `BtaVisualOracle` defaults:
/// view bobbing off, brightness/gamma/GUI scale from the command line).
fn capture_config(opts: &PlayOptions) -> GameConfig {
    GameConfig {
        fov: opts.fov,
        brightness: opts.brightness,
        gamma: opts.gamma,
        gui_scale: opts.gui_scale,
        colorblind: opts.colorblind,
        view_bobbing: false,
        render_distance: opts.render_distance,
        ..GameConfig::default()
    }
}

/// The GUI stack and container menu for a headless `--screen`.
fn open_screen(gui: &mut GuiState, screen: app::StartScreen) {
    use crate::gui::{Screen, menu::MenuKind, options::Page};
    match screen {
        app::StartScreen::Pause => gui.stack = vec![Screen::Pause],
        app::StartScreen::Inventory => {
            gui.menu.kind = MenuKind::Player;
            gui.stack = vec![Screen::Inventory];
        }
        app::StartScreen::Creative => {
            gui.menu.kind = MenuKind::Creative;
            gui.stack = vec![Screen::Inventory];
        }
        app::StartScreen::OptionsGeneral => gui.open_options(Page::General),
        app::StartScreen::OptionsVideo => gui.open_options(Page::Video),
        app::StartScreen::OptionsControls => gui.open_options(Page::Controls),
        app::StartScreen::Guidebook => gui.open_guidebook_cover(),
        app::StartScreen::PhotoMode => gui.open_photo_mode(),
        app::StartScreen::CreateWorld => {
            gui.form.seed_hint = 1_694_224_006_195_277_731;
            gui.stack = vec![Screen::Create];
        }
        app::StartScreen::Stats => gui.stack = vec![Screen::Stats],
    }
}

/// Draw the HUD (optionally with F3) for a headless frame.
fn hud_list(
    renderer: &BtaRenderer,
    assets: &PreparedAssets,
    sim: &Sim,
    hud: Hud<'_>,
) -> (UiDrawList, Option<usize>) {
    let (w, h) = renderer.gpu.dimensions();
    let mut list = UiDrawList::new();
    let mut gui = GuiState::default();
    gui.show_f3 = hud.f3;
    gui.score = hud.saved.score;
    gui.hotbar_offset = hud.saved.hotbar_offset;
    if let Some(screen) = hud.screen {
        open_screen(&mut gui, screen);
    }
    let mut config = hud.config.clone();
    let icon = |id, meta| renderer.item_stack_icon_layer(id, meta);
    let measure = |t: &str| renderer.measure_text(t, 1.0);
    let covered = hud.screen.is_some_and(app::StartScreen::covers_world);
    let mut ctx = GuiContext {
        config: &mut config,
        sim: (!covered).then_some(sim),
        assets,
        icon: &icon,
        measure: &measure,
        info: hud.info,
        debug: Some(hud.debug),
        preparing: false,
    };
    // The oracle never moves the cursor: LWJGL's (0, 0) is the bottom-left corner,
    // which is where `ScreenInventory` aims the player preview.
    let input = UiInput {
        mouse: [0.0, h as f32],
        ..UiInput::default()
    };
    gui.draw(&mut list, w as f32, h as f32, &input, &mut ctx);
    (list, gui.backdrop)
}

fn debug_info(stats: Option<&FrameStats>, frames: &[f64], sim: &Sim, rd: u32) -> DebugInfo {
    let s = FrameSummary::from_ms(frames);
    DebugInfo {
        fps: s.mean_fps,
        median_ms: s.median_ms,
        p95_ms: s.p95_ms,
        p99_ms: s.p99_ms,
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

struct ViewSettings {
    fov: f32,
    render_distance: u32,
    show_hand: bool,
}
/// Render one frame of the player's view (optionally with HUD) with the full
/// simulation-driven details: BTA atmosphere, first-person hand, selection, mobs,
/// plus the client effects (`FrameEffects`: dimension, weather, particles,
/// breaking cracks, vignette and screen overlays).
fn render_view(
    renderer: &mut BtaRenderer,
    assets: &PreparedAssets,
    sim: &Sim,
    fx: &mut ClientEffects,
    settings: ViewSettings,
    hud: Option<Hud<'_>>,
    display: (f32, f32),
) -> Result<FrameStats> {
    let ViewSettings {
        fov,
        render_distance,
        show_hand,
    } = settings;
    let photo = hud.and_then(|h| h.screen) == Some(app::StartScreen::PhotoMode);
    if hud.is_some() {
        // HudIngame.renderVignette runs once per rendered HUD frame.
        fx.step_vignette(effects::player_brightness(sim, 0.0));
    }
    // Photo Mode returns before the in-game HUD: no HUD overlays and no vignette.
    let mut sample = app::SampledEffects::sample(
        fx,
        sim,
        0.0,
        FrameOptions {
            hud_visible: hud.is_some() && !photo,
            vignette: !photo,
            // Headless captures animate from the pinned world time (deterministic).
            tick_animations: false,
        },
    );
    let extra = &mut sample.effects;
    if let Some(h) = hud {
        app::apply_display_settings(
            extra,
            h.config.brightness,
            h.config.gamma,
            h.config.colorblind,
        );
    } else {
        app::apply_display_settings(extra, display.0, display.1, 0);
    }
    let mut view = crate::camera::camera_view(&sim.world, app::View::of_player(sim), fx.camera);
    let mut show_hand = show_hand && !fx.camera.is_third_person();
    if photo {
        let p = crate::gui::photo::PhotoState::default();
        view = app::photo_view(sim, &p);
        extra.photo_ortho = Some(p.ortho(renderer.gpu.dimensions().1 as f32));
        extra.third_person_player = extra.preview_player.clone();
        show_hand = false;
    }
    let input = app::sample_view(
        sim,
        view,
        fov,
        0.0,
        |id| renderer.item_icon_layer(id),
        show_hand,
    );
    let frame = sample.world_frame(input, sim, render_distance, show_hand);
    let ui = match hud {
        Some(hud) => {
            let (list, backdrop) = hud_list(renderer, assets, sim, hud);
            // Container sheets live in the backdrop slot (see `gui::sheets`).
            if let Some(i) = backdrop
                && let Err(e) = renderer.set_title_backdrop(i)
            {
                tracing::warn!("GUI sheet atlas {i}: {e:#}");
            }
            list
        }
        None => UiDrawList::new(),
    };
    renderer.render_frame(&frame, &ui)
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
pub(crate) struct HeadlessMetrics {
    pub(crate) gpu_name: String,
    pub(crate) backend: String,
    pub(crate) driver: String,
    pub(crate) mdi: bool,
    pub(crate) mdi_count: bool,
    pub(crate) gpu_culling: bool,
    pub(crate) resolution: String,
    pub(crate) render_distance: u32,
    pub(crate) asset_load_ms: f64,
    pub(crate) renderer_init_ms: f64,
    pub(crate) warm_startup_ms: f64,
    pub(crate) chunk_load_ms: f64,
    pub(crate) mesh_ms: f64,
    pub(crate) world_ready_ms: f64,
    pub(crate) chunks_loaded: usize,
    pub(crate) warmup_frames: u32,
    pub(crate) frame_ms: FrameSummary,
    pub(crate) cpu_submit_ms_mean: f64,
    pub(crate) drawn_quads: u32,
    pub(crate) drawn_sections: usize,
    pub(crate) resident_sections: usize,
    pub(crate) rss_mib: f64,
    pub(crate) peak_rss_mib: f64,
    pub(crate) camera: [f64; 5],
    pub(crate) screenshot: Option<PathBuf>,
    pub(crate) screenshot_bytes: Option<u64>,
}

impl HeadlessMetrics {
    pub(crate) fn format(&self) -> String {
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
pub(crate) fn run_headless(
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
    if let Some(time) = opts.time {
        sim.seasons.time = time;
    }
    sim.player.equip_progress = 1.0;
    sim.player.prev_equip_progress = 1.0;
    let t = Instant::now();
    let mut streamer = ChunkStreamer::new(
        &sim.world,
        Some(&save_root),
        ChunkStreamer::default_threads(),
    )?;
    streamer.flush(&mut sim, opts.render_distance)?;
    sim.settle_fog_brightness();
    let chunk_load_ms = ms_since(t);
    let tm = Instant::now();
    renderer.set_season(sim.seasons);
    renderer.flush_all_meshes(&mut sim.world, sim.player.eye())?;
    let mesh_ms = ms_since(tm);
    let world_ready_ms = ms_since(t);

    let frames = opts.frames.unwrap_or(10).max(1);
    let warmup = 2.min(frames - 1);
    let mut fx = ClientEffects::new(&sim);
    let draw_hud = opts.hud || opts.screen.is_some();
    let saved = app::saved_player_info(&save_root);
    let config = capture_config(opts);
    if draw_hud {
        // Captures show the converged vignette (`1 - brightness`), like the Java
        // oracle's steady state, instead of a transient from 1.0.
        fx.settle_vignette_steady(&sim);
    }
    let mut times = Vec::with_capacity(frames as usize);
    let mut submit = Vec::with_capacity(frames as usize);
    let mut last: Option<FrameStats> = None;
    for i in 0..frames {
        let debug = debug_info(last.as_ref(), &times, &sim, opts.render_distance);
        let hud = draw_hud.then_some(Hud {
            info: &info,
            debug: &debug,
            f3: opts.f3,
            screen: opts.screen,
            saved,
            config: &config,
        });
        let stats = render_view(
            &mut renderer,
            &assets,
            &sim,
            &mut fx,
            ViewSettings {
                fov: opts.fov,
                render_distance: opts.render_distance,
                show_hand: draw_hud,
            },
            hud,
            (opts.brightness, opts.gamma),
        )?;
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
pub(crate) fn checkpoint_path(dir: &Path, name: &str, path: &str) -> PathBuf {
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
pub(crate) fn default_screenshot_dir(scenario: &str) -> PathBuf {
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
pub(crate) fn run_rendered_scenario(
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
        let mut fx = ClientEffects::new(sim);
        fx.settle_vignette_steady(sim);
        let config = capture_config(opts);
        for _ in 0..3 {
            let debug = debug_info(stats.as_ref(), &frame_times, sim, radius);
            let hud = opts.hud.then_some(Hud {
                info: &info,
                debug: &debug,
                f3: opts.f3,
                screen: None,
                saved: app::SavedPlayerInfo::default(),
                config: &config,
            });
            stats = Some(render_view(
                &mut renderer,
                &assets,
                sim,
                &mut fx,
                ViewSettings {
                    fov: opts.fov,
                    render_distance: radius,
                    show_hand: true,
                },
                hud,
                (opts.brightness, opts.gamma),
            )?);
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
pub(crate) struct RenderBenchReport {
    pub(crate) mode: &'static str,
    pub(crate) seed: i64,
    pub(crate) world_type: &'static str,
    pub(crate) render_distance: u32,
    pub(crate) resolution: String,
    pub(crate) gpu_name: String,
    pub(crate) backend: String,
    pub(crate) driver: String,
    pub(crate) device_type: String,
    pub(crate) mdi: bool,
    pub(crate) mdi_count: bool,
    pub(crate) gpu_culling: bool,
    pub(crate) asset_load_ms: f64,
    pub(crate) renderer_init_ms: f64,
    pub(crate) warm_startup_ms: f64,
    pub(crate) chunks_initial: usize,
    pub(crate) chunk_load_ms: f64,
    pub(crate) mesh_ms: f64,
    pub(crate) world_ready_ms: f64,
    /// GPU-complete render time per frame (`FrameStats::frame_time_ms`).
    pub(crate) frame_ms: FrameSummary,
    /// Whole loop iteration: sim tick, streaming, mesh upload and render.
    pub(crate) loop_ms: FrameSummary,
    pub(crate) cpu_submit_ms_mean: f64,
    pub(crate) drawn_quads_mean: f64,
    pub(crate) drawn_quads_last: u32,
    pub(crate) drawn_sections_last: usize,
    pub(crate) resident_sections_last: usize,
    pub(crate) chunks_loaded_end: usize,
    pub(crate) chunks_streamed: usize,
    pub(crate) flythrough_blocks: f64,
    pub(crate) rss_steady_mib: f64,
    pub(crate) rss_peak_mib: f64,
}

impl RenderBenchReport {
    pub(crate) fn format_table(&self) -> String {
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
pub(crate) fn render_bench(opts: &RenderBenchOptions) -> Result<RenderBenchReport> {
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
    let mut fx = ClientEffects::new(&sim);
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
            let st = streamer.update(
                &mut sim,
                opts.render_distance,
                streaming::LIVE_INSERT_BUDGET,
            )?;
            if !st.unloaded_sections.is_empty() {
                renderer.evict_sections(&st.unloaded_sections);
            }
            renderer.set_season(sim.seasons);
            renderer.sync_world(&mut sim.world, sim.player.eye())?;
        }
        if opts.flythrough {
            fx.tick(&sim, &[]);
        }
        let stats = render_view(
            &mut renderer,
            &assets,
            &sim,
            &mut fx,
            ViewSettings {
                fov: 70.0,
                render_distance: opts.render_distance,
                show_hand: false,
            },
            None,
            (0.5, 0.5),
        )?;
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

    /// Render every GUI screen and HUD variant offscreen at 1280x720 into
    /// `/tmp/bta-parity-gui/` (or `$BTA_PARITY_GUI_DIR`) and check each produced a
    /// varied image. Skipped without prepared assets or a GPU adapter.
    #[test]
    fn gui_screens_render_offscreen() {
        let Some(assets) =
            crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                .ok()
                .flatten()
        else {
            eprintln!("skipping: no prepared BTA assets");
            return;
        };
        let dir = std::env::var_os("BTA_PARITY_GUI_DIR")
            .map_or_else(|| PathBuf::from("/tmp/bta-parity-gui"), PathBuf::from);
        match gallery::render(crate::gui::sheets::shared(assets), &dir, 1280, 720) {
            Ok(shots) => {
                for (name, path, colors) in shots {
                    println!("{name}: {} ({colors} colors)", path.display());
                    assert!(colors > 8, "{name} looks blank");
                }
            }
            Err(e) if format!("{e:#}").contains("adapter") => eprintln!("skipping: {e:#}"),
            Err(e) => panic!("{e:#}"),
        }
    }
}

/// Offscreen gallery of every GUI screen, used by the GUI parity test.
#[cfg(test)]
mod gallery {
    use super::*;
    use crate::gui::{Screen, menu::MenuKind, screens::SignEdit};
    use crate::tiles::{self, Machine, MachineKind};
    use bta_world::{BlockPos, ItemStack, inventory::block_item};

    fn find_item(reg: &bta_core::registry::RegistryBundle, needle: &str) -> Option<u16> {
        reg.items
            .iter()
            .find(|i| i.namespace_id.contains(needle))
            .map(|i| i.id)
    }

    struct Shot {
        name: &'static str,
        stack: Vec<Screen>,
        menu: MenuKind,
        prep: fn(&mut GuiState),
        with_sim: bool,
        f3: bool,
        /// Cursor in logical GUI pixels.
        mouse: [f32; 2],
        setup: fn(&mut Sim),
    }

    pub(crate) fn render(
        assets: Arc<PreparedAssets>,
        dir: &Path,
        width: u32,
        height: u32,
    ) -> Result<Vec<(&'static str, PathBuf, usize)>> {
        std::fs::create_dir_all(dir)?;
        let rd = 6;
        let config = RendererConfig {
            width,
            height,
            view_distance: rd as f32 * 16.0,
            ..Default::default()
        };
        let mut r = BtaRenderer::new_headless(assets.clone(), config)?;
        let mut info = app::system_info(&r, true);
        info.cache = Some("/cache/bta-rust/v8.0.1".into());
        let temp = TempDir::new("gui-gallery")?;
        let world = World::create_new(
            temp.path().join("world"),
            "Gallery",
            12345,
            bta_world::WorldType::OverworldDefault,
        )?;
        let mut sim = Sim::with_registry(world, Arc::new(assets.registry.clone()))?;
        app::apply_camera(
            &mut sim,
            Camera {
                pos: [0.5, 100.0, 0.5],
                yaw: 45.0,
                pitch: 20.0,
            },
        );
        let c = streaming::player_chunk(&sim);
        sim.world
            .ensure_chunks(streaming::spiral(rd).iter().map(|&(dx, dz)| ChunkPos {
                x: c.x + dx,
                z: c.z + dz,
            }))?;
        let reg = sim.registry.clone();
        let mut put = |slot: usize, id: Option<u16>, n: u16| {
            if let Some(id) = id {
                sim.inventory.slots[slot] = Some(ItemStack::new(id, n));
            }
        };
        let block = |ns: &str| {
            reg.blocks
                .iter()
                .find(|b| b.namespace_id == format!("minecraft:block/{ns}"))
                .map(|b| block_item(&reg, b.id))
        };
        put(0, block("grass"), 64);
        put(1, block("torch_coal"), 32);
        put(2, find_item(&reg, "pickaxe_iron"), 1);
        put(3, block("stone"), 48);
        put(4, find_item(&reg, "food_apple"), 5);
        put(5, block("planks_oak"), 16);
        put(6, find_item(&reg, "sword_iron"), 1);
        put(9, block("dirt"), 12);
        put(12, find_item(&reg, "item/stick"), 7);
        put(13, block("log_oak"), 20);
        put(20, block("leaves_oak"), 64);
        put(30, block("sand"), 33);
        put(31, block("cobble_stone"), 64);
        put(32, block("glass"), 9);
        sim.player.creative = true;

        fn none(_: &mut Sim) {}
        fn survival(sim: &mut Sim) {
            sim.player.creative = false;
            sim.player.flying = false;
            sim.player.health = 13;
            sim.player.armor_points = 7;
            sim.player.air_supply = 152;
            sim.inventory.selected = 1;
        }
        fn creative_arm(sim: &mut Sim) {
            sim.player.creative = true;
            sim.inventory.selected = 8;
        }
        fn grass_in_hand(sim: &mut Sim) {
            survival(sim);
            sim.player.air_supply = 300;
            sim.inventory.selected = 0;
        }
        fn dead(sim: &mut Sim) {
            survival(sim);
            sim.player.health = 0;
            sim.player.dead = true;
        }
        let (lw, lh) = (
            (width as f32 / crate::gui::scaled_resolution(width as f32, height as f32, 0) as f32)
                .ceil(),
            (height as f32 / crate::gui::scaled_resolution(width as f32, height as f32, 0) as f32)
                .ceil(),
        );
        let cx = (lw / 2.0).floor();
        let gx = ((lw - 176.0) / 2.0).floor();
        let gy = ((lh - 166.0) / 2.0).floor();
        let q = (lh / 4.0).floor();
        fn no_prep(_: &mut GuiState) {}
        fn chat_prep(g: &mut GuiState) {
            g.chat_line("<Player> hello from BTA-Rust");
            g.chat_line("§eAvailable commands:");
            g.chat.input = "/time set no".into();
        }
        fn cover_prep(g: &mut GuiState) {
            g.guide.cover = true;
        }
        fn pages_prep(g: &mut GuiState) {
            g.guide.cover = false;
        }
        fn sign_prep(g: &mut GuiState) {
            g.sign = Some(SignEdit {
                pos: BlockPos { x: 0, y: 64, z: 0 },
                lines: [
                    "Welcome to".into(),
                    "Better than".into(),
                    "Adventure!".into(),
                    String::new(),
                ],
                line: 2,
            });
        }
        let shot = |name, stack, mouse, with_sim, setup| Shot {
            name,
            stack,
            menu: MenuKind::Player,
            prep: no_prep,
            with_sim,
            f3: false,
            mouse,
            setup,
        };
        let shots = vec![
            shot("title", vec![Screen::Title], [cx, q + 58.0], false, none),
            shot(
                "worlds",
                vec![Screen::Title, Screen::Worlds],
                [cx + 60.0, lh - 42.0],
                false,
                none,
            ),
            shot(
                "create",
                vec![Screen::Title, Screen::Worlds, Screen::Create],
                [cx, 136.0],
                false,
                none,
            ),
            shot(
                "asset_packs",
                vec![Screen::Title, Screen::AssetPacks],
                [cx, lh - 18.0],
                false,
                none,
            ),
            shot(
                "options",
                vec![Screen::Pause, Screen::Options],
                [cx - 80.0, q + 30.0],
                true,
                creative_arm,
            ),
            shot(
                "pause",
                vec![Screen::Pause],
                [cx, q + 18.0],
                true,
                creative_arm,
            ),
            shot(
                "inventory",
                vec![Screen::Inventory],
                [gx + 16.0, gy + 150.0],
                true,
                survival,
            ),
            Shot {
                menu: MenuKind::Workbench(ORIGIN),
                ..shot(
                    "crafting",
                    vec![Screen::Inventory],
                    [gx + 38.0, gy + 25.0],
                    true,
                    survival,
                )
            },
            Shot {
                menu: MenuKind::Creative,
                ..shot(
                    "creative",
                    vec![Screen::Inventory],
                    [gx + 34.0, gy + 16.0],
                    true,
                    creative_arm,
                )
            },
            Shot {
                menu: MenuKind::Chest(ORIGIN, Some(ORIGIN)),
                ..shot(
                    "chest",
                    vec![Screen::Inventory],
                    [gx + 20.0, gy + 20.0],
                    true,
                    survival,
                )
            },
            Shot {
                menu: MenuKind::Furnace(ORIGIN),
                ..shot(
                    "furnace",
                    vec![Screen::Inventory],
                    [gx + 60.0, gy + 20.0],
                    true,
                    survival,
                )
            },
            Shot {
                menu: MenuKind::Machine(machine_pos(0), MachineKind::BlastFurnace),
                ..shot(
                    "blast_furnace",
                    vec![Screen::Inventory],
                    [gx, gy],
                    true,
                    survival,
                )
            },
            Shot {
                menu: MenuKind::Machine(machine_pos(1), MachineKind::Trommel),
                ..shot("trommel", vec![Screen::Inventory], [gx, gy], true, survival)
            },
            Shot {
                menu: MenuKind::Machine(machine_pos(2), MachineKind::Dispenser),
                ..shot(
                    "dispenser",
                    vec![Screen::Inventory],
                    [gx, gy],
                    true,
                    survival,
                )
            },
            Shot {
                prep: pages_prep,
                ..shot(
                    "guidebook",
                    vec![Screen::Guidebook],
                    [cx - 120.0, 50.0],
                    true,
                    survival,
                )
            },
            shot(
                "achievements",
                vec![Screen::Achievements],
                [cx, q],
                true,
                survival,
            ),
            Shot {
                prep: chat_prep,
                ..shot("chat", vec![Screen::Chat], [0.0, 0.0], true, survival)
            },
            Shot {
                prep: sign_prep,
                ..shot("sign", vec![Screen::SignEdit], [0.0, 0.0], true, survival)
            },
            shot(
                "controls",
                vec![Screen::Pause, Screen::Options, Screen::Controls],
                [cx - 120.0, 40.0],
                true,
                creative_arm,
            ),
            shot("death", vec![Screen::Death], [cx, q + 82.0], true, dead),
            shot(
                "stats",
                vec![Screen::Pause, Screen::Stats],
                [cx, 60.0],
                true,
                survival,
            ),
            shot(
                "photo_mode",
                vec![Screen::PhotoMode],
                [cx, lh - 10.0],
                true,
                none,
            ),
            shot(
                "world_settings",
                vec![
                    Screen::Title,
                    Screen::Worlds,
                    Screen::Create,
                    Screen::WorldSettings,
                ],
                [cx, 60.0],
                false,
                none,
            ),
            shot(
                "sleep",
                vec![Screen::Sleep],
                [cx, lh - 30.0],
                true,
                survival,
            ),
            Shot {
                prep: cover_prep,
                ..shot(
                    "guidebook_cover",
                    vec![Screen::Guidebook],
                    [cx - 100.0, 60.0],
                    true,
                    survival,
                )
            },
            Shot {
                menu: MenuKind::Tile(machine_pos(3), crate::gui::menu::TileUi::Activator),
                ..shot(
                    "activator",
                    vec![Screen::Inventory],
                    [gx, gy],
                    true,
                    survival,
                )
            },
            Shot {
                menu: MenuKind::Tile(machine_pos(4), crate::gui::menu::TileUi::Flag),
                ..shot(
                    "flag_editor",
                    vec![Screen::Inventory],
                    [gx + 60.0, gy + 30.0],
                    true,
                    survival,
                )
            },
            shot("hud_survival", vec![], [0.0, 0.0], true, survival),
            shot("hud_creative_arm", vec![], [0.0, 0.0], true, creative_arm),
            shot("hud_grass_hand", vec![], [0.0, 0.0], true, grass_in_hand),
            Shot {
                f3: true,
                ..shot("hud_f3", vec![], [0.0, 0.0], true, grass_in_hand)
            },
        ];
        r.set_season(sim.seasons);
        r.flush_all_meshes(&mut sim.world, sim.player.eye())?;
        let reg = sim.registry.clone();
        let item = |ns: &str| find_item(&reg, ns);
        let mut blast = Machine::new(MachineKind::BlastFurnace);
        blast.slots[0] = item("item/ingot_iron").map(|id| ItemStack::new(id, 12));
        blast.slots[2] = item("item/nethercoal").map(|id| ItemStack::new(id, 5));
        blast.slots[3] = item("item/ingot_steel").map(|id| ItemStack::new(id, 3));
        (blast.burn_ticks, blast.max_burn_ticks, blast.cook_ticks) = (900, 1600, 60);
        sim.world
            .set_block(machine_pos(0), tiles::BLAST_FURNACE_IDLE, 0);
        sim.world
            .set_container(machine_pos(0), blast.to_container());
        let mut trommel = Machine::new(MachineKind::Trommel);
        trommel.slots[0] = block("gravel").map(|id| ItemStack::new(id, 32));
        trommel.slots[4] = item("item/coal").map(|id| ItemStack::new(id, 8));
        (trommel.burn_ticks, trommel.max_burn_ticks) = (700, 1600);
        sim.world.set_block(machine_pos(1), tiles::TROMMEL_IDLE, 0);
        sim.world
            .set_container(machine_pos(1), trommel.to_container());
        let mut disp = Machine::new(MachineKind::Dispenser);
        disp.slots[4] = item("ammo_arrow").map(|id| ItemStack::new(id, 64));
        sim.world.set_block(machine_pos(2), tiles::DISPENSER, 0);
        sim.world.set_container(machine_pos(2), disp.to_container());
        sim.world.set_block(machine_pos(3), 561, 0);
        let mut act = [None; 9];
        act[2] = item("ammo_arrow").map(|id| ItemStack::new(id, 16));
        sim.world.set_container(
            machine_pos(3),
            bta_world::containers::Container::Activator {
                slots: act,
                stack_selector: 2,
                locked_slots: 0,
            },
        );
        sim.world.set_block(machine_pos(4), tiles::FLAG, 0);
        let dye = item("item/dye");
        let pixels =
            std::array::from_fn(|i| ((i % 24) / 8 + 1) as u8 * u8::from((i / 24) % 4 != 0));
        sim.world.set_container(
            machine_pos(4),
            bta_world::containers::Container::Flag {
                pixels,
                colors: [1i16, 11, 4].map(|m| {
                    dye.map(|id| ItemStack {
                        id,
                        count: 1,
                        meta: m,
                    })
                }),
                flipped: true,
            },
        );
        let fx = crate::effects::ClientEffects::new(&sim);
        let mut out = vec![];
        for s in shots {
            sim.player.creative = true;
            sim.player.flying = true;
            sim.player.health = 20;
            sim.player.armor_points = 0;
            sim.player.air_supply = 300;
            sim.player.dead = false;
            sim.inventory.selected = 0;
            // A ticking game raises the hand to full equip; this sim never ticks.
            sim.player.equip_progress = 1.0;
            sim.player.prev_equip_progress = 1.0;
            (s.setup)(&mut sim);
            let scale = crate::gui::scaled_resolution(width as f32, height as f32, 0) as f32;
            let mut gui = GuiState::default();
            gui.stack = s.stack.clone();
            gui.menu.kind = s.menu;
            gui.menu.craft[4] = block("log_oak").map(|id| ItemStack::new(id, 1));
            (s.prep)(&mut gui);
            gui.show_f3 = s.f3;
            gui.refresh_worlds(sample_worlds(), vec![]);
            gui.selected_world = Some(0);
            let mut cfg = GameConfig::default();
            let icon = |id, meta| r.item_stack_icon_layer(id, meta);
            let measure = |t: &str| r.measure_text(t, 1.0);
            let input = UiInput {
                mouse: [s.mouse[0] * scale + 1.0, s.mouse[1] * scale + 1.0],
                ..Default::default()
            };
            let debug = debug_info(None, &[16.6, 16.8, 17.0], &sim, rd);
            let mut list = UiDrawList::new();
            let mut ctx = GuiContext {
                config: &mut cfg,
                sim: s.with_sim.then_some(&sim),
                assets: &assets,
                icon: &icon,
                measure: &measure,
                info: &info,
                debug: Some(&debug),
                preparing: false,
            };
            gui.draw(&mut list, width as f32, height as f32, &input, &mut ctx);
            let sample = app::SampledEffects::sample(&fx, &sim, 0.0, Default::default());
            if let Some(i) = gui.backdrop {
                r.set_title_backdrop(i)?;
            }
            let view = app::sample_view(
                &sim,
                app::View::of_player(&sim),
                70.0,
                0.0,
                |id| r.item_icon_layer(id),
                gui.shows_hand(),
            );
            let frame = sample.world_frame(view, &sim, rd, gui.shows_hand());
            r.render_frame(&frame, &list)?;
            let path = dir.join(format!("{}.png", s.name));
            r.capture_screenshot_png(&path)?;
            let (_, _, px) = r.capture_offscreen_rgba()?;
            let distinct: std::collections::HashSet<[u8; 4]> =
                px.as_chunks::<4>().0.iter().copied().collect();
            out.push((s.name, path, distinct.len()));
        }
        Ok(out)
    }

    const ORIGIN: BlockPos = BlockPos { x: 0, y: 0, z: 0 };

    /// Machine tile entities live in the (loaded) spawn chunk, under the floor.
    fn machine_pos(i: i32) -> BlockPos {
        BlockPos {
            x: 2 + i,
            y: 1,
            z: 2,
        }
    }

    fn sample_worlds() -> Vec<crate::config::WorldSummary> {
        (0..3)
            .map(|i| crate::config::WorldSummary {
                dir_name: format!("World{}", i + 1),
                path: PathBuf::from(format!("/saves/World{}", i + 1)),
                name: ["My Survival World", "Creative Build", "Seasons Test"][i].into(),
                seed: [12345, -42, 8008135][i],
                last_played: 0,
                world_type: "minecraft:overworld.default".into(),
            })
            .collect()
    }
}
