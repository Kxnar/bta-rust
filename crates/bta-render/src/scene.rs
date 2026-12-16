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
    cmp::Reverse,
    collections::BinaryHeap,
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
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SceneUpdate {
    Unchanged,
    Incremental(Vec<u32>),
    Full,
}

struct Resident {
    slot: u32,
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
    pub(crate) quad_indices: wgpu::Buffer,
    quad_index_cap: u32,
    mesh_pool: MeshWorkerPool,
    table: Option<Arc<BlockTable>>,
    resident: FxHashMap<SectionPos, Resident>,
    ready: FxHashSet<SectionPos>,
    jobs: FxHashMap<SectionPos, Arc<AtomicBool>>,
    deferred: Option<MeshResult>,
    dirty: FxHashSet<SectionPos>,
    dirty_heap: BinaryHeap<Reverse<(i32, i32, i32, i32)>>,
    dirty_needs_rebuild: bool,
    region: Option<SceneRegion>,
    last_sort_eye: Option<Vec3>,
    free_slots: Vec<u32>,
    dirty_slots: Vec<u32>,
    needs_full_rebuild: bool,
    pub(crate) records: Vec<SectionGpuRecord>,
    pub(crate) ranges: Vec<Ranges>,
}
impl Scene {
    pub(crate) fn new(g: &GpuContext, c: &RendererConfig) -> Result<Self> {
        let initial_index_quads = 8192u32;
        // Pre-size geometry arenas proportionally to view distance so high render
        // distances do not stall mid-flight on repeated GPU buffer reallocations.
        let rd = (c.view_distance / 16.0).ceil().clamp(4.0, 32.0);
        let area_scale = (rd / 12.0).powi(2).clamp(1.0, 8.0);
        let max_storage = g.device.limits().max_storage_buffer_binding_size;
        let max_buf = g.device.limits().max_buffer_size;
        let quad_bytes = ((((64u64 << 20) as f32 * area_scale) as u64)
            .min(256u64 << 20)
            .min(max_storage / 2)
            .max(64u64 << 20)
            .min(max_storage)
            & !15) as u32;
        let custom_bytes = ((((64u64 << 20) as f32 * (area_scale * 0.5).max(1.0)) as u64)
            .min(128u64 << 20)
            .min(max_buf / 4)
            .max(64u64 << 20)
            .min(max_buf)
            & !31) as u32;
        Ok(Self {
            quads: QuadArena::new(&g.device, quad_bytes, 16, BufferUsages::STORAGE),
            custom: QuadArena::new(&g.device, custom_bytes, 32, BufferUsages::VERTEX),
            quad_indices: build_quad_indices(&g.device, &g.queue, initial_index_quads),
            quad_index_cap: initial_index_quads,
            mesh_pool: MeshWorkerPool::new(c.mesh_threads)?,
            table: None,
            resident: Default::default(),
            light: Default::default(),
            ready: Default::default(),
            jobs: Default::default(),
            deferred: None,
            dirty: Default::default(),
            dirty_heap: BinaryHeap::new(),
            dirty_needs_rebuild: false,
            region: None,
            last_sort_eye: None,
            free_slots: vec![],
            dirty_slots: vec![],
            needs_full_rebuild: true,
            records: vec![],
            ranges: vec![],
        })
    }
    pub(crate) fn resident_count(&self) -> usize {
        self.resident.len()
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
    pub(crate) fn pending_mesh(&self, pos: SectionPos) -> bool {
        self.jobs.contains_key(&pos) || self.dirty.contains(&pos)
    }

    pub(crate) fn active(&self) -> usize {
        self.jobs.len() + self.dirty.len()
    }
    fn remove(&mut self, p: SectionPos) {
        if let Some(old) = self.resident.remove(&p) {
            self.quads.release(old.packed);
            self.custom.release(old.vertices);
            let slot = old.slot as usize;
            if !self.needs_full_rebuild && slot < self.records.len() {
                self.records[slot] = SectionGpuRecord::default();
                self.ranges[slot] = Ranges::default();
                self.free_slots.push(old.slot);
                self.dirty_slots.push(old.slot);
            } else {
                self.needs_full_rebuild = true;
            }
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
        self.dirty_needs_rebuild = true;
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
        self.dirty_heap.clear();
        self.dirty_needs_rebuild = false;
        self.table = None;
        self.region = None;
        self.last_sort_eye = None;
        self.records.clear();
        self.ranges.clear();
        self.free_slots.clear();
        self.dirty_slots.clear();
        self.needs_full_rebuild = true;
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
            let prev = self.region;
            let season_changed = prev.is_some_and(|r| {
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
            let chunk_in_range = |r: SceneRegion, cx: i32, cz: i32| {
                (cx - r.center.0).abs().max((cz - r.center.1).abs()) <= r.radius
            };
            for c in world.loaded_chunks() {
                if !chunk_in_range(reg, c.x, c.z) {
                    continue;
                }
                if !season_changed && prev.is_some_and(|r| chunk_in_range(r, c.x, c.z)) {
                    continue;
                }
                for y in 0..16 {
                    let p = SectionPos { x: c.x, y, z: c.z };
                    if season_changed || !self.ready.contains(&p) {
                        self.dirty.insert(p);
                    }
                }
            }
            self.dirty_needs_rebuild = true;
        }
        let (cx, cz) = reg.center;
        for p in world.take_dirty_sections() {
            if Self::in_range(reg, p) && self.dirty.insert(p) && !self.dirty_needs_rebuild {
                let dx = p.x - cx;
                let dz = p.z - cz;
                self.dirty_heap
                    .push(Reverse((dx * dx + dz * dz, p.y, p.x, p.z)));
            }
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
        interactive: bool,
    ) {
        let limit = if interactive {
            // Keep interactive background meshing bounded so hybrid APUs don't throttle GPU clocks.
            self.mesh_pool.threads().clamp(1, 4)
        } else {
            (self.mesh_pool.threads() * 3).max(1)
        };
        if self.jobs.len() >= limit || self.dirty.is_empty() {
            return;
        }
        if self.dirty_needs_rebuild {
            let (cx, cz) = self.region.map_or((0, 0), |r| r.center);
            let items: Vec<_> = self
                .dirty
                .iter()
                .map(|p| {
                    let dx = p.x - cx;
                    let dz = p.z - cz;
                    Reverse((dx * dx + dz * dz, p.y, p.x, p.z))
                })
                .collect();
            // O(N) heapify instead of O(N log N) full sort on every frame.
            self.dirty_heap = BinaryHeap::from(items);
            self.dirty_needs_rebuild = false;
        }
        while self.jobs.len() < limit {
            let Some(Reverse((_, y, x, z))) = self.dirty_heap.pop() else {
                break;
            };
            let p = SectionPos { x, y, z };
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
    fn ensure_quad_indices(&mut self, g: &GpuContext, quads: u32) {
        if quads <= self.quad_index_cap {
            return;
        }
        let next = quads.next_power_of_two();
        self.quad_indices = build_quad_indices(&g.device, &g.queue, next);
        self.quad_index_cap = next;
    }
    fn upload(&mut self, g: &GpuContext, p: SectionPos, mut mesh: SectionMesh) -> Result<()> {
        if mesh.bytes() == 0 {
            self.remove(p);
            return Ok(());
        }
        let opaque_len = mesh.quads.len() as u32;
        let cutout_len = mesh.cutout_quads.len() as u32;
        let water_len = mesh.translucent_quads.len() as u32;
        let max_draw_quads = mesh
            .buckets
            .iter()
            .chain(&mesh.cutout_buckets)
            .map(|r| r.end - r.start)
            .chain([water_len])
            .max()
            .unwrap_or(0);
        self.ensure_quad_indices(g, max_draw_quads);
        let custom_len = mesh.custom_opaque.len() as u32;
        let leaf_len = mesh.leaf_faces.len() as u32;
        let custom_water_len = mesh.custom_translucent.len() as u32;
        let leaf_end = custom_len + leaf_len;
        let has_valid_aabb = mesh.aabb_max[0] > mesh.aabb_min[0]
            && mesh.aabb_max[1] > mesh.aabb_min[1]
            && mesh.aabb_max[2] > mesh.aabb_min[2];
        let (local_min, local_max) = if has_valid_aabb {
            (mesh.aabb_min, mesh.aabb_max)
        } else {
            ([0.0; 3], [16.0; 3])
        };
        mesh.quads.append(&mut mesh.cutout_quads);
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
        let ox = (p.x * 16) as f32;
        let oy = (p.y * 16) as f32;
        let oz = (p.z * 16) as f32;
        let cutout_start = packed.start + opaque_len;
        let water_start = cutout_start + cutout_len;
        let bucket_offsets = std::array::from_fn(|i| packed.start + mesh.buckets[i].start);
        let bucket_counts = std::array::from_fn(|i| mesh.buckets[i].end - mesh.buckets[i].start);
        let cutout_offsets = std::array::from_fn(|i| cutout_start + mesh.cutout_buckets[i].start);
        let cutout_counts =
            std::array::from_fn(|i| mesh.cutout_buckets[i].end - mesh.cutout_buckets[i].start);
        let record = SectionGpuRecord {
            // `origin_blocks[3] = 1.0` marks an occupied slot (`0.0` for evicted holes).
            origin_blocks: [ox, oy, oz, 1.],
            aabb_min: [
                (ox + local_min[0]).next_down(),
                (oy + local_min[1]).next_down(),
                (oz + local_min[2]).next_down(),
                0.,
            ],
            aabb_max: [
                (ox + local_max[0]).next_up(),
                (oy + local_max[1]).next_up(),
                (oz + local_max[2]).next_up(),
                0.,
            ],
            bucket_offsets,
            pad0: 0,
            bucket_counts,
            pad1: 0,
            cutout_offsets,
            pad2: 0,
            cutout_counts,
            pad3: 0,
            extra_offsets: [
                vertices.start,
                vertices.start + custom_len,
                water_start,
                vertices.start + leaf_end,
            ],
            extra_counts: [custom_len, leaf_len, water_len, custom_water_len],
        };
        let ranges = Ranges {
            water: water_start..packed.end,
            custom: vertices.start..vertices.start + custom_len,
            leaves: vertices.start + custom_len..vertices.start + leaf_end,
            custom_water: vertices.start + leaf_end..vertices.end,
        };
        if let Some(old) = self.resident.get_mut(&p) {
            self.quads.release(old.packed.clone());
            self.custom.release(old.vertices.clone());
            let slot = old.slot;
            old.packed = packed;
            old.vertices = vertices;
            old.record = record;
            old.ranges = ranges.clone();
            if !self.needs_full_rebuild && (slot as usize) < self.records.len() {
                self.records[slot as usize] = record;
                self.ranges[slot as usize] = ranges;
                self.dirty_slots.push(slot);
            } else {
                self.needs_full_rebuild = true;
            }
        } else if !self.needs_full_rebuild && !self.records.is_empty() {
            let slot = if let Some(slot) = self.free_slots.pop() {
                self.records[slot as usize] = record;
                self.ranges[slot as usize] = ranges.clone();
                slot
            } else {
                let slot = self.records.len() as u32;
                self.records.push(record);
                self.ranges.push(ranges.clone());
                slot
            };
            self.resident.insert(
                p,
                Resident {
                    slot,
                    packed,
                    vertices,
                    record,
                    ranges,
                },
            );
            self.dirty_slots.push(slot);
        } else {
            self.resident.insert(
                p,
                Resident {
                    slot: 0,
                    packed,
                    vertices,
                    record,
                    ranges,
                },
            );
            self.needs_full_rebuild = true;
        }
        Ok(())
    }
    fn finish(&mut self, g: &GpuContext, world: &World, r: MeshResult) -> Result<usize> {
        self.jobs.remove(&r.pos);
        let reg = self.region.unwrap();
        if !Self::in_range(reg, r.pos) {
            return Ok(0);
        }
        if world.section_revision(r.pos) != Some(r.revision) || r.day != reg.day {
            if self.dirty.insert(r.pos) && !self.dirty_needs_rebuild {
                let (cx, cz) = reg.center;
                let dx = r.pos.x - cx;
                let dz = r.pos.z - cz;
                self.dirty_heap
                    .push(Reverse((dx * dx + dz * dz, r.pos.y, r.pos.x, r.pos.z)));
            }
            return Ok(0);
        }
        let size = r.mesh.bytes();
        self.dirty.remove(&r.pos);
        if let Err(e) = self.upload(g, r.pos, r.mesh) {
            if self.dirty.insert(r.pos) && !self.dirty_needs_rebuild {
                let (cx, cz) = reg.center;
                let dx = r.pos.x - cx;
                let dz = r.pos.z - cz;
                self.dirty_heap
                    .push(Reverse((dx * dx + dz * dz, r.pos.y, r.pos.x, r.pos.z)));
            }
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
            self.dispatch(
                world,
                assets,
                season,
                config,
                mode == SceneSync::Interactive,
            );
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
    pub(crate) fn sync_records(&mut self, eye: Vec3) -> SceneUpdate {
        let moved_far = self
            .last_sort_eye
            .is_none_or(|prev| prev.distance_squared(eye) > 96.0 * 96.0);
        let too_fragmented = !self.free_slots.is_empty()
            && (self.resident.is_empty() || self.free_slots.len() * 4 > self.records.len().max(64));
        let bulk_dirty = self.dirty_slots.len() > 256;
        if self.needs_full_rebuild
            || too_fragmented
            || bulk_dirty
            || (moved_far && !self.resident.is_empty())
        {
            self.needs_full_rebuild = false;
            self.free_slots.clear();
            self.dirty_slots.clear();
            self.last_sort_eye = Some(eye);
            let mut ordered: Vec<(f32, SectionPos)> = self
                .resident
                .iter()
                .map(|(&pos, r)| {
                    let c = Vec3::from_slice(&r.record.origin_blocks) + 8.0;
                    (c.distance_squared(eye), pos)
                })
                .collect();
            // Front-to-back section ordering improves GPU Early-Z rejection under MDI.
            ordered.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            self.records.clear();
            self.ranges.clear();
            self.records.reserve(ordered.len());
            self.ranges.reserve(ordered.len());
            for (slot, (_, pos)) in ordered.into_iter().enumerate() {
                let r = self.resident.get_mut(&pos).unwrap();
                r.slot = slot as u32;
                self.records.push(r.record);
                self.ranges.push(r.ranges.clone());
            }
            return SceneUpdate::Full;
        }
        if !self.dirty_slots.is_empty() {
            let mut slots = std::mem::take(&mut self.dirty_slots);
            slots.sort_unstable();
            slots.dedup();
            return SceneUpdate::Incremental(slots);
        }
        SceneUpdate::Unchanged
    }
}

fn build_quad_indices(d: &wgpu::Device, q: &wgpu::Queue, quads: u32) -> wgpu::Buffer {
    let mut indices = Vec::with_capacity(quads as usize * 6);
    for i in 0..quads {
        let b = i * 4;
        indices.extend_from_slice(&[b, b + 1, b + 2, b + 2, b + 3, b]);
    }
    let buf = crate::gpu::buffer(
        d,
        "packed quad indices",
        (indices.len() * 4) as u64,
        BufferUsages::INDEX | BufferUsages::COPY_DST,
    );
    q.write_buffer(&buf, 0, bytemuck::cast_slice(&indices));
    buf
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
        assert_eq!(scene.sync_records(Vec3::ZERO), SceneUpdate::Full);
        assert_eq!(scene.records.len(), 1);
        assert_eq!(scene.sync_records(Vec3::ZERO), SceneUpdate::Unchanged);

        scene.evict_sections(&[p, p]);
        assert_eq!(scene.active(), 0);
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(!scene.ready.contains(&p));
        assert_eq!(scene.sync_records(Vec3::ZERO), SceneUpdate::Full);
        assert!(scene.records.is_empty());
        assert!(scene.ranges.is_empty());

        scene.upload(&gpu, replacement, mesh())?;
        let new = &scene.resident[&replacement];
        assert_eq!(new.packed, packed);
        assert_eq!(new.vertices, vertices);
        Ok(())
    }
}
