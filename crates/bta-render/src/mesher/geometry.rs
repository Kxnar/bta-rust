//! Baked Dragonfly block element emission and custom-vertex geometry.

use super::*;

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
impl BlockMesh<'_> {
    pub(super) fn custom(
        &mut self,
        points: [Vec3; 4],
        uv: [[f32; 2]; 4],
        layer: u16,
        lights: [u8; 4],
        shade: [u8; 4],
        tint: u32,
    ) {
        let mut base = Vec3::from_array(self.p.map(|x| x as f32)) + self.model_offset;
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
            light_and_shade: u32::from(lights[i])
                | u32::from(shade[i]) << 8
                | (u32::from(self.visual.archetype == Archetype::Cross) << 16),
            tint_rgba: tint | 0xff000000,
        }));
    }
    fn face(&mut self, desc: FaceDesc) {
        let FaceDesc {
            lo,
            hi,
            dir,
            mut face,
            rotation,
            shaded,
            ambient,
            merge,
        } = desc;
        if face.cull_face.is_some_and(|d| self.hidden(d as usize)) {
            return;
        }
        if let Some(layer) = self.connected_glass_layer(dir) {
            face.layer = layer;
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
                (outer_light, outer_ao)
            } else {
                let (inner_light, inner_ao) = smooth(&self.scratch.cells, idx, dir);
                (
                    inner_light,
                    std::array::from_fn(|i| {
                        outer_ao[i] + depth.clamp(0., 1.) * (inner_ao[i] - outer_ao[i])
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
    /// `BlockModelGlass.getBlockTexture` with `CONNECTED_GLASS`: a 4-bit mask of
    /// same-block neighbours (1 up, 2 down, 4 left, 8 right as seen from outside
    /// the face; top and bottom faces use north as up and west as left).
    fn connected_glass_layer(&self, dir: usize) -> Option<u16> {
        const NAMES: [&str; 16] = [
            "none",
            "up",
            "down",
            "up_down",
            "left",
            "up_left",
            "down_left",
            "up_down_left",
            "right",
            "up_right",
            "down_right",
            "up_down_right",
            "left_right",
            "up_left_right",
            "down_left_right",
            "up_down_left_right",
        ];
        let prefix = match self.id {
            GLASS => "glass",
            GLASS_TINTED => "glass_tinted",
            _ => return None,
        };
        if !self.connected_glass || self.item {
            return None;
        }
        let mask = connected_glass_mask(dir, |d| self.neighbor(d).id == self.id);
        let layer = self
            .assets
            .atlas
            .layer(&format!("minecraft:block/{prefix}/{}", NAMES[mask]));
        (layer != 0).then_some(layer)
    }
    pub(super) fn cuboid(&mut self, lo: [f32; 3], hi: [f32; 3], rot: Option<(Vec3, Quat, Vec3)>) {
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
    pub(super) fn emit(&mut self) {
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
                let inset = if v.archetype == Cross { 0.8 } else { 0. };
                let end = 16. - inset;
                for (a, b) in [(inset, end), (end, inset)] {
                    self.custom(
                        [[inset, 0., a], [end, 0., b], [end, 16., b], [inset, 16., a]]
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
                // The Smart leaf model's second cuboid reverses the X axis to
                // expose an inside-facing surface with the same UV layout.
                let mirrored_leaf = (290..=300).contains(&self.id) && a.x > b.x;
                let rotation = if mirrored_leaf {
                    Some(((lo + hi) * 0.5, Quat::IDENTITY, Vec3::new(-1., 1., 1.)))
                } else {
                    e.rotation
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
                        .or(torch_rot)
                };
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
/// `Blocks.GLASS_TINTED`.
const GLASS_TINTED: u16 = 191;
/// Neighbour directions (`[up, down, left, right]`) `BlockModelGlass` checks for
/// each face; bit `i` of the result is set when direction `i` is the same block.
pub(super) fn connected_glass_mask(dir: usize, same: impl Fn(usize) -> bool) -> usize {
    // Directions: 0 down, 1 up, 2 north, 3 south, 4 west, 5 east.
    let sides = match dir {
        2 => [1, 0, 5, 4],
        3 => [1, 0, 4, 5],
        4 => [1, 0, 2, 3],
        5 => [1, 0, 3, 2],
        _ => [2, 3, 4, 5],
    };
    sides
        .into_iter()
        .enumerate()
        .fold(0, |m, (bit, d)| m | usize::from(same(d)) << bit)
}
/// Post-and-rail fences (`BlockModelFence`); gates and thin fences differ.
fn is_post_fence(id: u16) -> bool {
    matches!(id, 80 | 81 | 892)
}
