//! The 256-block BTA Nether has a solid lower quarter and altitude-dependent biomes.
use super::{
    chunk_seed,
    overworld::{Stack, interpolate},
    put,
};
use crate::{ChunkData, ids::*};
use bta_core::{
    noise::{FractalNoise2D, ImprovedPerlinNoise, SimplexNoise},
    rng::JavaRandom,
};

pub(super) const CRAG: i8 = 1;
pub(super) const CRYSTAL_FOREST: i8 = 2;
pub(super) const CRYSTAL_PLAINS: i8 = 3;
pub(super) const OLD_WORLD: i8 = 5;
pub(super) const OLD_DESERT: i8 = 6;
pub(super) const SHELF: i8 = 7;
pub(super) const SULFUR_POOLS: i8 = 8;
pub(super) const VOLCANIC: i8 = 9;
const COBBLE: u16 = 800;
const NETHERRACK: u16 = 803;
const SOULSAND: u16 = 810;
const GLOOM: u16 = 1032;
const GLOOM_COBBLE: u16 = 1033;
const BRIMSAND: u16 = 1085;
const BRIMSTONE: u16 = 1086;
const ASH: u16 = 741;
const SLATE: u16 = 6;
const SULFUR: u16 = 1098;

pub(super) struct Nether {
    beta: bool,
    lower: Stack,
    upper: Stack,
    main: Stack,
    beach: Stack,
    soil: Stack,
    floes: super::ice::Floes,
    floe_height: FractalNoise2D<ImprovedPerlinNoise>,
    climate: [FractalNoise2D<SimplexNoise>; 3],
}
impl Nether {
    pub(crate) fn new(seed: i64, kind: super::WorldType) -> Self {
        let beta = kind == super::WorldType::NetherBeta173;
        let stack = |n, skip| {
            let mut octaves = ImprovedPerlinNoise::gen_octaves(seed, n, skip);
            if beta {
                for octave in &mut octaves {
                    octave.legacy_noise_type = bta_core::noise::LegacyNoiseType::Beta;
                }
            }
            Stack(octaves)
        };
        Self {
            beta,
            lower: stack(16, 0),
            upper: stack(16, 16),
            main: stack(8, 32),
            beach: stack(4, 40),
            soil: stack(4, 44),
            floes: super::ice::Floes::new(seed),
            floe_height: FractalNoise2D::new(ImprovedPerlinNoise::gen_octaves(seed, 2, 0)),
            climate: [(9871, 0.25), (39811, 1. / 3.), (543321, 1. / 1.7)].map(|(factor, l)| {
                let mut f =
                    FractalNoise2D::new(SimplexNoise::gen_octaves(seed.wrapping_mul(factor), 4, 0));
                f.lacunarity = l;
                f
            }),
        }
    }
    pub(super) fn point_humidity(&self, x: i32, z: i32) -> f64 {
        let mut noise = self.climate[1].clone();
        noise.lacunarity = 0.5;
        let mut sample = [0.];
        noise.add_region_2d(&mut sample, [x.into(), z.into()], [1; 2], [1. / 30.; 2], 1.);
        sample[0]
    }

    pub(super) fn biomes(&self, c: &mut ChunkData) -> [i8; 256] {
        let pos = [c.x_pos, c.z_pos].map(|v| f64::from(v.wrapping_mul(16)));
        let [t, h, fuzz] = std::array::from_fn(|i| {
            let mut out = [0.; 256];
            self.climate[i].add_region_2d(
                &mut out,
                pos,
                [16; 2],
                [[1. / 60., 1. / 30., 1. / 6.][i]; 2],
                1.,
            );
            out
        });
        let high = std::array::from_fn(|i| {
            let f = fuzz[i] * 1.1 + 0.5;
            let t = (1. - (1. - ((t[i] * 0.15 + 0.7) * 0.99 + f * 0.01)).powi(2)).clamp(0., 1.);
            let h = ((h[i] * 0.15 + 0.5) * 0.998 + f * 0.002).clamp(0., 1.);
            c.temperature_map[i] = t;
            c.humidity_map[i] = h;
            let t = (t * 50.).floor().min(49.) / 50.;
            let h = (h * 50.).floor().min(49.) / 50.;
            if t >= 0.95 {
                VOLCANIC
            } else if t >= 0.75 {
                if h >= 0.85 { SULFUR_POOLS } else { CRAG }
            } else if t >= 0.7 {
                SHELF
            } else if t >= 0.45 {
                if h >= 0.1 {
                    CRYSTAL_FOREST
                } else {
                    CRYSTAL_PLAINS
                }
            } else {
                OLD_WORLD
            }
        });
        for (sy, section) in c.sections.iter_mut().enumerate() {
            let Some(section) = section else { continue };
            for x in 0..16 {
                for z in 0..16 {
                    let b = if sy < 4 { OLD_DESERT } else { high[x * 16 + z] };
                    section.set_biome(x, 0, z, b);
                    section.set_biome(x, 8, z, b);
                    let key = match b {
                        CRAG => "crag",
                        CRYSTAL_FOREST => "crystal_forest",
                        CRYSTAL_PLAINS => "crystal_plains",
                        OLD_WORLD => "old_world",
                        OLD_DESERT => "old_world.desert",
                        SHELF => "shelf",
                        SULFUR_POOLS => "sulfur_pools",
                        _ => "volcanic_islands",
                    };
                    if sy == 0 || sy == 4 {
                        c.biome_registry
                            .entry(format!("minecraft:nether.{key}"))
                            .or_insert(i32::from(b));
                    }
                }
            }
        }
        high
    }
    fn density(&self, c: &ChunkData) -> Vec<f64> {
        let pos = [
            f64::from(c.x_pos.wrapping_mul(4)),
            0.,
            f64::from(c.z_pos.wrapping_mul(4)),
        ];
        let (rows, offset) = if self.beta { (17, 0) } else { (25, 8) };
        let stride = rows + offset;
        let sample = |s: &Stack, k| s.region(pos, [5, rows, 5], k);
        let low = sample(&self.lower, [684.412, 2053.236, 684.412]);
        let high = sample(&self.upper, [684.412, 2053.236, 684.412]);
        let main = sample(&self.main, [684.412 / 80., 2053.236 / 60., 684.412 / 80.]);
        let mut out = vec![0.; 25 * stride];
        for col in 0..25 {
            for y in 0..rows {
                let i = col * rows + y;
                let t = ((main[i] / 10. + 1.) / 2.).clamp(0., 1.);
                let edge = y.min(rows - 1 - y);
                let shape = (y as f64 * std::f64::consts::PI * 6. / rows as f64).cos() * 2.
                    - (4usize.saturating_sub(edge) as f64).powi(3) * 10.;
                let mut d = low[i] / 512. + (high[i] / 512. - low[i] / 512.) * t - shape;
                if y > rows - 4 {
                    let a = f64::from((y - (rows - 4)) as f32 / 3.);
                    d = d * (1. - a) - 10. * a;
                }
                out[col * stride + offset + y] = d;
            }
        }
        out
    }
    pub(crate) fn fill(&self, c: &mut ChunkData, seed: i64, seed_viewer: bool) {
        if self.beta {
            self.fill_beta(c);
            return;
        }
        let biomes = self.biomes(c);
        let density = self.density(c);
        let mut r = JavaRandom::new(chunk_seed(c.x_pos, c.z_pos));
        interpolate(c, 256, &density, |x, y, z, d| {
            if y < 63
                || y >= 255 - r.next_int_bounded(10) as usize
                || y <= 63 + r.next_int_bounded(10) as usize
            {
                BEDROCK
            } else if d > 0. {
                COBBLE
            } else if y >= 96 {
                AIR
            } else {
                match biomes[x * 16 + z] {
                    CRAG | SULFUR_POOLS | VOLCANIC => FLUID_LAVA_STILL,
                    CRYSTAL_PLAINS | CRYSTAL_FOREST => {
                        if y == 95 {
                            823
                        } else {
                            FLUID_WATER_STILL
                        }
                    }
                    SHELF => mix(&mut r, NETHERRACK, COBBLE),
                    OLD_WORLD => 180,
                    _ => AIR,
                }
            }
        });
        self.surface(c, &biomes);
        super::caves::carve(
            c,
            seed,
            &[super::biomes::PLAINS; 256],
            super::WorldType::Nether,
        );
        if !seed_viewer {
            self.islands(c, &biomes, seed);
        }
    }
    fn fill_beta(&self, c: &mut ChunkData) {
        let density = self.density(c);
        interpolate(c, 128, &density, |_, y, _, d| {
            if d > 0. {
                COBBLE
            } else if y < 32 {
                FLUID_LAVA_STILL
            } else {
                AIR
            }
        });
        c.biome_registry
            .insert("minecraft:nether.legacy.hell".into(), 0);
        c.temperature_map.fill(1.);
        for section in c.sections.iter_mut().flatten() {
            for x in 0..16 {
                for z in 0..16 {
                    section.set_biome(x, 0, z, 0);
                    section.set_biome(x, 8, z, 0);
                }
            }
        }
        let [x0, z0] = [c.x_pos, c.z_pos].map(|v| f64::from(v.wrapping_mul(16)));
        let sand = self.beach.plane(x0, z0, 16, 1. / 32.);
        let gravel = self
            .beach
            .region([x0, 109.0134, z0], [16, 1, 16], [1. / 32., 1., 1. / 32.]);
        let depth = self.soil.region([x0, z0, 0.], [16, 16, 1], [1. / 16.; 3]);
        let mut r = JavaRandom::new(chunk_seed(c.x_pos, c.z_pos));
        for z in 0..16 {
            for x in 0..16 {
                let i = x * 16 + z;
                let sand = sand[i] + r.next_double() * 0.2 > 0.;
                let gravel = gravel[i] + r.next_double() * 0.2 > 0.;
                let thickness = (depth[i] / 3. + 3. + r.next_double() * 0.25) as i32;
                let (mut top, mut filler) = (u16::MAX, u16::MAX);
                let mut left = -1;
                for y in (0..128).rev() {
                    if y >= 127 - r.next_int_bounded(5) as usize
                        || y <= r.next_int_bounded(5) as usize
                    {
                        put(c, x, y, z, BEDROCK);
                        continue;
                    }
                    match c.get_block(x, y, z) {
                        AIR => {
                            if top == u16::MAX {
                                top = COBBLE;
                                filler = COBBLE;
                            }
                            left = -1;
                        }
                        COBBLE if left == -1 => {
                            if thickness <= 0 {
                                top = AIR;
                                filler = COBBLE;
                            } else if (60..=65).contains(&y) {
                                (top, filler) = if sand {
                                    (SOULSAND, SOULSAND)
                                } else if gravel {
                                    (GRAVEL, COBBLE)
                                } else {
                                    (COBBLE, COBBLE)
                                };
                            }
                            if y < 64 && top == AIR {
                                top = FLUID_LAVA_STILL;
                            }
                            left = thickness;
                            let block = if y >= 63 { top } else { filler };
                            if block != u16::MAX {
                                put(c, x, y, z, block);
                            }
                        }
                        COBBLE if left > 0 => {
                            left -= 1;
                            if filler != u16::MAX {
                                put(c, x, y, z, filler);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        // The retro cave feature only cuts stone, dirt and grass.
    }
    fn islands(&self, c: &mut ChunkData, biomes: &[i8; 256], seed: i64) {
        // Each LargeFeature starts its own stream at the same origin seed.
        let mut lava_random = JavaRandom::new(super::feature_seed(seed, c.x_pos, c.z_pos));
        let mut crystal_random = lava_random.clone();
        let [lo, hi] = self.floe_height.range_2d();
        for x in 0..16 {
            for z in 0..16 {
                let biome = biomes[x * 16 + z];
                if !matches!(biome, VOLCANIC | CRYSTAL_FOREST | CRYSTAL_PLAINS | SHELF) {
                    continue;
                }
                let px = f64::from(c.x_pos.wrapping_mul(16).wrapping_add(x as i32));
                let pz = f64::from(c.z_pos.wrapping_mul(16).wrapping_add(z as i32));
                // GEN-20: lava floes and the shelf add the local fraction in float32.
                let cell = if matches!(biome, VOLCANIC | SHELF) {
                    let coordinate =
                        |chunk: i32, local: usize| f64::from(chunk as f32 + local as f32 / 16.);
                    glam::DVec2::new(coordinate(c.x_pos, x), coordinate(c.z_pos, z))
                } else {
                    glam::DVec2::new(px / 16., pz / 16.)
                };
                let (index, distance) = self.floes.cell(cell);
                let mut cell = JavaRandom::new(i64::from(index));
                let mut write = |y: i32, id: u16| {
                    if (0..256).contains(&y) {
                        let old = c.get_block(x, y as usize, z);
                        let replace = match biome {
                            VOLCANIC => old == FLUID_LAVA_STILL,
                            SHELF => old == FLUID_WATER_STILL,
                            _ => matches!(old, 823 | FLUID_WATER_STILL),
                        };
                        if old == AIR || replace {
                            put(c, x, y as usize, z, id);
                        }
                    }
                };
                if biome == SHELF {
                    for y in 76..97 + cell.next_int_bounded(5) {
                        write(y, BRIMSAND);
                    }
                } else if index % 15 != 0 && biome == VOLCANIC {
                    let gap = (self
                        .floes
                        .gaps
                        .get_value_2d(f64::from(px as f32 / 5.), f64::from(pz as f32 / 5.))
                        / 2.
                        + 0.5) as f32;
                    if distance > f64::from(0.9 + gap * 0.01) {
                        continue;
                    }
                    let height = gap * (1 + cell.next_int_bounded(3)) as f32;
                    for y in 93..((96. + (height - 2.)).ceil() as i32) {
                        let block = if lava_random.next_int_bounded(20) == 0 {
                            233
                        } else {
                            mix(&mut lava_random, NETHERRACK, COBBLE)
                        };
                        write(y, block);
                    }
                    for y in 96 + (height - 2.) as i32..(96. + (height + 1.)).ceil() as i32 {
                        write(y, BRIMSAND);
                    }
                } else if index % 15 != 0 && matches!(biome, CRYSTAL_FOREST | CRYSTAL_PLAINS) {
                    let gap = self.floes.gaps.get_value_2d(px / 15., pz / 15.) / 2. + 0.5;
                    if distance > 0.8 + gap * 0.05 {
                        continue;
                    }
                    let scale = (self
                        .floe_height
                        .get_value_2d(x as f64 / 10., z as f64 / 10.)
                        - lo)
                        / (hi - lo);
                    let height = (scale * 6.) as i32;
                    for y in 96 - height - 2..96 {
                        write(y, 802);
                    }
                    for y in 96..96 + height {
                        write(y, mix(&mut crystal_random, NETHERRACK, COBBLE));
                    }
                }
            }
        }
    }
    fn surface(&self, c: &mut ChunkData, biomes: &[i8; 256]) {
        let [x0, z0] = [c.x_pos, c.z_pos].map(|v| f64::from(v.wrapping_mul(16)));
        let a = self.beach.plane(x0, z0, 16, 1. / 32.);
        let b = self
            .beach
            .region([x0, 109.0134, z0], [16, 1, 16], [1. / 32., 1., 1. / 32.]);
        let depth = self.soil.region([x0, z0, 0.], [16, 16, 1], [1. / 16.; 3]);
        let mut r = JavaRandom::new(chunk_seed(c.x_pos, c.z_pos));
        for z in 0..16 {
            for x in 0..16 {
                let i = x * 16 + z;
                let beach_a = a[i] + r.next_double() * 0.2 > 0.;
                let beach_b = b[i] + r.next_double() * 0.2 > 0.;
                let thickness = (depth[i] / 3. + 3. + r.next_double() * 0.25) as i32;
                let biome = biomes[i];
                let defaults = match biome {
                    VOLCANIC => (BRIMSAND, BRIMSTONE),
                    SULFUR_POOLS => (BRIMSTONE, BRIMSTONE),
                    OLD_WORLD => (ASH, ASH),
                    _ => (COBBLE, COBBLE),
                };
                let (mut top, mut filler) = (u16::MAX, u16::MAX);
                let mut left = -1;
                for y in (63..256).rev() {
                    match c.get_block(x, y, z) {
                        AIR => {
                            if top == u16::MAX || filler == u16::MAX {
                                (top, filler) = defaults;
                            }
                            left = -1;
                            continue;
                        }
                        COBBLE => {}
                        _ => continue,
                    }
                    let stone = |r: &mut JavaRandom| match biome {
                        CRAG | SHELF => mix(r, NETHERRACK, COBBLE),
                        OLD_WORLD => mix(r, GLOOM, GLOOM_COBBLE),
                        VOLCANIC => BRIMSAND,
                        SULFUR_POOLS => BRIMSTONE,
                        _ => COBBLE,
                    };
                    let block = if left == -1 {
                        if thickness <= 0 {
                            top = AIR;
                            filler = match biome {
                                VOLCANIC => BRIMSAND,
                                SULFUR_POOLS => SULFUR,
                                OLD_WORLD => mix(&mut r, GLOOM, GLOOM_COBBLE),
                                _ => NETHERRACK,
                            };
                        } else if (92..=97).contains(&y) {
                            (top, filler) = if beach_a || beach_b {
                                (SOULSAND, SOULSAND)
                            } else {
                                defaults
                            };
                        } else if y <= 96 && biome == SULFUR_POOLS {
                            (top, filler) = (BRIMSAND, BRIMSTONE);
                        }
                        if top == AIR && y < 96 {
                            top = FLUID_LAVA_STILL;
                        }
                        left = thickness + 2;
                        mix_surface(&mut r, biome, if y >= 95 { top } else { filler })
                    } else {
                        let mut block = COBBLE;
                        if left > 0 {
                            block = mix_surface(&mut r, biome, filler);
                            left -= 1;
                        }
                        if left == 0 && biome == OLD_WORLD && filler == ASH {
                            left = r.next_int_bounded(8) + 2;
                            filler = SLATE;
                        }
                        if left <= 0 { stone(&mut r) } else { block }
                    };
                    if block != u16::MAX {
                        put(c, x, y, z, block);
                    }
                }
            }
        }
    }
}
fn mix(r: &mut JavaRandom, a: u16, b: u16) -> u16 {
    if r.next_int_bounded(2) == 0 { a } else { b }
}
fn mix_surface(r: &mut JavaRandom, biome: i8, id: u16) -> u16 {
    match (biome, id) {
        (CRAG | SHELF | CRYSTAL_PLAINS | CRYSTAL_FOREST, COBBLE) => mix(r, NETHERRACK, COBBLE),
        (OLD_WORLD | OLD_DESERT, GLOOM | GLOOM_COBBLE) => mix(r, GLOOM, GLOOM_COBBLE),
        _ => id,
    }
}
