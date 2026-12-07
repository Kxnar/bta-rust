use crate::mesh::*;
use bta_assets::{
    Archetype, BlockVisual, Colormaps, PreparedAssets, TintSource,
    models::{BakedFace, default_uv},
};
use bta_world::{BlockTable, SeasonState, SectionNeighborhood, SectionPos, ids::*};
use crossbeam_channel::{Receiver, Sender};
use glam::{Quat, Vec3};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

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
#[inline(always)]
fn cell_ao(id: u16, opaque: bool) -> u8 {
    if opaque {
        10
    } else if (290..=300).contains(&id) {
        8
    } else {
        0
    }
}
#[inline]
fn max_light(a: u8, b: u8) -> u8 {
    (a & 0xf0).max(b & 0xf0) | (a & 15).max(b & 15)
}

// ChunkCache.getLightIndex: water has Block.isLitInteriorSurface set.
// Faces facing water sample the brightest saved sky and block light independently.
#[inline]
fn render_light(n: &SectionNeighborhood, id: u16, x: i32, y: i32, z: i32, saved: u8) -> u8 {
    if !matches!(id, FLUID_WATER_STILL | FLUID_WATER_FLOWING) {
        return saved;
    }
    [
        (0, 1, 0),
        (0, -1, 0),
        (1, 0, 0),
        (-1, 0, 0),
        (0, 0, 1),
        (0, 0, -1),
    ]
    .into_iter()
    .fold(saved, |light, (dx, dy, dz)| {
        max_light(light, n.packed_light(x + dx, y + dy, z + dz))
    })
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
// LightIndexHelper.avg(a,b,c,d) uses two pairwise averages before the final
// average. Integer rounding after each pair is visible at light boundaries.
fn average_light(a: u8, b: u8) -> u8 {
    ((((a >> 4) + (b >> 4)) / 2) << 4) | (((a & 15) + (b & 15)) / 2)
}
fn smooth(cells: &[Cell], base: usize, dir: usize) -> ([u8; 4], [u8; 4]) {
    let [_, u, v] = AXES[dir];
    let front = cells[base];
    let mut light = [0; 4];
    let mut ao = [0; 4];
    for (i, [x, y]) in CORNERS.into_iter().enumerate() {
        let a = STRIDE[u] * (2 * x as isize - 1);
        let b = STRIDE[v] * (2 * y as isize - 1);
        let s = cells[base.wrapping_add_signed(a)];
        let t = cells[base.wrapping_add_signed(b)];
        let corner = cells[base.wrapping_add_signed(a + b)];
        let occ = f32::from(front.ao) * 0.1
            + if s.opaque && t.opaque {
                3.0
            } else {
                f32::from(s.ao + t.ao + corner.ao) * 0.1
            };
        ao[i] = occ.clamp(0.0, 3.0).round() as u8;
        let diagonal = if s.opaque && t.opaque { s } else { corner };
        // A solid sample contributes occlusion, but its internal (usually zero)
        // light index is replaced by the center index in StaticBlockModelMojang.
        let index = |c: Cell| if c.opaque { front.light } else { c.light };
        light[i] = average_light(
            average_light(front.light, index(s)),
            average_light(index(t), index(diagonal)),
        );
    }
    (light, ao)
}
fn tint_palette(
    colormaps: &Colormaps,
    source: TintSource,
    n: &SectionNeighborhood,
    season: SeasonState,
) -> [u32; 256] {
    let Some(name) = source.colormap_name() else {
        return [0xffffff; 256];
    };
    // BTA BlockColorWater samples colormap/water/default.png per block with no 3x3 filter.
    if source == TintSource::Water {
        let Some(map) = colormaps.water() else {
            return [0xffffff; 256];
        };
        return std::array::from_fn(|i| {
            let (x, z) = ((i / 16) as i32, (i % 16) as i32);
            map.sample(n.temperature_at(x, z), n.humidity_at(x, z))
        });
    }
    let variants = [
        "overworld_spring",
        "overworld_summer",
        "overworld_fall",
        "overworld_winter",
    ];
    let (maps, t) = if let Some(fixed) = season.fixed {
        let m = colormaps.get(name, variants[fixed as usize]);
        ([m, m], 0.0f32)
    } else {
        let day = season.time.div_euclid(24000).rem_euclid(56);
        let prev = (day + 49) / 14 % 4;
        let t = ((day + 7) % 14) as f32 / 14.;
        (
            [prev as usize, (prev as usize + 1) % 4].map(|k| colormaps.get(name, variants[k])),
            t,
        )
    };
    if maps.iter().all(Option::is_none) {
        return [0xffffff; 256];
    }
    // Include a one-column halo so the tint filter spans chunk edges and corners.
    let samples: [u32; 18 * 18] = std::array::from_fn(|i| {
        let (x, z) = ((i / 18) as i32 - 1, (i % 18) as i32 - 1);
        let temperature = n.temperature_at(x, z);
        let humidity = n.humidity_at(x, z);
        let [a, b] = maps.map(|m| m.map_or(0xffffff, |m| m.sample(temperature, humidity)));
        [0, 8, 16].into_iter().fold(0, |color, k| {
            color
                | (((((a >> k) & 255u32) as f32 * (1. - t) + ((b >> k) & 255u32) as f32 * t)
                    as u32)
                    << k)
        })
    });
    std::array::from_fn(|i| {
        let start = 18 * (i / 16) + i % 16;
        let mut channels = [0; 3];
        for dx in 0..3 {
            for &color in &samples[start + dx * 18..][..3] {
                for (sum, shift) in channels.iter_mut().zip([0, 8, 16]) {
                    *sum += (color >> shift) & 255;
                }
            }
        }
        (channels[0] / 9) | ((channels[1] / 9) << 8) | ((channels[2] / 9) << 16)
    })
}
struct FaceDesc {
    lo: Vec3,
    hi: Vec3,
    dir: usize,
    face: BakedFace,
    rotation: Option<(Vec3, Quat, Vec3)>,
    shaded: bool,
    ambient: bool,
    merge: bool,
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
    fn custom(
        &mut self,
        points: [Vec3; 4],
        uv: [[f32; 2]; 4],
        layer: u16,
        lights: [u8; 4],
        shade: [u8; 4],
        tint: u32,
    ) {
        let mut base = Vec3::from_array(self.p.map(|x| x as f32));
        if self.visual.archetype == Archetype::Torch && (1..=4).contains(&self.meta) {
            let wall = [Vec3::NEG_X, Vec3::X, Vec3::NEG_Z, Vec3::Z][(self.meta - 1) as usize];
            base += wall * 0.5 + Vec3::Y * (3.5 / 16.);
        }
        let vertices = if self.transparent() {
            &mut self.mesh.custom_translucent
        } else {
            &mut self.mesh.custom_opaque
        };
        vertices.extend(TRI.map(|i| CustomVertex {
            pos: (base + points[i] / 16.).to_array(),
            uv: uv[i],
            tex_layer: layer.into(),
            light_and_shade: u32::from(lights[i]) | u32::from(shade[i]) << 8,
            tint_rgba: tint | 0xff000000,
        }));
    }
    fn face(&mut self, desc: FaceDesc) {
        let FaceDesc {
            lo,
            hi,
            dir,
            face,
            rotation,
            shaded,
            ambient,
            merge,
        } = desc;
        if face.cull_face.is_some_and(|d| self.hidden(d as usize)) {
            return;
        }
        let [axis, u, v] = AXES[dir];
        let mut anchor = lo;
        if dir % 2 == 1 {
            anchor[axis] = hi[axis];
        }
        let delta = hi - lo;
        if delta[u] <= 0. || delta[v] <= 0. {
            return;
        }
        let front = self.index.wrapping_add_signed(normal(dir));
        let depth = (if dir.is_multiple_of(2) {
            lo[axis]
        } else {
            16. - hi[axis]
        }) / 16.;
        let outer =
            depth <= 1. / 16. && rotation.is_none() || self.visual.archetype == Archetype::Fluid;
        let idx = if outer { front } else { self.index };
        let emission = self.table.light_emission(self.id);
        let (mut lights, mut occlusion) = if ambient && shaded && self.smooth_lighting {
            let (outer_light, outer_ao) = smooth(&self.scratch.cells, front, dir);
            let (light, ao) = if outer {
                (outer_light, outer_ao.map(f32::from))
            } else {
                let (inner_light, inner_ao) = smooth(&self.scratch.cells, idx, dir);
                (
                    inner_light,
                    std::array::from_fn(|i| {
                        f32::from(outer_ao[i])
                            + depth.clamp(0., 1.)
                                * (f32::from(inner_ao[i]) - f32::from(outer_ao[i]))
                    }),
                )
            };
            if lo[u] == 0. && lo[v] == 0. && hi[u] == 16. && hi[v] == 16. {
                (light, ao)
            } else {
                (
                    light,
                    CORNERS.map(|[x, y]| {
                        let u = (lo[u] + delta[u] * x as f32) / 16.;
                        let v = (lo[v] + delta[v] * y as f32) / 16.;
                        (ao[0] * (1. - u) + ao[1] * u) * (1. - v)
                            + (ao[3] * (1. - u) + ao[2] * u) * v
                    }),
                )
            }
        } else {
            ([self.scratch.cells[idx].light; 4], [0.; 4])
        };
        if emission > 0 {
            for l in &mut lights {
                *l = (*l & 0xf0) | (*l & 15).max(emission);
            }
            for a in &mut occlusion {
                *a *= 1. - f32::from(emission) / 15.;
            }
        }
        let ao = occlusion.map(|a| a.round() as u8);
        let tint = if face.tint_index >= 0 {
            self.tint
        } else {
            0xffffff
        };
        let start = Vec3::from_array(self.p.map(|x| (x * 16) as f32)) + anchor;
        let def = default_uv(dir as u8, lo.to_array(), hi.to_array());
        if !self.item
            && occlusion
                .iter()
                .all(|&a| (0.0..=3.0).contains(&a) && a.fract() == 0.)
            && rotation.is_none()
            && face.rotation == 0
            && face.uv == def
            && shaded
            && start.min_element() >= 0.
            && start.max_element() <= 256.
            && (0..3).all(|i| start[i].fract() == 0.)
            && delta[u].fract() == 0.
            && delta[v].fract() == 0.
            && start[u] + delta[u] <= 256.
            && start[v] + delta[v] <= 256.
        {
            let packed = PackedQuad::pack(QuadFace {
                origin: start.to_array().map(|x| x as u16),
                size: [delta[u] as u16, delta[v] as u16],
                direction: dir as u8,
                layer: face.layer,
                light: lights,
                ao,
                tint,
                flip: ao[0] + ao[2] > ao[1] + ao[3],
                cutout: self.assets.atlas.layer_has_alpha[face.layer as usize]
                    && !self.transparent(),
            });
            if self.transparent() {
                self.mesh.translucent_quads.push(packed);
            } else if self.greedy && merge {
                let i = dir * 4096 + self.p[axis] * 256 + self.p[v] * 16 + self.p[u];
                self.scratch.mask[i] = packed;
                self.scratch.plane_dirty[dir] |= 1u16 << self.p[axis];
            } else {
                let bucket = if face.cull_face.is_none() { 6 } else { dir };
                self.scratch.buckets[bucket].push(packed);
            }
        } else {
            let points = CORNERS.map(|[x, y]| {
                let mut point = anchor;
                point[u] += delta[u] * x as f32;
                point[v] += delta[v] * y as f32;
                if let Some((pivot, q, scale)) = rotation {
                    point = pivot + q * ((point - pivot) * scale);
                }
                point
            });
            let uv = CORNERS.map(|[mut x, mut y]| {
                if matches!(dir, 2 | 5) {
                    x = 1 - x;
                }
                if dir != 1 {
                    y = 1 - y;
                }
                for _ in 0..face.rotation / 90 {
                    (x, y) = (y, 1 - x);
                }
                [face.uv[2 * x] / 16., face.uv[1 + 2 * y] / 16.]
            });
            let shade = if shaded {
                [0.5, 1., 0.782958, 0.782958, 0.580845, 0.580845][dir]
            } else {
                1.
            };
            self.custom(
                points,
                uv,
                face.layer,
                lights,
                occlusion.map(|a| (255. * shade * (1. - a * 0.25).clamp(0., 1.)).round() as u8),
                tint,
            );
        }
    }
    fn cuboid(&mut self, lo: [f32; 3], hi: [f32; 3], rot: Option<(Vec3, Quat, Vec3)>) {
        for (dir, [axis, _, _]) in AXES.into_iter().enumerate() {
            let edge = if dir % 2 == 0 {
                lo[axis] == 0.
            } else {
                hi[axis] == 16.
            };
            let cull = edge || self.visual.archetype == Archetype::Fluid;
            self.face(FaceDesc {
                lo: lo.into(),
                hi: hi.into(),
                dir,
                face: BakedFace {
                    layer: self.visual.side_layers[dir],
                    uv: default_uv(dir as u8, lo, hi),
                    cull_face: cull.then_some(dir as u8),
                    rotation: 0,
                    tint_index: 0,
                },
                rotation: rot,
                shaded: true,
                ambient: self.visual.archetype != Archetype::Fluid,
                merge: lo == [0.; 3] && hi == [16.; 3] && self.table.is_opaque(self.id),
            });
        }
    }
    fn cell_at(&self, dx: isize, dy: isize, dz: isize) -> Cell {
        let offset = dx * STRIDE[0] + dy * STRIDE[1] + dz * STRIDE[2];
        self.scratch.cells[self.index.wrapping_add_signed(offset)]
    }
    /// `BlockModelFluid`: per-corner heights from `getFluidHeight`, flowing
    /// texture rotated along the flow vector, sides down to each edge's corners.
    fn fluid(&mut self) {
        let same = |id: u16| fluid_kind(id) == fluid_kind(self.id);
        let percent = |meta: u8| f32::from(if meta >= 8 { 0 } else { meta } + 1) / 8.;
        let above_same = same(self.neighbor(1).id);
        // RenderBlocks.getFluidHeight for the corner at (+cx, +cz) of this block.
        let corner = |cx: isize, cz: isize| -> f32 {
            let (mut sum, mut count) = (0f32, 0f32);
            for (dx, dz) in [(cx - 1, cz - 1), (cx, cz - 1), (cx - 1, cz), (cx, cz)] {
                if same(self.cell_at(dx, 1, dz).id) {
                    return 1.;
                }
                let c = self.cell_at(dx, 0, dz);
                if same(c.id) {
                    let m = c.meta;
                    if m >= 8 || m == 0 {
                        sum += percent(m) * 10.;
                        count += 10.;
                    }
                    sum += percent(m);
                    count += 1.;
                } else if !self.table.is_solid(c.id) {
                    sum += 1.;
                    count += 1.;
                }
            }
            if count == 0. {
                1.
            } else {
                (1. - sum / count).max(0.015)
            }
        };
        // Corner heights in CORNERS order over (x, z): (0,0), (1,0), (1,1), (0,1).
        let h = if above_same {
            [1.; 4]
        } else {
            [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)]
        };
        // BlockFluid.getFlowVector: toward lower levels and open drops.
        let level = |c: Cell| if c.meta >= 8 { 0 } else { i32::from(c.meta) };
        let me = level(self.scratch.cells[self.index]);
        let mut flow = Vec3::ZERO;
        for (dir, (dx, dz)) in [
            (2usize, (0isize, -1isize)),
            (3, (0, 1)),
            (4, (-1, 0)),
            (5, (1, 0)),
        ] {
            let n = self.neighbor(dir);
            let d = if same(n.id) {
                Some(level(n) - me)
            } else if !self.table.is_solid(n.id) {
                let below = self.cell_at(dx, -1, dz);
                same(below.id).then(|| level(below) - (me - 8))
            } else {
                None
            };
            if let Some(d) = d {
                flow += Vec3::new(dx as f32, 0., dz as f32) * d as f32;
            }
        }
        // BlockModelFluid.getFluidVertexLight takes each channel's maximum
        // from the four cells above this corner, including across section seams.
        let lights = CORNERS.map(|[x, z]| {
            let (dx, dz) = (2 * x as isize - 1, 2 * z as isize - 1);
            [(0, 0), (dx, 0), (0, dz), (dx, dz)]
                .into_iter()
                .map(|(x, z)| self.cell_at(x, 1, z).light)
                .fold(0u8, max_light)
        });
        let v = self.visual;
        let flowing = self.assets.atlas.layer(if fluid_kind(self.id) == 2 {
            "minecraft:block/fluid/lava/flowing"
        } else {
            "minecraft:block/fluid/water/flowing"
        });
        let flat = flow == Vec3::ZERO
            && (h[0] * 16.).fract() == 0.
            && h.iter().all(|&y| y == h[0])
            && lights == [self.neighbor(1).light; 4];
        if flat || above_same {
            // Level surfaces keep the packed fast path.
            let top = (h[0] * 16.).round().clamp(1., 16.);
            self.cuboid([0.; 3], [16., top, 16.], None);
            return;
        }
        if !self.hidden(1) {
            let (layer, uv) = if flow == Vec3::ZERO || flowing == 0 {
                (
                    v.side_layers[1],
                    CORNERS.map(|[x, z]| [z as f32, 1. - x as f32]),
                )
            } else {
                let angle = std::f32::consts::PI - flow.z.atan2(flow.x);
                let (s, c) = angle.sin_cos();
                (
                    flowing,
                    CORNERS.map(|[x, z]| {
                        let (u, w) = ((x as f32 - 0.5) * 0.5, (z as f32 - 0.5) * 0.5);
                        // The 32px flowing water sprite repeats its 16px simulation twice.
                        let repeat = if fluid_kind(self.id) == 1 { 2. } else { 1. };
                        [
                            (0.5 + u * c - w * s) * repeat,
                            (0.5 + u * s + w * c) * repeat,
                        ]
                    }),
                )
            };
            let points = std::array::from_fn(|i| {
                let [x, z] = CORNERS[i];
                Vec3::new(x as f32 * 16., h[i] * 16., z as f32 * 16.)
            });
            self.custom(points, uv, layer, lights, [255; 4], self.tint);
        }
        if !self.hidden(0) {
            let points = CORNERS.map(|[x, z]| Vec3::new(x as f32 * 16., 0., (1 - z) as f32 * 16.));
            let uv = CORNERS.map(|[x, z]| [x as f32, z as f32]);
            self.custom(
                points,
                uv,
                v.side_layers[0],
                [self.neighbor(0).light; 4],
                [128; 4],
                self.tint,
            );
        }
        // Sides: (dir, corner a, corner b, x/z of the edge).
        for (dir, a, b, shade) in [
            (2usize, 1usize, 0usize, 200u8),
            (3, 3, 2, 200),
            (4, 0, 3, 148),
            (5, 2, 1, 148),
        ] {
            if self.hidden(dir) {
                continue;
            }
            let [ax, az] = CORNERS[a];
            let [bx, bz] = CORNERS[b];
            let pa = Vec3::new(ax as f32 * 16., 0., az as f32 * 16.);
            let pb = Vec3::new(bx as f32 * 16., 0., bz as f32 * 16.);
            let (ha, hb) = (h[a] * 16., h[b] * 16.);
            let layer = if flowing != 0 {
                flowing
            } else {
                v.side_layers[dir]
            };
            self.custom(
                [pa, pb, pb + Vec3::Y * hb, pa + Vec3::Y * ha],
                [[0., 1.], [1., 1.], [1., 1. - hb / 16.], [0., 1. - ha / 16.]],
                layer,
                [self.neighbor(dir).light; 4],
                [shade; 4],
                self.tint,
            );
        }
    }
    /// `BlockModelWireRedstone`: straight or trimmed cross dust, 1/64 above the
    /// floor, tinted from `misc/colors_redstone.png` by power level.
    fn wire(&mut self) {
        let connects = |id: u16| matches!(id, 450 | 460 | 461 | 470..=472 | 480 | 510..=512);
        let up_open = !self.neighbor(1).opaque;
        let conn: [bool; 4] = std::array::from_fn(|i| {
            let (dir, dx, dz) = [(2usize, 0isize, -1isize), (3, 0, 1), (4, -1, 0), (5, 1, 0)][i];
            let n = self.neighbor(dir);
            connects(n.id)
                || (!n.opaque && self.cell_at(dx, -1, dz).id == 450)
                || (up_open && n.opaque && self.cell_at(dx, 1, dz).id == 450)
        });
        let [north, south, west, east] = conn;
        let x_axis = west || east;
        let z_axis = north || south;
        let tint = redstone_color(self.assets, self.meta & 15);
        let lights = [self.scratch.cells[self.index].light; 4];
        let y = 0.25;
        let atlas = &self.assets.atlas;
        if x_axis != z_axis {
            let layer = atlas.layer("minecraft:block/wire_redstone_straight");
            // The straight dust texture runs along u.
            let uv = CORNERS.map(|[x, z]| {
                if x_axis {
                    [x as f32, z as f32]
                } else {
                    [z as f32, x as f32]
                }
            });
            let points = CORNERS.map(|[x, z]| Vec3::new(x as f32 * 16., y, z as f32 * 16.));
            self.custom(points, uv, layer, lights, [255; 4], tint);
            return;
        }
        let layer = atlas.layer("minecraft:block/wire_redstone_cross");
        // Trim unconnected arms to the 5/16..11/16 centre (no connections: full cross).
        let any = x_axis || z_axis;
        let lo_x = if any && !west { 5. } else { 0. };
        let hi_x = if any && !east { 11. } else { 16. };
        let lo_z = if any && !north { 5. } else { 0. };
        let hi_z = if any && !south { 11. } else { 16. };
        let xs = [lo_x, hi_x];
        let zs = [lo_z, hi_z];
        let points = CORNERS.map(|[x, z]| Vec3::new(xs[x], y, zs[z]));
        let uv = CORNERS.map(|[x, z]| [xs[x] / 16., zs[z] / 16.]);
        self.custom(points, uv, layer, lights, [255; 4], tint);
    }
    /// `BlockModelFenceThin` (chainlink, paper wall): a 2px post with full-height
    /// panels toward solid blocks and other thin fences.
    fn thin_fence(&mut self) {
        let mut any = false;
        for (dir, &[axis, _, _]) in AXES.iter().enumerate().skip(2) {
            let cell = self.neighbor(dir);
            if cell.opaque || matches!(cell.id, 890..=892) {
                any = true;
                let mut lo = [7., 0., 7.];
                let mut hi = [9., 16., 9.];
                lo[axis] = if dir % 2 == 0 { 0. } else { 9. };
                hi[axis] = if dir % 2 == 0 { 7. } else { 16. };
                self.cuboid(lo, hi, None);
            }
        }
        if !any {
            self.cuboid([0., 0., 7.], [16., 16., 9.], None);
        } else {
            self.cuboid([7., 0., 7.], [9., 16., 9.], None);
        }
    }
    fn emit(&mut self) {
        use Archetype::*;
        let v = self.visual;
        let meta = self.meta;
        let full = [16.; 3];
        let zero = [0.; 3];
        let upright = |angle: f32, axis: Vec3| {
            Some((
                Vec3::new(8., 0., 8.),
                Quat::from_axis_angle(axis, angle.to_radians()),
                Vec3::ONE,
            ))
        };
        match v.archetype {
            Empty => return,
            Cross | Fire => {
                for (a, b) in [(0., 16.), (16., 0.)] {
                    self.custom(
                        [[0., 0., a], [16., 0., b], [16., 16., b], [0., 16., a]]
                            .map(Vec3::from_array),
                        [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                        v.side_layers[1],
                        [self.scratch.cells[self.index].light; 4],
                        [255; 4],
                        self.tint,
                    );
                }
                return;
            }
            Fluid => {
                self.fluid();
                return;
            }
            Stairs => {
                // BTA stores facing in bits 0..1 and upside-down in bit 3.
                let axis = if meta & 2 == 0 { 0 } else { 2 };
                let positive = meta & 1 == 0;
                let mut low_min = zero;
                let mut low_max = full;
                let mut high_min = zero;
                let mut high_max = full;
                if positive {
                    low_max[axis] = 8.;
                    high_min[axis] = 8.;
                } else {
                    low_min[axis] = 8.;
                    high_max[axis] = 8.;
                }
                if meta & 8 == 0 {
                    low_max[1] = 8.;
                } else {
                    low_min[1] = 8.;
                }
                self.cuboid(low_min, low_max, None);
                self.cuboid(high_min, high_max, None);
                return;
            }
            Fence if is_post_fence(self.id) => {
                self.cuboid([6., 0., 6.], [10., 16., 10.], None);
                for (dir, &[axis, _, _]) in AXES.iter().enumerate().skip(2) {
                    let cell = self.neighbor(dir);
                    if cell.opaque || is_post_fence(cell.id) || matches!(cell.id, 90 | 91) {
                        for y in [6., 12.] {
                            let mut lo = [7., y, 7.];
                            let mut hi = [9., y + 3., 9.];
                            lo[axis] = if dir % 2 == 0 { 0. } else { 10. };
                            hi[axis] = if dir % 2 == 0 { 6. } else { 16. };
                            self.cuboid(lo, hi, None);
                        }
                    }
                }
                return;
            }
            Wire => {
                self.wire();
                return;
            }
            Fence if matches!(self.id, 890 | 891) => {
                self.thin_fence();
                return;
            }
            Rail => {
                let shape = if self.id == 540 { meta & 15 } else { meta & 7 };
                let layer = if v.archetype == Rail && shape >= 6 {
                    self.assets.atlas.layer("minecraft:block/rail/turn")
                } else {
                    v.side_layers[1]
                };
                let turns = match shape {
                    1..=3 | 7 => 1,
                    8 => 2,
                    9 => 3,
                    _ => 0,
                };
                let uv = CORNERS.map(|[mut x, mut z]| {
                    for _ in 0..turns {
                        (x, z) = (z, 1 - x);
                    }
                    [x as f32, z as f32]
                });
                let h = |x: usize, z: usize| match shape {
                    2 => x,
                    3 => 1 - x,
                    4 => 1 - z,
                    5 => z,
                    _ => 0,
                };
                let points = CORNERS.map(|[x, z]| {
                    Vec3::new(
                        x as f32 * 16.,
                        0.25 + if v.archetype == Rail {
                            h(x, z) as f32 * 16.
                        } else {
                            0.
                        },
                        z as f32 * 16.,
                    )
                });
                self.custom(
                    points,
                    uv,
                    layer,
                    [self.scratch.cells[self.index].light; 4],
                    [255; 4],
                    self.tint,
                );
                return;
            }
            _ => {}
        }
        let torch_rot = if v.archetype == Torch {
            match meta {
                1 => upright(-22.5, Vec3::Z),
                2 => upright(22.5, Vec3::Z),
                3 => upright(22.5, Vec3::X),
                4 => upright(-22.5, Vec3::X),
                _ => None,
            }
        } else {
            None
        };
        if let Some(model) = self
            .assets
            .visuals
            .model(&v)
            .filter(|m| !m.elements.is_empty())
        {
            for e in &model.elements {
                let a = Vec3::from(e.from);
                let b = Vec3::from(e.to);
                let lo = a.min(b);
                let hi = a.max(b);
                let rotation = e
                    .rotation
                    .as_ref()
                    .map(|r| {
                        let axis = [Vec3::X, Vec3::Y, Vec3::Z][r.axis as usize];
                        let angle = r.angle.to_radians();
                        let scale = if r.rescale {
                            axis + (Vec3::ONE - axis) / angle.cos().abs().max(0.01)
                        } else {
                            Vec3::ONE
                        };
                        (
                            Vec3::from(r.origin),
                            Quat::from_axis_angle(axis, angle),
                            scale,
                        )
                    })
                    .or(torch_rot);
                for (dir, face) in e.faces.iter().enumerate() {
                    if let Some(face) = face {
                        self.face(FaceDesc {
                            lo,
                            hi,
                            dir,
                            face: *face,
                            rotation,
                            shaded: e.shade,
                            ambient: model.ambient_occlusion,
                            merge: model.elements.len() == 1
                                && lo == Vec3::ZERO
                                && hi == Vec3::splat(16.)
                                && self.table.is_opaque(self.id),
                        });
                    }
                }
            }
        } else {
            match v.archetype {
                Slab => self.cuboid(zero, [16., 8., 16.], None),
                Torch => self.cuboid([7., 0., 7.], [9., 10., 9.], torch_rot),
                Layer => self.cuboid(zero, [16., (meta.min(7) + 1) as f32 * 2., 16.], None),
                _ => {
                    let b = self.table.bounds(self.id);
                    self.cuboid(
                        [b[0] * 16., b[1] * 16., b[2] * 16.],
                        [b[3] * 16., b[4] * 16., b[5] * 16.],
                        None,
                    )
                }
            }
        }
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

/// 1 for water, 2 for lava, 0 otherwise.
fn fluid_kind(id: u16) -> u8 {
    match id {
        270..=271 => 1,
        272..=273 => 2,
        _ => 0,
    }
}

/// Post-and-rail fences (`BlockModelFence`); gates and thin fences differ.
fn is_post_fence(id: u16) -> bool {
    matches!(id, 80 | 81 | 892)
}

/// `Colors.allRedstoneColors[power]` from `misc/colors_redstone.png` (16x1).
fn redstone_color(assets: &PreparedAssets, power: u8) -> u32 {
    static PALETTE: std::sync::OnceLock<[u32; 16]> = std::sync::OnceLock::new();
    let palette = PALETTE.get_or_init(|| {
        let fallback = std::array::from_fn(|i| {
            let f = i as f32 / 15.;
            let r = if i == 0 { 0.3 } else { f * 0.6 + 0.4 };
            let g = (f * f * 0.7 - 0.5).max(0.);
            ((r * 255.) as u32) << 16 | ((g * 255.) as u32) << 8
        });
        assets
            .load_texture("misc/colors_redstone.png")
            .ok()
            .filter(|im| im.width >= 16 && im.rgba.len() >= 64)
            .map_or(fallback, |im| {
                std::array::from_fn(|i| {
                    let p = &im.rgba[i * 4..i * 4 + 3];
                    u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2])
                })
            })
    });
    palette[usize::from(power.min(15))]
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
