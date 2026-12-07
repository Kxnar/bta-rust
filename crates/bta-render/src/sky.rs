use crate::RenderFrameInput;
use bta_world::{AtmosphereState, atmosphere};
pub(crate) fn atmosphere(f: &RenderFrameInput, distance: f32) -> AtmosphereState {
    let angle = f.season.celestial_angle(f.partial_tick);
    let sky = atmosphere::sky_color(angle, 0.5, f.season.season());
    let (s, c) = (angle * std::f32::consts::TAU).sin_cos();
    AtmosphereState {
        celestial_angle: angle,
        sun_direction: [-s, c, 0.],
        moon_direction: [s, -c, 0.],
        sky_color: sky,
        fog_color: atmosphere::fog_color(angle, sky, (distance / 16.) as u32, f.underwater),
        star_brightness: atmosphere::star_brightness(angle),
        sunrise_sunset_color: atmosphere::sunrise_sunset_color(angle),
        cloud_height: 108.33,
        cloud_offset: [
            (f.season.time.rem_euclid(102400) as f32 + f.partial_tick) * 0.03,
            0.,
        ],
    }
}

use crate::arena::Stream;
use bta_core::rng::JavaRandom;
use glam::{DVec3, Vec3};
use wgpu::{BufferUsages, Device, Queue};
pub(crate) struct SkyGeometry {
    pub stars: Stream,
    pub star_vertices: u32,
    pub clouds: Stream,
    pub cloud_faces: u32,
    region: Option<(i32, i32, i32)>,
}
impl SkyGeometry {
    pub fn new(d: &Device, q: &Queue, assets: &bta_assets::PreparedAssets) -> Self {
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
    pub fn prepare(
        &mut self,
        d: &Device,
        q: &Queue,
        img: &bta_assets::RgbaImage,
        eye: Vec3,
        a: &AtmosphereState,
        distance: f32,
    ) {
        let cx = ((eye.x + a.cloud_offset[0]) / 12.).floor() as i32;
        let cz = ((eye.z + a.cloud_offset[1]) / 12.).floor() as i32;
        let r = (distance / 12.).ceil().clamp(8., 64.) as i32 + 1;
        if self.region == Some((cx, cz, r)) {
            return;
        }
        self.region = Some((cx, cz, r));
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
