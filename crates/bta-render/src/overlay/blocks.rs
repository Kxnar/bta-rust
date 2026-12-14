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

/// `EntityRendererPainting`: art on the front, `art/backing.png` elsewhere.
pub(super) fn paintings(
    out: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    atlas: &AtlasGpu,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for e in &ctx.frame.world.entities {
        let EntityAppearance::Painting {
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

pub(super) fn flags_tile_entities(
    out: &mut Vec<OverlayVertex>,
    effects: &FrameEffects,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    for te in &effects.tile_entities {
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
