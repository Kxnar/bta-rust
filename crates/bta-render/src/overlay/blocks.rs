//! Block selection outlines, breaking cracks, falling blocks, and primed TNT overlays.

use super::*;

/// `RenderGlobal.drawBlockBreaking`: the damage-stage crack box, 0.002 proud.
pub(super) fn cracks(out: &mut Vec<OverlayVertex>, pos: BlockPos, progress: f32, b: [f32; 6]) {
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

/// Falling sand, primed TNT and minecart cargo reuse the block item geometry.
pub(super) fn block_entities(
    cache: &mut ItemMeshes,
    out: &mut Vec<OverlayVertex>,
    flashes: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    let assets = ctx.assets;
    let center = |p: BlockPos| Vec3::new(p.x as f32, p.y as f32, p.z as f32) + 0.5;
    let mut draw = |id, data, half, pos, light| {
        use crate::mesher::MovingModel;
        let half = if half {
            MovingModel::HalfHead
        } else {
            MovingModel::Block
        };
        let geometry = cache.moving.entry((id, data, half)).or_insert_with(|| {
            crate::mesher::standalone_vertices(
                assets,
                &cache.table,
                id,
                data,
                cache.leaves_quality,
                Some(half),
            )
        });
        push_geometry(out, geometry, Mat4::from_translation(pos), light, [255; 4]);
    };
    for (&p, &(id, meta)) in &cache.landing {
        if ctx.frame.world.source.is_some_and(|w| w.block(p) == 523) {
            continue;
        }
        let pos = center(p);
        draw(id, meta, false, pos, u32::from(sample_light(pos)) << 8);
    }
    for te in &ctx.frame.effects.tile_entities {
        let TileEntityKind::MovingBlock {
            block,
            meta,
            offset,
            half_head,
            retracting_base,
        } = te.kind
        else {
            continue;
        };
        if !cache.landing.contains_key(&te.pos) {
            continue;
        }
        let center = center(te.pos);
        let light = u32::from(sample_light(center)) << 8;
        if let Some(base) = retracting_base {
            draw(base, meta | 64, false, center, light);
        }
        draw(block, meta, half_head, center + Vec3::from(offset), light);
    }
    for e in &ctx.frame.world.entities {
        let p = e.position.as_vec3();
        let centred = |scale| {
            Mat4::from_translation(p + Vec3::Y * 0.5) * Mat4::from_scale(Vec3::splat(scale))
        };
        let (block, meta, basis, flash) = match &e.kind {
            EntityAppearance::FallingBlock { block, meta } => (*block, *meta, centred(1.), None),
            EntityAppearance::Minecart {
                pose,
                cargo: Some((block, meta)),
            } => (
                *block,
                *meta,
                crate::entities_gpu::cart_cargo_root(pose),
                None,
            ),
            EntityAppearance::PrimedTnt { fuse } => {
                // EntityRendererTNT: swell during the last 10 ticks, flash every 5.
                let t = fuse - ctx.frame.world.partial_tick + 1.;
                let mut s = 1.;
                if t < 10. {
                    let f = (1. - t / 10.).clamp(0., 1.).powi(4);
                    s += f * 0.3;
                }
                let flash =
                    ((*fuse as i32) / 5 % 2 == 0).then(|| (1. - t / 100.).clamp(0., 1.) * 0.8);
                (TNT_BLOCK, 0, centred(s), flash)
            }
            _ => continue,
        };
        let lit = if matches!(e.kind, EntityAppearance::Minecart { .. }) {
            crate::entities_gpu::entity_light(ctx, e, sample_light)
        } else {
            sample_light(p + Vec3::Y * 0.5)
        };
        let start = out.len();
        // EntityRendererFallingSand / TNT draw the block model, centred on the entity.
        push_block(
            cache,
            out,
            assets,
            (block, meta),
            basis,
            u32::from(lit) << 8,
            [255; 4],
        );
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

/// EntityRendererPainting.getIndex uses texture coordinates from the top left.
fn painting_border_index(x: u8, y: u8, width: u8, height: u8) -> u8 {
    let band = |i, size| match (i == 0, i + 1 == size) {
        (true, true) => 3,
        (true, false) => 0,
        (false, true) => 2,
        _ => 1,
    };
    band(x, width) + 4 * band(y, height)
}

pub(super) fn paintings(
    out: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    atlas: &AtlasGpu,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for e in &ctx.frame.world.entities {
        let EntityAppearance::Painting {
            motive,
            border,
            width,
            height,
        } = &e.kind
        else {
            continue;
        };
        let Some(&art) = atlas.painting_layers.get(motive) else {
            continue;
        };
        let frame = border.and_then(|key| atlas.painting_layers.get(key).copied());
        let (w, h) = (f32::from(*width), f32::from(*height));
        // Exact cardinal axes keep floor() at the same block as getPaintingLightIndex.
        let right = match (e.yaw / 90.).round() as i32 & 3 {
            0 => Vec3::X,
            1 => Vec3::NEG_Z,
            2 => Vec3::NEG_X,
            _ => Vec3::Z,
        };
        let back = right.cross(Vec3::Y);
        let point =
            |x: f32, y: f32, z: f32| e.position.as_vec3() + right * x + Vec3::Y * y + back * z;
        let key = Vec3::new(0.2, 1., -0.7).normalize();
        let fill = Vec3::new(-0.2, 1., 0.7).normalize();
        // Java draws the whole canvas before the slightly larger frame.
        for border_layer in std::iter::once(None).chain(frame.map(Some)) {
            let framed = border_layer.is_some();
            let pad = if framed { 0.1 / 16. } else { 0. };
            let z = -0.5 / 16. - pad;
            let depth = 0.5 / 16.;
            for x in 0..*width {
                for y in 0..*height {
                    let left = x == 0;
                    let right_edge = x + 1 == *width;
                    let bottom = y == 0;
                    let top = y + 1 == *height;
                    let x0 = f32::from(x) - w / 2. - if left { pad } else { 0. };
                    let x1 = f32::from(x + 1) - w / 2. + if right_edge { pad } else { 0. };
                    let y0 = f32::from(y) - h / 2. - if bottom { pad } else { 0. };
                    let y1 = f32::from(y + 1) - h / 2. + if top { pad } else { 0. };
                    let light = sample_light(point((x0 + x1) / 2., (y0 + y1) / 2., 0.));
                    let mut face = |layer, normal: Vec3, points, [u0, v0, u1, v1]: [f32; 4]| {
                        let shade =
                            0.5 + 0.5 * (normal.dot(key).max(0.) + normal.dot(fill).max(0.));
                        let mat = Material {
                            layer,
                            flags: flags::MISC | flags::lit(light),
                            color: [255; 4],
                        };
                        quad(
                            out,
                            points,
                            [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
                            mat.with_shade(shade),
                        );
                    };
                    // Corners run bottom-left to top-left as seen from the front.
                    let corners = |d| {
                        [
                            point(x1, y0, d),
                            point(x0, y0, d),
                            point(x0, y1, d),
                            point(x1, y1, d),
                        ]
                    };
                    let front = corners(z);
                    let rear = corners(depth);
                    let tx = *width - x - 1;
                    let ty = *height - y - 1;
                    let (layer, u, v, span) = if let Some(layer) = border_layer {
                        let index = painting_border_index(tx, ty, *width, *height);
                        (
                            layer,
                            f32::from(index % 4) / 4.,
                            f32::from(index / 4) / 4.,
                            0.25,
                        )
                    } else {
                        face(
                            art,
                            -back,
                            front,
                            [
                                f32::from(tx) / w,
                                f32::from(ty) / h,
                                f32::from(tx + 1) / w,
                                f32::from(ty + 1) / h,
                            ],
                        );
                        face(misc::ART_BACKING, back, rear, [0., 0., 1., 1.]);
                        (misc::ART_BACKING, 0., 0., 1.)
                    };
                    let (u1, v1, strip) = (u + span, v + span, span / 16.);
                    if framed {
                        face(layer, back, front, [u, v, u1, v1]);
                    }
                    let [a, b, c, d] = front;
                    let [aa, bb, cc, dd] = rear;
                    if bottom {
                        let (near, far) = if framed {
                            (v1, v1 - strip)
                        } else {
                            (v1 - strip, v1)
                        };
                        face(layer, Vec3::NEG_Y, [a, b, bb, aa], [u, far, u1, near]);
                    }
                    if top {
                        let (near, far) = if framed {
                            (v + strip, v)
                        } else {
                            (v, v + strip)
                        };
                        face(layer, Vec3::Y, [d, c, cc, dd], [u, far, u1, near]);
                    }
                    // The pinned renderer uses the opposite X normal on each side.
                    if left {
                        face(layer, right, [bb, b, c, cc], [u1 - strip, v, u1, v1]);
                    }
                    if right_edge {
                        face(layer, -right, [aa, a, d, dd], [u, v, u + strip, v1]);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn painting_border_tiles() {
    for (w, h, expected) in [
        (1, 1, &[15][..]),
        (1, 3, &[3, 7, 11]),
        (3, 1, &[12, 13, 14]),
        (3, 3, &[0, 1, 2, 4, 5, 6, 8, 9, 10]),
    ] {
        let actual: Vec<_> = (0..h)
            .flat_map(|y| (0..w).map(move |x| painting_border_index(x, y, w, h)))
            .collect();
        assert_eq!(actual, expected);
    }
}

/// `TileEntityRendererSign`: board picture and centred text.
pub(super) fn sign_text(
    out: &mut Vec<OverlayVertex>,
    effects: &FrameEffects,
    assets: &PreparedAssets,
    font: bta_assets::FontChoice,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for te in &effects.tile_entities {
        let TileEntityKind::Sign {
            ink,
            picture,
            glowing,
            lines,
            wall,
            rotation,
            ..
        } = &te.kind
        else {
            continue;
        };
        let base = Vec3::new(te.pos.x as f32, te.pos.y as f32, te.pos.z as f32);
        let lit = sample_light(base + 0.5);
        let root = crate::entities_gpu::sign_root(base, *wall, *rotation);
        // Board centre in model pixels; one font pixel is 0.016666668 / (1/16) model px.
        let center_y = if *wall { 13. } else { 20. };
        if (1..bta_assets::SIGN_PICTURES.len() as u8).contains(picture) {
            let pt = |x, y| root.transform_point3(Vec3::new(x, center_y + y, 1.05));
            push_quad(
                out,
                [pt(-12., -6.), pt(12., -6.), pt(12., 6.), pt(-12., 6.)],
                [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                [255; 4],
                misc::SIGN_PICTURES + u32::from(*picture),
                flags::MISC | flags::lit(lit),
            );
        }
        let px = 16. / 60.;
        let z = 1.1;
        let f = flags::FONT | flags::lit(if *glowing { 0xff } else { lit });
        let [r, g, b, _] = assets.sign_colors[usize::from(*ink).min(15)];
        let boost = if *glowing { 96 } else { 0 };
        let color = [
            r.saturating_add(boost),
            g.saturating_add(boost),
            b.saturating_add(boost),
            255,
        ];
        let mut glyphs = Vec::new();
        for (row, line) in lines.iter().enumerate() {
            let width = crate::ui::measure_text(assets, font, line, 1.);
            let top = row as f32 * 10. - lines.len() as f32 * 5.;
            glyphs.clear();
            crate::ui::text_run(
                &mut glyphs,
                (assets, font),
                line,
                [-width / 2., top],
                1.,
                color,
                false,
            );
            for glyph in &glyphs {
                let [x, y, w, h] = glyph.rect;
                let [u0, v0, u1, v1] = glyph.uv;
                let tint = glyph.color.to_le_bytes();
                let mut draw = |dx, dy, tint| {
                    let pt = |x: f32, y: f32| {
                        root.transform_point3(Vec3::new((x + dx) * px, center_y - (y + dy) * px, z))
                    };
                    push_quad(
                        out,
                        [pt(x, y + h), pt(x + w, y + h), pt(x + w, y), pt(x, y)],
                        [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
                        tint,
                        glyph.layer,
                        f,
                    );
                };
                if *glowing && effects.fancy_sign_outlines {
                    let border = [tint[0] / 4, tint[1] / 4, tint[2] / 4, 255];
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            if dx != 0 || dy != 0 {
                                draw(dx as f32, dy as f32, border);
                            }
                        }
                    }
                }
                draw(0., 0., tint);
            }
        }
    }
}

/// `Blocks.TNT` numeric id in BTA 8.0.1.
const TNT_BLOCK: u16 = 580;

pub(super) fn push_wire_box(
    out: &mut Vec<OverlayVertex>,
    origin: Vec3,
    bounds: [f32; 6],
    color: [u8; 4],
) {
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

pub(super) fn basket_fills(
    out: &mut Vec<OverlayVertex>,
    effects: &FrameEffects,
    assets: &PreparedAssets,
    lighting: impl Fn(BlockPos) -> [(u8, u8); 4],
) {
    for te in &effects.tile_entities {
        let TileEntityKind::Basket { level: level @ 1.. } = te.kind else {
            continue;
        };
        let origin = Vec3::new(te.pos.x as f32, te.pos.y as f32, te.pos.z as f32);
        let y = f32::from(level + 1) / 16.;
        let layer = assets.atlas.layer("minecraft:block/basket/fill").into();
        let corners = lighting(te.pos);
        out.extend(TRI.map(|i| {
            let [x, z] = CORNERS[i].map(|v| v as f32);
            let (light, shade) = corners[i];
            // Unorm8x4 carries both lightmap axes and AO through interpolation.
            OverlayVertex {
                p: (origin + Vec3::new(x, y, z)).to_array(),
                uv: [x, z],
                color: [(light & 15) * 17, (light >> 4) * 17, shade, 255],
                layer,
                flags: flags::BASKET_FILL,
            }
        }));
    }
}

pub(super) fn flags_tile_entities(
    out: &mut Vec<OverlayVertex>,
    effects: &FrameEffects,
    eye: Vec3,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for te in &effects.tile_entities {
        let origin = Vec3::new(te.pos.x as f32, te.pos.y as f32, te.pos.z as f32);
        let base = origin + Vec3::new(0.5, 0., 0.5);
        let TileEntityKind::Flag {
            yaw,
            flipped,
            short,
            pixels,
            palette,
        } = &te.kind
        else {
            continue;
        };
        let lit = sample_light(base + Vec3::Y * 0.5);
        // entity.vsh transforms normals through the same reflected model as positions.
        let key = Vec3::new(0.2, 1., -0.7).normalize();
        let fill = Vec3::new(-0.2, 1., 0.7).normalize();
        let shaded = |n: Vec3| {
            let light = (0.5 + 0.5 * (n.dot(key).max(0.) + n.dot(fill).max(0.))).min(1.);
            flags::MISC | (u32::from(lit) << 8) | (((light * 255.).round() as u32) << 16)
        };
        // The model's short pole is translated up by 18 model pixels.
        let mut pole = |lo: Vec3, size: Vec3, uv_y: f32| {
            let [w, h, d] = size.to_array();
            let rects = [
                [d + w, d, w, -d],
                [d, 0., w, d],
                [d, d, w, h],
                [2. * d + w, d, w, h],
                [0., d, d, h],
                [d + w, d, d, h],
            ];
            for (dir, [axis, u, v]) in AXES.into_iter().enumerate() {
                let points = CORNERS.map(|[a, b]| {
                    let mut p = lo;
                    p[axis] += size[axis] * (dir % 2) as f32;
                    p[u] += size[u] * a as f32;
                    p[v] += size[v] * b as f32;
                    base + Vec3::new(p.x, p.y, -p.z) / 16.
                });
                let [x, y, du, dv] = rects[dir];
                let uv = CORNERS.map(|[a, b]| {
                    [
                        (x + du * (if matches!(dir, 3 | 4) { 1 - a } else { a }) as f32) / 64.,
                        (uv_y + y + dv * (if dir == 0 { b } else { 1 - b }) as f32) / 64.,
                    ]
                });
                let mut normal = Vec3::ZERO;
                normal[axis] = if dir % 2 == 0 { -1. } else { 1. };
                normal.z = -normal.z;
                push_quad(out, points, uv, [255; 4], misc::FLAG_POLE, shaded(normal));
            }
        };
        if *short {
            pole(Vec3::new(-1., 18., -1.), Vec3::new(2., 16., 2.), 0.);
        } else {
            pole(Vec3::new(-2., 0., -2.), Vec3::new(4., 1., 4.), 40.);
            pole(Vec3::new(-1., 1., -1.), Vec3::new(2., 33., 2.), 0.);
        }
        // Java reflects the model's Z axis after the bone rotation.
        let axis = ry(-*yaw).transform_vector3(Vec3::X);
        let normal = axis.cross(Vec3::Y).normalize();
        let back = (eye - base).dot(normal) < 0.;
        let reverse = back && !flipped;
        let cloth = flags::FLAG_CLOTH | shaded(if back { -normal } else { normal });
        let pt = |x: u32, y: usize| {
            let x = if reverse { 24 - x } else { x };
            base + (axis * (1 + x) as f32 + Vec3::Y * (33 - y) as f32) / 16.
        };
        // One 24-bit coverage mask per distinct slot per row, even for checkerboards.
        for (y, row) in pixels.as_chunks::<24>().0.iter().take(16).enumerate() {
            let mut masks = [0u32; 4];
            for (x, &slot) in row.iter().enumerate() {
                let slot = if slot <= 3 { usize::from(slot) } else { 0 };
                masks[slot] |= 1 << x;
            }
            for (mask, rgb) in masks
                .into_iter()
                .zip([[255; 3], palette[0], palette[1], palette[2]])
            {
                if mask == 0 {
                    continue;
                }
                let a = mask.trailing_zeros();
                let b = 32 - mask.leading_zeros();
                let uv = |x: u32, y: usize| [x as f32, y as f32];
                push_quad(
                    out,
                    [pt(a, y + 1), pt(b, y + 1), pt(b, y), pt(a, y)],
                    [uv(a, y + 1), uv(b, y + 1), uv(b, y), uv(a, y)],
                    [rgb[0], rgb[1], rgb[2], 255],
                    misc::FLAG_CLOTH | (mask << 8),
                    cloth,
                );
            }
        }
    }
}
