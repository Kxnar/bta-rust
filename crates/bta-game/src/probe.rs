//! `bta-rust probe`: the Rust side of `tools/parity/run_parity.py`.
//!
//! Every subcommand prints one JSON object on stdout whose fields match
//! `tools/parity/java/BtaOracle.java`. The runner compares objects field by field and
//! array position by array position, so names, nesting and numeric values must agree.
//! Key order is irrelevant. Values that Java holds as `float` are widened to `f64`
//! before serialization, exactly as the oracle does.

use anyhow::{Context, Result, bail, ensure};
use bta_core::{
    chunk::ChunkData,
    noise::{FractalNoise2D, ImprovedPerlinNoise, SimplexNoise},
    region::RegionFile,
    rng::JavaRandom,
};
use bta_world::{WorldGenerator, WorldType, ids, lighting::LightmapHelper};
use clap::Subcommand;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const SIDE: usize = 16;
const HEIGHT: usize = 256;
/// `ChunkSection.getBlockId` strips the upper two bits in BTA 8.0.1.
const BLOCK_ID_MASK: u16 = 0x3fff;

/// Positional arguments mirror the Java oracle's `main`, one-to-one.
#[derive(Debug, Clone, Subcommand)]
pub enum ProbeCommand {
    /// `seed` and `samples` from a single java.util.Random.
    Rng {
        #[arg(allow_hyphen_values = true)]
        seed: i64,
        count: i32,
    },
    /// Perlin/Simplex fractal samples plus Overworld climate values.
    Noise {
        #[arg(allow_hyphen_values = true)]
        seed: i64,
    },
    /// Base terrain generation (no decoration) for one chunk.
    ChunkGen {
        /// `overworld.default`, `overworld.extended` or `flat`.
        world_type: String,
        #[arg(allow_hyphen_values = true)]
        seed: i64,
        #[arg(allow_hyphen_values = true)]
        cx: i32,
        #[arg(allow_hyphen_values = true)]
        cz: i32,
    },
    /// Gray or colorized 16x16 lightmap.
    Lightmap {
        sky_darken: i32,
        ambient: f32,
        #[arg(allow_hyphen_values = true)]
        gamma: f32,
        /// `true` or `false`.
        colorized: String,
    },
    /// Read one chunk from a McRegion file (opened read-only).
    ChunkRead {
        mcr_path: PathBuf,
        #[arg(allow_hyphen_values = true)]
        cx: i32,
        #[arg(allow_hyphen_values = true)]
        cz: i32,
    },
}

/// Evaluate a probe command to the JSON value the oracle would print.
pub fn evaluate(cmd: &ProbeCommand) -> Result<Value> {
    match cmd {
        ProbeCommand::Rng { seed, count } => rng(*seed, *count),
        ProbeCommand::Noise { seed } => Ok(noise(*seed)),
        ProbeCommand::ChunkGen {
            world_type,
            seed,
            cx,
            cz,
        } => chunk_gen(world_type, *seed, *cx, *cz),
        ProbeCommand::Lightmap {
            sky_darken,
            ambient,
            gamma,
            colorized,
        } => {
            let colorized = match colorized.as_str() {
                "true" => true,
                "false" => false,
                _ => bail!("colorized must be true or false"),
            };
            lightmap(*sky_darken, *ambient, *gamma, colorized)
        }
        ProbeCommand::ChunkRead { mcr_path, cx, cz } => chunk_read(mcr_path, *cx, *cz),
    }
}

/// Print the probe result as one compact JSON line, as Gson does.
pub fn run(cmd: &ProbeCommand) -> Result<()> {
    let value = evaluate(cmd)?;
    println!("{}", serde_json::to_string(&value)?);
    Ok(())
}

pub fn rng(seed: i64, count: i32) -> Result<Value> {
    ensure!(count >= 0, "RNG sample count must be nonnegative");
    let mut r = JavaRandom::new(seed);
    let samples: Vec<Value> = (0..count)
        .map(|_| {
            // Evaluate in the oracle's order: nextInt, nextInt(256), nextLong, nextDouble, nextFloat.
            let next_int = r.next_int();
            let next_int256 = r.next_int_bounded(256);
            let next_long = r.next_long();
            let next_double = r.next_double();
            let next_float = f64::from(r.next_float());
            json!({
                "nextInt": next_int,
                "nextInt256": next_int256,
                "nextLong": next_long,
                "nextDouble": next_double,
                "nextFloat": next_float,
            })
        })
        .collect();
    Ok(json!({ "seed": seed, "samples": samples }))
}

/// `FractalNoise3D.getValue`: frequency scales by lacunarity and amplitude by persistence.
fn fractal_3d(octaves: &[ImprovedPerlinNoise], x: f64, y: f64, z: f64) -> f64 {
    // FractalNoise2D's constructor defaults, inherited by FractalNoise3D.
    let (lacunarity, persistence) = (0.5, 2.0);
    let (mut sum, mut freq, mut amp) = (0.0, 1.0, 1.0);
    for n in octaves {
        sum += n.get_value_3d(x * freq, y * freq, z * freq) * amp;
        freq *= lacunarity;
        amp *= persistence;
    }
    sum
}

/// `BiomeProviderOverworld` point queries (`getTemperatures(null, x, z, 1, 1)[0]` etc.).
pub struct OverworldClimate {
    temperature: FractalNoise2D<SimplexNoise>,
    humidity: FractalNoise2D<SimplexNoise>,
    variety: FractalNoise2D<SimplexNoise>,
    fuzz: FractalNoise2D<SimplexNoise>,
}

impl OverworldClimate {
    pub fn new(seed: i64) -> Self {
        let field = |mult: i64, n: usize, lacunarity: f64| {
            let mut f =
                FractalNoise2D::new(SimplexNoise::gen_octaves(seed.wrapping_mul(mult), n, 0));
            f.lacunarity = lacunarity;
            f
        };
        Self {
            temperature: field(9871, 4, 0.25),
            humidity: field(39811, 4, 0.3),
            variety: field(1, 4, 0.3),
            fuzz: field(543321, 2, 1.0),
        }
    }
    fn sample(field: &FractalNoise2D<SimplexNoise>, x: i32, z: i32, scale: f64) -> f64 {
        let mut out = [0.0];
        field.add_region_2d(
            &mut out,
            [f64::from(x), f64::from(z)],
            [1, 1],
            [scale, scale],
            1.0,
        );
        out[0]
    }
    fn mix(
        &self,
        field: &FractalNoise2D<SimplexNoise>,
        scale: f64,
        center: f64,
        noise: f64,
        x: i32,
        z: i32,
    ) -> f64 {
        let base = Self::sample(field, x, z, scale);
        let fuzz = Self::sample(&self.fuzz, x, z, 0.25) * 1.1 + 0.5;
        let v = (base * 0.15 + center) * (1.0 - noise) + fuzz * noise;
        // Java's `if (v < 0) v = 0; if (v > 1) v = 1;` (NaN passes through either way).
        v.clamp(0.0, 1.0)
    }
    pub fn temperature(&self, x: i32, z: i32) -> f64 {
        self.mix(&self.temperature, 0.0125, 0.7, 0.01, x, z)
    }
    pub fn humidity(&self, x: i32, z: i32) -> f64 {
        self.mix(&self.humidity, 0.025, 0.5, 0.01, x, z)
    }
    pub fn variety(&self, x: i32, z: i32) -> f64 {
        self.mix(&self.variety, 0.25, 0.5, 0.0, x, z)
    }
}

pub fn noise(seed: i64) -> Value {
    let climate = OverworldClimate::new(seed);
    let perlin16 = ImprovedPerlinNoise::gen_octaves(seed, 16, 0);
    let perlin8 = ImprovedPerlinNoise::gen_octaves(seed, 8, 32);
    let perlin4 = ImprovedPerlinNoise::gen_octaves(seed, 4, 40);
    let simplex = SimplexNoise::gen_octaves(seed, 1, 0).remove(0);
    let samples: Vec<Value> = [[0, 0, 0], [1, 7, 13], [-1, 20, -13], [12345, 64, -6789]]
        .into_iter()
        .map(|[x, y, z]| {
            let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
            json!({
                "x": x,
                "y": y,
                "z": z,
                "perlin_16_0": fractal_3d(&perlin16, fx, fy, fz),
                "perlin_8_32": fractal_3d(&perlin8, fx, fy, fz),
                "perlin_4_40": fractal_3d(&perlin4, fx, fy, fz),
                "simplex": simplex.get_value_2d(fx, fz),
                "temperature": climate.temperature(x, z),
                "humidity": climate.humidity(x, z),
                "variety": climate.variety(x, z),
            })
        })
        .collect();
    json!({ "seed": seed, "samples": samples })
}

fn masked(c: &ChunkData, x: usize, y: usize, z: usize) -> u16 {
    c.get_block(x, y, z) & BLOCK_ID_MASK
}

fn column(c: &ChunkData, x: usize, z: usize, height: usize) -> Vec<u16> {
    (0..height).map(|y| masked(c, x, y, z)).collect()
}

pub fn chunk_gen(world_type: &str, seed: i64, cx: i32, cz: i32) -> Result<Value> {
    let kind = match world_type {
        "overworld.default" => WorldType::OverworldDefault,
        "overworld.extended" => WorldType::OverworldExtended,
        "flat" => WorldType::Flat,
        other => bail!("Unsupported world type: {other}"),
    };
    let chunk = WorldGenerator::new(seed, kind).generate(cx, cz);

    // Section order, local x fastest, then z, then y; absent sections are air.
    let mut bytes = Vec::with_capacity(2 * SIDE * SIDE * HEIGHT);
    let mut counts = vec![0u32; usize::from(BLOCK_ID_MASK) + 1];
    for section in &chunk.sections {
        match section {
            Some(s) => {
                for &packed in s.blocks.iter() {
                    let id = packed & BLOCK_ID_MASK;
                    bytes.extend_from_slice(&id.to_le_bytes());
                    counts[usize::from(id)] += 1;
                }
            }
            None => {
                bytes.resize(bytes.len() + 2 * 4096, 0);
                counts[0] += 4096;
            }
        }
    }
    let count = |id: u16| counts[usize::from(id)];

    let mut columns = Map::new();
    for (x, z) in [(0, 0), (7, 7), (15, 15), (3, 12)] {
        columns.insert(format!("{x},{z}"), json!(column(&chunk, x, z, HEIGHT)));
    }
    let mut biomes = Map::new();
    for v in [0usize, 8, 15] {
        let surface_y = (i32::from(chunk.height_at(v, v)) - 1).max(0) as usize;
        let biome = chunk.sections[surface_y / 16]
            .as_ref()
            .map_or(-1, |s| s.get_biome(v, surface_y % 16, v));
        let key = chunk
            .biome_key(biome.into())
            .with_context(|| format!("biome id {biome} missing from chunk registry"))?;
        biomes.insert(format!("{v},{v}"), json!(key));
    }

    Ok(json!({
        "cx": cx,
        "cz": cz,
        "world_type": world_type,
        "seed": seed,
        "height_map": chunk.height_map.to_vec(),
        "sample_columns": columns,
        "biomes_sample": biomes,
        "temperature_map": chunk.temperature_map[..SIDE].to_vec(),
        "humidity_map": chunk.humidity_map[..SIDE].to_vec(),
        "non_air_count": (SIDE * SIDE * HEIGHT) as u32 - count(ids::AIR),
        "water_count": count(ids::FLUID_WATER_FLOWING) + count(ids::FLUID_WATER_STILL),
        "bedrock_count": count(ids::BEDROCK),
        "stone_count": count(ids::STONE),
        "dirt_count": count(ids::DIRT),
        "grass_count": count(ids::GRASS),
        "blocks_sha256": hex(&Sha256::digest(&bytes)),
    }))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn lightmap(sky_darken: i32, ambient: f32, gamma: f32, colorized: bool) -> Result<Value> {
    ensure!(
        (0..=15).contains(&sky_darken)
            && ambient.is_finite()
            && gamma.is_finite()
            && (0.0..=1.0).contains(&ambient),
        "Expected sky darken 0..15, ambient 0..1, and finite gamma"
    );
    let map = if colorized {
        LightmapHelper::generate_colorized_lightmap(ambient, gamma)
    } else {
        LightmapHelper::generate_gray_lightmap(sky_darken as u8, gamma)
    };
    // Texture order: block light varies fastest, so index = 16 * sky + block.
    let rgb: Vec<Vec<[u8; 3]>> = (0..SIDE)
        .map(|sky| {
            (0..SIDE)
                .map(|block| {
                    let [r, g, b, _] = map[sky * SIDE + block];
                    [r, g, b]
                })
                .collect()
        })
        .collect();
    Ok(json!({
        "sky_darken": sky_darken,
        "ambient": f64::from(ambient),
        "gamma": f64::from(gamma),
        "colorized": colorized,
        "rgb": rgb,
    }))
}

pub fn chunk_read(path: &Path, cx: i32, cz: i32) -> Result<Value> {
    // Read-only: never rewrite the caller's region file (BTA's RegionFile opens it rw).
    let mut region = RegionFile::open_readonly(path)
        .with_context(|| format!("opening region {}", path.display()))?;
    let (_, root) = region.read_chunk_nbt(cx, cz).map_err(|e| {
        anyhow::anyhow!("Chunk ({cx}, {cz}) is missing from {}: {e}", path.display())
    })?;
    let chunk = ChunkData::from_nbt(&root)?;
    ensure!(
        (chunk.x_pos, chunk.z_pos) == (cx, cz),
        "Chunk coordinates in {} are ({}, {}), expected ({cx}, {cz})",
        path.display(),
        chunk.x_pos,
        chunk.z_pos
    );
    let non_air: usize = chunk
        .sections
        .iter()
        .flatten()
        .map(|s| s.blocks.iter().filter(|&&b| b & BLOCK_ID_MASK != 0).count())
        .sum();
    // Java reports the registry as ID -> key (a TreeMap<Integer, String>).
    let mut by_id: Vec<(i32, &str)> = chunk
        .biome_registry
        .iter()
        .map(|(k, &v)| (v, k.as_str()))
        .collect();
    by_id.sort_unstable();
    let registry: Map<String, Value> = by_id
        .into_iter()
        .map(|(id, key)| (id.to_string(), json!(key)))
        .collect();
    Ok(json!({
        "cx": cx,
        "cz": cz,
        "version": chunk.version,
        "height_map": chunk.height_map[..SIDE].to_vec(),
        "blocks_0_0": column(&chunk, 0, 0, SIDE),
        "biome_registry": registry,
        "non_air_count": non_air,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_matches_known_java_values() {
        // java.util.Random(0): nextInt() = -1155484576, then nextInt(256) = 212.
        let v = rng(0, 1).unwrap();
        let s = &v["samples"][0];
        assert_eq!(s["nextInt"], -1155484576);
        assert_eq!(s["nextInt256"], 212);
        assert_eq!(s["nextLong"], 4437113781045784766i64);
        assert_eq!(s["nextDouble"], 0.6374174253501083);
        assert_eq!(s["nextFloat"], 0.5504369735717773);
    }

    #[test]
    fn noise_climate_matches_chunk_climate() {
        // The point query at the chunk origin equals the first chunk temperature sample.
        let v = noise(0);
        let t = v["samples"][0]["temperature"].as_f64().unwrap();
        let chunk = WorldGenerator::new(0, WorldType::OverworldDefault).generate(0, 0);
        assert_eq!(t, chunk.temperature_map[0]);
        assert_eq!(t, 0.7148452079171779);
    }

    #[test]
    fn flat_chunk_is_layered() {
        let v = chunk_gen("flat", 0, 0, 0).unwrap();
        assert_eq!(v["bedrock_count"], 256);
        assert_eq!(v["grass_count"], 256);
        assert_eq!(v["non_air_count"], 1792);
        assert_eq!(
            v["blocks_sha256"],
            "c7f4bd4ef49e93d8af1dd66fb7f5354d65274aefff2ce17c754f4c4a90003382"
        );
    }
}
