//! Sloped water and lava surface height and flow-angle meshing.

use super::*;

impl BlockMesh<'_> {
    /// `BlockModelFluid`: per-corner heights from `getFluidHeight`, flowing
    /// texture rotated along the flow vector, sides down to each edge's corners.
    pub(super) fn fluid(&mut self) {
        let same = |id: u16| same_fluid(id, self.id);
        // BlockLogicFluid.getRenderedDepth and getFluidHeight use only the
        // low nibble. Falling levels (8..15) render like sources.
        let rendered_depth = |c: Cell| match c.meta & 15 {
            8.. => 0,
            depth => depth,
        };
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
                    let m = rendered_depth(c);
                    let percent = f32::from(m + 1) / 8.;
                    if m == 0 {
                        sum += percent * 10.;
                        count += 10.;
                    }
                    sum += percent;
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
        let level = |c| i32::from(rendered_depth(c));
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
        // BlockModelFluid assigns the material's flowing sprite to every side.
        let flowing = v.side_layers[2];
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
                        [0.5 + u * c - w * s, 0.5 + u * s + w * c]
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
            // BlockModelFluid insets the side and extends both ends by 1e-4
            // blocks. The packed path applies the same offset in terrain.wgsl.
            let edge = |x: usize, z: usize| {
                let p = Vec3::new(x as f32, 0., z as f32);
                let delta = if dir < 4 {
                    Vec3::new(1., 0., -1.)
                } else {
                    Vec3::new(-1., 0., 1.)
                };
                (p + (p * 2. - Vec3::ONE) * delta * 0.0001) * 16.
            };
            let pa = edge(ax, az);
            let pb = edge(bx, bz);
            let (ha, hb) = (h[a] * 16., h[b] * 16.);
            let layer = if flowing != 0 {
                flowing
            } else {
                v.side_layers[dir]
            };
            self.custom(
                [pa, pb, pb + Vec3::Y * hb, pa + Vec3::Y * ha],
                [
                    [0.5, 0.5],
                    [0., 0.5],
                    [0., 0.5 - hb / 32.],
                    [0.5, 0.5 - ha / 32.],
                ],
                layer,
                [self.neighbor(dir).light; 4],
                [shade; 4],
                self.tint,
            );
        }
    }
}
pub(super) fn same_fluid(a: u16, b: u16) -> bool {
    // Never give air and unclassified blocks a shared fluid identity.
    matches!(
        (a, b),
        (270..=271, 270..=271) | (272..=273, 272..=273) | (1062..=1063, 1062..=1063)
    )
}
