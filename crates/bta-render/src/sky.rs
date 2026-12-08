use crate::{Frame, effects::Dimension};
use bta_world::{AtmosphereState, atmosphere, worldgen::WorldType};

/// Fallback atmosphere when the caller has no simulation. `temperature` is the
/// camera block's biome temperature (`WorldClient.getSkyColor`), 0.5 if unknown.
pub(crate) fn atmosphere(
    f: &Frame<'_>,
    distance: f32,
    temperature: Option<f32>,
) -> AtmosphereState {
    let angle = f.world.season.celestial_angle(f.world.partial_tick);
    let sky = atmosphere::sky_color(angle, temperature.unwrap_or(0.5), f.world.season.season());
    AtmosphereState {
        celestial_angle: angle,
        sky_color: sky,
        fog_color: atmosphere::fog_color(angle, sky, (distance / 16.) as u32, f.camera.underwater),
        star_brightness: atmosphere::star_brightness(angle),
        sunrise_sunset_color: atmosphere::sunrise_sunset_color(angle),
        cloud_height: 108.,
        cloud_offset: [
            (f.world.season.time.rem_euclid(102400) as f32 + f.world.partial_tick) * 0.03,
            0.,
        ],
    }
}

/// `LightmapHelper` brightness ramp without gamma (`World.getLightBrightness`).
pub(crate) fn brightness_ramp(level: u8) -> f32 {
    brightness_ramp_with_min(level, 0.05)
}

pub(crate) fn brightness_ramp_with_min(level: u8, min: f32) -> f32 {
    let darkness = 1. - f32::from(level.min(15)) / 15.;
    (1. - darkness) / (darkness * 3. + 1.) * (1. - min) + min
}

/// What the sky pass draws this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SkyPlan {
    pub(crate) sky: bool,
    pub(crate) clouds: bool,
    /// Sun/moon alpha (`1 - weather * 1.5`).
    pub(crate) celestial_alpha: f32,
    /// `WorldTypeFXNether`: fog starts at the camera.
    pub(crate) fog_from_camera: bool,
    pub(crate) fog_distance_scale: f32,
}

/// Apply BTA's per-world-type FX, weather and `FogManager` brightness to the
/// simulation's clear-weather Overworld atmosphere.
pub(crate) fn finalize(
    mut a: AtmosphereState,
    ctx: &crate::FrameCtx<'_>,
    nether_fog_rgb: Option<[f32; 3]>,
    camera_light: u8,
    sky_darkness: u8,
) -> (AtmosphereState, SkyPlan) {
    // RenderGlobal.renderCloudsFancy offsets the texture grid by 0.33 cells in Z.
    a.cloud_offset[1] += 0.33 * 12.;
    let rd = ((ctx.view_distance / 16.).round() as u32).clamp(2, 32);
    let extra = &ctx.frame.effects;
    let world_type = ctx.frame.world.source.map(|w| w.generator.world_type);
    let caller_supplied = ctx.frame.world.atmosphere.is_some();
    let underwater = ctx.frame.camera.underwater || extra.screen.in_lava;
    let weight = 1. - f64::from(1. / (40 - rd) as f32).powf(0.25) as f32;
    let w = &extra.weather;
    let precipitation = w.precipitation.clamp(0., 1.);
    let obscuration = w
        .celestial_obscuration
        .unwrap_or(precipitation)
        .clamp(0., 1.);
    let mut plan = SkyPlan {
        sky: true,
        clouds: true,
        celestial_alpha: (1. - obscuration * 1.5).max(0.),
        fog_from_camera: false,
        fog_distance_scale: 1.,
    };
    if extra.dimension == Dimension::Nether {
        // WorldTypeFXNether + Colorizers.fog (colormap/fog/nether.png), mixed toward
        // Nether sky [0,0,0] by FogManager weight and scaled by Nether FogManager brightness (min 0.15).
        let raw = nether_fog_rgb.unwrap_or([0.235_294_12, 0., 0.]);
        let mixed = raw.map(|c| c * (1. - weight));
        let darkness = 1. - f32::from((camera_light & 15).min(15)) / 15.;
        let nether_ramp = (1. - darkness) / (darkness * 3. + 1.) * 0.85 + 0.15;
        let d = (32 - rd) as f32 / 32.;
        let brightness = nether_ramp * (1. - d) + d;
        a.fog_color = mixed.map(|c| c * brightness);
        a.sky_color = a.fog_color;
        a.star_brightness = 0.;
        a.sunrise_sunset_color = None;
        plan = SkyPlan {
            sky: false,
            clouds: false,
            celestial_alpha: 0.,
            fog_from_camera: true,
            fog_distance_scale: 1.,
        };
    } else {
        if precipitation > 0. && !caller_supplied {
            // WorldClient.getSkyColor fallback when Sim::atmosphere() wasn't supplied.
            let [r, g, b] = a.sky_color;
            let gray = (r * 0.3 + g * 0.59 + b * 0.11) * 0.6;
            let k = 1. - precipitation * 0.75;
            a.sky_color = [r, g, b].map(|c| c * k + gray * (1. - k));
        }
        if world_type == Some(WorldType::Flat) && !underwater && !caller_supplied {
            // WorldTypes.FLAT dispatches to the base WorldTypeFX: white fog, no sunrise glow, clouds at Y=236.
            a.fog_color = std::array::from_fn(|i| 1. + (a.sky_color[i] - 1.) * weight);
            a.sunrise_sunset_color = None;
            a.cloud_height = 236.;
        } else if precipitation > 0. && !underwater && !caller_supplied {
            let base = a.fog_color;
            a.fog_color = std::array::from_fn(|i| {
                let gray = (base[0] * 0.3 + base[1] * 0.59 + base[2] * 0.11) * 0.6;
                base[i] * (1. - precipitation * 0.5) + gray * precipitation * 0.5
            });
        }
        a.star_brightness *= plan.celestial_alpha.powi(3);
        plan.fog_distance_scale = 1. - (1. - w.fog_distance_multiplier) * precipitation;
    }
    if !caller_supplied && extra.dimension != Dimension::Nether {
        // FogManager.updateBrightness fallback when Sim::atmosphere() wasn't supplied.
        let sky = (camera_light >> 4).saturating_sub(sky_darkness);
        let level = sky.max(camera_light & 15);
        let d = (32 - rd) as f32 * plan.fog_distance_scale.clamp(0., 1.) / 32.;
        let brightness = brightness_ramp(level) * (1. - d) + d;
        a.fog_color = a.fog_color.map(|c| c * brightness);
    }
    if extra.screen.in_lava {
        a.fog_color = [0.6, 0.1, 0.];
    }
    (a, plan)
}

use crate::arena::Stream;
use bta_core::rng::JavaRandom;
use glam::{DVec3, Vec3};
use wgpu::{BufferUsages, Device, Queue};
pub(crate) struct SkyGeometry {
    pub(crate) stars: Stream,
    pub(crate) star_vertices: u32,
    pub(crate) clouds: Stream,
    pub(crate) cloud_faces: u32,
    region: Option<(i32, i32, i32, bool)>,
}
impl SkyGeometry {
    pub(crate) fn new(d: &Device, q: &Queue, assets: &bta_assets::PreparedAssets) -> Self {
        let mut rng = JavaRandom::new(10842);
        let mut colors = JavaRandom::new(10842);
        let ramp = assets.load_texture("colormap/stars/default.png").ok();
        let mut vertices = Vec::new();
        for _ in 0..1500 {
            let n = DVec3::from_array(std::array::from_fn(|_| {
                f64::from(rng.next_float() * 2. - 1.)
            }));
            let half = f64::from(0.25 + 0.25 * rng.next_float());
            if !(n.length_squared() > 0.01 && n.length_squared() < 1.) {
                continue;
            }
            let n = n.normalize();
            let az = n.x.atan2(n.z);
            let (s, c) = az.sin_cos();
            let right = DVec3::new(-c, 0., s);
            let up = DVec3::new(-s * n.y, n.x.hypot(n.z), -c * n.y);
            let (s, c) = (rng.next_double() * std::f64::consts::TAU).sin_cos();
            let u = colors.next_double();
            let rgb = ramp.as_ref().map_or([1.; 3], |im| {
                let x = (u * f64::from(im.width)) as usize;
                std::array::from_fn(|k| f32::from(im.rgba[x * 4 + k]) / 255.)
            });
            for i in crate::mesh::TRI {
                let a = (((i & 2) as f64) - 1.) * half;
                let b = ((((i + 1) & 2) as f64) - 1.) * half;
                let p = (n * 100. + up * (a * c - b * s) + right * (b * c + a * s))
                    .as_vec3()
                    .to_array();
                vertices.push([p, rgb]);
            }
        }
        let mut stars = Stream::new(d, "BTA star field", BufferUsages::VERTEX);
        stars.write(d, q, &vertices);
        Self {
            stars,
            star_vertices: vertices.len() as u32,
            clouds: Stream::new(d, "cloud faces", BufferUsages::VERTEX),
            cloud_faces: 0,
            region: None,
        }
    }
    pub(crate) fn prepare(
        &mut self,
        d: &Device,
        q: &Queue,
        img: &bta_assets::RgbaImage,
        eye: Vec3,
        a: &AtmosphereState,
        (distance, fancy): (f32, bool),
    ) {
        let cell_size = if fancy {
            12.
        } else {
            2048. / img.width.max(1) as f32
        };
        let cx = ((eye.x + a.cloud_offset[0]) / cell_size).floor() as i32;
        let cz = ((eye.z + a.cloud_offset[1]) / cell_size).floor() as i32;
        let r = if fancy {
            // RenderGlobal.meshFancyClouds covers eight cells per radial band.
            (1 + (3. * distance).max(1.) as i32) * 8
        } else {
            (256. * distance / cell_size).ceil() as i32
        };
        if self.region == Some((cx, cz, r, fancy)) {
            return;
        }
        self.region = Some((cx, cz, r, fancy));
        let opaque = |x: i32, z: i32| {
            if img.width == 0 || img.height == 0 {
                return false;
            }
            let i = (x.rem_euclid(img.width as i32) as usize
                + img.width as usize * z.rem_euclid(img.height as i32) as usize)
                * 4;
            img.rgba[i + 3] >= 128
        };
        let mut faces = Vec::new();
        for z in cz - r..=cz + r {
            for x in cx - r..=cx + r {
                if !opaque(x, z) {
                    continue;
                }
                if !fancy {
                    faces.push([x, z, 6]);
                    continue;
                }
                for (dir, exposed) in [
                    true,
                    true,
                    !opaque(x, z - 1),
                    !opaque(x, z + 1),
                    !opaque(x - 1, z),
                    !opaque(x + 1, z),
                ]
                .into_iter()
                .enumerate()
                {
                    if exposed {
                        faces.push([x, z, dir as i32]);
                    }
                }
            }
        }
        self.cloud_faces = faces.len() as u32;
        self.clouds.write(d, q, &faces);
    }
}
