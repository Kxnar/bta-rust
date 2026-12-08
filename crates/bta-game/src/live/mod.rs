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
mod frame;
mod input;
mod session;

pub(crate) use input::hotbar_digit;

use crate::{
    app::{self, FrameWindow, OpenedWorld, PlayOptions},
    gui::{
        GuiState, Screen, SystemInfo, UiInput,
        achievements::{self, Achievements},
    },
    launcher::Launcher,
    present::zoom::Zoom,
};
use anyhow::{Context, Result};
use bta_assets::PreparedAssets;
use bta_audio::{AudioEngine, Category, MusicDirector};
use bta_render::{BtaRenderer, FrameStats, RendererConfig, UiDrawList};
use session::{OpenRequest, Session};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

/// Seconds per simulation tick (20 Hz).
const TICK: f64 = 0.05;

/// What the window shows first.
pub(crate) enum StartMode {
    Title,
    World(Box<PlayOptions>, Box<OpenedWorld>),
}

/// True when a graphical session looks available.
pub(crate) fn display_available() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some()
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
    last_extra: Option<app::SampledEffects>,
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
    zoom: Zoom,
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
    pub(super) fn apply_renderer_config(&mut self) {
        let mut config = self.renderer_config();
        if let Some(r) = &mut self.renderer {
            let (w, h) = r.gpu.dimensions();
            (config.width, config.height) = (w, h);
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
                self.mouse_button(button, state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } => self.mouse_wheel(delta),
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
        if let DeviceEvent::MouseMotion { delta } = event {
            self.mouse_motion(delta);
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
}
