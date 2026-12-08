//! Entity shadows, signs, flags, spawners, and billboarded world overlays.

use super::*;

/// `EntityRenderer.renderShadow`: a `misc/shadow.png` blob on the ground below.
pub(super) fn shadows(
    out: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    let frame = ctx.frame;
    let Some(world) = frame.world.source else {
        return;
    };
    let mut casters: Vec<(Vec3, f32)> = Vec::new();
    for e in &frame.world.entities {
        let r = match &e.kind {
            EntityAppearance::Dropped(_) => 0.15,
            EntityAppearance::Slime { size, .. } => 0.25 * f32::from(*size),
            EntityAppearance::Spider => 1.,
            EntityAppearance::Squid { .. } | EntityAppearance::Ghast { .. } => 0.,
            EntityAppearance::Boat | EntityAppearance::Minecart => 0.5,
            EntityAppearance::Arrow { .. }
            | EntityAppearance::Painting { .. }
            | EntityAppearance::Projectile { .. } => 0.,
            EntityAppearance::FireflyCluster { .. } => 0.,
            _ => 0.5,
        };
        if r > 0. {
            casters.push((e.position.as_vec3(), r));
        }
    }
    if let Some(p) = &frame.effects.third_person_player {
        casters.push((p.position.as_vec3(), 0.5));
    }
    let eye = frame.camera.camera_pos.as_vec3();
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

/// `MobRendererFireflyCluster`: additive glowing points around the cluster.
pub(super) fn fireflies(out: &mut Vec<OverlayVertex>, ctx: &FrameCtx) {
    let camera = &ctx.frame.camera;
    let forward = camera.forward.normalize_or_zero();
    let up_world = if forward.y.abs() > 0.999 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(up_world).normalize_or_zero() * 0.06;
    let up = right.cross(forward).normalize_or_zero() * 0.06;
    let t = ctx.frame.world.season.time as f32 + ctx.frame.world.partial_tick;
    for e in &ctx.frame.world.entities {
        let EntityAppearance::FireflyCluster { count, color } = &e.kind else {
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

pub(super) fn push_solid_box(
    out: &mut Vec<OverlayVertex>,
    center: Vec3,
    half: Vec3,
    color: [u8; 4],
    lit: u8,
) {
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

pub(super) fn bobbers_and_cannonballs(
    out: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for e in &ctx.frame.world.entities {
        let p = e.position.as_vec3();
        match e.kind {
            EntityAppearance::FishingBobber { .. } => {
                let lit = sample_light(p);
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
            EntityAppearance::Cannonball { bouncy } => {
                let col = if bouncy {
                    [130, 55, 165, 255]
                } else {
                    [48, 48, 52, 255]
                };
                push_solid_box(out, p, Vec3::splat(0.18), col, sample_light(p));
            }
            _ => {}
        }
    }
}
