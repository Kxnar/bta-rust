use super::*;

fn sim() -> Sim {
    let mut world = World::new(12345, WorldType::Flat);
    world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
    Sim::new(world).unwrap()
}
fn p(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos { x, y, z }
}
/// Place a chest the way the placement code does: write it, then join it.
fn place(sim: &mut Sim, at: BlockPos, id: u16, dir: u8, sneak: Option<Direction>) {
    sim.world.set_block(at, id, dir);
    sim.join_chest(at, id, dir, sneak);
}
fn kind(sim: &Sim, at: BlockPos) -> u8 {
    sim.world.meta(at) >> 2 & 3
}

#[test]
fn chest_pairing_and_replacement_rules() {
    {
        let mut sim = sim();
        // North-facing chests join along the x axis.
        place(&mut sim, p(2, 8, 5), 682, 0, None);
        place(&mut sim, p(4, 8, 5), 682, 0, None);
        place(&mut sim, p(3, 8, 5), 682, 0, None);
        assert_eq!(kind(&sim, p(3, 8, 5)), 0);
        assert_eq!(kind(&sim, p(2, 8, 5)), 0);
        assert_eq!(kind(&sim, p(4, 8, 5)), 0);
    }
    {
        let mut sim = sim();
        place(&mut sim, p(2, 8, 5), 682, 0, None);
        place(&mut sim, p(3, 8, 5), 682, 0, None);
        // Java: facing north, a chest to the west makes the new one LEFT.
        assert_eq!(kind(&sim, p(3, 8, 5)), 1);
        assert_eq!(kind(&sim, p(2, 8, 5)), 2);
        assert_eq!(sim.chest_pair(p(3, 8, 5)), Some([p(3, 8, 5), p(2, 8, 5)]));
    }
    {
        let mut sim = sim();
        place(&mut sim, p(2, 8, 5), 682, 0, None);
        // Sneaking on the floor beside a compatible single skips auto-pairing.
        place(&mut sim, p(1, 8, 5), 682, 0, Some(Direction::Up));
        assert_eq!(kind(&sim, p(1, 8, 5)), 0);
        assert_eq!(kind(&sim, p(2, 8, 5)), 0);
        // The new chest would face south (2) but crouching against the east
        // face of a north-facing chest joins it as LEFT/RIGHT with its facing.
        place(&mut sim, p(3, 8, 5), 682, 2, Some(Direction::East));
        assert_eq!(sim.world.meta(p(3, 8, 5)) & 3, 0);
        assert_eq!(kind(&sim, p(3, 8, 5)), 1);
        assert_eq!(kind(&sim, p(2, 8, 5)), 2);
        // A vertical face does not pair when crouching.
        place(&mut sim, p(2, 9, 5), 682, 0, Some(Direction::Up));
        assert_eq!(kind(&sim, p(2, 9, 5)), 0);
    }
    {
        let mut sim = sim();
        place(&mut sim, p(2, 8, 5), 682, 0, None);
        place(&mut sim, p(3, 8, 5), 683, 0x30, None);
        assert_eq!(kind(&sim, p(3, 8, 5)), 1);
        assert_eq!(kind(&sim, p(2, 8, 5)), 2);
        assert_eq!(sim.world.meta(p(3, 8, 5)) & 0xf0, 0x30);
        assert!(sim.chest_pair(p(2, 8, 5)).is_some());
    }
    {
        let mut sim = sim();
        place(&mut sim, p(2, 8, 5), 682, 0, None);
        place(&mut sim, p(3, 8, 5), 683, 0, None);
        sim.world.set_block(p(3, 8, 5), AIR, 0);
        sim.react_to_changes(0);
        assert_eq!(sim.world.block(p(2, 8, 5)), 682);
        assert_eq!(kind(&sim, p(2, 8, 5)), 0);
        assert_eq!(sim.chest_pair(p(2, 8, 5)), None);
    }
}

/// ITEM-10: the spawner wand spawns a mob on a block face in Creative only.
#[test]
fn item10_spawner_wand_spawns_a_pig_on_block_use_in_creative() {
    use crate::physics::RaycastHit;
    let mut sim = sim();
    sim.world.set_block(p(3, 8, 5), 1, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(16536, 1));
    let hit = RaycastHit {
        pos: p(3, 8, 5),
        face: Direction::Up,
        distance: 1.0,
    };
    let before = sim.extended_entities().count();
    // Survival (and sneaking) produce no mob and let the use fall through.
    sim.player.gamemode = crate::player::Gamemode::Survival;
    assert!(!sim.use_spawner_wand(hit));
    sim.player.gamemode = crate::player::Gamemode::Creative;
    sim.player.crouched = true;
    assert!(!sim.use_spawner_wand(hit));
    sim.player.crouched = false;
    assert!(sim.use_spawner_wand(hit));
    assert_eq!(sim.extended_entities().count(), before + 1);
    let spawned = sim.extended_entities().last().unwrap();
    assert_eq!(spawned.pose.position, DVec3::new(3.5, 9.0, 5.5));
    assert_eq!(sim.inventory.held().map(|s| s.id), Some(16536));
}
