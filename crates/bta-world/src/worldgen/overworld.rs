use super::{
    biomes::{self, Climate},
    caves, chunk_seed, ice, put,
};
use crate::ids::*;
use bta_core::{chunk::ChunkData, noise::ImprovedPerlinNoise as Noise, rng::JavaRandom};

pub(super) struct Stack(pub(super) Vec<Noise>);
impl Stack {
    pub(super) fn region(&self, origin: [f64; 3], size: [usize; 3], scale: [f64; 3]) -> Vec<f64> {
        let mut out = vec![0.; size.iter().product()];
        let mut frequency = 1.;
        for n in &self.0 {
            n.add_region_3d(
                &mut out,
                origin,
                size,
                scale.map(|v| v * frequency),
                1. / frequency,
            );
            frequency *= 0.5;
        }
        out
    }
    pub(super) fn plane(&self, x: f64, z: f64, n: usize, s: f64) -> Vec<f64> {
        self.region([x, z, 0.], [n, n, 1], [s, s, 1.])
    }
}
use super::WorldType;
pub(super) struct Overworld {
    kind: WorldType,
    lower: Stack,
    upper: Stack,
    main: Stack,
    beach: Stack,
    soil: Stack,
    scale: Stack,
    depth: Stack,
    rivers: [Stack; 2],
    pub(super) climate: Climate,
    classic: Option<super::classic::Classic>,
    cave_surface_biomes: [i8; 256],
    floes: ice::Floes,
}
impl Overworld {
    pub(crate) fn new(seed: i64, kind: WorldType) -> Self {
        let stack = |s, n, skip| {
            let mut octaves = Noise::gen_octaves(s, n, skip);
            if kind.uses_retro_surface() && matches!(skip, 0 | 16 | 40 | 44) {
                for octave in &mut octaves {
                    octave.legacy_noise_type = bta_core::noise::LegacyNoiseType::Alpha;
                }
            }
            if kind == WorldType::OverworldBeta173 && matches!(skip, 0 | 16 | 40 | 44) {
                for octave in &mut octaves {
                    octave.legacy_noise_type = bta_core::noise::LegacyNoiseType::Beta;
                }
            }
            Stack(octaves)
        };
        let climate = Climate::new(seed, kind);
        // CavesLargeFeature queries the surface replacement biome with chunk-local X/Z
        // as world coordinates, so all target chunks use these origin columns.
        let cave_surface_biomes = climate.fill(&mut ChunkData::default());
        Self {
            kind,
            classic: matches!(
                kind,
                WorldType::OverworldClassic | WorldType::OverworldIndev
            )
            .then(|| super::classic::Classic::new(seed, kind)),
            lower: stack(seed, 16, 0),
            upper: stack(seed, 16, 16),
            main: stack(seed, 8, 32),
            beach: stack(seed, 4, 40),
            soil: stack(seed, 4, 44),
            scale: stack(seed, 10, 48),
            depth: stack(seed, 16, 58),
            rivers: [stack(seed, 1, 0), stack(seed.wrapping_add(1), 1, 0)],
            climate,
            cave_surface_biomes,
            floes: ice::Floes::new(seed),
        }
    }
    pub(super) fn climate(&self, c: &mut ChunkData) {
        self.climate.fill(c);
    }
    pub(crate) fn fill(&self, c: &mut ChunkData, height: usize, seed: i64, seed_viewer: bool) {
        let biomes = self.climate.fill(c);
        if let Some(terrain) = &self.classic {
            terrain.fill(c);
            self.surface(c, height, &biomes);
            caves::carve(
                c,
                seed,
                if seed_viewer {
                    &[biomes::PLAINS; 256]
                } else {
                    &self.cave_surface_biomes
                },
                self.kind,
            );
            return;
        }
        let density = if self.kind == WorldType::OverworldFloating {
            self.floating_density(c, height)
        } else {
            self.density(c, height)
        };
        let sea = self.kind.ocean_y();
        let ocean = if self.kind == WorldType::OverworldHell {
            FLUID_LAVA_STILL
        } else {
            FLUID_WATER_STILL
        };
        let mut r = JavaRandom::new(chunk_seed(c.x_pos, c.z_pos));
        interpolate(c, height, &density, |_, y, _, d| {
            if self.kind != WorldType::OverworldFloating && y <= r.next_int_bounded(5) as usize {
                BEDROCK
            } else if d > 0. {
                STONE
            } else if y < sea {
                ocean
            } else {
                AIR
            }
        });
        self.surface(c, height, &biomes);
        // DisplayChunk and EmptyChunk expose the registry's initial biome,
        // whose cave replacement blocks are grass and dirt and which has no floes.
        if seed_viewer {
            caves::carve(c, seed, &[biomes::PLAINS; 256], self.kind);
        } else {
            caves::carve(c, seed, &self.cave_surface_biomes, self.kind);
            if sea >= 3
                && !matches!(
                    self.kind,
                    WorldType::OverworldHell
                        | WorldType::OverworldWoods
                        | WorldType::OverworldRetro
                        | WorldType::OverworldBeta173
                )
            {
                self.floes.apply(c, sea, &biomes);
            }
        }
    }
    fn floating_density(&self, c: &ChunkData, h: usize) -> Vec<f64> {
        let n = h / 8 + 1;
        let pos = [
            f64::from(c.x_pos.wrapping_mul(4)),
            0.,
            f64::from(c.z_pos.wrapping_mul(4)),
        ];
        let sample = |s: &Stack, scale| s.region(pos, [5, n, 5], scale);
        let low = sample(&self.lower, [171.103, 342.206, 171.103]);
        let high = sample(&self.upper, [171.103, 342.206, 171.103]);
        let main = sample(&self.main, [171.103 / 80., 342.206 / 120., 171.103 / 80.]);
        (0..25 * n)
            .map(|i| {
                let y = i % n;
                let t = ((main[i] / 10. + 1.) / 2.).clamp(0., 1.);
                let d = low[i] / 512. + (high[i] / 512. - low[i] / 512.) * t - 8.;
                let a = if y < 2 {
                    (2 - y) as f32
                } else {
                    y.saturating_sub(n - 8) as f32 / 7.
                };
                d * (1. - f64::from(a)) - 30. * f64::from(a)
            })
            .collect()
    }
    fn density(&self, c: &ChunkData, h: usize) -> Vec<f64> {
        let x = f64::from(c.x_pos.wrapping_mul(4));
        let z = f64::from(c.z_pos.wrapping_mul(4));
        let n = h / 8 + 1;
        let region = |s: &Stack, k| s.region([x, 0., z], [5, n, 5], k);
        let low = region(&self.lower, [684.412; 3]);
        let high = region(&self.upper, [684.412; 3]);
        let blend = region(&self.main, [684.412 / 80., 684.412 / 160., 684.412 / 80.]);
        let scales = self.scale.plane(x, z, 5, 1.121);
        let depths = self.depth.plane(x, z, 5, 200.);
        let rivers = self
            .rivers
            .each_ref()
            .map(|s| [0.005, 0.1, 0.5].map(|k| s.plane(x, z, 5, k)));
        let (base, low_divisor) = if self.kind == WorldType::OverworldAmplified {
            (8.5, 128.)
        } else {
            (h as f64 / 16. + 0.5, 512.)
        };
        let mut out = vec![0.; 25 * n];
        for col in 0..25 {
            let i = (col / 5 * 3 + 1) * 16 + col % 5 * 3 + 1;
            let humidity = 1. - (1. - c.humidity_map[i] * c.temperature_map[i]).powi(4);
            let mut scale = ((scales[col] + 256.) / 512. * humidity).clamp(0., 1.);
            let mut depth = depths[col] / 8000.;
            if depth < 0. {
                depth *= -0.3;
            }
            depth = depth * 3. - 2.;
            if depth < 0. {
                depth = (depth / 2.).max(-1.) / 1.4 / 2.;
                scale = 0.;
            } else {
                depth = depth.min(1.) / 8.;
            }
            let mid = base + depth * (base * 2.) / 16. * 4.;
            let [smooth, carve] = std::array::from_fn(|j| {
                let a = &rivers[j];
                let sample = (a[0][col] + 0.04 * a[1][col] + 0.004 * a[2][col]).abs();
                let radii = if j == 0 {
                    [0.006, 0.024, 0.036]
                } else {
                    [0.012, 0.018, 0.024]
                };
                radii
                    .into_iter()
                    .zip([20., 60., 60.])
                    .map(|(r, w)| (1. - sample / r).max(0.) * w)
                    .sum::<f64>()
            });
            for y in 0..n {
                let i = col * n + y;
                let t = ((blend[i] / 10. + 1.) / 2.).clamp(0., 1.);
                let mut offset = (y as f64 - mid) * 12. / (scale + 0.5);
                if offset < 0. {
                    offset *= 4.;
                }
                let mut d =
                    low[i] / low_divisor + (high[i] / 512. - low[i] / low_divisor) * t - offset;
                if y > n - 4 {
                    let a = ((y - (n - 4)) as f32 / 3.) as f64;
                    d = d * (1. - a) - 10. * a;
                }
                let factor = if y < n / 2 {
                    (y as f64 / (n as f64 / 2.)).powi(2)
                } else {
                    1.
                };
                out[i] = if matches!(
                    self.kind,
                    WorldType::OverworldRetro | WorldType::OverworldBeta173
                ) {
                    d
                } else {
                    d - smooth * factor - carve * (1. - y.abs_diff(n / 2) as f64 / 2.).max(0.)
                };
            }
        }
        out
    }
    fn surface(&self, c: &mut ChunkData, height: usize, biomes: &[i8; 256]) {
        let [ox, oz] = [c.x_pos, c.z_pos].map(|v| f64::from(v.wrapping_mul(16)));
        let sand = self.beach.plane(ox, oz, 16, 1. / 32.);
        let gravel = self
            .beach
            .region([ox, 109.0134, oz], [16, 1, 16], [1. / 32., 1., 1. / 32.]);
        let soil = self.soil.plane(ox, oz, 16, 1. / 16.);
        let layers = [&self.soil, &self.main, &self.beach].map(|s| s.plane(ox, oz, 16, 1. / 8.));
        let mut r = JavaRandom::new(chunk_seed(c.x_pos, c.z_pos));
        let sea = self.kind.ocean_y() as i32;
        for z in 0..16 {
            for x in 0..16 {
                let i = x * 16 + z;
                let biome = biomes[i];
                let muddy = matches!(
                    biome,
                    biomes::SWAMPLAND | biomes::CAATINGA | biomes::CAATINGA_PLAINS
                );
                let sandy = sand[i] + r.next_double() * 0.2 > 0.;
                let stony = gravel[i] + r.next_double() * 0.2 > 3.;
                let thickness = (soil[i] / 3. + 3. + r.next_double() * 0.25) as i32;
                let [basalt, granite, limestone] = if self.kind.uses_retro_surface()
                    || self.kind == WorldType::OverworldBeta173
                {
                    [false; 3]
                } else {
                    std::array::from_fn(|j| layers[j][i] + r.next_double() * 0.2 > [0., 2., 3.][j])
                };
                // BTA samples the layer thickness along a diagonal, independently of the layer mask.
                let [b, g, l] =
                    if self.kind.uses_retro_surface() || self.kind == WorldType::OverworldBeta173 {
                        [0; 3]
                    } else {
                        layers
                            .each_ref()
                            .map(|v| (v[x + z] + r.next_double() * 0.5) as i32)
                    };
                let defaults = biomes::surface(biome);
                // GEN-19: the materials stay unset until the column has passed some air, and
                // Java ignores writes of unset materials.
                const UNSET: u16 = u16::MAX;
                let (mut top, mut fill) = (UNSET, UNSET);
                let mut left = -1;
                for y in (0..height as i32).rev() {
                    let id = c.get_block(x, y as usize, z);
                    if id == AIR {
                        if top == UNSET || fill == UNSET {
                            (top, fill) = defaults;
                        }
                        left = -1;
                        continue;
                    }
                    if id != STONE {
                        continue;
                    }
                    let block = if left == -1 {
                        if thickness <= 0 {
                            top = AIR;
                            fill = STONE;
                        } else if (sea - 4..=sea + 1).contains(&y) {
                            (top, fill) = if muddy {
                                (MUD, MUD)
                            } else if stony {
                                (AIR, GRAVEL)
                            } else if sandy {
                                (SAND, SAND)
                            } else {
                                defaults
                            };
                        } else if y <= sea && muddy {
                            top = MUD;
                            fill = MUD;
                        }
                        if y < sea && top == AIR {
                            top = if self.kind == WorldType::OverworldHell {
                                FLUID_LAVA_STILL
                            } else {
                                FLUID_WATER_STILL
                            };
                        }
                        left = thickness;
                        if y >= sea - 1 { top } else { fill }
                    } else if left > 0 {
                        left -= 1;
                        let current = fill;
                        if left == 0 {
                            if self.kind == WorldType::OverworldBeta173 && fill == SAND {
                                left = r.next_int_bounded(4);
                                fill = SANDSTONE;
                            } else if biome == biomes::DESERT && fill == SAND {
                                left = r.next_int_bounded(8) + 2;
                                fill = SANDSTONE;
                            } else if biome == biomes::GLACIER && fill == BLOCK_SNOW {
                                left = r.next_int_bounded(8) + 14;
                                fill = PERMAFROST;
                            }
                        }
                        current
                    } else if self.kind.uses_retro_surface()
                        || self.kind == WorldType::OverworldBeta173
                    {
                        STONE
                    } else {
                        // The comparisons consume random numbers even when the corresponding layer is disabled.
                        if y >= b - r.next_int_bounded(3)
                            && y <= 30 + b - r.next_int_bounded(3)
                            && basalt
                        {
                            BASALT
                        } else if biome == biomes::GLACIER
                            && y >= 56 + g / 4 - r.next_int_bounded(3)
                            || biome == biomes::TUNDRA
                                && y >= 56 + g / 4 - r.next_int_bounded(3)
                                && y <= 92 + g / 8 - r.next_int_bounded(3)
                        {
                            PERMAFROST
                        } else if y >= 64 + g - r.next_int_bounded(3)
                            && y <= 128 + g - r.next_int_bounded(3)
                            && granite
                        {
                            GRANITE
                        } else if y >= 64 + l - r.next_int_bounded(3)
                            && y <= 128 + l - r.next_int_bounded(3)
                            && limestone
                        {
                            LIMESTONE
                        } else {
                            STONE
                        }
                    };
                    if block != UNSET {
                        put(c, x, y as usize, z, block);
                    }
                }
            }
        }
    }
}
pub(super) fn interpolate(
    c: &mut ChunkData,
    h: usize,
    d: &[f64],
    mut block: impl FnMut(usize, usize, usize, f64) -> u16,
) {
    let n = h / 8 + 1;
    for bx in 0..4 {
        for bz in 0..4 {
            for by in 0..n - 1 {
                let corners =
                    std::array::from_fn::<_, 4, _>(|i| ((bx + i / 2) * 5 + bz + i % 2) * n + by);
                let mut a = corners.map(|i| d[i]);
                let dy = corners.map(|i| (d[i + 1] - d[i]) / 8.);
                for ly in 0..8 {
                    let y = by * 8 + ly;
                    let dx = [(a[2] - a[0]) / 4., (a[3] - a[1]) / 4.];
                    let mut line = [a[0], a[1]];
                    for lx in 0..4 {
                        let dz = (line[1] - line[0]) / 4.;
                        let mut density = line[0];
                        for lz in 0..4 {
                            let x = bx * 4 + lx;
                            let z = bz * 4 + lz;
                            put(c, x, y, z, block(x, y, z, density));
                            density += dz;
                        }
                        line[0] += dx[0];
                        line[1] += dx[1];
                    }
                    for i in 0..4 {
                        a[i] += dy[i];
                    }
                }
            }
        }
    }
}
