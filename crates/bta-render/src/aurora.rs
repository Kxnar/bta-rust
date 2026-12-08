//! RenderGlobal's camera-relative aurora beams and AuroraProvider's seeded noise.
use crate::{FrameCtx, arena::Stream};
use bta_core::{noise::ImprovedPerlinNoise, rng::JavaRandom};
use bta_world::{ChunkPos, WorldType, seasons::Season};
use bytemuck::{Pod, Zeroable};
use glam::{DVec2, DVec3};
use wgpu::{BufferUsages, Device, Queue};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    previous: [f32; 3],
    color: [f32; 4],
    previous_color: [f32; 4],
    uv: [f32; 2],
}

fn presence(noise: &ImprovedPerlinNoise, p: DVec2, time: f64, angle: f32) -> f32 {
    if !(0.25..=0.75).contains(&angle) {
        return 0.;
    }
    let sample = noise.get_value_3d(p.x / 1000., time / 5000., p.y / 1000.)
        + 0.05 * noise.get_value_3d(p.x / 30., time / 50., p.y / 30.);
    let bandwidth = f64::from(0.03_f32);
    (1. - (sample / bandwidth).abs()).max(0.) as f32 * (1. - ((angle - 0.25) * 4. - 1.).abs())
}

/// Heights and RGB offsets share the three color noise samples.
fn beam(noise: &ImprovedPerlinNoise, p: DVec2, time: f64, alpha: f32) -> (f32, [f32; 4]) {
    let t = time / 5000.;
    let height = noise.get_value_3d(p.x / 100., t, p.y / 100.) * 25.;
    let high = noise
        .get_value_3d(p.x / 500., t + 10000., p.y / 500.)
        .max(0.);
    let low = noise
        .get_value_3d(p.x / 500., t, p.y / 500.)
        .clamp(0., 0.25);
    let detail = noise.get_value_3d(p.x / 200., t, p.y / 200.).clamp(0., 0.1);
    (
        height as f32,
        [
            (3. * high.min(0.25) + 2. * detail) as f32,
            (1. + 4. * high.min(0.125) - 2. * low).clamp(0., 1.) as f32,
            0.49803922 + low as f32,
            alpha,
        ],
    )
}

pub(crate) struct Aurora {
    pub(crate) buffer: Stream,
    pub(crate) count: u32,
    seed: Option<i64>,
    noise: ImprovedPerlinNoise,
    tick: Option<(i64, u64)>,
    camera: DVec2,
    brightness: Option<f32>,
}
impl Aurora {
    pub(crate) fn new(d: &Device) -> Self {
        Self {
            buffer: Stream::new(d, "aurora beams", BufferUsages::VERTEX),
            count: 0,
            seed: None,
            noise: ImprovedPerlinNoise::new(&mut JavaRandom::new(0)),
            tick: None,
            camera: DVec2::ZERO,
            brightness: None,
        }
    }

    pub(crate) fn prepare(
        &mut self,
        d: &Device,
        q: &Queue,
        ctx: &FrameCtx<'_>,
        enabled: bool,
    ) -> f32 {
        let f = ctx.frame;
        let Some(world) = f.world.source else {
            self.reset_mesh();
            return 0.;
        };
        let kind = world.generator.world_type;
        if self.seed != Some(world.generator.seed) {
            self.seed = Some(world.generator.seed);
            self.noise = ImprovedPerlinNoise::new(&mut JavaRandom::new(world.generator.seed));
            self.brightness = None;
            self.reset_mesh();
        }
        // Intersection of WorldType.hasAuroras and WorldTypeFX.hasAurora.
        if !enabled
            || !matches!(
                kind,
                WorldType::OverworldDefault
                    | WorldType::OverworldExtended
                    | WorldType::OverworldFloating
                    | WorldType::OverworldAmplified
                    | WorldType::OverworldIslands
                    | WorldType::OverworldWinter
                    | WorldType::OverworldWoods
                    | WorldType::OverworldInland
                    | WorldType::OverworldSkyblock
            )
        {
            self.reset_mesh();
            return 0.;
        }
        let season = f.world.season;
        let angles = [
            kind.celestial_angle(&season, 0.),
            kind.celestial_angle(&season, 1.),
        ];
        let partial = f.world.partial_tick.clamp(0., 1.);
        if kind.celestial_angle(&season, partial) < 0.25 {
            self.reset_mesh();
            return 0.;
        }
        let eye = f.camera.camera_pos;
        let (x, z) = (eye.x.floor() as i32, eye.z.floor() as i32);
        let mut temperature = world.temperature_at(x, z).unwrap_or(1.);
        let winter = kind == WorldType::OverworldWinter;
        let mut target = 0.;
        if (temperature <= f64::from(0.4_f32) || winter)
            && world.has_chunk(ChunkPos {
                x: x >> 4,
                z: z >> 4,
            })
        {
            temperature = 1. - temperature / f64::from(0.4_f32);
            target = temperature;
        }
        let altitude = eye.y.trunc() / (kind.height() as f64);
        if (temperature <= f64::from(0.6_f32) || winter || season.season() == Season::Winter)
            && altitude >= f64::from(0.8_f32)
        {
            target += (altitude - f64::from(0.8_f32)).min(f64::from(0.1_f32));
        }
        let target = target.clamp(0., 1.) as f32;
        let brightness = self.brightness.get_or_insert(target);
        *brightness += (target - *brightness) * partial / 100.;
        let brightness = *brightness;
        if brightness <= 0. {
            self.reset_mesh();
            return 0.;
        }
        let time = season.time;
        let key = (time, f.effects.animation_tick.unwrap_or(time as u64));
        if self.tick != Some(key) {
            let camera = DVec2::new(eye.x, eye.z);
            let prev = if self.tick.is_none() {
                camera
            } else {
                self.camera
            };
            let mut vertices = Vec::new();
            let height = ((kind.height() - 1 + 64) * 2) as f32;
            for x in (-512..512).step_by(16) {
                for z in (-512..512).step_by(16) {
                    let offset = DVec2::new(f64::from(x), f64::from(z));
                    // RenderGlobal uses x*x + z + z for this falloff.
                    let fade = 0.3 * (1. - (x * x + z + z) as f32 / (512. * 512. * 2.));
                    let now =
                        presence(&self.noise, camera + offset, time as f64 + 1., angles[1]) * fade;
                    if now < 0.01 {
                        continue;
                    }
                    let old = presence(&self.noise, prev + offset, time as f64, angles[0]) * fade;
                    let angle = offset.y.atan2(offset.x) + f64::from(std::f32::consts::FRAC_PI_2);
                    let tangent = DVec2::new(angle.cos(), angle.sin()) * 16.;
                    for i in [0., 8.] {
                        for j in [0., 8.] {
                            let p = offset + DVec2::new(i, j);
                            let (y, color) = beam(&self.noise, camera + p, time as f64 + 1., now);
                            let (yo, previous_color) =
                                beam(&self.noise, prev + p, time as f64, old);
                            for idx in crate::mesh::TRI {
                                let horizontal = p + if idx < 2 { -tangent } else { tangent };
                                let top = matches!(idx, 1 | 2);
                                let h = height + if top { 1. } else { -256. };
                                let point = |v| {
                                    DVec3::new(horizontal.x, f64::from(h + v), horizontal.y)
                                        .as_vec3()
                                        .to_array()
                                };
                                vertices.push(Vertex {
                                    position: point(y),
                                    previous: point(yo),
                                    color,
                                    previous_color,
                                    uv: [f32::from(u8::from(idx < 2)), f32::from(u8::from(!top))],
                                });
                            }
                        }
                    }
                }
            }
            self.buffer.write(d, q, &vertices);
            self.count = vertices.len() as u32;
            self.tick = Some(key);
            self.camera = camera;
        }
        brightness
    }
    pub(crate) fn clear(&mut self) {
        self.seed = None;
        self.brightness = None;
        self.reset_mesh();
    }
    fn reset_mesh(&mut self) {
        self.count = 0;
        self.tick = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_aurora_sample_matches_the_pinned_provider() {
        let noise = ImprovedPerlinNoise::new(&mut JavaRandom::new(0));
        let pos = DVec2::new(-24., -488.);
        let alpha = presence(&noise, pos, 18001., 0.5);
        assert!((alpha - 0.5751685).abs() < 1e-6);
        let (height, color) = beam(&noise, pos, 18001., alpha);
        assert!((height - 6.0788627).abs() < 1e-5);
        for (actual, expected) in color
            .into_iter()
            .zip([0.14542149, 0.8686573, 0.563_710_6, alpha])
        {
            assert!((actual - expected).abs() < 1e-6);
        }
    }
}
