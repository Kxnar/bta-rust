use super::*;
use crate::{entities, inventory};

#[test]
fn swimming_squid_pulses_and_pitches_into_motion() {
    use crate::entities::{MobSpecies, WorldEntityKind};
    let mut world = flat();
    for x in 1..15 {
        for z in 1..15 {
            for y in 7..15 {
                world.set_block(p(x, y, z), FLUID_WATER_STILL, 0);
            }
        }
    }
    let mut sim = Sim::new(world).unwrap();
    let start = DVec3::new(8., 11., 8.);
    let id =
        sim.entities
            .spawn_extended(WorldEntityKind::Mob(MobSpecies::Squid), start, DVec3::ZERO);
    let mut saw_pulse = false;
    let mut saw_rest = false;
    let mut swam = false;
    for _ in 0..64 {
        sim.entities.tick_extra(&mut sim.world, &mut sim.player, 0);
        let squid = sim
            .entities
            .extended_entities()
            .find(|e| e.pose.id == id)
            .unwrap();
        saw_pulse |= squid.pose.limb_swing_amount > 0.2;
        saw_rest |= squid.pose.limb_swing_amount == 0.;
        swam |= squid.pose.position.distance(start) > 0.5 && squid.pose.head_pitch < 0.;
    }
    assert!(saw_pulse && saw_rest && swam);
}

#[test]
fn passive_population_and_hostile_pose_roundtrip() {
    use bta_core::nbt::NbtTag as Tag;
    let mut chunk = WorldGenerator::new(17, WorldType::Flat).generate(0, 0);
    for seed in 0..128 {
        entities::populate_animals(&mut chunk, seed);
        if !chunk.entities.is_empty() {
            break;
        }
    }
    assert!((1..=4).contains(&chunk.entities.len()));
    let mut world = flat();
    let mut mobs = entities::Entities::default();
    for tag in &chunk.entities {
        assert!(mobs.load(tag));
    }
    let mut saved = chunk.entities[0].as_compound().unwrap().clone();
    saved.insert("id".into(), Tag::String("minecraft:skeleton".into()));
    saved.insert("HurtTime".into(), Tag::Short(5));
    saved.insert(
        "Motion".into(),
        Tag::List {
            elem_tag: 6,
            items: [0.1, 0., 0.].map(Tag::Double).to_vec(),
        },
    );
    assert!(mobs.load(&Tag::Compound(saved)));
    world.ensure_chunk(ChunkPos { x: 1, z: 0 }).unwrap();
    mobs.tick(
        &world,
        DVec3::new(8., 7., 8.),
        &mut Inventory::default(),
        &inventory::fallback_registry(),
    );
    let state = mobs.hostile_render_states().next().unwrap();
    assert_eq!(state.kind, entities::HostileKind::Skeleton);
    assert_eq!(state.hurt_ticks, 4);
    assert!(state.limb_swing_amount > 0.);
    assert_eq!(state.limb_swing, state.limb_swing_amount);
    assert!(
        mobs.records()
            .values()
            .flatten()
            .any(|t| t.get_string("id") == Some("minecraft:skeleton")
                && t.get_short("HurtTime") == Some(4))
    );
}

#[test]
fn clumping_obeys_range_count_metadata_and_toggle() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.position = DVec3::new(1., 12., 1.);
    for (x, n, meta) in [(8., 6, 0), (9., 5, 0), (8., 2, 1), (12., 2, 0)] {
        sim.entities.spawn(
            EntityKind::Dropped(ItemStack {
                id: FOOD_APPLE,
                count: n,
                meta,
            }),
            DVec3::new(x, 12., 5.),
            DVec3::ZERO,
        );
    }
    sim.item_clumping = false;
    sim.step(Default::default()).unwrap();
    sim.item_clumping = true;
    sim.step(Default::default()).unwrap();
    let stacks: Vec<_> = sim
        .entities
        .render_states()
        .filter_map(|e| match e.kind {
            EntityKind::Dropped(s) => Some((s.count, s.meta)),
            _ => None,
        })
        .collect();
    assert_eq!(stacks, [(8, 0), (3, 0), (2, 1), (2, 0)]);
}
