//! The play session: opening a world, the 20 Hz simulation tick with its sounds,
//! achievements and screen requests, portal travel, saving and closing.

use super::{LiveApp, input::USE_REPEAT_TICKS};
use crate::{
    app::{self, OpenedWorld, PlayOptions},
    gui::{
        Screen, SignEdit,
        achievements::Trigger,
        machines,
        menu::{self, MenuKind},
    },
    launcher,
    present::{
        effects::{self, ClientEffects},
        tile_entities,
    },
    streaming::ChunkStreamer,
};
use anyhow::{Context, Result};
use bta_audio::{BlockSoundKind, SoundCategory};
use bta_world::{BlockPos, Direction, InputCommand, InputFrame, SimEvent, WorldType};
use glam::DVec3;
use std::{path::PathBuf, time::Instant};

pub(super) struct Session {
    pub(super) sim: bta_world::Sim,
    _temp: Option<crate::scenario::TempDir>,
    pub(super) streamer: ChunkStreamer,
    pub(super) acc: f64,
    pub(super) prev_pos: DVec3,
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    pub(super) commands: Vec<InputCommand>,
    pub(super) use_edge: bool,
    pub(super) attack_edge: bool,
    pub(super) use_timer: u32,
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
    Path(PathBuf, Option<bool>),
}

impl LiveApp {
    pub(super) fn refresh_worlds(&mut self) {
        let native = self.launcher.worlds.list_native().unwrap_or_default();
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
        // The world's own achievement progress is authoritative.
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
        let fx = ClientEffects::new(&sim);
        let cheats = match (&mut sim.world.storage, self.pending_cheats.take()) {
            (Some(storage), Some(cheats)) => {
                storage.level.cheats_enabled = cheats;
                storage.save_metadata()?;
                cheats
            }
            (Some(storage), None) => storage.level.cheats_enabled,
            (None, cheats) => cheats.unwrap_or(true),
        };
        self.gui.menu = menu::MenuState::default();
        self.session = Some(Session {
            fx,
            save_root: save_root.clone(),
            cheats,
            dimension: sim.dimension,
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
            use_timer: 0,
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
        let (opts, creative) = match req {
            OpenRequest::Path(path, creative) => {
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
                (opts, creative)
            }
        };
        let mut world = app::open_world(&opts, Some(&self.assets))?;
        if let Some(c) = creative {
            world.sim.player.creative = c;
            world.sim.player.flying = false;
        }
        self.cli = None;
        self.start_session(opts, world)
    }

    pub(super) fn save_session(&mut self) -> Result<()> {
        if let Some(s) = &mut self.session {
            // Tile entities (machines, signs, chests) are saved with the chunks.
            s.sim.save_dirty_chunks().context("saving world")?;
        }
        Ok(())
    }

    pub(super) fn quit_to_title(&mut self) {
        if let Err(e) = self.save_session() {
            self.gui.set_status(format!("save failed: {e:#}"));
        }
        self.session = None;
        self.launcher.config.extra.remove("show_collision_boxes");
        if let Some(r) = &mut self.renderer {
            let _ = r.clear_world();
        }
        self.refresh_worlds();
        self.gui.stack = vec![Screen::Title];
    }

    pub(super) fn tick(&mut self) -> Result<()> {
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
            ..Default::default()
        };
        if in_game {
            input.forward = forward;
            input.strafe = strafe;
            input.jump = jump;
            input.sneak = sneak;
            input.sprint = sprint && forward > 0.0;
            input.attack_held = lmb | std::mem::take(&mut s.attack_edge);
            let repeat = rmb && {
                s.use_timer = s.use_timer.saturating_sub(1);
                s.use_timer == 0
            };
            input.use_pressed = std::mem::take(&mut s.use_edge) || repeat;
            if input.use_pressed {
                s.use_timer = USE_REPEAT_TICKS;
            }
        }
        // Signs are placed client-side so the editor opens on the new tile entity;
        // every container (furnaces, blast furnaces, trommels, chests, dispensers) is
        // opened and ticked by the simulation itself.
        let mut edit_sign = None;
        if input.use_pressed
            && !s.sim.player.crouched
            && let Some(hit) = s.sim.target()
            && let Some(pos) = place_sign(&mut s.sim, hit.pos, hit.face)
        {
            edit_sign = Some(pos);
            input.use_pressed = false;
        }
        s.prev_pos = s.sim.player.position;
        let cfg = &self.launcher.config;
        s.fx.sprinting = input.sprint && !input.sneak;
        s.fx.fov_modification = cfg.option_switch("fov_modification", true);
        s.fx.screen_motion = cfg.option_switch("camera_shake", true);
        s.fx.player_sounds = crate::gui::player_hurt_sounds(cfg);
        let autosave_ticks = u64::from(crate::gui::autosave_seconds(cfg)) * 20;
        s.sim.turn_with_vehicle = cfg.option_switch("turn_with_vehicle", true);
        let events = s.sim.step(input).context("simulation tick")?;
        s.yaw = s.sim.player.yaw;
        // World.tick: `AUTOSAVE` when the timer is non-zero, saving whenever
        // `runtime % (seconds * 20) == 0`.
        if autosave_ticks > 0
            && s.sim.ticks.is_multiple_of(autosave_ticks)
            && let Err(e) = s.sim.save_dirty_chunks()
        {
            tracing::warn!("autosave failed: {e:#}");
        }
        s.hotbar = None;
        s.fx.absorb_world(&mut s.sim);
        s.fx.tick(&s.sim, &events);
        // Nether portals: the simulation requests a destination while the player
        // stands in a portal; BTA teleports once `timeInPortal` reaches 1.
        if let Some(dest) = s.sim.take_portal_destination()
            && s.fx.portal_time() >= 1.0
        {
            match travel(s, dest) {
                Ok(()) => {
                    if let Some(r) = &mut self.renderer {
                        r.clear_world()?;
                    }
                    self.audio
                        .play_sound("portal.travel", SoundCategory::World, 0.25, 1.0);
                }
                Err(e) => self.gui.chat_line(format!("§cPortal travel failed: {e:#}")),
            }
        }
        // Achievements and statistics the simulation recorded this tick.
        let toasts = s.sim.drain_achievement_toasts();
        if !toasts.is_empty() {
            let reg = s.sim.registry.clone();
            self.gui
                .achievements
                .sync_from_sim(&reg, toasts.iter().map(String::as_str), true);
        }
        if s.sim.ticks.is_multiple_of(20) {
            self.gui.achievements.stats = s.sim.stats().clone();
        }
        let eye = s.sim.player.eye();
        let listener = eye.as_vec3().to_array();
        let center =
            |p: bta_world::BlockPos| [p.x as f32 + 0.5, p.y as f32 + 0.5, p.z as f32 + 0.5];
        let reg = s.sim.registry.clone();
        for e in &events {
            let (at, id, kind) = match *e {
                SimEvent::BlockBroken { pos, id } => (center(pos), id, BlockSoundKind::Break),
                SimEvent::BlockPlaced { pos, id } => (center(pos), id, BlockSoundKind::Place),
                SimEvent::Footstep { id, at, .. } => {
                    (at.as_vec3().to_array(), id, BlockSoundKind::Step)
                }
                SimEvent::Pickup(stack) => {
                    let r = s.fx.particles.rng();
                    let pitch = ((r.next_float() - r.next_float()) * 0.7 + 1.0) * 2.0;
                    self.audio
                        .play_sound("random.pop", SoundCategory::Entity, 0.2, pitch);
                    self.gui.achievements.trigger(&reg, Trigger::Pickup(stack));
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
            let category = if cue.key.starts_with("ambient.weather.") {
                SoundCategory::Weather
            } else if cue.key.starts_with("mob.")
                || matches!(
                    cue.key,
                    "random.splash" | "damage.fallbig" | "damage.fallsmall"
                )
            {
                SoundCategory::Entity
            } else {
                SoundCategory::World
            };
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
        // Doors, trapdoors, buttons, levers, chests... queued by this tick.
        for &(pos, key) in s.sim.interaction_sounds() {
            self.audio
                .play_sound_at(key, SoundCategory::World, center(pos), listener, 1.0, 1.0);
        }
        if s.sim.dimension != s.dimension {
            s.dimension = s.sim.dimension;
            let dim = if effects::dimension_of(&s.sim) == bta_render::Dimension::Nether {
                1
            } else {
                0
            };
            self.gui.achievements.trigger(&reg, Trigger::Dimension(dim));
        }
        // Death opens the game-over screen; a respawn closes it again.
        let dead = s.sim.player.dead;
        if dead && self.gui.top() != Some(&Screen::Death) {
            if self.gui.top() == Some(&Screen::Inventory) {
                self.gui.pop();
                self.close_inventory();
            }
            self.gui.push(Screen::Death);
            return Ok(());
        } else if !dead && self.gui.top() == Some(&Screen::Death) {
            self.gui.pop();
        }
        // Using a workbench/chest/furnace/machine opens its container screen.
        let opened = s.sim.screen.map(|sc| menu_for(&s.sim, sc));
        let picker = self
            .session
            .as_mut()
            .is_some_and(|s| s.sim.take_painting_picker_request());
        if self.gui.in_game() {
            if picker && let Some(s) = &self.session {
                let art = usize::from(s.sim.selected_painting_art);
                self.gui.open_painting_picker(art);
            } else if let Some(kind) = opened {
                self.open_menu(kind);
            } else if let Some(pos) = edit_sign {
                let lines = self
                    .session
                    .as_ref()
                    .and_then(|s| machines::sign(&s.sim, pos))
                    .unwrap_or_default();
                self.gui.sign = Some(SignEdit {
                    pos,
                    lines,
                    line: 0,
                });
                self.gui.push(Screen::SignEdit);
            }
        }
        Ok(())
    }
}

/// Move the session to the other dimension and land the player on solid ground.
fn travel(s: &mut Session, dest: bta_world::portal::PortalDestination) -> Result<()> {
    s.sim.travel_to(dest)?;
    let p = s.sim.player.position;
    let c = bta_world::ChunkPos {
        x: (p.x.floor() as i32) >> 4,
        z: (p.z.floor() as i32) >> 4,
    };
    s.sim.world.ensure_chunk(c)?;
    let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
    let at = |y| BlockPos { x, y, z };
    let w = &s.sim.world;
    let free = |y| {
        let id = w.block(at(y));
        !w.blocks.is_collidable(id) && !w.blocks.is_liquid(id)
    };
    let top = (w.generator.world_type.height() as i32 - 2).max(2);
    let start = (p.y.floor() as i32).clamp(1, top);
    // Nearest standable spot: solid floor with two free blocks above.
    let landing = (0..top).find_map(|d| {
        [start - d, start + d].into_iter().find(|&y| {
            (1..top).contains(&y)
                && free(y)
                && free(y + 1)
                && w.blocks.is_collidable(w.block(at(y - 1)))
        })
    });
    let y = match landing {
        Some(y) => y,
        None => {
            // Carve a pocket on an obsidian floor (`Teleporter.makePortal`'s platform).
            for dy in 0..2 {
                s.sim.world.set_block(at(start + dy), 0, 0);
            }
            s.sim
                .world
                .set_block(at(start - 1), bta_world::ids::OBSIDIAN, 0);
            start
        }
    };
    s.sim.player.position = glam::DVec3::new(x as f64 + 0.5, f64::from(y), z as f64 + 0.5);
    s.sim.player.velocity = glam::DVec3::ZERO;
    s.prev_pos = s.sim.player.position;
    s.streamer.reset(&s.sim.world, Some(&s.save_root))?;
    s.fx.reset_world_state();
    Ok(())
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
        S::Chest(p)
            if let Some(t) = sim
                .world
                .container(p)
                .as_ref()
                .and_then(crate::gui::menu::TileUi::of_container) =>
        {
            MenuKind::Tile(p, t)
        }
        S::Chest(p) => MenuKind::Chest(p, double_chest(sim, p)),
        S::Furnace(p) => MenuKind::Furnace(p),
        S::Inventory => match sim.open_cart() {
            Some(id) => MenuKind::Cart(id),
            None => MenuKind::Player,
        },
    }
}

/// The other half of a double chest next to `p` (west/north halves come first in BTA,
/// but slot order only needs to be stable).
fn double_chest(sim: &bta_world::Sim, p: BlockPos) -> Option<BlockPos> {
    let id = sim.world.block(p);
    [(-1, 0), (1, 0), (0, -1), (0, 1)]
        .into_iter()
        .map(|(dx, dz)| BlockPos {
            x: p.x + dx,
            y: p.y,
            z: p.z + dz,
        })
        .find(|q| sim.world.block(*q) == id)
}

/// Place a held sign on the clicked face (posts on top faces, rotated to face the
/// player; wall signs on sides). Returns the new sign position.
fn place_sign(sim: &mut bta_world::Sim, hit: BlockPos, face: Direction) -> Option<BlockPos> {
    if sim.player.held_object.is_some() {
        return None;
    }
    let held = sim.inventory.held()?;
    let ns = sim
        .registry
        .items
        .iter()
        .find(|i| i.id == held.id)
        .map(|i| i.namespace_id.as_str())?;
    let painted = match ns {
        "minecraft:item/sign" => false,
        "minecraft:item/sign_painted" => true,
        _ => return None,
    };
    let (block, meta) = match face {
        Direction::Down => return None,
        Direction::Up => {
            let r = (((sim.player.yaw + 180.0) * 16.0 / 360.0) + 0.5).floor() as i32 & 15;
            (
                if painted {
                    tile_entities::SIGN_POST_PAINTED
                } else {
                    tile_entities::SIGN_POST
                },
                r as u8,
            )
        }
        d => {
            let m = match d {
                Direction::North => 2,
                Direction::South => 3,
                Direction::West => 4,
                _ => 5,
            };
            (
                if painted {
                    tile_entities::SIGN_WALL_PAINTED
                } else {
                    tile_entities::SIGN_WALL
                },
                m,
            )
        }
    };
    let pos = hit.offset(face);
    let here = sim.world.block(pos);
    if here != 0 && !sim.world.blocks.is_liquid(here) {
        return None;
    }
    let paint = if painted {
        (held.meta.max(0) as u8) << 4
    } else {
        0
    };
    if !sim.world.set_block(pos, block, meta | paint) {
        return None;
    }
    if !sim.player.creative {
        sim.inventory.take_one();
    }
    Some(pos)
}
