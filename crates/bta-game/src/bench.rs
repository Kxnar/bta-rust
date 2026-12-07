//! `bench --sim-only`: chunk generation throughput and 20 Hz tick latency, no GPU.

use anyhow::Result;
use bta_world::{ChunkPos, InputFrame, Sim, World, WorldGenerator, WorldType};
use rayon::prelude::*;
use serde::Serialize;
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct SimBenchOptions {
    pub seed: i64,
    pub world_type: WorldType,
    /// Chunk radius of the generation square ((2r+1)^2 chunks).
    pub render_distance: u32,
    /// Simulation ticks to time.
    pub ticks: u32,
    /// Fly forward while ticking so new chunks stream in.
    pub flythrough: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Percentiles {
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

impl Percentiles {
    pub fn from_ms(mut samples: Vec<f64>) -> Self {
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
pub struct SimBenchReport {
    pub mode: &'static str,
    pub seed: i64,
    pub world_type: &'static str,
    pub render_distance: u32,
    pub chunks: usize,
    pub threads: usize,
    /// Base terrain only, one thread.
    pub generate_single_thread_chunks_per_sec: f64,
    /// Generate + decorate + light + insert through `World::ensure_chunks` (rayon).
    pub world_load_chunks_per_sec: f64,
    pub world_load_ms: f64,
    pub ticks: u32,
    pub tick_ms: Percentiles,
    /// Fraction of the 50 ms budget used by the mean tick.
    pub tick_budget_used: f64,
    pub loaded_chunks_after_ticks: usize,
}

pub fn run_sim_bench(opts: &SimBenchOptions) -> Result<SimBenchReport> {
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
    sim.player.creative = true;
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

/// Parallel generation helper used by tests: identical output regardless of threading.
pub fn generate_parallel(seed: i64, kind: WorldType, positions: &[ChunkPos]) -> Vec<[i16; 256]> {
    let g = WorldGenerator::new(seed, kind);
    positions
        .par_iter()
        .map(|p| g.generate(p.x, p.z).height_map)
        .collect()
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
    fn parallel_generation_is_deterministic() {
        let ps: Vec<_> = (0..4).map(|i| ChunkPos { x: i, z: -i }).collect();
        let a = generate_parallel(9, WorldType::OverworldDefault, &ps);
        let g = WorldGenerator::new(9, WorldType::OverworldDefault);
        for (h, p) in a.iter().zip(&ps) {
            assert_eq!(*h, g.generate(p.x, p.z).height_map);
        }
    }

    #[test]
    fn percentiles() {
        let p = Percentiles::from_ms((1..=100).map(f64::from).collect());
        assert_eq!(p.max, 100.0);
        assert_eq!(p.p50, 51.0);
        assert_eq!(p.mean, 50.5);
    }
}
