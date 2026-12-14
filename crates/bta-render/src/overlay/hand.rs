//! First-person hand, held item geometry, and directional item lighting.

use super::*;

/// First-person arm (`arm`) or held-item transform. `left_handed` is
/// `PlayerConfig.isLeftHand()`: `ItemRenderer` / `ItemModel.renderFirstPerson`
/// wrap the right-hand transforms in `scale(-1, 1, 1)` on both sides, which
/// mirrors the placement and rotations without mirroring the geometry.
pub(crate) fn hand_pose(world: &FrameWorld<'_>, arm: bool, left_handed: bool) -> Mat4 {
    let m = right_hand_pose(world, arm);
    if left_handed {
        let s = Mat4::from_scale(Vec3::new(-1., 1., 1.));
        s * m * s
    } else {
        m
    }
}

fn right_hand_pose(world: &FrameWorld<'_>, arm: bool) -> Mat4 {
    let s = world.swing_progress.clamp(0., 1.);
    let a = (s.sqrt() * PI).sin();
    let b = (s * PI).sin();
    let c = (s * s * PI).sin();
    let wave = (s.sqrt() * PI * 2.).sin();
    let bob = world.view_bob(true);
    let lower = (1. - world.equip_progress.clamp(0., 1.)) * 0.6;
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
pub(super) fn held_item(
    cache: &mut ItemMeshes,
    sample_light: &impl Fn(Vec3) -> u8,
    ctx: &FrameCtx<'_>,
    atlas: &AtlasGpu,
    out: &mut Vec<OverlayVertex>,
) {
    let world = &ctx.frame.world;
    let camera = &ctx.frame.camera;
    let assets = ctx.assets;
    if !world.show_hand {
        return;
    }
    let eye = camera.camera_pos.as_vec3();
    let lit = sample_light(eye);
    // Java only looks at the carried block when the selected slot is empty.
    if let Some(block) = world.carried.filter(|_| world.held_item_id.is_none()) {
        // MODEL-04: `ItemRenderer.renderItemInFirstPerson` with both arms full.
        let turn = world.swing_progress.clamp(0., 1.) * PI * 2.;
        let basis = world.view_bob(true)
            * t(0., (turn - PI / 2.).sin() / 33., 0.)
            * Mat4::from_scale(Vec3::new(1., -1., 1.))
            * rx(-turn.sin() * 5.)
            * carried_block();
        let flags = 1 | (u32::from(lit) << 8);
        push_block(cache, out, assets, block, basis, flags, [255; 4]);
        return;
    }
    let layer = world
        .held_item_id
        .and_then(|id| {
            atlas
                .stack_layers
                .get(&(id, i16::from(world.held_item_meta)))
                .or_else(|| atlas.item_layers.get(&id))
                .copied()
        })
        .or(world.held_layer);
    let Some(layer) = layer else {
        return;
    };
    let id = world.held_item_id.or_else(|| {
        atlas
            .item_layers
            .iter()
            .find(|(_, l)| **l == layer)
            .map(|(&id, _)| id)
    });
    let visual = assets
        .visuals
        .get(id.unwrap_or(0) as usize, world.held_item_meta);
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
                ][world.season.season() as usize],
            )
        })
        .map_or([255; 4], |map| {
            let temp = world
                .source
                .and_then(|w| w.temperature_at(eye.x.floor() as i32, eye.z.floor() as i32))
                .unwrap_or(0.65);
            let color = map.sample(temp, 0.8);
            [(color >> 16) as u8, (color >> 8) as u8, color as u8, 255]
        });
    // ItemRenderer.renderItemInFirstPerson: normalTransform = inverse(Rx(pitch) * Ry(yaw)).
    let fwd = camera.forward.normalize_or_zero();
    let yaw_deg = (-fwd.x).atan2(fwd.z).to_degrees();
    let pitch_deg = (-fwd.y).clamp(-1.0, 1.0).asin().to_degrees();
    let normal_xform = Some((rx(pitch_deg) * ry(yaw_deg)).inverse());
    item(
        cache,
        out,
        ctx,
        atlas,
        ItemDraw {
            id,
            layer,
            meta: world.held_item_meta,
            base: hand_pose(world, false, ctx.frame.effects.player_skin.left_handed),
            light: lit,
            hand: true,
            tint,
            normal_xform,
            nocked: world.nocked_arrow,
        },
    );
}
