mod blocks;
mod hand;
mod world;
use crate::{
    FrameCtx, FrameWorld,
    atlas_gpu::{AtlasGpu, misc},
    effects::{EntityAppearance, FrameEffects, TileEntityKind},
    mesh::{AXES, CORNERS, TRI},
};
use blocks::{block_entities, cracks, flags_tile_entities, paintings, push_wire_box, sign_text};
use bta_assets::PreparedAssets;
use bta_world::BlockPos;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
pub(crate) use hand::hand_pose;
use hand::held_item;
use std::f32::consts::PI;
use world::{bobbers_and_cannonballs, fireflies, push_solid_box, shadows};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct OverlayVertex {
    pub(crate) p: [f32; 3],
    pub color: [u8; 4],
    pub(crate) uv: [f32; 2],
    pub(crate) layer: u32,
    pub(crate) flags: u32,
}
/// Flag bits shared with `overlay.wgsl`.
pub(crate) mod flags {
    pub(crate) const FULLBRIGHT: u32 = 4;
    pub(crate) const MISC: u32 = 8;
    pub(crate) const FONT: u32 = 16;
    pub(crate) const SOLID: u32 = 64;
    pub(crate) const NO_FOG: u32 = 128;
    /// Packed light in bits 8..16 and full face brightness in bits 16..24.
    pub(crate) fn lit(light: u8) -> u32 {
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
    pub(crate) fn with_shade(mut self, s: f32) -> Self {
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
pub(crate) struct ItemMeshes {
    table: bta_world::BlockTable,
    geometry: std::collections::BTreeMap<(u16, u8), Vec<crate::CustomVertex>>,
}
impl ItemMeshes {
    pub(crate) fn new(assets: &PreparedAssets) -> Self {
        Self {
            table: bta_world::BlockTable::from_registry(&assets.registry),
            geometry: Default::default(),
        }
    }
}
struct ItemDraw {
    id: Option<u16>,
    layer: u16,
    meta: u8,
    base: Mat4,
    light: u8,
    hand: bool,
    tint: [u8; 4],
    normal_xform: Option<Mat4>,
}

fn item(
    cache: &mut ItemMeshes,
    out: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    atlas: &AtlasGpu,
    draw: ItemDraw,
) {
    let assets = ctx.assets;
    let ItemDraw {
        id,
        layer,
        meta,
        base,
        light,
        hand,
        tint,
        normal_xform,
    } = draw;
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
    pub(crate) lines: std::ops::Range<u32>,
    pub(crate) opaque: std::ops::Range<u32>,
    pub(crate) hand: std::ops::Range<u32>,
    pub(crate) blend: std::ops::Range<u32>,
    pub(crate) add: std::ops::Range<u32>,
    pub(crate) mul: std::ops::Range<u32>,
}

pub(crate) fn build(
    cache: &mut ItemMeshes,
    sample_light: &impl Fn(Vec3) -> u8,
    ctx: &FrameCtx<'_>,
    height: &impl Fn(i32, i32) -> Option<i32>,
    atlas: &AtlasGpu,
    out: &mut Vec<OverlayVertex>,
) -> OverlayRanges {
    let camera = &ctx.frame.camera;
    let world = &ctx.frame.world;
    let effects = &ctx.frame.effects;
    let assets = ctx.assets;
    out.clear();
    let show_outlines = world.show_hand && effects.photo_ortho.is_none();
    if show_outlines && let Some(hit) = world.selection {
        let p = hit.pos;
        let origin = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        let bounds = world.selected_bounds.unwrap_or([0., 0., 0., 1., 1., 1.]);
        push_wire_box(out, origin, bounds, [0, 0, 0, 108]);
    }
    if show_outlines && let Some(p) = effects.easy_bridge_outline {
        let origin = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        push_wire_box(out, origin, [0., 0., 0., 1., 1., 1.], [220, 240, 255, 180]);
    }
    // Fishing rod lines from owner's eye/hand to bobber.
    for e in &world.entities {
        if let EntityAppearance::FishingBobber { owner_eye } = e.kind {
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
    for e in &world.entities {
        if let EntityAppearance::Dropped(stack) = e.kind {
            let p = e.position.as_vec3();
            let lit = sample_light(p + Vec3::Y * 0.5);
            let basis = Mat4::from_translation(p + Vec3::Y * 0.15)
                * ry(e.yaw)
                * Mat4::from_scale(Vec3::splat(0.3));
            item(
                cache,
                out,
                ctx,
                atlas,
                ItemDraw {
                    id: Some(stack.id),
                    layer: atlas.item_layers.get(&stack.id).copied().unwrap_or(0),
                    meta: stack.meta as u8,
                    base: basis,
                    light: lit,
                    hand: false,
                    tint: [255; 4],
                    normal_xform: None,
                },
            );
        }
    }
    // EntityRendererSnowball: the projectile's item icon, turned to face the camera.
    let eye = camera.camera_pos.as_vec3();
    for e in &world.entities {
        let EntityAppearance::Projectile { item: id, scale } = e.kind else {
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
            ctx,
            atlas,
            ItemDraw {
                id: Some(id),
                layer: atlas.item_layers.get(&id).copied().unwrap_or(0),
                meta: 0,
                base: basis,
                light: sample_light(p),
                hand: false,
                tint: [255; 4],
                normal_xform: None,
            },
        );
    }
    let mut flashes = Vec::new();
    block_entities(cache, out, &mut flashes, ctx, sample_light);
    bobbers_and_cannonballs(out, ctx, sample_light);
    paintings(out, ctx, atlas, sample_light);
    flags_tile_entities(out, effects, sample_light);
    sign_text(out, effects, assets, sample_light);
    let hand_start = out.len() as u32;
    if effects.photo_ortho.is_none() {
        held_item(cache, sample_light, ctx, atlas, out);
    }
    let hand_end = out.len() as u32;
    if effects.entity_shadows {
        shadows(out, ctx, sample_light);
    }
    crate::weather_gpu::precipitation(out, ctx, height, sample_light);
    crate::particles_gpu::particles(
        out,
        &effects.particles,
        camera.camera_pos.as_vec3(),
        camera.forward.normalize_or_zero(),
        assets,
        sample_light,
    );
    let blend_end = out.len() as u32;
    out.append(&mut flashes);
    for bolt in &effects.lightning {
        crate::weather_gpu::lightning(out, bolt);
    }
    fireflies(out, ctx);
    let add_end = out.len() as u32;
    if let Some((pos, progress)) = effects.breaking.filter(|(_, p)| *p > 0.) {
        let bounds = world
            .selection
            .filter(|hit| hit.pos == pos)
            .and(world.selected_bounds)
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
