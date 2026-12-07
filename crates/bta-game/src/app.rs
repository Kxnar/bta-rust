//! Live and headless render runner: the single integration point for `bta-render`.
//!
//! Everything the renderer needs is resolved before [`run`] is called: a validated
//! [`PlayOptions`], the loaded [`PreparedAssets`], and an opened [`Sim`] (see
//! [`open_world`]). Wiring `bta-render` + `winit` means replacing the body of [`run`]
//! (and [`render_bench`]) without touching the CLI, config, scenario or world code:
//!
//! * live: build a `winit` event loop, create the renderer with
//!   `opts.resolution`/`opts.vsync`/`opts.force_software`, feed keyboard and mouse
//!   state into an [`bta_world::InputFrame`] queue (`bta_world::input::frame_queue`),
//!   and call `Sim::step` at 20 Hz while rendering interpolated frames;
//! * headless: render `opts.frames` offscreen frames from `opts.camera` and write
//!   `opts.screenshot` as PNG;
//! * scenario with screenshots: pass a hook to [`crate::scenario::run_scenario`]
//!   that renders `ScreenshotRequest::sim` and returns `Ok(true)`.

use crate::scenario::{ScenarioWorld, TempDir};
use anyhow::{Context, Result, bail};
use bta_assets::PreparedAssets;
use bta_world::{Sim, World, WorldType};
use std::{path::PathBuf, sync::Arc};
// Linked now so the dependency graph is already in place when the renderer lands.
use bta_render as _;

/// Start audio for a play session (`headless` gives a silent engine).
pub fn audio_engine(
    assets: &PreparedAssets,
    headless: bool,
    volume: f32,
) -> bta_audio::AudioEngine {
    let engine = bta_audio::AudioEngine::new(assets, headless);
    engine.set_master_volume(volume);
    engine
}

/// Camera override: position plus yaw/pitch in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl std::str::FromStr for Camera {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let parts: Vec<_> = s.split(',').map(str::trim).collect();
        let [x, y, z, yaw, pitch] = parts.as_slice() else {
            return Err("expected x,y,z,yaw,pitch".into());
        };
        let f = |v: &str| v.parse::<f64>().map_err(|e| format!("{v:?}: {e}"));
        let cam = Self {
            pos: [f(x)?, f(y)?, f(z)?],
            yaw: f(yaw)? as f32,
            pitch: f(pitch)? as f32,
        };
        if !cam.pos.iter().all(|v| v.is_finite()) || !cam.yaw.is_finite() || !cam.pitch.is_finite()
        {
            return Err("camera values must be finite".into());
        }
        Ok(cam)
    }
}

/// Window or offscreen target size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

impl Default for Resolution {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
        }
    }
}

impl std::str::FromStr for Resolution {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (w, h) = s
            .split_once(['x', 'X'])
            .ok_or_else(|| "expected WIDTHxHEIGHT, e.g. 1280x720".to_string())?;
        let parse = |v: &str| v.trim().parse::<u32>().map_err(|e| format!("{v:?}: {e}"));
        let r = Self {
            width: parse(w)?,
            height: parse(h)?,
        };
        if !(16..=16384).contains(&r.width) || !(16..=16384).contains(&r.height) {
            return Err("resolution must be between 16 and 16384 per side".into());
        }
        Ok(r)
    }
}

impl std::fmt::Display for Resolution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Fully resolved `play` request (CLI flags merged over [`crate::config::GameConfig`]).
#[derive(Clone, Debug)]
pub struct PlayOptions {
    /// Existing save directory, or `None` to use `generated`.
    pub world: Option<PathBuf>,
    pub generated: (WorldType, i64),
    pub render_distance: u32,
    pub vsync: bool,
    pub force_software: bool,
    pub resolution: Resolution,
    pub headless: bool,
    pub camera: Option<Camera>,
    pub screenshot: Option<PathBuf>,
    pub frames: Option<u32>,
    pub fov: f32,
    pub smooth_lighting: bool,
    pub greedy_meshing: bool,
    pub gpu_culling: bool,
    pub colorized_lightmap: bool,
    pub master_volume: f32,
    pub mouse_sensitivity: f32,
}

impl PlayOptions {
    pub fn scenario_world(&self) -> ScenarioWorld {
        match &self.world {
            Some(path) => ScenarioWorld::CopySave { path: path.clone() },
            None => ScenarioWorld::generated(self.generated.0, self.generated.1),
        }
    }
}

/// An opened world plus the temp directory backing it (for generated worlds).
pub struct OpenedWorld {
    pub sim: Sim,
    pub temp: Option<TempDir>,
}

/// Open the requested world for play. Existing saves are opened in place (this is a
/// real play session, unlike scenarios); generated worlds use a throwaway save.
pub fn open_world(opts: &PlayOptions, assets: Option<&PreparedAssets>) -> Result<OpenedWorld> {
    let (world, temp) = match &opts.world {
        Some(path) => (
            World::open_save_dir(path).with_context(|| format!("opening {}", path.display()))?,
            None,
        ),
        None => {
            let temp = TempDir::new("play")?;
            let (kind, seed) = opts.generated;
            let w = World::create_new(temp.path().join("world"), "Generated", seed, kind)?;
            (w, Some(temp))
        }
    };
    let sim = match assets {
        Some(a) => Sim::with_registry(world, Arc::new(a.registry.clone()))?,
        None => Sim::new(world)?,
    };
    Ok(OpenedWorld { sim, temp })
}

/// True once `bta-render` is wired in.
pub const RENDERER_AVAILABLE: bool = false;

/// Run the live window or headless renderer.
pub fn run(opts: &PlayOptions, _assets: &PreparedAssets, _world: OpenedWorld) -> Result<()> {
    bail!(
        "the {} renderer is not wired yet (waiting on feat/bta-render); \
         requested {} at {}, render distance {}. Use `play --scenario <file>` without \
         `--screenshot` or `play --headless --frames N` for simulation-only runs",
        if opts.headless { "headless" } else { "live" },
        if opts.headless {
            "offscreen frames"
        } else {
            "a window"
        },
        opts.resolution,
        opts.render_distance
    )
}

/// Parameters for the GPU benchmark.
#[derive(Clone, Debug)]
pub struct RenderBenchOptions {
    pub seed: i64,
    pub world_type: WorldType,
    pub render_distance: u32,
    pub frames: u32,
    pub resolution: Resolution,
    pub flythrough: bool,
}

/// Headless GPU benchmark (frame times, mesh throughput). Requires `bta-render`.
pub fn render_bench(opts: &RenderBenchOptions) -> Result<serde_json::Value> {
    bail!(
        "GPU bench needs bta-render (not wired yet); requested {} frames at {}, \
         render distance {}{}. Run `bench --sim-only` for generation and tick throughput",
        opts.frames,
        opts.resolution,
        opts.render_distance,
        if opts.flythrough { ", flythrough" } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_camera_and_resolution() {
        let c: Camera = "1.5,70,-3,90,-15.5".parse().unwrap();
        assert_eq!(c.pos, [1.5, 70.0, -3.0]);
        assert_eq!((c.yaw, c.pitch), (90.0, -15.5));
        assert!("1,2,3".parse::<Camera>().is_err());
        assert!("1,2,3,nan,0".parse::<Camera>().is_err());
        let r: Resolution = "1920x1080".parse().unwrap();
        assert_eq!((r.width, r.height), (1920, 1080));
        assert_eq!(r.to_string(), "1920x1080");
        assert!("1920".parse::<Resolution>().is_err());
        assert!("0x0".parse::<Resolution>().is_err());
    }
}
