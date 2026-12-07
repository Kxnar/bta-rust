use crate::{
    RenderFrameInput,
    mesh::{AXES, CORNERS, TRI},
};
use bta_assets::PreparedAssets;
use bta_world::entities::{EntityKind, MobKind};
use bytemuck::{Pod, Zeroable};
use glam::{Quat, Vec3};
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct OverlayVertex {
    p: [f32; 3],
    color: [u8; 4],
    uv: [f32; 2],
    layer: u32,
    held: u32,
}
pub(crate) fn build(
    frame: &RenderFrameInput,
    assets: &PreparedAssets,
    icons: &std::collections::BTreeMap<u16, u16>,
    out: &mut Vec<OverlayVertex>,
) -> u32 {
    out.clear();
    if let Some(hit) = frame.selection {
        let p = hit.pos;
        let origin = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        for axis in 0..3 {
            for [a, b] in CORNERS {
                for end in [0, 1] {
                    let mut v = Vec3::ZERO;
                    v[axis] = end as f32;
                    v[(axis + 1) % 3] = a as f32;
                    v[(axis + 2) % 3] = b as f32;
                    out.push(OverlayVertex {
                        p: (origin + v * 1.004 - 0.002).to_array(),
                        color: [25, 25, 25, 255],
                        uv: [0.; 2],
                        layer: u32::MAX,
                        held: 0,
                    });
                }
            }
        }
    }
    let lines = out.len() as u32;
    let mut cube =
        |origin: Vec3, size: Vec3, rot: Quat, color: [u8; 3], layers: [u32; 6], held: bool| {
            for (dir, [axis, u, v]) in AXES.into_iter().enumerate() {
                let shade = [0.5, 1., 0.8, 0.8, 0.65, 0.65][dir];
                for i in TRI {
                    let [a, b] = CORNERS[i];
                    let mut p = Vec3::ZERO;
                    p[axis] = (dir % 2) as f32;
                    p[u] = a as f32;
                    p[v] = b as f32;
                    let [r, g, b] = color.map(|c| (c as f32 * shade) as u8);
                    out.push(OverlayVertex {
                        p: (origin + rot * ((p - 0.5) * size)).to_array(),
                        color: [r, g, b, 255],
                        uv: [a as f32, 1. - CORNERS[i][1] as f32],
                        layer: layers[dir],
                        held: u32::from(held),
                    });
                }
            }
        };
    for e in &frame.entities {
        let (size, color, layers) = match e.kind {
            EntityKind::Dropped(item) => (
                Vec3::splat(0.25),
                [255; 3],
                if (item.id as usize) < assets.visuals.block_capacity() {
                    assets
                        .visuals
                        .get(item.id as usize, item.meta as u8)
                        .side_layers
                        .map(u32::from)
                } else {
                    [u32::from(icons.get(&item.id).copied().unwrap_or(0)); 6]
                },
            ),
            EntityKind::Passive(kind) => {
                let (size, color) = match kind {
                    MobKind::Chicken => (Vec3::new(0.4, 0.7, 0.5), [235, 228, 204]),
                    MobKind::Cow => (Vec3::new(0.9, 1.3, 1.3), [93, 69, 54]),
                    MobKind::Pig => (Vec3::new(0.8, 0.9, 1.1), [233, 157, 152]),
                    MobKind::Sheep => (Vec3::new(0.9, 1.2, 1.2), [232, 229, 213]),
                };
                (size, color, [u32::MAX; 6])
            }
        };
        cube(
            e.position.as_vec3() + Vec3::Y * size.y * 0.5,
            size,
            Quat::from_rotation_y(e.yaw.to_radians()),
            color,
            layers,
            false,
        );
    }
    if let Some(layer) = frame.held_layer {
        cube(
            Vec3::ZERO,
            Vec3::splat(0.48),
            Quat::from_rotation_x(0.35) * Quat::from_rotation_y(-0.5),
            [255; 3],
            [u32::from(layer); 6],
            true,
        );
    }
    lines
}
