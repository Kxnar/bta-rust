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
pub(crate) enum ProbeCommand {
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
    /// Base terrain in the seed viewer's blank-neighbor provider.
    ChunkGen(ChunkArgs),
    /// Base terrain from the regular world provider.
    ChunkGenReal(ChunkArgs),
    /// Terrain after all four overlapping owners have populated it.
    ChunkDecorated(ChunkArgs),
    /// Record actual streamed chunk insertion order and populated interior blocks for the Java differential.
    LoadedRegion {
        #[command(flatten)]
        chunk: ChunkArgs,
        #[arg(value_parser = clap::value_parser!(u32).range(2..=12))]
        radius: u32,
        dump: PathBuf,
    },
    /// World type, climate and sky at a camera position.
    Atmosphere {
        world_type: String,
        #[arg(allow_hyphen_values = true)]
        seed: i64,
        #[arg(allow_hyphen_values = true)]
        time: i64,
        #[arg(allow_hyphen_values = true)]
        x: f64,
        #[arg(allow_hyphen_values = true)]
        y: f64,
        #[arg(allow_hyphen_values = true)]
        z: f64,
    },
    /// Sample a scripted scenario at its screenshot checkpoints without a GPU.
    Replay { scenario: PathBuf, watch: PathBuf },
    /// Counts and keys in the installed prepared registry.
    RegistrySummary,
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

#[derive(Debug, Clone, clap::Args)]
pub(crate) struct ChunkArgs {
    world_type: String,
    #[arg(allow_hyphen_values = true)]
    seed: i64,
    #[arg(allow_hyphen_values = true)]
    cx: i32,
    #[arg(allow_hyphen_values = true)]
    cz: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChunkStage {
    SeedViewer,
    Base,
    Decorated,
}

/// Evaluate a probe command to the JSON value the oracle would print.
pub(crate) fn evaluate(cmd: &ProbeCommand) -> Result<Value> {
    match cmd {
        ProbeCommand::Rng { seed, count } => rng(*seed, *count),
        ProbeCommand::Noise { seed } => Ok(noise(*seed)),
        ProbeCommand::ChunkGen(args) => chunk_gen(&args.world_type, args.seed, args.cx, args.cz),
        ProbeCommand::ChunkGenReal(args) => chunk_report(
            &args.world_type,
            args.seed,
            args.cx,
            args.cz,
            ChunkStage::Base,
        ),
        ProbeCommand::ChunkDecorated(args) => chunk_report(
            &args.world_type,
            args.seed,
            args.cx,
            args.cz,
            ChunkStage::Decorated,
        ),
        ProbeCommand::LoadedRegion {
            chunk,
            radius,
            dump,
        } => loaded_region(chunk, *radius, dump),
        ProbeCommand::Replay { scenario, watch } => replay(scenario, watch),
        ProbeCommand::RegistrySummary => registry_summary(),
        ProbeCommand::Atmosphere {
            world_type,
            seed,
            time,
            x,
            y,
            z,
        } => atmosphere(world_type, *seed, *time, [*x, *y, *z]),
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

fn loaded_region(args: &ChunkArgs, radius: u32, dump: &Path) -> Result<Value> {
    use bta_world::{ChunkPos, Sim, World};
    use std::io::{BufWriter, Write};
    // Sim initialization loads a spawn chunk. Start the streaming trace with a
    // fresh generator so Java receives every insertion, including the origin.
    let mut sim = Sim::new(World::new(args.seed, bta_world::WorldType::Empty))?;
    sim.world = World::new(args.seed, args.world_type.parse()?);
    sim.player.position.x = f64::from(args.cx) * 16. + 0.5;
    sim.player.position.z = f64::from(args.cz) * 16. + 0.5;
    let mut order = Vec::new();
    let mut streamer = crate::streaming::ChunkStreamer::new(&sim.world, None, 1)?;
    streamer.flush_recording(&mut sim, radius, |p| order.push([p.x, p.z]))?;
    let mut output = BufWriter::new(std::fs::File::create(dump)?);
    let interior = radius as i32 - 2;
    for cz in args.cz - interior..=args.cz + interior {
        for cx in args.cx - interior..=args.cx + interior {
            let c = sim
                .world
                .chunk_data(ChunkPos { x: cx, z: cz })
                .context("missing streamed chunk")?;
            ensure!(c.terrain_populated, "unpopulated interior chunk {cx},{cz}");
            for y in 0..HEIGHT {
                for z in 0..SIDE {
                    for x in 0..SIDE {
                        let id = c.get_block(x, y, z) & BLOCK_ID_MASK;
                        output.write_all(&id.to_le_bytes())?;
                        let meta = c.sections[y / 16]
                            .as_ref()
                            .map_or(0, |s| s.get_meta(x, y % 16, z));
                        output.write_all(&[meta])?;
                    }
                }
            }
        }
    }
    output.flush()?;
    Ok(json!({"order": order}))
}

fn replay(path: &Path, watch: &Path) -> Result<Value> {
    use crate::scenario::{Scenario, run_scenario};
    use bta_world::BlockPos;
    let scenario = Scenario::load(path)?;
    let watch: Vec<[i32; 3]> = serde_json::from_slice(&std::fs::read(watch)?)?;
    let assets = crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())?
        .context("replay requires prepared BTA assets")?;
    let mut frames = Vec::new();
    run_scenario(&scenario, Some(&assets), &mut |request| {
        let sim = &request.sim;
        let blocks: Vec<_> = watch
            .iter()
            .map(|&[x, y, z]| {
                let pos = BlockPos { x, y, z };
                ensure!(sim.world.contains(pos), "unloaded replay watch at {pos:?}");
                let light = sim.world.packed_light(pos);
                Ok(json!([
                    sim.world.block(pos),
                    sim.world.meta(pos),
                    light >> 4,
                    light & 15
                ]))
            })
            .collect::<Result<_>>()?;
        let target = sim
            .target()
            .map(|hit| json!([hit.pos.x, hit.pos.y, hit.pos.z, hit.face as u8]));
        frames.push(json!({
            "tick": sim.ticks, "phase": request.name,
            "position": sim.player.position.to_array(), "velocity": sim.player.velocity.to_array(),
            "grounded": sim.player.grounded, "target": target, "slot": sim.inventory.selected,
            "stack": sim.inventory.held().map(|s| [i32::from(s.id), i32::from(s.count), i32::from(s.meta)]),
            "blocks": blocks
        }));
        Ok(false)
    })?;
    Ok(json!({"frames": frames, "jar_sha256": assets.manifest.jar_sha256}))
}

/// Print the probe result as one compact JSON line, as Gson does.
pub(crate) fn run(cmd: &ProbeCommand) -> Result<()> {
    let value = evaluate(cmd)?;
    println!("{}", serde_json::to_string(&value)?);
    Ok(())
}

pub(crate) fn rng(seed: i64, count: i32) -> Result<Value> {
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
pub(crate) struct OverworldClimate {
    temperature: FractalNoise2D<SimplexNoise>,
    humidity: FractalNoise2D<SimplexNoise>,
    variety: FractalNoise2D<SimplexNoise>,
    fuzz: FractalNoise2D<SimplexNoise>,
}

impl OverworldClimate {
    pub(crate) fn new(seed: i64) -> Self {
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
    pub(crate) fn temperature(&self, x: i32, z: i32) -> f64 {
        self.mix(&self.temperature, 0.0125, 0.7, 0.01, x, z)
    }
    pub(crate) fn humidity(&self, x: i32, z: i32) -> f64 {
        self.mix(&self.humidity, 0.025, 0.5, 0.01, x, z)
    }
    pub(crate) fn variety(&self, x: i32, z: i32) -> f64 {
        self.mix(&self.variety, 0.25, 0.5, 0.0, x, z)
    }
}

pub(crate) fn noise(seed: i64) -> Value {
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

pub(crate) fn chunk_gen(world_type: &str, seed: i64, cx: i32, cz: i32) -> Result<Value> {
    chunk_report(world_type, seed, cx, cz, ChunkStage::SeedViewer)
}

fn chunk_report(world_type: &str, seed: i64, cx: i32, cz: i32, stage: ChunkStage) -> Result<Value> {
    let g = WorldGenerator::new(seed, world_type.parse()?);
    let mut chunk = if stage == ChunkStage::SeedViewer {
        g.generate_seed_viewer(cx, cz)
    } else {
        g.generate(cx, cz)
    };
    if stage == ChunkStage::Decorated {
        g.decorate(&mut chunk);
    }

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

    let mut report = json!({
        "cx": cx, "cz": cz, "world_type": world_type, "seed": seed,
        "height_map": chunk.height_map.to_vec(),
        "non_air_count": (SIDE * SIDE * HEIGHT) as u32 - count(ids::AIR),
        "water_count": count(ids::FLUID_WATER_FLOWING) + count(ids::FLUID_WATER_STILL),
        "bedrock_count": count(ids::BEDROCK), "stone_count": count(ids::STONE),
        "dirt_count": count(ids::DIRT), "grass_count": count(ids::GRASS),
        "blocks_sha256": hex(&Sha256::digest(&bytes)),
    });
    if stage == ChunkStage::Decorated {
        decorated_fields(&mut report, &chunk, &counts)?;
        return Ok(report);
    }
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

    report["sample_columns"] = json!(columns);
    report["biomes_sample"] = json!(biomes);
    report["temperature_map"] = json!(chunk.temperature_map[..SIDE]);
    report["humidity_map"] = json!(chunk.humidity_map[..SIDE]);
    Ok(report)
}

fn decorated_fields(report: &mut Value, chunk: &ChunkData, counts: &[u32]) -> Result<()> {
    let count = |id: u16| counts[usize::from(id)];
    let reg = registry()?;
    let predicates = [
        ("logs", "log."),
        ("leaves", "leaves."),
        ("sugarcane", "sugarcane"),
        ("flowers", "flower."),
        ("tallgrass", "tallgrass"),
        ("tallgrass", "spinifex"),
        ("tallgrass", "fern"),
        ("mushrooms", "mushroom."),
        ("cacti", "cactus"),
        ("pumpkins", "pumpkin"),
        ("coal_ore", "ore.coal."),
        ("iron_ore", "ore.iron."),
        ("gold_ore", "ore.gold."),
        ("redstone_ore", "ore.redstone."),
        ("diamond_ore", "ore.diamond."),
        ("lapis_ore", "ore.lapis."),
        ("nether_ore", "ore.nethercoal"),
        ("chests", "chest."),
        ("spawners", "mobspawner"),
        ("mossy_cobble", "cobble."),
        ("cobble", "cobble."),
        ("ice", ".permaice"),
        ("snow_layer", "layer.snow"),
    ];
    let mut features = std::collections::BTreeMap::new();
    for (name, _) in predicates {
        features.insert(name, 0u32);
    }
    for name in ["clay", "sand", "gravel"] {
        features.insert(name, 0);
    }
    let mut logs = vec![false; counts.len()];
    let mut canes = logs.clone();
    for b in &reg.blocks {
        let key = &b.translation_key;
        let id = usize::from(b.id);
        logs[id] = key.contains("log.");
        canes[id] = key.contains("sugarcane");
        if let Some(name) = predicates
            .iter()
            .find(|(name, p)| key.contains(p) && (*name != "mossy_cobble" || key.contains("mossy")))
            .map(|(k, _)| *k)
            .or_else(|| {
                [
                    ("ice", ".ice"),
                    ("clay", ".clay"),
                    ("sand", ".sand"),
                    ("gravel", ".gravel"),
                ]
                .into_iter()
                .find(|(_, p)| key.ends_with(p))
                .map(|(k, _)| k)
            })
        {
            *features.get_mut(name).unwrap() += counts[id];
        }
    }
    let mut log_columns = vec![];
    let mut cane_columns = vec![];
    for x in 0..SIDE {
        for z in 0..SIDE {
            let mut log = None;
            let mut cane = None;
            for y in 0..HEIGHT {
                let id = usize::from(masked(chunk, x, y, z));
                if logs[id] {
                    log.get_or_insert([x, z, y, y, id])[3] = y;
                }
                if canes[id] {
                    cane.get_or_insert([x, z, y, 0])[3] += 1;
                }
            }
            log_columns.extend(log);
            cane_columns.extend(cane);
        }
    }
    let mut meta = Sha256::new();
    for section in &chunk.sections {
        meta.update(section.as_ref().map_or(&[0; 4096], |section| &section.data));
    }
    for (key, name) in [
        ("netherrack_count", "tile.netherrack"),
        ("soul_sand_count", "tile.soulsand"),
        ("glowstone_count", "tile.glowstone"),
    ] {
        let id = reg
            .blocks
            .iter()
            .find(|b| b.translation_key == name)
            .with_context(|| format!("Missing block {name}"))?
            .id;
        report[key] = json!(count(id));
    }
    report["lava_count"] = json!(count(ids::FLUID_LAVA_FLOWING) + count(ids::FLUID_LAVA_STILL));
    report["feature_counts"] = json!(features);
    report["log_columns"] = json!(log_columns);
    report["sugarcane_columns"] = json!(cane_columns);
    report["tile_entity_count"] = json!(chunk.tile_entities.len());
    report["meta_sha256"] = json!(hex(&meta.finalize()));
    Ok(())
}

fn registry() -> Result<bta_core::registry::RegistryBundle> {
    use bta_assets::paths;
    let dir = paths::current_cache_dir(&paths::version_root())
        .context("Run bta-rust prepare to create the local 8.0.1 registry")?;
    bta_assets::read_bin(&dir.join(paths::REGISTRY_BIN))
}

fn registry_summary() -> Result<Value> {
    let r = registry()?;
    let sorted = |mut keys: Vec<String>| {
        keys.sort();
        keys
    };
    let biomes = sorted(r.biomes.iter().map(|b| b.registry_key.clone()).collect());
    let achievements = sorted(r.achievements.iter().map(|a| a.id.clone()).collect());
    let entities = sorted(r.entities.iter().map(|e| e.key.clone()).collect());
    let weathers = [
        "clear",
        "rain",
        "snow",
        "storm",
        "fog",
        "hell.clear",
        "woods.clear",
        "winter.snow",
        "rain.blood",
    ]
    .map(|key| format!("weather.overworld.{key}"));
    let mut types = Map::new();
    for t in &r.world_types {
        let kind = t.key.parse::<WorldType>().ok();
        let info = json!({
            "language_key": t.translation_key,
            "ocean_y": t.ocean_y,
            "has_floor": kind.is_some_and(WorldType::has_floor),
            "has_ceiling": kind.is_some_and(WorldType::has_ceiling),
            "day_night_ticks": if t.key == "minecraft:drift.default" { 56 * 24000 } else { 24000 },
            "default_weather": t.default_weather,
        });
        types.insert(t.key.clone(), info);
    }
    let workbench = r
        .recipes
        .iter()
        .filter(|recipe| {
            recipe.recipe_type.starts_with("minecraft:crafting/")
                || recipe.recipe_type.starts_with("procedural:")
        })
        .count();
    Ok(json!({
        "block_count": r.blocks.len(),
        "highest_block_id": r.blocks.iter().map(|b| b.id).max(),
        "item_count": r.items.len(),
        "highest_item_id": r.items.iter().map(|i| i.id).max(),
        "biome_count": biomes.len(),
        "biomes": biomes,
        "world_type_count": types.len(),
        "world_types": types,
        "weather_count": weathers.len(),
        "weathers": weathers,
        "workbench_recipe_count": workbench,
        "furnace_recipe_count": r.recipes.iter().filter(|r| r.recipe_type == "minecraft:smelting").count(),
        "blast_furnace_recipe_count": r.blast_furnace_recipes.len(),
        "trommel_recipe_count": r.trommel_recipes.len(),
        "achievement_count": achievements.len(),
        "achievements": achievements,
        "entity_count": entities.len(),
        "entities": entities,
    }))
}

fn atmosphere(world_type: &str, seed: i64, time: i64, [x, y, z]: [f64; 3]) -> Result<Value> {
    use bta_world::{
        atmosphere as sky,
        seasons::{Season, SeasonConfig},
    };
    let kind: WorldType = world_type.parse()?;
    let [px, py, pz] = [x, y, z].map(|p| p.floor() as i32);
    let generator = WorldGenerator::new(seed, kind);
    let c = generator.generate(px >> 4, pz >> 4);
    let (lx, lz) = ((px & 15) as usize, (pz & 15) as usize);
    let i = lx * SIDE + lz;
    let temperature = c.temperature_map[i];
    let humidity = generator.provider_humidity(px, pz, &c);
    let y_index = py.clamp(0, 255) as usize;
    let section = c.sections[y_index / 16]
        .as_deref()
        .or_else(|| c.sections.iter().rev().flatten().next().map(Box::as_ref))
        .context("chunk lacks biome data")?;
    let biome = c
        .biome_key(section.get_biome(lx, y_index % 16, lz).into())
        .context("missing biome")?;
    let config = kind.season_config();
    let state = config.state(time);
    let season = match (config, state.season()) {
        (SeasonConfig::None, _) => "null",
        (SeasonConfig::Hell, _) => "overworld.hell",
        (SeasonConfig::Fixed(Season::Winter), _) => "overworld.winter.endless",
        (_, Season::Spring) => "overworld.spring",
        (_, Season::Summer) => "overworld.summer",
        (_, Season::Fall) => "overworld.fall",
        (_, Season::Winter) => "overworld.winter",
    };
    let angle = kind.celestial_angle(&state, 0.);
    let default_weather = match kind {
        WorldType::OverworldHell => "weather.overworld.hell.clear",
        WorldType::OverworldWoods => "weather.overworld.woods.clear",
        _ => "weather.overworld.clear",
    };
    let weather = bta_world::Weather::default_for(kind);
    let mut v = json!({
        "world_type": world_type,
        "dimension": kind.dimension(),
        "seed": seed,
        "world_time": time,
        "x": x, "y": y, "z": z,
        "min_y": 0,
        "max_y": kind.height() - 1,
        "ocean_y": kind.ocean_y(),
        "has_ceiling": kind.has_ceiling(),
        "has_floor": kind.has_floor(),
        "has_sky": kind.has_sky(),
        "has_clouds": kind.has_clouds(),
        "has_ground": kind != WorldType::Empty,
        "cloud_height": kind.cloud_height(),
        "celestial_angle": f64::from(angle),
        "time_of_day": f64::from(state.celestial_angle(0.)),
        "sky_darken": sky::sky_darkness(kind, angle, f32::from(weather.light_subtracted())),
        "star_brightness": f64::from(sky::star_brightness(angle)),
        "sky_color": sky::sky_color(angle, temperature as f32, state.season()).map(f64::from),
        "fog_color": sky::world_fog_color(kind, angle, temperature as f32).map(f64::from),
        "biome": biome,
        "temperature": temperature,
        "humidity": humidity,
        "season": season,
        "season_progress": f64::from(state.progress()),
        "season_modifier": f64::from(state.modifier()),
        "day_in_season": if config == SeasonConfig::Cycle {time.div_euclid(24000).rem_euclid(14)} else {0},
        "default_weather": default_weather,
    });
    if let Some(rgb) = sky::world_sunrise_color(kind, angle) {
        v["sunrise_color"] = json!(rgb.map(f64::from));
    }
    Ok(v)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn lightmap(
    sky_darken: i32,
    ambient: f32,
    gamma: f32,
    colorized: bool,
) -> Result<Value> {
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

pub(crate) fn chunk_read(path: &Path, cx: i32, cz: i32) -> Result<Value> {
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
