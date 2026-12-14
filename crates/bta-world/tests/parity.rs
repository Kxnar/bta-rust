use bta_world::{WorldGenerator, WorldType};
use std::{path::PathBuf, process::Command};
fn oracle_jar() -> PathBuf {
    let jar = std::env::var_os("BTA_JAR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let data = if cfg!(windows) {
                PathBuf::from(std::env::var_os("APPDATA").unwrap())
            } else {
                PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/share")
            };
            data.join("PrismLauncher/libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar")
        });
    // Not `canonicalize`: Java cannot load a class path in Windows' verbatim `\\?\` form.
    std::path::absolute(jar).unwrap()
}
fn jar_present() -> bool {
    let jar = oracle_jar();
    if !jar.exists() && std::env::var_os("BTA_JAR").is_none() {
        eprintln!("Skipping local Java oracle: BTA 8.0.1 jar absent");
        return false;
    }
    true
}

#[test]
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_blocks_and_mob_hazards() {
    {
        use bta_world::{BlockPos, Direction, InputFrame, Sim, SimEvent, World, sim::ParticleKind};
        use glam::DVec3;
        use std::fmt::Write as _;

        if !jar_present() {
            return;
        }
        let java = live_oracle(&[vec!["redstone_ore".into(), "FLAT".into(), "0".into()]]);
        let mut rust = String::new();
        let pos = BlockPos { x: 8, y: 80, z: 8 };
        let dust = |sim: &mut Sim, out: &mut String| {
            for particle in sim.drain_particles() {
                assert_eq!(particle.kind, ParticleKind::RedstoneDust);
                let [x, y, z] = particle.position.to_array().map(f64::to_bits);
                writeln!(out, "{x:016x} {y:016x} {z:016x}").unwrap();
            }
        };
        for id in 390..=394 {
            let mut sim = Sim::new(World::new(0, WorldType::Flat)).unwrap();
            sim.execute_command("/gamerule doMobSpawning false");
            sim.player.position = DVec3::new(8.5, 81., 8.5);
            sim.world.set_block(pos, id, 7);
            sim.world.set_block(pos.offset(Direction::East), 1, 0);
            let events = sim
                .step(InputFrame {
                    pitch: Some(90.),
                    use_pressed: true,
                    ..Default::default()
                })
                .unwrap();
            let sounds: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    SimEvent::WorldSound { key, .. } => Some(*key),
                    _ => None,
                })
                .collect();
            let step = if id == 394 {
                "step.permafrost"
            } else {
                "step.stone"
            };
            assert_eq!(sounds, [step, "random.fizz", "random.fizz"]);
            dust(&mut sim, &mut rust);
            let glowing = sim.world.block(pos);
            assert_eq!(glowing, id + 10);
            let (weak, direct, strength) = sim.world.block_signal(pos, Direction::Up);
            assert_eq!(strength, Some(15));
            let meta = sim.world.meta(pos);
            assert_eq!(sim.world.packed_light(pos.offset(Direction::Up)) & 15, 0);
            sim.player.walk_dist = 2.1;
            let events = sim.step(InputFrame::default()).unwrap();
            assert!(
                events
                    .iter()
                    .any(|e| matches!(e, SimEvent::Footstep { pos: p, .. } if *p == pos))
            );
            let walked_dust = sim.drain_particles();
            assert!(
                walked_dust
                    .iter()
                    .all(|p| p.kind == ParticleKind::RedstoneDust)
            );
            while sim.world.block(pos) == glowing {
                assert!(sim.ticks < 210);
                sim.step(InputFrame::default()).unwrap();
            }
            writeln!(rust, "{glowing} {meta} {weak} {direct} {}", sim.ticks).unwrap();
            writeln!(rust, "{}\n{}", walked_dust.len(), sim.world.block(pos)).unwrap();
        }
        assert_eq!(rust, String::from_utf8(java).unwrap());
    }
    {
        use bta_world::{
            BlockPos, ChunkPos, InputFrame, Sim, World,
            entities::{MobSpecies, WorldEntityKind},
            ids::{SAND, STONE},
        };
        use glam::DVec3;

        if !jar_present() {
            return;
        }
        let java = live_oracle(&[vec!["cactus_mob_contact".into(), "FLAT".into(), "0".into()]]);
        let mut rust = String::new();
        for species in [
            MobSpecies::Cow,
            MobSpecies::Zombie,
            MobSpecies::Squid,
            MobSpecies::Butterfly,
        ] {
            let mut world = World::new(0, WorldType::Flat);
            world
                .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| ChunkPos { x, z })))
                .unwrap();
            let mut sim = Sim::new(world).unwrap();
            sim.execute_command("/gamerule doMobSpawning false");
            sim.world
                .set_block(BlockPos { x: 8, y: 78, z: 8 }, STONE, 0);
            sim.world.set_block(BlockPos { x: 8, y: 79, z: 8 }, SAND, 0);
            sim.world.set_block(BlockPos { x: 8, y: 80, z: 8 }, 750, 0);
            let kind = WorldEntityKind::Mob(species);
            let clear = sim
                .entities
                .spawn_extended(kind, DVec3::new(6., 80., 8.5), DVec3::ZERO);
            sim.step(InputFrame::default()).unwrap();
            let loss = |sim: &Sim, id| {
                let mob = sim
                    .extended_entities()
                    .find(|mob| mob.pose.id == id)
                    .unwrap();
                species.properties().max_health - mob.health.unwrap()
            };
            rust.push_str(&loss(&sim, clear).to_string());
            let contact = sim
                .entities
                .spawn_extended(kind, DVec3::new(8.5, 80., 8.5), DVec3::ZERO);
            // Squid remain at the cactus on land while walking mobs can wander away.
            let last_tick = if species == MobSpecies::Squid { 10 } else { 0 };
            for tick in 0..=last_tick {
                sim.step(InputFrame::default()).unwrap();
                assert_eq!(sim.world.block(BlockPos { x: 8, y: 80, z: 8 }), 750);
                if matches!(tick, 0 | 9 | 10) {
                    rust.push_str(&format!(" {}", loss(&sim, contact)));
                }
            }
            rust.push('\n');
        }
        assert_eq!(rust, String::from_utf8(java).unwrap());

        let mut world = World::new(0, WorldType::Flat);
        world
            .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| ChunkPos { x, z })))
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.execute_command("/gamerule doMobSpawning false");
        sim.world
            .set_block(BlockPos { x: 8, y: 78, z: 8 }, STONE, 0);
        sim.world.set_block(BlockPos { x: 8, y: 79, z: 8 }, SAND, 0);
        sim.world.set_block(BlockPos { x: 8, y: 80, z: 8 }, 750, 0);
        let cow = sim.entities.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Cow),
            DVec3::new(7.5, 80., 8.5),
            DVec3::new(0.2, 0., 0.),
        );
        sim.step(InputFrame::default()).unwrap();
        let cow = sim
            .extended_entities()
            .find(|mob| mob.pose.id == cow)
            .unwrap();
        // MobCow sets width to 0.9f before widening the half-width to double.
        assert_eq!(cow.pose.position.x, 7.612500011920929);
        assert_eq!(
            cow.health,
            Some(MobSpecies::Cow.properties().max_health - 1)
        );
    }
    {
        use bta_world::{BlockPos, ChunkPos, InputFrame, Sim, World};
        use glam::DVec3;
        if !jar_present() {
            return;
        }
        let output = live_oracle(&[vec!["lifecycle".into(), "FLAT".into(), "0".into()]]);
        let mut sim = Sim::new(World::new(0, WorldType::Flat)).unwrap();
        // The chunks within 32 blocks, which the cannonball needs to tick.
        sim.world
            .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| ChunkPos { x, z })))
            .unwrap();
        sim.execute_command("/gamerule doMobSpawning false");
        let head = BlockPos { x: 8, y: 80, z: 8 };
        sim.world.set_block(head, 610, 8);
        sim.world.set_block(BlockPos { z: 7, ..head }, 610, 0);
        sim.player.position = DVec3::new(8.5, 81., 7.5);
        let mut elapsed = 0;
        let text = String::from_utf8(output).unwrap();
        assert_eq!(text.lines().count(), 7);
        for line in text.lines() {
            let fields: Vec<_> = line.split_whitespace().collect();
            match fields.as_slice() {
                ["bed", time, _, sleeping] => {
                    sim.seasons.time = time.parse().unwrap();
                    sim.sleep_at(head);
                    assert_eq!(sim.player.sleeping, *sleeping == "true");
                }
                ["sleep", tick, _, fully] => {
                    let tick = tick.parse::<u16>().unwrap();
                    for _ in elapsed..tick {
                        sim.step(InputFrame::default()).unwrap();
                    }
                    elapsed = tick;
                    if *fully == "true" {
                        assert!(!sim.player.sleeping);
                    } else {
                        assert_eq!(sim.player.sleep_ticks, tick);
                    }
                }
                ["morning", time] => assert_eq!(sim.seasons.time, time.parse::<i64>().unwrap()),
                ["bounce", dy, dz] => {
                    let id = sim
                        .entities
                        .spawn_bouncy_cannonball(DVec3::new(8.5, 120., 8.5), DVec3::Z * 0.75);
                    sim.step(InputFrame::default()).unwrap();
                    let e = sim.extended_entities().find(|e| e.pose.id == id).unwrap();
                    assert!((e.velocity.y - dy.parse::<f64>().unwrap()).abs() < 1e-8);
                    assert!((e.velocity.z - dz.parse::<f64>().unwrap()).abs() < 1e-8);
                }
                _ => panic!("{line}"),
            }
        }
    }
}

/// Compile `WorldOracle.java` once per test process so repeated oracle runs
/// skip JEP-330 source recompilation.
fn compiled_world_oracle_classes() -> &'static PathBuf {
    use std::sync::OnceLock;
    static CLASSES: OnceLock<PathBuf> = OnceLock::new();
    CLASSES.get_or_init(|| {
        let out =
            std::env::temp_dir().join(format!("bta-world-oracle-classes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(&out).unwrap();
        let jar = oracle_jar();
        let output = Command::new("javac")
            .arg("-cp")
            .arg(&jar)
            .arg("-d")
            .arg(&out)
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/WorldOracle.java"
            ))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "javac WorldOracle.java failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        out
    })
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
    let jar = oracle_jar();
    let mut cmd = Command::new("java");
    let world_oracle = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/WorldOracle.java");
    cmd.current_dir(&dir)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        // The parallel JVMs exchange binary records on stdout. HotSpot writes
        // perf-data lock warnings there even when Java logging uses stderr.
        .arg("-XX:-UsePerfData")
        // Windows' `println` would otherwise end lines with CRLF.
        .arg("-Dline.separator=\n");
    if cases[0][0] == "swamp" {
        cmd.arg("-cp")
            .arg(&jar)
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/SwampOracle.java"
            ))
            .arg(world_oracle)
            .args(&cases[0][1..]);
    } else {
        let classes = compiled_world_oracle_classes();
        let cp = std::env::join_paths([classes.as_path(), jar.as_path()]).unwrap();
        cmd.arg("-cp").arg(cp).arg("WorldOracle");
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
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_worldgen_presets_and_dungeons() {
    {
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
            // GEN-02: raw Beta fire, ceiling mushrooms, and Nether lava spring flow.
            (WorldType::NetherBeta173, 12345, 33, 38, true),
            (WorldType::NetherBeta173, 12345, 32, 37, true),
            (WorldType::NetherBeta173, 12345, -5, 7, true),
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
            // GEN-19: solid columns that reach the generation ceiling keep their stone.
            (WorldType::OverworldDefault, 0, 1999999, 1999999, false),
            (WorldType::OverworldExtended, 0, 1999999, 1999999, false),
            // GEN-20: lava floes and shelves round their cell fraction through float32.
            (WorldType::Nether, 0, 1999999, 1999999, false),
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
    {
        compare_dungeon_loot(false);
    }
    {
        compare_dungeon_loot(true);
    }
    {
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
}
#[test]
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_dimensions_portals_and_calendar() {
    {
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
    {
        // PORTAL-03/04: BlockLogicPortal.tryToCreatePortal accepts existing portal
        // blocks, setColor recolours the interior and onNeighborChanged collapses it.
        if !jar_present() {
            return;
        }
        use bta_world::{BlockPos, Sim, World, ids::*};
        let args = vec![
            ["portal_partial", "FLAT", "12345", "0", "0"]
                .map(str::to_owned)
                .to_vec(),
        ];
        let text = String::from_utf8(live_oracle(&args)).unwrap();
        let mut rows = text.lines();
        let mut world = World::new(12345, WorldType::Flat);
        world.ensure_chunk(Default::default()).unwrap();
        let mut sim = Sim::new(world).unwrap();
        let at = |w: i32, h: i32| BlockPos {
            x: 2,
            y: 20 + h,
            z: 2 + w,
        };
        for w in 0..4 {
            for h in 0..5 {
                if w == 0 || w == 3 || h == 0 || h == 4 {
                    sim.world.set_block(at(w, h), OBSIDIAN, 0);
                }
            }
        }
        sim.world.set_block(at(1, 3), 830, 1);
        sim.world.set_block(at(2, 3), 830, 1);
        sim.world.set_block(at(1, 1), FIRE, 0);
        let mut check = |sim: &Sim, stage: &str| {
            for w in 1..=2 {
                for h in 1..=3 {
                    let pos = at(w, h);
                    assert_eq!(
                        format!("{} {}", sim.world.block(pos), sim.world.meta(pos)),
                        rows.next().unwrap(),
                        "{stage} {pos:?}"
                    );
                }
            }
        };
        check(&sim, "lit");
        sim.world.set_portal_color(at(2, 2), 14);
        check(&sim, "recolored");
        sim.world.set_block(at(0, 2), AIR, 0);
        sim.step(Default::default()).unwrap();
        check(&sim, "broken");
        assert!(rows.next().is_none());
    }
    {
        if !jar_present() {
            return;
        }
        use bta_world::seasons::{Season, SeasonConfig};
        let samples = WorldType::ALL;
        let args =
            samples.map(|kind| vec!["seasons".to_string(), oracle_key(kind), "12345".into()]);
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
                    (kind.celestial_angle(&season, 0.25) - angle.parse::<f32>().unwrap()).abs()
                        < 2e-6,
                    "{kind:?} {time} native {} Java {angle}",
                    kind.celestial_angle(&season, 0.25)
                );
            }
        }
    }
    {
        if !jar_present() {
            return;
        }
        let worlds = [
            (WorldType::OverworldDefault, 0.05),
            (WorldType::Nether, 0.15),
        ];
        let cases =
            worlds.map(|(kind, _)| vec!["world_lightmap".into(), oracle_key(kind), "0".into()]);
        let bytes = live_oracle(&cases);
        assert_eq!(bytes.len(), 24 * 768);
        let mut records = bytes.as_chunks::<768>().0.iter();
        for (kind, min_light) in worlds {
            for setting in [0., 0.5, 1.] {
                for color in [false, true] {
                    for lightning in [false, true] {
                        let map = bta_world::lighting::lightmap_for_world(
                            4.375, 0.65, setting, color, min_light, lightning,
                        );
                        let expected = records.next().unwrap();
                        for (i, (a, b)) in map
                            .as_flattened()
                            .as_flattened()
                            .iter()
                            .zip(expected)
                            .enumerate()
                        {
                            assert_eq!(
                                a, b,
                                "{kind:?} setting {setting} color {color} flash {lightning} channel {i}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_weather_atmosphere_and_lightning() {
    {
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
        let mut wm = WeatherManager::new(WorldType::OverworldDefault);
        // WEATHER-07: every roll comes from the shared `World.rand`.
        let mut rng = bta_core::rng::JavaRandom::new(12345);
        wm.override_weather(Weather::Storm, 1, 0.8);
        for i in 0..1005 {
            wm.tick(WorldType::OverworldDefault, Season::Spring, true, &mut rng);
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
    {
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
                    for (channel, (actual, expected)) in
                        [state.celestial_angle, state.star_brightness]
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
    {
        if !jar_present() {
            return;
        }
        use bta_core::chunk::{ChunkData, ChunkSection};
        use bta_world::{BlockPos, ChunkPos, Weather, WeatherManager, World, ids::*, weather::*};
        let cases = [
            ("FLAT", "OVERWORLD_CLEAR", "1", "env"),
            ("FLAT", "OVERWORLD_RAIN_BLOOD", "1", "env"),
            ("FLAT", "OVERWORLD_SNOW", "0.9", "env"),
            ("OVERWORLD_WINTER", "OVERWORLD_CLEAR", "1", "env"),
            ("OVERWORLD_WINTER", "OVERWORLD_WINTER_SNOW", "0.9", "env"),
            ("OVERWORLD_WINTER", "OVERWORLD_SNOW", "0.9", "env"),
            ("OVERWORLD_WINTER", "OVERWORLD_SNOW", "0.55", "env"),
            ("OVERWORLD_RETRO", "OVERWORLD_SNOW", "0.9", "env"),
            ("FLAT", "OVERWORLD_CLEAR", "1", "load"),
            ("FLAT", "OVERWORLD_SNOW", "0.9", "load"),
            ("FLAT", "OVERWORLD_SNOW", "0.6", "load"),
            ("OVERWORLD_WINTER", "OVERWORLD_CLEAR", "1", "load"),
            ("OVERWORLD_WINTER", "OVERWORLD_WINTER_SNOW", "0.9", "load"),
            ("FLAT", "OVERWORLD_CLEAR", "1", "tick"),
            ("OVERWORLD_WINTER", "OVERWORLD_CLEAR", "1", "tick"),
            ("OVERWORLD_RETRO", "OVERWORLD_CLEAR", "1", "tick"),
        ];
        let args: Vec<_> = cases
            .iter()
            .map(|(kind, weather, power, what)| {
                ["weather_columns", kind, "12345", weather, power, what]
                    .map(str::to_owned)
                    .to_vec()
            })
            .collect();
        let text = String::from_utf8(live_oracle(&args)).unwrap();
        let mut rows = text.lines();
        for case @ (kind, weather, power, what) in cases {
            let kind = match kind {
                "FLAT" => WorldType::Flat,
                "OVERWORLD_WINTER" => WorldType::OverworldWinter,
                _ => WorldType::OverworldRetro,
            };
            let weather = match weather {
                "OVERWORLD_CLEAR" => Weather::Clear,
                "OVERWORLD_RAIN_BLOOD" => Weather::BloodRain,
                "OVERWORLD_SNOW" => Weather::Snow,
                _ => Weather::WinterSnow,
            };
            let mut world = World::new(12345, kind);
            for x in -1..=1 {
                for z in -1..=1 {
                    let mut section = Box::new(ChunkSection::new(0));
                    let mut registry = std::collections::BTreeMap::new();
                    for (i, name) in ["plains", "taiga", "desert", "glacier"].iter().enumerate() {
                        registry.insert(format!("minecraft:overworld.{name}"), i as i32);
                    }
                    for i in 0..512 {
                        let x = i & 15;
                        section.set_biome(x, i >> 8 << 3, i >> 4 & 15, (x / 4) as i8);
                    }
                    let mut chunk = ChunkData {
                        x_pos: x,
                        z_pos: z,
                        terrain_populated: true,
                        biome_registry: registry,
                        ..Default::default()
                    };
                    chunk.sections[0] = Some(section);
                    world.insert_chunk(chunk, false);
                }
            }
            for x in 0..16 {
                for z in 0..16 {
                    let k = (x * 7 + z * 5) % 12;
                    let mut set = |y, id, meta| {
                        world.set_block(BlockPos { x, y, z }, id, meta);
                    };
                    set(1, STONE, 0);
                    let flooded = matches!(k, 5 | 11);
                    set(2, if flooded { FLUID_WATER_STILL } else { STONE }, 0);
                    let top = match k {
                        _ if (x, z) == (15, 15) => 820,
                        4 | 11 => ICE,
                        5 => FLUID_WATER_STILL,
                        _ => STONE,
                    };
                    set(3, top, 0);
                    let snow = [-1i32, 0, 3, 0x82, -1, -1, -1, 1, -1, -1, 6, -1][k as usize];
                    if snow >= 0 {
                        set(4, LAYER_SNOW, snow as u8);
                    }
                    match k {
                        6 => set(10, GLASS, 0),
                        8 => set(4, 80, 0),
                        9 => set(7, 290, 0),
                        _ => {}
                    }
                }
            }
            let mut wm = WeatherManager::new(kind);
            wm.override_weather(weather, 1000, power.parse().unwrap());
            let season = kind.season_config().state(0).season();
            let mut rng = bta_core::rng::JavaRandom::new(12345);
            match what {
                "load" => wm
                    .load_weather(season)
                    .unwrap()
                    .settle(&mut world, ChunkPos { x: 0, z: 0 }),
                "env" => {
                    for i in 0..300 * 256 {
                        let column = (i >> 4 & 15, i & 15);
                        environment_update(
                            &mut world,
                            wm.snapshot(),
                            season,
                            &mut rng,
                            column,
                            Vec::new,
                        );
                    }
                }
                _ => {
                    for i in 0..256 {
                        let (x, z) = (i >> 4, i & 15);
                        let p = BlockPos { x, y: 4, z };
                        if world.block(p) == LAYER_SNOW && snow_layer_melts(&world, p, season) {
                            world.set_block(p, AIR, 0);
                        }
                    }
                }
            }
            for x in 0..16 {
                for z in 0..16 {
                    let mut row = format!("{x} {z}:");
                    for y in 1..13 {
                        let p = BlockPos { x, y, z };
                        row += &format!(" {}/{}", world.block(p), world.meta(p));
                    }
                    let mut expected = rows.next().unwrap().to_owned();
                    if what == "env" {
                        // Java wakes fluids inside the neighbor notification; the simulation
                        // does so when it next drains block changes.
                        expected = expected.replace(
                            &format!(" {FLUID_WATER_FLOWING}/"),
                            &format!(" {FLUID_WATER_STILL}/"),
                        );
                    }
                    assert_eq!(row, expected, "{case:?}");
                }
            }
            assert_eq!(
                rng.next_int().to_string(),
                rows.next().unwrap(),
                "{case:?} rolls"
            );
        }
        assert!(rows.next().is_none());
    }
    {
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
            bta_world::Weather::Storm,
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
}

fn compare_dungeon_loot(streamed: bool) {
    if !jar_present() {
        return;
    }
    use bta_world::{BlockPos, ChunkPos, World, containers::Container, ids::CHEST_PLANKS_OAK};
    use std::fmt::Write;
    let samples = [(12345, 7, -39), (12345, 7, -38), (0, 2, 1)];
    let cases = samples.map(|(seed, x, z)| {
        vec![
            if streamed {
                "streamed_dungeon"
            } else {
                "dungeon"
            }
            .into(),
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
        if streamed {
            for z in cz - 2..=cz + 1 {
                for x in cx - 2..=cx + 1 {
                    w.ensure_chunk(ChunkPos { x, z }).unwrap();
                }
            }
        } else {
            // The original oracle has the complete two-chunk halo available
            // before the first owner decorates.
            let generator = WorldGenerator::new(seed, WorldType::OverworldDefault);
            let mut chunk = generator.generate(cx, cz);
            generator.decorate(&mut chunk);
            w.insert_chunk(chunk, true);
        }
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

mod gameplay;

#[test]
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_controls_tiles_scores_and_carry() {
    {
        use bta_world::{
            BlockPos, InputCommand, InputFrame, Inventory, ItemStack, Player, Sim, World, ids::*,
        };
        use glam::DVec3;
        if !jar_present() {
            return;
        }
        let raw = live_oracle(&[vec!["survival".into(), "FLAT".into(), "0".into()]]);
        let rows = String::from_utf8(raw).unwrap();
        let mut sim = Sim::new(World::new(0, WorldType::Flat)).unwrap();
        sim.execute_command("/gamerule doMobSpawning false");
        let start = DVec3::new(8.5, 80.5, 8.5);
        let mut inv = Inventory::default();
        for (i, slot) in inv.slots.iter_mut().enumerate() {
            *slot = Some(ItemStack::with_meta(FOOD_APPLE, 1, i as i16));
        }
        inv.select(3);
        let mut cycles = 0;
        let use_item = |sim: &mut Sim| {
            sim.step(InputFrame {
                use_pressed: true,
                ..Default::default()
            })
            .unwrap()
        };
        let mut count = 0;
        for line in rows.lines() {
            let row: Vec<_> = line.split_whitespace().collect();
            let int = |i: usize| row[i].parse::<i32>().unwrap();
            let num = |i: usize| row[i].parse::<f64>().unwrap();
            match row[0] {
                "paint" => {
                    let p = BlockPos { x: 8, y: 80, z: 10 };
                    sim.world.set_block(p, int(1) as u16, 1);
                    let mut brush = ItemStack::new(PAINTBRUSH, 1);
                    brush.set_brush_color(Some(2));
                    sim.inventory.slots[0] = Some(brush);
                    assert!(sim.paint_block(p));
                    assert_eq!(
                        (i32::from(sim.world.block(p)), i32::from(sim.world.meta(p))),
                        (int(2), int(3)),
                        "{line}"
                    );
                    assert_eq!(
                        i32::from(sim.inventory.held().unwrap().meta & 127),
                        int(4),
                        "{line}"
                    );
                    sim.world.set_block(p, AIR, 0);
                }
                "food" => {
                    let id = int(1) as u16;
                    assert_eq!(
                        bta_world::inventory::food_properties(id),
                        Some((int(2), int(3) as u8, int(4) as u16))
                    );
                    sim.player = Player::new(start);
                    sim.player.health = 1;
                    sim.inventory.slots[0] = Some(ItemStack::new(id, 1));
                    use_item(&mut sim);
                    let ticks = int(3);
                    assert_eq!(
                        sim.player.health,
                        if ticks == 0 { (1 + int(2)).min(20) } else { 1 }
                    );
                    assert_eq!(
                        sim.player.queued_healing(),
                        if ticks == 0 { 0 } else { int(2) }
                    );
                    assert_eq!(
                        sim.inventory.held().map(|s| s.id),
                        (id == FOOD_STEW_MUSHROOM).then_some(BOWL)
                    );
                    if ticks > 0 {
                        for _ in 0..ticks {
                            sim.player.tick(&sim.world, &Default::default());
                        }
                        assert_eq!(sim.player.health, 2);
                    }
                }
                "bites" => {
                    let p = BlockPos { x: 8, y: 80, z: 10 };
                    sim.world.set_block(p, int(1) as u16, 0);
                    for n in 1..=int(2) {
                        sim.player = Player::new(DVec3::new(8.85, 82., 10.85));
                        sim.player.pitch = 90.;
                        sim.player.health = 1;
                        use_item(&mut sim);
                        assert_eq!(sim.player.health, 1 + int(3), "{line} bite {n}");
                        assert_eq!(sim.world.block(p) == AIR, n == int(2));
                    }
                }
                "row" => {
                    inv.cycle_hotbar_row(cycles >= 4);
                    cycles += 1;
                    assert_eq!(
                        (
                            i32::from(inv.hotbar_offset),
                            inv.active_slot_index() as i32,
                            i32::from(inv.held().unwrap().meta)
                        ),
                        (int(1), int(2), int(3))
                    );
                }
                "fly" => {
                    sim.player = Player::new(start);
                    sim.player.set_creative(true);
                    sim.step(InputFrame {
                        commands: vec![InputCommand::ToggleNoclip],
                        ..Default::default()
                    })
                    .unwrap();
                    // The oracle also clears the takeoff lift.
                    sim.player.position = start;
                    sim.player.velocity = DVec3::ZERO;
                    sim.step(InputFrame {
                        forward: 1.,
                        jump: true,
                        commands: vec![
                            InputCommand::SetFlightSpeed(num(1) as f32),
                            InputCommand::SetFlightSmoothness(num(2) as f32),
                        ],
                        ..Default::default()
                    })
                    .unwrap();
                    assert!(
                        (sim.player.velocity.y - num(3)).abs() < 1e-6,
                        "{line}: {:?}",
                        sim.player.velocity
                    );
                    assert!(
                        (sim.player.velocity.z - num(4)).abs() < 1e-6,
                        "{line}: {:?}",
                        sim.player.velocity
                    );
                }
                "climb" => {
                    let id = int(1) as u16;
                    for y in 78..=82 {
                        sim.world.set_block(BlockPos { x: 8, y, z: 8 }, id, 2);
                    }
                    sim.player = Player::new(start);
                    sim.player.velocity.y = -1.;
                    sim.player.tick(&sim.world, &Default::default());
                    assert!((sim.player.velocity.y - num(2)).abs() < 1e-8);
                    sim.player.tick(
                        &sim.world,
                        &InputFrame {
                            jump: true,
                            ..Default::default()
                        },
                    );
                    assert!((sim.player.velocity.y - num(3)).abs() < 1e-8);
                    for y in 78..=82 {
                        sim.world.set_block(BlockPos { x: 8, y, z: 8 }, AIR, 0);
                    }
                }
                "web" => {
                    sim.world.set_block(BlockPos { x: 8, y: 80, z: 8 }, 620, 0);
                    sim.player = Player::new(start);
                    sim.player.fall_distance = 10.;
                    sim.player.tick(&sim.world, &Default::default());
                    assert!(sim.player.stuck_in_cobweb);
                    assert_eq!(sim.player.fall_distance, 0.);
                    sim.player.velocity = DVec3::new(0.4, -0.5, 0.4);
                    sim.player.tick(&sim.world, &Default::default());
                    assert!(
                        (sim.player.position - start - DVec3::new(num(1), num(2), num(1))).length()
                            < 1e-7
                    );
                }
                "spike" => {
                    sim.world.set_block(BlockPos { x: 8, y: 80, z: 8 }, 550, 2);
                    sim.player = Player::new(start);
                    let sneak = row[1] == "true";
                    for _ in 0..if sneak { 20 } else { 10 } {
                        sim.player.position = start;
                        sim.player.tick(
                            &sim.world,
                            &InputFrame {
                                sneak,
                                ..Default::default()
                            },
                        );
                    }
                    assert_eq!(sim.player.health, int(2));
                    assert_eq!(sim.player.stuck_in_spikes, row[3] == "true");
                }
                "quiver" => {
                    sim.player = Player::new(start + DVec3::Y * 10.);
                    sim.player.armor[1] = Some(ItemStack::new(int(1) as u16, 1));
                    sim.inventory.slots[0] = Some(ItemStack::new(16389, 1));
                    sim.inventory.slots[1] = Some(ItemStack::new(16390, 5));
                    use_item(&mut sim);
                    assert_eq!(i32::from(sim.player.armor[1].unwrap().meta), int(2));
                    assert_eq!(sim.inventory.slots[1].unwrap().count, 5);
                    let expected = if row[3] == "ProjectileArrowPurple" {
                        "minecraft:arrow_purple"
                    } else {
                        "minecraft:arrow"
                    };
                    assert!(
                        sim.extended_entities()
                            .any(|e| e.pose.kind.key() == expected),
                        "{line}"
                    );
                }
                "load" | "fire" => {
                    if row[0] == "load" {
                        sim.inventory.slots[0] =
                            Some(ItemStack::with_meta(HANDCANNON_UNLOADED, 1, 6));
                        sim.inventory.slots[2] = Some(ItemStack::new(CHARGE_EXPLOSIVE, 1));
                    }
                    use_item(&mut sim);
                    let stack = sim.inventory.held().unwrap();
                    assert_eq!(
                        (i32::from(stack.id), i32::from(stack.meta)),
                        (int(1), int(2))
                    );
                    assert!(sim.inventory.slots[2].is_none());
                    if row[0] == "fire" {
                        assert!(
                            sim.extended_entities()
                                .any(|e| e.pose.kind.key() == "minecraft:cannonball")
                        );
                    }
                }
                _ => panic!("unexpected oracle record {line}"),
            }
            count += 1;
        }
        assert_eq!(count, 68);
    }
    {
        use bta_core::nbt::{NbtTag as Tag, read_named_root};
        use bta_world::{BlockPos, ChunkPos, ItemStack, World, containers::Container};
        if !jar_present() {
            return;
        }
        let bytes = live_oracle(&[vec!["tiles".into(), "FLAT".into(), "0".into()]]);
        let mut records = std::io::Cursor::new(&bytes);
        let pos = |x| BlockPos { x, y: 80, z: 0 };
        let mut w = World::new(0, WorldType::Flat);
        let cp = ChunkPos { x: 0, z: 0 };
        w.ensure_chunk(cp).unwrap();
        let ids = [900, 712, 561, 500, 611, 512, 874, 922, 601, 530];
        for (i, id) in ids.into_iter().enumerate() {
            w.set_block(pos(i as i32), id, 0);
        }
        let mut chunk = w.chunk_data(cp).unwrap();
        chunk.tile_entities.clear();
        for i in 0..ids.len() {
            let (_, mut t) = read_named_root(&mut records).unwrap();
            if let Tag::Compound(fields) = &mut t {
                if i == 9 {
                    assert_eq!(t_field_note(fields), Some(19));
                    fields.insert("id".into(), Tag::String("minecraft:noteblock".into()));
                    fields.extend([
                        ("x".into(), Tag::Int(9)),
                        ("y".into(), Tag::Int(80)),
                        ("z".into(), Tag::Int(0)),
                    ]);
                }
                fields.insert("ExtraField".into(), Tag::Int(1234));
            }
            chunk.tile_entities.push(t);
        }
        fn t_field_note(fields: &bta_core::nbt::Compound) -> Option<i8> {
            match fields.get("note") {
                Some(Tag::Byte(v)) => Some(*v),
                _ => None,
            }
        }
        assert_eq!(records.position(), bytes.len() as u64);
        let mut w = World::new(0, WorldType::Flat);
        w.insert_chunk(chunk, false);
        let apple = Some(ItemStack::new(16388, 3));
        for i in 0..10 {
            let value = w.container(pos(i)).unwrap();
            match &value {
                Container::Basket { items } => assert_eq!(items.get(&(16388, 0)), Some(&123)),
                Container::Flag { pixels, colors, .. } => {
                    assert!(pixels.iter().enumerate().all(|(i, &v)| v as usize == i % 4));
                    assert_eq!(colors[1], apple);
                }
                Container::Activator {
                    slots,
                    stack_selector,
                    locked_slots,
                } => {
                    assert_eq!(*stack_selector, 3);
                    assert_eq!(*locked_slots, 0x101);
                    assert_eq!(slots[1], apple);
                }
                Container::Sensor { active, .. } => assert!(!active),
                Container::Seat { occupied } => assert!(!occupied),
                Container::Timer { .. } => {}
                Container::FlowerJar {
                    flower_id,
                    flower_meta,
                } => assert_eq!((*flower_id, *flower_meta), (310, 2)),
                Container::JarButterfly { color } => assert_eq!(*color, 2),
                Container::MeshGold { filter } => assert_eq!(*filter, apple),
                Container::NoteBlock { note } => assert_eq!(*note, 19),
                other => panic!("unexpected {other:?}"),
            }
            // SAVE-14: the legacy note tile migrates into block data and is removed.
            if matches!(value, Container::NoteBlock { .. }) {
                assert_eq!(w.meta(pos(i)), 19);
                continue;
            }
            assert!(w.set_container(pos(i), value.clone()));
            assert_eq!(w.container(pos(i)), Some(value));
        }
        assert_eq!(w.chunk_data(cp).unwrap().tile_entities.len(), 9);
        assert!(
            w.chunk_data(cp)
                .unwrap()
                .tile_entities
                .iter()
                .all(|t| t.get_int("ExtraField") == Some(1234))
        );
    }
    {
        use bta_world::{
            ChunkPos, ItemStack, Sim, World,
            entities::{EntityKind, MobSpecies},
        };
        use glam::DVec3;
        if !jar_present() {
            return;
        }
        let data = live_oracle(&[vec!["score_clump".into(), "FLAT".into(), "0".into()]]);
        let text = String::from_utf8(data).unwrap();
        let mut rows = text.lines();
        for species in MobSpecies::ALL {
            assert_eq!(
                species.kill_score(),
                rows.next().unwrap().parse::<i32>().unwrap(),
                "{species:?}"
            );
        }
        let mut world = World::new(0, WorldType::Flat);
        // Entities only tick while every chunk within 32 blocks is loaded.
        for x in -2..=2 {
            for z in -2..=2 {
                world.ensure_chunk(ChunkPos { x, z }).unwrap();
            }
        }
        let mut sim = Sim::new(world).unwrap();
        for (x, n) in [(8., 3), (8.2, 2)] {
            sim.entities.spawn(
                EntityKind::Dropped(ItemStack::new(16388, n)),
                DVec3::new(x, 80., 8.),
                DVec3::ZERO,
            );
        }
        sim.step(Default::default()).unwrap();
        let sizes: Vec<_> = sim
            .entities
            .render_states()
            .filter_map(|e| match e.kind {
                EntityKind::Dropped(stack) => Some(stack.count),
                _ => None,
            })
            .collect();
        let expected: Vec<_> = rows
            .next()
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse::<u16>().unwrap())
            .filter(|&n| n > 0)
            .collect();
        assert_eq!(sizes, expected);
        assert!(rows.next().is_none());
    }
    {
        use bta_core::nbt::read_named_root;
        use bta_world::{BlockPos, ChunkPos, InputFrame, Sim, World};
        if !jar_present() {
            return;
        }
        let bytes = live_oracle(&[vec!["carry".into(), "FLAT".into(), "0".into()]]);
        let (_, native) = read_named_root(&mut &bytes[..]).unwrap();
        let chest = native.get("entity").unwrap();
        let source = BlockPos { x: 4, y: 7, z: 6 };
        let cp = ChunkPos { x: 0, z: 0 };
        let mut chunk = WorldGenerator::new(0, WorldType::Flat).generate(cp.x, cp.z);
        let section = chunk.sections[0].as_mut().unwrap();
        section.set_block(source.x as usize, source.y as usize, source.z as usize, 683);
        section.set_meta(
            source.x as usize,
            source.y as usize,
            source.z as usize,
            0xb3,
        );
        chunk.tile_entities.push(chest.clone());
        let mut world = World::new(0, WorldType::Flat);
        world.insert_chunk(chunk, false);
        let mut sim = Sim::new(world).unwrap();
        sim.player.position = glam::DVec3::new(4.5, 7., 4.5);
        sim.player.pitch = 40.;
        sim.inventory.slots = [None; 36];
        sim.step(InputFrame {
            use_pressed: true,
            sneak: true,
            ..Default::default()
        })
        .unwrap();
        let held = sim.player.held_object.unwrap();
        assert_eq!(native.get_string("type"), Some("block"));
        assert_eq!(i32::from(held.block), native.get_int("block").unwrap());
        assert_eq!(i16::from(held.meta), native.get_short("meta").unwrap());
        assert_eq!(held.entity.as_ref(), Some(chest));
    }
}
