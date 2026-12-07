use crate::{
    FrameDetails, RenderFrameInput,
    atlas_gpu::AtlasGpu,
    mesh::{CORNERS, TRI},
};
use bta_assets::PreparedAssets;
use bta_world::entities::EntityKind;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::f32::consts::PI;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct OverlayVertex {
    p: [f32; 3],
    color: [u8; 4],
    uv: [f32; 2],
    layer: u32,
    flags: u32,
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
fn extrude(out: &mut Vec<OverlayVertex>, basis: Mat4, bits: &[u16; 16], m: Material) {
    const HALF: f32 = 1. / 32.;
    let point = |u: f32, v: f32, z| basis.transform_point3(Vec3::new(u - 0.5, 0.5 - v, z));
    let uv = CORNERS.map(|[x, y]| [x as f32, y as f32]);
    for z in [-HALF, HALF] {
        quad(out, uv.map(|[u, v]| point(u, v, z)), uv, m);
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
            for (dx, dy, start, end, shade) in [
                (-1, 0, [u, v], [u, b], 0.8),
                (1, 0, [r, v], [r, b], 0.8),
                (0, -1, [u, v], [r, v], 1.),
                (0, 1, [u, b], [r, b], 0.6),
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
                    m.with_shade(shade),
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
            base * ry(135.) * Mat4::from_scale(Vec3::splat(0.4))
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
            base * t(0.070625, 0.2, 0.070625)
                * ry(-90.)
                * rz(25.)
                * Mat4::from_scale(Vec3::splat(0.68))
        } else {
            base
        };
        let mut m = Material::block(layer, light, hand);
        if id.is_some_and(|id| assets.item_is_fullbright(id)) {
            m.flags |= 4;
        }
        extrude(out, basis, bits, m);
    }
}
pub(crate) fn build(
    cache: &mut ItemMeshes,
    sample_light: &impl Fn(Vec3) -> u8,
    frame: &RenderFrameInput,
    d: &FrameDetails<'_>,
    assets: &PreparedAssets,
    atlas: &AtlasGpu,
    out: &mut Vec<OverlayVertex>,
) -> (u32, u32) {
    out.clear();
    if let Some(hit) = frame.selection {
        let p = hit.pos;
        let origin = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        let bounds = d.selected_bounds.unwrap_or([0., 0., 0., 1., 1., 1.]);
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
                        color: [0, 0, 0, 108],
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
            );
        }
    }
    let hand_start = out.len() as u32;
    if d.show_hand {
        let eye = frame.camera_pos.as_vec3();
        let lit = sample_light(eye);
        let layer = d
            .held_item_id
            .and_then(|id| atlas.item_layers.get(&id).copied())
            .or(frame.held_layer);
        if let Some(layer) = layer {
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
            );
        }
    }
    (lines, hand_start)
}
