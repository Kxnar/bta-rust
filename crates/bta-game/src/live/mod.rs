//! Native windowed client (Wayland and X11 through `winit` 0.30).
//!
//! One [`LiveApp`] owns the window, the Vulkan renderer, audio, the GUI and the
//! active play [`Session`]. The simulation runs on a fixed 20 Hz accumulator;
//! rendering runs every frame with an interpolated camera position and immediate
//! mouse look.
//!
//! * [`session`]: opening, ticking, saving and closing a world.
//! * [`input`]: keyboard, mouse and keybind handling.
//! * [`actions`]: applying the [`Action`](crate::gui::Action)s the GUI returns.
//! * [`frame`]: per-frame simulation stepping, rendering, music and screenshots.

mod actions;
mod controllers;
mod diagnostics;
mod frame;
mod input;
mod packs;
mod panorama;
mod presence;
mod session;

pub(crate) use input::hotbar_digit;

use crate::{
    app::{self, FrameWindow, OpenedWorld, PlayOptions},
    gui::{
        GuiState, Screen, SystemInfo, TextEdit, UiInput,
        achievements::{self, Achievements},
    },
    launcher::Launcher,
    present::zoom::Zoom,
};
use anyhow::{Context, Result};
use bta_assets::PreparedAssets;
use bta_audio::{AudioEngine, MusicDirector};
use bta_render::{BtaRenderer, FrameStats, RendererConfig, UiDrawList};
use session::{ClosingSession, OpenRequest, Session};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{DeviceEvent, DeviceId, ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Fullscreen, Window, WindowId},
};

/// Seconds per simulation tick (20 Hz).
const TICK: f64 = 0.05;
const FOCUS_PAUSE_DELAY: Duration = Duration::from_millis(250);

/// What the window shows first.
pub(crate) enum StartMode {
    Title(Option<app::Resolution>),
    World(Box<PlayOptions>, Box<OpenedWorld>),
}

/// True when a graphical session looks available.
pub(crate) fn display_available() -> bool {
    cfg!(windows)
        || std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var_os("DISPLAY").is_some()
}

pub(crate) fn run_live(start: StartMode, assets: Arc<PreparedAssets>) -> Result<()> {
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
pub(crate) fn screenshot_dir() -> PathBuf {
    crate::config::data_dir().join("screenshots")
}

struct LiveApp {
    assets: Arc<PreparedAssets>,
    launcher: Launcher,
    cli: Option<PlayOptions>,
    render_distance: u32,
    window: Option<Arc<Window>>,
    renderer: Option<BtaRenderer>,
    active_asset_packs: Vec<String>,
    presence: presence::Presence,
    /// Title backdrop currently uploaded to the renderer.
    backdrop: Option<usize>,
    info: SystemInfo,
    audio: AudioEngine,
    /// Each block's `BlockSound` (step/break names, volume, pitch).
    step_sounds: HashMap<u16, bta_audio::BlockSound>,
    music: MusicDirector,
    music_acc: f64,
    credits_music: bool,
    pause_save: Option<(Instant, u32)>,
    last_extra: Option<app::SampledEffects>,
    start: Option<StartMode>,
    session: Option<Session>,
    closing_sessions: Vec<ClosingSession>,
    pending_open: Option<(OpenRequest, bool)>,
    gui: GuiState,
    input: UiInput,
    controllers: controllers::Controllers,
    ui: UiDrawList,
    keys: HashSet<KeyCode>,
    mouse_keys: [bool; 5],
    debug_pressed: bool,
    fullbright: bool,
    grabbed: bool,
    cursor_released: bool,
    /// `KEY_ZOOM` state (hold C).
    zoom: Zoom,
    focused: bool,
    last_focused_frame: Instant,
    screenshot: Option<panorama::Capture>,
    frames: FrameWindow,
    frame_log: diagnostics::FrameLog,
    frame_times: crate::present::debug::FrameTimes,
    cached_mem: (Option<Instant>, f64, f64),
    last_stats: Option<FrameStats>,
    last_frame: Instant,
    frame_errors: u32,
    preparing: Option<std::thread::JoinHandle<Result<String>>>,
    creating_gallery: Option<std::thread::JoinHandle<Result<OpenRequest>>>,
    fatal: Option<anyhow::Error>,
}

impl LiveApp {
    fn new(start: StartMode, assets: Arc<PreparedAssets>) -> Result<Self> {
        let mut launcher = Launcher::open_default()?;
        if !launcher.config.option_switch("start_in_fullscreen", true) {
            launcher.config.extra.insert("fullscreen".into(), 0.);
        }
        let cli = match &start {
            StartMode::World(o, _) => Some((**o).clone()),
            StartMode::Title(_) => None,
        };
        let render_distance = cli
            .as_ref()
            .map_or(launcher.config.render_distance, |o| o.render_distance);
        tracing::info!(
            direct_play = cli.is_some(),
            render_distance,
            packs = launcher.config.asset_packs.len(),
            "initializing client"
        );
        let audio = app::audio_engine(&assets, false, launcher.config.master_volume);
        app::apply_sound_volumes(&audio, &launcher.config);
        let step_sounds = assets
            .registry
            .block_properties
            .iter()
            .filter(|(_, p)| p.step_sound.is_some() || p.break_sound.is_some())
            .map(|(&id, p)| {
                let step = p.step_sound.clone().unwrap_or_default();
                let sound = bta_audio::BlockSound {
                    broken: p.break_sound.clone().unwrap_or_else(|| step.clone()),
                    step,
                    volume: p.sound_volume,
                    pitch: p.sound_pitch,
                };
                (id, sound)
            })
            .collect();
        let mut gui = GuiState::default();
        gui.achievements = Achievements::load(achievements::default_path());
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        if matches!(start, StartMode::Title(_)) {
            gui.push(Screen::Title);
        }
        let mut music = MusicDirector::new(seed);
        music.sync_sounds(&assets.sounds);
        let active_asset_packs = crate::packs::applied_names(&assets.cache_dir);
        Ok(Self {
            assets,
            active_asset_packs,
            presence: Default::default(),
            launcher,
            cli,
            render_distance,
            window: None,
            renderer: None,
            backdrop: None,
            info: SystemInfo::default(),
            audio,
            step_sounds,
            music,
            music_acc: 0.0,
            credits_music: false,
            pause_save: None,
            last_extra: None,
            start: Some(start),
            session: None,
            closing_sessions: Vec::new(),
            pending_open: None,
            gui,
            input: UiInput::default(),
            controllers: controllers::Controllers::new(),
            ui: UiDrawList::new(),
            keys: HashSet::new(),
            mouse_keys: [false; 5],
            debug_pressed: false,
            fullbright: false,
            grabbed: false,
            cursor_released: false,
            zoom: Default::default(),
            focused: true,
            last_focused_frame: Instant::now(),
            screenshot: None,
            frames: FrameWindow::new(240),
            frame_log: Default::default(),
            frame_times: Default::default(),
            cached_mem: (None, 0.0, 0.0),
            last_stats: None,
            last_frame: Instant::now(),
            frame_errors: 0,
            preparing: None,
            creating_gallery: None,
            fatal: None,
        })
    }

    pub(super) fn renderer_config(&self) -> RendererConfig {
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
                connected_glass: c.option_switch("connected_glass", false),
                biome_water: c.option_switch("biome_water", true),
                leaf_shadow: c.option_switch("leaf_shadow", true),
                leaves_quality: c.leaves_quality(),
            },
            gpu_culling: c.gpu_culling,
            frustum_culling: c.option_switch("frustum_culling", true),
            transparency_depth_check: c.option_switch("transparency_depth_check", true),
            aurora: c.option_switch("aurora", true),
            chunk_rebuilds_per_frame: 2
                + (10. * c.option_value("chunk_rebuilds", 0.4)).round() as usize,
            smooth_lighting: c.smooth_lighting,
            colorized_lightmap: c.colorized_lightmap,
            custom_lightmap: c.option_switch("custom_lightmap", true),
            fog: c.option_switch("fog", true),
            clouds: c.option_switch("clouds", true),
            cloud_distance_scale: 0.25
                + c.option_value("cloud_render_distance", 1.75 / 2.75) * 2.75,
            fancy_clouds: c.option_switch("cloud_quality", true),
            animate_textures: (2. * c.option_value("texture_animations", 1.)).round() > 0.,
            use_custom_animations: (2. * c.option_value("texture_animations", 1.)).round() == 2.
                && c.option_switch("custom_animations", true),
            cloud_height_offset: 128. * (c.option_value("cloud_height", 1. / 3.) * 1.5 - 0.5),
            render_scale: c.render_scale(),
            vsync: c.vsync || self.cli.as_ref().is_some_and(|o| o.vsync),
            font: c.font_choice(),
            ..Default::default()
        }
    }

    fn apply_fullscreen(&self) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Some(window) = &self.window else { return };
        let c = &self.launcher.config;
        let target = if !c.option_switch("fullscreen", false) {
            None
        } else {
            let wayland = window
                .window_handle()
                .is_ok_and(|h| matches!(h.as_raw(), RawWindowHandle::Wayland(_)));
            let monitor = window
                .current_monitor()
                .or_else(|| window.primary_monitor());
            let mode = if c.option_switch("borderless", true) || wayland {
                None
            } else {
                monitor.as_ref().and_then(|m| {
                    m.video_modes()
                        .filter(|v| v.size() == m.size())
                        .min_by_key(|v| {
                            v.refresh_rate_millihertz()
                                .abs_diff(m.refresh_rate_millihertz().unwrap_or(60_000))
                        })
                })
            };
            Some(mode.map_or(Fullscreen::Borderless(monitor), Fullscreen::Exclusive))
        };
        if window.fullscreen() != target {
            window.set_fullscreen(target);
        }
    }

    /// Push the current options (VSync, smooth lighting, colorized lightmap, greedy
    /// meshing, GPU culling, render distance) into the live renderer.
    pub(super) fn apply_renderer_config(&mut self) {
        let mut config = self.renderer_config();
        if let Some(r) = &mut self.renderer {
            let (w, h) = r.gpu.dimensions();
            (config.width, config.height) = (w, h);
            tracing::debug!(?config, frame_limit = ?self.launcher.config.frame_limit(), "renderer settings");
            r.update_config(config);
            self.info.gpu_culling = self.launcher.config.gpu_culling && r.gpu.supports_mdi;
        }
    }

    pub(super) fn ensure_renderer(&mut self) -> Result<()> {
        if self.renderer.is_some() {
            self.apply_renderer_config();
            return Ok(());
        }
        let window = self.window.clone().context("no window")?;
        let config = self.renderer_config();
        let start = Instant::now();
        tracing::debug!(?config, frame_limit = ?self.launcher.config.frame_limit(), "initializing renderer");
        let r = BtaRenderer::new_windowed(window, self.assets.clone(), config)
            .context("creating the Vulkan renderer")?;
        self.info = app::system_info(&r, self.launcher.config.gpu_culling);
        tracing::info!(
            elapsed_ms = app::ms_since(start),
            "renderer: {} ({:?}), MDI {}, GPU culling {}",
            self.info.gpu_name,
            r.adapter_info().backend,
            self.info.mdi,
            self.info.gpu_culling
        );
        self.renderer = Some(r);
        self.last_extra = None;
        self.backdrop = None;
        Ok(())
    }
}

impl ApplicationHandler for LiveApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let explicit_title_size = match self.start.as_ref() {
            Some(StartMode::Title(size)) => *size,
            _ => None,
        };
        let res = explicit_title_size
            .or_else(|| self.cli.as_ref().map(|options| options.resolution))
            .unwrap_or_else(|| self.launcher.config.window_resolution());
        let attrs = Window::default_attributes()
            .with_title("BTA-Rust - Better than Adventure! 8.0.1")
            .with_inner_size(LogicalSize::new(res.width, res.height));
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.fatal = Some(anyhow::anyhow!("creating window: {e}"));
                el.exit();
                return;
            }
        };
        self.window = Some(window);
        self.apply_fullscreen();
        if let Err(e) = self.ensure_renderer() {
            self.fatal = Some(e);
            el.exit();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                tracing::info!("window close requested");
                self.exit_app(el);
            }
            WindowEvent::Resized(size) => {
                tracing::debug!(width = size.width, height = size.height, "window resized");
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::Focused(f) => {
                tracing::debug!(focused = f, "window focus");
                self.focused = f;
                self.apply_master_volume();
                if !f {
                    self.keys.clear();
                    self.mouse_keys = [false; 5];
                    self.gui.slots.cancel_drag();
                    self.input.slot_modifiers = None;
                    self.input.slot_drag_start = None;
                    self.input.slot_drag_path.clear();
                    self.input.right_drag_start = None;
                    self.input.right_drag_path.clear();
                    self.debug_pressed = false;
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if pressed {
                    if matches!(
                        self.gui.top(),
                        Some(
                            Screen::Chat
                                | Screen::Create
                                | Screen::RenameWorld(_)
                                | Screen::LabelEditor
                                | Screen::Guidebook
                                | Screen::WandMobPicker
                                | Screen::NbtEditor
                        )
                    ) || self.gui.world_type_search()
                        || (self.gui.top() == Some(&Screen::Options)
                            && self.gui.options.search_focus)
                        || (self.gui.top() == Some(&Screen::Inventory)
                            && self.gui.menu.kind == crate::gui::menu::MenuKind::Creative)
                    {
                        let word = self.keys.contains(&KeyCode::ControlLeft)
                            || self.keys.contains(&KeyCode::ControlRight);
                        let field = self.gui.top() != Some(&Screen::Chat);
                        let reverse = self.keys.contains(&KeyCode::ShiftLeft)
                            || self.keys.contains(&KeyCode::ShiftRight);
                        let edit = match event.physical_key {
                            PhysicalKey::Code(KeyCode::Backspace) => {
                                Some(TextEdit::Backspace { word })
                            }
                            PhysicalKey::Code(KeyCode::Delete) => Some(TextEdit::Delete { word }),
                            PhysicalKey::Code(KeyCode::ArrowLeft) => Some(TextEdit::Move {
                                forward: false,
                                word,
                            }),
                            PhysicalKey::Code(KeyCode::ArrowRight) => Some(TextEdit::Move {
                                forward: true,
                                word,
                            }),
                            PhysicalKey::Code(KeyCode::Home) => Some(TextEdit::Home),
                            PhysicalKey::Code(KeyCode::End) => Some(TextEdit::End),
                            PhysicalKey::Code(KeyCode::KeyC) if word => Some(TextEdit::Copy),
                            PhysicalKey::Code(KeyCode::KeyV) if word => Some(TextEdit::Paste),
                            PhysicalKey::Code(KeyCode::ArrowUp) => Some(TextEdit::Older),
                            PhysicalKey::Code(KeyCode::ArrowDown) => Some(TextEdit::Newer),
                            PhysicalKey::Code(KeyCode::Tab) => Some(TextEdit::Complete { reverse }),
                            PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => {
                                Some(TextEdit::Submit)
                            }
                            _ if field && word => None,
                            _ => event
                                .text
                                .as_ref()
                                .map(|text| TextEdit::Text(text.to_string())),
                        };
                        self.input.text_edits.extend(edit);
                    } else if let Some(t) = &event.text {
                        self.input.text.push_str(t);
                    }
                }
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key(code, pressed, event.repeat);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.mouse = [position.x as f32, position.y as f32];
                if (self.input.down || self.input.right_down || self.input.middle_down)
                    && self.gui.top() == Some(&Screen::Inventory)
                {
                    self.input.slot_drag_path.push(self.input.mouse);
                }
                if self.input.right_down && self.activator_menu_open() {
                    self.input.right_drag_path.push(self.input.mouse);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.mouse_button(button, state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } => self.mouse_wheel(delta),
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.frame(el) {
                    tracing::error!(skipped = self.frame_errors, "fatal frame error: {e:#}");
                    self.fatal = Some(e);
                    self.exit_app(el);
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.mouse_motion(delta);
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(w) = &self.window else { return };
        let config = &self.launcher.config;
        let vsync = config.vsync || self.cli.as_ref().is_some_and(|o| o.vsync);
        if !vsync && let Some(fps) = config.frame_limit() {
            let deadline = self.last_frame + Duration::from_secs_f64(1. / f64::from(fps));
            if Instant::now() < deadline {
                el.set_control_flow(ControlFlow::WaitUntil(deadline));
                return;
            }
        }
        el.set_control_flow(ControlFlow::Poll);
        w.request_redraw();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Drop GPU resources before the window goes away, then wait for any
        // background world close saves to complete cleanly.
        self.renderer = None;
        self.wait_all_closing();
    }
}

impl Drop for LiveApp {
    fn drop(&mut self) {
        self.wait_all_closing();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::GameConfig,
        gui::Screen,
        launcher::{self, LauncherPaths},
        scenario::TempDir,
    };
    use bta_world::WorldType;

    #[test]
    fn screenshots_go_to_data_dir() {
        assert!(screenshot_dir().ends_with("bta-rust/screenshots"));
    }

    fn test_app(dir: &TempDir) -> LiveApp {
        let assets = Arc::new(PreparedAssets::load_default().expect("prepared BTA 8.0.1 cache"));
        let launcher = Launcher::open(LauncherPaths {
            config_file: dir.path().join("config/config.json"),
            saves_root: dir.path().join("saves"),
            cache_root: dir.path().join("cache"),
            prism_root: None,
            downloads_dir: None,
        })
        .unwrap();
        let audio = app::audio_engine(&assets, true, 0.0);
        let mut gui = GuiState::default();
        gui.push(Screen::Title);
        LiveApp {
            assets,
            launcher,
            cli: None,
            render_distance: 2,
            window: None,
            renderer: None,
            active_asset_packs: Vec::new(),
            presence: Default::default(),
            backdrop: None,
            info: SystemInfo::default(),
            audio,
            step_sounds: HashMap::new(),
            music: MusicDirector::new(1),
            music_acc: 0.0,
            credits_music: false,
            pause_save: None,
            last_extra: None,
            start: None,
            session: None,
            closing_sessions: Vec::new(),
            pending_open: None,
            gui,
            input: UiInput::default(),
            controllers: controllers::Controllers::new(),
            ui: UiDrawList::new(),
            keys: HashSet::new(),
            mouse_keys: [false; 5],
            debug_pressed: false,
            fullbright: false,
            grabbed: false,
            cursor_released: false,
            zoom: Default::default(),
            focused: true,
            last_focused_frame: Instant::now(),
            screenshot: None,
            frames: FrameWindow::new(8),
            frame_log: Default::default(),
            frame_times: Default::default(),
            cached_mem: (None, 0.0, 0.0),
            last_stats: None,
            last_frame: Instant::now(),
            frame_errors: 0,
            preparing: None,
            creating_gallery: None,
            fatal: None,
        }
    }

    fn seed_chat(app: &mut LiveApp) {
        app.gui.chat.push("Seed: -340815665818151030");
        app.gui.chat.push("<Player> hello");
        app.gui.chat.history.push("/seed".into());
        app.gui.chat.history.push("hello".into());
        app.gui.chat.input = "draft".into();
    }

    #[test]
    fn quit_to_title_clears_previous_world_chat() {
        let dir = TempDir::new("chat-quit").unwrap();
        let mut app = test_app(&dir);
        seed_chat(&mut app);
        app.gui.stack.clear();
        app.gui.push(Screen::Pause);
        app.quit_to_title();
        assert_eq!(app.gui.top(), Some(&Screen::Title));
        assert!(
            app.gui.chat.log.is_empty(),
            "title screen must drop the previous world's chat log"
        );
        assert!(
            app.gui.chat.history.is_empty(),
            "Java recreates PlayerLocal after leaving a world, so send history is empty"
        );
    }

    #[test]
    fn start_session_clears_previous_world_chat() {
        let dir = TempDir::new("chat-rejoin").unwrap();
        let mut app = test_app(&dir);
        seed_chat(&mut app);
        let mut opts = launcher::play_options(&GameConfig::default(), None, (WorldType::Flat, 1));
        opts.render_distance = 2;
        let world = app::open_world(&opts, Some(&app.assets)).unwrap();
        // No window: renderer setup fails after the session GUI reset.
        let _ = app.start_session(opts, world);
        assert!(
            app.gui.chat.log.is_empty(),
            "a new world session must start with an empty chat log"
        );
        assert!(
            app.gui.chat.history.is_empty(),
            "a new world session must start with empty send history"
        );
    }
}
