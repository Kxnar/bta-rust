//! Camera-facing particle billboards (`EffectRenderer`). Block fragments sample a
//! quarter tile of the block texture array; everything else uses BTA 8.0.1's
//! individual `particle/*.png` sprites from the misc array.
use crate::{
    atlas_gpu::misc,
    effects::{Particle, ParticleKind},
    overlay::{OverlayVertex, flags, push_quad},
};
use bta_assets::PreparedAssets;
use glam::Vec3;

/// Billboard texture, flags and tint for one particle.
fn appearance(
    p: &Particle,
    assets: &PreparedAssets,
    items: &std::collections::BTreeMap<u16, u16>,
    dimension: crate::effects::Dimension,
) -> (u32, [[f32; 2]; 4], u32, [f32; 4]) {
    let full = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
    let misc_flags = flags::MISC;
    let glow = flags::MISC | flags::FULLBRIGHT;
    let c = p.color;
    match p.kind {
        ParticleKind::BlockBreak {
            block,
            meta,
            face,
            uv_offset,
        } => {
            let layer =
                u32::from(assets.visuals.get(block as usize, meta).side_layers[face as usize]);
            let lo = uv_offset;
            let hi = lo + 0.25;
            (layer, [[lo, hi], [hi, hi], [hi, lo], [lo, lo]], 0, c)
        }
        // ParticleTextureCache.getPuffStage uses the last index as the multiplier.
        ParticleKind::Puff { .. }
        | ParticleKind::Smoke
        | ParticleKind::LargeSmoke
        | ParticleKind::DeathPuff
        | ParticleKind::Explosion => (misc::PUFF + 7 - (p.age * 7.) as u32, full, misc_flags, c),
        ParticleKind::RedstoneDust { stage, power } => {
            let tint = crate::mesher::redstone_color(assets, power);
            let rgb = [16, 8, 0].map(|shift| ((tint >> shift) & 255u32) as f32 / 255.);
            let color = [c[0] * rgb[0], c[1] * rgb[1], c[2] * rgb[2], c[3]];
            (misc::PUFF + u32::from(stage), full, misc_flags, color)
        }
        ParticleKind::AshMote => (misc::PUFF, full, misc_flags, c),
        ParticleKind::SlimeChunk { uv: [u, v] } => (
            u32::from(items.get(&16469).copied().unwrap_or(0)),
            [[u, v + 0.25], [u + 0.25, v + 0.25], [u + 0.25, v], [u, v]],
            0,
            c,
        ),
        ParticleKind::Flame => (misc::FIRE, full, glow, c),
        // ParticleLava: ICON_BUBBLE_LAVA, calcBrightness = 1.
        ParticleKind::LavaSpark => (misc::BUBBLE_LAVA, full, glow, c),
        ParticleKind::SoulFlame => (misc::FIRE_SOUL, full, glow, c),
        ParticleKind::BlueFlame => (misc::FIRE_BLUE, full, glow, c),
        ParticleKind::Splash { stage } => {
            let base = if dimension == crate::effects::Dimension::Nether {
                misc::BLOOD_SPLASH
            } else {
                misc::SPLASH
            };
            (base + u32::from(stage), full, misc_flags, c)
        }
        ParticleKind::Drip { fluid, uv } => {
            let path = match fluid {
                270 | 271 => "minecraft:block/fluid/water/flowing",
                272 | 273 => "minecraft:block/fluid/lava/flowing",
                _ => "minecraft:block/fluid/acid/flowing",
            };
            let hi = uv + 1. / 512.;
            (
                assets.atlas.layer(path).into(),
                [[uv, hi], [hi, hi], [hi, uv], [uv, uv]],
                0,
                c,
            )
        }
        ParticleKind::Leaf { uv: [u, v] } => (
            assets
                .atlas
                .layer("minecraft:block/leaves/oak_fancy")
                .into(),
            [[u, v + 0.25], [u + 0.25, v + 0.25], [u + 0.25, v], [u, v]],
            0,
            c,
        ),
        ParticleKind::ItemFragment { item, uv } => {
            let hi = uv + 0.25;
            (
                u32::from(items.get(&item).copied().unwrap_or(0)),
                [[uv, hi], [hi, hi], [hi, uv], [uv, uv]],
                0,
                c,
            )
        }
        ParticleKind::Boiling { acid, popping } => (
            misc::BOILING + 2 * u32::from(acid) + u32::from(popping),
            full,
            misc_flags,
            c,
        ),
        ParticleKind::Footstep => (misc::FOOTPRINT, full, misc_flags, c),
        ParticleKind::Rubyglass { .. } => unreachable!("rendered in the additive pass"),
        ParticleKind::Bubble => (
            if dimension == crate::effects::Dimension::Nether {
                misc::BOILING
            } else {
                misc::BUBBLE
            },
            full,
            misc_flags,
            c,
        ),
        ParticleKind::Portal { dye, stage } => {
            let [r, g, b, _] = assets.portal_colors[usize::from(dye & 15)];
            let rgb = [r, g, b].map(|v| c[0] * (f32::from(v) / 255.));
            (
                misc::PUFF + u32::from(stage),
                full,
                misc_flags,
                [rgb[0], rgb[1], rgb[2], 1.],
            )
        }
        ParticleKind::Heart => (misc::HEART, full, misc_flags, c),
        ParticleKind::Crit => (
            misc::PUFF,
            full,
            misc_flags,
            [c[0], c[1] * 0.9, c[2] * 0.6, c[3]],
        ),
        ParticleKind::Note => (misc::NOTE, full, misc_flags, c),
        ParticleKind::Firefly => (misc::FIREFLY, full, misc_flags, c),
        // One flake cell of the snow sheet.
        ParticleKind::Snowflake => (
            misc::SNOW,
            [[0., 0.25], [0.25, 0.25], [0.25, 0.], [0., 0.]],
            misc_flags,
            c,
        ),
    }
}

/// ParticleEngine renders in insertion order with a strict depth test.
pub(crate) fn particles(
    out: &mut Vec<OverlayVertex>,
    effects: &crate::effects::FrameEffects,
    (right, up): (Vec3, Vec3),
    assets: &PreparedAssets,
    items: &std::collections::BTreeMap<u16, u16>,
    light: &impl Fn(Vec3) -> u8,
) -> u32 {
    // Client effects append the entity layer after all world billboards.
    let mut footprints = None;
    for p in &effects.particles {
        if matches!(p.kind, ParticleKind::Rubyglass { .. }) {
            continue;
        }
        let pos = p.pos.as_vec3();
        let (layer, uv, extra_flags, color) = appearance(p, assets, items, effects.dimension);
        let s = p.size.max(0.001);
        let (r, u) = if p.kind == ParticleKind::Footstep {
            footprints.get_or_insert(out.len() as u32);
            (Vec3::X * s, -Vec3::Z * s)
        } else {
            (right * s, up * s)
        };
        let mut lit = light(pos);
        if let ParticleKind::RedstoneDust { power, .. } = p.kind {
            lit = lit & 0xf0 | (lit & 0x0f).max(power);
        }
        if let ParticleKind::Puff { light } = p.kind {
            lit = lit & 0xf0 | (lit & 15).max(light);
        }
        if matches!(
            p.kind,
            ParticleKind::Firefly
                | ParticleKind::Drip {
                    fluid: 272 | 273 | 1062 | 1063,
                    ..
                }
        ) {
            lit |= 15;
        }
        let rgba = color.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
        push_quad(
            out,
            [pos - r - u, pos + r - u, pos + r + u, pos - r + u],
            uv,
            rgba,
            layer,
            extra_flags | flags::lit(lit),
        );
    }
    footprints.unwrap_or(out.len() as u32)
}
