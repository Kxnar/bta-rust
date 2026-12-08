//! One windowed frame: catch the simulation up, stream chunks, build the frame for
//! the renderer, draw the GUI, then apply what it asked for. Music scheduling and
//! screenshots run from here too.

use super::{LiveApp, StartMode, TICK, screenshot_dir};
use crate::{
    app,
    gui::{DebugInfo, GuiContext, Screen, menu::MenuKind},
    present::{
        camera,
        effects::{self, FrameOptions},
        entities, tile_entities,
    },
    streaming,
};
use anyhow::Result;
use bta_audio::{MusicAction, MusicContext};
use bta_render::BtaRenderer;
use bta_world::{InputCommand, PlacementMode};
use std::{path::PathBuf, time::Instant};
use winit::{event_loop::ActiveEventLoop, keyboard::KeyCode};

/// Frame spikes longer than this are not caught up (prevents a tick spiral).
const MAX_FRAME_DT: f64 = 0.25;
const MAX_TICKS_PER_FRAME: u32 = 5;

impl LiveApp {
    pub(super) fn frame(&mut self, el: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        let elapsed = (now - self.last_frame).as_secs_f64();
        let dt = elapsed.min(MAX_FRAME_DT);
        self.last_frame = now;
        self.poll_prepare();
        self.poll_debug_gallery();
        if let Some(start) = self.start.take() {
            match start {
                StartMode::Title => self.refresh_worlds(),
                StartMode::World(opts, world) => {
                    self.refresh_worlds();
                    self.start_session(*opts, *world)?;
                }
            }
        }
        // Worlds open one frame after the loading screen was shown.
        match self.pending_open.take() {
            Some((req, true)) => {
                if let Err(e) = self.open(req) {
                    self.refresh_worlds();
                    self.gui.stack = vec![Screen::Title, Screen::Worlds];
                    self.gui.set_status(format!("{e:#}"));
                }
            }
            Some((req, false)) => self.pending_open = Some((req, true)),
            None => {}
        }
        if self.session.is_none() && self.gui.stack.is_empty() {
            self.gui.push(Screen::Title);
        }
        self.update_pause_save(now);
        self.update_music(dt);
        self.presence.update(
            self.launcher
                .config
                .option_switch("discord_presence", false),
            now,
            self.session.as_ref().map(|s| &s.sim),
            self.gui.sim_paused(),
        );
        self.poll_controllers(now, dt as f32);
        let want_grab = self.focused && self.gui.in_game() && self.session.is_some();
        self.set_grab(want_grab);
        self.apply_smooth_look();
        self.apply_keyboard_look(dt as f32);

        let mut alpha = 1.0;
        let mut evicted_sections = Vec::new();
        if self.session.is_some() && !self.gui.sim_paused() {
            self.run_ticks(dt)?;
        }
        if let Some(s) = &mut self.session {
            let st = s.streamer.update(
                &mut s.sim,
                self.render_distance,
                streaming::LIVE_INSERT_BUDGET,
            )?;
            s.in_flight = st.in_flight + st.ready;
            evicted_sections = st.unloaded_sections;
            alpha = (s.acc / TICK).clamp(0.0, 1.0);
        }

        let zoom_held = self.gui.in_game()
            && self.session.is_some()
            && self.held("zoom")
            && !self.held("debug");
        self.zoom.set_active(zoom_held);
        let zoom = self.zoom;
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        if !evicted_sections.is_empty() {
            renderer.evict_sections(&evicted_sections);
        }
        let (w, h) = renderer.gpu.dimensions();
        let mut input = app::SampledView::default();
        let mut extra = None;
        let immersive = self.launcher.config.immersive_mode;
        let photo = self.gui.photo_active();
        let hud_visible = immersive == 0
            && !photo
            && !matches!(
                self.gui.top(),
                Some(Screen::Title | Screen::Loading(_) | Screen::Worlds | Screen::Create)
            );
        // `KEY_ZOOM`: `getZoomedFOV` for the world; the held item is not drawn.
        let mut show_hand = self.gui.shows_hand() && immersive < 2 && !photo && zoom.shows_hand();
        let open_chest = match (self.gui.top(), self.gui.menu.kind) {
            (Some(Screen::Inventory), MenuKind::Chest(p, _)) => Some(p),
            _ => None,
        };
        if let Some(s) = &mut self.session {
            let p = s.sim.player.position;
            let interp = if p.distance(s.prev_pos) > 8.0 {
                p
            } else {
                s.prev_pos.lerp(p, alpha)
            };
            let eye = interp + (s.sim.player.eye() - p) + entities::mounted_eye_offset(&s.sim);
            let cfg = &self.launcher.config;
            s.sim.placement_mode = match cfg.placement_mode {
                1 => PlacementMode::Auto,
                2 => PlacementMode::Horizontal,
                3 => PlacementMode::Vertical,
                _ => PlacementMode::Default,
            };
            s.sim.easy_bridge = cfg.easy_bridge;
            s.sim.item_clumping = cfg.item_clumping;
            if (s.sim.player.flight_smoothness - cfg.flight_smoothness).abs() > 1e-4 {
                s.commands
                    .push(InputCommand::SetFlightSmoothness(cfg.flight_smoothness));
            }
            self.gui.sync_sleep(s.sim.player.sleeping);
            renderer.set_season(s.sim.seasons);
            let view = app::View {
                eye,
                yaw: s.yaw,
                pitch: s.pitch,
            };
            let view = if photo {
                let mut p = app::photo_view(&s.sim, &self.gui.photo);
                p.eye = eye + (p.eye - s.sim.player.eye());
                p
            } else {
                camera::camera_view(&s.sim.world, view, s.fx.camera)
            };
            renderer.sync_world(&mut s.sim.world, view.eye)?;
            show_hand &= !s.fx.camera.is_third_person();
            // `getFOVModifier`: speed/underwater FOV first, then `KEY_ZOOM`.
            let underwater = app::eye_underwater(&s.sim, view.eye);
            let base = s.fx.modified_fov(cfg.fov, underwater, alpha as f32);
            input = app::sample_view(
                &s.sim,
                view,
                zoom.fov(base, 1.0),
                alpha as f32,
                |id| renderer.item_icon_layer(id),
                show_hand,
            );
            if !photo && cfg.option_switch("lock_camera", false) {
                input.camera.forward = glam::Vec3::NEG_Z;
            }
            if hud_visible {
                s.fx.step_vignette(effects::player_brightness(&s.sim, alpha as f32));
            }
            let (cap, particles) = crate::gui::options::particle_settings(&self.launcher.config);
            s.fx.particles.set_options(cap, particles);
            s.fx.slime_particles = self.launcher.config.option_switch("slime_particles", true);
            let mut sample = app::SampledEffects::sample(
                &s.fx,
                &s.sim,
                alpha as f32,
                FrameOptions {
                    hud_visible,
                    vignette: self.launcher.config.vignette,
                    tick_animations: true,
                },
            );
            let e = &mut sample.effects;
            e.tile_entities = tile_entities::render(&s.sim, alpha as f32, open_chest);
            let cfg = &self.launcher.config;
            e.items_3d = cfg.option_switch("3Ditems", false);
            e.entity_shadows = cfg.option_switch("entity_shadows", true);
            e.player_skin = crate::gui::player_skin(cfg);
            app::apply_display_settings(e, cfg.brightness, cfg.gamma, cfg.colorblind);
            e.easy_bridge_outline = cfg
                .easy_bridge_outline
                .then(|| s.sim.easy_bridge_target().map(|(p, _)| p))
                .flatten();
            if photo {
                e.photo_ortho = Some(self.gui.photo.ortho(h as f32));
                if self.gui.photo.show_player {
                    e.third_person_player = e.preview_player.clone();
                }
            }
            extra = Some(sample);
        }
        let debug = {
            let f = self.frames.summary();
            let st = self.last_stats.as_ref();
            DebugInfo {
                fps: f.mean_fps,
                median_ms: f.median_ms,
                p95_ms: f.p95_ms,
                p99_ms: f.p99_ms,
                rss_mib: if self.gui.hud.show_f3
                    || self
                        .launcher
                        .config
                        .option_switch("show_debug_screen", false)
                {
                    app::rss_mib()
                } else {
                    0.0
                },
                resident_sections: st.map_or(0, |s| s.resident_sections),
                drawn_sections: st.map_or(0, |s| s.drawn_sections),
                drawn_quads: st.map_or(0, |s| s.drawn_quads),
                mesh_jobs: st.map_or(0, |s| s.active_mesh_jobs),
                chunks_loaded: self
                    .session
                    .as_ref()
                    .map_or(0, |s| s.sim.world.loaded_chunks().count()),
                chunks_in_flight: self.session.as_ref().map_or(0, |s| s.in_flight),
                render_distance: self.render_distance,
            }
        };
        let hud_select_down = self.held("hud_select");
        let hud_fast_down = self.held("hud_nudge_fast");
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        renderer.set_font(if self.gui.top() == Some(&Screen::Console) {
            bta_assets::FontChoice::Monospace
        } else {
            self.launcher.config.font_choice()
        });
        let icon = |id, meta| renderer.item_stack_icon_layer(id, meta);
        let measure = |t: &str| renderer.measure_text(t, 1.0);
        let mut config = self.launcher.config.clone();
        let shift =
            self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight);
        let ctrl =
            self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight);
        self.input.shift = shift;
        self.input.ctrl = ctrl;
        let description = self.launcher.config.key_for("description");
        self.input.description =
            !description.is_empty() && self.keys.iter().any(|k| format!("{k:?}") == description);
        self.input.hud_select_down = hud_select_down;
        self.input.hud_fast_down = hud_fast_down;
        let subtitles = self.audio.subtitles();
        let mut ctx = GuiContext {
            config: &mut config,
            sim: self.session.as_ref().map(|s| &s.sim),
            assets: &self.assets,
            subtitles: &subtitles,
            controllers: &self.controllers.snapshots,
            icon: &icon,
            measure: &measure,
            info: &self.info,
            debug: Some(&debug),
            preparing: self.preparing.is_some(),
        };
        let actions = self
            .gui
            .draw(&mut self.ui, w as f32, h as f32, &self.input, &mut ctx);
        if self.gui.top().is_some()
            && let Some(window) = &self.window
        {
            window.set_cursor(self.gui.cursor_icon);
        }
        self.launcher.config = config;
        if self
            .launcher
            .config
            .option_switch("show_frame_times", false)
        {
            let vsync = self.launcher.config.vsync || self.cli.as_ref().is_some_and(|o| o.vsync);
            let target = if vsync {
                self.window
                    .as_ref()
                    .and_then(|w| w.current_monitor())
                    .and_then(|m| m.refresh_rate_millihertz())
                    .map(|hz| hz as f32 / 1000.0)
            } else {
                self.launcher.config.frame_limit().map(|fps| fps as f32)
            };
            self.frame_times.draw(
                &mut self.ui,
                [w, h],
                elapsed as f32 * 1000.0,
                debug.fps,
                target,
            );
        }
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        if let Some(i) = self.gui.backdrop.filter(|i| self.backdrop != Some(*i)) {
            if let Err(e) = renderer.set_title_backdrop(i) {
                tracing::warn!("title backdrop {i}: {e:#}");
            }
            self.backdrop = Some(i);
        }
        let sample = match extra {
            Some(sample) => {
                self.last_extra = Some(sample.clone());
                sample
            }
            None => self.last_extra.clone().unwrap_or_default(),
        };
        let mut frame = match &self.session {
            Some(s) => sample.world_frame(input, &s.sim, self.render_distance, show_hand),
            None => sample.menu_frame(),
        };
        apply_frame_settings(
            &mut frame,
            &self.launcher.config,
            self.session.as_ref().map(|s| &s.sim),
        );
        match renderer.render_frame(&frame, &self.ui) {
            Ok(stats) => {
                self.frame_errors = 0;
                // Frame-to-frame interval: what the player actually sees.
                self.frames.push(dt * 1000.0);
                self.last_stats = Some(stats);
            }
            Err(e) => {
                self.frame_errors += 1;
                tracing::warn!("frame skipped: {e:#}");
                if self.frame_errors > 300 {
                    return Err(e.context("the window surface keeps failing"));
                }
            }
        }
        self.input.end_frame();
        if self.gui.take_button_click() {
            self.audio
                .play_sound("random.click", bta_audio::SoundCategory::Gui, 1.0, 1.0);
        }
        if std::mem::take(&mut self.screenshot) {
            match self.take_screenshot(input) {
                Ok(p) if self.session.is_some() => {
                    let name = p
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    self.gui.chat_line(format!("Saved screenshot as {name}"));
                }
                Ok(p) => self
                    .gui
                    .set_status(format!("Saved screenshot {}", p.display())),
                Err(e) => self.gui.set_status(format!("screenshot failed: {e:#}")),
            }
        }
        self.apply(actions, el)
    }

    /// Fixed 20 Hz simulation: run the ticks `dt` owes, at most
    /// [`MAX_TICKS_PER_FRAME`] (the remainder is dropped).
    fn run_ticks(&mut self, dt: f64) -> Result<()> {
        if let Some(s) = &mut self.session {
            s.acc += dt;
        }
        let mut n = 0;
        while self.session.as_ref().is_some_and(|s| s.acc >= TICK) {
            self.tick()?;
            let Some(s) = &mut self.session else { break };
            s.acc -= TICK;
            n += 1;
            if n >= MAX_TICKS_PER_FRAME {
                s.acc = 0.0;
            }
        }
        Ok(())
    }

    /// Master volume, silenced while unfocused under "Mute on Lost Focus"
    /// (`SoundEngine.setMuted(MUTE_ON_LOST_FOCUS && !focused)`).
    pub(super) fn apply_master_volume(&self) {
        let c = &self.launcher.config;
        let muted = !self.focused && crate::gui::mute_on_lost_focus(c);
        self.audio
            .set_master_volume(if muted { 0.0 } else { c.master_volume });
    }

    fn update_pause_save(&mut self, now: Instant) {
        let (Some(session), Some(Screen::Pause)) = (&mut self.session, self.gui.top()) else {
            self.pause_save = None;
            self.gui.pause_saving_since = None;
            return;
        };
        let (start, next_tick) = self.pause_save.get_or_insert((now, 0));
        let tick = ((now - *start).as_millis() / 50) as u32;
        if tick < *next_tick {
            return;
        }
        let result = session.sim.pause_screen_save(*next_tick);
        *next_tick = tick + 1;
        match result {
            Ok(done) => self.gui.pause_saving_since = (!done).then_some(*start),
            Err(error) => {
                tracing::warn!("pause save failed: {error:#}");
                self.gui.pause_saving_since = None;
                self.gui.set_status(format!("save failed: {error:#}"));
                *next_tick = u32::MAX;
            }
        }
    }

    /// 20 Hz music scheduling (`SoundEngine.tickBackgroundMusic` /
    /// `playTitleScreenMusic`) for the menus and the player's `MusicCategory`.
    fn update_music(&mut self, dt: f64) {
        if let Some((title, artist)) = self.audio.take_now_playing()
            && crate::gui::music_toasts_enabled(&self.launcher.config)
        {
            self.gui.show_music_toast(title, artist);
        }
        let settings = crate::gui::music_settings(&self.launcher.config);
        self.music_acc += dt;
        while self.music_acc >= TICK {
            self.music_acc -= TICK;
            let (ctx, sky) = match &self.session {
                None => (MusicContext::Menu, true),
                Some(s) => music_context(&s.sim),
            };
            let paused = self.session.is_some() && self.gui.sim_paused();
            match self
                .music
                .tick(ctx, sky, self.audio.is_music_playing(), paused, settings)
            {
                Some(MusicAction::Play(track)) => self.audio.play_music(track),
                Some(MusicAction::Stop) => self.audio.stop_music(),
                None => {}
            }
        }
    }

    pub(super) fn force_ambient_music(&mut self) {
        let settings = crate::gui::music_settings(&self.launcher.config);
        let (context, sky) = self
            .session
            .as_ref()
            .map_or((MusicContext::Menu, true), |s| music_context(&s.sim));
        self.audio.stop_music();
        self.music.force_next(settings);
        if let Some(MusicAction::Play(track)) =
            self.music.tick(context, sky, false, false, settings)
        {
            self.audio.play_music(track);
        }
    }

    fn take_screenshot(&mut self, view: app::SampledView) -> Result<PathBuf> {
        let mut config = self.renderer_config();
        let (Some(r), Some(s)) = (&self.renderer, &mut self.session) else {
            anyhow::bail!("no world to capture");
        };
        let (w, h) = r.gpu.dimensions();
        config.width = w;
        config.height = h;
        let mut off = BtaRenderer::new_headless(self.assets.clone(), config)?;
        off.set_season(s.sim.seasons);
        off.flush_all_meshes(&mut s.sim.world, view.camera.camera_pos)?;
        let extra = self.last_extra.clone().unwrap_or_default();
        let mut frame = extra.world_frame(
            view,
            &s.sim,
            self.render_distance,
            view.held_layer.is_some() && self.gui.shows_hand(),
        );
        apply_frame_settings(&mut frame, &self.launcher.config, Some(&s.sim));
        off.render_frame(&frame, &self.ui)?;
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let path = screenshot_dir().join(format!("bta-rust_{millis}.png"));
        std::fs::create_dir_all(screenshot_dir())?;
        off.capture_screenshot_png(&path)?;
        Ok(path)
    }
}

/// Per-frame option state: `MIPMAP_LEVELS`/`MIPMAP_TYPE`, and `MOB_VARIANTS`
/// (off, every mob draws its base skin).
fn apply_frame_settings(
    frame: &mut bta_render::Frame<'_>,
    config: &crate::config::GameConfig,
    sim: Option<&bta_world::Sim>,
) {
    crate::app::apply_visibility_settings(frame, config, sim);
    if let Some(sim) = sim {
        crate::app::apply_post_settings(frame, config, sim);
    }
    let effects = &mut frame.effects;
    if let Some(sim) = sim {
        if config.option_switch("show_chunk_borders", false) {
            crate::present::debug::chunk_borders(&mut effects.debug_lines, sim);
        }
        if config.option_switch("show_collision_boxes", false) {
            crate::present::debug::collision_boxes(
                &mut effects.debug_lines,
                sim,
                frame.world.partial_tick,
            );
        }
    }
    effects.terrain_mipmap_levels = (config.option_value("mipmap_levels", 0.) * 4.).round() as u8;
    effects.terrain_mipmap_smooth = config.option_switch("mipmap_type", true);
    if !config.option_switch("mob_variants", true) {
        for e in &mut frame.world.entities {
            e.skin_variant = 0;
        }
    }
}

/// `MusicCategoryManager.resolve` at the player's `TilePos(x, y, z)` (Java's player
/// `y` is the eye-level position): Nether for nether world types, Overworld when the
/// block can see the sky (`y >= heightmap`), Underground below the world type's
/// ocean Y, otherwise no category.
fn music_context(sim: &bta_world::Sim) -> (MusicContext, bool) {
    let p = sim.player.eye();
    let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let sky = sim.world.height(x, z).is_none_or(|h| y >= h);
    let context = if effects::dimension_of(sim) == bta_render::Dimension::Nether {
        MusicContext::Nether
    } else if sky {
        MusicContext::Overworld
    } else if y <= sim.world.generator.world_type.ocean_y() as i32 {
        MusicContext::Underground
    } else {
        MusicContext::Unmatched
    };
    (context, sky)
}
