//! Entity shadows, signs, flags, spawners, and billboarded world overlays.

use super::*;

/// EntityRenderer.postRender checks fire independently of shadow distance and settings.
pub(super) fn mob_fire(out: &mut Vec<OverlayVertex>, ctx: &FrameCtx<'_>) {
    for e in &ctx.frame.world.entities {
        let Some([width, height]) = e.fire_size else {
            continue;
        };
        let layer = ctx.assets.atlas.layer("minecraft:block/fire");
        let forward = ctx.frame.camera.forward;
        let z = Vec3::new(forward.x, 0., forward.z).normalize_or_zero();
        let x = Vec3::Y.cross(z);
        // EntityRenderer.renderFire rotates by -viewLerpYaw and scales the whole
        // stack by width * 1.4. The loop still counts down the unscaled height.
        let scale = width * 1.4;
        let base = e.position.as_vec3() + z * (scale * (-0.3 + height.trunc() * 0.02));
        let mut remaining = height;
        let mut half = 0.5;
        let mut rise = 0.;
        let mut depth = 0.;
        let mut sheet = 0;
        while remaining > 0. {
            let point = |u, v| base + (x * u + Vec3::Y * v + z * depth) * scale;
            let (u, v) = if sheet / 2 % 2 == 0 {
                (0., 1.)
            } else {
                (1., 0.)
            };
            push_quad(
                out,
                [
                    point(half, rise),
                    point(-half, rise),
                    point(-half, rise + 1.4),
                    point(half, rise + 1.4),
                ],
                [[u, 1.], [v, 1.], [v, 0.], [u, 0.]],
                [255; 4],
                layer.into(),
                flags::lit(0xff),
            );
            remaining -= 0.45;
            rise += 0.45;
            half *= 0.9;
            depth += 0.03;
            sheet += 1;
        }
    }
}

/// Statue shadows cover only the cube directly below the statue.
pub(super) fn statue_shadows(
    out: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    let Some(world) = ctx.frame.world.source else {
        return;
    };
    let frame = ctx.frame;
    let sky_dark = frame
        .effects
        .sky_darkness
        .unwrap_or_else(|| frame.world.season.sky_darkness(frame.world.partial_tick));
    for te in &frame.effects.tile_entities {
        if !matches!(te.kind, crate::TileEntityKind::Statue { .. }) {
            continue;
        }
        let below = BlockPos {
            y: te.pos.y - 1,
            ..te.pos
        };
        let id = world.block(below);
        if !world.blocks.is_collidable(id)
            || !ctx
                .assets
                .registry
                .blocks
                .binary_search_by_key(&id, |b| b.id)
                .ok()
                .map_or_else(
                    || world.blocks.is_opaque(id),
                    |i| ctx.assets.registry.blocks[i].is_cube_shaped,
                )
        {
            continue;
        }
        let base = Vec3::new(te.pos.x as f32, te.pos.y as f32, te.pos.z as f32);
        let light = sample_light(base + 0.5);
        let level = (light & 15).max((light >> 4).saturating_sub(sky_dark));
        if level <= 3 {
            continue;
        }
        let bounds = bta_world::physics::bounds_at(world, below, id, world.meta(below));
        let w = (bounds.max_x - bounds.min_x) as f32;
        let h = (bounds.max_y - bounds.min_y) as f32;
        let d = (bounds.max_z - bounds.min_z) as f32;
        // TileEntityRendererStatue uses size 0.5, opacity 2, and adds 0.4 - 1.39 to Y.
        let origin = base + Vec3::Y * (h - 0.99);
        push_quad(
            out,
            [
                origin,
                origin + Vec3::X * w,
                origin + Vec3::new(w, 0., d),
                origin + Vec3::Z * d,
            ],
            [[1., 1.], [1. - w, 1.], [1. - w, 1. - d], [1., 1. - d]],
            [
                255,
                255,
                255,
                (127.5 * crate::sky::brightness_ramp(level)) as u8,
            ],
            misc::SHADOW,
            flags::MISC | flags::FULLBRIGHT | flags::lit(255),
        );
    }
}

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
    use bta_world::entities::MobKind;
    let mut casters: Vec<(Vec3, f32, f32)> = Vec::new();
    for e in &frame.world.entities {
        let r = match &e.kind {
            EntityAppearance::Dropped(_) => 0.15,
            EntityAppearance::Slime { size, .. } => 0.25 * f32::from(*size),
            EntityAppearance::Passive(MobKind::Chicken) => 0.3,
            EntityAppearance::Passive(MobKind::Pig | MobKind::Cow | MobKind::Sheep)
            | EntityAppearance::Sheep { .. }
            | EntityAppearance::Squid { .. } => 0.7,
            EntityAppearance::Spider => 1.,
            EntityAppearance::Butterfly { .. } => 0.,
            // MobRendererGiant(0.5, 6): shadow size scales with the model.
            EntityAppearance::Giant => 0.5 * crate::entities_gpu::GIANT_SCALE,
            EntityAppearance::Boat { .. } | EntityAppearance::Minecart { .. } => 0.5,
            EntityAppearance::Arrow { .. }
            | EntityAppearance::Painting { .. }
            | EntityAppearance::Projectile { .. } => 0.,
            EntityAppearance::FireflyCluster { .. } => 0.,
            _ => 0.5,
        };
        if r > 0. {
            casters.push((e.position.as_vec3(), r, e.fade_alpha));
        }
    }
    if let Some(p) = &frame.effects.third_person_player {
        casters.push((p.position.as_vec3(), 0.5, 1.));
    }
    let eye = frame.camera.camera_pos.as_vec3();
    for (pos, radius, fade) in casters {
        // EntityRendererItem.postRender scales the shadow by the despawn fade (MODEL-06).
        let opacity = (1. - pos.distance_squared(eye) / 256.) * fade;
        if opacity <= 0. {
            continue;
        }
        let sky_dark = frame
            .effects
            .sky_darkness
            .unwrap_or_else(|| frame.world.season.sky_darkness(frame.world.partial_tick));
        for x in (pos.x - radius).floor() as i32..=(pos.x + radius).floor() as i32 {
            for z in (pos.z - radius).floor() as i32..=(pos.z + radius).floor() as i32 {
                for y in (pos.y - radius).floor() as i32..=pos.y.floor() as i32 {
                    let block = BlockPos { x, y: y - 1, z };
                    let id = world.block(block);
                    if !world.blocks.is_collidable(id)
                        || !ctx
                            .assets
                            .registry
                            .blocks
                            .binary_search_by_key(&id, |b| b.id)
                            .ok()
                            .map(|i| &ctx.assets.registry.blocks[i])
                            .map_or_else(
                                || world.blocks.is_opaque(id),
                                |props| props.is_cube_shaped,
                            )
                    {
                        continue;
                    }
                    let light =
                        sample_light(Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5));
                    let level = (light & 15).max((light >> 4).saturating_sub(sky_dark));
                    if level <= 3 {
                        continue;
                    }
                    let alpha = ((opacity - (pos.y - y as f32 - 1.) / 2.)
                        * 0.5
                        * crate::sky::brightness_ramp(level))
                    .clamp(0., 1.);
                    let bounds = bta_world::physics::bounds_at(world, block, id, world.meta(block));
                    let y = bounds.max_y as f32 + 1. / 64.;
                    let x0 = (bounds.min_x as f32).max(pos.x - radius);
                    let x1 = (bounds.max_x as f32).min(pos.x + radius);
                    let z0 = (bounds.min_z as f32).max(pos.z - radius);
                    let z1 = (bounds.max_z as f32).min(pos.z + radius);
                    if x0 >= x1 || z0 >= z1 {
                        continue;
                    }
                    let points = [
                        Vec3::new(x0, y, z0),
                        Vec3::new(x1, y, z0),
                        Vec3::new(x1, y, z1),
                        Vec3::new(x0, y, z1),
                    ];
                    let uv = points.map(|v| {
                        [
                            0.5 + (pos.x - v.x) / (2. * radius),
                            0.5 + (pos.z - v.z) / (2. * radius),
                        ]
                    });
                    push_quad(
                        out,
                        points,
                        uv,
                        [255, 255, 255, (255. * alpha) as u8],
                        misc::SHADOW,
                        flags::MISC | flags::FULLBRIGHT | flags::lit(255),
                    );
                }
            }
        }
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

/// Camera-facing, depth-tested nicknames (EntityRenderer.renderLivingLabel).
pub(super) fn mob_labels(out: &mut Vec<OverlayVertex>, ctx: &FrameCtx<'_>) {
    let camera = &ctx.frame.camera;
    let forward = camera.forward.normalize_or_zero();
    let up_axis = if forward.y.abs() > 0.999 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(up_axis).normalize_or_zero();
    let up = right.cross(forward);
    let mut glyphs = Vec::new();
    for &(name, color, feet, height) in &ctx.frame.world.mob_labels {
        if camera.camera_pos.distance_squared(feet) > 64. * 64. {
            continue;
        }
        let origin = feet.as_vec3() + Vec3::Y * height;
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            let pt = |x: f32, y: f32| origin + (right * x - up * y) * (1.6 / 60.);
            [pt(x, y + h), pt(x + w, y + h), pt(x + w, y), pt(x, y)]
        };
        let half = (crate::ui::measure_text(ctx.assets, ctx.font, name, 1.) / 2.).floor();
        push_quad(
            out,
            rect(-half - 1., -1., 2. * half + 1., 9.),
            [[0.; 2]; 4],
            [0, 0, 0, 64],
            u32::MAX,
            0,
        );
        glyphs.clear();
        crate::ui::text_run(
            &mut glyphs,
            (ctx.assets, ctx.font),
            name,
            [-half, 0.],
            1.,
            ctx.assets.chat_colors[usize::from(color)],
            false,
        );
        for g in &glyphs {
            let [x, y, w, h] = g.rect;
            let [u, v, r, b] = g.uv;
            push_quad(
                out,
                rect(x, y, w, h),
                [[u, b], [r, b], [r, v], [u, v]],
                g.color.to_le_bytes(),
                g.layer,
                flags::FONT | flags::FULLBRIGHT | flags::NO_FOG | flags::lit(255),
            );
        }
    }
}
