use crate::{
    FrameDetails, RenderFrameInput,
    atlas_gpu::{AtlasGpu, misc},
    extra::{ExtraEntity, RenderExtraState, TileEntityKind},
    mesh::{AXES, CORNERS, TRI},
};
use bta_assets::PreparedAssets;
use bta_world::BlockPos;
use bta_world::entities::EntityKind;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::f32::consts::PI;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct OverlayVertex {
    pub p: [f32; 3],
    pub color: [u8; 4],
    pub uv: [f32; 2],
    pub layer: u32,
    pub flags: u32,
}
/// Flag bits shared with `overlay.wgsl`.
pub(crate) mod flags {
    pub const FULLBRIGHT: u32 = 4;
    pub const MISC: u32 = 8;
    pub const FONT: u32 = 16;
    pub const SOLID: u32 = 64;
    pub const NO_FOG: u32 = 128;
    /// Packed light in bits 8..16 and full face brightness in bits 16..24.
    pub fn lit(light: u8) -> u32 {
        (u32::from(light) << 8) | (255 << 16)
    }
}
/// Push a quad as two triangles.
pub(crate) fn push_quad(
    out: &mut Vec<OverlayVertex>,
    points: [Vec3; 4],
    uv: [[f32; 2]; 4],
    color: [u8; 4],
    layer: u32,
    flags: u32,
) {
    out.extend(TRI.map(|i| OverlayVertex {
        p: points[i].to_array(),
        color,
        uv: uv[i],
        layer,
        flags,
    }));
}
#[derive(Clone, Copy)]
struct Material {
    layer: u32,
    flags: u32,
    color: [u8; 4],
}
impl Material {
    fn block(layer: u16, light: u8, hand: bool) -> Self {
        Self {
            layer: layer.into(),
            flags: u32::from(hand) | (u32::from(light) << 8) | (255 << 16),
            color: [255; 4],
        }
    }
    pub fn with_shade(mut self, s: f32) -> Self {
        self.flags = (self.flags & 0xffff) | (((s.clamp(0., 1.) * 255.).round() as u32) << 16);
        self
    }
}
fn quad(out: &mut Vec<OverlayVertex>, points: [Vec3; 4], uv: [[f32; 2]; 4], mat: Material) {
    out.extend(TRI.map(|i| OverlayVertex {
        p: points[i].to_array(),
        color: mat.color,
        uv: uv[i],
        layer: mat.layer,
        flags: mat.flags,
    }));
}
fn extrude(
    out: &mut Vec<OverlayVertex>,
    basis: Mat4,
    bits: &[u16; 16],
    m: Material,
    normal_xform: Option<Mat4>,
) {
    const HALF: f32 = 1. / 32.;
    let l0 = Vec3::new(0.2, 1.0, -0.7).normalize();
    let l1 = Vec3::new(-0.2, 1.0, 0.7).normalize();
    let fullbright = m.flags & flags::FULLBRIGHT != 0;
    let shade_for = |n: Vec3, fallback: f32| {
        if fullbright {
            return 1.0;
        }
        let Some(nt) = normal_xform else {
            return fallback;
        };
        let nw = nt
            .transform_vector3(basis.transform_vector3(n))
            .normalize_or_zero();
        (0.5 + 0.5 * (nw.dot(l0).max(0.0) + nw.dot(l1).max(0.0))).clamp(0.0, 1.0)
    };
    let point = |u: f32, v: f32, z| basis.transform_point3(Vec3::new(u - 0.5, 0.5 - v, z));
    let uv = CORNERS.map(|[x, y]| [x as f32, y as f32]);
    for z in [-HALF, HALF] {
        let face_m = m.with_shade(shade_for(Vec3::new(0., 0., z.signum()), 1.0));
        quad(out, uv.map(|[u, v]| point(u, v, z)), uv, face_m);
    }
    let opaque = |x: i32, y: i32| {
        (0..16).contains(&x) && (0..16).contains(&y) && (bits[y as usize] & (1 << x) != 0)
    };
    for y in 0..16 {
        for x in 0..16 {
            if !opaque(x, y) {
                continue;
            }
            let (u, v) = (x as f32 / 16., y as f32 / 16.);
            let (r, b) = (u + 1. / 16., v + 1. / 16.);
            for (dx, dy, start, end, fallback, n) in [
                (-1, 0, [u, v], [u, b], 0.8, Vec3::NEG_X),
                (1, 0, [r, v], [r, b], 0.8, Vec3::X),
                (0, -1, [u, v], [r, v], 1., Vec3::Y),
                (0, 1, [u, b], [r, b], 0.6, Vec3::NEG_Y),
            ] {
                if opaque(x + dx, y + dy) {
                    continue;
                }
                let [[a, b], [c, d]] = [start, end];
                quad(
                    out,
                    [
                        point(a, b, -HALF),
                        point(c, d, -HALF),
                        point(c, d, HALF),
                        point(a, b, HALF),
                    ],
                    [[u + 1. / 32., v + 1. / 32.]; 4],
                    m.with_shade(shade_for(n, fallback)),
                );
            }
        }
    }
}
fn t(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}
fn rx(d: f32) -> Mat4 {
    Mat4::from_rotation_x(d.to_radians())
}
fn ry(d: f32) -> Mat4 {
    Mat4::from_rotation_y(d.to_radians())
}
fn rz(d: f32) -> Mat4 {
    Mat4::from_rotation_z(d.to_radians())
}
pub(crate) fn hand_pose(d: &FrameDetails<'_>, arm: bool) -> Mat4 {
    let s = d.swing_progress.clamp(0., 1.);
    let a = (s.sqrt() * PI).sin();
    let b = (s * PI).sin();
    let c = (s * s * PI).sin();
    let wave = (s.sqrt() * PI * 2.).sin();
    let step = -d.walk_dist * PI;
    let bob = t(
        step.sin() * d.bob_velocity * 0.5,
        -(step.cos() * d.bob_velocity).abs(),
        0.,
    ) * rz(step.sin() * d.bob_velocity * 3.)
        * rx(((step - 0.2).cos() * d.bob_velocity).abs() * 5.);
    let lower = (1. - d.equip_progress.clamp(0., 1.)) * 0.6;
    if arm {
        bob * t(-0.3 * a, 0.4 * wave, -0.4 * b)
            * t(0.64, -0.6 - lower, -0.72)
            * ry(45. + a * 70.)
            * rz(-c * 20.)
            * t(-1., 3.6, 3.5)
            * rz(120.)
            * rx(200.)
            * ry(-135.)
            * t(5.6, 0., 0.)
            * Mat4::from_scale(Vec3::new(1., 1., -1.) / 16.)
            * t(0., 16., 0.)
            * rx(180.)
            * t(0., -8., 0.)
    } else {
        bob * t(-a * 0.4, wave * 0.2, -b * 0.2)
            * t(0.5625, -0.515625 - lower, -0.725)
            * ry(45. - c * 20.)
            * rz(-a * 20.)
            * rx(-a * 80.)
            * ry(-45.)
    }
}
pub(crate) struct ItemMeshes {
    table: bta_world::BlockTable,
    geometry: std::collections::BTreeMap<(u16, u8), Vec<crate::CustomVertex>>,
}
impl ItemMeshes {
    pub fn new(assets: &PreparedAssets) -> Self {
        Self {
            table: bta_world::BlockTable::from_registry(&assets.registry),
            geometry: Default::default(),
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn item(
    cache: &mut ItemMeshes,
    out: &mut Vec<OverlayVertex>,
    assets: &PreparedAssets,
    atlas: &AtlasGpu,
    id: Option<u16>,
    layer: u16,
    meta: u8,
    base: Mat4,
    light: u8,
    hand: bool,
    tint: [u8; 4],
    normal_xform: Option<Mat4>,
) {
    if let Some(id) = id.filter(|id| assets.item_is_render_3d(*id)) {
        let block = assets
            .registry
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.block_id)
            .unwrap_or(id);
        let basis = if hand {
            // BlockModelStandard.DEFAULT_BLOCK_FIRST_PERSON_RIGHT_HAND: Ry(45°), scale 0.4.
            base * ry(45.) * Mat4::from_scale(Vec3::splat(0.4))
        } else {
            base
        };
        let geometry = cache
            .geometry
            .entry((block, meta))
            .or_insert_with(|| crate::mesher::item_vertices(assets, &cache.table, block, meta));
        out.extend(geometry.iter().map(|v| OverlayVertex {
            p: basis.transform_point3(Vec3::from(v.pos) - 0.5).to_array(),
            uv: v.uv,
            layer: v.tex_layer,
            color: if v.tint_rgba & 0xffffff == 0 {
                tint
            } else {
                [255; 4]
            },
            flags: u32::from(hand) | (u32::from(light) << 8) | ((v.light_and_shade & 0xff00) << 8),
        }));
    } else if let Some(bits) = atlas.icon_pixels.get(layer as usize) {
        let basis = if hand {
            // ItemModelStandard.DEFAULT_ITEM_FIRST_PERSON_RIGHT_HAND &
            // ItemModelDispatcher.HANDHELD_FIRST_PERSON_RIGHT_HAND (rods use Ry(+90°)).
            let is_rod = id.is_some_and(|id| {
                assets
                    .registry
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .is_some_and(|i| i.namespace_id.contains("fishingrod"))
            });
            if is_rod {
                base * t(0.0, 0.1, 0.05) * ry(90.) * rz(25.) * Mat4::from_scale(Vec3::splat(0.68))
            } else {
                base * t(0.070625, 0.2, 0.070625)
                    * ry(-90.)
                    * rz(25.)
                    * Mat4::from_scale(Vec3::splat(0.68))
            }
        } else {
            base
        };
        let mut m = Material::block(layer, light, hand);
        if id.is_some_and(|id| assets.item_is_fullbright(id)) {
            m.flags |= 4;
        }
        extrude(out, basis, bits, m, normal_xform);
    }
}
/// Vertex ranges of the overlay buffer, in draw order.
#[derive(Clone, Default, Debug)]
pub(crate) struct OverlayRanges {
    pub lines: std::ops::Range<u32>,
    pub opaque: std::ops::Range<u32>,
    pub hand: std::ops::Range<u32>,
    pub blend: std::ops::Range<u32>,
    pub add: std::ops::Range<u32>,
    pub mul: std::ops::Range<u32>,
}

/// World state the effect builders query (column heights and solid blocks).
pub(crate) struct EffectWorld<'a> {
    pub world: Option<&'a bta_world::World>,
    pub height: &'a dyn Fn(i32, i32) -> Option<i32>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build(
    cache: &mut ItemMeshes,
    sample_light: &impl Fn(Vec3) -> u8,
    frame: &RenderFrameInput,
    d: &FrameDetails<'_>,
    extra: &RenderExtraState,
    env: &EffectWorld<'_>,
    assets: &PreparedAssets,
    atlas: &AtlasGpu,
    out: &mut Vec<OverlayVertex>,
) -> OverlayRanges {
    out.clear();
    let show_outlines = d.show_hand && extra.photo_ortho.is_none();
    if show_outlines && let Some(hit) = frame.selection {
        let p = hit.pos;
        let origin = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        let bounds = d.selected_bounds.unwrap_or([0., 0., 0., 1., 1., 1.]);
        push_wire_box(out, origin, bounds, [0, 0, 0, 108]);
    }
    if show_outlines && let Some(p) = extra.easy_bridge_outline {
        let origin = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        push_wire_box(out, origin, [0., 0., 0., 1., 1., 1.], [220, 240, 255, 180]);
    }
    // Fishing rod lines from owner's eye/hand to bobber.
    for e in &extra.entities {
        if let ExtraEntity::FishingBobber { owner_eye } = e.kind {
            let start = owner_eye.as_vec3();
            let end = e.position.as_vec3();
            let steps = 16;
            for i in 0..steps {
                let t0 = i as f32 / steps as f32;
                let t1 = (i + 1) as f32 / steps as f32;
                let pt = |t: f32| {
                    let mut p = start.lerp(end, t);
                    p.y -= (t * std::f32::consts::PI).sin() * 0.25;
                    p
                };
                for p in [pt(t0), pt(t1)] {
                    out.push(OverlayVertex {
                        p: p.to_array(),
                        color: [16, 16, 16, 255],
                        uv: [0.; 2],
                        layer: u32::MAX,
                        flags: 0,
                    });
                }
            }
        }
    }
    let lines = out.len() as u32;
    for e in &frame.entities {
        let p = e.position.as_vec3();
        let lit = sample_light(p + Vec3::Y * 0.5);
        if let EntityKind::Dropped(stack) = e.kind {
            let basis = Mat4::from_translation(p + Vec3::Y * 0.15)
                * ry(e.yaw)
                * Mat4::from_scale(Vec3::splat(0.3));
            item(
                cache,
                out,
                assets,
                atlas,
                Some(stack.id),
                atlas.item_layers.get(&stack.id).copied().unwrap_or(0),
                stack.meta as u8,
                basis,
                lit,
                false,
                [255; 4],
                None,
            );
        }
    }
    // EntityRendererSnowball: the projectile's item icon, turned to face the camera.
    let eye = frame.camera_pos.as_vec3();
    for e in &extra.entities {
        let ExtraEntity::Projectile { item: id, scale } = e.kind else {
            continue;
        };
        let p = e.position.as_vec3();
        let to_cam = eye - p;
        let yaw = to_cam.x.atan2(to_cam.z).to_degrees();
        let basis =
            Mat4::from_translation(p) * ry(yaw) * Mat4::from_scale(Vec3::splat(0.5 * scale));
        item(
            cache,
            out,
            assets,
            atlas,
            Some(id),
            atlas.item_layers.get(&id).copied().unwrap_or(0),
            0,
            basis,
            sample_light(p),
            false,
            [255; 4],
            None,
        );
    }
    let mut flashes = Vec::new();
    block_entities(cache, out, &mut flashes, extra, frame, assets, sample_light);
    extra_special_entities(out, extra, sample_light);
    paintings(out, extra, atlas, sample_light);
    flags_tile_entities(out, extra, sample_light);
    sign_text(out, extra, assets, sample_light);
    let hand_start = out.len() as u32;
    if extra.photo_ortho.is_none() {
        held_item(cache, sample_light, frame, d, assets, atlas, out);
    }
    let hand_end = out.len() as u32;
    if extra.entity_shadows {
        shadows(out, frame, d, extra, env, sample_light);
    }
    crate::weather_gpu::precipitation(
        out,
        &extra.weather,
        frame.camera_pos,
        frame.season.time,
        frame.partial_tick,
        &|x, z| (env.height)(x, z),
        sample_light,
        &|x, z| {
            env.world
                .and_then(|w| w.temperature_at(x, z))
                .is_some_and(|t| t < 0.15)
        },
    );
    crate::particles_gpu::particles(
        out,
        &extra.particles,
        frame.camera_pos.as_vec3(),
        frame.forward.normalize_or_zero(),
        assets,
        sample_light,
    );
    let blend_end = out.len() as u32;
    out.append(&mut flashes);
    for bolt in &extra.lightning {
        crate::weather_gpu::lightning(out, bolt);
    }
    fireflies(out, extra, frame);
    let add_end = out.len() as u32;
    if let Some((pos, progress)) = extra.breaking.filter(|(_, p)| *p > 0.) {
        let bounds = frame
            .selection
            .filter(|hit| hit.pos == pos)
            .and(d.selected_bounds)
            .unwrap_or([0., 0., 0., 1., 1., 1.]);
        cracks(out, pos, progress, bounds);
    }
    let mul_end = out.len() as u32;
    OverlayRanges {
        lines: 0..lines,
        opaque: lines..hand_start,
        hand: hand_start..hand_end,
        blend: hand_end..blend_end,
        add: blend_end..add_end,
        mul: add_end..mul_end,
    }
}

fn held_item(
    cache: &mut ItemMeshes,
    sample_light: &impl Fn(Vec3) -> u8,
    frame: &RenderFrameInput,
    d: &FrameDetails<'_>,
    assets: &PreparedAssets,
    atlas: &AtlasGpu,
    out: &mut Vec<OverlayVertex>,
) {
    if !d.show_hand {
        return;
    }
    let eye = frame.camera_pos.as_vec3();
    let lit = sample_light(eye);
    let layer = d
        .held_item_id
        .and_then(|id| atlas.item_layers.get(&id).copied())
        .or(frame.held_layer);
    let Some(layer) = layer else {
        return;
    };
    let id = d.held_item_id.or_else(|| {
        atlas
            .item_layers
            .iter()
            .find(|(_, l)| **l == layer)
            .map(|(&id, _)| id)
    });
    let visual = assets
        .visuals
        .get(id.unwrap_or(0) as usize, d.held_item_meta);
    let tint = visual
        .tint
        .colormap_name()
        .and_then(|k| {
            assets.colormaps.get(
                k,
                [
                    "overworld_spring",
                    "overworld_summer",
                    "overworld_fall",
                    "overworld_winter",
                ][frame.season.season() as usize],
            )
        })
        .map_or([255; 4], |map| {
            let temp = d
                .world
                .and_then(|w| w.temperature_at(eye.x.floor() as i32, eye.z.floor() as i32))
                .unwrap_or(0.65);
            let color = map.sample(temp, 0.8);
            [(color >> 16) as u8, (color >> 8) as u8, color as u8, 255]
        });
    // ItemRenderer.renderItemInFirstPerson: normalTransform = inverse(Rx(pitch) * Ry(yaw)).
    let fwd = frame.forward.normalize_or_zero();
    let yaw_deg = (-fwd.x).atan2(fwd.z).to_degrees();
    let pitch_deg = (-fwd.y).clamp(-1.0, 1.0).asin().to_degrees();
    let normal_xform = Some((rx(pitch_deg) * ry(yaw_deg)).inverse());
    item(
        cache,
        out,
        assets,
        atlas,
        id,
        layer,
        d.held_item_meta,
        hand_pose(d, false),
        lit,
        true,
        tint,
        normal_xform,
    );
}

/// `RenderGlobal.drawBlockBreaking`: the damage-stage crack box, 0.002 proud.
pub(crate) fn cracks(out: &mut Vec<OverlayVertex>, pos: BlockPos, progress: f32, b: [f32; 6]) {
    let stage = ((progress * 10.) as u32).min(9);
    let origin = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32);
    let lo = origin + Vec3::from_slice(&b[..3]) - 0.002;
    let hi = origin + Vec3::from_slice(&b[3..]) + 0.002;
    let layer = misc::BREAKING + stage;
    for (dir, [axis, u, v]) in AXES.into_iter().enumerate() {
        let points = CORNERS.map(|[x, y]| {
            let mut p = lo;
            if dir % 2 == 1 {
                p[axis] = hi[axis];
            }
            p[u] = if x == 1 { hi[u] } else { lo[u] };
            p[v] = if y == 1 { hi[v] } else { lo[v] };
            p
        });
        // Block-space UVs so the 16x16 crack tile maps onto the face like terrain.
        let uv = points.map(|p| {
            let local = p - origin;
            [local[u], 1. - local[v]]
        });
        push_quad(
            out,
            points,
            uv,
            [255; 4],
            layer,
            flags::MISC | flags::NO_FOG,
        );
    }
}

/// `EntityRenderer.renderShadow`: a `misc/shadow.png` blob on the ground below.
fn shadows(
    out: &mut Vec<OverlayVertex>,
    frame: &RenderFrameInput,
    d: &FrameDetails<'_>,
    extra: &RenderExtraState,
    env: &EffectWorld<'_>,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    let Some(world) = env.world else {
        return;
    };
    let mut casters: Vec<(Vec3, f32)> = Vec::new();
    for e in &frame.entities {
        let r = match e.kind {
            EntityKind::Dropped(_) => 0.15,
            EntityKind::Passive(_) => 0.5,
        };
        casters.push((e.position.as_vec3(), r));
    }
    casters.extend(d.hostiles.iter().map(|e| (e.position.as_vec3(), 0.5)));
    casters.extend(d.spiders.iter().map(|e| (e.position.as_vec3(), 1.)));
    for e in &extra.entities {
        let r = match &e.kind {
            ExtraEntity::Slime { size, .. } => 0.25 * f32::from(*size),
            ExtraEntity::Spider => 1.,
            ExtraEntity::Squid { .. } | ExtraEntity::Ghast { .. } => 0.,
            ExtraEntity::Boat | ExtraEntity::Minecart => 0.5,
            ExtraEntity::Arrow { .. }
            | ExtraEntity::Painting { .. }
            | ExtraEntity::Projectile { .. } => 0.,
            ExtraEntity::FireflyCluster { .. } => 0.,
            _ => 0.5,
        };
        if r > 0. {
            casters.push((e.position.as_vec3(), r));
        }
    }
    if let Some(p) = &extra.third_person_player {
        casters.push((p.position.as_vec3(), 0.5));
    }
    let eye = frame.camera_pos.as_vec3();
    for (pos, radius) in casters {
        // RenderManager skips shadows beyond 16 blocks of fancy graphics.
        if pos.distance_squared(eye) > 32. * 32. {
            continue;
        }
        let bx = pos.x.floor() as i32;
        let bz = pos.z.floor() as i32;
        let mut ground = None;
        for dy in 0..3 {
            let y = pos.y.floor() as i32 - dy;
            let id = world.block(BlockPos {
                x: bx,
                y: y - 1,
                z: bz,
            });
            if world.blocks.is_opaque(id) {
                ground = Some(y);
                break;
            }
        }
        let Some(gy) = ground else {
            continue;
        };
        let height = pos.y - gy as f32;
        let light = sample_light(Vec3::new(pos.x, gy as f32 + 0.5, pos.z));
        let alpha = ((1. - height / 2.) * 0.5).clamp(0., 1.);
        if alpha <= 0. {
            continue;
        }
        let y = gy as f32 + 1. / 64.;
        let (x0, x1, z0, z1) = (
            pos.x - radius,
            pos.x + radius,
            pos.z - radius,
            pos.z + radius,
        );
        push_quad(
            out,
            [
                Vec3::new(x0, y, z0),
                Vec3::new(x1, y, z0),
                Vec3::new(x1, y, z1),
                Vec3::new(x0, y, z1),
            ],
            [[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
            [255, 255, 255, (alpha * 255.) as u8],
            misc::SHADOW,
            flags::MISC | flags::lit(light),
        );
    }
}

/// Falling sand and primed TNT reuse the block item geometry.
#[allow(clippy::too_many_arguments)]
fn block_entities(
    cache: &mut ItemMeshes,
    out: &mut Vec<OverlayVertex>,
    flashes: &mut Vec<OverlayVertex>,
    extra: &RenderExtraState,
    frame: &RenderFrameInput,
    assets: &PreparedAssets,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for e in &extra.entities {
        let p = e.position.as_vec3();
        let lit = sample_light(p + Vec3::Y * 0.5);
        let (block, meta, scale, flash) = match &e.kind {
            ExtraEntity::FallingBlock { block, meta } => (*block, *meta, 1., None),
            ExtraEntity::PrimedTnt { fuse } => {
                // EntityRendererTNT: swell during the last 10 ticks, flash every 5.
                let t = fuse - frame.partial_tick + 1.;
                let mut s = 1.;
                if t < 10. {
                    let f = (1. - t / 10.).clamp(0., 1.).powi(4);
                    s += f * 0.3;
                }
                let flash =
                    ((*fuse as i32) / 5 % 2 == 0).then(|| (1. - t / 100.).clamp(0., 1.) * 0.8);
                (TNT_BLOCK, 0, s, flash)
            }
            _ => continue,
        };
        let start = out.len();
        let basis =
            Mat4::from_translation(p + Vec3::Y * 0.5) * Mat4::from_scale(Vec3::splat(scale));
        // EntityRendererFallingSand / TNT draw the block model, centred on the entity.
        let geometry = cache
            .geometry
            .entry((block, meta))
            .or_insert_with(|| crate::mesher::item_vertices(assets, &cache.table, block, meta));
        out.extend(geometry.iter().map(|v| OverlayVertex {
            p: basis.transform_point3(Vec3::from(v.pos) - 0.5).to_array(),
            uv: v.uv,
            layer: v.tex_layer,
            color: [255; 4],
            flags: (u32::from(lit) << 8) | ((v.light_and_shade & 0xff00) << 8),
        }));
        if let Some(alpha) = flash {
            let a = (alpha * 255.) as u8;
            flashes.extend(out[start..].iter().map(|v| OverlayVertex {
                color: [255, 255, 255, a],
                flags: flags::SOLID | flags::FULLBRIGHT | (v.flags & !0xffff),
                ..*v
            }));
        }
    }
}

/// `EntityRendererPainting`: art on the front, `art/backing.png` elsewhere.
fn paintings(
    out: &mut Vec<OverlayVertex>,
    extra: &RenderExtraState,
    atlas: &AtlasGpu,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for e in &extra.entities {
        let ExtraEntity::Painting {
            motive,
            width,
            height,
        } = &e.kind
        else {
            continue;
        };
        let Some(&art) = atlas.painting_layers.get(motive.as_str()) else {
            continue;
        };
        let p = e.position.as_vec3();
        let lit = sample_light(p);
        let (w, h, depth) = (f32::from(*width) * 0.5, f32::from(*height) * 0.5, 1. / 32.);
        let m = Mat4::from_translation(p) * ry(e.yaw);
        let f = flags::MISC | flags::lit(lit);
        let corner = |x: f32, y: f32, z: f32| m.transform_point3(Vec3::new(x, y, z));
        // Front faces -Z in entity space (away from the wall).
        push_quad(
            out,
            [
                corner(w, -h, -depth),
                corner(-w, -h, -depth),
                corner(-w, h, -depth),
                corner(w, h, -depth),
            ],
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            [255; 4],
            art,
            f,
        );
        let back_uv = [
            [0., f32::from(*height)],
            [f32::from(*width), f32::from(*height)],
            [f32::from(*width), 0.],
            [0., 0.],
        ];
        for quad in [
            [
                corner(-w, -h, depth),
                corner(w, -h, depth),
                corner(w, h, depth),
                corner(-w, h, depth),
            ],
            [
                corner(-w, h, -depth),
                corner(-w, h, depth),
                corner(w, h, depth),
                corner(w, h, -depth),
            ],
            [
                corner(w, -h, -depth),
                corner(w, -h, depth),
                corner(-w, -h, depth),
                corner(-w, -h, -depth),
            ],
            [
                corner(-w, -h, depth),
                corner(-w, -h, -depth),
                corner(-w, h, -depth),
                corner(-w, h, depth),
            ],
            [
                corner(w, -h, -depth),
                corner(w, -h, depth),
                corner(w, h, depth),
                corner(w, h, -depth),
            ],
        ] {
            push_quad(out, quad, back_uv, [255; 4], misc::ART_BACKING, f);
        }
    }
}

/// `TileEntityRendererSign`: black text centred on the board, 10 px line pitch.
fn sign_text(
    out: &mut Vec<OverlayVertex>,
    extra: &RenderExtraState,
    assets: &PreparedAssets,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for te in &extra.tile_entities {
        let TileEntityKind::Sign {
            lines,
            wall,
            rotation,
        } = &te.kind
        else {
            continue;
        };
        let base = Vec3::new(te.pos.x as f32, te.pos.y as f32, te.pos.z as f32);
        let lit = sample_light(base + 0.5);
        let root = crate::entities_gpu::sign_root(base, *wall, *rotation);
        // Board centre in model pixels; one font pixel is 0.016666668 / (1/16) model px.
        let center_y = if *wall { 13. } else { 20. };
        let px = 16. / 60.;
        let z = 1.05;
        let f = flags::FONT | flags::lit(lit);
        for (row, line) in lines.iter().enumerate() {
            let width = crate::ui::measure_text(&assets.font, line, 1.);
            let mut x = -width / 2.;
            let top = row as f32 * 10. - lines.len() as f32 * 5.;
            for ch in line.chars() {
                let Some(g) = crate::ui::glyph(&assets.font, ch) else {
                    continue;
                };
                if g.width_px > 0. {
                    let (x0, x1) = (x * px, (x + g.width_px) * px);
                    let (y0, y1) = (center_y - top * px, center_y - (top + g.height_px) * px);
                    let pt = |x: f32, y: f32| root.transform_point3(Vec3::new(x, y, z));
                    push_quad(
                        out,
                        [pt(x0, y1), pt(x1, y1), pt(x1, y0), pt(x0, y0)],
                        [[g.u0, g.v1], [g.u1, g.v1], [g.u1, g.v0], [g.u0, g.v0]],
                        [0, 0, 0, 255],
                        u32::from(g.page),
                        f,
                    );
                }
                x += g.advance_px;
            }
        }
    }
}

/// `MobRendererFireflyCluster`: additive glowing points around the cluster.
fn fireflies(out: &mut Vec<OverlayVertex>, extra: &RenderExtraState, frame: &RenderFrameInput) {
    let forward = frame.forward.normalize_or_zero();
    let up_world = if forward.y.abs() > 0.999 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(up_world).normalize_or_zero() * 0.06;
    let up = right.cross(forward).normalize_or_zero() * 0.06;
    let t = frame.season.time as f32 + frame.partial_tick;
    for e in &extra.entities {
        let ExtraEntity::FireflyCluster { count, color } = &e.kind else {
            continue;
        };
        let mut rng = bta_core::rng::JavaRandom::new(e.id as i64);
        let c = color.map(|v| (v.clamp(0., 1.) * 255.) as u8);
        for _ in 0..*count {
            let phase = rng.next_float() * std::f32::consts::TAU;
            let r = Vec3::new(
                rng.next_float() - 0.5,
                rng.next_float() - 0.5,
                rng.next_float() - 0.5,
            );
            let p = e.position.as_vec3()
                + r * 1.5
                + Vec3::new(
                    (t * 0.05 + phase).sin(),
                    (t * 0.07 + phase).cos(),
                    (t * 0.03 + phase).sin(),
                ) * 0.2;
            let pulse = ((t * 0.1 + phase).sin() * 0.5 + 0.5) * 255.;
            push_quad(
                out,
                [
                    p - right - up,
                    p + right - up,
                    p + right + up,
                    p - right + up,
                ],
                [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                [c[0], c[1], c[2], pulse as u8],
                misc::FIREFLY,
                flags::MISC | flags::FULLBRIGHT | flags::lit(0xff),
            );
        }
    }
}

/// `Blocks.TNT` numeric id in BTA 8.0.1.
const TNT_BLOCK: u16 = 580;

fn push_wire_box(out: &mut Vec<OverlayVertex>, origin: Vec3, bounds: [f32; 6], color: [u8; 4]) {
    let lo = Vec3::from_slice(&bounds[..3]) - 0.002;
    let hi = Vec3::from_slice(&bounds[3..]) + 0.002;
    for axis in 0..3 {
        for [a, b] in CORNERS {
            for end in [0, 1] {
                let mut v = Vec3::ZERO;
                v[axis] = end as f32;
                v[(axis + 1) % 3] = a as f32;
                v[(axis + 2) % 3] = b as f32;
                out.push(OverlayVertex {
                    p: (origin + lo + (hi - lo) * v).to_array(),
                    color,
                    uv: [0.; 2],
                    layer: u32::MAX,
                    flags: 0,
                });
            }
        }
    }
}

fn push_solid_box(out: &mut Vec<OverlayVertex>, center: Vec3, half: Vec3, color: [u8; 4], lit: u8) {
    let [x0, y0, z0] = (center - half).to_array();
    let [x1, y1, z1] = (center + half).to_array();
    let faces = [
        (
            [
                Vec3::new(x0, y1, z0),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, y1, z1),
                Vec3::new(x0, y1, z1),
            ],
            1.0_f32,
        ),
        (
            [
                Vec3::new(x0, y0, z1),
                Vec3::new(x1, y0, z1),
                Vec3::new(x1, y0, z0),
                Vec3::new(x0, y0, z0),
            ],
            0.5,
        ),
        (
            [
                Vec3::new(x0, y0, z1),
                Vec3::new(x1, y0, z1),
                Vec3::new(x1, y1, z1),
                Vec3::new(x0, y1, z1),
            ],
            0.8,
        ),
        (
            [
                Vec3::new(x1, y0, z0),
                Vec3::new(x0, y0, z0),
                Vec3::new(x0, y1, z0),
                Vec3::new(x1, y1, z0),
            ],
            0.8,
        ),
        (
            [
                Vec3::new(x1, y0, z1),
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, y1, z1),
            ],
            0.6,
        ),
        (
            [
                Vec3::new(x0, y0, z0),
                Vec3::new(x0, y0, z1),
                Vec3::new(x0, y1, z1),
                Vec3::new(x0, y1, z0),
            ],
            0.6,
        ),
    ];
    for (pts, shade) in faces {
        let c = [
            (f32::from(color[0]) * shade) as u8,
            (f32::from(color[1]) * shade) as u8,
            (f32::from(color[2]) * shade) as u8,
            color[3],
        ];
        push_quad(out, pts, [[0.; 2]; 4], c, u32::MAX, flags::lit(lit));
    }
}

fn extra_special_entities(
    out: &mut Vec<OverlayVertex>,
    extra: &RenderExtraState,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for e in &extra.entities {
        let p = e.position.as_vec3();
        let lit = sample_light(p);
        match e.kind {
            ExtraEntity::FishingBobber { .. } => {
                // Classic red-top / white-bottom fishing bobber.
                push_solid_box(
                    out,
                    p + Vec3::Y * 0.06,
                    Vec3::splat(0.06),
                    [210, 40, 40, 255],
                    lit,
                );
                push_solid_box(
                    out,
                    p - Vec3::Y * 0.06,
                    Vec3::splat(0.06),
                    [235, 235, 235, 255],
                    lit,
                );
            }
            ExtraEntity::Cannonball { bouncy } => {
                let col = if bouncy {
                    [130, 55, 165, 255]
                } else {
                    [48, 48, 52, 255]
                };
                push_solid_box(out, p, Vec3::splat(0.18), col, lit);
            }
            ExtraEntity::Butterfly { color, wing_phase } => {
                // MobRendererButterfly: T(0, +0.25, 0) * S(0.5 * scale) * Ry(yaw) * Rx(-22.5°),
                // wings flap by a = (sin(phase) + 1) * 22.5° + 5° about Z.
                let c = color.map(|v| (v.clamp(0., 1.) * 255.) as u8);
                let col = [c[0], c[1], c[2], 255];
                let flap = ((wing_phase.sin() + 1.) * 22.5 + 5.).to_radians();
                let body = ry(e.yaw) * rx(-22.5);
                let center = p + Vec3::Y * 0.25;
                let mut wing = |side: f32| {
                    let rot = body * rz(side * flap);
                    let w = 0.28;
                    let l = 0.28;
                    let pts = [
                        Vec3::new(0., 0., -l),
                        Vec3::new(side * w, 0., -l),
                        Vec3::new(side * w, 0., l),
                        Vec3::new(0., 0., l),
                    ]
                    .map(|v| center + rot.transform_vector3(v));
                    push_quad(out, pts, [[0.; 2]; 4], col, u32::MAX, flags::lit(lit));
                };
                wing(-1.);
                wing(1.);
            }
            _ => {}
        }
    }
}

fn flags_tile_entities(
    out: &mut Vec<OverlayVertex>,
    extra: &RenderExtraState,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for te in &extra.tile_entities {
        let TileEntityKind::Flag {
            facing,
            pixels,
            palette,
        } = &te.kind
        else {
            continue;
        };
        let base = Vec3::new(
            te.pos.x as f32 + 0.5,
            te.pos.y as f32,
            te.pos.z as f32 + 0.5,
        );
        let lit = sample_light(base + Vec3::Y * 0.5);
        // Wooden flagpole.
        push_solid_box(
            out,
            base + Vec3::Y * 0.75,
            Vec3::new(0.06, 0.75, 0.06),
            [134, 101, 61, 255],
            lit,
        );
        // 24x16 flag banner (rendered as a compact 6x4 macro-grid to stay ultra-fast).
        let rot = ry(f32::from(*facing & 15) * 22.5);
        let cell_w = 1.5 / 6.0;
        let cell_h = 1.0 / 4.0;
        for gy in 0..4usize {
            for gx in 0..6usize {
                let idx = (gy * 4) * 24 + gx * 4;
                let slot = pixels.get(idx).copied().unwrap_or(0);
                let rgb = match slot {
                    1..=3 => palette[usize::from(slot - 1)],
                    _ => [238, 238, 238],
                };
                let x0 = 0.08 + gx as f32 * cell_w;
                let x1 = x0 + cell_w;
                let y1 = 1.5 - gy as f32 * cell_h;
                let y0 = y1 - cell_h;
                let pt = |x: f32, y: f32, z: f32| base + rot.transform_vector3(Vec3::new(x, y, z));
                let col = [rgb[0], rgb[1], rgb[2], 255];
                push_quad(
                    out,
                    [
                        pt(x0, y0, 0.02),
                        pt(x1, y0, 0.02),
                        pt(x1, y1, 0.02),
                        pt(x0, y1, 0.02),
                    ],
                    [[0.; 2]; 4],
                    col,
                    u32::MAX,
                    flags::lit(lit),
                );
                push_quad(
                    out,
                    [
                        pt(x1, y0, -0.02),
                        pt(x0, y0, -0.02),
                        pt(x0, y1, -0.02),
                        pt(x1, y1, -0.02),
                    ],
                    [[0.; 2]; 4],
                    col,
                    u32::MAX,
                    flags::lit(lit),
                );
            }
        }
    }
}
