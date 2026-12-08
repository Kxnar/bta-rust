mod fluids;
mod geometry;
mod lighting;
mod tint;
use crate::mesh::*;
use bta_assets::{
    Archetype, BlockVisual, Colormaps, PreparedAssets, TintSource,
    models::{BakedFace, default_uv},
};
use bta_world::{BlockTable, SeasonState, SectionNeighborhood, SectionPos, ids::*};
use crossbeam_channel::{Receiver, Sender};
use glam::{Quat, Vec3};
use lighting::{cell_ao, max_light, render_light, smooth};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tint::{redstone_color, tint_palette};

#[derive(Debug, Clone, Copy)]
pub struct MeshOptions {
    pub greedy_meshing: bool,
}
impl Default for MeshOptions {
    fn default() -> Self {
        Self {
            greedy_meshing: true,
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
}
thread_local! { static SCRATCH:RefCell<Scratch>=RefCell::default(); }
impl Scratch {
    fn fill(
        &mut self,
        n: &SectionNeighborhood,
        center: &bta_world::ChunkSection,
        table: &BlockTable,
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
                        light: render_light(n, id, x as i32, y as i32, z as i32, (sky << 4) | blk),
                        ao: cell_ao(id, opaque),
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
                light: render_light(n, id, x, y, z, n.packed_light(x, y, z)),
                ao: cell_ao(id, opaque),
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
    }
}
struct BlockMesh<'a> {
    scratch: &'a mut Scratch,
    mesh: &'a mut SectionMesh,
    assets: &'a PreparedAssets,
    table: &'a BlockTable,
    p: [usize; 3],
    index: usize,
    id: u16,
    meta: u8,
    visual: BlockVisual,
    tint: u32,
    greedy: bool,
    smooth_lighting: bool,
    item: bool,
}
impl BlockMesh<'_> {
    fn neighbor(&self, dir: usize) -> Cell {
        self.scratch.cells[self.index.wrapping_add_signed(normal(dir))]
    }
    fn hidden(&self, dir: usize) -> bool {
        let n = self.neighbor(dir);
        n.opaque
            || (self.visual.archetype == Archetype::Fluid
                && n.id != 0
                && (self.id == n.id
                    || matches!(
                        (self.id, n.id),
                        (270..=271, 270..=271) | (272..=273, 272..=273)
                    )))
            || (self.visual.archetype == Archetype::Cube
                && self.visual.render_layer == 1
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
fn greedy_plane(mask: &mut [PackedQuad], out: &mut Vec<PackedQuad>) {
    let same = |a: PackedQuad, b: PackedQuad| a.0[1..] == b.0[1..] && a.0[0] >> 27 == b.0[0] >> 27;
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
        let mut q = q.unpack();
        q.size = [(w * 16) as u16, (h * 16) as u16];
        out.push(PackedQuad::pack(q));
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
        scratch.fill(n, center, table);
        let mut palettes: [Option<[u32; 256]>; 16] = [None; 16];
        for (i, &raw) in center.blocks.iter().enumerate() {
            let id = raw & 0x3fff;
            if id == 0 {
                continue;
            }
            let p = [i % 16, i / 256, i / 16 % 16];
            let index = cell_index(p);
            let meta = center.data[i];
            let visual = *assets.visuals.get(id as usize, meta);
            // Solid interior blocks have no visible surfaces.
            if table.is_opaque(id)
                && visual.archetype == Archetype::Cube
                && (0..6).all(|d| scratch.cells[index.wrapping_add_signed(normal(d))].opaque)
            {
                continue;
            }
            let tint = palettes[visual.tint as usize]
                .get_or_insert_with(|| tint_palette(&assets.colormaps, visual.tint, n, season))
                [p[2] + 16 * p[0]];
            BlockMesh {
                scratch,
                mesh: &mut mesh,
                assets,
                table,
                p,
                index,
                id,
                meta,
                visual,
                tint,
                greedy: options.greedy_meshing,
                smooth_lighting,
                item: false,
            }
            .emit();
        }
        for (dir, bucket) in scratch.buckets.iter_mut().enumerate() {
            if options.greedy_meshing && dir < 6 {
                let mut dirty = scratch.plane_dirty[dir];
                while dirty != 0 {
                    let slice = dirty.trailing_zeros() as usize;
                    dirty &= dirty - 1;
                    let base = dir * 4096 + slice * 256;
                    greedy_plane(&mut scratch.mask[base..base + 256], bucket);
                }
            }
            let start = mesh.quads.len() as u32;
            mesh.quads.append(bucket);
            mesh.buckets[dir] = start..mesh.quads.len() as u32;
        }
    });
    mesh
}
/// Reuse the terrain model/archetype implementation for the standalone item.
pub(crate) fn item_vertices(
    assets: &PreparedAssets,
    table: &BlockTable,
    id: u16,
    meta: u8,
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
        BlockMesh {
            scratch,
            mesh: &mut mesh,
            assets,
            table,
            p,
            index,
            id,
            meta,
            visual: *assets.visuals.get(id as usize, meta),
            tint: 0,
            greedy: false,
            smooth_lighting: false,
            item: true,
        }
        .emit();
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

    #[test]
    fn a_solid_edge_occludes_without_averaging_in_its_dark_interior() {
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
        let (light, ao) = smooth(&cells, base, 1);
        assert_eq!(light, [0xfa; 4]);
        assert_eq!(ao, [1, 0, 0, 1]);
        cells[base - 18] = solid;
        let (light, ao) = smooth(&cells, base, 1);
        assert_eq!(light, [0xfa; 4]);
        assert_eq!(ao, [3, 1, 0, 1]);
    }

    #[test]
    fn seasonal_tint_samples_across_chunk_edges_and_corners() {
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

    #[test]
    fn greedy_rectangles_preserve_signature() {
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
                    cutout: false,
                });
            }
        }
        let mut out = vec![];
        greedy_plane(&mut mask, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].unpack().size, [64, 48]);
        assert_eq!(out[1].unpack().size, [16, 48]);
    }
}
