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
    slimeball_layer: u16,
) -> (u32, [[f32; 2]; 4], u32, [f32; 4]) {
    let full = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
    let age = p.age.clamp(0., 0.999);
    let frames = |base: u32, n: u32| base + ((age * n as f32) as u32).min(n - 1);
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
        // ParticleSmoke counts its frame down from 7 to 0.
        ParticleKind::Smoke | ParticleKind::LargeSmoke | ParticleKind::DeathPuff => {
            (misc::PUFF + 7 - frames(0, 8), full, misc_flags, c)
        }
        ParticleKind::RedstoneDust { stage } => {
            let tint = crate::mesher::redstone_color(assets, 10);
            let rgb = [16, 8, 0].map(|shift| ((tint >> shift) & 255u32) as f32 / 255.);
            let color = [c[0] * rgb[0], c[1] * rgb[1], c[2] * rgb[2], c[3]];
            (misc::PUFF + u32::from(stage), full, misc_flags, color)
        }
        ParticleKind::AshMote => (misc::PUFF, full, misc_flags, c),
        ParticleKind::SlimeChunk { uv: [u, v] } => (
            u32::from(slimeball_layer),
            [[u, v + 0.25], [u + 0.25, v + 0.25], [u + 0.25, v], [u, v]],
            0,
            c,
        ),
        ParticleKind::Explosion => (frames(misc::PUFF_LARGE, 4), full, misc_flags, c),
        ParticleKind::Flame => (misc::FIRE, full, glow, c),
        // ParticleLava: ICON_BUBBLE_LAVA, calcBrightness = 1.
        ParticleKind::LavaSpark => (misc::BUBBLE_LAVA, full, glow, c),
        ParticleKind::SoulFlame => (misc::FIRE_SOUL, full, glow, c),
        ParticleKind::BlueFlame => (misc::FIRE_BLUE, full, glow, c),
        ParticleKind::Splash | ParticleKind::RainSplash => {
            (frames(misc::SPLASH, 4), full, misc_flags, c)
        }
        ParticleKind::WaterDrip => (
            misc::SPLASH,
            full,
            misc_flags,
            [c[0] * 0.2, c[1] * 0.3, c[2], c[3]],
        ),
        ParticleKind::LavaDrip => (
            misc::SPLASH,
            full,
            glow,
            [c[0], c[1] * 0.3, c[2] * 0.1, c[3]],
        ),
        ParticleKind::Bubble => (misc::BUBBLE, full, misc_flags, c),
        ParticleKind::Portal => (
            misc::PUFF + 7 - frames(0, 8),
            full,
            glow,
            [c[0] * 0.8, c[1] * 0.4, c[2], c[3]],
        ),
        ParticleKind::Heart => (misc::HEART, full, misc_flags, c),
        ParticleKind::Crit => (
            misc::PUFF,
            full,
            misc_flags,
            [c[0], c[1] * 0.9, c[2] * 0.6, c[3]],
        ),
        ParticleKind::Note => (misc::NOTE, full, misc_flags, c),
        ParticleKind::Firefly => (misc::FIREFLY, full, glow, c),
        // One flake cell of the snow sheet.
        ParticleKind::Snowflake => (
            misc::SNOW,
            [[0., 0.25], [0.25, 0.25], [0.25, 0.], [0., 0.]],
            misc_flags,
            c,
        ),
    }
}

/// Emit particles sorted back to front so alpha blending composes correctly.
pub(crate) fn particles(
    out: &mut Vec<OverlayVertex>,
    list: &[Particle],
    eye: Vec3,
    forward: Vec3,
    assets: &PreparedAssets,
    slimeball_layer: u16,
    light: &impl Fn(Vec3) -> u8,
) {
    if list.is_empty() {
        return;
    }
    let up_world = if forward.y.abs() > 0.999 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(up_world).normalize_or_zero();
    let up = right.cross(forward).normalize_or_zero();
    let mut order: Vec<(f32, usize)> = list
        .iter()
        .enumerate()
        .map(|(i, p)| (p.pos.as_vec3().distance_squared(eye), i))
        .collect();
    order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    for (_, i) in order {
        let p = &list[i];
        let pos = p.pos.as_vec3();
        let (layer, uv, extra_flags, color) = appearance(p, assets, slimeball_layer);
        let s = p.size.max(0.001);
        let (r, u) = (right * s, up * s);
        let mut lit = light(pos);
        if matches!(p.kind, ParticleKind::RedstoneDust { .. }) {
            lit = lit & 0xf0 | (lit & 0x0f).max(10);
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
}
