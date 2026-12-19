mod fluids;
mod geometry;
pub(crate) use geometry::face_uvs;
mod lighting;
mod tint;
use crate::mesh::*;
use bta_assets::{
    Archetype, BlockVisual, Colormaps, PreparedAssets, TintSource,
    models::{BakedFace, LeavesQuality, default_uv},
};
use bta_world::{BlockTable, SeasonState, SectionNeighborhood, SectionPos, ids::*};
use crossbeam_channel::{Receiver, Sender};
use glam::{Quat, Vec3};
use lighting::{cell_ao, max_light, raise_block_light, render_light, smooth};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
pub use tint::particle_block_color;
pub(crate) use tint::redstone_color;
use tint::tint_palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshOptions {
    pub greedy_meshing: bool,
    /// `GameSettings.CONNECTED_GLASS`: `BlockModelGlass` picks one of 16 border
    /// textures from same-block neighbours.
    pub connected_glass: bool,
    /// `GameSettings.BIOME_WATER`: `BlockColorWater` samples `colormap/water`;
    /// off, water is untinted (the animated texture keeps its own blue).
    pub biome_water: bool,
    /// `GameSettings.TREE_SHADOWS` (`BlockLogicLeavesBase.enableTreeShadowing`):
    /// leaves darken neighbouring ambient occlusion.
    pub leaf_shadow: bool,
    pub leaves_quality: LeavesQuality,
}
impl Default for MeshOptions {
    fn default() -> Self {
        Self {
            greedy_meshing: true,
            connected_glass: false,
            biome_water: true,
            leaf_shadow: true,
            leaves_quality: Default::default(),
        }
    }
}

#[derive(Clone, Copy)]
struct Cell {
    id: u16,
    /// Block metadata (fluid level, etc.).
    meta: u8,
    opaque: bool,
    light: u8,
    /// Ambient occlusion strength in tenths (10 = solid opaque, 8 = leaves TREE_SHADOWS, 0 = none).
    ao: u8,
}
const STRIDE: [isize; 3] = [1, 324, 18];

/// StaticBlockModelMojang lights basket_fill's up face before translating
/// the vertices by the fill level. Its lighting depth is always 15/16.
pub(crate) fn basket_fill_lighting(
    world: &bta_world::World,
    pos: bta_world::BlockPos,
    smooth_lighting: bool,
    leaf_shadow: bool,
) -> [(u8, u8); 4] {
    if !smooth_lighting {
        return [(world.packed_light(pos), 255); 4];
    }
    // Only the two horizontal 3x3 stencils are needed. Keep smooth's row stride.
    const ROW: usize = STRIDE[2] as usize;
    let plane = |y| {
        let mut cells = [Cell {
            id: 0,
            meta: 0,
            opaque: false,
            light: 0,
            ao: 0,
        }; 2 * ROW + 3];
        for z in 0..3 {
            for x in 0..3 {
                let p = bta_world::BlockPos {
                    x: pos.x + x - 1,
                    y,
                    z: pos.z + z - 1,
                };
                let id = world.block(p);
                let opaque = world.blocks.is_opaque(id);
                cells[z as usize * ROW + x as usize] = Cell {
                    id,
                    meta: 0,
                    opaque,
                    light: if y == pos.y { world.entity_light(p) } else { 0 },
                    ao: cell_ao(id, opaque, leaf_shadow),
                };
            }
        }
        smooth(&cells, ROW + 1, 1, 0, 10.)
    };
    let (lights, inner) = plane(pos.y);
    let (_, outer) = plane(pos.y + 1);
    std::array::from_fn(|i| {
        let ao = outer[i] + (inner[i] - outer[i]) * (15. / 16.);
        (lights[i], (255. * (1. - ao * 0.25)).round() as u8)
    })
}

fn cell_index(p: [usize; 3]) -> usize {
    p[0] + 1 + (p[1] + 1) * 324 + (p[2] + 1) * 18
}
fn normal(dir: usize) -> isize {
    STRIDE[AXES[dir][0]] * if dir.is_multiple_of(2) { -1 } else { 1 }
}
#[derive(Default)]
struct Scratch {
    cells: Vec<Cell>,
    mask: Vec<PackedQuad>,
    plane_dirty: [u16; 6],
    buckets: [Vec<PackedQuad>; 7],
    cutout_buckets: [Vec<PackedQuad>; 7],
}
thread_local! { static SCRATCH:RefCell<Scratch>=RefCell::default(); }
impl Scratch {
    fn fill(
        &mut self,
        n: &SectionNeighborhood,
        center: &bta_world::ChunkSection,
        table: &BlockTable,
        leaf_shadow: bool,
    ) {
        if self.cells.len() != 18 * 18 * 18 {
            self.cells.resize(
                18 * 18 * 18,
                Cell {
                    id: 0,
                    meta: 0,
                    opaque: false,
                    light: 0,
                    ao: 0,
                },
            );
        }
        // Fast path for the 4096 interior cells: direct slice reads from `center`.
        for y in 0..16usize {
            let cy_base = (y + 1) * 324;
            let sy_base = y * 256;
            for z in 0..16usize {
                let row = cy_base + (z + 1) * 18 + 1;
                let srow = sy_base + z * 16;
                for x in 0..16usize {
                    let i = srow + x;
                    let id = center.blocks[i] & 0x3fff;
                    let shift = (i & 1) << 2;
                    let sky = (center.sky_light[i >> 1] >> shift) & 15;
                    let blk = (center.block_light[i >> 1] >> shift) & 15;
                    let opaque = table.is_opaque(id);
                    self.cells[row + x] = Cell {
                        id,
                        meta: center.data[i],
                        opaque,
                        light: render_light(
                            n,
                            table,
                            id,
                            x as i32,
                            y as i32,
                            z as i32,
                            (sky << 4) | blk,
                        ),
                        ao: cell_ao(id, opaque, leaf_shadow),
                    };
                }
            }
        }
        // Border shell (1736 cells where at least one coordinate is -1 or 16).
        let sample = |x: i32, y: i32, z: i32| -> Cell {
            let (id, meta) = n.get(x >> 4, y >> 4, z >> 4).map_or((0, 0), |s| {
                let (lx, ly, lz) = ((x & 15) as usize, (y & 15) as usize, (z & 15) as usize);
                (s.get_block(lx, ly, lz) & 0x3fff, s.get_meta(lx, ly, lz))
            });
            let opaque = table.is_opaque(id);
            Cell {
                id,
                meta,
                opaque,
                light: render_light(n, table, id, x, y, z, n.packed_light(x, y, z)),
                ao: cell_ao(id, opaque, leaf_shadow),
            }
        };
        for y in -1i32..17 {
            let y_edge = !(0..16).contains(&y);
            let cy_base = (y + 1) as usize * 324;
            for z in -1i32..17 {
                let z_edge = !(0..16).contains(&z);
                let row = cy_base + (z + 1) as usize * 18;
                if y_edge || z_edge {
                    for x in -1i32..17 {
                        self.cells[row + (x + 1) as usize] = sample(x, y, z);
                    }
                } else {
                    self.cells[row] = sample(-1, y, z);
                    self.cells[row + 17] = sample(16, y, z);
                }
            }
        }
        if self.mask.len() != 6 * 4096 {
            self.mask.resize(6 * 4096, PackedQuad::default());
        }
        self.plane_dirty = [0; 6];
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        for bucket in &mut self.cutout_buckets {
            bucket.clear();
        }
    }
}
struct BlockMesh<'a> {
    scratch: &'a mut Scratch,
    mesh: &'a mut SectionMesh,
    assets: &'a PreparedAssets,
    table: &'a BlockTable,
    p: [usize; 3],
    model_offset: Vec3,
    index: usize,
    id: u16,
    meta: u8,
    visual: BlockVisual,
    tint: u32,
    greedy: bool,
    connected_glass: bool,
    leaves_quality: LeavesQuality,
    smooth_lighting: bool,
    item: bool,
    moving: Option<MovingModel>,
}
/// Attached translation from BTA's BlockModelGenericShifted. Arithmetic wraps as a Java long.
fn plant_offset(section: SectionPos, local: [usize; 3]) -> Vec3 {
    let [x, y, z] = std::array::from_fn(|i| {
        i64::from([section.x, section.y, section.z][i]) * 16 + local[i] as i64
    });
    let seed = (x * 3_129_871) ^ (z * 116_129_781) ^ y;
    let mixed = seed
        .wrapping_mul(seed)
        .wrapping_mul(42_317_861)
        .wrapping_add(seed.wrapping_mul(11));
    let sample = |shift: u32| ((mixed >> shift) & 15) as f32 / 15.0;
    Vec3::new(
        (sample(16) - 0.5) * 0.5,
        (sample(20) - 1.0) * 0.2,
        (sample(24) - 0.5) * 0.5,
    )
}

impl BlockMesh<'_> {
    fn neighbor(&self, dir: usize) -> Cell {
        self.scratch.cells[self.index.wrapping_add_signed(normal(dir))]
    }
    fn hidden(&self, dir: usize) -> bool {
        let n = self.neighbor(dir);
        // BlockModelFluid.shouldSideBeRendered always exposes the surface
        // below a different material, even when the block overhead is opaque.
        if self.visual.archetype == Archetype::Fluid {
            return fluids::same_fluid(self.id, n.id) || (dir != 1 && n.opaque);
        }
        n.opaque
            || match self.leaves_quality {
                LeavesQuality::Fast => self.id == n.id && (290..=300).contains(&self.id),
                // Cull shared faces across species as well as within a single leaf type.
                LeavesQuality::Smart => {
                    (290..=300).contains(&self.id) && (290..=300).contains(&n.id)
                }
                LeavesQuality::Fancy => false,
            }
            || (self.visual.archetype == Archetype::Cube
                && (self.visual.render_layer == 1 || matches!(self.id, 190..=192))
                && self.id == n.id)
    }
    fn transparent(&self) -> bool {
        self.visual.render_layer == 1 && !matches!(self.id, FLUID_LAVA_FLOWING | FLUID_LAVA_STILL)
    }
    fn cell_at(&self, dx: isize, dy: isize, dz: isize) -> Cell {
        let offset = dx * STRIDE[0] + dy * STRIDE[1] + dz * STRIDE[2];
        self.scratch.cells[self.index.wrapping_add_signed(offset)]
    }
}
fn greedy_plane(
    mask: &mut [PackedQuad],
    opaque_out: &mut Vec<PackedQuad>,
    cutout_out: &mut Vec<PackedQuad>,
    layer_has_alpha: &[bool],
) {
    // All quads in the greedy mask are block-aligned, so bits 15..32 hold extra AO + dir + flip + flag.
    let same = |a: PackedQuad, b: PackedQuad| a.0[1..] == b.0[1..] && a.0[0] >> 15 == b.0[0] >> 15;
    for i in 0..256 {
        let q = mask[i];
        if q.0[1] == 0 {
            continue;
        }
        let f = q.unpack();
        let equal = |a: usize, b: usize| f.ao[a] == f.ao[b] && f.light[a] == f.light[b];
        let flat_x = equal(0, 1) && equal(2, 3);
        let flat_y = equal(0, 3) && equal(1, 2);
        let mut w = 1;
        while flat_x && i % 16 + w < 16 && same(mask[i + w], q) {
            w += 1;
        }
        let mut h = 1;
        while flat_y && i / 16 + h < 16 && (0..w).all(|x| same(mask[i + h * 16 + x], q)) {
            h += 1;
        }
        for y in 0..h {
            mask[i + y * 16..i + y * 16 + w].fill(PackedQuad::default());
        }
        let mut q = f;
        q.size = [(w * 16) as u16, (h * 16) as u16];
        let packed = PackedQuad::pack(q);
        if layer_has_alpha
            .get(q.layer as usize)
            .copied()
            .unwrap_or(false)
        {
            cutout_out.push(packed);
        } else {
            opaque_out.push(packed);
        }
    }
}
pub fn mesh_section(
    n: &SectionNeighborhood,
    assets: &PreparedAssets,
    table: &BlockTable,
    season: SeasonState,
    options: MeshOptions,
) -> SectionMesh {
    mesh_section_lit(n, assets, table, season, options, true)
}
fn mesh_section_lit(
    n: &SectionNeighborhood,
    assets: &PreparedAssets,
    table: &BlockTable,
    season: SeasonState,
    options: MeshOptions,
    smooth_lighting: bool,
) -> SectionMesh {
    let mut mesh = SectionMesh::default();
    let Some(center) = n.get(0, 0, 0).filter(|s| !s.is_empty()) else {
        return mesh;
    };
    SCRATCH.with_borrow_mut(|scratch| {
        scratch.fill(n, center, table, options.leaf_shadow);
        let mut palettes: [Option<[u32; 256]>; 16] = [None; 16];
        for (i, &raw) in center.blocks.iter().enumerate() {
            let id = raw & 0x3fff;
            if id == 0 {
                continue;
            }
            let p = [i % 16, i / 256, i / 16 % 16];
            let index = cell_index(p);
            let meta = center.data[i];
            let visual = *assets
                .visuals
                .for_quality(id, meta, options.leaves_quality, false);
            // Solid interior blocks have no visible surfaces.
            if table.is_opaque(id)
                && visual.archetype == Archetype::Cube
                && (0..6).all(|d| scratch.cells[index.wrapping_add_signed(normal(d))].opaque)
            {
                continue;
            }
            let tint = if visual.tint == TintSource::None
                || (visual.tint == TintSource::Water && !options.biome_water)
            {
                0xffffff
            } else {
                palettes[visual.tint as usize]
                    .get_or_insert_with(|| tint_palette(&assets.colormaps, visual.tint, n, season))
                    [p[2] + 16 * p[0]]
            };
            BlockMesh {
                scratch,
                mesh: &mut mesh,
                assets,
                table,
                p,
                model_offset: if matches!(id, 320 | 321 | 323) {
                    plant_offset(n.pos, p)
                } else {
                    Vec3::ZERO
                },
                index,
                id,
                meta,
                visual,
                tint,
                greedy: options.greedy_meshing,
                connected_glass: options.connected_glass,
                leaves_quality: options.leaves_quality,
                smooth_lighting,
                item: false,
                moving: None,
            }
            .emit(n.pos);
        }
        for dir in 0..7 {
            if options.greedy_meshing && dir < 6 {
                let mut dirty = scratch.plane_dirty[dir];
                while dirty != 0 {
                    let slice = dirty.trailing_zeros() as usize;
                    dirty &= dirty - 1;
                    let base = dir * 4096 + slice * 256;
                    greedy_plane(
                        &mut scratch.mask[base..base + 256],
                        &mut scratch.buckets[dir],
                        &mut scratch.cutout_buckets[dir],
                        &assets.atlas.layer_has_alpha,
                    );
                }
            }
            let start = mesh.quads.len() as u32;
            mesh.quads.append(&mut scratch.buckets[dir]);
            mesh.buckets[dir] = start..mesh.quads.len() as u32;
            let cstart = mesh.cutout_quads.len() as u32;
            mesh.cutout_quads.append(&mut scratch.cutout_buckets[dir]);
            mesh.cutout_buckets[dir] = cstart..mesh.cutout_quads.len() as u32;
        }
    });
    mesh.compute_aabb();
    mesh
}
/// Reuse the terrain model/archetype implementation for the standalone item.
pub(crate) fn item_vertices(
    assets: &PreparedAssets,
    table: &BlockTable,
    id: u16,
    meta: u8,
    leaves_quality: LeavesQuality,
) -> Vec<CustomVertex> {
    standalone_vertices(assets, table, id, meta, leaves_quality, None)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MovingModel {
    Block,
    HalfHead,
}

pub(crate) fn standalone_vertices(
    assets: &PreparedAssets,
    table: &BlockTable,
    id: u16,
    meta: u8,
    leaves_quality: LeavesQuality,
    moving: Option<MovingModel>,
) -> Vec<CustomVertex> {
    let mut mesh = SectionMesh::default();
    SCRATCH.with_borrow_mut(|scratch| {
        let p = [0; 3];
        let index = cell_index(p);
        scratch.cells.clear();
        scratch.cells.resize(
            18 * 18 * 18,
            Cell {
                id: AIR,
                meta: 0,
                opaque: false,
                light: 0xff,
                ao: 0,
            },
        );
        scratch.cells[index].id = id;
        scratch.cells[index].meta = meta;
        BlockMesh {
            scratch,
            mesh: &mut mesh,
            assets,
            table,
            p,
            model_offset: Vec3::ZERO,
            index,
            id,
            meta,
            visual: *assets.visuals.for_quality(id, meta, leaves_quality, true),
            tint: 0,
            greedy: false,
            connected_glass: false,
            leaves_quality: LeavesQuality::Fancy,
            smooth_lighting: false,
            item: moving.is_none(),
            moving,
        }
        .emit(SectionPos::default());
    });
    mesh.custom_opaque.append(&mut mesh.custom_translucent);
    mesh.custom_opaque
}
pub(crate) struct MeshResult {
    pub pos: SectionPos,
    pub(crate) revision: u64,
    pub(crate) day: i64,
    pub(crate) mesh: SectionMesh,
    cancelled: Arc<AtomicBool>,
}
impl MeshResult {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}
pub(crate) struct MeshJob {
    pub(crate) n: SectionNeighborhood,
    pub(crate) assets: Arc<PreparedAssets>,
    pub(crate) table: Arc<BlockTable>,
    pub(crate) season: SeasonState,
    pub(crate) options: MeshOptions,
    pub(crate) smooth_lighting: bool,
    pub(crate) cancelled: Arc<AtomicBool>,
}
pub(crate) struct MeshWorkerPool {
    pool: rayon::ThreadPool,
    tx: Sender<MeshResult>,
    pub(crate) rx: Receiver<MeshResult>,
}
impl MeshWorkerPool {
    pub(crate) fn threads(&self) -> usize {
        self.pool.current_num_threads()
    }
    pub(crate) fn new(threads: usize) -> anyhow::Result<Self> {
        let (tx, rx) = crossbeam_channel::unbounded();
        Ok(Self {
            pool: rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .thread_name(|n| format!("bta-mesh-{n}"))
                .build()?,
            tx,
            rx,
        })
    }
    pub(crate) fn submit(&self, job: MeshJob) {
        let MeshJob {
            n,
            assets,
            table,
            season,
            options,
            smooth_lighting,
            cancelled,
        } = job;
        let tx = self.tx.clone();
        self.pool.spawn(move || {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            let mesh = mesh_section_lit(&n, &assets, &table, season, options, smooth_lighting);
            let result = MeshResult {
                pos: n.pos,
                revision: n.revision,
                day: season.time.div_euclid(24000),
                mesh,
                cancelled,
            };
            if !result.is_cancelled() {
                let _ = tx.send(result);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model_fixture_mesh(
        assets: &PreparedAssets,
        table: &BlockTable,
        id: u16,
        meta: u8,
    ) -> SectionMesh {
        use bta_core::chunk::{ChunkData, ChunkSection};
        use bta_world::{World, WorldType};

        let mut section = ChunkSection::new(0);
        section.set_block(8, 8, 8, id);
        section.set_meta(8, 8, 8, meta);
        let mut chunk = ChunkData::default();
        chunk.sections[0] = Some(Box::new(section));
        let mut world = World::new(0, WorldType::Empty);
        world.insert_chunk(chunk, false);
        let neighborhood = world.snapshot_section_3x3(SectionPos::default()).unwrap();
        mesh_section_lit(
            &neighborhood,
            assets,
            table,
            SeasonState::new(0),
            MeshOptions::default(),
            true,
        )
    }

    #[test]
    fn mesher_leaves_glass_and_lighting_occlusion() {
        {
            use bta_assets::models::LeavesQuality::{Fancy, Smart};
            use bta_core::chunk::{ChunkData, ChunkSection};
            use bta_world::{World, WorldType};

            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let assets = PreparedAssets::load(&cache).unwrap();
            let table = BlockTable::from_registry(&assets.registry);
            let visuals = &assets.visuals;
            for id in 330..=335 {
                for count in 0..4 {
                    let meta = (count << 5) | 0x9f;
                    let model = visuals.model(visuals.get(id, meta)).unwrap();
                    assert!(model.id.ends_with(&format!("/{count}")), "{}", model.id);
                }
            }
            for meta in 16..=255 {
                assert_eq!(visuals.get(880, meta), visuals.get(880, meta % 3));
            }
            for (id, meta, item, suffix) in [
                (297, 15, false, "cherry_overlay_flowering"),
                (297, 16, false, "cherry_overlay"),
                (297, 0, true, "cherry_overlay"),
                (298, 16, false, "cacao_overlay_stage0"),
                (298, 255, false, "cacao_overlay_stage3"),
                (298, 0, true, "cacao_overlay_stage3"),
                (691, 1, false, "crops_pumpkin/stage1"),
                (691, 255, false, "crops_pumpkin/stage3"),
            ] {
                let overlay = visuals.plant_overlay(id, meta, item).unwrap();
                assert!(overlay.id.ends_with(suffix), "{}", overlay.id);
            }
            assert!(visuals.plant_overlay(691, 0, false).is_none());
            assert!(visuals.plant_overlay(691, 1, true).is_none());
            assert!(visuals.plant_overlay(298, 15, false).is_none());
            let pumpkin = model_fixture_mesh(&assets, &table, 691, 0);
            assert_eq!(pumpkin.leaf_faces.len(), 24);
            let tip = pumpkin
                .leaf_faces
                .iter()
                .map(|v| v.pos[0])
                .fold(f32::NEG_INFINITY, f32::max);
            assert!((tip - 9.258831).abs() < 1e-5, "{tip}");
            // The half-height south face has non-default UVs. It still needs
            // backface culling through the holes in the top of the layer.
            let layer = model_fixture_mesh(&assets, &table, 721, 3);
            assert_eq!(layer.leaf_faces.len(), 6);
            let mut section = ChunkSection::new(0);
            section.set_block(8, 8, 8, 290);
            section.set_block(9, 9, 8, 290);
            let mut chunk = ChunkData::default();
            chunk.sections[0] = Some(Box::new(section));
            let mut world = World::new(0, WorldType::Empty);
            world.insert_chunk(chunk, false);
            let neighborhood = world.snapshot_section_3x3(SectionPos::default()).unwrap();

            for quality in [Fancy, Smart] {
                let mesh = mesh_section_lit(
                    &neighborhood,
                    &assets,
                    &table,
                    SeasonState::new(0),
                    MeshOptions {
                        leaves_quality: quality,
                        ..Default::default()
                    },
                    true,
                );
                let mut normals = Vec::new();
                for q in &mesh.cutout_quads {
                    let f = q.unpack();
                    if f.direction == 1 && f.origin[1] == 9 * 16 && f.origin[0] < 9 * 16 {
                        normals.push(1.0f32);
                    }
                }
                for tri in mesh.leaf_faces.as_chunks::<3>().0 {
                    let [a, b, c] = std::array::from_fn(|i| Vec3::from(tri[i].pos));
                    if a.y == 9. && b.y == 9. && c.y == 9. && (a.x + b.x + c.x) < 27. {
                        normals.push((b - a).cross(c - a).y);
                    }
                }
                assert!(normals.contains(&1.));
                assert_eq!(normals.contains(&-1.), quality == Smart);
            }
        }
        {
            use LeavesQuality::{Fancy, Fast, Smart};
            use bta_core::chunk::{ChunkData, ChunkSection};
            use bta_world::{World, WorldType};

            if bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root()).is_none() {
                return;
            }
            let assets = PreparedAssets::load_default().unwrap();
            let table = BlockTable::from_registry(&assets.registry);
            for split in [false, true] {
                for neighbor_id in [290, 293] {
                    let mut world = World::new(0, WorldType::Empty);
                    let mut chunk = ChunkData::default();
                    let mut section = ChunkSection::new(0);
                    section.set_block(if split { 15 } else { 8 }, 8, 8, 290);
                    if split {
                        let mut neighbor = ChunkData {
                            x_pos: 1,
                            ..Default::default()
                        };
                        let mut neighbor_section = ChunkSection::new(0);
                        neighbor_section.set_block(0, 8, 8, neighbor_id);
                        neighbor.sections[0] = Some(Box::new(neighbor_section));
                        world.insert_chunk(neighbor, false);
                    } else {
                        section.set_block(9, 8, 8, neighbor_id);
                    }
                    chunk.sections[0] = Some(Box::new(section));
                    world.insert_chunk(chunk, false);
                    let sections: Vec<_> = (0..=i32::from(split))
                        .map(|x| {
                            world
                                .snapshot_section_3x3(SectionPos { x, y: 0, z: 0 })
                                .unwrap()
                        })
                        .collect();
                    let fast_faces = if neighbor_id == 290 { 10 } else { 12 };
                    // The Smart model draws both sides of each exposed face.
                    for (quality, expected) in [(Fast, fast_faces), (Smart, 20), (Fancy, 12)] {
                        let faces: usize = sections
                            .iter()
                            .map(|section| {
                                let mesh = mesh_section_lit(
                                    section,
                                    &assets,
                                    &table,
                                    SeasonState::new(0),
                                    MeshOptions {
                                        leaves_quality: quality,
                                        greedy_meshing: false,
                                        ..Default::default()
                                    },
                                    true,
                                );
                                mesh.quads.len()
                                    + mesh.cutout_quads.len()
                                    + mesh.leaf_faces.len() / 6
                            })
                            .sum();
                        assert_eq!(
                            faces, expected,
                            "{quality:?}, neighbor {neighbor_id}, split {split}"
                        );
                    }
                }
            }
        }
        {
            use bta_core::chunk::{ChunkData, ChunkSection};
            use bta_world::{World, WorldType};

            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let assets = PreparedAssets::load(&cache).unwrap();
            let table = BlockTable::from_registry(&assets.registry);
            for (first, material) in [(270, "water"), (272, "lava"), (1062, "acid")] {
                assert!(fluids::same_fluid(first, first + 1));
                let layer = assets
                    .atlas
                    .layer(&format!("minecraft:block/fluid/{material}/flowing"));
                assert_ne!(layer, 0);
                for id in [first, first + 1] {
                    let mesh = model_fixture_mesh(&assets, &table, id, 0);
                    let faces = mesh
                        .quads
                        .iter()
                        .chain(&mesh.cutout_quads)
                        .chain(&mesh.translucent_quads)
                        .map(|q| q.unpack());
                    assert_eq!(faces.clone().count(), 6, "{material} {id}");
                    assert!(faces.clone().all(|q| q.fluid_uv));
                    assert_eq!(
                        faces
                            .filter(|q| q.direction >= 2 && q.layer == layer)
                            .count(),
                        4
                    );
                    // Debug rows and saved blocks can carry flags above the depth nibble.
                    for meta in [2u8, 0x82, 0x93, 0xf5, 7, 0x97, 0x98] {
                        let mesh = model_fixture_mesh(&assets, &table, id, meta);
                        let packed = mesh
                            .quads
                            .iter()
                            .chain(&mesh.cutout_quads)
                            .chain(&mesh.translucent_quads)
                            .map(|q| q.unpack())
                            .filter(|q| q.direction == 1)
                            .map(|q| f32::from(q.origin[1]) / 16.);
                        let top = mesh
                            .custom_opaque
                            .iter()
                            .chain(&mesh.custom_translucent)
                            .map(|v| v.pos[1])
                            .chain(packed)
                            .reduce(f32::max);
                        let height = match meta & 15 {
                            1..=7 => f32::from(7 - (meta & 15)) / 32.,
                            _ => 0.6875,
                        };
                        assert_eq!(top, Some(8. + height.max(0.015)), "{material} {id}:{meta}");
                    }
                    // Level 2 yields a non-integer height in sixteenths.
                    let slope = model_fixture_mesh(&assets, &table, id, 2);
                    let vertices = slope.custom_opaque.iter().chain(&slope.custom_translucent);
                    assert_eq!(vertices.clone().count(), 36, "{material} {id}");
                    assert!(vertices.skip(12).all(|v| v.tex_layer == u32::from(layer)));
                }
            }
            // A recessed water top survives a solid ceiling. Stacked
            // flowing/still water has no internal surface.
            for above in [STONE, FLUID_WATER_FLOWING] {
                let mut section = ChunkSection::new(0);
                for x in 7..=9 {
                    for z in 7..=9 {
                        section.set_block(x, 8, z, FLUID_WATER_STILL);
                    }
                }
                section.set_block(8, 9, 8, above);
                let mut chunk = ChunkData::default();
                chunk.sections[0] = Some(Box::new(section));
                let mut world = World::new(0, WorldType::Empty);
                world.insert_chunk(chunk, false);
                let mesh = mesh_section(
                    &world.snapshot_section_3x3(SectionPos::default()).unwrap(),
                    &assets,
                    &table,
                    SeasonState::new(0),
                    MeshOptions::default(),
                );
                let tops = mesh
                    .translucent_quads
                    .iter()
                    .map(|q| q.unpack())
                    .filter(|q| q.direction == 1 && matches!(q.origin, [128, 142 | 144, 128]))
                    .count();
                assert_eq!(tops, usize::from(above == STONE));
            }
            for (id, material) in [(890, "chain"), (891, "paper"), (892, "steel")] {
                let mesh = model_fixture_mesh(&assets, &table, id, 0);
                let layer = assets
                    .atlas
                    .layer(&format!("minecraft:block/fence_{material}/column"));
                assert_eq!(mesh.leaf_faces.len(), 36, "{material}");
                assert!(
                    mesh.leaf_faces
                        .iter()
                        .all(|v| v.tex_layer == u32::from(layer))
                );

                // Three in a row have two endpoint posts and four double-sided half panels.
                let mut section = ChunkSection::new(0);
                for x in 7..=9 {
                    section.set_block(x, 8, 8, id);
                }
                let mut chunk = ChunkData::default();
                chunk.sections[0] = Some(Box::new(section));
                let mut world = World::new(0, WorldType::Empty);
                world.insert_chunk(chunk, false);
                let mesh = mesh_section(
                    &world.snapshot_section_3x3(SectionPos::default()).unwrap(),
                    &assets,
                    &table,
                    SeasonState::new(0),
                    MeshOptions::default(),
                );
                assert_eq!(mesh.leaf_faces.len(), 2 * 36 + 4 * 12, "{material}");
            }
            let spikes = model_fixture_mesh(&assets, &table, 550, 0);
            let side = u32::from(assets.atlas.layer("minecraft:block/spikes/side"));
            assert_eq!(
                spikes
                    .leaf_faces
                    .iter()
                    .filter(|v| v.tex_layer == side)
                    .count(),
                72
            );
            // The inside wall next to stone must receive the basket's light.
            {
                let mut section = ChunkSection::new(0);
                section.set_block(8, 8, 8, BASKET);
                section.set_sky_light(8, 8, 8, 15);
                section.set_block(8, 8, 7, STONE);
                let mut chunk = ChunkData::default();
                chunk.sections[0] = Some(Box::new(section));
                let mut world = World::new(0, WorldType::Empty);
                // The fallback table treats unknown blocks as solid. Java's
                // BlockLogicBasket.isSolidRender() is false.
                world.blocks = table.clone();
                world.insert_chunk(chunk, false);
                let pos = bta_world::BlockPos { x: 8, y: 8, z: 8 };
                assert_eq!(
                    basket_fill_lighting(&world, pos, false, true),
                    [(0xf0, 255); 4]
                );
                assert_eq!(
                    basket_fill_lighting(&world, pos, true, true),
                    [(0x70, 195), (0x70, 195), (0x30, 255), (0x30, 255)]
                );
                let mesh = mesh_section(
                    &world.snapshot_section_3x3(SectionPos::default()).unwrap(),
                    &assets,
                    &table,
                    SeasonState::new(0),
                    MeshOptions::default(),
                );
                let side = u32::from(assets.atlas.layer("minecraft:block/basket/side"));
                assert!(
                    mesh.leaf_faces
                        .as_chunks::<6>()
                        .0
                        .iter()
                        .any(|face| face.iter().all(|v| v.tex_layer == side
                            && v.pos[2] == 8.0625
                            && v.light_and_shade & 0xf0 != 0
                            && v.light_and_shade & 0xff00 != 0))
                );
            }
            for glass in [190, 192] {
                let mut section = ChunkSection::new(0);
                section.set_block(8, 8, 8, glass);
                section.set_block(9, 8, 8, glass);
                let mut chunk = ChunkData::default();
                chunk.sections[0] = Some(Box::new(section));
                let mut world = World::new(0, WorldType::Empty);
                world.insert_chunk(chunk, false);
                let neighborhood = world.snapshot_section_3x3(SectionPos::default()).unwrap();
                let mesh = mesh_section_lit(
                    &neighborhood,
                    &assets,
                    &table,
                    SeasonState::new(0),
                    MeshOptions {
                        greedy_meshing: false,
                        ..Default::default()
                    },
                    true,
                );
                assert_eq!(
                    (mesh.quads.len() + mesh.cutout_quads.len()) * 6 + mesh.custom_opaque.len(),
                    60,
                    "glass {glass}"
                );
            }
            for block in [820, 821, 827] {
                assert!(table.is_opaque(block));
                assert_eq!(cell_ao(block, true, true), 0);
            }
            assert_eq!(cell_ao(822, true, true), 10); // Solid rubyglass block has ordinary AO.
            for (meta, shape) in [(0, "bud"), (9, "bottom"), (18, "top"), (24, "bud")] {
                let growth = model_fixture_mesh(&assets, &table, 825, meta);
                let layer = assets
                    .atlas
                    .layer(&format!("minecraft:block/rubyglass/growth/{shape}"));
                assert!(growth.quads.is_empty());
                // Cull the reversed UVs on the back of each crossed plane.
                assert_eq!(growth.leaf_faces.len(), 24);
                assert!(
                    growth
                        .leaf_faces
                        .iter()
                        .all(|v| v.tex_layer == u32::from(layer))
                );
            }
        }
        {
            use bta_core::chunk::{ChunkData, ChunkSection};
            use bta_world::{World, WorldType};

            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let assets = PreparedAssets::load(&cache).unwrap();
            let table = BlockTable::from_registry(&assets.registry);
            assert_eq!(table.light_emission(233), 9);
            let mut section = ChunkSection::new(0);
            section.set_block(8, 8, 8, 233);
            section.set_block(7, 9, 8, STONE);
            let mut chunk = ChunkData::default();
            chunk.sections[0] = Some(Box::new(section));
            let mut world = World::new(0, WorldType::Empty);
            world.insert_chunk(chunk, false);
            let neighborhood = world.snapshot_section_3x3(SectionPos::default()).unwrap();
            let mesh = mesh_section_lit(
                &neighborhood,
                &assets,
                &table,
                SeasonState::new(0),
                MeshOptions::default(),
                true,
            );
            let faces: Vec<_> = mesh
                .quads
                .iter()
                .chain(&mesh.cutout_quads)
                .chain(&mesh.translucent_quads)
                .map(|q| q.unpack())
                .filter(|q| q.direction == 1 && q.origin == [128, 144, 128])
                .collect();
            let top = |texture| {
                faces
                    .iter()
                    .find(|q| q.layer == assets.atlas.layer(texture))
                    .unwrap()
            };
            let lava = top("minecraft:block/fluid/lava/still");
            assert!(!lava.fluid_uv, "pumice uses the full unrotated lava sprite");
            assert_eq!(lava.ao, [0; 4]);
            assert!(lava.light.iter().all(|n| n & 15 == 15));
            let overlay = top("minecraft:block/pumice_overlay");
            assert_eq!(overlay.ao, [1, 0, 0, 1]);
            assert!(overlay.light.iter().all(|n| n & 15 == 9));
        }
        {
            let mut cells = vec![
                Cell {
                    id: AIR,
                    meta: 0,
                    opaque: false,
                    light: 0xfa,
                    ao: 0,
                };
                18 * 18 * 18
            ];
            let base = cell_index([8, 8, 8]);
            let solid = Cell {
                id: STONE,
                meta: 0,
                opaque: true,
                light: 0,
                ao: 10,
            };
            cells[base - 1] = solid;
            let (light, ao) = smooth(&cells, base, 1, 0, 10.);
            assert_eq!(light, [0xfa; 4]);
            assert_eq!(ao, [1.0, 0.0, 0.0, 1.0]);
            cells[base - 18] = solid;
            let (light, ao) = smooth(&cells, base, 1, 0, 10.);
            assert_eq!(light, [0xfa; 4]);
            assert_eq!(ao, [3.0, 1.0, 0.0, 1.0]);
        }
        {
            use bta_assets::Colormap;
            use bta_core::chunk::ChunkData;
            use bta_world::{World, WorldType};

            let mut world = World::new(0, WorldType::Flat);
            for (x, z) in [(0, 0), (1, 0), (1, 1)] {
                let mut chunk = ChunkData {
                    x_pos: x,
                    z_pos: z,
                    temperature_map: [1.; 256],
                    humidity_map: [1.; 256],
                    ..Default::default()
                };
                if (x, z) == (1, 0) {
                    chunk.humidity_map[7] = 0.; // Local (0, 7), z-major.
                }
                if (x, z) == (1, 1) {
                    chunk.temperature_map[0] = 0.;
                }
                world.insert_chunk(chunk, false);
            }
            let mut maps = Colormaps::default();
            for name in ["grass", "oak"] {
                // At day 0 the colormap is halfway between winter and spring.
                for (season, scale) in [("winter", 1), ("spring", 3)] {
                    maps.maps.insert(
                        format!("{name}/overworld_{season}"),
                        Colormap {
                            width: 2,
                            height: 2,
                            pixels: vec![0, 0, 0x240000 * scale, 0x002400 * scale],
                        },
                    );
                }
            }
            let west = world.snapshot_section_3x3(SectionPos::default()).unwrap();
            let east = world
                .snapshot_section_3x3(SectionPos { x: 1, y: 0, z: 0 })
                .unwrap();
            for source in [TintSource::Grass, TintSource::Foliage] {
                let west = tint_palette(&maps, source, &west, SeasonState::new(0));
                let east = tint_palette(&maps, source, &east, SeasonState::new(0));
                assert_eq!(west[7 + 16 * 14], 0);
                assert_eq!(west[7 + 16 * 15], 0x080000);
                assert_eq!(east[7], 0x080000);
                assert_eq!(west[15 + 16 * 15], 0x000800);
            }
        }
        {
            use geometry::connected_glass_mask;
            // Glass above and to the east only.
            let same = |d: usize| matches!(d, 1 | 5);
            // South face: left is west, right is east -> up | right.
            assert_eq!(connected_glass_mask(3, same), 1 | 8);
            // North face mirrors: east is on the left.
            assert_eq!(connected_glass_mask(2, same), 1 | 4);
            // West face: north left, south right; east is behind it.
            assert_eq!(connected_glass_mask(4, same), 1);
            // Top face: north up, south down, west left, east right.
            assert_eq!(connected_glass_mask(1, same), 8);
            assert_eq!(connected_glass_mask(0, |_| true), 15);
        }
        {
            assert_eq!(cell_ao(290, false, true), 8); // Oak leaves.
            assert_eq!(cell_ao(290, false, false), 0);
            assert_eq!(cell_ao(STONE, true, false), 10);
        }
        {
            use bta_core::chunk::ChunkData;
            use bta_world::{BlockPos, World, WorldType};

            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let assets = PreparedAssets::load(&cache).unwrap();
            let table = BlockTable::from_registry(&assets.registry);
            assert!(!table.is_opaque(700));
            assert!(table.is_lit_interior_surface(700));
            let face_sky = |mesh: &SectionMesh, origin: [u16; 3], direction: u8| {
                mesh.quads
                    .iter()
                    .chain(&mesh.cutout_quads)
                    .map(|q| q.unpack())
                    .filter(|q| q.direction == direction && q.origin == origin)
                    .flat_map(|q| q.light)
                    .map(|light| light >> 4)
                    .collect::<Vec<_>>()
            };
            let mut world = World::new(0, WorldType::Empty);
            world.blocks = table.clone();
            world.insert_chunk(ChunkData::default(), false);
            world.insert_chunk(
                ChunkData {
                    x_pos: 1,
                    ..Default::default()
                },
                false,
            );
            // Interior: opaque stone beside farmland in daylight.
            assert!(world.set_block(BlockPos { x: 8, y: 8, z: 8 }, STONE, 0));
            assert!(world.set_block(BlockPos { x: 9, y: 8, z: 8 }, 700, 0));
            assert_eq!(
                world.packed_light(BlockPos { x: 9, y: 8, z: 8 }),
                0,
                "farmland stores no light of its own"
            );
            assert_eq!(
                world.packed_light(BlockPos { x: 9, y: 9, z: 8 }),
                0xf0,
                "air above farmland stays daylit"
            );
            let interior = mesh_section_lit(
                &world.snapshot_section_3x3(SectionPos::default()).unwrap(),
                &assets,
                &table,
                SeasonState::new(0),
                MeshOptions {
                    greedy_meshing: false,
                    ..Default::default()
                },
                true,
            );
            let stone_face = face_sky(&interior, [9 * 16, 8 * 16, 8 * 16], 5);
            assert!(
                !stone_face.is_empty(),
                "stone east face beside farmland should be meshed"
            );
            assert!(
                stone_face.iter().all(|&sky| sky >= 14),
                "stone face beside farmland sampled dark light {stone_face:?}"
            );
            // Section border: farmland at local x=15, stone in the next chunk.
            assert!(world.set_block(BlockPos { x: 15, y: 8, z: 8 }, 700, 0));
            assert!(world.set_block(BlockPos { x: 16, y: 8, z: 8 }, STONE, 0));
            assert_eq!(world.packed_light(BlockPos { x: 15, y: 8, z: 8 }), 0);
            let border = mesh_section_lit(
                &world
                    .snapshot_section_3x3(SectionPos { x: 1, y: 0, z: 0 })
                    .unwrap(),
                &assets,
                &table,
                SeasonState::new(0),
                MeshOptions {
                    greedy_meshing: false,
                    ..Default::default()
                },
                true,
            );
            let border_face = face_sky(&border, [0, 8 * 16, 8 * 16], 4);
            assert!(
                !border_face.is_empty(),
                "stone west face beside border farmland should be meshed"
            );
            assert!(
                border_face.iter().all(|&sky| sky >= 14),
                "border stone face beside farmland sampled dark light {border_face:?}"
            );
        }
    }

    #[test]
    fn mesher_attached_state_models_and_greedy_quads() {
        {
            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let assets = PreparedAssets::load(&cache).unwrap();
            let table = BlockTable::from_registry(&assets.registry);
            let mesh = |id, meta| model_fixture_mesh(&assets, &table, id, meta);
            for (base, kind) in [(520, 0), (521, 8), (524, 16)] {
                for dir in 0..6 {
                    let meta = kind | dir;
                    let visual = |data| assets.visuals.get(base, data).model;
                    assert_eq!(visual(meta | 128), visual(dir));
                    assert_eq!(visual(meta | 192), visual(dir | 8));
                    assert_ne!(visual(meta | 128), visual(meta | 192));
                    let moving = |block, data, model| {
                        standalone_vertices(
                            &assets,
                            &table,
                            block,
                            data,
                            Default::default(),
                            Some(model),
                        )
                    };
                    assert!(!moving(base as u16, meta | 192, MovingModel::Block).is_empty());
                    let head = if base == 524 { 525 } else { 522 };
                    // The open shaft has four sides. Its far wall must be culled
                    // when looking into the exposed end of a detached head.
                    let detached = mesh(head, meta);
                    let shaft = u32::from(assets.atlas.layer(match base {
                        524 => "minecraft:block/piston_steel/shaft",
                        _ => "minecraft:block/piston/shaft",
                    }));
                    assert_eq!(
                        detached
                            .leaf_faces
                            .iter()
                            .filter(|v| v.tex_layer == shaft)
                            .count(),
                        4 * 6,
                        "piston {base} facing {dir}"
                    );
                    let full = moving(head, meta, MovingModel::Block);
                    let half = moving(head, meta, MovingModel::HalfHead);
                    assert!(!full.is_empty() && !half.is_empty());
                    assert_ne!(
                        full.iter().map(|v| v.pos).collect::<Vec<_>>(),
                        half.iter().map(|v| v.pos).collect::<Vec<_>>()
                    );
                }
            }
            let fire_mesh = |x, y, z, support| {
                let mut section = ChunkSection::new(0);
                section.set_block(8, 8, 8, FIRE);
                section.set_block(x, y, z, support);
                let mut chunk = ChunkData::default();
                chunk.sections[0] = Some(Box::new(section));
                let mut world = World::new(0, WorldType::Empty);
                world.insert_chunk(chunk, false);
                let mesh = mesh_section(
                    &world.snapshot_section_3x3(SectionPos::default()).unwrap(),
                    &assets,
                    &table,
                    SeasonState::new(0),
                    MeshOptions::default(),
                );
                let layer = u32::from(assets.atlas.layer("minecraft:block/fire"));
                // Only walls use the two-sided pass.
                let vertices = if y == 8 {
                    mesh.custom_opaque
                } else {
                    mesh.leaf_faces
                };
                vertices
                    .into_iter()
                    .filter(|v| v.tex_layer == layer)
                    .collect::<Vec<_>>()
            };
            let fire = fire_mesh(8, 7, 8, STONE);
            assert_eq!(fire.len(), 8 * 6);
            for (index, face) in fire.as_chunks::<6>().0.iter().enumerate() {
                let [a, b, c] = std::array::from_fn(|i| Vec3::from(face[i].pos));
                let normal = (b - a).cross(c - a);
                let axis = if index % 4 < 2 { 0 } else { 2 };
                assert_eq!(
                    normal[axis] > 0.,
                    [true, false, false, true, false, true, true, false][index]
                );
                assert_eq!(face[0].uv, [if index < 4 { 1. } else { 0. }, 0.]);
            }
            for axis in [0, 2] {
                for (bottom, top) in [(0., 0.1), (1., 0.9), (0.7, 0.2), (0.3, 0.8)] {
                    assert!(
                        fire.as_chunks::<6>()
                            .0
                            .iter()
                            .any(|face| face.iter().all(|v| {
                                (v.pos[1] == 8. && v.pos[axis] == 8. + bottom)
                                    || (v.pos[1] == 9.4 && v.pos[axis] == 8. + top)
                            }))
                    );
                }
            }
            // Floating Debug braziers have no support. Only the active world model burns.
            let layer = u32::from(assets.atlas.layer("minecraft:block/fire"));
            for (id, expected) in [(631, 0), (632, fire.len())] {
                let brazier = mesh(id, 0);
                assert_eq!(brazier.leaf_faces.len(), 5 * 6 + expected);
                let flames = brazier.leaf_faces.iter().filter(|v| v.tex_layer == layer);
                assert_eq!(flames.count(), expected);
                assert!(
                    item_vertices(&assets, &table, id, 0, Default::default())
                        .iter()
                        .all(|v| v.tex_layer != layer)
                );
            }
            // Oak planks beside or above unsupported fire.
            assert_eq!(fire_mesh(7, 8, 8, 50).len(), 6);
            assert_eq!(fire_mesh(8, 9, 8, 50).len(), 12);
            // BlockModelGenericPortal: the source flag must not affect either
            // the dye or the orientation of the two template_portal faces.
            use bta_core::chunk::{ChunkData, ChunkSection};
            use bta_world::{World, WorldType};
            for (meta, color, dimension) in [
                (0, "purple", WorldType::OverworldDefault),
                (8, "white", WorldType::Nether),
                (168, "purple", WorldType::OverworldDefault),
                (168, "purple", WorldType::Nether),
                (232, "red", WorldType::Nether),
            ] {
                let layer = assets
                    .atlas
                    .layer(&format!("minecraft:block/portal_nether/{color}"));
                assert!(
                    assets
                        .atlas
                        .animations
                        .iter()
                        .any(|a| a.layer == layer && a.frame_count > 1)
                );
                for (source, axes) in [(0, &[2][..]), (1, &[0][..]), (1, &[0, 2][..])] {
                    let mut section = ChunkSection::new(0);
                    section.set_block(8, 8, 8, 830);
                    section.set_meta(8, 8, 8, meta | source | 2);
                    for &axis in axes {
                        let (x, z, bit) = if axis == 2 { (9, 8, 0) } else { (8, 9, 1) };
                        section.set_block(x, 8, z, 830);
                        section.set_meta(x, 8, z, meta | bit);
                    }
                    let mut chunk = ChunkData::default();
                    chunk.sections[0] = Some(Box::new(section));
                    let mut world = World::new(0, dimension);
                    world.insert_chunk(chunk, false);
                    let surface = mesh_section(
                        &world.snapshot_section_3x3(SectionPos::default()).unwrap(),
                        &assets,
                        &table,
                        SeasonState::new(0),
                        MeshOptions::default(),
                    );
                    let vertices = &surface.custom_translucent;
                    assert_eq!(vertices.len(), 24 * axes.len(), "portal {meta} {axes:?}");
                    assert!(vertices.iter().all(|v| v.tex_layer == u32::from(layer)));
                    for &axis in axes {
                        for plane in [8.375, 8.625] {
                            let count = vertices.iter().filter(|v| v.pos[axis] == plane).count();
                            assert_eq!(count, 12, "portal {meta} {axes:?} axis {axis}");
                        }
                    }
                }
            }
            // Check actual front planes in both packed and rotated meshes.
            for (id, flags, texture) in [
                (660, 0, "furnace_stone/idle_front"),
                (661, 0, "furnace_stone/active_front"),
                (662, 0, "furnace_blast/idle_front"),
                (663, 0, "furnace_blast/active_front"),
                (561, 0, "activator/front"),
                (561, 8, "activator/front_active"),
            ] {
                let layer = assets.atlas.layer(&format!("minecraft:block/{texture}"));
                assert_ne!(layer, 0);
                for dir in 2..=5 {
                    let m = mesh(id, flags | dir);
                    let axis = AXES[dir as usize][0];
                    let plane = 8. + f32::from(dir & 1);
                    assert!(
                        m.quads
                            .iter()
                            .chain(&m.cutout_quads)
                            .map(|q| q.unpack())
                            .any(|q| q.direction == dir && q.layer == layer)
                            || m.custom_opaque
                                .iter()
                                .filter(|v| v.tex_layer == u32::from(layer) && v.pos[axis] == plane)
                                .count()
                                == 6,
                        "{texture} direction {dir}"
                    );
                }
            }
            for meta in 0..=u8::MAX {
                let cake = assets.visuals.get(840, meta);
                assert_eq!(cake.model, assets.visuals.get(840, meta % 6).model);
            }
            // Custom faces behind the openings must be back-face culled.
            for (id, meta) in [
                (570, 4),
                (572, 7),
                (573, 0xf5),
                (590, 0),
                (591, 1),
                (594, 0xf8),
                (595, 0xfc),
                (596, 10),
                (597, 15),
            ] {
                let m = mesh(id, meta);
                assert!(m.custom_opaque.is_empty(), "{id}:{meta}");
                assert!(!m.leaf_faces.is_empty(), "{id}:{meta}");
            }
            // In the source model U increases towards the pillow (+X).
            for (dir, axis, sign) in [(0, 2, 1.), (1, 0, -1.), (2, 2, -1.), (3, 0, 1.)] {
                for (flags, half) in [(0, "foot"), (8, "head"), (12, "head")] {
                    let m = mesh(610, flags | dir);
                    let layer = assets
                        .atlas
                        .layer(&format!("minecraft:block/bed/{half}_top"));
                    let bottom = assets.atlas.layer("minecraft:block/bed/bottom");
                    let underside = m
                        .leaf_faces
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .filter(|tri| tri[0].tex_layer == u32::from(bottom));
                    assert_eq!(underside.clone().count(), 2);
                    for tri in underside {
                        let [a, b, c] = tri.map(|v| Vec3::from(v.pos));
                        assert!((b - a).cross(c - a).y < 0.);
                    }
                    let top = m
                        .leaf_faces
                        .iter()
                        .filter(|v| v.tex_layer == u32::from(layer));
                    if dir == 3 {
                        assert!(
                            m.quads
                                .iter()
                                .chain(&m.cutout_quads)
                                .any(|q| q.unpack().layer == layer)
                                || top.clone().count() == 6
                        );
                    } else {
                        assert_eq!(top.clone().count(), 6);
                    }
                    for v in top {
                        assert_eq!(v.pos[axis] - 8.5, sign * (v.uv[0] - 0.5));
                    }
                }
            }
            for (id, meta, turns, lock) in [
                (1040, 1, [1, 0, 0], false),
                (1041, 2, [0, 1, 3], false),
                (550, 8, [1, 1, 0], false),
                (550, 11, [1, 3, 0], false),
                (160, 2, [0, 3, 0], true),
                (171, 0xab, [2, 1, 0], true),
            ] {
                let visual = assets.visuals.get(id, meta);
                assert_eq!(visual.attached_rotation(meta), Some((turns, lock)));
            }
            assert!(mesh(550, 8).leaf_faces.len() > mesh(550, 9).leaf_faces.len());
            // BlockLogicChest encodes N/E/S/W in bits 0..1 and the half in 2..3.
            for (half, front, back, top) in [
                (4, "left_front", "right_back", "top_right"),
                (8, "right_front", "left_back", "top_left"),
            ] {
                for (facing, dir) in [2, 5, 3, 4].into_iter().enumerate() {
                    let meta = half | facing as u8;
                    let chest = mesh(682, meta);
                    let mut layers = [0; 6];
                    for q in &chest.quads {
                        let q = q.unpack();
                        layers[q.direction as usize] = q.layer;
                    }
                    for face in chest.custom_opaque.as_chunks::<6>().0 {
                        let d = AXES
                            .iter()
                            .enumerate()
                            .position(|(d, &[axis, _, _])| {
                                face.iter().all(|v| v.pos[axis] == 8. + (d % 2) as f32)
                            })
                            .unwrap();
                        layers[d] = face[0].tex_layer as u16;
                    }
                    let layer = |name| {
                        assets
                            .atlas
                            .layer(&format!("minecraft:block/chest/planks/{name}"))
                    };
                    let mut expected = [layer("side"); 6];
                    expected[..2].fill(layer(top));
                    expected[dir] = layer(front);
                    expected[dir ^ 1] = layer(back);
                    assert!(!expected.contains(&0));
                    assert_eq!(layers, expected, "chest meta {meta}");
                }
            }
            let painted = assets.visuals.get(683, 0x14);
            let single = assets.visuals.model(painted).unwrap();
            assert!(single.id.contains("/single/"));
            assert_eq!(
                assets.visuals.attached_model(painted, 0x14).unwrap().id,
                single.id.replace("/single/", "/left/")
            );
            assert_eq!(
                assets.visuals.attached_model(painted, 0x18).unwrap().id,
                single.id.replace("/single/", "/right/")
            );
            let end = assets.atlas.layer("minecraft:block/log/oak_top");
            assert_ne!(end, 0);
            for (meta, axis) in [(1, 2), (2, 0)] {
                let log = mesh(280, meta);
                let ends = log
                    .custom_opaque
                    .iter()
                    .filter(|v| v.tex_layer == u32::from(end))
                    .collect::<Vec<_>>();
                assert_eq!(ends.len(), 12);
                for pos in [8., 9.] {
                    assert_eq!(ends.iter().filter(|v| v.pos[axis] == pos).count(), 6);
                }
            }
            let v = assets.visuals.get(1104, 0);
            let inventory = assets.visuals.model(v).unwrap();
            let idle = assets.visuals.attached_model(v, 0).unwrap();
            let active = assets.visuals.attached_model(v, 1).unwrap();
            assert_eq!(
                [inventory, idle, active].map(|m| m.elements[0].to[1]),
                [4., 1., 0.5]
            );
            // East-mounted pressed plate occupies the final thirty-second at X=9.
            let plate = mesh(1104, 11);
            let coords: Vec<f32> = plate.custom_opaque.iter().map(|v| v.pos[0]).collect();
            assert!(coords.contains(&8.96875) && coords.contains(&9.));
            assert!(coords.iter().all(|&x| (8.96875..=9.).contains(&x)));
        }
        {
            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let assets = PreparedAssets::load(&cache).unwrap();
            let table = BlockTable::from_registry(&assets.registry);
            let inert = assets.visuals.get(824, 0xf0);
            assert_eq!(
                assets.visuals.model(inert).unwrap().id,
                "minecraft:block/rubyglass/conduit/conduit_core"
            );
            for (id, meta, suffix, rotation) in [
                (470, 1, "button/stone/stone/idle", [1, 1, 0]),
                (470, 9, "button/stone/stone/active", [1, 1, 0]),
                (480, 6, "lever_idle", [0, 1, 0]),
                (480, 22, "lever_active", [0, 1, 0]),
                (510, 13, "repeater/3", [0, 3, 0]),
                (511, 10, "repeater/active2", [0, 2, 0]),
                (512, 4, "timer/1_b", [0, 1, 0]),
                (512, 7, "timer/1_a", [0, 0, 0]),
                (824, 9, "rubyglass/conduit/conduit_corner_off", [2, 0, 0]),
                (824, 0x12, "rubyglass/conduit/conduit_straight", [1, 0, 0]),
                (824, 0x2e, "rubyglass/conduit/conduit_corner", [0, 2, 3]),
                (824, 0x50, "rubyglass/conduit/conduit_cap_off", [0, 0, 3]),
                (824, 0xe0, "rubyglass/conduit/conduit_cap", [0, 0, 1]),
            ] {
                let visual = assets.visuals.get(id, meta);
                let model = assets.visuals.attached_model(visual, meta).unwrap();
                assert_eq!(model.id, format!("minecraft:block/{suffix}"));
                assert_eq!(visual.attached_rotation(meta).unwrap().0, rotation);
                let mesh = model_fixture_mesh(&assets, &table, id as u16, meta);
                if id == 824 && matches!(meta, 0x12 | 0x2e | 0xe0) {
                    let red = match meta {
                        0x12 => 110,
                        0x2e => 120,
                        _ => 250,
                    };
                    assert!(
                        mesh.custom_opaque
                            .iter()
                            .all(|v| v.tint_rgba == (0xff000000 | red << 16))
                    );
                }
                if matches!(id, 510..=512) {
                    // The torch panels extend beyond the tips. Their backs must be culled.
                    assert!(!mesh.leaf_faces.is_empty(), "{id} {meta}");
                    assert!(mesh.custom_opaque.is_empty(), "{id} {meta}");
                } else {
                    assert!(!mesh.custom_opaque.is_empty(), "{id} {meta}");
                }
            }
        }
        {
            let Some(cases) = std::env::var_os("BTA_ATTACHED_MODEL_ORACLE") else {
                return;
            };
            let cache =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root()).unwrap();
            let assets = PreparedAssets::load(&cache).unwrap();
            let table = BlockTable::from_registry(&assets.registry);
            let text = std::fs::read_to_string(cases).unwrap();
            let mut checked = 0;
            for row in text.lines().filter(|line| line.starts_with("bounds ")) {
                let mut fields = row.split_whitespace().skip(1);
                let id = fields.next().unwrap().parse().unwrap();
                let meta = fields.next().unwrap().parse().unwrap();
                let vertices: usize = fields.next().unwrap().parse().unwrap();
                let mesh = model_fixture_mesh(&assets, &table, id, meta);
                let quads = mesh.quads.iter().chain(&mesh.translucent_quads);
                let custom = mesh
                    .custom_opaque
                    .iter()
                    .chain(&mesh.leaf_faces)
                    .chain(&mesh.custom_translucent);
                assert_eq!(
                    quads.clone().count() * 4 + custom.clone().count() / 6 * 4,
                    vertices,
                    "{row}"
                );
                checked += 1;
                if vertices == 0 {
                    continue;
                }
                let mut lo = Vec3::splat(f32::INFINITY);
                let mut hi = Vec3::splat(f32::NEG_INFINITY);
                for q in quads {
                    let q = q.unpack();
                    let min = Vec3::from_array(q.origin.map(|n| f32::from(n) / 16.));
                    let [_, u, v] = AXES[usize::from(q.direction)];
                    let mut max = min;
                    max[u] += f32::from(q.size[0]) / 16.;
                    max[v] += f32::from(q.size[1]) / 16.;
                    lo = lo.min(min);
                    hi = hi.max(max);
                }
                for v in custom {
                    let pos = Vec3::from_array(v.pos);
                    lo = lo.min(pos);
                    hi = hi.max(pos);
                }
                for (actual, expected) in lo.to_array().into_iter().chain(hi.to_array()).zip(fields)
                {
                    let expected: f32 = expected.parse().unwrap();
                    assert!(
                        (actual - expected).abs() < 2e-6,
                        "{row}: {actual} != {expected}"
                    );
                }
            }
            assert!(checked > 0);
            eprintln!("{checked} attached model bounds cases compared to BTA 8.0.1");
        }
        {
            let mut mask = [PackedQuad::default(); 256];
            for y in 0..3 {
                for x in 0..5 {
                    mask[y * 16 + x] = PackedQuad::pack(QuadFace {
                        origin: [x as u16 * 16, 16, y as u16 * 16],
                        size: [16; 2],
                        direction: 1,
                        layer: 4,
                        light: [0xf0; 4],
                        ao: [0; 4],
                        tint: if x == 4 { 0 } else { 0xffffff },
                        flip: false,
                        fluid_uv: false,
                    });
                }
            }
            let mut out = vec![];
            let mut cutout = vec![];
            greedy_plane(&mut mask, &mut out, &mut cutout, &[]);
            assert_eq!(out.len(), 2);
            assert!(cutout.is_empty());
            assert_eq!(out[0].unpack().size, [64, 48]);
            assert_eq!(out[1].unpack().size, [16, 48]);
        }
    }
}
