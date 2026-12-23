//! Headless Vulkan offscreen runner: `play --headless` and rendered scenario
//! checkpoints. No window is created.

use crate::{
    app::{self, FrameSummary, OpenedWorld, PlayOptions, ms_since, yes_no},
    config::GameConfig,
    gui::{DebugInfo, GuiContext, GuiState, SystemInfo, UiInput},
    present::{
        camera,
        effects::{self, ClientEffects, FrameOptions},
    },
    scenario::{self, Scenario, ScenarioReport, ScreenshotRequest},
    streaming::{self, ChunkStreamer},
};
use anyhow::{Context, Result};
use bta_assets::PreparedAssets;
use bta_render::{BtaRenderer, FrameStats, UiDrawList};
use bta_world::{ChunkPos, Sim};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

/// HUD settings for a headless frame.
#[derive(Clone, Copy)]
pub(crate) struct Hud<'a> {
    info: &'a SystemInfo,
    debug: &'a DebugInfo,
    f3: bool,
    /// Screen drawn over the HUD (`BtaVisualOracle` `screen`).
    screen: Option<app::StartScreen>,
    /// Saved player fields (the pause-screen score).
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
            gui.form.seed_hint = Some(1_694_224_006_195_277_731);
            gui.stack = vec![Screen::Create];
        }
        app::StartScreen::Achievements => gui.stack = vec![Screen::Achievements],
        app::StartScreen::Stats => gui.stack = vec![Screen::Stats],
    }
}

/// Draw the HUD (optionally with F3) for a headless frame.
fn hud_list(
    renderer: &BtaRenderer,
    assets: &PreparedAssets,
    sim: &Sim,
    hud: Hud<'_>,
    third_person: bool,
) -> (UiDrawList, Option<usize>) {
    let (w, h) = renderer.gpu.dimensions();
    let mut list = UiDrawList::new();
    let mut gui = GuiState::default();
    gui.hud.show_f3 = hud.f3;
    gui.score = hud.saved.score;
    if let Some(screen) = hud.screen {
        open_screen(&mut gui, screen);
    }
    let mut config = hud.config.clone();
    let icon_world = Some(&sim.world);
    let icon = |id, meta| renderer.item_stack_icon_in_world(id, meta, icon_world);
    let measure = |t: &str| renderer.measure_text(t, 1.0);
    let covered = hud.screen.is_some_and(app::StartScreen::covers_world);
    let mut ctx = GuiContext {
        config: &mut config,
        sim: (!covered).then_some(sim),
        third_person,
        assets,
        subtitles: &[],
        controllers: &[],
        icon: &icon,
        measure: &measure,
        info: hud.info,
        debug: Some(hud.debug),
        preparing: false,
    };
    // `ScreenInventory` stores the cursor after drawing, so the oracle's only frame
    // aims the player preview at the initial (0, 0), the top-left corner.
    let input = UiInput::default();
    gui.draw(&mut list, w as f32, h as f32, &input, &mut ctx);
    (list, gui.backdrop)
}

fn debug_info(
    stats: Option<&FrameStats>,
    drawn: bta_render::DrawnCounts,
    frames: &[f64],
    sim: &Sim,
    fx: &ClientEffects,
) -> DebugInfo {
    let s = FrameSummary::from_ms(frames);
    DebugInfo {
        fps: s.mean_fps,
        rss_mib: app::rss_mib(),
        peak_rss_mib: app::peak_rss_mib(),
        particles: fx.particles.len(),
        resident_sections: stats.map_or(0, |s| s.resident_sections),
        drawn_sections: drawn.sections,
        drawn_quads: drawn.quads,
        mesh_jobs: stats.map_or(0, |s| s.active_mesh_jobs),
        chunks_loaded: sim.world.loaded_chunks().count(),
        chunks_in_flight: 0,
    }
}

/// Camera and hand settings for [`render_view`].
pub(crate) struct ViewSettings {
    pub(crate) fov: f32,
    pub(crate) render_distance: u32,
    pub(crate) show_hand: bool,
}

/// Render one frame of the player's view (optionally with HUD) with the full
/// simulation-driven details: BTA atmosphere, first-person hand, selection, mobs,
/// plus the client effects (`FrameEffects`: dimension, weather, particles,
/// breaking cracks, vignette and screen overlays).
pub(crate) fn render_view(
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
    let vignette =
        !photo && hud.is_some_and(|state| state.config.immersive_mode < 2 && state.config.vignette);
    if vignette {
        // HudIngame.renderVignette runs once per rendered HUD frame.
        fx.step_vignette(effects::player_brightness(sim, 0.0));
    }
    // Photo Mode returns before the in-game HUD: no HUD overlays and no vignette.
    let mut sample = app::SampledEffects::sample(
        fx,
        sim,
        0.0,
        FrameOptions {
            world_overlays: hud.is_some() && !photo,
            vignette,
            // Headless captures animate from the pinned world time (deterministic).
            tick_animations: false,
        },
    );
    let extra = &mut sample.effects;
    renderer.set_font(hud.map_or(bta_assets::FontChoice::Default, |h| h.config.font_choice()));
    if let Some(h) = hud {
        extra.items_3d = h.config.extra.get("3Ditems").copied().unwrap_or_default() > 0.5;
        extra.player_skin = crate::gui::player_skin(h.config);
        app::apply_display_settings(
            extra,
            h.config.brightness,
            h.config.gamma,
            h.config.colorblind,
        );
    } else {
        app::apply_display_settings(extra, display.0, display.1, 0);
    }
    let mut view = camera::camera_view(&sim.world, app::View::of_player(sim), fx.camera);
    let mut show_hand = show_hand && !fx.camera.is_third_person();
    if photo {
        let p = crate::gui::photo::PhotoState::default().camera(0.0);
        view = app::photo_view(sim, p);
        extra.photo_ortho = Some(p.ortho(renderer.gpu.dimensions().1 as f32));
        extra.photo_shader = 0;
        extra.photo_intensity = 1.0;
        extra.third_person_player = extra.preview_player.clone();
        show_hand = false;
    }
    let defaults = GameConfig::default();
    let config = hud.map_or(&defaults, |h| h.config);
    extra.tile_entities = crate::present::tile_entities::render(
        sim,
        0.0,
        None,
        app::tile_entity_visibility(config, view.eye),
    );
    let input = app::sample_view(
        sim,
        view,
        fov,
        0.0,
        |id| renderer.item_icon_layer(id),
        show_hand,
    );
    let mut frame = sample.world_frame(input, sim, render_distance, show_hand);
    app::apply_visibility_settings(&mut frame, config, Some(sim));
    app::apply_post_settings(&mut frame, config, sim);
    let ui = match hud {
        Some(hud) => {
            let (list, backdrop) =
                hud_list(renderer, assets, sim, hud, fx.camera.is_third_person());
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
            yes_no(self.mdi),
            yes_no(self.mdi_count),
            yes_no(self.gpu_culling),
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
    sim.settle_sky_darkness();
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
    let mut drawn = bta_render::DrawnCounts::default();
    for i in 0..frames {
        let debug = debug_info(last.as_ref(), drawn, &times, &sim, &fx);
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
        drawn = renderer.drawn_counts();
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
        drawn_quads: drawn.quads,
        drawn_sections: drawn.sections,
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
        sim.sync_chunk_entities();
        // The save may have been reopened since the last checkpoint.
        renderer.clear_world()?;
        renderer.set_season(sim.seasons);
        renderer.flush_all_meshes(&mut sim.world, sim.player.eye())?;
        let ready_ms = ms_since(t);
        let mut stats = None;
        let mut drawn = bta_render::DrawnCounts::default();
        let mut fx = ClientEffects::new(sim);
        fx.settle_vignette_steady(sim);
        let config = capture_config(opts);
        for _ in 0..3 {
            let debug = debug_info(stats.as_ref(), drawn, &frame_times, sim, &fx);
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
            drawn = renderer.drawn_counts();
        }
        let stats = stats.unwrap();
        let path = checkpoint_path(dir, req.name, req.path);
        let bytes = write_png(&renderer, &path)?;
        eprintln!(
            "  checkpoint {:?}: {} ({bytes} bytes), world ready {ready_ms:.0} ms, frame {:.2} ms, {} quads",
            req.name,
            path.display(),
            stats.frame_time_ms,
            drawn.quads
        );
        req.frame_ms = Some(stats.frame_time_ms);
        req.output = Some(path.display().to_string());
        Ok(true)
    };
    scenario::run_scenario(s, Some(&assets), &mut hook)
}

#[cfg(test)]
mod gallery;
#[cfg(test)]
mod tests;
