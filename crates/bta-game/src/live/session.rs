//! The play session: opening a world, the 20 Hz simulation tick with its sounds,
//! achievements and screen requests, portal travel, saving and closing.

use super::LiveApp;
use crate::{
    app::{self, OpenedWorld, PlayOptions},
    gui::{
        Screen, SignEdit, machines,
        menu::{self, MenuKind},
    },
    launcher,
    present::effects::ClientEffects,
    streaming::ChunkStreamer,
};
use anyhow::{Context, Result};
use bta_audio::{BlockSoundKind, SoundCategory};
use bta_world::{AttackClick, InputCommand, InputFrame, SimEvent, WorldType};
use glam::DVec3;
use std::{
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use winit::event_loop::ActiveEventLoop;

pub(super) struct ClosingSession {
    save_root: PathBuf,
    canonical_root: Option<PathBuf>,
    handle: JoinHandle<Result<()>>,
}

fn same_world_path(a: &Path, a_canon: Option<&Path>, b: &Path, b_canon: Option<&Path>) -> bool {
    if let (Some(ac), Some(bc)) = (a_canon, b_canon) {
        ac == bc
    } else {
        a == b
    }
}

fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub(super) struct Session {
    pub(super) sim: bta_world::Sim,
    _temp: Option<crate::scenario::TempDir>,
    pub(super) streamer: ChunkStreamer,
    pub(super) acc: f64,
    pub(super) boom: crate::present::camera::CameraBoom,
    pub(super) prev_pos: DVec3,
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    pub(super) commands: Vec<InputCommand>,
    pub(super) use_edge: bool,
    pub(super) attack_edge: bool,
    pub(super) cancel_attack_until_release: bool,
    pub(super) click_timer: u32,
    pub(super) hotbar: Option<u8>,
    /// When the fly key went down, and whether the wheel changed the flight speed
    /// during the hold (which cancels the toggle).
    pub(super) fly_press: Option<(Instant, bool)>,
    /// `toggle_sneaking`: the latched sneak state.
    pub(super) sneak_latched: bool,
    pub(super) auto_walk: bool,
    /// `GameSettings.SMOOTH_CAMERA`: `WorldRenderer.mouseFilterXAxis` / `YAxis`
    /// and the raw look delta (pixels) gathered since the last frame.
    pub(super) look_filter: [super::input::MouseFilter; 2],
    pub(super) pending_look: [f32; 2],
    pub(super) in_flight: usize,
    /// Particles, camera mode, vignette, hurt/fire/portal state, sound cues.
    pub(super) fx: ClientEffects,
    pub(super) save_root: PathBuf,
    /// Whether `/` commands beyond `/help` and `/seed` are allowed.
    pub(super) cheats: bool,
    pub(super) dimension: i32,
}

pub(super) enum OpenRequest {
    /// The world, and the game mode of a newly created one.
    Path(PathBuf, Option<bta_world::Gamemode>),
}

fn click_actions(
    cooldown: &mut u32,
    attack_pressed: bool,
    use_pressed: bool,
    attack_held: bool,
    use_held: bool,
    auto_hit: bool,
    accumulated: f64,
) -> (AttackClick, bool) {
    *cooldown = cooldown.saturating_sub(1);
    let due = *cooldown == 0;
    let attack = if attack_pressed || due && attack_held && !use_pressed {
        if attack_pressed || auto_hit {
            AttackClick::Any
        } else {
            AttackClick::Tile
        }
    } else {
        AttackClick::Inactive
    };
    let use_item = use_pressed || due && use_held && attack == AttackClick::Inactive;
    if attack != AttackClick::Inactive || use_item {
        *cooldown = 4;
        // A fresh use belongs to this frame. Ticks already owed before the
        // press cannot count as time spent holding it (e.g. insert then eject).
        if use_pressed {
            *cooldown += ((accumulated / super::TICK) as u32).saturating_sub(1);
        }
    }
    (attack, use_item)
}

impl LiveApp {
    pub(super) fn refresh_worlds(&mut self) {
        let native = self.launcher.worlds.list_native().unwrap_or_else(|e| {
            tracing::warn!("world list failed: {e:#}");
            Vec::new()
        });
        let prism = self.launcher.prism_worlds();
        self.gui.refresh_worlds(native, prism);
    }

    pub(super) fn start_session(
        &mut self,
        opts: PlayOptions,
        mut world: OpenedWorld,
    ) -> Result<()> {
        if let Some(c) = &opts.camera {
            app::apply_camera(&mut world.sim, *c);
        }
        if let Some(time) = opts.time {
            world.sim.seasons.time = time;
        }
        self.start_session_inner(opts.render_distance, world)
    }

    fn start_session_inner(&mut self, render_distance: u32, world: OpenedWorld) -> Result<()> {
        self.audio.stop_music();
        self.audio.stop_music();
        self.session = None;
        // A new `PlayerLocal` starts with an empty chat log and send history.
        self.gui.reset_chat_for_session();
        self.launcher.config.extra.remove("show_collision_boxes");
        self.render_distance = render_distance;
        self.ensure_renderer()?;
        if let Some(r) = &mut self.renderer {
            r.clear_world()?;
        }
        let OpenedWorld {
            mut sim,
            temp,
            save_root,
        } = world;
        sim.world.set_async_eviction(true);
        sim.player.flight_speed = self.launcher.config.flight_speed;
        // The client profile predates per-world counters and may already have unlocks.
        self.gui.achievements.restore_into_sim(&mut sim);
        let reg = sim.registry.clone();
        self.gui.achievements.sync_from_sim(
            &reg,
            sim.unlocked_achievements().iter().map(String::as_str),
            false,
        );
        self.gui.achievements.stats = sim.stats().clone();
        let saved = app::saved_player_info(&save_root);
        self.gui.score = saved.score;
        let streamer = ChunkStreamer::new(
            &sim.world,
            Some(&save_root),
            ChunkStreamer::default_threads(),
        )?;
        let mut fx = ClientEffects::new(&sim);
        fx.particle_assets = Some(self.assets.clone());
        let cheats = sim
            .world
            .storage
            .as_ref()
            .is_none_or(|storage| storage.level.cheats_enabled);
        self.gui.menu = menu::MenuState::default();
        tracing::info!(
            temporary = temp.is_some(),
            render_distance,
            dimension = sim.dimension,
            tick = sim.ticks,
            "world session started"
        );
        self.session = Some(Session {
            fx,
            save_root: save_root.clone(),
            cheats,
            dimension: sim.dimension,
            boom: Default::default(),
            prev_pos: sim.player.position,
            yaw: sim.player.yaw,
            pitch: sim.player.pitch,
            sim,
            _temp: temp,
            streamer,
            acc: 0.0,
            commands: vec![],
            use_edge: false,
            attack_edge: false,
            cancel_attack_until_release: false,
            click_timer: 0,
            hotbar: None,
            fly_press: None,
            sneak_latched: false,
            auto_walk: false,
            look_filter: Default::default(),
            pending_look: [0.0; 2],
            in_flight: 0,
        });
        self.gui.stack.clear();
        Ok(())
    }

    pub(super) fn open(&mut self, req: OpenRequest) -> Result<()> {
        let (opts, gamemode) = match req {
            OpenRequest::Path(path, gamemode) => {
                self.wait_for_closing_path(&path);
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let opts = match self.launcher.select_world(&name) {
                    Ok(o) => o,
                    Err(_) => launcher::play_options(
                        &self.launcher.config,
                        Some(path),
                        (WorldType::OverworldDefault, 0),
                    ),
                };
                (opts, gamemode)
            }
        };
        let mut world = app::open_world(&opts, Some(&self.assets))?;
        if let Some(mode) = gamemode {
            world.sim.start_new_world(mode);
        }
        self.cli = None;
        self.start_session(opts, world)
    }

    pub(super) fn poll_closing_sessions(&mut self) {
        let mut i = 0;
        while i < self.closing_sessions.len() {
            if self.closing_sessions[i].handle.is_finished() {
                let closing = self.closing_sessions.remove(i);
                self.finish_closing_session(closing);
            } else {
                i += 1;
            }
        }
    }

    pub(super) fn wait_for_closing_path(&mut self, path: &Path) {
        let target_canon = path.canonicalize().ok();
        let mut i = 0;
        while i < self.closing_sessions.len() {
            let matches = same_world_path(
                &self.closing_sessions[i].save_root,
                self.closing_sessions[i].canonical_root.as_deref(),
                path,
                target_canon.as_deref(),
            );
            if matches {
                let closing = self.closing_sessions.remove(i);
                self.finish_closing_session(closing);
            } else {
                i += 1;
            }
        }
    }

    pub(super) fn wait_all_closing(&mut self) {
        for closing in std::mem::take(&mut self.closing_sessions) {
            self.finish_closing_session(closing);
        }
    }

    fn finish_closing_session(&mut self, closing: ClosingSession) {
        match closing.handle.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => self.gui.set_status(format!("save failed: {e:#}")),
            Err(_) => {
                tracing::error!("background world close thread panicked");
                self.gui
                    .set_status("save failed: background saver panicked");
            }
        }
    }

    fn update_closed_world_summary(&mut self, session: &Session) {
        if session._temp.is_some() {
            return;
        }
        let now = unix_millis();
        let storage = session.sim.world.storage.as_ref();
        // Menu opens already carry the listed path. Avoid opening a filesystem
        // handle for every other save on Windows just to resolve aliases.
        let worlds = &mut self.gui.worlds.native;
        let index = worlds
            .iter()
            .position(|w| w.path == session.save_root)
            .or_else(|| {
                let target = session.save_root.canonicalize().ok()?;
                worlds
                    .iter()
                    .position(|w| w.path.canonicalize().is_ok_and(|p| p == target))
            });
        if let Some(index) = index {
            let entry = &mut worlds[index];
            entry.last_played = now;
            if let Some(storage) = storage {
                if !storage.level.level_name.is_empty() {
                    entry.name = storage.level.level_name.clone();
                }
                entry.seed = storage.level.random_seed;
                if session.dimension == 0 {
                    entry.world_type = session.sim.world.generator.world_type.key().to_owned();
                }
            }
        } else if let Some(storage) = storage
            && session.save_root.parent().is_some_and(|parent| {
                same_world_path(
                    parent,
                    parent.canonicalize().ok().as_deref(),
                    &self.launcher.paths.saves_root,
                    self.launcher
                        .paths
                        .saves_root
                        .canonicalize()
                        .ok()
                        .as_deref(),
                )
            })
        {
            let dir_name = session
                .save_root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = if storage.level.level_name.is_empty() {
                dir_name.clone()
            } else {
                storage.level.level_name.clone()
            };
            self.gui.worlds.native.push(crate::config::WorldSummary {
                dir_name,
                path: session.save_root.clone(),
                name,
                seed: storage.level.random_seed,
                last_played: now,
                world_type: if session.dimension == 0 {
                    session.sim.world.generator.world_type.key().to_owned()
                } else {
                    bta_core::level::DimensionData::from_world_dir(&session.save_root, 0)
                        .map(|d| d.world_type)
                        .unwrap_or_default()
                },
                corrupted: false,
            });
        }
        self.gui.worlds.native.sort_by(|a, b| {
            b.last_played
                .cmp(&a.last_played)
                .then_with(|| a.dir_name.cmp(&b.dir_name))
        });
    }

    fn spawn_close_session(&mut self, mut session: Session) {
        session.streamer.cancel();
        let save_root = session.save_root.clone();
        let canonical_root = save_root.canonicalize().ok();
        let is_temp = session._temp.is_some();
        let handle = std::thread::Builder::new()
            .name("bta-world-close".into())
            .spawn(move || {
                if !is_temp {
                    // Tile entities (machines, signs, chests) are saved with the chunks.
                    let start = Instant::now();
                    tracing::info!(
                        tick = session.sim.ticks,
                        dimension = session.sim.dimension,
                        "saving world"
                    );
                    session
                        .sim
                        .save_dirty_chunks()
                        .context("saving world")
                        .inspect_err(|e| tracing::error!("save failed: {e:#}"))?;
                    tracing::info!(
                        elapsed_ms = app::ms_since(start),
                        "world saved (before session drop)"
                    );
                }
                let drop_start = Instant::now();
                drop(session);
                tracing::info!(
                    elapsed_ms = app::ms_since(drop_start),
                    "world session dropped"
                );
                Ok(())
            })
            .expect("spawning bta-world-close thread");
        self.closing_sessions.push(ClosingSession {
            save_root,
            canonical_root,
            handle,
        });
    }

    pub(super) fn quit_to_title(&mut self) {
        let start = Instant::now();
        self.quit_started = Some(start);
        tracing::info!("returning to title");
        self.restore_photo_clock();
        let music_start = Instant::now();
        self.audio.stop_music();
        let music_ms = app::ms_since(music_start);
        self.launcher.config.extra.remove("show_collision_boxes");
        self.pause_save = None;
        self.gui.pause_saving_since = None;
        // Release renderer references while Session still holds chunk Arcs so
        // deallocation runs off the main thread when Session drops.
        let renderer_start = Instant::now();
        if let Some(r) = &mut self.renderer
            && let Err(e) = r.clear_world()
        {
            tracing::warn!("renderer world cleanup failed: {e:#}");
        }
        let renderer_cleanup_ms = app::ms_since(renderer_start);
        let summary_start = Instant::now();
        let mut summary_ms = 0.;
        if let Some(session) = self.session.take() {
            self.update_closed_world_summary(&session);
            summary_ms = app::ms_since(summary_start);
            self.spawn_close_session(session);
        }
        let spawn_ms = app::ms_since(summary_start) - summary_ms;
        // `Minecraft.displayScreen(ScreenMainMenu)` calls `hudIngame.clearChatMessages()`.
        self.gui.return_to_title();
        tracing::info!(
            music_ms,
            renderer_cleanup_ms,
            summary_ms,
            spawn_ms,
            elapsed_ms = app::ms_since(start),
            "title screen queued; world save continues in background"
        );
    }

    pub(super) fn exit_app(&mut self, el: &ActiveEventLoop) {
        self.restore_photo_clock();
        self.audio.stop_music();
        // Hide the window immediately so exiting feels instantaneous while
        // final world saves and GPU teardown complete cleanly before exit.
        if let Some(window) = &self.window {
            window.set_visible(false);
        }
        if let Some(r) = &mut self.renderer {
            let _ = r.clear_world();
        }
        if let Some(session) = self.session.take() {
            self.spawn_close_session(session);
        }
        // Tear down GPU resources in parallel with any background save thread.
        self.renderer = None;
        self.wait_all_closing();
        el.exit();
    }

    pub(super) fn tick(&mut self) -> Result<()> {
        self.gui.tick_guidebook();
        let in_game = self.gui.in_game();
        let axis = |a: bool, b: bool| f32::from(u8::from(a)) - f32::from(u8::from(b));
        let pad = self.controllers.state;
        let walking = self.session.as_ref().is_some_and(|s| s.auto_walk);
        let (forward, strafe) = (
            (axis(self.held("forward") || walking, self.held("back")) - pad.movement[1])
                .clamp(-1.0, 1.0),
            (axis(self.held("left"), self.held("right")) - pad.movement[0]).clamp(-1.0, 1.0),
        );
        let (jump, sprint) = (self.held("jump") || pad.buttons[0], self.held("sprint"));
        let sneak = if self.launcher.config.toggle_sneaking {
            self.session.as_ref().is_some_and(|s| s.sneak_latched)
        } else {
            self.held("sneak")
        };
        let (lmb, rmb) = (
            self.held("attack") || pad.attack,
            self.held("interact") || pad.interact,
        );
        let Some(s) = &mut self.session else {
            return Ok(());
        };
        let sneak = sneak
            || if s.sim.player.flying {
                pad.buttons[8]
            } else {
                self.controllers.sneak_latched
            };
        let mut input = InputFrame {
            yaw: Some(s.yaw),
            pitch: Some(s.pitch),
            commands: std::mem::take(&mut s.commands),
            left_handed: self.launcher.config.option_switch("left_handed", false),
            attack_suppressed: self.gui.top() == Some(&Screen::Guidebook),
            ..Default::default()
        };
        if in_game {
            input.forward = forward;
            input.strafe = strafe;
            input.jump = jump;
            input.sneak = sneak;
            input.sprint = sprint;
            let attack_edge = std::mem::take(&mut s.attack_edge);
            let use_edge = std::mem::take(&mut s.use_edge);
            input.defer_hotbar_controls = attack_edge || use_edge;
            if s.cancel_attack_until_release {
                input.attack_suppressed = true;
                s.cancel_attack_until_release = lmb;
            } else {
                input.attack_held = lmb || attack_edge;
            }
            let (attack, use_item) = click_actions(
                &mut s.click_timer,
                attack_edge,
                use_edge,
                lmb,
                rmb,
                self.launcher.config.auto_hit,
                s.acc,
            );
            input.attack_click = Some(attack);
            input.use_pressed = use_item;
        }
        s.prev_pos = s.sim.player.position;
        let cfg = &self.launcher.config;
        s.fx.biome_water = cfg.option_switch("biome_water", true);
        s.fx.sprinting = s.sim.player.sprinting;
        s.fx.fov_modification = cfg.option_switch("fov_modification", true);
        s.fx.screen_motion = cfg.option_switch("camera_shake", true);
        s.fx.player_sounds = crate::gui::player_hurt_sounds(cfg);
        let autosave_ticks = u64::from(crate::gui::autosave_seconds(cfg)) * 20;
        s.sim.turn_with_vehicle = cfg.option_switch("turn_with_vehicle", true);
        self.gui
            .hud
            .tick_hotbar_swap(&input.commands, s.sim.player.held_object.is_some());
        // World.tick: `AUTOSAVE` when the timer is non-zero, saving whenever
        // `runtime % (seconds * 20) == 0`, tested before the runtime advances:
        // the first tick of a session saves (SAVE-10).
        if autosave_due(s.sim.ticks, autosave_ticks) {
            let start = Instant::now();
            match s.sim.autosave_tick() {
                Ok(()) => tracing::debug!(
                    tick = s.sim.ticks,
                    elapsed_ms = app::ms_since(start),
                    "autosave tick"
                ),
                Err(e) => tracing::warn!(tick = s.sim.ticks, "autosave failed: {e:#}"),
            }
        }
        let was_dead = s.sim.player.dead;
        let events = s.sim.step(input).context("simulation tick")?;
        s.yaw = s.sim.player.yaw;
        if was_dead && !s.sim.player.dead {
            s.pitch = s.sim.player.pitch;
            // Respawning from the Nether changes dimension (WORLD-39).
            if s.sim.dimension != s.dimension {
                enter_dimension(s)?;
                if let Some(r) = &mut self.renderer {
                    r.clear_world()?;
                }
                self.audio.stop_music();
            }
        }
        s.hotbar = None;
        s.fx.absorb_world(&mut s.sim);
        s.fx.tick(&s.sim, &events);
        // PlayerLocal closes container screens while the portal charge advances.
        if s.sim.portal_charging() && self.gui.top() == Some(&Screen::Inventory) {
            self.gui.pop();
            self.close_inventory();
        }
        let Some(s) = &mut self.session else {
            return Ok(());
        };
        let eye = s.sim.player.eye();
        let listener = eye.as_vec3().to_array();
        self.audio.set_listener_position(listener);
        let center =
            |p: bta_world::BlockPos| [p.x as f32 + 0.5, p.y as f32 + 0.5, p.z as f32 + 0.5];
        for e in &events {
            let (at, id, kind) = match *e {
                SimEvent::CartEjected => {
                    s.prev_pos = s.sim.player.position;
                    continue;
                }
                SimEvent::BlockBroken { pos, id } => {
                    tracing::debug!(tick = s.sim.ticks, ?pos, id, "block broken");
                    (center(pos), id, BlockSoundKind::Break)
                }
                SimEvent::BlockPlaced { pos, id } => {
                    tracing::debug!(tick = s.sim.ticks, ?pos, id, "block placed");
                    (center(pos), id, BlockSoundKind::Place)
                }
                SimEvent::BlockPlacementSound { pos, id } => {
                    (center(pos), id, BlockSoundKind::Place)
                }
                SimEvent::Footstep { id, at, .. } => {
                    (at.as_vec3().to_array(), id, BlockSoundKind::Step)
                }
                SimEvent::LandingSound { id, at } => {
                    (at.as_vec3().to_array(), id, BlockSoundKind::Land)
                }
                SimEvent::PlayerHurtSound { at, pitch, fatal } => {
                    let key = if fatal {
                        s.fx.player_sounds.1
                    } else {
                        s.fx.player_sounds.0
                    };
                    self.audio.play_sound_at(
                        key,
                        SoundCategory::Entity,
                        at.as_vec3().to_array(),
                        listener,
                        1.0,
                        pitch,
                    );
                    continue;
                }
                SimEvent::StatusMessage { key } => {
                    self.gui
                        .hud
                        .show_option_feedback(self.assets.lang.translate(key).to_string());
                    continue;
                }
                SimEvent::PlayerDeath { key } => {
                    tracing::info!(tick = s.sim.ticks, cause = key, "player died");
                    let template = self.assets.lang.translate(key);
                    let name = &self.launcher.config.profile_name;
                    let victim = format!("§0{name}§e");
                    let message = if template.contains("%1$s") {
                        template.replacen("%1$s", &victim, 1)
                    } else {
                        template.replacen("%s", &victim, 1)
                    };
                    self.gui.chat_line(format!("§e{message}"));
                    continue;
                }
                SimEvent::Record { pos, event } => {
                    self.audio.play_record(event, [pos.x, pos.y, pos.z]);
                    continue;
                }
                SimEvent::WorldSound {
                    key,
                    at,
                    volume,
                    pitch,
                } => {
                    self.audio.play_sound_at(
                        key,
                        SoundCategory::World,
                        at.as_vec3().to_array(),
                        listener,
                        volume,
                        pitch,
                    );
                    continue;
                }
                SimEvent::Pickup(ref stack) => {
                    tracing::debug!(
                        tick = s.sim.ticks,
                        id = stack.id,
                        count = stack.count,
                        "item pickup"
                    );
                    continue;
                }
            };
            if let Some(step) = self.step_sounds.get(&id) {
                self.audio.play_block_sound(step, kind, at, listener);
            }
        }
        // Mining taps (`PlayerController.playDigSound`, every fourth mining tick).
        if let Some((pos, block)) = s.fx.dig_sound()
            && let Some(step) = self.step_sounds.get(&block)
        {
            self.audio
                .play_block_sound(step, BlockSoundKind::Hit, center(pos), listener);
        }
        if let Some((pos, pitch)) = s.sim.cave_sound() {
            self.audio.play_sound_at(
                "ambient.cave.cave",
                SoundCategory::Cave,
                center(pos),
                listener,
                0.7,
                pitch,
            );
        }
        for sound in s.sim.entity_sounds() {
            self.audio.play_sound_at(
                sound.key,
                SoundCategory::Entity,
                sound.position.as_vec3().to_array(),
                listener,
                sound.volume,
                sound.pitch,
            );
        }
        for cue in s.fx.take_cues() {
            let category = cue.category.unwrap_or_else(|| {
                if cue.key.starts_with("ambient.weather.") {
                    SoundCategory::Weather
                } else if cue.key.starts_with("mob.") || cue.key == "random.splash" {
                    SoundCategory::Entity
                } else {
                    SoundCategory::World
                }
            });
            match cue.pos {
                Some(p) => self.audio.play_sound_at(
                    cue.key,
                    category,
                    p.as_vec3().to_array(),
                    listener,
                    cue.volume,
                    cue.pitch,
                ),
                None => self
                    .audio
                    .play_sound(cue.key, category, cue.volume, cue.pitch),
            }
        }
        for &(pos, powered) in s.sim.switch_sounds() {
            self.audio.play_sound_at(
                "random.click",
                SoundCategory::World,
                center(pos),
                listener,
                0.3,
                if powered { 0.6 } else { 0.5 },
            );
        }
        // Doors, trapdoors, buttons, levers, chests... queued by this tick.
        for &(pos, key) in s.sim.interaction_sounds() {
            self.audio
                .play_sound_at(key, SoundCategory::World, center(pos), listener, 1.0, 1.0);
        }
        // Drain the departure tick against its own listener before usePortal
        // blocks on saving and loading. changeWorld stops music and records,
        // leaving both non-positional portal effects playing through the load.
        if s.sim.portal_travel_requested() {
            self.audio.stop_music();
            tracing::info!(dimension = s.sim.dimension, "portal travel started");
            let result = s.sim.use_portal();
            // Exit search can fail after the simulation has switched worlds.
            // Never let the old streamer's chunks enter the new dimension.
            if s.sim.dimension != s.dimension {
                enter_dimension(s)?;
                let arrival = s.sim.player.eye().as_vec3().to_array();
                self.audio.set_listener_position(arrival);
                self.audio.set_camera_position(arrival);
                if let Some(r) = &mut self.renderer {
                    r.clear_world()?;
                }
            }
            if let Err(e) = result {
                tracing::warn!("portal travel failed: {e:#}");
                self.gui.chat_line(format!("§cPortal travel failed: {e:#}"));
            }
        }
        // Achievements and statistics the simulation recorded this tick.
        self.gui.achievements.collect_sim_progress(&mut s.sim);
        self.gui.achievements.show_hints();
        if s.sim.ticks.is_multiple_of(20) {
            self.gui.achievements.stats.clone_from(s.sim.stats());
        }
        if s.sim.dimension != s.dimension {
            s.dimension = s.sim.dimension;
        }
        // Death opens the game-over screen; a respawn closes it again.
        let dead = s.sim.player.dead;
        let spectate = matches!(
            s.sim.player.gamemode,
            bta_world::Gamemode::Hardcore | bta_world::Gamemode::Spectator
        );
        if dead && self.gui.top() != Some(&Screen::Death) {
            if self.gui.top() == Some(&Screen::Inventory) {
                self.gui.pop();
                self.close_inventory();
            }
            self.gui.respawn_spectate = spectate;
            self.gui.push(Screen::Death);
            return Ok(());
        } else if !dead && self.gui.top() == Some(&Screen::Death) {
            self.gui.pop();
        }
        // Using a workbench/chest/furnace/machine opens its container screen.
        let opened = s.sim.screen.map(|sc| menu_for(&s.sim, sc));
        let item_editor = s.sim.take_item_editor();
        let picker = s.sim.take_painting_picker_request();
        let edit_sign = s.sim.take_sign_editor_request();
        if self.gui.in_game() {
            if let Some(request) = item_editor {
                use bta_world::sim::ItemEditor;
                match request {
                    ItemEditor::Label { slot, color } => self.gui.open_label(slot, color),
                    ItemEditor::Wand { slot } => {
                        self.gui.item_slot = slot;
                        self.gui.wand = Default::default();
                        self.gui.push(Screen::WandMobPicker);
                    }
                    ItemEditor::Spawner { pos } => {
                        self.gui.wand = Default::default();
                        self.gui.wand.spawner = Some(pos);
                        self.gui.push(Screen::WandMobPicker);
                    }
                    ItemEditor::Nbt(target) => {
                        if let Some(tag) = s.sim.nbt_snapshot(target) {
                            self.gui.open_world_nbt(target, tag);
                        }
                    }
                    ItemEditor::WrongMode => self.gui.chat_line(
                        self.assets
                            .lang
                            .translate("messages.wand.wrongmode")
                            .to_string(),
                    ),
                }
            } else if picker {
                self.gui
                    .open_painting_picker(usize::from(s.sim.selected_painting_art));
            } else if let Some(kind) = opened {
                self.open_menu(kind);
            } else if let Some(pos) = edit_sign
                && let Some(bta_world::containers::Container::Sign(lines)) =
                    s.sim.world.container(pos)
            {
                let (ink, picture, glowing) = s.sim.sign_style(pos);
                let block = s.sim.world.block(pos);
                self.gui.sign = Some(SignEdit {
                    pos,
                    lines,
                    line: 0,
                    picture,
                    ink,
                    glowing,
                    paint: matches!(block, 713 | 714).then(|| s.sim.world.meta(pos) >> 4),
                    wall: matches!(block, 711 | 714),
                    keyboard: true,
                });
                self.gui.push(Screen::SignEdit);
            }
        }
        Ok(())
    }
}

/// Restart streaming after the simulation has switched dimensions.
pub(super) fn enter_dimension(s: &mut Session) -> Result<()> {
    tracing::info!(
        from = s.dimension,
        to = s.sim.dimension,
        "restarting dimension streaming"
    );
    s.dimension = s.sim.dimension;
    s.prev_pos = s.sim.player.position;
    s.streamer.reset(&s.sim.world, Some(&s.save_root))?;
    s.fx.reset_world_state();
    Ok(())
}

fn autosave_due(runtime: u64, interval: u64) -> bool {
    interval > 0 && runtime.is_multiple_of(interval)
}

/// The container screen for a `bta_world` screen request. Blast furnaces, trommels
/// and dispensers come through as `Furnace`/`Chest` requests and get their own menus.
fn menu_for(sim: &bta_world::Sim, sc: bta_world::sim::Screen) -> MenuKind {
    use bta_world::sim::Screen as S;
    match sc {
        S::Workbench(p) => MenuKind::Workbench(p),
        S::Chest(p) | S::Furnace(p) if machines::open_machine(sim, p).is_some() => {
            MenuKind::Machine(p, machines::open_machine(sim, p).unwrap())
        }
        S::Chest(p) => match sim
            .world
            .container(p)
            .as_ref()
            .and_then(crate::gui::menu::TileUi::of_container)
        {
            Some(tile) => MenuKind::Tile(p, tile),
            None => match sim.chest_pair(p) {
                Some([left, right]) => MenuKind::Chest(left, Some(right)),
                None => MenuKind::Chest(p, None),
            },
        },
        S::Furnace(p) => MenuKind::Furnace(p),
        S::Inventory => match sim.open_cart() {
            Some(id) => MenuKind::Cart(id),
            None => MenuKind::Player,
        },
    }
}

#[cfg(test)]
mod click_tests {
    use super::*;

    #[test]
    fn session_click_repeat_and_initial_autosave() {
        {
            use bta_world::{BlockPos, Sim, World, sim::Screen};
            let mut sim = Sim::new(World::new(1, WorldType::Empty)).unwrap();
            let at = |x, z| BlockPos { x, y: 8, z };
            sim.world.ensure_chunk(at(2, 2).chunk()).unwrap();
            let (right, left, single, corner) = (at(2, 2), at(3, 2), at(4, 2), at(2, 3));
            sim.world.set_block(right, 682, 8);
            sim.world.set_block(single, 682, 0);
            sim.world.set_block(corner, 682, 1);
            for (id, meta) in [(682, 4), (683, 0x34)] {
                sim.world.set_block(left, id, meta);
                for p in [left, right] {
                    assert_eq!(
                        menu_for(&sim, Screen::Chest(p)),
                        MenuKind::Chest(left, Some(right))
                    );
                }
                for p in [single, corner] {
                    assert_eq!(menu_for(&sim, Screen::Chest(p)), MenuKind::Chest(p, None));
                }
            }
            sim.world.set_block(left, 0, 0);
            assert_eq!(
                menu_for(&sim, Screen::Chest(right)),
                MenuKind::Chest(right, None)
            );
        }
        {
            let mut clock = 0;
            let tick = super::super::TICK;
            let uses: Vec<_> = (0..9)
                .filter(|&i| {
                    let acc = f64::from((5 - i).max(1)) * tick;
                    click_actions(&mut clock, false, i == 0, false, true, true, acc).1
                })
                .collect();
            assert_eq!(uses, [0, 8]);
            let mut clock = 10_004;
            assert_eq!(
                click_actions(&mut clock, false, false, true, true, true, tick),
                (AttackClick::Inactive, false)
            );
            assert_eq!(
                click_actions(&mut clock, true, false, true, true, true, tick),
                (AttackClick::Any, false)
            );
            for _ in 0..3 {
                assert_eq!(
                    click_actions(&mut clock, false, false, true, true, true, tick),
                    (AttackClick::Inactive, false)
                );
            }
            assert_eq!(
                click_actions(&mut clock, false, false, true, true, false, tick),
                (AttackClick::Tile, false)
            );
            assert_eq!(
                click_actions(&mut clock, false, true, true, true, true, tick),
                (AttackClick::Inactive, true)
            );
            assert_eq!(
                click_actions(&mut clock, false, false, true, false, true, tick),
                (AttackClick::Inactive, false)
            );
        }
        {
            use super::autosave_due;
            assert!(autosave_due(0, 100));
            assert!(!autosave_due(1, 100) && !autosave_due(99, 100));
            assert!(autosave_due(100, 100));
            assert!(!autosave_due(0, 0), "the timer is off");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_path_matching_handles_canonical_and_raw_paths() {
        let a = PathBuf::from("saves/world");
        let b = PathBuf::from("saves/world");
        let c = PathBuf::from("saves/other");
        let canon = PathBuf::from("/abs/saves/world");
        assert!(same_world_path(&a, None, &b, None));
        assert!(!same_world_path(&a, None, &c, None));
        assert!(same_world_path(&a, Some(&canon), &c, Some(&canon)));
        assert!(!same_world_path(&a, Some(&canon), &c, Some(&c)));
    }
}
