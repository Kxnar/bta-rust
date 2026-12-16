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
use std::{path::PathBuf, time::Instant};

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

    pub(super) fn save_session(&mut self) -> Result<()> {
        if let Some(s) = &mut self.session {
            // Tile entities (machines, signs, chests) are saved with the chunks.
            let start = Instant::now();
            tracing::info!(
                tick = s.sim.ticks,
                dimension = s.sim.dimension,
                "saving world"
            );
            s.sim
                .save_dirty_chunks()
                .context("saving world")
                .inspect_err(|e| tracing::error!("save failed: {e:#}"))?;
            tracing::info!(elapsed_ms = app::ms_since(start), "world saved");
        }
        Ok(())
    }

    pub(super) fn quit_to_title(&mut self) {
        tracing::info!("returning to title");
        if let Err(e) = self.save_session() {
            self.gui.set_status(format!("save failed: {e:#}"));
        }
        self.audio.stop_music();
        self.session = None;
        self.launcher.config.extra.remove("show_collision_boxes");
        if let Some(r) = &mut self.renderer
            && let Err(e) = r.clear_world()
        {
            tracing::warn!("renderer world cleanup failed: {e:#}");
        }
        self.refresh_worlds();
        self.gui.stack.clear();
        self.gui.push(Screen::Title);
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
            let mut clock = 10_004;
            assert_eq!(
                click_actions(&mut clock, false, false, true, true, true),
                (AttackClick::Inactive, false)
            );
            assert_eq!(
                click_actions(&mut clock, true, false, true, true, true),
                (AttackClick::Any, false)
            );
            for _ in 0..3 {
                assert_eq!(
                    click_actions(&mut clock, false, false, true, true, true),
                    (AttackClick::Inactive, false)
                );
            }
            assert_eq!(
                click_actions(&mut clock, false, false, true, true, false),
                (AttackClick::Tile, false)
            );
            assert_eq!(
                click_actions(&mut clock, false, true, true, true, true),
                (AttackClick::Inactive, true)
            );
            assert_eq!(
                click_actions(&mut clock, false, false, true, false, true),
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
mod tests {}
