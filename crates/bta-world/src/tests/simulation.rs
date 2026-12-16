use super::*;

#[test]
fn simulation_fluids_falling_and_pistons() {
    // Loading a block with a flowing ID is not a placement callback.
    for kind in [WorldType::Flat, WorldType::Debug] {
        let mut world = World::new(12345, kind);
        let fluids = [FLUID_WATER_FLOWING, FLUID_LAVA_FLOWING];
        let mut original = World::new(12345, kind);
        let positions = if kind == WorldType::Debug {
            fluids.map(|id| p(i32::from(id) * 2, 0, 0))
        } else {
            let positions = [p(3, 12, 3), p(12, 12, 12)];
            original.ensure_chunk(positions[0].chunk()).unwrap();
            for (pos, id) in positions.into_iter().zip(fluids) {
                original.set_block(pos, id, 0);
            }
            positions
        };
        // Load both populated Debug chunks before generating any neighbors.
        for c in positions.map(|pos| pos.chunk()) {
            if !world.has_chunk(c) {
                original.ensure_chunk(c).unwrap();
                let saved = original.chunk_data(c).unwrap().to_nbt();
                world.insert_chunk(bta_core::chunk::ChunkData::from_nbt(&saved).unwrap(), false);
            }
        }
        for pos in positions {
            let c = pos.chunk();
            world
                .ensure_chunks(
                    (c.x - 1..=c.x + 1).flat_map(|x| (-1..=1).map(move |z| ChunkPos { x, z })),
                )
                .unwrap();
        }
        let mut sim = Sim::new(world).unwrap();
        for _ in 0..40 {
            sim.step(InputFrame::default()).unwrap();
        }
        for (pos, id) in positions.into_iter().zip(fluids) {
            assert_eq!(sim.world.block(pos), id, "{kind:?} {pos:?}");
            assert_eq!(sim.world.block(p(pos.x + 1, pos.y, pos.z)), AIR);
        }
    }
    {
        fn play() -> (DVec3, u16, u16, i64) {
            let mut sim = Sim::new(flat()).unwrap();
            // A falling entity needs every chunk within 32 blocks.
            sim.world
                .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| ChunkPos { x, z })))
                .unwrap();
            sim.world.set_block(p(3, 12, 3), SAND, 0);
            sim.world.set_block(p(8, 7, 8), FLUID_WATER_FLOWING, 0);
            for tick in 0..28 {
                let commands = if tick == 0 {
                    vec![
                        InputCommand::Teleport([2.5, 9., 2.5]),
                        InputCommand::SetTime(100),
                        InputCommand::ToggleGamemode,
                    ]
                } else {
                    vec![]
                };
                sim.step(InputFrame {
                    forward: 0.5,
                    yaw: Some(90.),
                    commands,
                    ..Default::default()
                })
                .unwrap();
            }
            (
                sim.player.position,
                sim.world.block(p(3, 7, 3)),
                sim.world.block(p(9, 7, 8)),
                sim.seasons.time,
            )
        }
        let first = play();
        assert_eq!(first, play());
        assert_eq!((first.1, first.2, first.3), (SAND, FLUID_WATER_STILL, 128));
    }
    {
        let mut s = Sim::new(flat()).unwrap();
        let gap = p(6, 7, 6);
        for dir in [Direction::East, Direction::West] {
            s.world.set_block(gap.offset(dir), FLUID_WATER_STILL, 0);
        }
        s.world.set_block(gap, FLUID_WATER_FLOWING, 1);
        for _ in 0..8 {
            s.step(Default::default()).unwrap();
        }
        assert_eq!(
            (s.world.block(gap), s.world.meta(gap)),
            (FLUID_WATER_FLOWING, 0)
        );
        assert!(s.world.water_current(gap.offset(Direction::South)).z > 0.);
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        let spring = p(8, 7, 8);
        sim.world.set_block(spring, FLUID_WATER_FLOWING, 0);
        sim.world.set_block(p(8, 6, 9), AIR, 0);
        for _ in 0..5 {
            sim.step(Default::default()).unwrap();
        }
        assert_eq!(sim.world.block(p(8, 7, 9)), FLUID_WATER_FLOWING);
        assert_eq!(sim.world.block(p(8, 7, 7)), AIR);
        let lava = p(3, 7, 3);
        sim.world.set_block(lava, FLUID_LAVA_FLOWING, 0);
        for _ in 0..29 {
            sim.step(Default::default()).unwrap();
        }
        assert_eq!(sim.world.block(lava.offset(Direction::North)), AIR);
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.world.meta(lava.offset(Direction::North)), 2);
        assert_eq!(
            sim.world.block(lava.offset(Direction::North)),
            FLUID_LAVA_FLOWING
        );
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        let pos = p(3, 12, 3);
        sim.world.set_block(pos, 521, 133);
        sim.world.set_block(p(4, 12, 3), PLANKS_OAK, 3);
        sim.world.set_block(p(2, 11, 3), STONE, 0);
        sim.world.set_block(p(2, 12, 3), LEVER_COBBLE_STONE, 21);
        // RED-03: both the head and payload remain moving for two half steps.
        for age in 1..=2 {
            sim.step(Default::default()).unwrap();
            for x in [4, 5] {
                let q = p(x, 12, 3);
                assert_eq!(sim.world.block(q), 523);
                assert_eq!(
                    sim.world.tile_tag(q).unwrap().get_int("lifetime"),
                    Some(age)
                );
            }
            let boxes = crate::physics::collision_boxes(&sim.world, p(5, 12, 3));
            assert_eq!(boxes[0].min_x, 4. + 0.5 * f64::from(age));
        }
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.world.block(p(4, 12, 3)), 522);
        assert_eq!(sim.world.meta(p(5, 12, 3)), 3);
        // RED-02: ordinary PUSHES terminates testPullLine after one block.
        sim.world.set_block(p(6, 12, 3), STONE, 0);
        sim.world.set_block(p(2, 12, 3), LEVER_COBBLE_STONE, 5);
        for _ in 0..2 {
            sim.step(Default::default()).unwrap();
            assert_eq!(sim.world.block(pos), 523);
            assert_eq!(sim.world.block(p(4, 12, 3)), 523);
        }
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.world.block(pos), 521);
        assert_eq!(sim.world.block(p(6, 12, 3)), STONE);
        assert_eq!(sim.world.block(p(4, 12, 3)), PLANKS_OAK);
        assert_eq!(sim.world.block(p(5, 12, 3)), AIR);
        sim.world.set_block(p(2, 7, 2), 490, 0);
        sim.player.position = DVec3::new(2.5, 7., 2.5);
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.world.meta(p(2, 7, 2)) & 1, 1);
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(4.5, 7., 4.5);
        sim.player.pitch = 35.;
        sim.player.gamemode = crate::player::Gamemode::Creative;
        sim.select_creative(CACTUS);
        let root = p(4, 7, 6);
        let soil = root.offset(Direction::Down);
        let use_cactus = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        sim.world.set_block(soil, STONE, 0);
        sim.step(use_cactus.clone()).unwrap();
        assert_eq!(sim.world.block(root), AIR);

        sim.world.set_block(soil, SAND, 0);
        sim.step(use_cactus).unwrap();
        assert_eq!(sim.world.block(root), CACTUS);

        sim.world.set_block(root.offset(Direction::East), STONE, 0);
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.world.block(root), AIR);
    }
}

#[test]
fn simulation_sky_seasons_and_debug_worlds() {
    {
        use crate::seasons::{SEASON_TICKS, Season};
        let mut s = SeasonState::new(SEASON_TICKS / 2);
        assert_eq!(s.season(), Season::Spring);
        assert_eq!(s.day_length(), 0.5);
        s.time += SEASON_TICKS;
        assert_eq!(s.season(), Season::Summer);
        assert_eq!(s.day_length(), 0.6);
        s.time = SEASON_TICKS * 3 + SEASON_TICKS / 2;
        assert_eq!(s.season(), Season::Winter);
        assert_eq!(s.day_length(), 0.3);
        s.time = 6000;
        assert_eq!(s.sky_darkness(0.), 0);
        assert_eq!(s.ambient_brightness(0.), 1.);
        s.time = 18000;
        assert_eq!(s.sky_darkness(0.), 11);
        // TIME-02: Java's signed remainder keeps Spring with negative progress.
        s.time = -24000;
        assert_eq!(s.season(), Season::Spring);
        assert_eq!(s.progress(), -24000. / SEASON_TICKS as f32);
        s.time = -SEASON_TICKS * 4 - 1;
        assert_eq!(s.season(), Season::Spring);
        assert_eq!(s.progress(), -1. / SEASON_TICKS as f32);
    }
    {
        let mut s = Sim::new(flat()).unwrap();
        s.seasons.time = 6000;
        let day = s.atmosphere(12);
        assert_eq!(day.celestial_angle, 0.);
        assert_eq!(day.sky_color, [123., 175., 255.].map(|v| v / 255.));
        assert_eq!(day.fog_color, [0.; 3]);
        assert_eq!(day.star_brightness, 0.);
        assert_eq!(day.sunrise_sunset_color, Some([0.; 4]));
        assert_eq!(day.cloud_height, 236.);
        s.step(Default::default()).unwrap();
        assert_ne!(s.atmosphere(12).cloud_offset, day.cloud_offset);
        s.seasons.time = 18000;
        assert_eq!(s.atmosphere(12).star_brightness, 1.);
        for a in [0.25, 0.75] {
            let [r, g, b, alpha] = atmosphere::sunrise_sunset_color(a).unwrap();
            assert!(r > g && g > b && alpha > 0.99);
        }
        assert_eq!(
            atmosphere::fog_color(0., day.sky_color, 12, true),
            [0.02, 0.02, 0.2]
        );
    }
    {
        let mut sim = Sim::new(World::new(12345, WorldType::Debug)).unwrap();
        sim.execute_command("/gamerule doMobSpawning false");
        sim.player.gamemode = crate::Gamemode::Creative;
        let sand = p(8, 100, 8);
        sim.world.set_block(sand, SAND, 0);
        sim.seasons.time = 17_990;
        for _ in 0..20 {
            sim.step(InputFrame::default()).unwrap();
        }
        assert_eq!(sim.seasons.time, 18_010);
        assert_eq!(sim.sky_darkness(0.), 0);
        assert_eq!(sim.world.block(sand), 0);
        for seed in 0..16 {
            let mut weather = crate::weather::WeatherManager::new(WorldType::Debug);
            let mut rng = bta_core::rng::JavaRandom::new(seed);
            weather.override_weather(Weather::Clear, 1, 1.);
            for _ in 0..3 {
                weather.tick(WorldType::Debug, sim.seasons.season(), true, &mut rng);
            }
            let next = weather.snapshot().next;
            assert!(next.is_none_or(|w| w == Weather::Clear), "{next:?}");
        }
    }
}

#[test]
fn simulation_commands_rules_and_world_bounds() {
    // HEAL-07: raw healing counts changed mobs and can revive a fresh corpse.
    {
        use crate::entities::{MobSpecies, WorldEntityKind};
        let mut sim = Sim::new(flat()).unwrap();
        let id = sim.entities.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Pig),
            DVec3::ZERO,
            DVec3::ZERO,
        );
        sim.entities
            .data_mut(id)
            .unwrap()
            .insert("Health".into(), bta_core::nbt::NbtTag::Short(0));
        sim.player.damage(20);
        assert_eq!(sim.command_heal(&format!("entity.{id}"), 3), Some(1));
        assert!(sim.player.dead);
        assert_eq!(sim.command_heal("@e", 0), Some(0));
        assert_eq!(sim.command_heal("@e", 32769), None);
        assert_eq!(sim.command_heal("@e", 32768), Some(2));
        assert_eq!(sim.command_heal("@e", 1), Some(0));
        assert!(!sim.player.dead);
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        let old = sim.player.position;
        sim.execute_command("/tp NaN 4 0");
        assert_eq!(sim.player.position, old);
        sim.execute_command("/tp ~1 ~ ~-3");
        assert_eq!(sim.player.position, old + DVec3::new(1., 0., -3.));
        sim.execute_command("/time set 42");
        sim.execute_command("/gamerule doDaylightCycle false");
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.seasons.time, 42);
        sim.execute_command("/give minecraft:block/planks_oak 5");
        assert_eq!(sim.inventory.held(), Some(ItemStack::new(PLANKS_OAK, 5)));
        sim.execute_command("/clear");
        assert!(sim.inventory.held().is_none());
        sim.execute_command("/setblock 2 12 2 stone 3");
        assert_eq!(
            (sim.world.block(p(2, 12, 2)), sim.world.meta(p(2, 12, 2))),
            (STONE, 3)
        );
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.execute_command("/fill 4 30 3 3 30 1 stone 5");
        for x in 3..=4 {
            for z in 1..=3 {
                let pos = p(x, 30, z);
                assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (STONE, 5));
            }
        }
        sim.execute_command("/difficulty peaceful");
        assert_eq!(sim.world.difficulty, 0);
        sim.execute_command("/score set 12");
        sim.execute_command("/score add -2");
        assert_eq!(sim.player.score, 10);
        sim.player.health = 3;
        sim.execute_command("/heal");
        assert_eq!(sim.player.health, 20);
        sim.execute_command("/gamerule doInstantHealing true");
        sim.player.health = 3;
        sim.player.position = DVec3::new(1., 80., 1.);
        sim.inventory.slots[0] = Some(ItemStack::new(FOOD_VENISON_COOKED, 1));
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!((sim.player.health, sim.player.queued_healing()), (15, 0));
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        for (value, advances) in [
            (Tag::Byte(2), true),
            (Tag::Byte(-1), true),
            (Tag::Byte(0), false),
            (Tag::String("false".into()), true),
            (Tag::Int(0), true),
        ] {
            let mut sim = Sim::new(flat()).unwrap();
            sim.game_rules
                .insert("doDaylightCycle".into(), value.clone());
            let before = sim.seasons.time;
            sim.step(Default::default()).unwrap();
            assert_eq!(sim.seasons.time != before, advances, "{value:?}");
        }
    }
    {
        let mut w = World::new(12345, WorldType::Empty);
        for x in [-2_000_001, -2_000_000, 2_000_000] {
            w.ensure_chunk(ChunkPos { x, z: 0 }).unwrap();
            w.ensure_chunk(ChunkPos { x: 0, z: x }).unwrap();
        }
        for (v, inside) in [
            (32_000_000, true),
            (32_000_001, false),
            (-32_000_000, true),
            (-32_000_001, false),
        ] {
            for q in [p(v, 64, 3), p(3, 64, v)] {
                assert_eq!(w.set_block(q, STONE, 0), inside, "{q:?}");
                assert_eq!(w.block(q) == STONE, inside, "{q:?}");
            }
            let at = f64::from(v);
            for q in [DVec3::new(at, 64., 0.), DVec3::new(0., 64., at)] {
                assert_eq!(crate::save_state::in_world(q), inside);
            }
        }
        assert!(crate::save_state::in_world(DVec3::Y * 4e7));
    }
    {
        let dir = std::env::temp_dir().join(format!("bta-surrounded-{}", std::process::id()));
        let mut w = World::create_new(&dir, "Surrounded", 12345, WorldType::Flat).unwrap();
        let check = |w: &World| {
            for x in -5..=5 {
                for z in -5..=5 {
                    let all = (-2..=2).all(|dx| {
                        (-2..=2).all(|dz| {
                            w.has_chunk(ChunkPos {
                                x: x + dx,
                                z: z + dz,
                            })
                        })
                    });
                    assert_eq!(w.surrounded(ChunkPos { x, z }), all, "{x} {z}");
                }
            }
        };
        for x in -3..=3 {
            for z in -3..=3 {
                w.ensure_chunk(ChunkPos { x, z }).unwrap();
            }
        }
        check(&w);
        let again = w.chunk_data(ChunkPos { x: 1, z: 1 }).unwrap();
        w.insert_chunk(again, false);
        check(&w);
        w.unload_chunks(|c| c.x.abs_diff(1) <= 2 && c.z.abs_diff(0) <= 2)
            .unwrap();
        check(&w);
        drop(w);
        std::fs::remove_dir_all(dir).unwrap();
    }
    {
        use crate::sim::farming::has_random_tick;
        let mut w = World::new(12345, WorldType::OverworldDefault);
        let check = |w: &World, c: ChunkPos| {
            let (mut seed, mut expected) = (99, Vec::new());
            for draw in 0..16 * 64 {
                seed = i32::wrapping_mul(seed, 3).wrapping_add(1013904223);
                let v = seed >> 2;
                let q = p(
                    c.x * 16 + (v & 15),
                    (v / 4096) & (15 + draw / 64 * 16),
                    c.z * 16 + ((v / 256) & 15),
                );
                if has_random_tick(w.block(q)) {
                    expected.push(q);
                }
            }
            let (mut draw, mut lcg) = (0, 99);
            let found: Vec<_> =
                std::iter::from_fn(|| w.next_random_tick(c, 64, &mut draw, &mut lcg)).collect();
            assert_eq!(found, expected);
            assert_eq!(lcg, seed);
            found.len()
        };
        let mut natural = 0;
        for x in 0..5 {
            for z in 0..5 {
                let c = ChunkPos { x, z };
                w.ensure_chunk(c).unwrap();
                natural += check(&w, c);
            }
        }
        assert!(natural > 0);
        let c = ChunkPos { x: 3, z: 2 };
        let natural = check(&w, c);
        for y in 200..216 {
            for x in 0..16 {
                for z in 0..16 {
                    w.set_block(p(c.x * 16 + x, y, c.z * 16 + z), GRASS, 0);
                }
            }
        }
        assert!(check(&w, c) > natural);
        w.set_block_table(w.blocks.clone());
        assert!(check(&w, c) > natural);
        let saved = w.chunk_data(c).unwrap();
        w.insert_chunk(saved, false);
        assert!(check(&w, c) > natural);
    }
}
