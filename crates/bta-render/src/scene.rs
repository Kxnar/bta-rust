use crate::{
    RendererConfig,
    arena::QuadArena,
    cull::SectionGpuRecord,
    gpu::GpuContext,
    mesh::SectionMesh,
    mesher::{MeshResult, MeshWorkerPool},
};
use anyhow::Result;
use bta_assets::PreparedAssets;
use bta_world::{BlockTable, SeasonState, SectionPos, World};
use glam::{DVec3, Vec3};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SceneSync {
    Interactive,
    Quick,
    Flush,
}
use wgpu::BufferUsages;

#[derive(Clone, Default)]
pub(crate) struct Ranges {
    pub(crate) custom: Range<u32>,
    pub(crate) leaves: Range<u32>,
    pub(crate) water: Range<u32>,
    pub(crate) custom_water: Range<u32>,
}
impl Ranges {
    pub(crate) fn extra_quads(&self) -> u32 {
        (self.water.len() + (self.custom.len() + self.leaves.len() + self.custom_water.len()) / 6)
            as u32
    }
}
struct Resident {
    packed: Range<u32>,
    vertices: Range<u32>,
    record: SectionGpuRecord,
    ranges: Ranges,
}
struct SectionLight {
    section: Option<Arc<bta_world::ChunkSection>>,
    height: Option<Arc<[i16; 256]>>,
}
pub(crate) struct SceneView {
    pub(crate) camera: DVec3,
    pub(crate) season: SeasonState,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct SceneRegion {
    center: (i32, i32),
    radius: i32,
    day: i64,
    season: Option<bta_world::seasons::Season>,
    default_colormap: bool,
}

pub(crate) struct Scene {
    light: FxHashMap<SectionPos, SectionLight>,
    pub(crate) quads: QuadArena,
    pub(crate) custom: QuadArena,
    mesh_pool: MeshWorkerPool,
    table: Option<Arc<BlockTable>>,
    resident: FxHashMap<SectionPos, Resident>,
    ready: FxHashSet<SectionPos>,
    jobs: FxHashMap<SectionPos, Arc<AtomicBool>>,
    deferred: Option<MeshResult>,
    dirty: FxHashSet<SectionPos>,
    dirty_queue: Vec<SectionPos>,
    dirty_sorted: bool,
    region: Option<SceneRegion>,
    last_sort_eye: Option<Vec3>,
    pub(crate) changed: bool,
    pub(crate) records: Vec<SectionGpuRecord>,
    pub(crate) ranges: Vec<Ranges>,
    /// Indices into `records`/`ranges` that have custom or translucent geometry.
    pub(crate) extra_slots: Vec<u32>,
}
impl Scene {
    pub(crate) fn new(g: &GpuContext, c: &RendererConfig) -> Result<Self> {
        Ok(Self {
            quads: QuadArena::new(&g.device, 64 << 20, 16, BufferUsages::STORAGE),
            custom: QuadArena::new(&g.device, 1 << 20, 32, BufferUsages::VERTEX),
            mesh_pool: MeshWorkerPool::new(c.mesh_threads)?,
            table: None,
            resident: Default::default(),
            light: Default::default(),
            ready: Default::default(),
            jobs: Default::default(),
            deferred: None,
            dirty: Default::default(),
            dirty_queue: vec![],
            dirty_sorted: true,
            region: None,
            last_sort_eye: None,
            changed: true,
            records: vec![],
            ranges: vec![],
            extra_slots: vec![],
        })
    }
    /// Column heightmap of any resident section in the column (rain fallback).
    pub(crate) fn height_at(&self, x: i32, z: i32) -> Option<i32> {
        (0..16).find_map(|y| {
            let pos = bta_world::BlockPos { x, y: y * 16, z };
            let h = self.light.get(&pos.section())?.height.as_ref()?;
            Some(i32::from(h[(x & 15) as usize + 16 * (z & 15) as usize]))
        })
    }
    /// Light at the eye; unloaded space counts as open sky (as an unloaded chunk does in BTA).
    pub(crate) fn camera_light(&self, pos: bta_world::BlockPos) -> u8 {
        if self.light.contains_key(&pos.section()) {
            self.packed_light(pos)
        } else {
            0xf0
        }
    }
    pub(crate) fn packed_light(&self, pos: bta_world::BlockPos) -> u8 {
        if pos.y >= 256 {
            return 0xf0;
        }
        let Some(light) = self.light.get(&pos.section()) else {
            return 0;
        };
        let (x, y, z) = (
            (pos.x & 15) as usize,
            (pos.y & 15) as usize,
            (pos.z & 15) as usize,
        );
        if let Some(s) = &light.section {
            return s.get_packed_light(x, y, z);
        }
        if light
            .height
            .as_ref()
            .is_some_and(|h| pos.y >= i32::from(h[x + 16 * z]))
        {
            0xf0
        } else {
            0
        }
    }
    pub(crate) fn active(&self) -> usize {
        self.jobs.len() + self.dirty.len()
    }
    fn remove(&mut self, p: SectionPos) {
        if let Some(old) = self.resident.remove(&p) {
            self.quads.release(old.packed);
            self.custom.release(old.vertices);
            self.changed = true;
        }
    }
    pub(crate) fn evict_sections(&mut self, sections: &[SectionPos]) {
        for &p in sections {
            self.light.remove(&p);
            if let Some(cancelled) = self.jobs.remove(&p) {
                cancelled.store(true, Ordering::Relaxed);
            }
            self.dirty.remove(&p);
            self.ready.remove(&p);
            self.remove(p);
        }
        if self.deferred.as_ref().is_some_and(MeshResult::is_cancelled) {
            self.deferred = None;
        }
    }
    pub(crate) fn invalidate_meshes(&mut self) {
        // Keep resident geometry drawable until its replacement has uploaded.
        for (pos, cancel) in std::mem::take(&mut self.jobs) {
            cancel.store(true, Ordering::Relaxed);
            self.dirty.insert(pos);
        }
        self.deferred = None;
        self.dirty.extend(self.ready.iter().copied());
        self.dirty_sorted = false;
    }
    pub(crate) fn reset(&mut self) -> Result<()> {
        if let Some(r) = self.deferred.take() {
            self.jobs.remove(&r.pos);
        }
        while !self.jobs.is_empty() {
            let r = self.mesh_pool.rx.recv()?;
            if !r.is_cancelled() {
                self.jobs.remove(&r.pos);
            }
        }
        for p in self.ready.clone() {
            self.remove(p);
        }
        self.ready.clear();
        self.light.clear();
        self.dirty.clear();
        self.dirty_queue.clear();
        self.dirty_sorted = true;
        self.table = None;
        self.region = None;
        self.last_sort_eye = None;
        Ok(())
    }
    fn in_range(region: SceneRegion, p: SectionPos) -> bool {
        (p.x - region.center.0)
            .abs()
            .max((p.z - region.center.1).abs())
            <= region.radius
    }
    fn discover(&mut self, world: &mut World, camera: DVec3, distance: f32, season: SeasonState) {
        let reg = SceneRegion {
            center: (camera.x.floor() as i32 >> 4, camera.z.floor() as i32 >> 4),
            radius: (distance / 16.).ceil() as i32,
            day: season.time.div_euclid(24000),
            season: season.fixed,
            default_colormap: season.default_colormap,
        };
        if self.region != Some(reg) {
            let season_changed = self.region.is_some_and(|r| {
                r.day != reg.day
                    || r.season != reg.season
                    || r.default_colormap != reg.default_colormap
            });
            self.region = Some(reg);
            self.light.retain(|p, _| Self::in_range(reg, *p));
            let expired = self
                .ready
                .iter()
                .copied()
                .filter(|p| !Self::in_range(reg, *p))
                .collect::<Vec<_>>();
            for p in expired {
                self.remove(p);
                self.ready.remove(&p);
            }
            self.dirty.retain(|p| Self::in_range(reg, *p));
            for c in world.loaded_chunks() {
                for y in 0..16 {
                    let p = SectionPos { x: c.x, y, z: c.z };
                    if Self::in_range(reg, p) && (season_changed || !self.ready.contains(&p)) {
                        self.dirty.insert(p);
                    }
                }
            }
            self.dirty_sorted = false;
        }
        let prev_len = self.dirty.len();
        self.dirty.extend(
            world
                .take_dirty_sections()
                .into_iter()
                .filter(|p| Self::in_range(reg, *p)),
        );
        if self.dirty.len() != prev_len {
            self.dirty_sorted = false;
        }
        if self.table.is_none() {
            self.table = Some(Arc::new(world.blocks.clone()));
        }
    }
    fn dispatch(
        &mut self,
        world: &World,
        assets: &Arc<PreparedAssets>,
        season: SeasonState,
        c: &RendererConfig,
    ) {
        let limit = (self.mesh_pool.threads() * 3).max(1);
        if self.jobs.len() >= limit || self.dirty.is_empty() {
            return;
        }
        if !self.dirty_sorted {
            let (cx, cz) = self.region.map_or((0, 0), |r| r.center);
            self.dirty_queue.clear();
            self.dirty_queue.extend(self.dirty.iter().copied());
            // Farthest first so `pop()` dispatches nearest sections in O(1).
            self.dirty_queue.sort_unstable_by_key(|p| {
                let dx = p.x - cx;
                let dz = p.z - cz;
                std::cmp::Reverse((dx * dx + dz * dz, p.y))
            });
            self.dirty_sorted = true;
        }
        while self.jobs.len() < limit {
            let Some(p) = self.dirty_queue.pop() else {
                break;
            };
            if !self.dirty.remove(&p) {
                continue;
            }
            if self.jobs.contains_key(&p) {
                continue;
            } // Completion checks the current world revision.
            let Some(n) = world.snapshot_section_3x3(p) else {
                self.light.remove(&p);
                self.remove(p);
                self.ready.remove(&p);
                continue;
            };
            self.light.insert(
                p,
                SectionLight {
                    section: n.sections[13].clone(),
                    height: n.height_maps[4].clone(),
                },
            );
            if n.sections[13].is_none() {
                self.remove(p);
                self.ready.insert(p);
                continue;
            }
            let cancelled = Arc::new(AtomicBool::new(false));
            self.jobs.insert(p, cancelled.clone());
            self.mesh_pool.submit(crate::mesher::MeshJob {
                n,
                assets: assets.clone(),
                table: self.table.as_ref().unwrap().clone(),
                season,
                options: c.mesh_options,
                smooth_lighting: c.smooth_lighting,
                cancelled,
            });
        }
    }
    fn upload(&mut self, g: &GpuContext, p: SectionPos, mut mesh: SectionMesh) -> Result<()> {
        if mesh.bytes() == 0 {
            self.remove(p);
            return Ok(());
        }
        let solid = mesh.quads.len() as u32;
        let custom_len = mesh.custom_opaque.len() as u32;
        let leaf_end = custom_len + mesh.leaf_faces.len() as u32;
        mesh.quads.append(&mut mesh.translucent_quads);
        mesh.custom_opaque.append(&mut mesh.leaf_faces);
        mesh.custom_opaque.append(&mut mesh.custom_translucent);
        let packed = self.quads.upload(&g.device, &g.queue, &mesh.quads)?;
        let vertices = match self.custom.upload(&g.device, &g.queue, &mesh.custom_opaque) {
            Ok(v) => v,
            Err(e) => {
                self.quads.release(packed);
                return Err(e);
            }
        };
        let record = SectionGpuRecord {
            origin_blocks: [(p.x * 16) as f32, (p.y * 16) as f32, (p.z * 16) as f32, 0.],
            bucket_offsets: std::array::from_fn(|i| packed.start + mesh.buckets[i].start),
            bucket_counts: std::array::from_fn(|i| mesh.buckets[i].end - mesh.buckets[i].start),
            total_quads: solid,
            pad: 0,
        };
        let ranges = Ranges {
            water: packed.start + solid..packed.end,
            custom: vertices.start..vertices.start + custom_len,
            leaves: vertices.start + custom_len..vertices.start + leaf_end,
            custom_water: vertices.start + leaf_end..vertices.end,
        };
        self.remove(p);
        self.resident.insert(
            p,
            Resident {
                packed,
                vertices,
                record,
                ranges,
            },
        );
        self.changed = true;
        Ok(())
    }
    fn finish(&mut self, g: &GpuContext, world: &World, r: MeshResult) -> Result<usize> {
        self.jobs.remove(&r.pos);
        let reg = self.region.unwrap();
        if !Self::in_range(reg, r.pos) {
            return Ok(0);
        }
        if world.section_revision(r.pos) != Some(r.revision) || r.day != reg.day {
            self.dirty.insert(r.pos);
            self.dirty_sorted = false;
            return Ok(0);
        }
        let size = r.mesh.bytes();
        self.dirty.remove(&r.pos);
        if let Err(e) = self.upload(g, r.pos, r.mesh) {
            self.dirty.insert(r.pos);
            self.dirty_sorted = false;
            return Err(e);
        }
        self.ready.insert(r.pos);
        Ok(size)
    }
    pub(crate) fn sync(
        &mut self,
        g: &GpuContext,
        assets: &Arc<PreparedAssets>,
        config: &RendererConfig,
        world: &mut World,
        view: SceneView,
        mode: SceneSync,
    ) -> Result<()> {
        let SceneView { camera, season } = view;
        self.discover(world, camera, config.view_distance, season);
        let limit = config.upload_budget_bytes.max(1);
        let flush = mode == SceneSync::Flush;
        let mut budget = limit;
        let mut rebuilds = 0;
        loop {
            self.dispatch(world, assets, season, config);
            let r = if let Some(r) = self.deferred.take() {
                r
            } else if mode != SceneSync::Interactive && !self.jobs.is_empty() {
                self.mesh_pool.rx.recv()?
            } else if let Ok(r) = self.mesh_pool.rx.try_recv() {
                r
            } else {
                break;
            };
            // A cancelled result can arrive after a new job for the same position.
            if r.is_cancelled() {
                continue;
            }
            // A single oversized mesh may use a whole frame to guarantee progress.
            if !flush && budget != limit && r.mesh.bytes() > budget {
                self.deferred = Some(r);
                break;
            }
            let pos = r.pos;
            let center =
                DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64) * 16. + DVec3::splat(8.);
            let distant = center.distance_squared(camera) > 2048.;
            let bytes = self.finish(g, world, r)?;
            if !flush {
                rebuilds += usize::from(distant);
                budget = budget.saturating_sub(bytes);
                if budget == 0 || rebuilds >= config.chunk_rebuilds_per_frame.max(1) {
                    break;
                }
            }
        }
        Ok(())
    }
    pub(crate) fn rebuild(&mut self, eye: Vec3) -> bool {
        let moved_far = self
            .last_sort_eye
            .is_none_or(|prev| prev.distance_squared(eye) > 32.0 * 32.0);
        if !std::mem::take(&mut self.changed) && !(moved_far && !self.resident.is_empty()) {
            return false;
        }
        self.last_sort_eye = Some(eye);
        let mut ordered: Vec<(f32, &Resident)> = self
            .resident
            .values()
            .map(|r| {
                let c = Vec3::from_slice(&r.record.origin_blocks) + 8.0;
                (c.distance_squared(eye), r)
            })
            .collect();
        // Front-to-back section ordering improves GPU Early-Z rejection under MDI.
        ordered.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        self.records.clear();
        self.ranges.clear();
        self.extra_slots.clear();
        for (slot, (_, r)) in ordered.into_iter().enumerate() {
            if r.ranges.extra_quads() > 0 {
                self.extra_slots.push(slot as u32);
            }
            self.records.push(r.record);
            self.ranges.push(r.ranges.clone());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CustomVertex, mesh::PackedQuad};
    use bytemuck::Zeroable;

    #[test]
    fn eviction_recycles_both_geometry_ranges() -> Result<()> {
        let gpu = GpuContext::new_headless(false)?;
        let mut scene = Scene::new(
            &gpu,
            &RendererConfig {
                mesh_threads: 1,
                ..Default::default()
            },
        )?;
        let p = SectionPos::default();
        let replacement = SectionPos { x: 1, ..p };
        let mesh = || SectionMesh {
            quads: vec![PackedQuad::default(); 4],
            custom_opaque: vec![CustomVertex::zeroed(); 6],
            ..Default::default()
        };
        scene.upload(&gpu, p, mesh())?;
        let old = &scene.resident[&p];
        let (packed, vertices) = (old.packed.clone(), old.vertices.clone());
        scene.ready.insert(p);
        scene.dirty.insert(p);
        let cancelled = Arc::new(AtomicBool::new(false));
        scene.jobs.insert(p, cancelled.clone());
        assert!(scene.rebuild(Vec3::ZERO));
        assert_eq!(scene.records.len(), 1);

        scene.evict_sections(&[p, p]);
        assert_eq!(scene.active(), 0);
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(!scene.ready.contains(&p));
        assert!(scene.rebuild(Vec3::ZERO));
        assert!(scene.records.is_empty());
        assert!(scene.ranges.is_empty());

        scene.upload(&gpu, replacement, mesh())?;
        let new = &scene.resident[&replacement];
        assert_eq!(new.packed, packed);
        assert_eq!(new.vertices, vertices);
        Ok(())
    }
}
