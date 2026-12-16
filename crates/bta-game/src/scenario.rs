//! Deterministic scripted input and replay.
//!
//! A [`Scenario`] is plain JSON: a world source, an optional initial player, and a list
//! of steps that drive [`Sim::step`] one 50 ms tick at a time. Worlds always live in a
//! private temporary save (generated fresh, or copied from `copy_save`), so a scenario
//! never mutates an original world. Screenshot steps call a hook so a renderer can be
//! attached (see `crate::headless::run_rendered_scenario`); without one they record a
//! state checkpoint.
//!
//! ```json
//! {
//!   "name": "example",
//!   "world": { "kind": "flat", "seed": 1 },
//!   "initial_player": { "pos": [0.5, 7.0, 0.5], "yaw": 0.0, "pitch": 0.0, "creative": true },
//!   "steps": [
//!     { "tick": { "count": 20, "input": { "forward": 1.0 } } },
//!     { "command": { "pick_creative": 10 } },
//!     { "assert": { "block_at": { "pos": [0, 6, 0], "block_id": 200 } } },
//!     "save_and_reopen"
//!   ]
//! }
//! ```

use anyhow::{Context, Result, bail, ensure};
use bta_assets::PreparedAssets;
use bta_world::{BlockPos, InputCommand, InputFrame, Sim, World, WorldType, sim::TICKS_PER_SECOND};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Scenario {
    pub(crate) name: String,
    pub(crate) world: ScenarioWorld,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) initial_player: Option<InitialPlayer>,
    #[serde(default)]
    pub(crate) steps: Vec<ScenarioStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ScenarioWorld {
    Flat {
        seed: i64,
    },
    Overworld {
        seed: i64,
    },
    Extended {
        seed: i64,
    },
    Preset {
        world_type: String,
        seed: i64,
    },
    /// Copied to a temporary directory first; the original is never opened for writing.
    CopySave {
        path: PathBuf,
    },
}

impl ScenarioWorld {
    pub(crate) fn generated(kind: WorldType, seed: i64) -> Self {
        match kind {
            WorldType::Flat => Self::Flat { seed },
            WorldType::OverworldDefault => Self::Overworld { seed },
            WorldType::OverworldExtended => Self::Extended { seed },
            preset => Self::Preset {
                world_type: preset.key().to_owned(),
                seed,
            },
        }
    }
    fn describe(&self) -> String {
        match self {
            Self::Flat { seed } => format!("flat seed {seed}"),
            Self::Overworld { seed } => format!("overworld seed {seed}"),
            Self::Extended { seed } => format!("extended seed {seed}"),
            Self::Preset { world_type, seed } => format!("{world_type} seed {seed}"),
            Self::CopySave { path } => format!("copy of {}", path.display()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct InitialPlayer {
    pub(crate) pos: [f64; 3],
    #[serde(default)]
    pub(crate) yaw: f32,
    #[serde(default)]
    pub(crate) pitch: f32,
    #[serde(default)]
    pub(crate) creative: bool,
    #[serde(default)]
    pub(crate) flying: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScenarioStep {
    /// Run `count` ticks with `input`. Commands inside `input` apply on the first tick only.
    Tick {
        count: u32,
        #[serde(default)]
        input: InputFrame,
    },
    /// One tick carrying a single command and otherwise idle input.
    Command(InputCommand),
    /// Run a simulation command in the private world and check its reply.
    GameCommand {
        line: String,
        expect: String,
    },
    /// Press a physical hotbar digit using the live keyboard mapping.
    KeyPress(String),
    /// Renderer hook; in sim-only mode a state checkpoint is recorded instead.
    Screenshot {
        name: String,
        path: String,
    },
    Assert(ScenarioAssertion),
    /// Save dirty chunks and the player, drop the world, and reopen it from disk.
    SaveAndReopen,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScenarioAssertion {
    PlayerNear {
        pos: [f64; 3],
        tolerance: f64,
    },
    BlockAt {
        pos: [i32; 3],
        block_id: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<u8>,
    },
    LightAt {
        pos: [i32; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_sky: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_block: Option<u8>,
    },
    InventoryContains {
        item_id: u16,
        min_count: u16,
    },
    LoadedChunksAtLeast(usize),
}

impl Scenario {
    pub(crate) fn from_json(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }

    /// Load a scenario file. A relative `copy_save` path resolves against the file's directory.
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading scenario {}", path.display()))?;
        let mut s = Self::from_json(&text)
            .with_context(|| format!("parsing scenario {}", path.display()))?;
        if let ScenarioWorld::CopySave { path: save } = &mut s.world
            && save.is_relative()
            && let Some(dir) = path.parent()
        {
            *save = dir.join(&*save);
        }
        Ok(s)
    }
}

/// What a screenshot hook receives. A renderer may load chunks around the player
/// through `sim` and reports back where it wrote the image and how long it took.
pub(crate) struct ScreenshotRequest<'a> {
    pub(crate) name: &'a str,
    pub(crate) path: &'a str,
    pub(crate) sim: &'a mut Sim,
    /// Set by the hook: GPU frame time of the captured frame.
    pub(crate) frame_ms: Option<f64>,
    /// Set by the hook: the file actually written (defaults to `path`).
    pub(crate) output: Option<String>,
}

/// Screenshot hook. Return `Ok(true)` when an image was written, `Ok(false)` when
/// no renderer is attached (the runner then records only a checkpoint).
pub(crate) type ScreenshotHook<'a> = dyn FnMut(&mut ScreenshotRequest<'_>) -> Result<bool> + 'a;

/// A hook for sim-only runs.
pub(crate) fn no_renderer(_: &mut ScreenshotRequest<'_>) -> Result<bool> {
    Ok(false)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Checkpoint {
    pub(crate) tick: u64,
    pub(crate) player_pos: [f64; 3],
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) loaded_chunks: usize,
    pub(crate) world_time: i64,
}

impl Checkpoint {
    fn capture(sim: &Sim) -> Self {
        Self {
            tick: sim.ticks,
            player_pos: sim.player.position.to_array(),
            yaw: sim.player.yaw,
            pitch: sim.player.pitch,
            loaded_chunks: sim.world.loaded_chunks().count(),
            world_time: sim.seasons.time,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct AssertionResult {
    pub(crate) passed: bool,
    pub(crate) message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct StepReport {
    pub(crate) index: usize,
    pub(crate) kind: &'static str,
    pub(crate) ticks: u32,
    pub(crate) elapsed_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tick_ms_mean: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tick_ms_max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) assertion: Option<AssertionResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) checkpoint: Option<Checkpoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) screenshot: Option<String>,
    /// GPU frame time of a rendered checkpoint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) frame_ms: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ScenarioReport {
    pub(crate) name: String,
    pub(crate) world: String,
    pub(crate) registry: &'static str,
    pub(crate) total_ticks: u64,
    pub(crate) simulated_seconds: f64,
    pub(crate) elapsed_ms: f64,
    pub(crate) assertions_passed: usize,
    pub(crate) assertions_failed: usize,
    pub(crate) reopen_count: usize,
    pub(crate) passed: bool,
    pub(crate) steps: Vec<StepReport>,
    pub(crate) final_state: Checkpoint,
}

/// A uniquely named directory under the system temp dir, removed on drop.
#[derive(Debug)]
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(label: &str) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "bta-rust-{label}-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).with_context(|| format!("creating {}", path.display()))?;
        Ok(Self(path))
    }
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_sim(
    save: &Path,
    registry: Option<&Arc<bta_core::registry::RegistryBundle>>,
) -> Result<Sim> {
    let world = World::open_save_dir(save)
        .with_context(|| format!("opening scenario save {}", save.display()))?;
    let mut sim = match registry {
        Some(r) => Sim::with_registry(world, r.clone())?,
        None => Sim::new(world)?,
    };
    // Load the same 3x3 neighborhood a running sim keeps around the player, so state
    // right after a reopen matches state right before it.
    let p = sim.player.position;
    let (cx, cz) = ((p.x.floor() as i32) >> 4, (p.z.floor() as i32) >> 4);
    sim.world.ensure_chunks((-1..=1).flat_map(|dz| {
        (-1..=1).map(move |dx| bta_world::ChunkPos {
            x: cx + dx,
            z: cz + dz,
        })
    }))?;
    Ok(sim)
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn check(sim: &Sim, assertion: &ScenarioAssertion) -> AssertionResult {
    let (passed, message) = match assertion {
        ScenarioAssertion::PlayerNear { pos, tolerance } => {
            let actual = sim.player.position;
            let d = actual.distance(DVec3::from(*pos));
            (
                d <= *tolerance,
                format!(
                    "player at [{:.3}, {:.3}, {:.3}] is {d:.3} from {pos:?} (tolerance {tolerance})",
                    actual.x, actual.y, actual.z
                ),
            )
        }
        ScenarioAssertion::BlockAt {
            pos,
            block_id,
            meta,
        } => {
            let p = BlockPos {
                x: pos[0],
                y: pos[1],
                z: pos[2],
            };
            let (id, m) = (sim.world.block(p), sim.world.meta(p));
            let ok = sim.world.contains(p) && id == *block_id && meta.is_none_or(|v| v == m);
            (
                ok,
                format!(
                    "block at {pos:?} is {id}:{m} (expected {block_id}{}){}",
                    meta.map_or(String::new(), |v| format!(":{v}")),
                    if sim.world.contains(p) {
                        ""
                    } else {
                        ", chunk not loaded"
                    }
                ),
            )
        }
        ScenarioAssertion::LightAt {
            pos,
            min_sky,
            min_block,
        } => {
            let p = BlockPos {
                x: pos[0],
                y: pos[1],
                z: pos[2],
            };
            let light = sim.world.packed_light(p);
            let (sky, block) = (light >> 4, light & 15);
            (
                min_sky.is_none_or(|v| sky >= v) && min_block.is_none_or(|v| block >= v),
                format!(
                    "light at {pos:?} is sky {sky}, block {block} (min sky {min_sky:?}, min block {min_block:?})"
                ),
            )
        }
        ScenarioAssertion::InventoryContains { item_id, min_count } => {
            let total: u32 = sim
                .inventory
                .slots
                .iter()
                .flatten()
                .filter(|s| s.id == *item_id)
                .map(|s| u32::from(s.count))
                .sum();
            (
                total >= u32::from(*min_count),
                format!("inventory holds {total} of item {item_id} (min {min_count})"),
            )
        }
        ScenarioAssertion::LoadedChunksAtLeast(n) => {
            let loaded = sim.world.loaded_chunks().count();
            (loaded >= *n, format!("{loaded} chunks loaded (min {n})"))
        }
    };
    AssertionResult { passed, message }
}

fn step_kind(step: &ScenarioStep) -> &'static str {
    match step {
        ScenarioStep::Tick { .. } => "tick",
        ScenarioStep::Command(_) => "command",
        ScenarioStep::GameCommand { .. } => "game_command",
        ScenarioStep::KeyPress(_) => "key_press",
        ScenarioStep::Screenshot { .. } => "screenshot",
        ScenarioStep::Assert(_) => "assert",
        ScenarioStep::SaveAndReopen => "save_and_reopen",
    }
}

/// Run a scenario to completion. Assertion failures are reported, not raised; I/O and
/// world errors abort with `Err`. `assets` supplies the BTA registry (blocks, items,
/// recipes); without it the world crate's built-in fallback registry is used.
pub(crate) fn run_scenario(
    scenario: &Scenario,
    assets: Option<&PreparedAssets>,
    on_screenshot: &mut ScreenshotHook<'_>,
) -> Result<ScenarioReport> {
    let started = Instant::now();
    let temp = TempDir::new("scenario")?;
    let save = temp.path().join("world");
    match &scenario.world {
        ScenarioWorld::Flat { seed } => {
            World::create_new(&save, &scenario.name, *seed, WorldType::Flat)?;
        }
        ScenarioWorld::Overworld { seed } => {
            World::create_new(&save, &scenario.name, *seed, WorldType::OverworldDefault)?;
        }
        ScenarioWorld::Extended { seed } => {
            World::create_new(&save, &scenario.name, *seed, WorldType::OverworldExtended)?;
        }
        ScenarioWorld::Preset { world_type, seed } => {
            World::create_new(&save, &scenario.name, *seed, world_type.parse()?)?;
        }
        ScenarioWorld::CopySave { path } => {
            ensure!(
                path.join("level.dat").is_file(),
                "copy_save source {} has no level.dat",
                path.display()
            );
            crate::config::copy_world_tree(path, &save)?;
        }
    }
    let registry = assets.map(|a| Arc::new(a.registry.clone()));
    let mut sim = open_sim(&save, registry.as_ref())?;
    if let Some(p) = &scenario.initial_player {
        let pos = DVec3::from(p.pos);
        ensure!(
            pos.is_finite() && pos.abs().max_element() < 30_000_000.0,
            "initial_player.pos is out of range"
        );
        sim.player.position = pos;
        sim.player.velocity = DVec3::ZERO;
        sim.player.yaw = p.yaw;
        sim.player.pitch = p.pitch.clamp(-90.0, 90.0);
        sim.player.set_creative(p.creative);
        sim.player.flying = p.creative && p.flying;
        sim.player.grounded = false;
    }

    let mut steps = Vec::with_capacity(scenario.steps.len());
    let (mut passed_n, mut failed_n, mut reopen_count) = (0, 0, 0);
    for (index, step) in scenario.steps.iter().enumerate() {
        let t0 = Instant::now();
        let mut report = StepReport {
            index,
            kind: step_kind(step),
            ticks: 0,
            elapsed_ms: 0.0,
            tick_ms_mean: None,
            tick_ms_max: None,
            assertion: None,
            checkpoint: None,
            screenshot: None,
            frame_ms: None,
        };
        let mut tick_times = Vec::new();
        let mut tick = |sim: &mut Sim, input: InputFrame| -> Result<()> {
            let t = Instant::now();
            sim.step(input)
                .with_context(|| format!("step {index}: tick {}", sim.ticks))?;
            tick_times.push(ms(t.elapsed()));
            Ok(())
        };
        match step {
            ScenarioStep::Tick { count, input } => {
                let mut first = input.clone();
                let mut rest = input.clone();
                rest.commands.clear();
                // A one-shot "use" would otherwise place a block on every tick.
                for i in 0..*count {
                    let frame = if i == 0 {
                        std::mem::take(&mut first)
                    } else {
                        rest.clone()
                    };
                    tick(&mut sim, frame)?;
                }
            }
            ScenarioStep::KeyPress(key) => {
                let slot = crate::live::hotbar_digit(key)
                    .with_context(|| format!("unsupported scenario key {key:?}"))?;
                tick(
                    &mut sim,
                    InputFrame {
                        commands: vec![InputCommand::SelectHotbar(slot)],
                        ..Default::default()
                    },
                )?;
            }
            ScenarioStep::GameCommand { line, expect } => {
                let reply = sim.execute_command(line);
                ensure!(
                    reply.as_slice() == [expect.as_str()],
                    "step {index}: {line:?} returned {reply:?}, expected {expect:?}"
                );
            }
            ScenarioStep::Command(cmd) => {
                let held = InputFrame {
                    yaw: Some(sim.player.yaw),
                    pitch: Some(sim.player.pitch),
                    commands: vec![cmd.clone()],
                    ..Default::default()
                };
                tick(&mut sim, held)?;
            }
            ScenarioStep::Screenshot { name, path } => {
                let mut req = ScreenshotRequest {
                    name,
                    path,
                    sim: &mut sim,
                    frame_ms: None,
                    output: None,
                };
                let wrote = on_screenshot(&mut req)
                    .with_context(|| format!("step {index}: screenshot {name:?}"))?;
                let (frame_ms, output) = (req.frame_ms, req.output);
                report.screenshot = wrote.then(|| output.unwrap_or_else(|| path.clone()));
                report.frame_ms = frame_ms;
                report.checkpoint = Some(Checkpoint::capture(&sim));
            }
            ScenarioStep::Assert(a) => {
                let result = check(&sim, a);
                if result.passed {
                    passed_n += 1;
                } else {
                    failed_n += 1;
                    tracing::warn!(
                        "scenario {:?} step {index}: {}",
                        scenario.name,
                        result.message
                    );
                }
                report.assertion = Some(result);
            }
            ScenarioStep::SaveAndReopen => {
                let ticks = sim.ticks;
                sim.save_dirty_chunks()
                    .with_context(|| format!("step {index}: saving world"))?;
                drop(sim);
                sim = open_sim(&save, registry.as_ref())?;
                // The tick counter is runtime-only; keep it monotonic across the reopen.
                sim.ticks = ticks;
                reopen_count += 1;
                report.checkpoint = Some(Checkpoint::capture(&sim));
            }
        }
        report.ticks = tick_times.len() as u32;
        if !tick_times.is_empty() {
            report.tick_ms_mean = Some(tick_times.iter().sum::<f64>() / tick_times.len() as f64);
            report.tick_ms_max = Some(tick_times.iter().copied().fold(0.0, f64::max));
        }
        report.elapsed_ms = ms(t0.elapsed());
        steps.push(report);
    }
    let total_ticks = steps.iter().map(|s| u64::from(s.ticks)).sum::<u64>();
    Ok(ScenarioReport {
        name: scenario.name.clone(),
        world: scenario.world.describe(),
        registry: if assets.is_some() {
            "prepared"
        } else {
            "fallback"
        },
        total_ticks,
        simulated_seconds: total_ticks as f64 / f64::from(TICKS_PER_SECOND),
        elapsed_ms: ms(started.elapsed()),
        assertions_passed: passed_n,
        assertions_failed: failed_n,
        reopen_count,
        passed: failed_n == 0,
        steps,
        final_state: Checkpoint::capture(&sim),
    })
}

/// Human-readable one-line-per-step summary.
pub(crate) fn format_report(r: &ScenarioReport) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "scenario {:?} on {} ({} registry)",
        r.name, r.world, r.registry
    );
    for step in &r.steps {
        let _ = write!(s, "  [{:>3}] {:<15}", step.index, step.kind);
        if step.ticks > 0 {
            let _ = write!(
                s,
                " {:>4} ticks  mean {:.3} ms  max {:.3} ms",
                step.ticks,
                step.tick_ms_mean.unwrap_or(0.0),
                step.tick_ms_max.unwrap_or(0.0)
            );
        }
        if let Some(a) = &step.assertion {
            let _ = write!(
                s,
                " {} {}",
                if a.passed { "PASS" } else { "FAIL" },
                a.message
            );
        }
        if let Some(c) = &step.checkpoint {
            let _ = write!(
                s,
                " checkpoint tick {} pos [{:.2}, {:.2}, {:.2}] chunks {}",
                c.tick, c.player_pos[0], c.player_pos[1], c.player_pos[2], c.loaded_chunks
            );
        }
        if let Some(p) = &step.screenshot {
            let _ = write!(s, " wrote {p}");
        }
        if let Some(f) = step.frame_ms {
            let _ = write!(s, " frame {f:.2} ms");
        }
        let _ = writeln!(s, "  ({:.1} ms)", step.elapsed_ms);
    }
    let _ = write!(
        s,
        "{}: {} ticks ({:.2}s simulated) in {:.1} ms, {} passed, {} failed, {} reopen(s)",
        if r.passed { "PASS" } else { "FAIL" },
        r.total_ticks,
        r.simulated_seconds,
        r.elapsed_ms,
        r.assertions_passed,
        r.assertions_failed,
        r.reopen_count
    );
    s
}

/// Validate that a parsed scenario is runnable before spending time on world creation.
pub(crate) fn validate(s: &Scenario) -> Result<()> {
    ensure!(!s.name.trim().is_empty(), "scenario name must not be empty");
    for (i, step) in s.steps.iter().enumerate() {
        if let ScenarioStep::Assert(ScenarioAssertion::PlayerNear { tolerance, .. }) = step
            && !(tolerance.is_finite() && *tolerance >= 0.0)
        {
            bail!("step {i}: tolerance must be a finite nonnegative number");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the prepared 8.0.1 registry"]
    fn catalog_inventory_round_trip() -> Result<()> {
        use bta_world::ItemStack;
        let Some(assets) =
            crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())?
        else {
            eprintln!("skipping: no prepared BTA assets");
            return Ok(());
        };
        let registry = Arc::new(assets.registry.clone());
        let mut stacks: Vec<_> = registry
            .creative_catalog
            .iter()
            .flatten()
            .map(ItemStack::from_creative_entry)
            .collect();
        // Include every non-air item and its default metadata
        // alongside the palette's colors, charged buckets and other subtypes.
        for item in &registry.items {
            let stack = ItemStack::new(item.id, 1);
            if item.id != bta_world::ids::AIR && !stacks.contains(&stack) {
                stacks.push(stack);
            }
        }
        assert_eq!(registry.items.len(), 647);
        let temp = TempDir::new("catalog")?;
        let save = temp.path().join("world");
        World::create_new(&save, "Catalog", 2, WorldType::Flat)?;
        let mut sim = open_sim(&save, Some(&registry))?;
        for batch in stacks.chunks(36) {
            sim.inventory.slots.fill(None);
            for (slot, &stack) in sim.inventory.slots.iter_mut().zip(batch) {
                *slot = Some(ItemStack {
                    count: stack.max_stack_size(&registry),
                    ..stack
                });
            }
            let before = sim.inventory.slots;
            sim.save_dirty_chunks()?;
            drop(sim);
            sim = open_sim(&save, Some(&registry))?;
            for (expected, actual) in before.iter().zip(sim.inventory.slots) {
                // ItemStack.readFromNBT migrates even current-version legacy chests.
                let expected = expected.map(|mut stack| {
                    if matches!(stack.id, 680 | 681) {
                        stack.id += 2;
                    }
                    stack
                });
                assert_eq!(expected, actual);
            }
        }
        println!("Reopened {} catalog stacks", stacks.len());
        Ok(())
    }

    fn scenario_path(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scenarios")
            .join(name)
    }

    fn run_file(name: &str) -> ScenarioReport {
        let scenario = Scenario::load(&scenario_path(name)).unwrap();
        validate(&scenario).unwrap();
        let mut shots = Vec::new();
        let report = run_scenario(&scenario, None, &mut |req: &mut ScreenshotRequest<'_>| {
            shots.push((req.name.to_owned(), req.sim.ticks));
            Ok(false)
        })
        .unwrap();
        println!("{}", format_report(&report));
        for s in &report.steps {
            if let Some(a) = s.assertion.as_ref().filter(|a| !a.passed) {
                println!("FAILED step {}: {}", s.index, a.message);
            }
        }
        let expected_shots = scenario
            .steps
            .iter()
            .filter(|s| matches!(s, ScenarioStep::Screenshot { .. }))
            .count();
        assert_eq!(shots.len(), expected_shots);
        report
    }

    #[test]
    fn flat_scenario_and_copy_save_isolation() {
        {
            let report = run_file("flat_build_and_reopen.json");
            assert!(report.passed, "assertions failed");
            assert_eq!(report.reopen_count, 1);
            assert!(report.assertions_passed >= 6);
        }
        {
            let dir = TempDir::new("copy-source").unwrap();
            let source = dir.path().join("Original");
            World::create_new(&source, "Original", 3, WorldType::Flat).unwrap();
            let snapshot = |p: &Path| {
                let mut files = Vec::new();
                let mut stack = vec![p.to_owned()];
                while let Some(d) = stack.pop() {
                    for e in std::fs::read_dir(d).unwrap().flatten() {
                        if e.file_type().unwrap().is_dir() {
                            stack.push(e.path());
                        } else {
                            files.push((e.path(), std::fs::read(e.path()).unwrap()));
                        }
                    }
                }
                files.sort();
                files
            };
            let before = snapshot(&source);
            let scenario = Scenario {
                name: "copy".into(),
                world: ScenarioWorld::CopySave {
                    path: source.clone(),
                },
                initial_player: Some(InitialPlayer {
                    pos: [0.5, 7.0, 0.5],
                    yaw: 0.0,
                    pitch: 40.0,
                    creative: true,
                    flying: false,
                }),
                steps: vec![
                    ScenarioStep::Command(InputCommand::PickCreative(10)),
                    ScenarioStep::Tick {
                        count: 1,
                        input: InputFrame {
                            pitch: Some(40.0),
                            use_pressed: true,
                            ..Default::default()
                        },
                    },
                    ScenarioStep::SaveAndReopen,
                ],
            };
            let report = run_scenario(&scenario, None, &mut no_renderer).unwrap();
            assert_eq!(report.reopen_count, 1);
            assert_eq!(snapshot(&source), before);
        }
    }

    #[test]
    #[ignore = "slow multi-chunk scenario; run with --ignored or gate.py --parity"]
    fn overworld_scenarios() {
        {
            let report = run_file("overworld_explore.json");
            assert!(report.passed, "assertions failed");
            assert!(report.total_ticks >= 200);
            assert!(report.steps.iter().any(|s| s.checkpoint.is_some()));
        }
        {
            // The prepared registry is needed for real block ids/items; skip without it.
            let Some(assets) =
                crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                    .ok()
                    .flatten()
            else {
                eprintln!("skipping: no prepared BTA assets");
                return;
            };
            let scenario = Scenario::load(&scenario_path("visual_overworld_play.json")).unwrap();
            validate(&scenario).unwrap();
            let report = run_scenario(&scenario, Some(&assets), &mut no_renderer).unwrap();
            println!("{}", format_report(&report));
            assert!(report.passed, "assertions failed");
            assert_eq!(report.reopen_count, 1);
            assert!(report.assertions_passed >= 15);
        }
    }
}
