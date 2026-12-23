//! One windowed frame: catch the simulation up, stream chunks, build the frame for
//! the renderer, draw the GUI, then apply what it asked for. Music scheduling and
//! screenshots run from here too.

use super::{FOCUS_PAUSE_DELAY, LiveApp, StartMode, TICK, screenshot_dir};
use crate::{
    app,
    gui::{DebugInfo, GuiContext, Screen, menu::MenuKind},
    present::{
        effects::{self, FrameOptions},
        tile_entities,
    },
    streaming,
};
use anyhow::Result;
use bta_audio::{MusicAction, MusicContext};
use bta_render::BtaRenderer;
use bta_world::{InputCommand, PlacementMode, seasons::SeasonState};
use std::{
    fs::File,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::Instant,
};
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
        self.poll_closing_sessions();
        if let Some(start) = self.start.take() {
            match start {
                StartMode::Title(_) => self.refresh_worlds(),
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
                    tracing::warn!("world open failed: {e:#}");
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
        if self.focused {
            self.last_focused_frame = now;
        } else if now.duration_since(self.last_focused_frame) > FOCUS_PAUSE_DELAY
            && self.gui.in_game()
            && self.session.is_some()
            && self
                .launcher
                .config
                .option_switch("pause_on_lost_focus", true)
        {
            self.gui.push(Screen::Pause);
        }
        // The final checkpoint covers pending pause work. Hand off the session
        // before doing more work for a world that will never be displayed again.
        if self.input.pressed
            && self.screenshot.is_none()
            && let Some(renderer) = &self.renderer
            && self.gui.take_pause_quit(
                &mut self.input,
                renderer.gpu.dimensions(),
                self.launcher.config.gui_scale,
            )
        {
            self.quit_to_title();
        }
        self.update_pause_save(now);
        self.update_music(dt);
        if super::presence::AVAILABLE {
            self.presence.update(
                self.launcher
                    .config
                    .option_switch("discord_presence", false),
                now,
                self.session.as_ref().map(|s| &s.sim),
                matches!(self.gui.top(), Some(Screen::Pause)),
            );
        }
        self.poll_controllers(now, dt as f32);
        let in_game = self.gui.in_game() && self.session.is_some();
        if !in_game {
            self.cursor_released = false;
        }
        self.set_grab(self.focused && in_game && !self.cursor_released);
        self.apply_smooth_look();
        self.apply_keyboard_look(dt as f32);

        if let Some(s) = &mut self.session {
            let cfg = &self.launcher.config;
            let (cap, quality) = crate::gui::options::particle_settings(cfg);
            s.fx.particles.set_options(cap, quality);
            s.fx.slime_particles = cfg.option_switch("slime_particles", true);
            s.fx.particle_distance = f64::from(
                16. * (1. + (cfg.option_value("particle_render_distance", 7. / 23.) * 23.).round()),
            );
        }
        let mut alpha = 1.0;
        let tick_start = Instant::now();
        let ticks = if self.session.is_some() && !self.gui.sim_paused() {
            self.run_ticks(dt)?
        } else {
            0
        };
        let stream_start = Instant::now();
        let mut stream = streaming::StreamStats::default();
        let mut inserted = 0;
        if let Some(s) = &mut self.session {
            let before = s.streamer.total_inserted;
            stream = s.streamer.update(
                &mut s.sim,
                self.render_distance,
                streaming::LIVE_INSERT_BUDGET,
            )?;
            inserted = s.streamer.total_inserted - before;
            s.in_flight = stream.in_flight + stream.ready;
            alpha = (s.acc / TICK).clamp(0.0, 1.0);
        }

        let stream_ms = app::ms_since(stream_start);
        let mut mesh_ms = 0.;
        let zoom_held = self.gui.in_game() && self.session.is_some() && self.held("zoom");
        let quick_chunks = self.focused && self.held("load_chunks_quickly");
        self.zoom.set_active(zoom_held);
        let zoom = self.zoom;
        if !self.gui.photo_active() {
            self.restore_photo_clock();
        }
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        if !stream.unloaded_sections.is_empty() {
            renderer.evict_sections(&stream.unloaded_sections);
        }
        let (w, h) = renderer.gpu.dimensions();
        let mut input = app::SampledView::default();
        let mut extra = None;
        let immersive = self.launcher.config.immersive_mode;
        let photo = self.gui.photo_active();
        let photo_screenshot = photo && std::mem::take(&mut self.gui.photo.screenshot_pending);
        let photo_season = self.session.as_ref().and_then(|s| {
            photo.then(|| {
                let original = self.gui.photo.original_season.unwrap_or(s.sim.seasons);
                self.gui.photo.render_season(original)
            })
        });
        let photo_camera = photo.then(|| self.gui.photo.camera(alpha as f32));
        let world_overlays = !photo
            && !matches!(
                self.gui.top(),
                Some(Screen::Title | Screen::Loading(_) | Screen::Worlds | Screen::Create)
            );
        // `KEY_ZOOM`: `getZoomedFOV` for the world; the held item is not drawn.
        let hand_allowed = self.gui.shows_hand() && immersive < 2 && !photo;
        let mut show_hand = hand_allowed && zoom.shows_hand();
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
            let head = interp + (s.sim.player.eye() - p);
            self.audio.set_listener(head.as_vec3().to_array(), s.yaw);
            // `Sim` already seats the player at Java's riding height.
            let eye = head;
            let cfg = &self.launcher.config;
            s.sim.placement_mode = match cfg.placement_mode {
                1 => PlacementMode::Facing,
                2 => PlacementMode::Side,
                _ => PlacementMode::Default,
            };
            s.sim.easy_bridge = cfg.easy_bridge;
            s.sim.item_clumping = cfg.item_clumping;
            if (s.sim.player.flight_smoothness - cfg.flight_smoothness).abs() > 1e-4 {
                s.commands
                    .push(InputCommand::SetFlightSmoothness(cfg.flight_smoothness));
            }
            self.gui.sync_sleep(s.sim.player.sleeping);
            self.gui.hud.set_partial_tick(alpha as f32);
            renderer.set_season(photo_season.unwrap_or(s.sim.seasons));
            let view = app::View {
                eye,
                yaw: s.yaw,
                pitch: s.pitch,
            };
            let view = if let Some(camera) = photo_camera {
                let mut p = app::photo_view(&s.sim, camera);
                p.eye = eye + (p.eye - s.sim.player.eye());
                p
            } else {
                s.boom.view(&s.sim.world, view, s.fx.camera, alpha as f32)
            };
            // `SoundEngine.playSoundWithIdAtPos` admits new sounds against the active
            // camera, not the head (AUDIO-34).
            self.audio
                .set_camera_position(view.eye.as_vec3().to_array());
            let mesh_start = Instant::now();
            if quick_chunks {
                renderer.sync_world_quickly(&mut s.sim.world, view.eye)?;
            } else {
                renderer.sync_world(&mut s.sim.world, view.eye)?;
            }
            mesh_ms = app::ms_since(mesh_start);
            show_hand &= !s.fx.camera.is_third_person();
            // `getFOVModifier`: speed/underwater FOV first, then `KEY_ZOOM`.
            let underwater = app::eye_underwater(&s.sim, view.eye);
            let base = s.fx.modified_fov(cfg.fov, underwater, alpha as f32);
            let base = bta_render::FrameEffects::death_fov(
                base,
                s.sim
                    .player
                    .death_ticks()
                    .map(|ticks| f32::from(ticks) + alpha as f32),
            );
            input = app::sample_view_from(
                &s.sim,
                view,
                app::View {
                    eye: head,
                    yaw: s.yaw,
                    pitch: s.pitch,
                },
                zoom.fov(base, 1.0),
                alpha as f32,
                |id| renderer.item_icon_layer(id),
                show_hand,
            );
            if !photo && cfg.option_switch("lock_camera", false) {
                input.camera.forward = glam::Vec3::NEG_Z;
                input.camera.right = None;
            }
            let vignette = immersive < 2 && self.launcher.config.vignette;
            if world_overlays && vignette {
                s.fx.step_vignette(effects::player_brightness(&s.sim, alpha as f32));
            }
            let mut sample = app::SampledEffects::sample(
                &s.fx,
                &s.sim,
                alpha as f32,
                FrameOptions {
                    world_overlays,
                    vignette,
                    tick_animations: true,
                },
            );
            let e = &mut sample.effects;
            e.tile_entities = tile_entities::render(
                &s.sim,
                alpha as f32,
                open_chest,
                app::tile_entity_visibility(&self.launcher.config, view.eye),
            );
            let cfg = &self.launcher.config;
            e.items_3d = cfg.option_switch("3Ditems", false);
            e.entity_shadows = cfg.option_switch("entity_shadows", true);
            e.player_skin = crate::gui::player_skin(cfg);
            e.fullbright = self.fullbright;
            e.view_support_mode = cfg.option_switch("view_support_mode", false);
            e.outline_during_zoom = hand_allowed
                && !s.fx.camera.is_third_person()
                && !s.sim.player.dead
                && !zoom.shows_hand();
            e.easy_bridge_outline = cfg
                .easy_bridge_outline
                .then(|| s.sim.easy_bridge_target().map(|(p, _)| p))
                .flatten();
            if photo_camera.is_some() {
                apply_photo_effects(e, &self.gui.photo, h as f32, alpha as f32);
                if self.gui.photo.show_player {
                    e.third_person_player = e.preview_player.clone();
                }
            }
            effects::apply_player_look(e, s.yaw, s.pitch);
            extra = Some(sample);
        }
        let debug = {
            let show_f3 = self.gui.hud.show_f3
                || self
                    .launcher
                    .config
                    .option_switch("show_debug_screen", false);
            if show_f3
                && self
                    .cached_mem
                    .0
                    .is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_millis(250))
            {
                self.cached_mem = (Some(now), app::rss_mib(), app::peak_rss_mib());
            }
            let f = self.frames.summary();
            let st = self.last_stats.as_ref();
            let drawn = if show_f3 {
                renderer.drawn_counts()
            } else {
                Default::default()
            };
            DebugInfo {
                fps: f.mean_fps,
                rss_mib: if show_f3 { self.cached_mem.1 } else { 0.0 },
                peak_rss_mib: if show_f3 { self.cached_mem.2 } else { 0.0 },
                particles: self.session.as_ref().map_or(0, |s| s.fx.particles.len()),
                resident_sections: st.map_or(0, |s| s.resident_sections),
                drawn_sections: drawn.sections,
                drawn_quads: drawn.quads,
                mesh_jobs: st.map_or(0, |s| s.active_mesh_jobs),
                chunks_loaded: self
                    .session
                    .as_ref()
                    .map_or(0, |s| s.sim.world.loaded_chunks().count()),
                chunks_in_flight: self.session.as_ref().map_or(0, |s| s.in_flight),
            }
        };
        let hud_select_down = self.held("hud_select");
        let hud_fast_down = self.held("hud_nudge_fast");
        let description_down = self.held("description");
        let actions = {
            let Some(renderer) = &mut self.renderer else {
                return Ok(());
            };
            renderer.set_font(if self.gui.top() == Some(&Screen::Console) {
                bta_assets::FontChoice::Monospace
            } else {
                self.launcher.config.font_choice()
            });
            let icon_world = self.session.as_ref().map(|s| &s.sim.world);
            let icon = |id, meta| renderer.item_stack_icon_in_world(id, meta, icon_world);
            let measure = |t: &str| renderer.measure_text(t, 1.0);
            let shift =
                self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight);
            let ctrl = self.keys.contains(&KeyCode::ControlLeft)
                || self.keys.contains(&KeyCode::ControlRight);
            self.input.shift = shift;
            self.input.ctrl = ctrl;
            self.input.alt =
                self.keys.contains(&KeyCode::AltLeft) || self.keys.contains(&KeyCode::AltRight);
            self.input.space = self.keys.contains(&KeyCode::Space);
            self.input.description = description_down;
            self.input.hud_select_down = hud_select_down;
            self.input.hud_fast_down = hud_fast_down;
            self.gui.doom.hurt = self.session.as_ref().is_some_and(|s| s.fx.hurt_active());
            let subtitles = self.audio.subtitles();
            let mut ctx = GuiContext {
                config: &mut self.launcher.config,
                sim: self.session.as_ref().map(|s| &s.sim),
                third_person: self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.fx.camera.is_third_person()),
                assets: &self.assets,
                subtitles: &subtitles,
                controllers: &self.controllers.snapshots,
                icon: &icon,
                measure: &measure,
                info: &self.info,
                debug: Some(&debug),
                preparing: self.preparing.is_some(),
            };
            if photo {
                self.gui.photo.advance_camera(now);
            }
            self.gui
                .draw(&mut self.ui, w as f32, h as f32, &self.input, &mut ctx)
        };
        let photo = self.gui.photo_active();
        if photo {
            self.apply_photo_clock();
        } else {
            self.restore_photo_clock();
        }
        let photo_season = self.session.as_ref().and_then(|s| {
            photo.then(|| {
                let original = self.gui.photo.original_season.unwrap_or(s.sim.seasons);
                self.gui.photo.render_season(original)
            })
        });
        if self.gui.top().is_some()
            && let Some(window) = &self.window
        {
            window.set_cursor(self.gui.cursor_icon);
        }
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
        let need_screenshot_sample =
            self.screenshot == Some(super::panorama::Capture::Normal) || photo_screenshot;
        let sampled_now = extra.is_some();
        let mut sample = match extra {
            Some(sample) => sample,
            None => self.last_extra.clone().unwrap_or_default(),
        };
        if photo {
            apply_photo_effects(&mut sample.effects, &self.gui.photo, h as f32, alpha as f32);
        }
        if sampled_now {
            if need_screenshot_sample {
                self.last_extra = Some(sample.clone());
            } else {
                self.last_extra = None;
            }
        }
        let mut frame = match &self.session {
            Some(s) => {
                let mut frame = sample.world_frame(input, &s.sim, self.render_distance, show_hand);
                if let Some(season) = photo_season {
                    apply_photo_season(&mut frame, &s.sim, season, self.render_distance);
                }
                frame
            }
            None => sample.menu_frame(),
        };
        apply_frame_settings(
            &mut frame,
            &self.launcher.config,
            self.session.as_ref().map(|s| &s.sim),
        );
        let draw_start = Instant::now();
        match renderer.render_frame(&frame, &self.ui) {
            Ok(stats) => {
                if let Some(start) = self.quit_started.take() {
                    tracing::info!(
                        elapsed_ms = app::ms_since(start),
                        "first frame presented after quit"
                    );
                }
                let timing = super::diagnostics::Timings {
                    start: now,
                    ticks,
                    tick_ms: (stream_start - tick_start).as_secs_f64() * 1000.,
                    stream_ms,
                    mesh_ms,
                    draw_start,
                    pending: stream.in_flight,
                    ready: stream.ready,
                    inserted,
                    evicted_sections: stream.unloaded_sections.len(),
                    quick_chunks,
                };
                self.log_submission(Instant::now(), timing, &stats, debug.chunks_loaded);
                self.frame_errors = 0;
                // Frame-to-frame interval: what the player actually sees.
                self.frames.push(dt * 1000.0);
                self.last_stats = Some(stats);
            }
            Err(e) => {
                self.frame_errors += 1;
                tracing::warn!(
                    consecutive = self.frame_errors,
                    width = w,
                    height = h,
                    "frame skipped: {e:#}"
                );
                if self.frame_errors > 300 {
                    return Err(e.context("the window surface keeps failing"));
                }
            }
        }
        self.input.end_frame();
        for _ in 0..self.gui.achievements.take_unlock_sounds() {
            self.audio.play_sound(
                "random.achievement",
                bta_audio::SoundCategory::Gui,
                1.0,
                1.0,
            );
        }
        if self.gui.take_button_click() {
            self.audio
                .play_sound("random.click", bta_audio::SoundCategory::Gui, 1.0, 1.0);
        }
        if let Some(pitch) = self.gui.take_page_sound() {
            self.audio
                .play_sound("random.page", bta_audio::SoundCategory::Gui, 0.8, pitch);
        }
        let capture = self.screenshot.take();
        if capture == Some(super::panorama::Capture::Panorama) {
            match self.take_panorama() {
                Ok(()) => self.gui.chat_line("Saved panorama screenshot!"),
                Err(e) => {
                    tracing::error!("Exception occurred while taking panoramic screenshot: {e:#}")
                }
            }
        }
        let screenshot = capture == Some(super::panorama::Capture::Normal);
        if screenshot || photo_screenshot {
            match self.take_screenshot(input, show_hand, photo_season, photo_screenshot, screenshot)
            {
                Ok((p, copied)) if self.session.is_some() => {
                    let name = p
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    let suffix = if copied {
                        " and copied to clipboard."
                    } else {
                        ""
                    };
                    self.gui
                        .chat_line(format!("Saved screenshot as {name}{suffix}"));
                }
                Ok((p, _)) => self
                    .gui
                    .set_status(format!("Saved screenshot {}", p.display())),
                Err(e) => {
                    tracing::warn!("screenshot failed: {e:#}");
                    self.gui.set_status(format!("screenshot failed: {e:#}"));
                }
            }
        }
        self.apply(actions, el)
    }

    /// Fixed 20 Hz simulation: run the ticks `dt` owes, at most
    /// [`MAX_TICKS_PER_FRAME`] (the remainder is dropped).
    fn run_ticks(&mut self, dt: f64) -> Result<u32> {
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
        Ok(n)
    }

    /// Apply the master slider and Java's focus mute state.
    pub(super) fn apply_master_volume(&self) {
        let c = &self.launcher.config;
        let muted = !self.focused && crate::gui::mute_on_lost_focus(c);
        self.audio.set_master_volume(c.master_volume);
        self.audio.set_muted(muted);
    }

    fn update_pause_save(&mut self, now: Instant) {
        let (Some(session), Some(Screen::Pause)) = (&mut self.session, self.gui.top()) else {
            self.pause_save = None;
            self.gui.pause_saving_since = None;
            return;
        };
        let (start, next_tick) = self.pause_save.get_or_insert((now, 0));
        if *next_tick == u32::MAX {
            return;
        }
        let first = *next_tick == 0;
        if first {
            tracing::debug!(tick = session.sim.ticks, "pause save started");
        }
        let result = session.sim.pause_screen_save(*next_tick);
        match result {
            Ok(done) => {
                if done {
                    if first || self.gui.pause_saving_since.is_some() {
                        tracing::debug!(elapsed_ms = app::ms_since(*start), "pause save finished");
                    }
                    *next_tick = u32::MAX;
                    self.gui.pause_saving_since = None;
                } else {
                    *next_tick = next_tick.saturating_add(1).min(u32::MAX - 1);
                    self.gui.pause_saving_since = Some(*start);
                }
            }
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
        let credits = self.gui.top() == Some(&Screen::Credits);
        if self.credits_music && !credits {
            self.audio.stop_music();
            self.credits_music = false;
        }
        self.music_acc += dt;
        while self.music_acc >= TICK {
            self.music_acc -= TICK;
            if credits {
                // ScreenCredits.tick owns the streaming channel until removed.
                if !self.credits_music || !self.audio.is_music_playing() {
                    const SONGS: [&str; 10] = [
                        "record.cat",
                        "record.blocks",
                        "record.chirp",
                        "record.far",
                        "record.mall",
                        "record.mellohi",
                        "record.stal",
                        "record.strad",
                        "record.ward",
                        "record.dog",
                    ];
                    let mut rng = bta_core::rng::JavaRandom::new(crate::cli::random_seed());
                    self.audio
                        .play_music(SONGS[(rng.next_double() * SONGS.len() as f64) as usize]);
                    self.credits_music = true;
                }
                continue;
            }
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

    fn take_screenshot(
        &mut self,
        view: app::SampledView,
        show_hand: bool,
        photo_season: Option<SeasonState>,
        hide_controls: bool,
        copy_to_clipboard: bool,
    ) -> Result<(PathBuf, bool)> {
        let stamp = chrono::Local::now().format("%Y-%m-%d_%H.%M.%S").to_string();
        let mut config = self.renderer_config();
        let Some(renderer) = &self.renderer else {
            anyhow::bail!("no frame to capture");
        };
        let (w, h) = renderer.gpu.dimensions();
        config.width = w;
        config.height = h;
        let mut off = BtaRenderer::new_headless(self.assets.clone(), config)?;
        if let Some(backdrop) = self.backdrop {
            off.set_title_backdrop(backdrop)?;
        }
        let extra = self.last_extra.clone().unwrap_or_default();
        let frame = match &mut self.session {
            Some(session) => {
                off.set_season(photo_season.unwrap_or(session.sim.seasons));
                off.flush_all_meshes(&mut session.sim.world, view.camera.camera_pos)?;
                let mut frame =
                    extra.world_frame(view, &session.sim, self.render_distance, show_hand);
                if let Some(season) = photo_season {
                    apply_photo_season(&mut frame, &session.sim, season, self.render_distance);
                }
                apply_frame_settings(&mut frame, &self.launcher.config, Some(&session.sim));
                frame
            }
            None => {
                let mut frame = extra.menu_frame();
                apply_frame_settings(&mut frame, &self.launcher.config, None);
                frame
            }
        };
        let empty_ui = bta_render::UiDrawList::new();
        off.render_frame(&frame, if hide_controls { &empty_ui } else { &self.ui })?;
        let (w, h, rgba) = off.capture_offscreen_rgba()?;
        let mut png = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut png),
            &rgba,
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )?;
        let dir = screenshot_dir();
        std::fs::create_dir_all(&dir)?;
        let (path, mut file) = reserve_screenshot(&dir, &stamp)?;
        if let Err(error) = file.write_all(&png) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(error.into());
        }
        let mut copied = false;
        if copy_to_clipboard {
            let image = arboard::ImageData {
                width: w as usize,
                height: h as usize,
                bytes: rgba.into(),
            };
            match self
                .gui
                .chat
                .clipboard()
                .and_then(|clipboard| clipboard.set_image(image))
            {
                Ok(()) => copied = true,
                Err(error) => tracing::warn!("copying screenshot to clipboard: {error}"),
            }
        }
        Ok((path, copied))
    }
}

fn reserve_screenshot(dir: &Path, stamp: &str) -> std::io::Result<(PathBuf, File)> {
    for id in 1u64.. {
        let suffix = if id == 1 {
            String::new()
        } else {
            format!("_{id}")
        };
        let path = dir.join(format!("{stamp}{suffix}.png"));
        match File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!("screenshot suffixes exhausted")
}

fn apply_photo_effects(
    effects: &mut bta_render::FrameEffects,
    photo: &crate::gui::photo::PhotoState,
    viewport_h: f32,
    partial_tick: f32,
) {
    effects.photo_ortho = Some(photo.camera(partial_tick).ortho(viewport_h));
    effects.photo_shader = photo.shader;
    effects.photo_intensity = photo.intensity;
}

fn apply_photo_season(
    frame: &mut bta_render::Frame<'_>,
    sim: &bta_world::Sim,
    season: SeasonState,
    distance: u32,
) {
    frame.world.season = season;
    frame.world.atmosphere = Some(sim.atmosphere_at(season, distance));
    // Photo Mode lightmaps use unsmoothed `World.skyDarken` (`LightmapHelper.generateGrayLightmap`).
    let sky_darkness = sim.sky_darkness_at(season, 1.);
    frame.world.lightmap_sky_darkness = Some(sky_darkness);
    frame.world.smoothed_sky_darkness = Some(f32::from(sky_darkness));
    frame.world.ambient_light = Some([
        season.ambient_brightness(frame.world.partial_tick),
        season.ambient_brightness(1.),
    ]);
    frame.effects.sky_darkness = Some(sim.sky_darkness_at(season, frame.world.partial_tick));
}

impl LiveApp {
    /// `ScreenPhotoMode` writes the preview clock with `setWorldTimeUpdateTicks` +
    /// `updateSeasonAndLight` so sky, fog and lighting change on the same frame.
    fn apply_photo_clock(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let preview = write_photo_clock(&mut session.sim, &mut self.gui.photo);
        if let Some(renderer) = &mut self.renderer {
            renderer.set_season(preview);
        }
    }

    /// `ScreenPhotoMode.removed`: restore `originalTOD` and refresh season lighting.
    /// Close and quit save the session without another redraw, so they restore first.
    pub(super) fn restore_photo_clock(&mut self) {
        let Some(session) = &mut self.session else {
            self.gui.photo.original_season = None;
            return;
        };
        let Some(original) = restore_photo_clock_sim(&mut session.sim, &mut self.gui.photo) else {
            return;
        };
        if let Some(renderer) = &mut self.renderer {
            renderer.set_season(original);
        }
    }
}

/// Writes the Photo Mode preview clock into the live simulation.
fn write_photo_clock(
    sim: &mut bta_world::Sim,
    photo: &mut crate::gui::photo::PhotoState,
) -> SeasonState {
    let original = photo.remember_season(sim.seasons);
    let preview = photo.render_season(original);
    if sim.seasons != preview {
        sim.seasons = preview;
        sim.settle_sky_darkness();
        sim.settle_fog_brightness();
    }
    preview
}

/// Restores `originalTOD` after Photo Mode preview. Returns the restored season.
fn restore_photo_clock_sim(
    sim: &mut bta_world::Sim,
    photo: &mut crate::gui::photo::PhotoState,
) -> Option<SeasonState> {
    let original = photo.original_season.take()?;
    if sim.seasons != original {
        sim.seasons = original;
        sim.settle_sky_darkness();
        sim.settle_fog_brightness();
    }
    Some(original)
}

/// Per-frame option state: `MIPMAP_LEVELS`/`MIPMAP_TYPE`, and `MOB_VARIANTS`
/// (off, every mob draws its base skin).
pub(super) fn apply_frame_settings(
    frame: &mut bta_render::Frame<'_>,
    config: &crate::config::GameConfig,
    sim: Option<&bta_world::Sim>,
) {
    crate::app::apply_visibility_settings(frame, config, sim);
    if let Some(sim) = sim {
        crate::app::apply_post_settings(frame, config, sim);
    }
    let effects = &mut frame.effects;
    app::apply_display_settings(effects, config.brightness, config.gamma, config.colorblind);
    if let Some(sim) = sim {
        if config.option_switch("show_chunk_borders", false) {
            crate::present::debug::chunk_borders(&mut effects.debug_lines, sim);
        }
        if config.option_switch("show_collision_boxes", false) {
            frame.world.selected_entity_bounds = None;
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

/// `MusicCategoryManager.resolve` at the player's `TilePos(x, y, z)`. `Entity.y` is
/// the feet for a player (`heightOffset` stays 0), so the eye does not enter
/// (AUDIO-35). The pinned process tested its category map in the order Overworld,
/// Nether, Underground (AUDIO-36): an open-sky Nether column is Overworld, and the
/// Nether wins over Underground below the ocean line.
fn music_context(sim: &bta_world::Sim) -> (MusicContext, bool) {
    let p = sim.player.position;
    let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let sky = sim.world.height(x, z).is_none_or(|h| y >= h);
    let nether = effects::dimension_of(sim) == bta_render::Dimension::Nether;
    let ocean = sim.world.generator.world_type.ocean_y() as i32;
    (classify_music(nether, sky, y, ocean), sky)
}

fn classify_music(nether: bool, sky: bool, y: i32, ocean_y: i32) -> MusicContext {
    if sky {
        MusicContext::Overworld
    } else if nether {
        MusicContext::Nether
    } else if y <= ocean_y {
        MusicContext::Underground
    } else {
        MusicContext::Unmatched
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AUDIO-35 and AUDIO-36 against the pinned `MusicCategoryManager` rows.
    #[test]
    fn music_category_follows_the_pinned_resolution_order() {
        assert!(matches!(
            classify_music(false, false, 64, 64),
            MusicContext::Underground
        ));
        assert!(matches!(
            classify_music(false, false, 65, 64),
            MusicContext::Unmatched
        ));
        assert!(matches!(
            classify_music(true, true, 40, 32),
            MusicContext::Overworld
        ));
        assert!(matches!(
            classify_music(true, false, 20, 32),
            MusicContext::Nether
        ));
    }

    #[test]
    fn screenshot_names_reserve_consecutive_suffixes_without_overwriting() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("bta-photo-test-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let result = (|| -> Result<()> {
            let stamp = "2026-12-08_14.25.51";
            let (first, mut file) = reserve_screenshot(&dir, stamp)?;
            file.write_all(b"existing photo")?;
            let (second, _) = reserve_screenshot(&dir, stamp)?;
            let (third, _) = reserve_screenshot(&dir, stamp)?;
            assert_eq!(first, dir.join("2026-12-08_14.25.51.png"));
            assert_eq!(second, dir.join("2026-12-08_14.25.51_2.png"));
            assert_eq!(third, dir.join("2026-12-08_14.25.51_3.png"));
            std::fs::remove_file(&second)?;
            assert_eq!(reserve_screenshot(&dir, stamp)?.0, second);
            assert_eq!(std::fs::read(first)?, b"existing photo");
            Ok(())
        })();
        std::fs::remove_dir_all(dir)?;
        result
    }

    #[test]
    fn photo_effects_follow_live_shader_and_intensity() {
        let mut photo = crate::gui::photo::PhotoState::default();
        photo.cycle_shader(false);
        photo.cycle_shader(false);
        photo.intensity = 0.4;
        let mut effects = bta_render::FrameEffects::default();
        apply_photo_effects(&mut effects, &photo, 720.0, 1.0);
        assert_eq!(photo.shader_name(), "SILHOUETTE");
        assert_eq!(effects.photo_shader, photo.shader);
        assert!((effects.photo_intensity - photo.intensity).abs() < f32::EPSILON);
        assert!(effects.photo_ortho.is_some());
        photo.cycle_shader(true);
        apply_photo_effects(&mut effects, &photo, 720.0, 1.0);
        assert_eq!(effects.photo_shader, 0, "NONE disables the photo pass");
    }

    #[test]
    fn photo_preview_clock_restores_before_save_and_next_session() -> Result<()> {
        use bta_world::{Sim, World, WorldType};

        let dir = std::env::temp_dir().join(format!(
            "bta-photo-clock-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let result = (|| -> Result<()> {
            let world = World::create_new(&dir, "PhotoClock", 1, WorldType::Flat)?;
            let mut sim = Sim::new(world)?;
            sim.seasons = SeasonState::new(9_000);
            let original = sim.seasons;
            let mut photo = crate::gui::photo::PhotoState::default();
            photo.time = 0.5;
            photo.start_clock_preview();
            let preview = write_photo_clock(&mut sim, &mut photo);
            assert_eq!(preview.time, 12_000);
            assert_eq!(sim.seasons.time, 12_000);
            assert_eq!(photo.original_season, Some(original));

            // Immediate close/quit restores before the session is saved.
            let restored = restore_photo_clock_sim(&mut sim, &mut photo).expect("preview captured");
            assert_eq!(restored, original);
            assert_eq!(sim.seasons, original);
            assert_eq!(photo.original_season, None);
            sim.save_dirty_chunks()?;
            drop(sim);

            let reopened = Sim::new(World::open_save_dir(&dir)?)?;
            assert_eq!(
                reopened.seasons.time, original.time,
                "preview time must not leak into the save"
            );

            // A later session starts from the restored clock, not leftover preview state.
            let mut next = reopened;
            let mut next_photo = crate::gui::photo::PhotoState::default();
            next_photo.time = 0.25;
            next_photo.start_clock_preview();
            write_photo_clock(&mut next, &mut next_photo);
            assert_eq!(next.seasons.time, 6_000);
            restore_photo_clock_sim(&mut next, &mut next_photo);
            assert_eq!(next.seasons.time, original.time);
            Ok(())
        })();
        std::fs::remove_dir_all(dir)?;
        result
    }
}
