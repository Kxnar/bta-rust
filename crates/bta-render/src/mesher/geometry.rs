//! Baked Dragonfly block element emission and custom-vertex geometry.

use super::*;

#[derive(Clone, Copy)]
struct FaceDesc {
    lo: Vec3,
    hi: Vec3,
    dir: usize,
    face: BakedFace,
    rotation: Option<(Vec3, Quat, Vec3)>,
    shaded: bool,
    ambient: bool,
    light_emission: u8,
    attached: ([i8; 3], bool),
    merge: bool,
}

fn rotate_attached(mut point: Vec3, turns: [i8; 3]) -> Vec3 {
    for (axis, turns) in turns.into_iter().enumerate() {
        for _ in 0..turns.rem_euclid(4) {
            let [x, y, z] = point.to_array();
            point = match axis {
                0 => Vec3::new(x, -z, y),
                1 => Vec3::new(z, y, -x),
                _ => Vec3::new(-y, x, z),
            };
        }
    }
    point
}

const FACE_NORMALS: [Vec3; 6] = [
    Vec3::NEG_Y,
    Vec3::Y,
    Vec3::NEG_Z,
    Vec3::Z,
    Vec3::NEG_X,
    Vec3::X,
];
const UV_AXES: [[Vec3; 2]; 6] = [
    [Vec3::X, Vec3::NEG_Z],
    [Vec3::X, Vec3::Z],
    [Vec3::NEG_X, Vec3::NEG_Y],
    [Vec3::X, Vec3::NEG_Y],
    [Vec3::Z, Vec3::NEG_Y],
    [Vec3::NEG_Z, Vec3::NEG_Y],
];

fn rotate_direction(dir: usize, turns: [i8; 3]) -> usize {
    let normal = rotate_attached(FACE_NORMALS[dir], turns);
    FACE_NORMALS.iter().position(|&v| v == normal).unwrap()
}

pub(crate) fn face_uvs(face: BakedFace, dir: usize) -> [[f32; 2]; 4] {
    CORNERS.map(|[mut x, mut y]| {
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
    })
}

fn attached_uvs(
    face: BakedFace,
    from: usize,
    to: usize,
    turns: [i8; 3],
    lock: bool,
) -> [[f32; 2]; 4] {
    let [_, u, v] = AXES[from];
    let [_, target_u, target_v] = AXES[to];
    let mut result = [[0.; 2]; 4];
    for ([x, y], [mut tex_u, mut tex_v]) in CORNERS.into_iter().zip(face_uvs(face, from)) {
        let mut corner = Vec3::ZERO;
        corner[u] = x as f32 - 0.5;
        corner[v] = y as f32 - 0.5;
        let corner = rotate_attached(corner, turns);
        let target = CORNERS
            .iter()
            .position(|&[x, y]| {
                [x, y]
                    == [
                        usize::from(corner[target_u] > 0.),
                        usize::from(corner[target_v] > 0.),
                    ]
            })
            .unwrap();
        if lock {
            let [u_axis, v_axis] = UV_AXES[from];
            let vector = rotate_attached(u_axis * (tex_u - 0.5) + v_axis * (tex_v - 0.5), turns);
            [tex_u, tex_v] = UV_AXES[to].map(|axis| 0.5 + vector.dot(axis));
        }
        result[target] = [tex_u, tex_v];
    }
    result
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
        let vertices = self.custom_vertices(points, uv, layer, lights, shade, tint);
        if self.transparent() {
            self.mesh.custom_translucent.extend(vertices);
        } else {
            self.mesh.custom_opaque.extend(vertices);
        }
    }

    fn custom_vertices(
        &self,
        points: [Vec3; 4],
        uv: [[f32; 2]; 4],
        layer: u16,
        lights: [u8; 4],
        shade: [u8; 4],
        tint: u32,
    ) -> [CustomVertex; 6] {
        let mut base = Vec3::from_array(self.p.map(|x| x as f32)) + self.model_offset;
        if self.visual.archetype == Archetype::Torch && (1..=4).contains(&self.meta) {
            let wall = [Vec3::NEG_X, Vec3::X, Vec3::NEG_Z, Vec3::Z][(self.meta - 1) as usize];
            base += wall * 0.5 + Vec3::Y * (3.5 / 16.);
        }
        TRI.map(|i| CustomVertex {
            pos: (base + points[i] / 16.).to_array(),
            uv: uv[i],
            tex_layer: layer.into(),
            light_and_shade: u32::from(lights[i])
                | u32::from(shade[i]) << 8
                | (u32::from(self.visual.archetype == Archetype::Cross) << 16),
            tint_rgba: tint | 0xff000000,
        })
    }
    fn face(&mut self, desc: FaceDesc) {
        let FaceDesc {
            mut lo,
            mut hi,
            mut dir,
            mut face,
            mut rotation,
            shaded,
            ambient,
            light_emission,
            attached: (turns, uvlock),
            merge,
        } = desc;
        let uv_override = if turns == [0; 3] {
            None
        } else {
            let source_dir = dir;
            dir = rotate_direction(dir, turns);
            face.cull_face = face
                .cull_face
                .map(|d| rotate_direction(d as usize, turns) as u8);
            let center = Vec3::splat(8.);
            let transform = |p| center + rotate_attached(p - center, turns);
            let a = transform(lo);
            let b = transform(hi);
            lo = a.min(b);
            hi = a.max(b);
            if let Some((pivot, q, scale)) = rotation {
                let basis = glam::Mat3::from_cols(
                    rotate_attached(Vec3::X, turns),
                    rotate_attached(Vec3::Y, turns),
                    rotate_attached(Vec3::Z, turns),
                );
                let attached = Quat::from_mat3(&basis);
                rotation = Some((
                    transform(pivot),
                    attached * q * attached.conjugate(),
                    // Permute scale axes without discarding the bed underside reflection.
                    basis.abs() * scale,
                ));
            }
            Some(attached_uvs(face, source_dir, dir, turns, uvlock))
        };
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
        let block_emission = self.table.light_emission(self.id);
        let emission = block_emission.max(light_emission);
        let max_occlusion = if block_emission == 15 {
            0.
        } else {
            10. * (1. - f32::from(light_emission) / 15.)
        };
        let (lights, occlusion) = if ambient && shaded && self.smooth_lighting {
            let sample = |index| smooth(&self.scratch.cells, index, dir, emission, max_occlusion);
            let (outer_light, outer_ao) = sample(front);
            let (light, ao) = if outer {
                (outer_light, outer_ao)
            } else {
                let (inner_light, inner_ao) = sample(idx);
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
            (
                [raise_block_light(self.scratch.cells[idx].light, emission); 4],
                [0.; 4],
            )
        };
        let tint = if face.tint_index >= 0 {
            self.tint
        } else {
            0xffffff
        };
        let start = Vec3::from_array(self.p.map(|x| (x * 16) as f32)) + anchor;
        let def = default_uv(dir as u8, lo.to_array(), hi.to_array());
        let ao_codes = if !self.item
            && self.moving.is_none()
            && rotation.is_none()
            && uv_override.is_none()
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
            let origin = start.to_array().map(|x| x as u16);
            let block_aligned = origin.into_iter().all(|c| (c & 15) == 0);
            let mut codes = [0u8; 4];
            let mut ok = true;
            for (i, &a) in occlusion.iter().enumerate() {
                if let Some(code) = encode_ao(a)
                    && (block_aligned || code < 4)
                {
                    codes[i] = code;
                } else {
                    ok = false;
                    break;
                }
            }
            ok.then_some((origin, codes))
        } else {
            None
        };
        if let Some((origin, ao)) = ao_codes {
            let cutout =
                self.assets.atlas.layer_has_alpha[face.layer as usize] && !self.transparent();
            let all_integer_ao = ao.iter().all(|&c| c < 4);
            let packed = PackedQuad::pack(QuadFace {
                origin,
                size: [delta[u] as u16, delta[v] as u16],
                direction: dir as u8,
                layer: face.layer,
                light: lights,
                ao,
                tint,
                fluid_uv: self.visual.archetype == Archetype::Fluid,
                flip: all_integer_ao && occlusion[0] + occlusion[2] > occlusion[1] + occlusion[3],
            });
            if self.transparent() {
                self.mesh.translucent_quads.push(packed);
            } else if self.greedy && merge {
                let i = dir * 4096 + self.p[axis] * 256 + self.p[v] * 16 + self.p[u];
                self.scratch.mask[i] = packed;
                self.scratch.plane_dirty[dir] |= 1u16 << self.p[axis];
            } else if cutout {
                let bucket = if face.cull_face.is_none() { 6 } else { dir };
                self.scratch.cutout_buckets[bucket].push(packed);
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
            let uv = uv_override.unwrap_or_else(|| face_uvs(face, dir));
            let shade = if shaded {
                [0.5, 1., 0.782958, 0.782958, 0.580845, 0.580845][dir]
            } else {
                1.
            };
            let shades =
                occlusion.map(|a| (255. * shade * (1. - a * 0.25).clamp(0., 1.)).round() as u8);
            if !self.item
                && self.moving.is_none()
                && !self.transparent()
                && matches!(self.id, 290..=300 | 510..=512 | 522 | 525 | 550 | 570..=574 | 590..=599 | 610 | 631 | 632 | 825 | 870..=874 | 890..=892 | 920..=923 | BASKET | 691 | 721)
            {
                // Java culls back faces in its solid terrain pass. Keep the model's
                // winding for open ends, cutouts and mirrored interior elements.
                let mut vertices =
                    self.custom_vertices(points, uv, face.layer, lights, shades, tint);
                if matches!(dir, 1 | 2 | 5) {
                    vertices.swap(1, 2);
                    vertices.swap(4, 5);
                }
                self.mesh.leaf_faces.extend(vertices);
            } else {
                self.custom(points, uv, face.layer, lights, shades, tint);
            }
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
                light_emission: 0,
                attached: ([0; 3], false),
                merge: lo == [0.; 3] && hi == [16.; 3] && self.table.is_opaque(self.id),
            });
        }
    }
    /// `BlockModelWireRedstone`: straight or trimmed cross dust, 1/64 above the
    /// floor, tinted from `misc/colors_redstone.png` by power level.
    fn wire(&mut self) {
        let up_open = !self.neighbor(1).opaque;
        let conn: [bool; 4] = std::array::from_fn(|i| {
            let (dir, dx, dz) = [(2usize, 0isize, -1isize), (3, 0, 1), (4, -1, 0), (5, 1, 0)][i];
            let n = self.neighbor(dir);
            bta_world::redstone::wire_connects(n.id, bta_world::Direction::ALL[dir], n.meta)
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
    fn fence_connects(&self, cell: Cell, dir: usize) -> bool {
        // BlockLogicSign.getAttachedSide uses the opposite of the facing.
        if matches!(cell.id, 710 | 711 | 713 | 714) && usize::from(cell.meta & 15) == dir {
            return true;
        }
        let tag = if matches!(self.id, 890 | 892) {
            "CHAINLINK_FENCES_CONNECT"
        } else {
            "FENCES_CONNECT"
        };
        self.assets
            .registry
            .block_props(cell.id)
            .is_some_and(|p| p.tags.iter().any(|t| t == tag))
    }

    /// BlockModelGenericFenceThin uses a rotated half panel for each connection.
    fn thin_fence(&mut self) {
        let connections = |dy: isize| {
            let index = self.index.wrapping_add_signed(dy * STRIDE[1]);
            [2, 4, 3, 5].map(|dir| {
                let cell = self.scratch.cells[index.wrapping_add_signed(normal(dir))];
                self.fence_connects(cell, dir)
            })
        };
        let here = connections(0);
        let above = if self.neighbor(1).id == self.id {
            connections(1)
        } else {
            [false; 4]
        };
        // A turn or endpoint anywhere in a continuous stack carries the post
        // through straight segments as well (BlockLogicFenceThin.shouldDrawColumn).
        let needs_post = |links: [bool; 4]| {
            !matches!(
                links,
                [true, false, true, false] | [false, true, false, true]
            )
        };
        let mut post = needs_post(here);
        for step in [-1, 1] {
            let mut dy = step;
            while !post
                && (-1..=16).contains(&(self.p[1] as isize + dy))
                && self.cell_at(0, dy, 0).id == self.id
            {
                post = needs_post(connections(dy));
                dy += step;
            }
        }
        let [column, side, top] = self.assets.visuals.thin_fence_models(self.id);
        for (turn, model) in here
            .into_iter()
            .enumerate()
            .filter_map(|(i, connected)| {
                connected.then_some((i, if above[i] { side } else { top }))
            })
            .chain(post.then_some((0, column)))
        {
            let Some(model) = model else { continue };
            for e in &model.elements {
                for (dir, face) in e.faces.iter().enumerate() {
                    let Some(face) = face else { continue };
                    self.face(FaceDesc {
                        lo: e.from.into(),
                        hi: e.to.into(),
                        dir,
                        face: *face,
                        rotation: None,
                        shaded: e.shade,
                        ambient: model.ambient_occlusion,
                        light_emission: e.light_emission,
                        attached: ([0, turn as i8, 0], turn != 0),
                        merge: false,
                    });
                }
            }
        }
    }
    // BlockModelFire.render emits both windings only for wall-mounted fire.
    fn fire(&mut self, section: SectionPos, layer: u16, force_standing: bool) {
        let below = self.neighbor(0);
        let standing = force_standing
            || self.item
            || self.table.is_normal_cube(below.id, below.meta)
            || self.table.catches_fire(below.id);
        let burning = [4, 5, 2, 3, 1].map(|dir| self.table.catches_fire(self.neighbor(dir).id));
        let [x, y, z] = [section.x, section.y, section.z].map(|s| s * 16);
        let [dx, dy, dz] = self.p.map(|v| v as i32);
        let flip = !standing && (((x + dx) / 2 + (y + dy) / 2 + (z + dz) / 2) & 1 != 0);
        let light = self.scratch.cells[self.index].light | 0xf0;
        let item = self.item;
        let mut sheet = |points: [[f32; 3]; 4], reverse: bool, single_sided: bool| {
            let (u, v) = if reverse { (1., 0.) } else { (0., 1.) };
            let points = points.map(|p| Vec3::from_array(p) * 16.);
            let uv = [[u, 0.], [u, 1.], [v, 1.], [v, 0.]];
            if single_sided && !item {
                // Reuse the back-face-culled terrain pass for Java's single quads.
                let vertices =
                    self.custom_vertices(points, uv, layer, [light; 4], [255; 4], self.tint);
                self.mesh.leaf_faces.extend(vertices);
            } else {
                self.custom(points, uv, layer, [light; 4], [255; 4], self.tint);
            }
        };
        let mut upright = |along_x: bool, bottom: f32, top: f32, back: bool, flip_u: bool| {
            let y = if standing { 0. } else { 0.0625 };
            let mut points = [
                [top, y + 1.4, 0.],
                [bottom, y, 0.],
                [bottom, y, 1.],
                [top, y + 1.4, 1.],
            ];
            if back {
                points.reverse();
            }
            sheet(
                points.map(|[a, b, c]| if along_x { [c, b, a] } else { [a, b, c] }),
                flip_u,
                standing,
            );
        };
        if standing {
            // Inner sheets start at uMax, outer sheets at uMin.
            upright(false, 0.7, 0.2, true, true);
            upright(false, 0.3, 0.8, false, true);
            upright(true, 0.3, 0.8, true, true);
            upright(true, 0.7, 0.2, false, true);
            upright(false, 0., 0.1, false, false);
            upright(false, 1., 0.9, true, false);
            upright(true, 1., 0.9, false, false);
            upright(true, 0., 0.1, true, false);
            return;
        }
        for (side, &burns) in burning[..4].iter().enumerate() {
            if burns {
                let high = side % 2 == 1;
                upright(
                    side >= 2,
                    if high { 1. } else { 0. },
                    if high { 0.8 } else { 0.2 },
                    false,
                    (side >= 2) ^ flip,
                );
            }
        }
        if burning[4] {
            for (a, b) in [(0., 1.), (1., 0.)] {
                let points = [[a, 0.8, a], [b, 1., a], [b, 1., b], [a, 0.8, b]];
                sheet(
                    points.map(|[x, y, z]| {
                        if (dx + dy + dz) & 1 == 0 {
                            [z, y, 1. - x]
                        } else {
                            [x, y, z]
                        }
                    }),
                    true,
                    true,
                );
            }
        }
    }

    // BlockLogicConduit.getPower(WorldSource, pos) in the chunk render cache.
    fn conduit_power(&self) -> u8 {
        let upper = self.meta >> 4;
        if self.meta & 15 != 0 || upper == 15 {
            return upper;
        }
        if !(9..=14).contains(&upper) {
            return 0;
        }
        // A powered cap uses its incoming signal minus one, defaulting to
        // full strength when no positive converted signal reaches the cap.
        let side = usize::from(upper - 9);
        let neighbor = self.neighbor(side);
        let shape = neighbor.meta & 15;
        let signal = match neighbor.id {
            REDSTONE_WIRE => shape,
            824 if shape != 0 => {
                let (turns, _) = self.visual.attached_rotation(neighbor.meta).unwrap();
                let other = if shape <= 3 { 1 } else { 2 };
                if [0, other]
                    .iter()
                    .any(|&d| rotate_direction(d, turns) == (side ^ 1))
                {
                    neighbor.meta >> 4
                } else {
                    0
                }
            }
            _ => 0,
        };
        if signal > 1 { signal - 1 } else { 15 }
    }

    pub(super) fn emit(&mut self, section: SectionPos) {
        use Archetype::*;
        let v = self.visual;
        let meta = self.meta;
        if self.id == 824 {
            // BlockColorConduit's pinned colors_conduit.png has 16 red swatches.
            let power = if self.item { 0 } else { self.conduit_power() };
            self.tint = (100 + 10 * u32::from(power)) << 16;
        }
        let full = [16.; 3];
        let zero = [0.; 3];
        let upright = |angle: f32, axis: Vec3| {
            Some((
                Vec3::new(8., 0., 8.),
                Quat::from_axis_angle(axis, angle.to_radians()),
                Vec3::ONE,
            ))
        };
        // BlockModelGenericBrazier adds standing fire to the attached active model.
        if self.id == 632 && !self.item {
            let layer = self.assets.atlas.layer("minecraft:block/fire");
            self.fire(section, layer, true);
        }
        match v.archetype {
            Empty => return,
            Fire => return self.fire(section, v.side_layers[0], false),
            Cross => {
                let inset = 0.8;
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
            Stairs if self.assets.visuals.model(&v).is_none() => {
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
                    if self.fence_connects(cell, dir) {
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
            Fence if !self.item && matches!(self.id, 890..=892) => {
                self.thin_fence();
                return;
            }
            Rail => {
                let shape = if self.id == 540 { meta } else { meta & 7 };
                let layer = if self.id == 540 && shape >= 6 {
                    self.assets.atlas.layer("minecraft:block/rail/turn")
                } else {
                    v.side_layers[0]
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
                // BlockModelRail lifts the entire track 1/16 block above its support.
                let points = CORNERS.map(|[x, z]| {
                    Vec3::new(x as f32 * 16., 1. + h(x, z) as f32 * 16., z as f32 * 16.)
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
        // BlockModelGenericPortal.renderAttached draws both orientations only
        // where this portal type continues along both horizontal axes.
        let junction = !self.item
            && v.is_portal()
            && (2..=3).any(|dir| self.neighbor(dir).id == self.id)
            && (4..=5).any(|dir| self.neighbor(dir).id == self.id);
        let attached = if self.item || junction {
            ([0; 3], false)
        } else if let Some(attached) = v.attached_rotation(meta) {
            attached
        } else {
            return;
        };
        let model = if self.moving == Some(super::MovingModel::HalfHead) {
            self.assets.visuals.piston_head(meta, true)
        } else if self.item {
            self.assets.visuals.model(&v)
        } else {
            self.assets.visuals.attached_model(&v, meta)
        };
        if let Some(model) = model.filter(|m| !m.elements.is_empty()) {
            let spikes = if self.item {
                None
            } else {
                self.assets.visuals.raised_spikes(&v, meta)
            };
            for (model, e) in std::iter::once(model)
                .chain(spikes)
                .chain(self.assets.visuals.plant_overlay(self.id, meta, self.item))
                .flat_map(|m| m.elements.iter().map(move |e| (m, e)))
            {
                let a = Vec3::from(e.from);
                let b = Vec3::from(e.to);
                let lo = a.min(b);
                let hi = a.max(b);
                // Smart leaves, jars and lanterns reverse the inner cuboid's X axis to
                // expose an inside-facing surface with the same UV layout.
                let mirrored_inner =
                    matches!(self.id, 290..=300 | 870..=874 | 920..=923) && a.x > b.x;
                let rotation = if mirrored_inner {
                    Some(((lo + hi) * 0.5, Quat::IDENTITY, Vec3::new(-1., 1., 1.)))
                } else if self.id == 610 && a.z > b.z {
                    // Both bed halves reverse Z to face the bottom boards inward.
                    Some(((lo + hi) * 0.5, Quat::IDENTITY, Vec3::new(1., 1., -1.)))
                } else {
                    e.rotation
                        .as_ref()
                        .map(|r| {
                            let axis = [Vec3::X, Vec3::Y, Vec3::Z][r.axis as usize];
                            let angle = r.angle.to_radians();
                            let scale = if r.rescale {
                                // Dragonfly C_Element folds degrees into a quarter turn.
                                // The pumpkin leaves use ±10°, where secant differs.
                                let t = (45. - ((r.angle + 90.) % 90. - 45.).abs()) / 45.;
                                axis + (Vec3::ONE - axis) * (1. + t * t).sqrt()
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
                        // Baskets and braziers reverse X on the inner element. Normalizing
                        // its bounds loses the inward winding. Keep each plane at
                        // its original position but light it from inside the model.
                        let (mut lo, mut hi, mut dir) = (lo, hi, dir);
                        let mut face = *face;
                        if matches!(self.id, BASKET | 631 | 632) && a.x > b.x {
                            let axis = AXES[dir][0];
                            if dir.is_multiple_of(2) {
                                hi[axis] = lo[axis];
                            } else {
                                lo[axis] = hi[axis];
                            }
                            // The mirrored down face reverses X. Switching to
                            // the up face also reverses the V convention.
                            if matches!(self.id, 631 | 632) && dir == 0 {
                                face.rotation = (face.rotation + 180) % 360;
                            }
                            dir ^= 1;
                        }
                        let desc = FaceDesc {
                            lo,
                            hi,
                            dir,
                            face,
                            rotation,
                            shaded: e.shade,
                            ambient: model.ambient_occlusion,
                            light_emission: e.light_emission,
                            attached,
                            merge: model.elements.len() == 1
                                && lo == Vec3::ZERO
                                && hi == Vec3::splat(16.)
                                && self.table.is_opaque(self.id),
                        };
                        self.face(desc);
                        if junction {
                            self.face(FaceDesc {
                                attached: ([0, 1, 0], false),
                                ..desc
                            });
                        }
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
    matches!(id, 80 | 81)
}
