//! `bta-rust bench`: the GPU benchmark (headless Vulkan, stationary or flying) and
//! `--sim-only` chunk generation throughput and 20 Hz tick latency.

use crate::{
    app::{self, Camera, FrameSummary, Resolution, ms_since, yes_no},
    headless::{ViewSettings, render_view},
    present::effects::ClientEffects,
    scenario::TempDir,
    streaming::{self, ChunkStreamer},
};
use anyhow::{Context, Result, ensure};
use bta_render::{BtaRenderer, RendererConfig};
use bta_world::{ChunkPos, InputFrame, Sim, World, WorldGenerator, WorldType};
use serde::Serialize;
use std::{sync::Arc, time::Instant};

#[derive(Clone, Debug)]
pub(crate) struct SimBenchOptions {
    pub(crate) seed: i64,
    pub(crate) world_type: WorldType,
    /// Chunk radius of the generation square ((2r+1)^2 chunks).
    pub(crate) render_distance: u32,
    /// Simulation ticks to time.
    pub(crate) ticks: u32,
    /// Fly forward while ticking so new chunks stream in.
    pub(crate) flythrough: bool,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Percentiles {
    pub(crate) mean: f64,
    pub(crate) p50: f64,
    pub(crate) p95: f64,
    pub(crate) p99: f64,
    pub(crate) max: f64,
}

impl Percentiles {
    pub(crate) fn from_ms(mut samples: Vec<f64>) -> Self {
        if samples.is_empty() {
            return Self {
                mean: 0.0,
                p50: 0.0,
                p95: 0.0,
                p99: 0.0,
                max: 0.0,
            };
        }
        samples.sort_by(f64::total_cmp);
        let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
        Self {
            mean: samples.iter().sum::<f64>() / samples.len() as f64,
            p50: at(0.5),
            p95: at(0.95),
            p99: at(0.99),
            max: *samples.last().unwrap(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SimBenchReport {
    pub(crate) mode: &'static str,
    pub(crate) seed: i64,
    pub(crate) world_type: &'static str,
    pub(crate) render_distance: u32,
    pub(crate) chunks: usize,
    pub(crate) threads: usize,
    /// Base terrain only, one thread.
    pub(crate) generate_single_thread_chunks_per_sec: f64,
    /// Generate + decorate + light + insert through `World::ensure_chunks` (rayon).
    pub(crate) world_load_chunks_per_sec: f64,
    pub(crate) world_load_ms: f64,
    pub(crate) ticks: u32,
    pub(crate) tick_ms: Percentiles,
    /// Fraction of the 50 ms budget used by the mean tick.
    pub(crate) tick_budget_used: f64,
    pub(crate) loaded_chunks_after_ticks: usize,
}

pub(crate) fn run_sim_bench(opts: &SimBenchOptions) -> Result<SimBenchReport> {
    let r = opts.render_distance as i32;
    let positions: Vec<ChunkPos> = (-r..=r)
        .flat_map(|z| (-r..=r).map(move |x| ChunkPos { x, z }))
        .collect();

    // Single-threaded base generation over a bounded sample (keeps large radii quick).
    let generator = WorldGenerator::new(opts.seed, opts.world_type);
    let sample = &positions[..positions.len().min(64)];
    let t = Instant::now();
    for p in sample {
        std::hint::black_box(generator.generate(p.x, p.z));
    }
    let single = sample.len() as f64 / t.elapsed().as_secs_f64();

    // Full parallel world load (no storage: nothing touches disk).
    let mut world = World::new(opts.seed, opts.world_type);
    let t = Instant::now();
    world.ensure_chunks(positions.iter().copied())?;
    let load = t.elapsed().as_secs_f64();

    let mut sim = Sim::new(world)?;
    sim.player.set_creative(true);
    sim.player.flying = opts.flythrough;
    let mut times = Vec::with_capacity(opts.ticks as usize);
    for i in 0..opts.ticks {
        let input = InputFrame {
            forward: if opts.flythrough { 1.0 } else { 0.0 },
            sprint: opts.flythrough,
            yaw: Some(if opts.flythrough { 45.0 } else { 0.0 }),
            // A small deterministic look sweep exercises the raycast.
            pitch: Some(((i % 40) as f32 - 20.0) * 2.0),
            ..Default::default()
        };
        let t = Instant::now();
        sim.step(input)?;
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let tick_ms = Percentiles::from_ms(times);
    Ok(SimBenchReport {
        mode: "sim-only",
        seed: opts.seed,
        world_type: opts.world_type.key(),
        render_distance: opts.render_distance,
        chunks: positions.len(),
        threads: rayon::current_num_threads(),
        generate_single_thread_chunks_per_sec: single,
        world_load_chunks_per_sec: positions.len() as f64 / load,
        world_load_ms: load * 1000.0,
        ticks: opts.ticks,
        tick_budget_used: tick_ms.mean / 50.0,
        tick_ms,
        loaded_chunks_after_ticks: sim.world.loaded_chunks().count(),
    })
}

/// Parameters for the GPU benchmark.
#[derive(Clone, Debug)]
pub(crate) struct RenderBenchOptions {
    pub(crate) seed: i64,
    pub(crate) world_type: WorldType,
    pub(crate) render_distance: u32,
    pub(crate) frames: u32,
    pub(crate) resolution: Resolution,
    pub(crate) flythrough: bool,
}

/// `bench` report.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct RenderBenchReport {
    pub(crate) mode: &'static str,
    pub(crate) seed: i64,
    pub(crate) world_type: &'static str,
    pub(crate) render_distance: u32,
    pub(crate) resolution: String,
    pub(crate) gpu_name: String,
    pub(crate) backend: String,
    pub(crate) driver: String,
    pub(crate) device_type: String,
    pub(crate) mdi: bool,
    pub(crate) mdi_count: bool,
    pub(crate) gpu_culling: bool,
    pub(crate) asset_load_ms: f64,
    pub(crate) renderer_init_ms: f64,
    pub(crate) warm_startup_ms: f64,
    pub(crate) chunks_initial: usize,
    pub(crate) chunk_load_ms: f64,
    pub(crate) mesh_ms: f64,
    pub(crate) world_ready_ms: f64,
    /// GPU-complete render time per frame (`FrameStats::frame_time_ms`).
    pub(crate) frame_ms: FrameSummary,
    /// Whole loop iteration: sim tick, streaming, mesh upload and render.
    pub(crate) loop_ms: FrameSummary,
    pub(crate) cpu_submit_ms_mean: f64,
    pub(crate) drawn_quads_mean: f64,
    pub(crate) drawn_quads_last: u32,
    pub(crate) drawn_sections_last: usize,
    pub(crate) resident_sections_last: usize,
    pub(crate) chunks_loaded_end: usize,
    pub(crate) chunks_streamed: usize,
    pub(crate) flythrough_blocks: f64,
    pub(crate) rss_steady_mib: f64,
    pub(crate) rss_peak_mib: f64,
}

impl RenderBenchReport {
    pub(crate) fn format_table(&self) -> String {
        let row = |name: &str, f: &FrameSummary| {
            format!(
                "  {name:<10} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>9.1} {:>9.1}\n",
                f.min_ms,
                f.mean_ms,
                f.median_ms,
                f.p95_ms,
                f.p99_ms,
                f.max_ms,
                f.mean_fps,
                f.low_1pct_fps
            )
        };
        let mut s = String::new();
        s.push_str(&format!(
            "bta-rust GPU bench ({}) - {} seed {} - render distance {} - {}\n",
            self.mode, self.world_type, self.seed, self.render_distance, self.resolution
        ));
        s.push_str(&format!(
            "  GPU        {} [{} / {} / {}]\n  features   MDI {} (count {}), compute culling {}\n",
            self.gpu_name,
            self.device_type,
            self.backend,
            self.driver,
            yes_no(self.mdi),
            yes_no(self.mdi_count),
            yes_no(self.gpu_culling)
        ));
        s.push_str(&format!(
            "  startup    {:.1} ms warm (assets {:.1} + renderer {:.1})\n",
            self.warm_startup_ms, self.asset_load_ms, self.renderer_init_ms
        ));
        s.push_str(&format!(
            "  world      {:.1} ms ready: {} chunks generated in {:.1} ms, meshed in {:.1} ms\n",
            self.world_ready_ms, self.chunks_initial, self.chunk_load_ms, self.mesh_ms
        ));
        s.push_str(&format!(
            "  {:<10} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>9} {:>9}\n",
            "ms", "min", "mean", "median", "p95", "p99", "max", "FPS", "1% low"
        ));
        s.push_str(&row("render", &self.frame_ms));
        s.push_str(&row("loop", &self.loop_ms));
        s.push_str(&format!(
            "  geometry   {:.0} quads mean ({} last), {} drawn / {} resident sections\n",
            self.drawn_quads_mean,
            self.drawn_quads_last,
            self.drawn_sections_last,
            self.resident_sections_last
        ));
        if self.mode == "gpu-flythrough" {
            s.push_str(&format!(
                "  streaming  {:.0} blocks flown, {} chunks streamed, {} loaded at end\n",
                self.flythrough_blocks, self.chunks_streamed, self.chunks_loaded_end
            ));
        }
        s.push_str(&format!(
            "  memory     RSS {:.0} MiB steady, {:.0} MiB peak (VmHWM)\n  cpu submit {:.2} ms mean",
            self.rss_steady_mib, self.rss_peak_mib, self.cpu_submit_ms_mean
        ));
        s
    }
}

/// Headless Vulkan GPU benchmark over a freshly generated world: prints the table
/// to stderr and returns the JSON report.
pub(crate) fn render_bench(opts: &RenderBenchOptions) -> Result<serde_json::Value> {
    let report = run_render_bench(opts)?;
    eprintln!("{}", report.format_table());
    Ok(serde_json::to_value(report)?)
}

fn run_render_bench(opts: &RenderBenchOptions) -> Result<RenderBenchReport> {
    ensure!(opts.frames > 0, "--frames must be positive");
    ensure!(
        crate::config::RENDER_DISTANCE_RANGE.contains(&opts.render_distance),
        "render distance must be in 4..=32"
    );
    let t = Instant::now();
    let assets = crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())?
        .context("GPU bench needs prepared assets; run `bta-rust prepare` first")?;
    let asset_load_ms = ms_since(t);
    let assets = Arc::new(assets);
    let t = Instant::now();
    let config = RendererConfig {
        width: opts.resolution.width,
        height: opts.resolution.height,
        view_distance: opts.render_distance as f32 * 16.0,
        ..Default::default()
    };
    let mut renderer = BtaRenderer::new_headless(assets.clone(), config)
        .context("creating headless Vulkan renderer")?;
    let renderer_init_ms = ms_since(t);
    let info = renderer.adapter_info().clone();

    let temp = TempDir::new("bench")?;
    let save = temp.path().join("world");
    let world = World::create_new(&save, "Bench", opts.seed, opts.world_type)?;
    let mut sim = Sim::with_registry(world, Arc::new(assets.registry.clone()))?;
    let surface = sim.player.position.y;
    app::apply_camera(
        &mut sim,
        Camera {
            pos: [0.5, surface + 24.0, 0.5],
            yaw: 45.0,
            pitch: 20.0,
        },
    );
    let t = Instant::now();
    let mut streamer =
        ChunkStreamer::new(&sim.world, Some(&save), ChunkStreamer::default_threads())?;
    streamer.flush(&mut sim, opts.render_distance)?;
    let chunks_initial = sim.world.loaded_chunks().count();
    let chunk_load_ms = ms_since(t);
    let tm = Instant::now();
    renderer.set_season(sim.seasons);
    renderer.flush_all_meshes(&mut sim.world, sim.player.eye())?;
    let mesh_ms = ms_since(tm);
    let world_ready_ms = ms_since(t);
    let streamed_before = streamer.total_inserted;

    let start = sim.player.position;
    let mut frame_ms = Vec::with_capacity(opts.frames as usize);
    let mut loop_ms = Vec::with_capacity(opts.frames as usize);
    let mut submit = 0.0;
    let mut quads = 0.0;
    let mut last = None;
    let mut fx = ClientEffects::new(&sim);
    for _ in 0..opts.frames {
        let t = Instant::now();
        if opts.flythrough {
            sim.step(InputFrame {
                forward: 1.0,
                sprint: true,
                yaw: Some(45.0),
                pitch: Some(20.0),
                ..Default::default()
            })?;
            let st = streamer.update(
                &mut sim,
                opts.render_distance,
                streaming::LIVE_INSERT_BUDGET,
            )?;
            if !st.unloaded_sections.is_empty() {
                renderer.evict_sections(&st.unloaded_sections);
            }
            renderer.set_season(sim.seasons);
            renderer.sync_world(&mut sim.world, sim.player.eye())?;
        }
        if opts.flythrough {
            fx.tick(&sim, &[]);
        }
        let stats = render_view(
            &mut renderer,
            &assets,
            &sim,
            &mut fx,
            ViewSettings {
                fov: 70.0,
                render_distance: opts.render_distance,
                show_hand: false,
            },
            None,
            (0.5, 0.5),
        )?;
        loop_ms.push(ms_since(t));
        frame_ms.push(stats.frame_time_ms);
        submit += stats.cpu_submit_ms;
        quads += f64::from(stats.drawn_quads);
        last = Some(stats);
    }
    let last = last.expect("frames > 0");
    let n = f64::from(opts.frames);
    Ok(RenderBenchReport {
        mode: if opts.flythrough {
            "gpu-flythrough"
        } else {
            "gpu-stationary"
        },
        seed: opts.seed,
        world_type: opts.world_type.key(),
        render_distance: opts.render_distance,
        resolution: opts.resolution.to_string(),
        gpu_name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        driver: format!("{} {}", info.driver, info.driver_info),
        device_type: format!("{:?}", info.device_type),
        mdi: renderer.gpu.supports_mdi,
        mdi_count: renderer.gpu.supports_mdi_count,
        gpu_culling: last.using_gpu_culling,
        asset_load_ms,
        renderer_init_ms,
        warm_startup_ms: asset_load_ms + renderer_init_ms,
        chunks_initial,
        chunk_load_ms,
        mesh_ms,
        world_ready_ms,
        frame_ms: FrameSummary::from_ms(&frame_ms),
        loop_ms: FrameSummary::from_ms(&loop_ms),
        cpu_submit_ms_mean: submit / n,
        drawn_quads_mean: quads / n,
        drawn_quads_last: last.drawn_quads,
        drawn_sections_last: last.drawn_sections,
        resident_sections_last: last.resident_sections,
        chunks_loaded_end: sim.world.loaded_chunks().count(),
        chunks_streamed: streamer.total_inserted - streamed_before,
        flythrough_blocks: (sim.player.position - start).length(),
        rss_steady_mib: app::rss_mib(),
        rss_peak_mib: app::peak_rss_mib(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_bench_runs_small() {
        let report = run_sim_bench(&SimBenchOptions {
            seed: 1,
            world_type: WorldType::Flat,
            render_distance: 1,
            ticks: 10,
            flythrough: true,
        })
        .unwrap();
        assert_eq!(report.chunks, 9);
        assert_eq!(report.ticks, 10);
        assert!(report.world_load_chunks_per_sec > 0.0);
        assert!(report.loaded_chunks_after_ticks >= 9);
    }

    #[test]
    fn percentiles() {
        let p = Percentiles::from_ms((1..=100).map(f64::from).collect());
        assert_eq!(p.max, 100.0);
        assert_eq!(p.p50, 51.0);
        assert_eq!(p.mean, 50.5);
    }
}
