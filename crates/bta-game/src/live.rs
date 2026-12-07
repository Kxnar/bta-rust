//! Native windowed client (Wayland/Hyprland and X11 through `winit` 0.30).
//!
//! One [`LiveApp`] owns the window, the Vulkan renderer, audio, the GUI and the
//! active play session. Simulation runs on a fixed 20 Hz accumulator; rendering runs
//! every frame with interpolated camera position and immediate mouse look.

use crate::{
    app::{self, FrameWindow, OpenedWorld, PlayOptions},
    gui::{Action, DebugInfo, GuiContext, GuiState, InvTab, Screen, SystemInfo, UiInput},
    launcher::{self, Launcher},
    streaming::{self, ChunkStreamer},
};
use anyhow::{Context, Result};
use bta_assets::PreparedAssets;
use bta_audio::AudioEngine;
use bta_render::{BtaRenderer, FrameStats, RendererConfig, UiDrawList};
use bta_world::{InputCommand, InputFrame, SimEvent, WorldType};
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
const DOUBLE_TAP: Duration = Duration::from_millis(300);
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
    last_space: Option<Instant>,
    in_flight: usize,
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
    materials: HashMap<u16, String>,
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
        let materials = assets
            .registry
            .blocks
            .iter()
            .map(|b| (b.id, b.material.clone()))
            .collect();
        let mut gui = GuiState::default();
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
            materials,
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
            sim,
            temp,
            save_root,
        } = world;
        let streamer = ChunkStreamer::new(
            &sim.world,
            Some(&save_root),
            ChunkStreamer::default_threads(),
        )?;
        let persistent = temp.is_none();
        self.session = Some(Session {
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
            last_space: None,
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

    fn close_inventory(&mut self) {
        if let Some(s) = &mut self.session {
            s.sim.screen = None;
        }
    }

    fn key(&mut self, code: KeyCode, pressed: bool, repeat: bool) {
        if pressed {
            self.keys.insert(code);
        } else {
            self.keys.remove(&code);
        }
        if !pressed {
            return;
        }
        match code {
            KeyCode::Backspace => self.input.backspace = true,
            KeyCode::Enter | KeyCode::NumpadEnter => self.input.enter = true,
            KeyCode::Tab => self.input.tab = true,
            _ => {}
        }
        if repeat {
            return;
        }
        let in_game = self.gui.in_game() && self.session.is_some();
        match code {
            KeyCode::F3 => self.gui.show_f3 = !self.gui.show_f3,
            KeyCode::F11 => {
                self.fullscreen = !self.fullscreen;
                if let Some(w) = &self.window {
                    w.set_fullscreen(self.fullscreen.then_some(Fullscreen::Borderless(None)));
                }
            }
            KeyCode::F2 => self.screenshot = true,
            KeyCode::Escape => match self.gui.top().cloned() {
                Some(Screen::Title) | Some(Screen::Loading(_)) | Some(Screen::Death) => {}
                Some(Screen::Inventory) => {
                    self.gui.pop();
                    self.close_inventory();
                }
                Some(_) => {
                    self.gui.pop();
                    if self.gui.stack.is_empty() && self.session.is_none() {
                        self.gui.push(Screen::Title);
                    }
                }
                None if self.session.is_some() => self.gui.push(Screen::Pause),
                None => {}
            },
            KeyCode::KeyE => {
                if self.gui.top() == Some(&Screen::Inventory) {
                    self.gui.pop();
                    self.close_inventory();
                } else if in_game {
                    self.gui.tab = InvTab::Inventory;
                    self.gui.push(Screen::Inventory);
                }
            }
            _ if !in_game => {}
            KeyCode::KeyG => self.queue(InputCommand::ToggleGamemode),
            KeyCode::KeyQ => self.queue(InputCommand::DropItem),
            KeyCode::Space => {
                if let Some(s) = &mut self.session {
                    let now = Instant::now();
                    if s.sim.player.creative && s.last_space.is_some_and(|t| now - t < DOUBLE_TAP) {
                        s.commands.push(InputCommand::ToggleFly);
                        s.last_space = None;
                    } else {
                        s.last_space = Some(now);
                    }
                }
            }
            KeyCode::Digit1
            | KeyCode::Digit2
            | KeyCode::Digit3
            | KeyCode::Digit4
            | KeyCode::Digit5
            | KeyCode::Digit6
            | KeyCode::Digit7
            | KeyCode::Digit8
            | KeyCode::Digit9 => {
                let i = code as u32 - KeyCode::Digit1 as u32;
                self.select_hotbar(i as u8);
            }
            _ => {}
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
        let k = |c| self.keys.contains(&c);
        let axis = |a: bool, b: bool| f32::from(u8::from(a)) - f32::from(u8::from(b));
        let (forward, strafe) = (
            axis(k(KeyCode::KeyW), k(KeyCode::KeyS)),
            axis(k(KeyCode::KeyA), k(KeyCode::KeyD)),
        );
        let (jump, sneak, sprint) = (
            k(KeyCode::Space),
            k(KeyCode::ShiftLeft),
            k(KeyCode::ControlLeft),
        );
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
        s.prev_pos = s.sim.player.position;
        let events = s.sim.step(input).context("simulation tick")?;
        s.hotbar = None;
        let eye = s.sim.player.eye();
        let listener = eye.as_vec3().to_array();
        let center =
            |p: bta_world::BlockPos| [p.x as f32 + 0.5, p.y as f32 + 0.5, p.z as f32 + 0.5];
        for e in events {
            match e {
                SimEvent::BlockBroken { pos, id } => {
                    if let Some(m) = self.materials.get(&id) {
                        self.audio
                            .play_block_sound(m, true, Some(center(pos)), listener);
                    }
                }
                SimEvent::BlockPlaced { pos, id } => {
                    if let Some(m) = self.materials.get(&id) {
                        self.audio
                            .play_block_sound(m, true, Some(center(pos)), listener);
                    }
                }
                SimEvent::Footstep { pos, id } => {
                    if let Some(m) = self.materials.get(&id) {
                        self.audio
                            .play_block_sound(m, false, Some(center(pos)), listener);
                    }
                }
                SimEvent::Pickup(_) => self.audio.play_event("random.pop", 0.2, 1.4),
            }
        }
        // Doors, trapdoors, buttons, levers, chests... queued by this tick.
        for &(pos, key) in s.sim.interaction_sounds() {
            self.audio
                .play_positional(key, center(pos), listener, 1.0, 1.0);
        }
        // Death opens the game-over screen; a respawn closes it again.
        let dead = s.sim.player.dead;
        if dead && self.gui.top() != Some(&Screen::Death) {
            if self.gui.top() == Some(&Screen::Inventory) {
                self.gui.pop();
                s.sim.screen = None;
            }
            self.gui.push(Screen::Death);
        } else if !dead && self.gui.top() == Some(&Screen::Death) {
            self.gui.pop();
        }
        // Using a workbench/chest/furnace opens the inventory screen.
        if s.sim.screen.is_some() && self.gui.in_game() {
            self.gui.tab = match s.sim.screen {
                Some(bta_world::sim::Screen::Workbench(_)) => InvTab::Crafting,
                _ => InvTab::Inventory,
            };
            self.gui.push(Screen::Inventory);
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
                } => match self.launcher.create_world(&name, seed, world_type) {
                    Ok(w) => {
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
                    self.audio
                        .set_master_volume(self.launcher.config.master_volume);
                    self.render_distance = self.launcher.config.render_distance;
                    // Applied live: no renderer or surface rebuild.
                    self.apply_renderer_config();
                }
                Action::Craft(name) => self.queue(InputCommand::Craft(name)),
                Action::PickCreative(id) => self.queue(InputCommand::PickCreative(id)),
                Action::SwapSlots(a, b) => {
                    if let Some(s) = &mut self.session {
                        s.sim.inventory.slots.swap(a, b);
                    }
                }
                Action::CloseScreen => {
                    if self.gui.top() == Some(&Screen::Inventory) {
                        self.gui.pop();
                        self.close_inventory();
                    }
                }
            }
        }
        Ok(())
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
        let details = app::frame_details(
            &s.sim,
            self.render_distance,
            input.partial_tick,
            self.gui.shows_hand(),
        );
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

        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        if !evicted_sections.is_empty() {
            renderer.evict_sections(&evicted_sections);
        }
        let (w, h) = renderer.gpu.dimensions();
        let fov = self.launcher.config.fov;
        let mut input = bta_render::RenderFrameInput::default();
        if let Some(s) = &mut self.session {
            let p = s.sim.player.position;
            let interp = if p.distance(s.prev_pos) > 8.0 {
                p
            } else {
                s.prev_pos.lerp(p, alpha)
            };
            let eye = interp + (s.sim.player.eye() - p);
            renderer.set_season(s.sim.seasons);
            renderer.sync_world(&mut s.sim.world, eye)?;
            let view = app::View {
                eye,
                yaw: s.yaw,
                pitch: s.pitch,
            };
            input = app::frame_input(
                &s.sim,
                view,
                fov,
                alpha as f32,
                |id| renderer.item_icon_layer(id),
                self.gui.shows_hand(),
            );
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
        let icon = |id| renderer.item_icon_layer(id);
        let measure = |t: &str| renderer.measure_text(t, 1.0);
        let mut config = self.launcher.config.clone();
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
        let details = match &self.session {
            Some(s) => app::frame_details(
                &s.sim,
                self.render_distance,
                alpha as f32,
                self.gui.shows_hand(),
            ),
            None => bta_render::FrameDetails {
                show_hand: false,
                ..Default::default()
            },
        };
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
        if std::mem::take(&mut self.screenshot) {
            match self.take_screenshot(&input) {
                Ok(p) => self
                    .gui
                    .set_status(format!("Saved screenshot {}", p.display())),
                Err(e) => self.gui.set_status(format!("screenshot failed: {e:#}")),
            }
        }
        self.apply(actions, el)
    }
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
                    MouseButton::Right => {
                        self.input.right_pressed |= pressed;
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
                if self.gui.in_game()
                    && y != 0.0
                    && let Some(s) = &self.session
                {
                    let cur = s.hotbar.unwrap_or(s.sim.inventory.selected) as i32;
                    let next = (cur - y.signum() as i32).rem_euclid(9) as u8;
                    self.select_hotbar(next);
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
            let sens = self.launcher.config.mouse_sensitivity;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_go_to_data_dir() {
        assert!(screenshot_dir().ends_with("bta-rust/screenshots"));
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
