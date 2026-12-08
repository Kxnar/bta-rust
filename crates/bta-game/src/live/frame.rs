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
        let dt = (now - self.last_frame).as_secs_f64().min(MAX_FRAME_DT);
        self.last_frame = now;
        self.poll_prepare();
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
        self.update_music(dt);
        let want_grab = self.focused && self.gui.in_game() && self.session.is_some();
        self.set_grab(want_grab);
        if !want_grab {
            self.lmb = false;
            self.rmb = false;
        }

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

        let zoom_held = self.gui.in_game() && self.session.is_some() && self.held("zoom");
        self.zoom.set_active(zoom_held);
        let zoom = self.zoom;
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        if !evicted_sections.is_empty() {
            renderer.evict_sections(&evicted_sections);
        }
        let (w, h) = renderer.gpu.dimensions();
        let fov = self.launcher.config.fov;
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
        let fov = zoom.fov(fov, 1.0);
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
            input = app::sample_view(
                &s.sim,
                view,
                fov,
                alpha as f32,
                |id| renderer.item_icon_layer(id),
                show_hand,
            );
            if hud_visible {
                s.fx.step_vignette(effects::player_brightness(&s.sim, alpha as f32));
            }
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
                rss_mib: if self.gui.hud.show_f3 {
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
        let Some(renderer) = &self.renderer else {
            return Ok(());
        };
        let icon = |id, meta| renderer.item_stack_icon_layer(id, meta);
        let measure = |t: &str| renderer.measure_text(t, 1.0);
        let mut config = self.launcher.config.clone();
        let shift =
            self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight);
        let ctrl =
            self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight);
        self.input.shift = shift;
        self.input.ctrl = ctrl;
        let mut ctx = GuiContext {
            config: &mut config,
            sim: self.session.as_ref().map(|s| &s.sim),
            assets: &self.assets,
            icon: &icon,
            measure: &measure,
            info: &self.info,
            debug: Some(&debug),
            preparing: self.preparing.is_some(),
        };
        let actions = self
            .gui
            .draw(&mut self.ui, w as f32, h as f32, &self.input, &mut ctx);
        self.launcher.config = config;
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
        let frame = match &self.session {
            Some(s) => sample.world_frame(input, &s.sim, self.render_distance, show_hand),
            None => sample.menu_frame(),
        };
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
            self.audio.play_event("random.click", 1.0, 1.0);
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

    /// 20 Hz music scheduling for the menus and the current dimension/depth.
    fn update_music(&mut self, dt: f64) {
        if let Some((title, artist)) = self.audio.take_now_playing() {
            self.gui.show_music_toast(title, artist);
        }
        self.music_acc += dt;
        while self.music_acc >= TICK {
            self.music_acc -= TICK;
            let ctx = match &self.session {
                None => MusicContext::Menu,
                Some(s) => {
                    let eye = s.sim.player.eye();
                    let surface = s
                        .sim
                        .world
                        .height(eye.x.floor() as i32, eye.z.floor() as i32)
                        .unwrap_or(i32::MIN);
                    if effects::dimension_of(&s.sim) == bta_render::Dimension::Nether {
                        MusicContext::Nether
                    } else if f64::from(surface) > eye.y + 8.0 && eye.y < 60.0 {
                        MusicContext::Underground
                    } else {
                        MusicContext::Overworld
                    }
                }
            };
            match self.music.tick(ctx, self.audio.is_music_playing()) {
                Some(MusicAction::Play(track)) => self.audio.play_music(track),
                Some(MusicAction::Stop) => self.audio.stop_music(),
                None => {}
            }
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
        let frame = extra.world_frame(
            view,
            &s.sim,
            self.render_distance,
            view.held_layer.is_some() && self.gui.shows_hand(),
        );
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
