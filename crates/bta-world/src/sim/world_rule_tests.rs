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
fn explosion_griefing_rules_follow_the_exploder() {
    let center = DVec3::new(8.5, 4., 8.5);
    let cases = [
        (BlastSource::Mob, "doMobGriefing", false),
        (BlastSource::Mob, "doExplosionGriefing", true),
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

/// SIM-20 (fire): flaming blasts light about a third of the cleared floor.
#[test]
fn flaming_explosions_start_fires() {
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

/// SIM-21: each section gets `randomTickSpeed` draws, 4 by default.
#[test]
fn random_ticks_use_the_game_rule() {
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

/// SIM-22: items the player throws last `playerItemDespawnDelay` (12 minutes).
#[test]
fn thrown_items_outlast_world_drops() {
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

/// SIM-22: an expired item blinks out during its fade, at most 20 ticks late.
#[test]
fn expired_items_fade_out_within_twenty_ticks() {
    use crate::entities::item_expired;
    assert!(!item_expired(11999, 12000));
    let gone = (12000..12030)
        .find(|&age| item_expired(age, 12000))
        .unwrap();
    assert!(gone <= 12020);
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
fn daylight_wakes_sleepers_unless_storming() {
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

/// SIM-41: a full night's sleep clears rain and storms but keeps snow.
#[test]
fn sleeping_through_the_night_clears_rain() {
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

/// SIM-17: Peaceful heals a damaged player one point every 20 ticks.
#[test]
fn peaceful_regenerates_health() {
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

/// SIM-23: sprinting needs `allowSprinting` (off by default); then a forward
/// double-tap or the sprint key starts it and letting go of forward stops it.
#[test]
fn sprinting_follows_the_game_rule_and_double_tap() {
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

/// AUDIO-42: the cave ambience range is measured from the feet.
#[test]
fn cave_ambience_measures_from_the_feet() {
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
