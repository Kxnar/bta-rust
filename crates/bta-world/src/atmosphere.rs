//! World-space sky color, distance fog, and cloud motion.
use crate::{math::trig, seasons::Season};
use bta_core::{noise::ImprovedPerlinNoise, rng::JavaRandom};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosphereState {
    /// Revolutions from solar noon. The moon is half a revolution from the sun.
    pub celestial_angle: f32,
    /// Centers of the sun and moon quads, relative to the viewer.
    pub sun_direction: [f32; 3],
    pub moon_direction: [f32; 3],
    pub sky_color: [f32; 3],
    pub fog_color: [f32; 3],
    pub star_brightness: f32,
    pub sunrise_sunset_color: Option<[f32; 4]>,
    /// Texture translation in blocks, including RenderGlobal's 0.03 scale.
    pub cloud_offset: [f32; 2],
    pub cloud_height: f32,
}
fn solar_cos(angle: f32) -> f32 {
    trig(angle * std::f32::consts::TAU, true)
}
fn daylight(angle: f32) -> f32 {
    (2. * solar_cos(angle) + 0.5).clamp(0., 1.)
}
pub fn sky_color(angle: f32, temperature: f32, season: Season) -> [f32; 3] {
    let offset = if matches!(season, Season::Fall | Season::Winter) {
        1.25
    } else {
        0.
    };
    let t = ((temperature - offset) / 3.).clamp(-1., 1.);
    let h = (0.6222222 - 0.125 * t) * 6.;
    let s = 0.5 + 0.1 * t;
    let f = h.fract();
    let p = 1. - s;
    let q = 1. - s * f;
    let u = 1. - s * (1. - f);
    let rgb = match h as i32 {
        2 => [p, 1., u],
        3 => [p, q, 1.],
        4 => [u, p, 1.],
        _ => unreachable!(),
    };
    // Biome.getSkyColor passes through java.awt.Color.HSBtoRGB.
    let d = daylight(angle);
    rgb.map(|v| (v * 255.).round() / 255. * d)
}
pub fn fog_color(
    angle: f32,
    sky: [f32; 3],
    render_distance_chunks: u32,
    underwater: bool,
) -> [f32; 3] {
    if underwater {
        return [0.02, 0.02, 0.2];
    }
    mix_fog(
        world_fog_color(crate::WorldType::OverworldDefault, angle, 0.),
        sky,
        render_distance_chunks,
    )
}

/// WorldTypeFX fog before camera distance, brightness and weather are applied.
pub fn world_fog_color(kind: crate::WorldType, angle: f32, temperature: f32) -> [f32; 3] {
    if kind.is_nether() {
        return [
            0.23529412 * ((temperature - 0.25) * 4.).clamp(0., 1.),
            0.,
            0.,
        ];
    }
    if matches!(
        kind,
        crate::WorldType::Flat | crate::WorldType::OverworldHell
    ) {
        return [1.; 3];
    }
    let d = daylight(angle);
    [
        0.7529412 * (0.94 * d + 0.06),
        0.8470588 * (0.94 * d + 0.06),
        0.91 * d + 0.09,
    ]
}
pub fn mix_fog(base: [f32; 3], sky: [f32; 3], render_distance_chunks: u32) -> [f32; 3] {
    let weight =
        1. - f64::from(1. / (40 - render_distance_chunks.min(32)) as f32).powf(0.25) as f32;
    std::array::from_fn(|i| base[i] + (sky[i] - base[i]) * weight)
}
/// FogManager approaches the local light level by one tenth per simulation tick.
#[derive(Clone, Copy, Default)]
pub(crate) struct FogBrightness {
    light: f32,
    distance: f32,
}
impl FogBrightness {
    pub fn tick(&mut self, light: f32, weather_distance: f32) {
        self.light += (light - self.light) * 0.1;
        self.distance += ((1. - light) * weather_distance - self.distance) * 0.1;
    }
    pub fn at(self, distance: u32) -> f32 {
        self.light + self.distance * (32 - distance.min(32)) as f32 / 32.
    }
}
pub fn sky_darkness(kind: crate::WorldType, angle: f32, weather_reduction: f32) -> u8 {
    if kind.is_nether() {
        return 0;
    }
    let night = (0.5 - 2. * solar_cos(angle)).clamp(0., 1.);
    (night * (11. - weather_reduction) + weather_reduction) as u8
}

pub fn world_sunrise_color(kind: crate::WorldType, angle: f32) -> Option<[f32; 4]> {
    if kind.is_nether()
        || matches!(
            kind,
            crate::WorldType::OverworldHell | crate::WorldType::Flat
        )
    {
        Some([0.; 4])
    } else {
        sunrise_sunset_color(angle)
    }
}

pub fn star_brightness(angle: f32) -> f32 {
    (0.25 - 2. * solar_cos(angle)).clamp(0., 1.).powi(2)
}
pub fn sunrise_sunset_color(angle: f32) -> Option<[f32; 4]> {
    let c = solar_cos(angle);
    if c.abs() > 0.4 {
        return None;
    }
    let v = c / 0.4 * 0.5 + 0.5;
    let alpha = 1. - (1. - trig(v * std::f32::consts::PI, false)) * 0.99;
    Some([v * 0.3 + 0.7, v * v * 0.7 + 0.2, 0.2, alpha * alpha])
}
pub(crate) struct Clouds {
    noise: [ImprovedPerlinNoise; 2],
    velocity: [f32; 2],
    offset: [f32; 2],
}
impl Clouds {
    pub fn new(seed: i64) -> Self {
        Self {
            noise: [16237, 3183]
                .map(|m| ImprovedPerlinNoise::new(&mut JavaRandom::new(seed.wrapping_mul(m)))),
            velocity: [0.; 2],
            offset: [0.; 2],
        }
    }
    pub fn tick(&mut self, time: i64) {
        // WindProviderGeneric sampled at (0, 500, 0), above all terrain.
        let max = 0.75f64.sqrt();
        let sample =
            |i: usize, period| self.noise[i].get_value_2d(f64::from(time as f32 / period), 0.);
        let angle = f64::from((sample(0, 2500.) / max) as f32) * std::f64::consts::TAU;
        let intensity = ((sample(1, 150.) + max) / (2. * max)) as f32;
        for (i, v) in [angle.cos(), angle.sin()].into_iter().enumerate() {
            self.velocity[i] =
                (self.velocity[i] - (v * f64::from(intensity)) as f32).clamp(-1.5, 1.5);
            self.offset[i] += self.velocity[i];
        }
    }
    pub fn offset(&self) -> [f32; 2] {
        self.offset.map(|v| v * 0.03)
    }
}
