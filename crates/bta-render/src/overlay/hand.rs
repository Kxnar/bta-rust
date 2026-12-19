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
    if let Some(map) = &ctx.frame.effects.held_map {
        draw_map(ctx, atlas, out, map, lit);
        return;
    }
    let layer = world
        .held_item_id
        .and_then(|id| {
            if id == bta_world::sim::maps::MAP {
                return atlas.blank_map;
            }
            atlas.stack_layer(id, world.held_item_meta, world.source)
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
        .get(id.unwrap_or(0) as usize, world.held_item_meta as u8);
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
            meta: world.held_item_meta as u8,
            base: hand_pose(world, false, ctx.frame.effects.player_skin.left_handed),
            light: lit,
            hand: true,
            tint,
            normal_xform,
            nocked: world.nocked_arrow,
        },
    );
}

// ItemModelMap.renderFirstPerson uses a common pivot for the page and both arms.
fn map_pivot(ctx: &FrameCtx<'_>) -> Mat4 {
    let w = &ctx.frame.world;
    let pitch = (-ctx.frame.camera.forward.normalize_or_zero().y)
        .asin()
        .to_degrees();
    let f = ((1. - pitch / 45. + 0.1).clamp(0., 1.) * PI).cos() * -0.5 + 0.5;
    let s = w.swing_progress;
    let a = s.sqrt() * PI;
    w.view_bob(true)
        * t(-a.sin() * 0.4, (a * 2.).sin() * 0.2, -(s * PI).sin() * 0.2)
        * t(
            0.,
            -(1. - w.equip_progress) * 1.2 - f * 0.5 + 0.04,
            -0.71999997,
        )
        * ry(90.)
        * rz(-85. * f)
}
pub(crate) fn map_arm(ctx: &FrameCtx<'_>, left: bool) -> Mat4 {
    let sign = if left { 1. } else { -1. };
    map_pivot(ctx)
        * t(0., -0.6, -1.1 * sign)
        * ry(if left { 180. } else { 0. })
        * rx(-45.)
        * rz(31. * sign)
        * ry(65. * sign)
        * Mat4::from_scale(Vec3::new(1., 1., -1.) / 16.)
        * t(0., 16., 0.)
        * rx(180.)
        * t(0., -8., 0.)
}
pub(crate) fn map_pixels(page: &bta_world::sim::maps::HeldMap) -> Vec<u8> {
    use bta_world::sim::maps::PALETTE;
    let mut rgba = Vec::with_capacity(128 * 128 * 4);
    for (i, &v) in page.colors.iter().enumerate() {
        if v >> 2 == 0 {
            rgba.extend([0, 0, 0, 16 + 8 * ((i + i / 128) & 1) as u8]);
        } else {
            let [_, r, g, b] = PALETTE[(v >> 2) as usize].to_be_bytes();
            let shade = match v & 3 {
                0 => 180,
                2 => 255,
                _ => 220,
            };
            rgba.extend([r, g, b].map(|c| (u16::from(c) * shade / 255) as u8));
            rgba.push(255);
        }
    }
    rgba
}
fn draw_map(
    ctx: &FrameCtx<'_>,
    atlas: &AtlasGpu,
    out: &mut Vec<OverlayVertex>,
    map: &bta_world::sim::maps::HeldMap,
    light: u8,
) {
    let s = ctx.frame.world.swing_progress;
    let a = (s.sqrt() * PI).sin();
    let page = map_pivot(ctx)
        * ry(-(s * s * PI).sin() * 20.)
        * rz(-a * 20.)
        * rx(-a * 80.)
        * Mat4::from_scale(Vec3::splat(0.38))
        * ry(90.)
        * rz(180.)
        * t(-1., -1., 0.)
        * Mat4::from_scale(Vec3::splat(1. / 64.));
    // TessellatorShader.enableBufferedConfig supplies (0,-1,0) when
    // addVertexWithUV did not set a normal. The icon transforms matter too.
    let fwd = ctx.frame.camera.forward.normalize_or_zero();
    let pitch = (-fwd.y).clamp(-1., 1.).asin().to_degrees();
    let yaw = ctx.frame.effects.preview_player.as_ref().map_or_else(
        || (-fwd.x).atan2(fwd.z).to_degrees(),
        |player| player.head_yaw,
    );
    let normal_transform = (rx(pitch) * ry(yaw)).inverse();
    let l0 = Vec3::new(0.2, 1., -0.7).normalize();
    let l1 = Vec3::new(-0.2, 1., 0.7).normalize();
    let mut rect =
        |m: Mat4, lo: f32, hi: f32, z: f32, layer: u32, [u, v, du, dv]: [f32; 4], color| {
            let n = (normal_transform * m)
                .transform_vector3(Vec3::NEG_Y)
                .normalize_or_zero();
            let shade = 0.5 + 0.5 * (n.dot(l0).max(0.) + n.dot(l1).max(0.));
            // The JVM's alpha test rejects both unexplored checker values.
            let mat = Material {
                color,
                layer: atlas.map_base + layer,
                flags: 1 | flags::MISC | flags::lit(light),
            }
            .with_shade(shade);
            quad(
                out,
                [[lo, hi, z], [hi, hi, z], [hi, lo, z], [lo, lo, z]]
                    .map(|p| m.transform_point3(Vec3::from_array(p))),
                [[u, v], [u + du, v], [u + du, v + dv], [u, v + dv]],
                mat,
            );
        };
    rect(page, -7., 135., 0., 0, [0., 1., 1., -1.], [255; 4]);
    let span = 128. / misc::SIZE as f32;
    rect(page, 0., 128., -0.01, 3, [0., span, span, -span], [255; 4]);
    let pos = |x: i8| x as f32 / 2. + 64.;
    let icon = |x, z, angle| {
        page * t(pos(x), pos(z), -0.02)
            * rz(angle)
            * Mat4::from_scale(Vec3::new(4., 4., 3.))
            * t(-0.125, 0.125, 0.)
    };
    for &([x, z], _) in &map.flags {
        rect(
            icon(x, z, 180.),
            -1.,
            1.,
            0.,
            1,
            [0.25, 0.25, 0.25, 0.25],
            [255; 4],
        );
    }
    if let Some([x, z, rot]) = map.marker {
        rect(
            icon(x, z, rot as f32 * 22.5),
            -1.,
            1.,
            -1.,
            1,
            [0., 0., 0.25, 0.25],
            [255; 4],
        );
    }
    for &([mx, mz], colors) in &map.flags {
        for y in 0..3 {
            for x in 0..3 {
                let Some(&color) = atlas
                    .map_flag_colors
                    .get(15usize.wrapping_sub(colors[x * 3 + y] as usize))
                else {
                    continue;
                };
                let m = page
                    * t(pos(mx) + x as f32, pos(mz) + y as f32, 0.)
                    * rz(180.)
                    * Mat4::from_scale(Vec3::splat(0.5))
                    * t(0., 4., 0.);
                rect(
                    m,
                    -1.,
                    1.,
                    -0.1,
                    2,
                    [
                        ((x + y) % 4) as f32 / 4.,
                        ((x + y) / 4) as f32 / 4.,
                        0.25,
                        0.25,
                    ],
                    color,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FrameWorld;

    /// Cube corners of `geometry.player.base.steve.arms` in the pinned 8.0.1 geo.
    fn arm_corners(left: bool) -> [Vec3; 8] {
        let origin = if left {
            Vec3::new(4., 12., -2.)
        } else {
            Vec3::new(-8., 12., -2.)
        };
        let size = Vec3::new(4., 12., 4.);
        std::array::from_fn(|i| {
            origin
                + Vec3::new(
                    size.x * (i & 1) as f32,
                    size.y * ((i >> 1) & 1) as f32,
                    size.z * ((i >> 2) & 1) as f32,
                )
        })
    }

    fn screen_bounds(
        pose: Mat4,
        corners: [Vec3; 8],
        width: f32,
        height: f32,
    ) -> (f32, f32, f32, f32) {
        let proj = Mat4::perspective_rh_gl(70_f32.to_radians(), width / height, 0.05, 384.);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for corner in corners {
            let view = pose.transform_point3(corner);
            let clip = proj * view.extend(1.);
            assert!(
                clip.w > 0.,
                "arm corner {corner:?} is behind the camera (clip.w {})",
                clip.w
            );
            let ndc = clip.truncate() / clip.w;
            let pixel = Vec3::new(
                (ndc.x + 1.) * 0.5 * width,
                (1. - ndc.y) * 0.5 * height,
                view.z,
            );
            min = min.min(pixel);
            max = max.max(pixel);
        }
        (min.x, max.x, min.y, max.y)
    }

    fn overlaps_viewport(bounds: (f32, f32, f32, f32), width: f32, height: f32) -> bool {
        let (min_x, max_x, min_y, max_y) = bounds;
        min_x < width && max_x > 0. && min_y < height && max_y > 0.
    }

    #[test]
    fn empty_hand_arms_land_in_java_screen_regions() {
        let world = FrameWorld::default();
        // Equipped idle pose: Java draws the empty hand fully raised, with no swing.
        assert_eq!(world.equip_progress, 1.);
        assert_eq!(world.swing_progress, 0.);
        let (width, height) = (1280., 720.);
        let right = screen_bounds(
            hand_pose(&world, true, false),
            arm_corners(false),
            width,
            height,
        );
        let left = screen_bounds(
            hand_pose(&world, true, true),
            arm_corners(true),
            width,
            height,
        );
        // Right-handed `rightArm` sits in the lower-right; left-handed `leftArm`
        // is the same pose mirrored into the lower-left, as in Java 8.0.1.
        assert!(right.0 > width * 0.5, "right-handed arm min x {}", right.0);
        assert!(right.2 > height * 0.5, "right-handed arm min y {}", right.2);
        assert!(left.1 < width * 0.5, "left-handed arm max x {}", left.1);
        assert!(left.2 > height * 0.5, "left-handed arm min y {}", left.2);
        let right_vis_x = right.1.min(width) - right.0.max(0.);
        let right_vis_y = right.3.min(height) - right.2.max(0.);
        let left_vis_x = left.1.min(width) - left.0.max(0.);
        let left_vis_y = left.3.min(height) - left.2.max(0.);
        assert!(
            overlaps_viewport(right, width, height) && right_vis_x > 0. && right_vis_y > 0.,
            "right-handed arm {right:?} visible overlap ({right_vis_x}, {right_vis_y}) misses the {width}x{height} viewport"
        );
        assert!(
            overlaps_viewport(left, width, height) && left_vis_x > 0. && left_vis_y > 0.,
            "left-handed arm {left:?} visible overlap ({left_vis_x}, {left_vis_y}) misses the {width}x{height} viewport"
        );
        let tol = 1e-3;
        assert!(
            (left.0 - (width - right.1)).abs() < tol,
            "mirrored min x {} vs {}",
            left.0,
            width - right.1
        );
        assert!(
            (left.1 - (width - right.0)).abs() < tol,
            "mirrored max x {} vs {}",
            left.1,
            width - right.0
        );
        assert!(
            (left.2 - right.2).abs() < tol,
            "mirrored min y {} vs {}",
            left.2,
            right.2
        );
        assert!(
            (left.3 - right.3).abs() < tol,
            "mirrored max y {} vs {}",
            left.3,
            right.3
        );

        // Mirroring the right-arm mesh leaves it near the bottom centre, which
        // is the misplaced empty-hand arm from issue 35.
        let misplaced = screen_bounds(
            hand_pose(&world, true, true),
            arm_corners(false),
            width,
            height,
        );
        let misplaced_cx = 0.5 * (misplaced.0 + misplaced.1);
        assert!(
            misplaced_cx > width * 0.3 && misplaced_cx < width * 0.7,
            "mirrored right arm centre x {misplaced_cx}"
        );
        assert!(
            misplaced.2 > height * 0.85,
            "mirrored right arm min y {}",
            misplaced.2
        );
    }
}
