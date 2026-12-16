//! Rain curtains (`environment/rain.png`) and `EntityRendererLightningBolt` ribbons,
//! emitted as blended overlay quads.
//!
//! BTA 8.0.1 draws no snow curtains: a snow weather desaturates the sky, thins the
//! fog and dims sky light, while the falling flakes are client particles spawned per
//! tick (`ParticleKind::Snowflake`, see `bta-game`'s effects). A capture that never
//! ticks therefore shows a grey snow sky without flakes, exactly like the Java client.
use crate::{
    atlas_gpu::misc,
    effects::LightningBolt,
    overlay::{OverlayVertex, flags, push_quad},
};
use bta_core::rng::JavaRandom;
use glam::Vec3;

/// Fancy-graphics precipitation radius in blocks.
pub(crate) const RADIUS: i32 = 10;

/// Column hash from `EntityRenderer.renderRainSnow`.
fn column_seed(x: i32, z: i32) -> i64 {
    i64::from(x.wrapping_mul(x)) * 3121
        + i64::from(x) * 45_238_971
        + i64::from(z.wrapping_mul(z)) * 418_711
        + i64::from(z) * 13761
}

/// Vertical curtains for every column around the camera whose precipitation
/// height lies below the camera's vertical window. `height(x, z)` is the first
/// Y above the highest rain-blocking block, so rain never falls under roofs.
pub(crate) fn precipitation(
    out: &mut Vec<OverlayVertex>,
    ctx: &crate::FrameCtx<'_>,
    height: &impl Fn(i32, i32) -> Option<i32>,
    light: &impl Fn(Vec3) -> u8,
) {
    rain_columns(out, ctx.frame, height, light, &|x, z| {
        ctx.frame
            .world
            .source
            .and_then(|world| world.temperature_at(x, z))
            .is_some_and(|t| t < 0.15)
    });
}
fn rain_columns(
    out: &mut Vec<OverlayVertex>,
    frame: &crate::Frame<'_>,
    height: &impl Fn(i32, i32) -> Option<i32>,
    light: &impl Fn(Vec3) -> u8,
    snow_at: &impl Fn(i32, i32) -> bool,
) {
    let camera = frame.camera.camera_pos;
    let ticks = frame
        .effects
        .animation_tick
        .map_or(frame.world.season.time, |t| t as i64);
    let partial = frame.world.partial_tick;
    let weather = &frame.effects.weather;
    let strength = weather
        .rain_curtain_strength
        .unwrap_or(weather.precipitation)
        .clamp(0., 1.);
    if strength <= 0. {
        return;
    }
    let (cx, cy, cz) = (
        camera.x.floor() as i32,
        camera.y.floor() as i32,
        camera.z.floor() as i32,
    );
    let mut rng = JavaRandom::new(0);
    for x in cx - RADIUS..=cx + RADIUS {
        for z in cz - RADIUS..=cz + RADIUS {
            let Some(top) = height(x, z) else {
                continue;
            };
            let y0 = (cy - RADIUS).max(top);
            let y1 = (cy + RADIUS).max(top);
            if y0 == y1 {
                continue;
            }
            // Snow columns (snow weather, or rain over cold biomes) fall as particles.
            if weather.snow || (!weather.blood_rain && snow_at(x, z)) {
                continue;
            }
            let seed = column_seed(x, z);
            rng.set_seed(seed);
            let scroll =
                ((ticks.wrapping_add(seed) & 31) as f32 + partial) / 32. * (3. + rng.next_float());
            let (v_off, layer) = if weather.blood_rain {
                (-scroll, misc::BLOOD_RAIN)
            } else {
                (scroll, misc::RAIN)
            };
            let dx = f64::from(x) + 0.5 - camera.x;
            let dz = f64::from(z) + 0.5 - camera.z;
            let dist = ((dx * dx + dz * dz).sqrt() as f32) / RADIUS as f32;
            let alpha = ((1. - dist * dist) * 0.5 + 0.5) * strength;
            if alpha <= 0. {
                continue;
            }
            let lit = light(Vec3::new(
                x as f32 + 0.5,
                y0.max(top) as f32,
                z as f32 + 0.5,
            ));
            let color = [255, 255, 255, (alpha.clamp(0., 1.) * 255.) as u8];
            let (fy0, fy1) = (y0 as f32, y1 as f32);
            let (v0, v1) = (fy0 * 0.25 + v_off, fy1 * 0.25 + v_off);
            let (bx, bz) = (x as f32, z as f32);
            let f = flags::MISC | flags::lit(lit);
            // Two crossed quads per column, like the fixed-function curtains.
            for (a, b) in [
                (
                    Vec3::new(bx, 0., bz + 0.5),
                    Vec3::new(bx + 1., 0., bz + 0.5),
                ),
                (
                    Vec3::new(bx + 0.5, 0., bz),
                    Vec3::new(bx + 0.5, 0., bz + 1.),
                ),
            ] {
                push_quad(
                    out,
                    [
                        a + Vec3::Y * fy0,
                        b + Vec3::Y * fy0,
                        b + Vec3::Y * fy1,
                        a + Vec3::Y * fy1,
                    ],
                    [[0., v0], [1., v0], [1., v1], [0., v1]],
                    color,
                    layer,
                    f,
                );
            }
        }
    }
}

/// `EntityRendererLightningBolt.doRender`: four nested jagged ribbons, additive.
pub(crate) fn lightning(out: &mut Vec<OverlayVertex>, bolt: &LightningBolt) {
    bolt_geometry(out, bolt, None);
}

/// ParticleRubyglassLightning uses the weather bolt's random walk with local
/// branch heights, a face rotation and a one-eighth scale.
pub(crate) fn rubyglass(
    out: &mut Vec<OverlayVertex>,
    pos: glam::DVec3,
    seed: i64,
    face: bta_world::Direction,
) {
    use bta_world::Direction::*;
    use std::f32::consts::{FRAC_PI_2 as Q, PI};
    let (pitch, yaw) = match face {
        Down => (0., 0.),
        Up => (PI, 0.),
        North => (Q, 0.),
        South => (-Q, 0.),
        West => (Q, Q),
        East => (Q, -Q),
    };
    let rotation = glam::Quat::from_rotation_y(yaw) * glam::Quat::from_rotation_x(pitch);
    bolt_geometry(out, &LightningBolt { pos, seed }, Some(rotation));
}

fn bolt_geometry(out: &mut Vec<OverlayVertex>, bolt: &LightningBolt, rotation: Option<glam::Quat>) {
    let mut xs = [0f64; 8];
    let mut zs = [0f64; 8];
    let (mut dx, mut dz) = (0f64, 0f64);
    let mut rng = JavaRandom::new(bolt.seed);
    for i in (0..8).rev() {
        xs[i] = dx;
        zs[i] = dz;
        dx += f64::from(rng.next_int_bounded(11) - 5);
        dz += f64::from(rng.next_int_bounded(11) - 5);
    }
    let base = if rotation.is_some() {
        glam::DVec3::ZERO
    } else {
        bolt.pos
    };
    let color = if rotation.is_some() {
        [127, 38, 12, 76]
    } else {
        [
            (0.45 * 255.) as u8,
            (0.45 * 255.) as u8,
            (0.5 * 255.) as u8,
            77,
        ]
    };
    let f = flags::MISC | flags::FULLBRIGHT | flags::lit(0xff);
    for k in 0..4 {
        let mut branch = JavaRandom::new(bolt.seed);
        for j in 0..3 {
            let top = if j > 0 { 7 - j } else { 7 };
            let bottom = if j > 0 { top - 2 } else { 0 };
            let mut ox = xs[top as usize] - dx;
            let mut oz = zs[top as usize] - dz;
            for y in (bottom..=top).rev() {
                let (px, pz) = (ox, oz);
                if j == 0 {
                    ox += f64::from(branch.next_int_bounded(11) - 5);
                    oz += f64::from(branch.next_int_bounded(11) - 5);
                } else {
                    ox += f64::from(branch.next_int_bounded(31) - 15);
                    oz += f64::from(branch.next_int_bounded(31) - 15);
                }
                let mut w0 = 0.1 + f64::from(k) * 0.2;
                let mut w1 = w0;
                if j == 0 {
                    w0 *= f64::from(y) * 0.1 + 1.;
                    w1 *= f64::from(y - 1) * 0.1 + 1.;
                }
                let corner = |i: usize, w: f64, offx: f64, offz: f64, yy: f64| {
                    let mut x = base.x + 0.5 - w;
                    let mut z = base.z + 0.5 - w;
                    if i == 1 || i == 2 {
                        x += w * 2.;
                    }
                    if i == 2 || i == 3 {
                        z += w * 2.;
                    }
                    let v = Vec3::new((x + offx) as f32, (base.y + yy) as f32, (z + offz) as f32);
                    match rotation {
                        Some(rot) => {
                            bolt.pos.as_vec3() + rot * ((v - Vec3::Y * (top as f32 * 16.)) * 0.125)
                        }
                        None => v,
                    }
                };
                let (ylo, yhi) = (f64::from(y) * 16., f64::from(y + 1) * 16.);
                for i in 0..4 {
                    let a = corner(i, w1, ox, oz, ylo);
                    let b = corner(i, w0, px, pz, yhi);
                    let c = corner(i + 1, w0, px, pz, yhi);
                    let d = corner(i + 1, w1, ox, oz, ylo);
                    // The rubyglass triangle strip alternates bottom/top vertices.
                    let quad = if rotation.is_some() {
                        [b, c, d, a]
                    } else {
                        [a, d, c, b]
                    };
                    push_quad(out, quad, [[0.5; 2]; 4], color, misc::WHITE, f);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_rain_and_lightning_geometry() {
        {
            let mut frame = crate::Frame {
                camera: crate::FrameCamera {
                    camera_pos: glam::DVec3::new(0.5, 64., 0.5),
                    ..Default::default()
                },
                world: crate::FrameWorld {
                    season: bta_world::SeasonState::new(6000),
                    partial_tick: 0.5,
                    ..Default::default()
                },
                effects: crate::FrameEffects {
                    animation_tick: Some(8),
                    weather: crate::WeatherState {
                        precipitation: 1.,
                        rain_curtain_strength: Some(0.6),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            };
            let height = |x, z| ((x, z) == (0, 0)).then_some(60);
            let mut ordinary = vec![];
            rain_columns(&mut ordinary, &frame, &height, &|_| 0xf0, &|_, _| false);
            frame.effects.weather.blood_rain = true;
            let mut blood = vec![];
            rain_columns(&mut blood, &frame, &height, &|_| 0xf0, &|_, _| true);
            assert_eq!(ordinary.len(), 12);
            assert_eq!(blood.len(), 12);
            let scroll = (8.5 / 32.) * (3. + 0.730_967_76);
            for (normal, inverted) in ordinary.iter().zip(&blood) {
                assert_eq!(normal.layer, misc::RAIN);
                assert_eq!(inverted.layer, misc::BLOOD_RAIN);
                assert_eq!(normal.color[3], 153);
                assert_eq!(normal.color, inverted.color);
                let base = normal.p[1] * 0.25;
                assert!((normal.uv[1] - (base + scroll)).abs() < 1e-6);
                assert!((inverted.uv[1] - (base - scroll)).abs() < 1e-6);
            }
        }
        {
            let mut out = vec![];
            let weather = crate::WeatherState {
                precipitation: 1.,
                ..Default::default()
            };
            // A roof at y = 100 over the camera column, open sky elsewhere.
            let height = |x: i32, z: i32| Some(if (x, z) == (0, 0) { 100 } else { 60 });
            rain_columns(
                &mut out,
                &crate::Frame {
                    camera: crate::FrameCamera {
                        camera_pos: glam::DVec3::new(0.5, 64., 0.5),
                        ..Default::default()
                    },
                    world: crate::FrameWorld {
                        season: bta_world::SeasonState::new(0),
                        ..Default::default()
                    },
                    effects: crate::FrameEffects {
                        weather,
                        ..Default::default()
                    },
                },
                &height,
                &|_| 0xf0,
                &|_, _| false,
            );
            assert!(!out.is_empty());
            for quad in out.as_chunks::<6>().0 {
                let c = quad
                    .iter()
                    .fold(Vec3::ZERO, |a, v| a + Vec3::from(v.p) / 6.);
                if (0. ..1.).contains(&c.x) && (0. ..1.).contains(&c.z) {
                    let low = quad.iter().map(|v| v.p[1]).fold(f32::MAX, f32::min);
                    assert!(low >= 100., "rain inside the roofed column at {c:?}");
                }
            }
        }
        {
            let bolt = LightningBolt {
                pos: glam::DVec3::new(10., 64., 10.),
                seed: 42,
            };
            let (mut a, mut b) = (vec![], vec![]);
            lightning(&mut a, &bolt);
            lightning(&mut b, &bolt);
            assert!(!a.is_empty());
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&a),
                bytemuck::cast_slice::<_, u8>(&b)
            );
        }
    }
}
