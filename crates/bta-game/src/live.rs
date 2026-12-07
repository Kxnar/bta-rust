//! Native windowed client (Wayland/Hyprland and X11 through `winit` 0.30).
//!
//! One [`LiveApp`] owns the window, the Vulkan renderer, audio, the GUI and the
//! active play session. Simulation runs on a fixed 20 Hz accumulator; rendering runs
//! every frame with interpolated camera position and immediate mouse look.

use crate::{
    app::{self, FrameWindow, OpenedWorld, PlayOptions},
    effects::{self, ClientEffects, FrameOptions},
    gui::{
        Action, DebugInfo, GuiContext, GuiState, Screen, SystemInfo, UiInput,
        achievements::{self, Achievements, Trigger},
        menu::{self, MenuKind},
        recipes::RecipeBook,
        screens::{SignEdit, screen_for_action},
    },
    launcher::{self, Launcher},
    streaming::{self, ChunkStreamer},
    tiles,
};
use anyhow::{Context, Result};
use bta_assets::PreparedAssets;
use bta_audio::{AudioEngine, BlockSoundKind, Category, MusicAction, MusicContext, MusicDirector};
use bta_render::{BtaRenderer, FrameStats, RenderExtraState, RendererConfig, UiDrawList};
use bta_world::{
    BlockPos, Direction, InputCommand, InputFrame, PlacementMode, SimEvent, WorldType,
};
use glam::DVec3;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Fullscreen, Window, WindowId},
};

const TICK: f64 = 0.05;
/// Frame spikes longer than this are not caught up (prevents a tick spiral).
const MAX_FRAME_DT: f64 = 0.25;
const MAX_TICKS_PER_FRAME: u32 = 5;
/// `KEY_FLY`: a Left-Ctrl tap shorter than this toggles creative flight; longer
/// holds (with the wheel) adjust the flight speed instead.
const FLY_TAP: Duration = Duration::from_millis(400);
const USE_REPEAT_TICKS: u32 = 4;

/// What the window shows first.
pub enum StartMode {
    Title,
    World(Box<PlayOptions>, Box<OpenedWorld>),
}

/// True when a graphical session looks available.
pub fn display_available() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some()
}

pub fn run_live(start: StartMode, assets: Arc<PreparedAssets>) -> Result<()> {
    let event_loop = EventLoop::new().context("creating the window event loop")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = LiveApp::new(start, assets)?;
    event_loop.run_app(&mut app)?;
    match app.fatal.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// `screenshots/` under the data directory.
pub fn screenshot_dir() -> PathBuf {
    crate::config::data_dir().join("screenshots")
}

struct Session {
    sim: bta_world::Sim,
    _temp: Option<crate::scenario::TempDir>,
    persistent: bool,
    streamer: ChunkStreamer,
    acc: f64,
    prev_pos: DVec3,
    yaw: f32,
    pitch: f32,
    commands: Vec<InputCommand>,
    use_edge: bool,
    use_timer: u32,
    hotbar: Option<u8>,
    /// When the fly key went down, and whether the wheel changed the flight speed
    /// during the hold (which cancels the toggle).
    fly_press: Option<(Instant, bool)>,
    /// `toggle_sneaking`: the latched sneak state.
    sneak_latched: bool,
    in_flight: usize,
    /// Particles, camera mode, vignette, hurt/fire/portal state, sound cues.
    fx: ClientEffects,
    save_root: PathBuf,
    /// Whether `/` commands beyond `/help` and `/seed` are allowed.
    cheats: bool,
    dimension: i32,
}

enum OpenRequest {
    Path(PathBuf, Option<bool>),
    Quick,
}

struct LiveApp {
    assets: Arc<PreparedAssets>,
    launcher: Launcher,
    cli: Option<PlayOptions>,
    render_distance: u32,
    window: Option<Arc<Window>>,
    renderer: Option<BtaRenderer>,
    /// Title backdrop currently uploaded to the renderer.
    backdrop: Option<usize>,
    info: SystemInfo,
    audio: AudioEngine,
    /// `block_properties[id].step_sound` (`step.stone`...).
    step_sounds: HashMap<u16, String>,
    music: MusicDirector,
    music_acc: f64,
    /// Cheats flag chosen on Create World, applied to the next session.
    pending_cheats: Option<bool>,
    last_extra: Option<RenderExtraState>,
    start: Option<StartMode>,
    session: Option<Session>,
    pending_open: Option<(OpenRequest, bool)>,
    gui: GuiState,
    input: UiInput,
    ui: UiDrawList,
    keys: HashSet<KeyCode>,
    lmb: bool,
    rmb: bool,
    grabbed: bool,
    /// `KEY_ZOOM` state (hold C).
    zoom: crate::zoom::Zoom,
    focused: bool,
    fullscreen: bool,
    screenshot: bool,
    frames: FrameWindow,
    last_stats: Option<FrameStats>,
    last_frame: Instant,
    frame_errors: u32,
    preparing: Option<std::thread::JoinHandle<Result<String>>>,
    fatal: Option<anyhow::Error>,
}

impl LiveApp {
    fn new(start: StartMode, assets: Arc<PreparedAssets>) -> Result<Self> {
        let launcher = Launcher::open_default()?;
        let cli = match &start {
            StartMode::World(o, _) => Some((**o).clone()),
            StartMode::Title => None,
        };
        let render_distance = cli
            .as_ref()
            .map_or(launcher.config.render_distance, |o| o.render_distance);
        let audio = app::audio_engine(&assets, false, launcher.config.master_volume);
        audio.set_category_volume(Category::Music, launcher.config.music_volume);
        audio.set_category_volume(Category::Sound, launcher.config.sfx_volume);
        let step_sounds = assets
            .registry
            .block_properties
            .iter()
            .filter_map(|(&id, p)| Some((id, p.step_sound.clone().filter(|s| !s.is_empty())?)))
            .collect();
        let mut gui = GuiState::default();
        gui.achievements = Achievements::load(achievements::default_path());
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        if matches!(start, StartMode::Title) {
            gui.push(Screen::Title);
        }
        Ok(Self {
            assets,
            launcher,
            cli,
            render_distance,
            window: None,
            renderer: None,
            backdrop: None,
            info: SystemInfo::default(),
            audio,
            step_sounds,
            music: MusicDirector::new(seed),
            music_acc: 0.0,
            pending_cheats: None,
            last_extra: None,
            start: Some(start),
            session: None,
            pending_open: None,
            gui,
            input: UiInput::default(),
            ui: UiDrawList::new(),
            keys: HashSet::new(),
            lmb: false,
            rmb: false,
            grabbed: false,
            zoom: Default::default(),
            focused: true,
            fullscreen: false,
            screenshot: false,
            frames: FrameWindow::new(240),
            last_stats: None,
            last_frame: Instant::now(),
            frame_errors: 0,
            preparing: None,
            fatal: None,
        })
    }

    fn renderer_config(&self) -> RendererConfig {
        let c = &self.launcher.config;
        let size = self
            .window
            .as_ref()
            .map_or(PhysicalSize::new(1280, 720), |w| w.inner_size());
        RendererConfig {
            width: size.width.max(1),
            height: size.height.max(1),
            force_software: c.force_software_gpu
                || self.cli.as_ref().is_some_and(|o| o.force_software),
            view_distance: self.render_distance as f32 * 16.0,
            mesh_options: bta_render::MeshOptions {
                greedy_meshing: c.greedy_meshing,
            },
            gpu_culling: c.gpu_culling,
            smooth_lighting: c.smooth_lighting,
            colorized_lightmap: c.colorized_lightmap,
            vsync: c.vsync || self.cli.as_ref().is_some_and(|o| o.vsync),
            ..Default::default()
        }
    }

    /// Push the current options (VSync, smooth lighting, colorized lightmap, greedy
    /// meshing, GPU culling, render distance) into the live renderer.
    fn apply_renderer_config(&mut self) {
        let mut config = self.renderer_config();
        if let Some(r) = &mut self.renderer {
            let (w, h) = r.gpu.dimensions();
            (config.width, config.height) = (w, h);
            r.update_config(config);
            self.info.gpu_culling = self.launcher.config.gpu_culling && r.gpu.supports_mdi;
        }
    }

    fn ensure_renderer(&mut self) -> Result<()> {
        if self.renderer.is_some() {
            self.apply_renderer_config();
            return Ok(());
        }
        let window = self.window.clone().context("no window")?;
        let config = self.renderer_config();
        let r = BtaRenderer::new_windowed(window, self.assets.clone(), config)
            .context("creating the Vulkan renderer")?;
        self.info = app::system_info(&r, self.launcher.config.gpu_culling);
        tracing::info!(
            "renderer: {} ({:?}), MDI {}, GPU culling {}",
            self.info.gpu_name,
            r.adapter_info().backend,
            self.info.mdi,
            self.info.gpu_culling
        );
        self.renderer = Some(r);
        self.backdrop = None;
        Ok(())
    }

    fn refresh_worlds(&mut self) {
        let native = self.launcher.worlds.list_native().unwrap_or_default();
        let prism = self.launcher.prism_worlds();
        self.gui.refresh_worlds(native, prism);
    }

    fn start_session(&mut self, opts: PlayOptions, mut world: OpenedWorld) -> Result<()> {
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
        // Tile entities live in the world's region NBT; import any legacy client file.
        let migrated = tiles::migrate_legacy(&mut sim, &save_root);
        if migrated > 0 {
            tracing::info!("imported {migrated} legacy client tile entities into the world");
        }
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
        self.gui.hotbar_offset = saved.hotbar_offset;
        let streamer = ChunkStreamer::new(
            &sim.world,
            Some(&save_root),
            ChunkStreamer::default_threads(),
        )?;
        let persistent = temp.is_none();
        let fx = ClientEffects::new(&sim);
        let cheats = self.pending_cheats.take().unwrap_or(true);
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
            persistent,
            streamer,
            acc: 0.0,
            commands: vec![],
            use_edge: false,
            use_timer: 0,
            hotbar: None,
            fly_press: None,
            sneak_latched: false,
            in_flight: 0,
        });
        self.gui.stack.clear();
        Ok(())
    }

    fn open(&mut self, req: OpenRequest) -> Result<()> {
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
            OpenRequest::Quick => (
                launcher::play_options(
                    &self.launcher.config,
                    None,
                    (WorldType::OverworldDefault, crate::cli::random_seed()),
                ),
                Some(true),
            ),
        };
        let mut world = app::open_world(&opts, Some(&self.assets))?;
        if let Some(c) = creative {
            world.sim.player.creative = c;
            world.sim.player.flying = false;
        }
        self.cli = None;
        self.start_session(opts, world)
    }

    fn save_session(&mut self) -> Result<()> {
        if let Some(s) = &mut self.session {
            // Tile entities (machines, signs, chests) are saved with the chunks.
            s.sim.save_dirty_chunks().context("saving world")?;
        }
        Ok(())
    }

    fn quit_to_title(&mut self) {
        if let Err(e) = self.save_session() {
            self.gui.set_status(format!("save failed: {e:#}"));
        }
        self.session = None;
        if let Some(r) = &mut self.renderer {
            let _ = r.clear_world();
        }
        self.refresh_worlds();
        self.gui.stack = vec![Screen::Title];
    }

    fn set_grab(&mut self, grab: bool) {
        if grab == self.grabbed {
            return;
        }
        let Some(w) = &self.window else { return };
        if grab {
            let locked = w.set_cursor_grab(CursorGrabMode::Locked);
            if locked.is_err()
                && let Err(e) = w.set_cursor_grab(CursorGrabMode::Confined)
            {
                tracing::warn!("cursor grab unavailable: {e}");
            }
            w.set_cursor_visible(false);
        } else {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
            if let Some(r) = &self.renderer {
                let (width, height) = r.gpu.dimensions();
                let _ = w.set_cursor_position(winit::dpi::PhysicalPosition::new(
                    f64::from(width) / 2.0,
                    f64::from(height) / 2.0,
                ));
            }
        }
        self.grabbed = grab;
    }

    /// Close the container screen: crafting grid and cursor go back to the inventory.
    fn close_inventory(&mut self) {
        if let Some(s) = &mut self.session {
            s.sim.screen = None;
            menu::close(&mut self.gui.menu, &mut s.sim);
        }
        self.gui.menu.kind = MenuKind::Player;
    }

    /// Open a container screen of `kind`.
    fn open_menu(&mut self, kind: MenuKind) {
        if self.gui.top() == Some(&Screen::Inventory) {
            return;
        }
        self.gui.menu.kind = kind;
        self.gui.push(Screen::Inventory);
        if matches!(kind, MenuKind::Player | MenuKind::Creative)
            && let Some(s) = &self.session
        {
            self.gui
                .achievements
                .trigger(&s.sim.registry, Trigger::OpenInventory);
        }
    }

    fn sign_done(&mut self) {
        if let (Some(edit), Some(s)) = (self.gui.sign.take(), &mut self.session) {
            tiles::set_sign(&mut s.sim, edit.pos, edit.lines);
        }
    }

    /// Whether a text field has keyboard focus (bindings are suspended).
    fn typing(&self) -> bool {
        match self.gui.top() {
            Some(Screen::Chat | Screen::SignEdit | Screen::Create) => true,
            Some(Screen::Controls | Screen::Options) => {
                self.gui.options.rebinding.is_some() || self.gui.options.search_focus
            }
            Some(Screen::Inventory) => {
                self.gui.menu.kind == MenuKind::Creative && self.gui.creative.focus
            }
            _ => false,
        }
    }

    fn held(&self, action: &str) -> bool {
        let key = self.launcher.config.key_for(action);
        self.keys.iter().any(|k| format!("{k:?}") == key)
    }

    fn key(&mut self, code: KeyCode, pressed: bool, repeat: bool) {
        if pressed {
            self.keys.insert(code);
        } else {
            self.keys.remove(&code);
        }
        if !pressed {
            if format!("{code:?}") == self.launcher.config.key_for("fly")
                && let Some(s) = &mut self.session
                && let Some((t, wheeled)) = s.fly_press.take()
                && is_fly_tap(t.elapsed(), wheeled)
                && s.sim.player.creative
                && self.gui.in_game()
            {
                s.commands.push(InputCommand::ToggleNoclip);
            }
            return;
        }
        match code {
            KeyCode::Backspace => self.input.backspace = true,
            KeyCode::Enter | KeyCode::NumpadEnter => self.input.enter = true,
            KeyCode::Tab => self.input.tab = true,
            KeyCode::ArrowUp => self.input.key_up = true,
            KeyCode::ArrowDown => self.input.key_down = true,
            _ => {}
        }
        if repeat {
            return;
        }
        let name = format!("{code:?}");
        self.input.key = Some(name.clone());
        let in_game = self.gui.in_game() && self.session.is_some();
        if code == KeyCode::Escape {
            match self.gui.top().cloned() {
                Some(Screen::Title) | Some(Screen::Loading(_)) | Some(Screen::Death) => {}
                Some(Screen::Controls | Screen::Options)
                    if self.gui.options.rebinding.is_some() => {}
                Some(Screen::PhotoMode) => self.gui.stack.clear(),
                Some(Screen::Sleep) => {
                    self.queue(InputCommand::WakeUp);
                    self.gui.pop();
                }
                Some(Screen::Inventory) => {
                    self.gui.pop();
                    self.close_inventory();
                }
                Some(Screen::SignEdit) => {
                    self.sign_done();
                    self.gui.pop();
                }
                Some(_) => {
                    self.gui.pop();
                    if self.gui.stack.is_empty() && self.session.is_none() {
                        self.gui.push(Screen::Title);
                    }
                }
                None if self.session.is_some() => self.gui.push(Screen::Pause),
                None => {}
            }
            return;
        }
        if self.typing() {
            return;
        }
        if let Some(i) = match code {
            KeyCode::Digit1 => Some(0),
            KeyCode::Digit2 => Some(1),
            KeyCode::Digit3 => Some(2),
            KeyCode::Digit4 => Some(3),
            KeyCode::Digit5 => Some(4),
            KeyCode::Digit6 => Some(5),
            KeyCode::Digit7 => Some(6),
            KeyCode::Digit8 => Some(7),
            KeyCode::Digit9 => Some(8),
            _ => None,
        } {
            if in_game {
                self.select_hotbar(i);
            } else if self.gui.top() == Some(&Screen::Inventory) {
                self.input.hotbar_key = Some(i);
            }
        }
        let actions: Vec<&'static str> = crate::config::KEYBINDS
            .iter()
            .map(|(a, _, _)| *a)
            .filter(|a| self.launcher.config.key_for(a) == name)
            .collect();
        for action in actions {
            self.key_action(action, in_game);
        }
    }

    fn key_action(&mut self, action: &str, in_game: bool) {
        match action {
            "debug" => self.gui.show_f3 = !self.gui.show_f3,
            "fullscreen" => {
                self.fullscreen = !self.fullscreen;
                if let Some(w) = &self.window {
                    w.set_fullscreen(self.fullscreen.then_some(Fullscreen::Borderless(None)));
                }
            }
            "screenshot" => self.screenshot = true,
            // `KEY_IMMERSIVE_MODE`: off, hide the HUD, hide the HUD and the hand.
            "hide_hud" if self.session.is_some() => {
                let c = &mut self.launcher.config;
                c.immersive_mode = next_immersive_mode(c.immersive_mode);
                self.gui.hud_hidden = false;
            }
            "photo_mode" if in_game => self.gui.open_photo_mode(),
            "fly" if in_game => {
                if let Some(s) = &mut self.session {
                    s.fly_press = Some((Instant::now(), false));
                }
            }
            "hotbar_switch" if in_game => {
                let shift = self.keys.contains(&KeyCode::ShiftLeft)
                    || self.keys.contains(&KeyCode::ShiftRight);
                self.queue(hotbar_switch(shift));
            }
            "hotbar_left" | "hotbar_right" if in_game => {
                if let Some(s) = &self.session {
                    let cur = i32::from(s.hotbar.unwrap_or(s.sim.inventory.selected));
                    let d = if action == "hotbar_left" { -1 } else { 1 };
                    self.select_hotbar((cur + d).rem_euclid(9) as u8);
                }
            }
            "sneak" if in_game && self.launcher.config.toggle_sneaking => {
                if let Some(s) = &mut self.session {
                    s.sneak_latched = !s.sneak_latched;
                }
            }
            // `KEY_SHOW_RECIPE` / `KEY_SHOW_USAGE` over a container slot.
            "guidebook" | "show_usage"
                if self.gui.top() == Some(&Screen::Inventory) && self.gui.hover_item.is_some() =>
            {
                if let (Some(it), Some(s)) = (self.gui.hover_item, &self.session) {
                    let name = crate::gui::stack_name(&self.assets, it.id, it.meta);
                    let reg = s.sim.registry.clone();
                    self.gui
                        .guide_lookup(&reg, name, it.id, action == "show_usage");
                }
            }
            "perspective" if in_game => {
                if let Some(s) = &mut self.session {
                    s.fx.camera = s.fx.camera.next();
                }
            }
            "inventory" => {
                if self.gui.top() == Some(&Screen::Inventory) {
                    self.gui.pop();
                    self.close_inventory();
                } else if in_game {
                    let creative = self.session.as_ref().is_some_and(|s| s.sim.player.creative);
                    self.open_menu(if creative {
                        MenuKind::Creative
                    } else {
                        MenuKind::Player
                    });
                }
            }
            "drop" => {
                if in_game {
                    self.queue(InputCommand::DropItem);
                } else if self.gui.top() == Some(&Screen::Inventory) {
                    self.input.drop_key = true;
                }
            }
            "chat" | "command" | "guidebook" | "achievements" if in_game => {
                if let Some(screen) = screen_for_action(action) {
                    // The key's own character must not land in the chat line.
                    self.input.text.clear();
                    if action == "command" {
                        self.gui.chat.input = "/".into();
                    } else if action == "chat" {
                        self.gui.chat.input.clear();
                    }
                    if screen == Screen::Guidebook {
                        if let Some(s) = &self.session {
                            self.gui
                                .achievements
                                .trigger(&s.sim.registry, Trigger::OpenGuidebook);
                        }
                        self.gui.open_guidebook_cover();
                    } else {
                        self.gui.push(screen);
                    }
                }
            }
            "guidebook" | "achievements"
                if matches!(
                    self.gui.top(),
                    Some(Screen::Guidebook | Screen::Achievements)
                ) =>
            {
                if screen_for_action(action).as_ref() == self.gui.top() {
                    self.gui.pop();
                }
            }
            "gamemode" if in_game && self.session.as_ref().is_some_and(|s| s.cheats) => {
                self.queue(InputCommand::ToggleGamemode);
            }
            _ => {}
        }
    }

    /// Creative middle click: pick the targeted block into the hotbar.
    fn queue_pick_block(&mut self) {
        if let Some(s) = &mut self.session
            && s.sim.player.creative
            && let Some(hit) = s.sim.target()
        {
            let id = s.sim.world.block(hit.pos);
            s.commands.push(InputCommand::PickCreative(id));
        }
    }

    fn queue(&mut self, cmd: InputCommand) {
        if let Some(s) = &mut self.session {
            s.commands.push(cmd);
        }
    }

    fn select_hotbar(&mut self, i: u8) {
        if let Some(s) = &mut self.session {
            s.hotbar = Some(i);
            s.commands.push(InputCommand::SelectHotbar(i));
        }
    }

    fn tick(&mut self) -> Result<()> {
        let in_game = self.gui.in_game();
        let axis = |a: bool, b: bool| f32::from(u8::from(a)) - f32::from(u8::from(b));
        let (forward, strafe) = (
            axis(self.held("forward"), self.held("back")),
            axis(self.held("left"), self.held("right")),
        );
        let (jump, sprint) = (self.held("jump"), self.held("sprint"));
        let sneak = if self.launcher.config.toggle_sneaking {
            self.session.as_ref().is_some_and(|s| s.sneak_latched)
        } else {
            self.held("sneak")
        };
        let (lmb, rmb) = (self.lmb, self.rmb);
        let Some(s) = &mut self.session else {
            return Ok(());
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
            input.attack_held = lmb;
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
        let events = s.sim.step(input).context("simulation tick")?;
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
                    self.audio.play_event("portal.travel", 0.25, 1.0);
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
            let (pos, id, kind) = match *e {
                SimEvent::BlockBroken { pos, id } => (pos, id, BlockSoundKind::Break),
                SimEvent::BlockPlaced { pos, id } => (pos, id, BlockSoundKind::Place),
                SimEvent::Footstep { pos, id } => (pos, id, BlockSoundKind::Step),
                SimEvent::Pickup(stack) => {
                    let r = s.fx.particles.rng();
                    let pitch = ((r.next_float() - r.next_float()) * 0.7 + 1.0) * 2.0;
                    self.audio.play_event("random.pop", 0.2, pitch);
                    self.gui.achievements.trigger(&reg, Trigger::Pickup(stack));
                    continue;
                }
            };
            if let Some(step) = self.step_sounds.get(&id) {
                self.audio
                    .play_step_sound(step, kind, center(pos), listener);
            }
        }
        // Mining progress taps (`PlayerController` every 4 ticks).
        if let Some(m) = s.sim.mining
            && s.sim.ticks % 4 == 0
            && let Some(step) = self.step_sounds.get(&m.block)
        {
            self.audio
                .play_step_sound(step, BlockSoundKind::Hit, center(m.pos), listener);
        }
        for cue in s.fx.take_cues() {
            match cue.pos {
                Some(p) => self.audio.play_positional(
                    cue.key,
                    p.as_vec3().to_array(),
                    listener,
                    cue.volume,
                    cue.pitch,
                ),
                None => self.audio.play_event(cue.key, cue.volume, cue.pitch),
            }
        }
        // Doors, trapdoors, buttons, levers, chests... queued by this tick.
        for &(pos, key) in s.sim.interaction_sounds() {
            self.audio
                .play_positional(key, center(pos), listener, 1.0, 1.0);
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
                    .and_then(|s| tiles::sign(&s.sim, pos))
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

    fn poll_prepare(&mut self) {
        if self.preparing.as_ref().is_some_and(|h| h.is_finished()) {
            let h = self.preparing.take().unwrap();
            let msg = match h.join() {
                Ok(Ok(m)) => m,
                Ok(Err(e)) => format!("prepare failed: {e:#}"),
                Err(_) => "prepare panicked".into(),
            };
            self.info.cache =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root());
            self.gui.set_status(msg);
        }
    }

    fn apply(&mut self, actions: Vec<Action>, el: &ActiveEventLoop) -> Result<()> {
        for a in actions {
            match a {
                Action::OpenWorld(p) => {
                    self.gui.stack = vec![Screen::Loading("Loading world...".into())];
                    self.pending_open = Some((OpenRequest::Path(p, None), false));
                }
                Action::QuickOverworld => {
                    self.gui.stack = vec![Screen::Loading("Generating Quick Overworld...".into())];
                    self.pending_open = Some((OpenRequest::Quick, false));
                }
                Action::CreateWorld {
                    name,
                    seed,
                    world_type,
                    creative,
                    cheats,
                } => match self.launcher.create_world(&name, seed, world_type) {
                    Ok(w) => {
                        self.pending_cheats = Some(cheats);
                        self.gui.stack = vec![Screen::Loading(format!("Creating {}...", w.name))];
                        self.pending_open =
                            Some((OpenRequest::Path(w.path, Some(creative)), false));
                    }
                    Err(e) => self.gui.set_status(format!("{e:#}")),
                },
                Action::ImportPrism(i) => {
                    if let Some(p) = self.gui.prism.get(i).cloned() {
                        let base: String = p
                            .dir_name
                            .chars()
                            .filter(|c| !matches!(c, '/' | '\\') && !c.is_control())
                            .collect::<String>()
                            .trim_start_matches('.')
                            .to_string();
                        let base = if base.trim().is_empty() {
                            "Imported".to_string()
                        } else {
                            base
                        };
                        let mut name = base.clone();
                        let mut n = 2;
                        while self
                            .launcher
                            .worlds
                            .world_path(&name)
                            .is_ok_and(|p| p.exists())
                        {
                            name = format!("{base} ({n})");
                            n += 1;
                        }
                        match self.launcher.import_prism(&p.reference(), &name) {
                            Ok(w) => {
                                self.gui.set_status(format!(
                                    "Imported {} as {}",
                                    p.reference(),
                                    w.dir_name
                                ));
                                self.refresh_worlds();
                            }
                            Err(e) => self.gui.set_status(format!("import failed: {e:#}")),
                        }
                    }
                }
                Action::Prepare => {
                    if self.preparing.is_none() {
                        let force = self.info.cache.is_some();
                        self.gui.set_status("Preparing BTA 8.0.1 assets...");
                        self.preparing = Some(std::thread::spawn(move || {
                            let l = Launcher::open_default()?;
                            let outcome = l.prepare(force)?;
                            Ok(format!(
                                "{} (restart to use a rebuilt cache)",
                                launcher::format_prepare(&outcome)
                                    .lines()
                                    .next()
                                    .unwrap_or("prepared")
                            ))
                        }));
                    }
                }
                Action::Resume => self.gui.stack.clear(),
                Action::Respawn => self.queue(InputCommand::Respawn),
                Action::DeleteWorld(dir) => {
                    match self.launcher.worlds.delete_world(&dir) {
                        Ok(()) => self.gui.set_status(format!("Deleted {dir}")),
                        Err(e) => self.gui.set_status(format!("delete failed: {e:#}")),
                    }
                    self.refresh_worlds();
                }
                Action::SaveWorld => match self.save_session() {
                    Ok(()) if self.session.as_ref().is_some_and(|s| !s.persistent) => self
                        .gui
                        .set_status("Saved (quick worlds are temporary and discarded on quit)"),
                    Ok(()) => self.gui.set_status("World saved"),
                    Err(e) => self.gui.set_status(format!("{e:#}")),
                },
                Action::SaveQuit => self.quit_to_title(),
                Action::Quit => {
                    let _ = self.save_session();
                    el.exit();
                }
                Action::ConfigChanged { rebuild: _ } => {
                    if let Err(e) = self.launcher.save_config() {
                        self.gui.set_status(format!("saving options failed: {e:#}"));
                    }
                    let c = &self.launcher.config;
                    self.audio.set_master_volume(c.master_volume);
                    self.audio
                        .set_category_volume(Category::Music, c.music_volume);
                    self.audio
                        .set_category_volume(Category::Sound, c.sfx_volume);
                    self.render_distance = self.launcher.config.render_distance;
                    // Applied live: no renderer or surface rebuild.
                    self.apply_renderer_config();
                }
                Action::Menu(op) => {
                    if let Some(s) = &mut self.session {
                        let book = RecipeBook::shared(&s.sim.registry);
                        let events = menu::apply(&mut self.gui.menu, op, &mut s.sim, &book);
                        let reg = s.sim.registry.clone();
                        for e in events {
                            let t = match e {
                                menu::MenuEvent::Crafted(st) => Trigger::Crafted(st),
                                menu::MenuEvent::Smelted(st) => Trigger::Smelted(st),
                            };
                            self.gui.achievements.trigger(&reg, t);
                        }
                    }
                }
                Action::Chat(line) => self.chat(&line),
                Action::SignDone(pos, lines) => {
                    if let Some(s) = &mut self.session {
                        tiles::set_sign(&mut s.sim, pos, lines);
                    }
                }
                Action::CloseScreen => {
                    if self.gui.top() == Some(&Screen::Inventory) {
                        self.gui.pop();
                        self.close_inventory();
                    }
                }
                Action::OpenFolder(dir) => {
                    let _ = std::fs::create_dir_all(&dir);
                    open_external(dir.as_os_str());
                }
                Action::OpenUrl(url) => open_external(std::ffi::OsStr::new(&url)),
                Action::WakeUp => {
                    self.queue(InputCommand::WakeUp);
                    if self.gui.top() == Some(&Screen::Sleep) {
                        self.gui.pop();
                    }
                }
                Action::PhotoScreenshot => self.screenshot = true,
                Action::SetPaintingArt(i) => {
                    if let Some(s) = &mut self.session {
                        s.sim.set_painting_art(i);
                    }
                }
            }
        }
        Ok(())
    }

    /// Run a chat line: plain text is echoed, `/` commands go through `commands`.
    fn chat(&mut self, line: &str) {
        let Some(s) = &mut self.session else { return };
        let name = self.launcher.config.profile_name.clone();
        let cmd = line
            .strip_prefix('/')
            .and_then(|c| c.split_whitespace().next())
            .map(str::to_ascii_lowercase);
        if let Some(c) = &cmd
            && !s.cheats
            && !matches!(c.as_str(), "help" | "?" | "seed")
        {
            self.gui.chat_line("§cCheats are not enabled in this world");
            return;
        }
        let out = crate::commands::execute(line, &name, &mut s.sim);
        s.commands.extend(out.commands);
        for l in out.lines {
            self.gui.chat_line(l);
        }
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

    fn take_screenshot(&mut self, input: &bta_render::RenderFrameInput) -> Result<PathBuf> {
        let mut config = self.renderer_config();
        let (Some(r), Some(s)) = (&self.renderer, &mut self.session) else {
            anyhow::bail!("no world to capture");
        };
        let (w, h) = r.gpu.dimensions();
        config.width = w;
        config.height = h;
        let mut off = BtaRenderer::new_headless(self.assets.clone(), config)?;
        off.set_season(s.sim.seasons);
        off.flush_all_meshes(&mut s.sim.world, input.camera_pos)?;
        let extra = self.last_extra.clone().unwrap_or_default();
        let details = app::frame_details_for(
            &s.sim,
            self.render_distance,
            input.partial_tick,
            input.held_layer.is_some() && self.gui.shows_hand(),
            &extra,
        );
        off.set_extra_state(extra);
        off.render_frame_with_details(input, &details, &self.ui)?;
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let path = screenshot_dir().join(format!("bta-rust_{millis}.png"));
        std::fs::create_dir_all(screenshot_dir())?;
        off.capture_screenshot_png(&path)?;
        Ok(path)
    }

    fn frame(&mut self, el: &ActiveEventLoop) -> Result<()> {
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

        // Fixed 20 Hz simulation.
        let mut alpha = 1.0;
        let mut evicted_sections = Vec::new();
        if self.session.is_some() {
            if !self.gui.sim_paused() {
                let mut n = 0;
                self.session.as_mut().unwrap().acc += dt;
                while self.session.as_ref().unwrap().acc >= TICK {
                    self.tick()?;
                    let s = self.session.as_mut().unwrap();
                    s.acc -= TICK;
                    n += 1;
                    if n >= MAX_TICKS_PER_FRAME {
                        s.acc = 0.0;
                    }
                }
            }
            let rd = self.render_distance;
            let s = self.session.as_mut().unwrap();
            let st = s
                .streamer
                .update(&mut s.sim, rd, streaming::LIVE_INSERT_BUDGET)?;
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
        let mut input = bta_render::RenderFrameInput::default();
        let mut extra = None;
        let immersive = self.launcher.config.immersive_mode;
        let photo = self.gui.photo_active();
        let hud_visible = !self.gui.hud_hidden
            && immersive == 0
            && !photo
            && !matches!(
                self.gui.top(),
                Some(Screen::Title | Screen::Loading(_) | Screen::Worlds | Screen::Create)
            );
        // `KEY_ZOOM`: `getZoomedFOV` for the world; the held item is not drawn.
        let mut show_hand = self.gui.shows_hand()
            && !self.gui.hud_hidden
            && immersive < 2
            && !photo
            && zoom.shows_hand();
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
            let eye = interp + (s.sim.player.eye() - p) + crate::actors::mounted_eye_offset(&s.sim);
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
                crate::camera::camera_view(&s.sim.world, view, s.fx.camera)
            };
            renderer.sync_world(&mut s.sim.world, view.eye)?;
            show_hand &= !s.fx.camera.is_third_person();
            input = app::frame_input(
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
            let mut e = s.fx.render_state(
                &s.sim,
                alpha as f32,
                FrameOptions {
                    hud_visible,
                    vignette: self.launcher.config.vignette,
                    tick_animations: true,
                },
            );
            e.tile_entities = tiles::render(&s.sim, alpha as f32, open_chest);
            let cfg = &self.launcher.config;
            app::apply_display_settings(&mut e, cfg.brightness, cfg.gamma, cfg.colorblind);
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
            extra = Some(e);
        }
        let debug = {
            let f = self.frames.summary();
            let st = self.last_stats.as_ref();
            DebugInfo {
                fps: f.mean_fps,
                median_ms: f.median_ms,
                p95_ms: f.p95_ms,
                p99_ms: f.p99_ms,
                cpu_submit_ms: st.map_or(0.0, |s| s.cpu_submit_ms),
                rss_mib: if self.gui.show_f3 {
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
        let renderer = self.renderer.as_ref().unwrap();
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
        let renderer = self.renderer.as_mut().unwrap();
        if let Some(i) = self.gui.backdrop.filter(|i| self.backdrop != Some(*i)) {
            if let Err(e) = renderer.set_title_backdrop(i) {
                tracing::warn!("title backdrop {i}: {e:#}");
            }
            self.backdrop = Some(i);
        }
        let details = match (&self.session, &extra) {
            (Some(s), Some(e)) => {
                app::frame_details_for(&s.sim, self.render_distance, alpha as f32, show_hand, e)
            }
            _ => bta_render::FrameDetails {
                show_hand: false,
                ..Default::default()
            },
        };
        if let Some(e) = extra {
            self.last_extra = Some(e.clone());
            renderer.set_extra_state(e);
        }
        match renderer.render_frame_with_details(&input, &details, &self.ui) {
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
            match self.take_screenshot(&input) {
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
        S::Chest(p) | S::Furnace(p) if tiles::open_machine(sim, p).is_some() => {
            MenuKind::Machine(p, tiles::open_machine(sim, p).unwrap())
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
                    tiles::SIGN_POST_PAINTED
                } else {
                    tiles::SIGN_POST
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
                    tiles::SIGN_WALL_PAINTED
                } else {
                    tiles::SIGN_WALL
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

impl ApplicationHandler for LiveApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let res = self
            .cli
            .as_ref()
            .map_or(app::Resolution::default(), |o| o.resolution);
        let attrs = Window::default_attributes()
            .with_title("BTA-Rust - Better than Adventure! 8.0.1")
            .with_inner_size(PhysicalSize::new(res.width, res.height));
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.fatal = Some(anyhow::anyhow!("creating window: {e}"));
                el.exit();
                return;
            }
        };
        self.window = Some(window);
        if let Err(e) = self.ensure_renderer() {
            self.fatal = Some(e);
            el.exit();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if let Err(e) = self.save_session() {
                    tracing::error!("{e:#}");
                }
                el.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::Focused(f) => {
                self.focused = f;
                if !f {
                    self.keys.clear();
                    if self.gui.in_game() && self.session.is_some() {
                        self.gui.push(Screen::Pause);
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if pressed && let Some(t) = &event.text {
                    self.input.text.push_str(t);
                }
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key(code, pressed, event.repeat);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.mouse = [position.x as f32, position.y as f32];
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                let in_game = self.gui.in_game() && self.session.is_some();
                match button {
                    MouseButton::Left => {
                        self.input.down = pressed;
                        self.input.pressed |= pressed;
                        self.input.released |= !pressed;
                        self.lmb = pressed && in_game;
                    }
                    MouseButton::Middle => {
                        self.input.middle_pressed |= pressed;
                        if pressed && in_game {
                            self.queue_pick_block();
                        }
                    }
                    MouseButton::Right => {
                        self.input.right_pressed |= pressed;
                        self.input.right_down = pressed;
                        self.rmb = pressed && in_game;
                        if pressed
                            && in_game
                            && let Some(s) = &mut self.session
                        {
                            s.use_edge = true;
                            s.use_timer = USE_REPEAT_TICKS;
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
                };
                self.input.scroll += y;
                let ctrl = self.held("fly");
                if self.gui.in_game() && y != 0.0 && self.zoom.wheel(y) {
                    // Hold-C zoom consumes the wheel.
                } else if self.gui.in_game()
                    && y != 0.0
                    && let Some(s) = &mut self.session
                {
                    if ctrl && s.sim.player.creative {
                        // Ctrl + wheel: flight speed in 0.05 steps (0..5).
                        let v = wheel_flight_speed(s.sim.player.flight_speed, y);
                        s.commands.push(InputCommand::SetFlightSpeed(v));
                        if let Some((_, wheeled)) = &mut s.fly_press {
                            *wheeled = true;
                        }
                    } else {
                        let cur = s.hotbar.unwrap_or(s.sim.inventory.selected) as i32;
                        let next = (cur - y.signum() as i32).rem_euclid(9) as u8;
                        self.select_hotbar(next);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.frame(el) {
                    tracing::error!("{e:#}");
                    let _ = self.save_session();
                    self.fatal = Some(e);
                    el.exit();
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.grabbed
            && let Some(s) = &mut self.session
        {
            let sens = self.launcher.config.mouse_sensitivity * self.zoom.sensitivity();
            s.yaw = (s.yaw + delta.0 as f32 * sens).rem_euclid(360.0);
            s.pitch = (s.pitch + delta.1 as f32 * sens).clamp(-90.0, 90.0);
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Drop GPU resources before the window goes away.
        self.renderer = None;
    }
}

/// `KEY_FLY` released: a short tap toggles flight unless the wheel was used to
/// change the flight speed during the hold.
fn is_fly_tap(held: Duration, wheeled: bool) -> bool {
    !wheeled && held < FLY_TAP
}

/// `KEY_HOTBAR_SWITCH` (Tab): the next hotbar row, Shift+Tab the previous one.
fn hotbar_switch(shift: bool) -> InputCommand {
    InputCommand::CycleHotbarRow { reverse: shift }
}

/// Hand a folder or URL to the desktop (`xdg-open`), detached.
fn open_external(target: &std::ffi::OsStr) {
    if let Err(e) = std::process::Command::new("xdg-open")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        tracing::warn!("xdg-open {}: {e}", target.to_string_lossy());
    }
}

/// `KEY_IMMERSIVE_MODE` (`F1`): off -> hide the HUD -> hide the HUD and hand -> off.
pub fn next_immersive_mode(mode: u8) -> u8 {
    (mode + 1) % 3
}

/// Ctrl + wheel while creative-flying: the flight speed in `0.05` steps, `0..=5`.
pub fn wheel_flight_speed(speed: f32, scroll: f32) -> f32 {
    if scroll == 0.0 {
        return speed;
    }
    (speed + 0.05 * scroll.signum()).clamp(0.0, 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_go_to_data_dir() {
        assert!(screenshot_dir().ends_with("bta-rust/screenshots"));
    }

    #[test]
    fn f1_cycles_immersive_mode_and_hides_the_hud() {
        assert_eq!(next_immersive_mode(0), 1);
        assert_eq!(next_immersive_mode(1), 2);
        assert_eq!(next_immersive_mode(2), 0);
        // Default bind and the HUD rule (`immersive == 0` draws the HUD).
        let c = crate::config::GameConfig::default();
        assert_eq!(c.key_for("hide_hud"), "F1");
        assert_eq!(c.immersive_mode, 0);
    }

    #[test]
    fn ctrl_wheel_steps_flight_speed_by_0_05_within_0_to_5() {
        assert!((wheel_flight_speed(1.0, 1.0) - 1.05).abs() < 1e-6);
        assert!(
            (wheel_flight_speed(1.0, -3.0) - 0.95).abs() < 1e-6,
            "one step per read"
        );
        assert_eq!(wheel_flight_speed(1.0, 0.0), 1.0);
        assert_eq!(wheel_flight_speed(0.02, -1.0), 0.0);
        assert_eq!(wheel_flight_speed(4.99, 1.0), 5.0);
        let mut v = 0.0;
        for _ in 0..200 {
            v = wheel_flight_speed(v, 1.0);
        }
        assert_eq!(v, 5.0);
        // A Ctrl press that wheeled never toggles flight on release.
        assert!(!is_fly_tap(Duration::from_millis(50), true));
    }

    #[test]
    fn ctrl_tap_under_400ms_toggles_flight() {
        assert!(is_fly_tap(Duration::from_millis(120), false));
        assert!(is_fly_tap(Duration::from_millis(399), false));
        assert!(!is_fly_tap(Duration::from_millis(400), false));
        assert!(!is_fly_tap(Duration::from_millis(900), false));
        // Ctrl + wheel adjusted the flight speed: no toggle on release.
        assert!(!is_fly_tap(Duration::from_millis(100), true));
    }

    #[test]
    fn tab_cycles_hotbar_rows_like_java() {
        let mut sim = bta_world::Sim::new(bta_world::World::new(1, WorldType::Empty)).unwrap();
        sim.inventory.slots = [None; 36];
        sim.inventory.slots[9] = Some(bta_world::ItemStack::new(1, 1));
        let run = |sim: &mut bta_world::Sim, cmd| {
            sim.step(InputFrame {
                commands: vec![cmd],
                ..Default::default()
            })
            .unwrap();
        };
        let row =
            |sim: &bta_world::Sim| crate::gui::hotbar_selector_index(sim.inventory.hotbar_offset);
        assert_eq!(row(&sim), 3);
        for (shift, offset) in [(false, 9), (false, 18), (true, 9), (true, 0), (true, 27)] {
            run(&mut sim, hotbar_switch(shift));
            assert_eq!(sim.inventory.hotbar_offset, offset);
        }
        run(&mut sim, hotbar_switch(true));
        run(&mut sim, hotbar_switch(true));
        assert_eq!(sim.inventory.hotbar_offset, 9);
        assert_eq!(sim.inventory.hotbar()[0].map(|s| s.id), Some(1));
        assert_eq!(row(&sim), 0);
    }

    #[test]
    fn gui_open_request_shapes() {
        // Keep the GUI-facing helpers linked into tests.
        assert_eq!(
            crate::gui::short_world_type("minecraft:overworld.default"),
            "overworld.default"
        );
    }
}
