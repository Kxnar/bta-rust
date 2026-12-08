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
    assert_eq!(s.player_item_lifetime(), 14400);
    s.game_rules
        .insert("playerItemDespawnDelay".into(), Tag::Int(5));
    assert_eq!(s.player_item_lifetime(), 100);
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
