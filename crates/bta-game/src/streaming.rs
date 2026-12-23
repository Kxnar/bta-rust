//! Off-thread chunk streaming around the player.
//!
//! Chunk load/generate/decorate work runs on a dedicated rayon pool through
//! [`World::prepare_chunk_for_insert`] and comes back over a crossbeam channel, so the
//! render thread only pays for [`World::insert_chunk`]. Requests go out nearest-first
//! (a precomputed spiral around the player chunk) and live play inserts a bounded
//! number of chunks per frame; headless runs call [`ChunkStreamer::flush`] instead.

use anyhow::{Context, Result};
use bta_world::{
    BlockTable, ChunkData, ChunkPos, SectionPos, Sim, World, WorldGenerator, WorldStorage,
};
use crossbeam_channel::{Receiver, Sender};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Chunks kept loaded beyond the render distance before eviction.
pub(crate) const UNLOAD_MARGIN: u32 = 2;
/// Default per-frame insertion budget during live play.
pub(crate) const LIVE_INSERT_BUDGET: usize = 6;
/// Wall-clock cap for main-thread chunk insertions + decoration per live frame (always makes progress).
const LIVE_INSERT_TIME_CAP: Duration = Duration::from_micros(1500);
/// Maximum prepared chunks buffered in `ready` before pausing new worker requests.
const LIVE_READY_CAP: usize = 32;

type JobResult = (ChunkPos, u64, std::io::Result<(ChunkData, bool)>);

/// Chunk offsets in a square of `radius`, ordered by distance from the center.
pub(crate) fn spiral(radius: u32) -> Vec<(i32, i32)> {
    let r = radius as i32;
    let mut v: Vec<(i32, i32)> = (-r..=r)
        .flat_map(|z| (-r..=r).map(move |x| (x, z)))
        .collect();
    v.sort_by_key(|&(x, z)| (x * x + z * z, x.abs().max(z.abs()), z, x));
    v
}

#[derive(Clone, Debug, Default)]
pub(crate) struct StreamStats {
    pub(crate) in_flight: usize,
    pub(crate) ready: usize,
    pub(crate) unloaded_sections: Vec<SectionPos>,
}

pub(crate) struct ChunkStreamer {
    pool: rayon::ThreadPool,
    cancelled: Arc<AtomicBool>,
    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,
    generator: Arc<WorldGenerator>,
    table: Arc<BlockTable>,
    storage: Arc<Option<WorldStorage>>,
    pending: HashMap<ChunkPos, u64>,
    ready: Vec<(ChunkPos, Box<ChunkData>, bool)>,
    ready_set: HashSet<ChunkPos>,
    ready_dirty: bool,
    ready_sort_center: Option<ChunkPos>,
    next_ticket: u64,
    radius: u32,
    offsets: Vec<(i32, i32)>,
    last_center: Option<ChunkPos>,
    /// The center and eviction count for which every chunk in `radius` was loaded.
    complete: Option<(ChunkPos, u64)>,
    max_in_flight: usize,
    pub(crate) total_inserted: usize,
}

/// The region storage of `world`'s own dimension (the Nether lives in `dimensions/1`).
fn open_storage(world: &World, save_root: Option<&Path>) -> std::io::Result<Option<WorldStorage>> {
    save_root
        .map(|root| WorldStorage::open_dimension(root, world.generator.world_type.dimension()))
        .transpose()
}

impl ChunkStreamer {
    /// `save_root` is the world's save directory (if any); workers read existing
    /// chunks from it through their own [`WorldStorage`] handle, which shares the
    /// save gate with the main world.
    pub(crate) fn new(world: &World, save_root: Option<&Path>, threads: usize) -> Result<Self> {
        let threads = threads.max(1);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("bta-chunks-{i}"))
            .build()
            .context("building chunk worker pool")?;
        let storage =
            open_storage(world, save_root).context("opening world storage for chunk workers")?;
        let (tx, rx) = crossbeam_channel::unbounded();
        Ok(Self {
            pool,
            cancelled: Arc::new(AtomicBool::new(false)),
            tx,
            rx,
            generator: Arc::new(world.generator.clone()),
            table: Arc::new(world.blocks.clone()),
            storage: Arc::new(storage),
            pending: HashMap::new(),
            ready: Vec::new(),
            ready_set: HashSet::new(),
            ready_dirty: false,
            ready_sort_center: None,
            next_ticket: 0,
            radius: 0,
            offsets: Vec::new(),
            last_center: None,
            complete: None,
            max_in_flight: threads * 4,
            total_inserted: 0,
        })
    }

    /// Default worker count: leave some cores for meshing and the render thread.
    pub(crate) fn default_threads() -> usize {
        std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1))
    }

    /// Cancel queued streaming work so worker threads stop reading storage or
    /// generating chunks for a session that is closing.
    pub(crate) fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.complete = None;
        self.pending.clear();
        self.ready.clear();
        self.ready_set.clear();
        self.ready_dirty = false;
        self.ready_sort_center = None;
    }

    /// Forget all queued work (e.g. after the world was replaced).
    pub(crate) fn reset(&mut self, world: &World, save_root: Option<&PathBuf>) -> Result<()> {
        self.cancel();
        self.cancelled = Arc::new(AtomicBool::new(false));
        self.last_center = None;
        self.generator = Arc::new(world.generator.clone());
        self.table = Arc::new(world.blocks.clone());
        self.storage = Arc::new(
            open_storage(world, save_root.map(PathBuf::as_path))
                .context("reopening world storage for chunk workers")?,
        );
        Ok(())
    }

    fn set_radius(&mut self, radius: u32) {
        if radius != self.radius || self.offsets.is_empty() {
            self.radius = radius;
            self.complete = None;
            self.offsets = spiral(radius);
        }
    }

    fn request(&mut self, p: ChunkPos) {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.pending.insert(p, ticket);
        let (tx, generator, table, storage, cancelled) = (
            self.tx.clone(),
            self.generator.clone(),
            self.table.clone(),
            self.storage.clone(),
            self.cancelled.clone(),
        );
        self.pool.spawn(move || {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            let r =
                World::prepare_chunk_for_insert(storage.as_ref().as_ref(), &generator, &table, p);
            if !cancelled.load(Ordering::Relaxed) {
                let _ = tx.send((p, ticket, r));
            }
        });
    }

    fn accept(&mut self, (p, ticket, r): JobResult, world: &World) -> Result<()> {
        if self.pending.get(&p) != Some(&ticket) {
            return Ok(()); // cancelled by an unload or reset
        }
        self.pending.remove(&p);
        let (data, dirty) = r.with_context(|| format!("preparing chunk {}, {}", p.x, p.z))?;
        if !chunk_loaded(world, p) && self.ready_set.insert(p) {
            self.ready.push((p, Box::new(data), dirty));
            self.ready_dirty = true;
        }
        Ok(())
    }

    fn missing<'a>(
        &'a self,
        world: &'a World,
        center: ChunkPos,
    ) -> impl Iterator<Item = ChunkPos> + 'a {
        self.offsets
            .iter()
            .map(move |&(dx, dz)| ChunkPos {
                x: center.x + dx,
                z: center.z + dz,
            })
            .filter(move |&p| !world.has_chunk(p))
    }

    fn insert_ready(
        &mut self,
        sim: &mut Sim,
        center: ChunkPos,
        budget: usize,
        mut on_insert: impl FnMut(ChunkPos),
    ) -> usize {
        let start = Instant::now();
        let capped = budget < usize::MAX;
        let deadline = start + LIVE_INSERT_TIME_CAP;
        if self.ready.is_empty() || budget == 0 {
            if capped {
                sim.world.populate_step(deadline, true);
            } else {
                sim.world.drain_pending_population();
            }
            return 0;
        }
        let r = self.radius as i32 + UNLOAD_MARGIN as i32;
        if self.ready_sort_center != Some(center) {
            self.ready.retain(|(p, _, _)| {
                let keep = (p.x - center.x).abs().max((p.z - center.z).abs()) <= r;
                if !keep {
                    self.ready_set.remove(p);
                }
                keep
            });
            self.ready_dirty = true;
        }
        if self.ready_dirty {
            // Nearest last so `pop` yields nearest first.
            self.ready.sort_by_key(|(p, _, _)| {
                std::cmp::Reverse((p.x - center.x).pow(2) + (p.z - center.z).pow(2))
            });
            self.ready_dirty = false;
            self.ready_sort_center = Some(center);
        }
        let mut n = 0;
        while n < budget {
            if capped && n > 0 && Instant::now() >= deadline {
                break;
            }
            let Some((pos, data, dirty)) = self.ready.pop() else {
                break;
            };
            self.ready_set.remove(&pos);
            // Storage-less worlds never save, and clean chunks loaded from disk
            // should not be re-compressed and flushed on eviction or quit.
            let save_dirty = self.storage.is_some() && dirty;
            if capped {
                sim.world.insert_chunk_streaming(*data, save_dirty);
            } else {
                sim.world.insert_chunk(*data, save_dirty);
            }
            on_insert(pos);
            n += 1;
        }
        if capped {
            sim.world.populate_step(deadline, true);
        } else {
            sim.world.drain_pending_population();
        }
        self.total_inserted += n;
        n
    }

    fn unload(&mut self, sim: &mut Sim, center: ChunkPos) -> Result<Vec<SectionPos>> {
        if self.last_center == Some(center) {
            return Ok(Vec::new());
        }
        self.last_center = Some(center);
        let sections = sim
            .unload_chunks_outside_radius((self.radius + UNLOAD_MARGIN) as i32)
            .context("unloading distant chunks")?;
        let r = (self.radius + UNLOAD_MARGIN) as i32;
        self.pending
            .retain(|p, _| (p.x - center.x).abs().max((p.z - center.z).abs()) <= r);
        Ok(sections)
    }

    /// Per-frame update: evict, collect finished chunks, insert up to `budget`, and
    /// queue the nearest missing chunks.
    pub(crate) fn update(
        &mut self,
        sim: &mut Sim,
        radius: u32,
        budget: usize,
    ) -> Result<StreamStats> {
        sim.world.set_async_eviction(true);
        self.set_radius(radius);
        let center = player_chunk(sim);
        let unloaded_sections = self.unload(sim, center)?;
        while let Ok(r) = self.rx.try_recv() {
            self.accept(r, &sim.world)?;
        }
        self.insert_ready(sim, center, budget, |_| {});
        let live_limit = self.max_in_flight.min(4);
        let ready_room = LIVE_READY_CAP.saturating_sub(self.ready.len());
        let free = live_limit
            .saturating_sub(self.pending.len())
            .min(ready_room);
        let state = (center, sim.world.removed_chunks());
        if free > 0 && self.complete != Some(state) {
            let wanted: Vec<ChunkPos> = self
                .missing(&sim.world, center)
                .filter(|p| !self.pending.contains_key(p) && !self.ready_set.contains(p))
                .take(free)
                .collect();
            if wanted.is_empty() && self.pending.is_empty() && self.ready.is_empty() {
                self.complete = Some(state);
            }
            for p in wanted {
                self.request(p);
            }
        }
        Ok(StreamStats {
            in_flight: self.pending.len(),
            ready: self.ready.len(),
            unloaded_sections,
        })
    }

    /// Blocking: load every chunk within `radius` of the player (headless runs).
    pub(crate) fn flush(&mut self, sim: &mut Sim, radius: u32) -> Result<usize> {
        self.flush_recording(sim, radius, |_| {})
    }

    pub(crate) fn flush_recording(
        &mut self,
        sim: &mut Sim,
        radius: u32,
        on_insert: impl FnMut(ChunkPos),
    ) -> Result<usize> {
        self.set_radius(radius);
        let center = player_chunk(sim);
        self.unload(sim, center)?;
        let wanted: Vec<ChunkPos> = self
            .missing(&sim.world, center)
            .filter(|p| !self.pending.contains_key(p))
            .collect();
        for p in wanted {
            self.request(p);
        }
        while !self.pending.is_empty() {
            let r = self.rx.recv().context("chunk worker channel closed")?;
            self.accept(r, &sim.world)?;
        }
        let inserted = self.insert_ready(sim, center, usize::MAX, on_insert);
        sim.sync_chunk_entities();
        Ok(inserted)
    }
}

fn chunk_loaded(world: &World, p: ChunkPos) -> bool {
    world.has_chunk(p)
}

pub(crate) fn player_chunk(sim: &Sim) -> ChunkPos {
    let p = sim.player.position;
    ChunkPos {
        x: (p.x.floor() as i32) >> 4,
        z: (p.z.floor() as i32) >> 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::WorldType;

    #[test]
    fn spiral_and_streaming_sync_generation() {
        {
            let s = spiral(3);
            assert_eq!(s.len(), 49);
            assert_eq!(s[0], (0, 0));
            assert!(s[1..5].iter().all(|&(x, z)| x.abs() + z.abs() == 1));
            let d: Vec<i32> = s.iter().map(|&(x, z)| x * x + z * z).collect();
            assert!(d.windows(2).all(|w| w[0] <= w[1]));
        }
        {
            let dir = crate::scenario::TempDir::new("stream-test").unwrap();
            let save = dir.path().join("world");
            let world = World::create_new(&save, "s", 7, WorldType::Flat).unwrap();
            let mut sim = Sim::new(world).unwrap();
            let mut s = ChunkStreamer::new(&sim.world, Some(&save), 2).unwrap();
            s.flush(&mut sim, 3).unwrap();
            assert!(sim.world.loaded_chunks().count() >= 49);
            // Live updates converge without exceeding the per-frame budget.
            sim.player.position.x += 16.0 * 8.0;
            let start = std::time::Instant::now();
            loop {
                let before = s.total_inserted;
                let st = s.update(&mut sim, 3, 4).unwrap();
                assert!(s.total_inserted - before <= 4);
                if s.missing(&sim.world, player_chunk(&sim)).next().is_none() {
                    break;
                }
                assert!(
                    start.elapsed().as_secs() < 60,
                    "streaming did not converge: {st:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            // Once everything is loaded the search stops, until a chunk is evicted.
            s.update(&mut sim, 3, 4).unwrap();
            assert!(s.complete.is_some());
            let hole = player_chunk(&sim);
            sim.world.unload_chunks(|p| p != hole).unwrap();
            while !sim.world.has_chunk(hole) {
                s.update(&mut sim, 3, 4).unwrap();
                assert!(
                    start.elapsed().as_secs() < 60,
                    "the evicted chunk stayed missing"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            // Chunks far behind the player were evicted (radius 3 + margin 2).
            let c = player_chunk(&sim);
            assert!(
                sim.world
                    .loaded_chunks()
                    .all(|p| (p.x - c.x).abs().max((p.z - c.z).abs()) <= 5)
            );
            // Same terrain as direct generation.
            let p = ChunkPos { x: c.x + 2, z: c.z };
            let mut direct = Sim::new(World::new(7, WorldType::Flat)).unwrap().world;
            direct.ensure_chunk(p).unwrap();
            for y in 0..8 {
                let b = bta_world::BlockPos {
                    x: p.x * 16 + 3,
                    y,
                    z: p.z * 16 + 5,
                };
                assert_eq!(sim.world.block(b), direct.block(b));
            }
        }
    }
}
