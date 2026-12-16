//! World rules that `Sim` applies to mobs, items and explosions.

use super::*;
use crate::entities::{Blast, BlastSource};
use bta_core::nbt::NbtTag as Tag;

fn flat() -> Sim {
    let mut w = World::new(12345, WorldType::Flat);
    w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
    let mut s = Sim::new(w).unwrap();
    s.player.position = DVec3::new(30.5, 4., 30.5);
    s
}
fn stone_box(s: &mut Sim) {
    for x in 4..12 {
        for z in 4..12 {
            for y in 1..4 {
                s.world.set_block(BlockPos { x, y, z }, STONE, 0);
            }
        }
    }
}
fn broken(s: &Sim) -> bool {
    s.world.block(BlockPos { x: 8, y: 3, z: 8 }) != STONE
}

/// SIM-19: mob blasts follow `doMobGriefing`, ownerless blasts follow
/// `doExplosionGriefing` and player blasts always break blocks.
#[test]
fn explosions_random_ticks_and_drop_lifetimes() {
    // BLAST-04: pinned World.getSeenPercent returns 0 for the two
    // non-solid blocks as well as stone, and 1 for the air control.
    {
        let mut s = flat();
        let eye = DVec3::new(7.5, 10.25, 8.5);
        let pos = DVec3::new(9.5, 10.25, 8.5);
        let b = crate::Aabb {
            min_x: 9.4,
            min_y: 10.2,
            min_z: 8.45,
            max_x: 9.6,
            max_y: 10.3,
            max_z: 8.55,
        };
        for id in [AIR, TORCH_COAL, FLOWER_YELLOW, STONE] {
            s.world.set_block(BlockPos { x: 8, y: 10, z: 8 }, id, 0);
            let (_, v) = crate::explosion::impact(&s.world, eye, 2., pos, b, false).unwrap();
            assert_eq!(v, if id == AIR { DVec3::X } else { DVec3::ZERO }, "{id}");
        }
    }
    // BLAST-01/02/03: ordinary blasts exclude the shooter, cannonballs
    // include it, reach 4.5 blocks, and leave terrain intact.
    {
        use crate::entities::WorldEntityKind::*;
        let mut s = flat();
        let center = DVec3::new(6.5, 11., 6.5);
        let block = BlockPos { x: 5, y: 11, z: 6 };
        s.world.set_block(block, STONE, 0);
        s.player.position = center + DVec3::X * 4.;
        s.player.set_creative(true);
        for kind in [
            PrimedTnt,
            FallingBlock,
            Arrow,
            Egg,
            Dropped(ItemStack::new(STONE, 1)),
        ] {
            s.entities
                .spawn_extended(kind, s.player.position, DVec3::ZERO);
        }
        s.explode_from(
            center,
            1.5,
            Blast {
                source: BlastSource::Cannonball {
                    player: true,
                    mob: None,
                },
                flaming: false,
            },
        );
        assert_eq!(s.world.block(block), STONE);
        assert!((s.player.velocity.x - 10. / 9.).abs() < 1e-10);
        assert!(s.player.velocity.y > 0.);
        let mut count = 0;
        for e in s.extended_entities() {
            assert!((e.velocity.x - 10. / 9.).abs() < 1e-10);
            count += 1;
        }
        assert_eq!(count, 5);
        s.player.velocity = DVec3::ZERO;
        s.explode_from(
            center,
            3.,
            Blast {
                source: BlastSource::Player,
                flaming: false,
            },
        );
        assert_eq!(s.player.velocity, DVec3::ZERO);
    }
    // SIM-20: drops use the explosion cause even with no player tool.
    {
        let mut s = flat();
        let p = BlockPos { x: 8, y: 8, z: 8 };
        let item = ItemStack::new(PLANKS_OAK, 5);
        s.world.set_block(p, DISPENSER, 2);
        let mut dispenser = s.world.container(p).unwrap();
        *dispenser.slot_mut(0, true).unwrap() = Some(item);
        s.world.set_container(p, dispenser);
        s.world.set_block(p.offset(Direction::East), LAYER_SNOW, 3);
        s.explode_from(
            effects::center(p),
            5.,
            Blast {
                source: BlastSource::World,
                flaming: false,
            },
        );
        let drops: Vec<_> = s
            .entities
            .render_states()
            .filter_map(|e| match e.kind {
                EntityKind::Dropped(stack) => Some(stack),
                _ => None,
            })
            .collect();
        for expected in [
            item,
            ItemStack::new(DISPENSER, 1),
            ItemStack::new(AMMO_SNOWBALL, 4),
        ] {
            assert!(
                drops.contains(&expected),
                "{expected:?} absent from {drops:?}"
            );
        }
    }

    {
        let center = DVec3::new(8.5, 4., 8.5);
        let cases = [
            (BlastSource::Mob(None), "doMobGriefing", false),
            (BlastSource::Mob(None), "doExplosionGriefing", true),
            (BlastSource::World, "doExplosionGriefing", false),
            (BlastSource::World, "doMobGriefing", true),
            (BlastSource::Player, "doMobGriefing", true),
            (BlastSource::Player, "doExplosionGriefing", true),
        ];
        for (source, rule, breaks) in cases {
            let mut s = flat();
            stone_box(&mut s);
            s.game_rules.insert(rule.into(), Tag::Byte(0));
            s.explode_from(
                center,
                3.,
                Blast {
                    source,
                    flaming: false,
                },
            );
            assert_eq!(broken(&s), breaks, "{source:?} with {rule} off");
        }
    }
    {
        let mut s = flat();
        stone_box(&mut s);
        let blast = Blast {
            source: BlastSource::World,
            flaming: true,
        };
        s.explode_from(DVec3::new(8.5, 4., 8.5), 3., blast);
        let fires = (0..16)
            .flat_map(|x| (0..16).flat_map(move |z| (0..8).map(move |y| BlockPos { x, y, z })))
            .filter(|&p| s.world.block(p) == FIRE)
            .count();
        assert!(fires > 0);
        let mut s = flat();
        stone_box(&mut s);
        s.explode_from(
            DVec3::new(8.5, 4., 8.5),
            3.,
            Blast {
                flaming: false,
                ..blast
            },
        );
        assert!((0..8).all(|y| s.world.block(BlockPos { x: 8, y, z: 8 }) != FIRE));
    }
    {
        for (rule, draws) in [(None, 4), (Some(1), 1), (Some(0), 0)] {
            let mut s = flat();
            if let Some(n) = rule {
                s.game_rules.insert("randomTickSpeed".into(), Tag::Int(n));
            }
            s.cave_sound_counter = 1;
            let mut expect = s.random_lcg;
            for _ in 0..1 + 16 * draws {
                expect = expect.wrapping_mul(3).wrapping_add(1013904223);
            }
            s.grow_random_blocks();
            assert_eq!(s.random_lcg, expect, "{rule:?}");
        }
    }
    {
        let mut s = flat();
        s.player.position = DVec3::new(8.5, 4., 8.5);
        s.inventory.slots[0] = Some(ItemStack::new(STONE, 1));
        s.step(InputFrame {
            commands: vec![InputCommand::DropItem],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.entities.item_lifetimes(), vec![14400]);
        s.game_rules
            .insert("playerItemDespawnDelay".into(), Tag::Int(5));
        s.throw_player_stack(ItemStack::new(STONE, 1));
        assert_eq!(s.entities.item_lifetimes(), vec![14400, 100]);
    }
    {
        use crate::entities::item_expired;
        assert!(!item_expired(11999, 12000));
        let gone = (12000..12030)
            .find(|&age| item_expired(age, 12000))
            .unwrap();
        assert!(gone <= 12020);
    }
}

fn asleep_at(time: i64, weather: Weather, ticks: u16, power: f32) -> Sim {
    let mut s = flat();
    let head = BlockPos { x: 8, y: 4, z: 8 };
    s.world.set_block(head, 610, 4);
    s.player.sleeping = true;
    s.player.sleep_pos = Some(head);
    s.player.sleep_ticks = ticks;
    s.seasons.time = time;
    s.weather_manager.override_weather(weather, 10000, power);
    s
}

/// SIM-40: daylight wakes a sleeper at once, except in a storm.
#[test]
fn sleep_peaceful_regen_and_sprinting_rules() {
    // SIM-23: exercise game-rule propagation through Sim, including Java's
    // inclusive forward threshold and a rule change during a sprint.
    {
        let mut s = grounded_player();
        for (allowed, forward, sprint, expected) in [
            (false, 1., true, false),
            (true, 0.8, true, true),
            (true, 0.8, false, true),
            (true, 0.799, false, false),
            (true, 1., true, true),
            (false, 1., false, false),
        ] {
            s.game_rules
                .insert("allowSprinting".into(), Tag::Byte(i8::from(allowed)));
            s.step(InputFrame {
                forward,
                sprint,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(s.player.sprinting, expected, "{allowed} {forward} {sprint}");
        }
    }

    {
        for (weather, wakes) in [
            (Weather::Clear, true),
            (Weather::Rain, true),
            (Weather::Snow, true),
            (Weather::Storm, false),
        ] {
            // Light weather: the sky stays bright enough to count as day.
            let mut s = asleep_at(6000, weather, 10, 0.);
            assert!(s.sky_darkness(0.) < 4);
            s.tick_sleep();
            assert_eq!(!s.player.sleeping, wakes, "{weather:?}");
            assert_eq!(s.seasons.time, 6000);
        }
    }
    {
        for (weather, cleared) in [
            (Weather::Rain, true),
            (Weather::Storm, true),
            (Weather::Snow, false),
        ] {
            let mut s = asleep_at(18000, weather, 99, 1.);
            s.tick_sleep();
            assert!(!s.player.sleeping);
            assert!(s.seasons.time > 18000);
            let now = s.weather().current;
            assert_eq!(now == Weather::Clear, cleared, "{weather:?} -> {now:?}");
        }
    }
    {
        let mut s = flat();
        let ground = (0..64)
            .rev()
            .find(|&y| s.world.block(BlockPos { x: 8, y, z: 8 }) != AIR)
            .unwrap();
        s.player.position = DVec3::new(8.5, f64::from(ground + 1), 8.5);
        s.player.grounded = true;
        s.player.health = 10;
        s.world.difficulty = 0;
        let input = InputFrame::default();
        for _ in 0..19 {
            s.player.tick(&s.world, &input);
        }
        assert_eq!(s.player.health, 10);
        s.player.tick(&s.world, &input);
        assert_eq!(s.player.health, 11);
        for _ in 0..40 {
            s.player.tick(&s.world, &input);
        }
        assert_eq!(s.player.health, 13);
        s.world.difficulty = 2;
        for _ in 0..40 {
            s.player.tick(&s.world, &input);
        }
        assert_eq!(s.player.health, 13);
    }
    {
        let mut s = grounded_player();
        walk(&mut s, 1., true);
        assert!(!s.player.sprinting, "allowSprinting defaults to false");

        s.player.allow_sprinting = true;
        walk(&mut s, 1., true);
        assert!(s.player.sprinting);
        walk(&mut s, 0., false);
        assert!(!s.player.sprinting);

        // Double-tap forward: press, release, press again within seven ticks.
        let mut s = grounded_player();
        s.player.allow_sprinting = true;
        walk(&mut s, 1., false);
        assert!(!s.player.sprinting);
        walk(&mut s, 0., false);
        walk(&mut s, 1., false);
        assert!(s.player.sprinting);
        // Holding forward keeps the sprint without the key.
        for _ in 0..5 {
            walk(&mut s, 1., false);
        }
        assert!(s.player.sprinting);

        // A slow second tap does nothing.
        let mut s = grounded_player();
        s.player.allow_sprinting = true;
        walk(&mut s, 1., false);
        for _ in 0..8 {
            walk(&mut s, 0., false);
        }
        walk(&mut s, 1., false);
        assert!(!s.player.sprinting);
    }
}

fn grounded_player() -> Sim {
    let mut s = flat();
    let ground = (0..64)
        .rev()
        .find(|&y| s.world.block(BlockPos { x: 8, y, z: 8 }) != AIR)
        .unwrap();
    s.player.position = DVec3::new(8.5, f64::from(ground + 1), 8.5);
    s.player.grounded = true;
    // Entity.move reports the ground once gravity pushes into it.
    for _ in 0..2 {
        walk(&mut s, 0., false);
    }
    assert!(s.player.grounded);
    s
}
fn walk(s: &mut Sim, forward: f32, sprint: bool) {
    let input = InputFrame {
        forward,
        sprint,
        ..Default::default()
    };
    s.player.tick(&s.world, &input);
}

// HAZ-11: sleeping and riding a seat still run living-entity base ticks.
#[test]
fn player_hazards_acid_and_cave_ambience() {
    {
        let mut s = asleep_at(18000, Weather::Clear, 0, 0.);
        s.player.fire_ticks = 20;
        s.step(InputFrame::default()).unwrap();
        assert_eq!((s.player.health, s.player.fire_ticks), (19, 19));
        assert!(!s.player.sleeping);
        assert_eq!(s.world.meta(BlockPos { x: 8, y: 4, z: 8 }) & 4, 0);
    }
    {
        let mut s = flat();
        let seat = BlockPos { x: 8, y: 10, z: 8 };
        s.world.set_block(seat, 611, 228);
        assert!(s.set_seat(seat, true));
        // The live camera hands its absolute angles to the simulation each tick.
        for (yaw, pitch) in [(3., 1.5), (6., 3.), (9., 4.5), (12., 6.)] {
            s.step(InputFrame {
                yaw: Some(yaw),
                pitch: Some(pitch),
                ..Default::default()
            })
            .unwrap();
            assert_eq!((s.player.yaw, s.player.pitch), (yaw, pitch));
            assert_eq!(s.player.position, effects::center(seat));
        }
        s.step(InputFrame::default()).unwrap();
        assert_eq!((s.player.yaw, s.player.pitch), (12., 6.));
    }
    {
        let mut s = flat();
        let seat = BlockPos { x: 8, y: 4, z: 8 };
        s.world.set_block(seat, 611, 0);
        s.seated = Some(seat);
        s.player.position = effects::center(seat);
        let eye = BlockPos::from_coords(s.player.eye().to_array());
        s.world.set_block(eye, FLUID_WATER_STILL, 0);
        s.player.air_supply = 1;
        for _ in 0..21 {
            s.step(InputFrame::default()).unwrap();
        }
        assert_eq!(s.player.health, 18);
        assert_eq!(s.player.air_supply, 0);
        assert_eq!(s.player.position, effects::center(seat));
    }
    {
        let mut s = flat();
        s.player.position = DVec3::new(8.8, 7.36, 8.8);
        s.world.set_block(BlockPos { x: 9, y: 9, z: 9 }, STONE, 0);
        s.player.tick_body(
            &s.world,
            &InputFrame::default(),
            Weather::Clear,
            crate::player::Travel::Stationary,
            false,
        );
        assert_eq!(s.player.health, 19);
    }
    {
        use crate::player::Travel;
        for (kind, travel, health) in [
            (WorldType::Flat, Travel::Normal, 20),
            (WorldType::OverworldHell, Travel::Normal, 19),
            (WorldType::Nether, Travel::Boat, 20),
            (WorldType::NetherSkyblock, Travel::Normal, 19),
            (WorldType::NetherBeta173, Travel::Normal, 19),
        ] {
            let mut s = flat();
            s.world.generator.world_type = kind;
            s.player.position = DVec3::new(8.5, 7., 8.5);
            s.world
                .set_block(BlockPos { x: 8, y: 7, z: 8 }, FLUID_WATER_STILL, 0);
            s.player.tick_body(
                &s.world,
                &InputFrame::default(),
                Weather::Clear,
                travel,
                false,
            );
            assert_eq!(s.player.health, health);
        }
    }
    {
        let mut s = flat();
        let seat = BlockPos { x: 8, y: 7, z: 8 };
        s.world.set_block(seat, 611, 0);
        s.seated = Some(seat);
        s.player.position = effects::center(seat);
        s.world
            .set_block(BlockPos { y: 8, ..seat }, FLUID_ACID_STILL, 0);
        s.player.armor = [16438, 16439, 16440, 16441].map(|id| Some(ItemStack::new(id, 1)));
        s.inventory.slots[10] = Some(ItemStack::new(16385, 1));
        s.inventory.slots[35] = Some(ItemStack::new(16404, 1));
        for (pick, sword, armor) in [(2, 4, 3), (5, 9, 7), (8, 14, 11), (12, 21, 16)] {
            for _ in 0..20 {
                s.step(InputFrame::default()).unwrap();
            }
            assert_eq!(s.player.health, 20);
            assert_eq!(s.inventory.slots[10].unwrap().meta, pick);
            assert_eq!(s.inventory.slots[35].unwrap().meta, sword);
            assert_eq!(s.player.armor.map(|a| a.unwrap().meta), [armor; 4]);
        }
    }
    {
        use super::farming::cave_cue_in_range;
        let feet = DVec3::new(0.5, 10., 0.5);
        // A cell three blocks above the feet: Java plays it, the eye (1.62 up) is too close.
        let cell = DVec3::new(0.5, 13.0, 0.5);
        assert!(cave_cue_in_range(cell, feet));
        assert!(!cave_cue_in_range(cell, feet + DVec3::Y * 1.62));
        assert!(!cave_cue_in_range(feet + DVec3::new(2., 0., 0.), feet));
        assert!(cave_cue_in_range(feet + DVec3::new(2.01, 0., 0.), feet));
        assert!(cave_cue_in_range(feet + DVec3::new(7.99, 0., 0.), feet));
        assert!(!cave_cue_in_range(feet + DVec3::new(8., 0., 0.), feet));
    }
}
