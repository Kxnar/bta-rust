use bta_world::{WorldGenerator, WorldType, lighting::LightmapHelper};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};
fn oracle_jar() -> PathBuf {
    std::env::var_os("BTA_JAR").map(PathBuf::from).unwrap_or_else(||PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/share/PrismLauncher/libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar"))
}
fn jar_present() -> bool {
    let jar = oracle_jar();
    if !jar.exists() && std::env::var_os("BTA_JAR").is_none() {
        eprintln!("Skipping local Java oracle: BTA 8.0.1 jar absent");
        return false;
    }
    true
}
fn compare(args: &[&str], bytes: &[u8]) {
    let mut child = Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/oracle.py"))
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    assert!(child.wait().unwrap().success(), "oracle case {args:?}");
}
#[test]
fn chunk_generation() {
    if !jar_present() {
        return;
    }
    for kind in [
        WorldType::Flat,
        WorldType::OverworldDefault,
        WorldType::OverworldExtended,
    ] {
        for seed in [0, 12345] {
            let generator = WorldGenerator::new(seed, kind);
            let mut coordinates = vec![(0, 0), (-1, -1)];
            if kind == WorldType::OverworldDefault && seed == 12345 {
                // Exercise desert strata, glacier ice floes, and swamp mud away from spawn.
                coordinates.extend([
                    (-2500, -4800),
                    (-2211, -4273),
                    (-120, -460),
                    (5, -39),
                    (6, -39),
                    (7, -39),
                    (5, -38),
                    (6, -38),
                    (7, -38),
                    (6, -40),
                ]);
            }
            let cases = coordinates
                .into_iter()
                .map(|(cx, cz)| (cx, cz, false))
                .chain(
                    [
                        (-2211, -4273),
                        (5, -39),
                        (6, -39),
                        (7, -39),
                        (5, -38),
                        (6, -38),
                        (7, -38),
                        (6, -40),
                    ]
                    .into_iter()
                    .filter(|_| kind == WorldType::OverworldDefault && seed == 12345)
                    .map(|(x, z)| (x, z, true)),
                );
            for (cx, cz, natural) in cases {
                let c = if natural {
                    generator.generate(cx, cz)
                } else {
                    generator.generate_seed_viewer(cx, cz)
                };
                let mut bytes = Vec::new();
                for y in 0..256 {
                    for z in 0..16 {
                        for x in 0..16 {
                            bytes.extend(c.get_block(x, y, z).to_le_bytes());
                        }
                    }
                }
                for h in c.height_map {
                    bytes.extend(h.to_le_bytes());
                }
                for map in [&c.temperature_map, &c.humidity_map] {
                    for v in &map[..16] {
                        bytes.extend(v.to_le_bytes());
                    }
                }
                for v in [0, 8, 15] {
                    let y = c.height_at(v, v).saturating_sub(1).max(0) as usize;
                    let biome = c.sections[y / 16].as_ref().unwrap().get_biome(v, y % 16, v);
                    bytes.extend(c.biome_key(biome.into()).unwrap().bytes());
                    bytes.push(10);
                }

                compare(
                    &[
                        if natural {
                            "natural-chunk"
                        } else {
                            "chunk-gen"
                        },
                        kind.key().trim_start_matches("minecraft:"),
                        &seed.to_string(),
                        &cx.to_string(),
                        &cz.to_string(),
                    ],
                    &bytes,
                );
            }
        }
    }
}
#[test]
fn lightmaps() {
    if !jar_present() {
        return;
    }
    for color in [false, true] {
        let map = if color {
            LightmapHelper::generate_colorized_lightmap(0.65, 0.25)
        } else {
            LightmapHelper::generate_gray_lightmap(4, 0.25)
        };
        compare(
            &[
                "lightmap",
                "4",
                "0.65",
                "0.25",
                if color { "true" } else { "false" },
            ],
            map.as_flattened(),
        );
    }
}

/// Each command runs a fresh BTA WorldClient in the same JVM. Its logger and
/// dummy save use a temporary directory outside the source checkout.
fn live_oracle(cases: &[Vec<String>]) -> Vec<u8> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static RUN: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "bta-world-oracle-{}-{}",
        std::process::id(),
        RUN.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut cmd = Command::new("java");
    let world_oracle = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/WorldOracle.java");
    cmd.current_dir(&dir)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        // The parallel JVMs exchange binary records on stdout. HotSpot writes
        // perf-data lock warnings there even when Java logging uses stderr.
        .arg("-XX:-UsePerfData")
        .arg("-cp")
        .arg(oracle_jar().canonicalize().unwrap());
    if cases[0][0] == "swamp" {
        cmd.arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/SwampOracle.java"
        ))
        .arg(world_oracle)
        .args(&cases[0][1..]);
    } else {
        cmd.arg(world_oracle);
        for (i, case) in cases.iter().enumerate() {
            if i > 0 {
                cmd.arg("--");
            }
            cmd.args(case);
        }
    }
    let output = cmd.output().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}
fn oracle_key(kind: WorldType) -> String {
    kind.key()
        .trim_start_matches("minecraft:")
        .replace('.', "_")
        .to_uppercase()
}
#[test]
fn live_preset_terrain_and_decoration() {
    if !jar_present() {
        return;
    }
    let mut samples: Vec<_> = WorldType::ALL
        .into_iter()
        .flat_map(|kind| [false, true].map(|deco| (kind, 12345, 0, 0, deco)))
        .collect();
    samples.extend([
        (WorldType::OverworldBeta173, 0, 0, 0, true),
        (WorldType::OverworldBeta173, 12345, 30, 35, true),
        (WorldType::OverworldClassic, 0, -3, 4, true),
        (WorldType::OverworldIndev, 12345, 8, 8, true),
        (WorldType::OverworldIslands, 12345, -2, -3, true),
        (WorldType::OverworldSkyblock, 12345, -1, 0, true),
        (WorldType::OverworldSkyblock, 12345, 0, -1, true),
        (WorldType::OverworldSkyblock, 12345, -5, 0, true),
        (WorldType::NetherSkyblock, 12345, 0, -1, true),
        (WorldType::NetherBeta173, 0, -1, -1, false),
        (WorldType::Nether, 12345, 0, -1, true),
        (WorldType::Nether, 12345, -18, 19, true),
        (WorldType::Nether, 12345, -32, -2, true),
        (WorldType::Nether, 12345, -34, -3, true),
        (WorldType::Nether, 12345, 57, -57, true),
        (WorldType::Nether, 12345, 60, -60, true),
        (WorldType::Nether, 12345, 60, -61, true),
        (WorldType::Nether, 12345, 3, 2, true),
        (WorldType::Nether, 12345, 64, -62, true),
        (WorldType::OverworldDefault, 0, 2, 1, true),
        (WorldType::OverworldDefault, 12345, 60, 55, true),
        (WorldType::OverworldDefault, 12345, -3, -12, true),
        (WorldType::Nether, 0, -1, -1, false),
        (WorldType::Nether, 12345, 4, 9, false),
        (WorldType::Nether, 12345, 6, -39, false),
        (WorldType::OverworldDefault, 12345, 6, -39, true),
        (WorldType::OverworldDefault, 12345, 6, -38, true),
        (WorldType::OverworldDefault, 12345, 6, -37, true),
    ]);
    samples.extend(
        [
            (-1, -1),
            (1, 1),
            (85, 49),
            (-5, 5),
            (-4, -8),
            (-9, -9),
            (2, -18),
            (-17, 19),
            (-23, 30),
            (-25, 32),
            (33, 38),
            (75, -75),
            (80, -80),
            (80, -76),
        ]
        .map(|(x, z)| (WorldType::OverworldDefault, 12345, x, z, true)),
    );
    let args: Vec<_> = samples
        .iter()
        .map(|&(k, s, x, z, deco)| {
            vec![
                if deco { "decorated" } else { "base" }.into(),
                oracle_key(k),
                s.to_string(),
                x.to_string(),
                z.to_string(),
            ]
        })
        .collect();
    let java = live_oracle(&args);
    assert_eq!(java.len(), 196608 * samples.len());
    for ((kind, seed, cx, cz, decorated), expected) in
        samples.into_iter().zip(java.as_chunks::<196608>().0)
    {
        let g = WorldGenerator::new(seed, kind);
        let mut chunk = g.generate(cx, cz);
        if decorated {
            g.decorate(&mut chunk);
        }
        if (kind, cx, cz, decorated) == (WorldType::OverworldDefault, 6, -37, true) {
            assert!(
                expected
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .any(|v| u16::from_le_bytes([v[0], v[1]]) == bta_world::ids::SUGARCANE)
            );
        }
        for (i, pair) in expected.as_chunks::<3>().0.iter().enumerate() {
            let (x, y, z) = (i & 15, i >> 8, i >> 4 & 15);
            let meta = chunk.sections[y / 16]
                .as_ref()
                .map_or(0, |section| section.get_meta(x, y % 16, z));
            assert_eq!(
                meta, pair[2],
                "{kind:?} seed {seed} chunk ({cx},{cz}) metadata at ({x},{y},{z}), decorated={decorated}"
            );
            assert_eq!(
                chunk.get_block(x, y, z) & 0x3fff,
                u16::from_le_bytes([pair[0], pair[1]]),
                "{kind:?} seed {seed} chunk ({cx},{cz}) at ({x},{y},{z}), decorated={decorated}"
            );
        }
    }
}
#[test]
fn live_dimension_properties() {
    if !jar_present() {
        return;
    }
    use bta_world::seasons::{Season, SeasonConfig};
    let args: Vec<_> = WorldType::ALL
        .iter()
        .map(|&k| vec!["properties".into(), oracle_key(k), "12345".into()])
        .collect();
    let output = String::from_utf8(live_oracle(&args)).unwrap();
    let rows: Vec<_> = output.lines().collect();
    assert_eq!(rows.len(), WorldType::ALL.len());
    for (kind, row) in WorldType::ALL.into_iter().zip(rows) {
        let data: Vec<_> = row.split_whitespace().collect();
        assert_eq!(kind.key().parse::<WorldType>().unwrap(), kind);
        assert_eq!(kind.height(), data[0].parse::<usize>().unwrap(), "{kind:?}");
        assert_eq!(
            kind.ocean_y(),
            data[1].parse::<usize>().unwrap(),
            "{kind:?}"
        );
        assert_eq!(
            kind.has_ceiling(),
            data[5].parse::<bool>().unwrap(),
            "{kind:?}"
        );
        assert_eq!(
            kind.has_floor(),
            data[6].parse::<bool>().unwrap(),
            "{kind:?}"
        );
        let config = kind.season_config();
        let seasons = config.state(23500);
        let key = match config {
            SeasonConfig::None => "null",
            SeasonConfig::Hell => "overworld.hell",
            SeasonConfig::Fixed(Season::Winter) => "overworld.winter.endless",
            SeasonConfig::Fixed(Season::Summer) => "overworld.summer",
            _ => "overworld.spring",
        };
        assert_eq!(key, data[2], "{kind:?}");
        let actual = kind.celestial_angle(&seasons, 0.);
        let java = data[3].parse::<f32>().unwrap();
        assert!(
            (actual - java).abs() < 1e-6,
            "{kind:?} native angle {actual}, Java {java}"
        );
        assert_eq!(
            kind.cloud_height(),
            data[4].parse::<f32>().unwrap(),
            "{kind:?}"
        );
    }
}
#[test]
fn live_weather_transition_and_portals() {
    if !jar_present() {
        return;
    }
    use bta_world::{BlockPos, Weather, WeatherManager, World, ids::*, seasons::Season};
    let args = vec![
        vec!["weather", "OVERWORLD_DEFAULT", "12345"],
        vec!["portal", "FLAT", "12345", "0", "0"],
    ]
    .into_iter()
    .map(|r| r.into_iter().map(str::to_owned).collect())
    .collect::<Vec<_>>();
    let text = String::from_utf8(live_oracle(&args)).unwrap();
    let mut rows = text.lines();
    let mut wm = WeatherManager::new(12345, WorldType::OverworldDefault);
    wm.override_weather(Weather::Storm, 1, 0.8);
    for i in 0..1005 {
        wm.tick(WorldType::OverworldDefault, Season::Spring, true);
        if [0, 250, 501, 1004].contains(&i) {
            let w = wm.snapshot();
            let row = rows.next().unwrap();
            let expected = format!(
                "{} {} {} {:.9} {:.9}",
                w.current as i32,
                w.next.map_or(-1, |v| v as i32),
                w.duration,
                w.intensity,
                w.power
            );
            assert_eq!(expected, row, "weather tick {i}");
        }
    }
    let mut world = World::new(12345, WorldType::Flat);
    world.ensure_chunk(Default::default()).unwrap();
    for axis in 0..2 {
        let at = |u: i32, v: i32| BlockPos {
            x: 2 + (1 - axis) * u,
            y: 20 + v,
            z: 2 + axis * 6 + axis * u,
        };
        for u in 0..4 {
            for v in 0..5 {
                if u == 0 || u == 3 || v == 0 || v == 4 {
                    world.set_block(at(u, v), OBSIDIAN, 0);
                }
            }
        }
        world.set_block(at(1, 1), FIRE, 0);
        for u in 1..3 {
            for v in 1..4 {
                let pos = at(u, v);
                assert_eq!(
                    format!("{} {}", world.block(pos), world.meta(pos)),
                    rows.next().unwrap()
                );
            }
        }
    }
    assert!(rows.next().is_none());
}

#[test]
fn live_atmosphere_colors() {
    if !jar_present() {
        return;
    }
    use bta_world::{Sim, Weather, World};
    let kinds = WorldType::ALL;
    let samples: Vec<_> = kinds
        .into_iter()
        .flat_map(|kind| [4, 12, 32].map(|distance| (kind, distance)))
        .collect();
    let cases: Vec<_> = samples
        .iter()
        .map(|&(k, d)| {
            vec![
                "atmosphere".into(),
                oracle_key(k),
                "12345".into(),
                d.to_string(),
            ]
        })
        .collect();
    let data = String::from_utf8(live_oracle(&cases)).unwrap();
    let mut rows = data.lines();
    for (kind, distance) in samples {
        let mut sim = Sim::new(World::new(12345, kind)).unwrap();
        sim.world.ensure_chunk(Default::default()).unwrap();
        sim.world.set_block(
            bta_world::BlockPos { x: 0, y: 3, z: 0 },
            bta_world::ids::STONE,
            0,
        );
        for time in [6000, 16000, 23500] {
            sim.seasons.time = time;
            sim.player.position =
                glam::DVec3::new(0.5, if time == 16000 { 3.5 } else { 220.5 } - 1.62, 0.5);
            for weather in [
                Weather::Clear,
                Weather::Rain,
                Weather::Snow,
                Weather::Storm,
                Weather::Fog,
                Weather::HellClear,
                Weather::WoodsClear,
                Weather::WinterSnow,
                Weather::BloodRain,
            ] {
                sim.weather_manager.override_weather(weather, 1000, 0.8);
                let fields: Vec<_> = rows.next().unwrap().split_whitespace().collect();
                assert_eq!(kind.dimension(), fields[0].parse::<i32>().unwrap());
                assert_eq!(kind.has_sky(), fields[1].parse::<bool>().unwrap());
                assert_eq!(kind.has_clouds(), fields[2].parse::<bool>().unwrap());
                let f: Vec<_> = fields[3..]
                    .iter()
                    .map(|v| v.parse::<f32>().unwrap())
                    .collect();
                assert_eq!(
                    sim.sky_darkness(0.),
                    f[8] as u8,
                    "{kind:?} {time} {weather:?}"
                );
                let sky = [f[2], f[3], f[4]];
                let fog = [f[5], f[6], f[7]].map(|v| v * f[9]);
                sim.update_camera_fog();
                let state = sim.atmosphere(distance);
                for (channel, (actual, expected)) in [state.celestial_angle, state.star_brightness]
                    .into_iter()
                    .chain(state.sky_color)
                    .chain(state.fog_color)
                    .zip([f[0], f[1]].into_iter().chain(sky).chain(fog))
                    .enumerate()
                {
                    assert!(
                        (actual - expected).abs() < 2e-6,
                        "{kind:?} {distance} {time} {weather:?} channel {channel}: native {actual}, Java {expected} (fog brightness {})",
                        f[9]
                    );
                }
            }
        }
    }
}

#[test]
fn live_lightning_target() {
    if !jar_present() {
        return;
    }
    use bta_world::{BlockPos, ChunkPos, World, weather::lightning_target};
    let args = vec![
        ["lightning", "FLAT", "12345", "0", "0"]
            .map(str::to_owned)
            .to_vec(),
    ];
    let expected = String::from_utf8(live_oracle(&args)).unwrap();
    let mut world = World::new(12345, WorldType::Flat);
    world
        .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| ChunkPos { x, z })))
        .unwrap();
    for (x, y, z) in [(4, 12, 5), (-5, 12, -4), (9, 12, 0)] {
        world.set_block(BlockPos { x, y, z }, 431, 0);
    }
    let target = lightning_target(
        &world,
        &mut bta_core::rng::JavaRandom::new(12345),
        0,
        0,
        &[],
    )
    .unwrap();
    assert_eq!(
        expected.trim(),
        format!("{} {} {}", target.x, target.y, target.z)
    );
}

#[test]
fn live_dungeon_loot_and_spawners() {
    if !jar_present() {
        return;
    }
    use bta_world::{BlockPos, ChunkPos, World, containers::Container, ids::CHEST_PLANKS_OAK};
    use std::fmt::Write;
    let samples = [(12345, 7, -39), (12345, 7, -38), (0, 2, 1)];
    let cases = samples.map(|(seed, x, z)| {
        vec![
            "dungeon".into(),
            "OVERWORLD_DEFAULT".into(),
            seed.to_string(),
            x.to_string(),
            z.to_string(),
        ]
    });
    let oracle = String::from_utf8(live_oracle(&cases)).unwrap();
    let mut result = String::new();
    for (seed, cx, cz) in samples {
        let mut w = World::new(seed, WorldType::OverworldDefault);
        w.ensure_chunk(ChunkPos { x: cx, z: cz }).unwrap();
        let chunk = w.chunk_data(ChunkPos { x: cx, z: cz }).unwrap();
        for y in 0..256 {
            for z in 0..16 {
                for x in 0..16 {
                    let p = BlockPos {
                        x: cx * 16 + x,
                        y,
                        z: cz * 16 + z,
                    };
                    match w.block(p) {
                        CHEST_PLANKS_OAK => {
                            writeln!(result, "chest {} {} {}", p.x, p.y, p.z).unwrap();
                            let Some(Container::Chest(slots)) = w.container(p) else {
                                panic!("missing dungeon chest")
                            };
                            for (slot, stack) in slots.iter().enumerate() {
                                if let Some(item) = stack {
                                    writeln!(
                                        result,
                                        "item {slot} {} {} {}",
                                        item.id, item.count, item.meta
                                    )
                                    .unwrap();
                                }
                            }
                        }
                        block @ (640 | 560 | 1020) => {
                            let tag = chunk
                                .tile_entities
                                .iter()
                                .find(|t| {
                                    t.get_int("x") == Some(p.x)
                                        && t.get_int("y") == Some(y)
                                        && t.get_int("z") == Some(p.z)
                                })
                                .unwrap();
                            if block != 640 {
                                let key = if block == 560 {
                                    writeln!(result, "dispenser {} {} {}", p.x, y, p.z).unwrap();
                                    "Items"
                                } else {
                                    writeln!(
                                        result,
                                        "statue {} {} {} {}",
                                        p.x,
                                        y,
                                        p.z,
                                        tag.get_byte("Pose").unwrap()
                                    )
                                    .unwrap();
                                    "Armor"
                                };
                                for item in tag.get_list(key).unwrap() {
                                    writeln!(
                                        result,
                                        "item {} {} {} {}",
                                        item.get_byte("Slot").unwrap(),
                                        item.get_short("id").unwrap(),
                                        item.get_byte("Count").unwrap(),
                                        item.get_short("Damage").unwrap()
                                    )
                                    .unwrap();
                                }
                                continue;
                            }
                            writeln!(
                                result,
                                "spawner {} {} {} {} {}",
                                p.x,
                                y,
                                p.z,
                                tag.get_string("EntityId").unwrap(),
                                tag.get_short("Delay").unwrap()
                            )
                            .unwrap();
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    assert!(oracle.contains("spawner ") && oracle.contains("item "));
    assert_eq!(result, oracle);
}

#[test]
fn live_swamp_tree_entropy_replay() {
    if !jar_present() {
        return;
    }
    let g = WorldGenerator::new(12345, WorldType::OverworldDefault);
    let mut previous = Vec::new();
    for capture in 0..2 {
        let java = live_oracle(&[["swamp", "12345", "-34", "34"].map(str::to_owned).to_vec()]);
        let (blocks, entropy) = java.split_at(196608);
        let (words, tail) = entropy.as_chunks::<8>();
        assert!(tail.is_empty() && !words.is_empty());
        let seeds = words
            .iter()
            .map(|&b| i64::from_be_bytes(b))
            .collect::<Vec<_>>();
        assert_ne!(
            seeds, previous,
            "independent JVMs must supply distinct entropy streams"
        );
        let mut c = g.generate(-34, 34);
        g.decorate_with_swamp_seeds(&mut c, &seeds);
        for (i, &[lo, hi, meta]) in blocks.as_chunks::<3>().0.iter().enumerate() {
            let (x, y, z) = (i & 15, i >> 8, i >> 4 & 15);
            assert_eq!(
                (
                    c.get_block(x, y, z),
                    c.sections[y / 16]
                        .as_ref()
                        .map_or(0, |s| s.get_meta(x, y % 16, z))
                ),
                (u16::from_le_bytes([lo, hi]), meta),
                "swamp capture {capture} at ({x},{y},{z})"
            );
        }
        previous = seeds;
    }
}

#[test]
fn live_season_calendar() {
    if !jar_present() {
        return;
    }
    use bta_world::seasons::{Season, SeasonConfig};
    let samples = WorldType::ALL;
    let args = samples.map(|kind| vec!["seasons".to_string(), oracle_key(kind), "12345".into()]);
    let output = String::from_utf8(live_oracle(&args)).unwrap();
    let mut rows = output.lines();
    for kind in samples {
        let cfg = kind.season_config();
        for time in [0, 335999, 336000, 672000, 1008000, 1344000] {
            let season = cfg.state(time);
            let (name, angle) = rows.next().unwrap().split_once(' ').unwrap();
            let id = match cfg {
                SeasonConfig::None => "null",
                SeasonConfig::Hell => "overworld.hell",
                SeasonConfig::Fixed(Season::Winter) => "overworld.winter.endless",
                _ => match season.season() {
                    Season::Spring => "overworld.spring",
                    Season::Summer => "overworld.summer",
                    Season::Fall => "overworld.fall",
                    Season::Winter => "overworld.winter",
                },
            };
            assert_eq!(name, id, "{kind:?} {time}");
            assert!(
                (kind.celestial_angle(&season, 0.25) - angle.parse::<f32>().unwrap()).abs() < 2e-6,
                "{kind:?} {time} native {} Java {angle}",
                kind.celestial_angle(&season, 0.25)
            );
        }
    }
}

mod gameplay;
