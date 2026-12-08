use super::*;
use crate::{entities, inventory};

#[test]
fn skeleton_launches_from_its_hand_toward_the_player_once_per_cooldown() {
    use bta_core::nbt::NbtTag as Tag;
    use entities::{MobSpecies, WorldEntityKind};
    let world = flat();
    let mut mobs = entities::Entities::default();
    let skeleton = DVec3::new(5.5, 7., 5.5);
    let owner = mobs.spawn_extended(
        WorldEntityKind::Mob(MobSpecies::Skeleton),
        skeleton,
        DVec3::ZERO,
    );
    let mut player = crate::Player::new(DVec3::new(5.5, 7., 10.5));
    mobs.update_hostiles(&world, &mut player, 1);
    mobs.update_hostiles(&world, &mut player, 2);

    let mut arrows = mobs
        .extended_entities()
        .filter(|e| e.pose.kind == WorldEntityKind::Arrow);
    let arrow = arrows.next().expect("skeleton fired at visible player");
    assert!(arrows.next().is_none());
    let head = f64::from(MobSpecies::Skeleton.properties().height * 0.85);
    let expected = skeleton + DVec3::new(-0.16, head - 0.1, 0.);
    assert!(arrow.pose.position.distance(expected) < 1e-6);
    assert_eq!(
        arrow.data.get("BtaRustOwner"),
        Some(&Tag::Long(owner as i64))
    );
    assert!(arrow.velocity.z > 0.4 && arrow.velocity.y > 0.);
    assert!(
        (arrow.pose.yaw - arrow.velocity.x.atan2(arrow.velocity.z).to_degrees() as f32).abs()
            < 1e-5
    );
}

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
            EntityKind::Dropped(ItemStack::with_meta(FOOD_APPLE, n, meta)),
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

#[test]
fn dropped_stack_lands_without_rebounding() {
    let world = flat();
    let mut entities = entities::Entities::default();
    let y = (0..16)
        .rev()
        .find(|&y| world.block(p(8, y, 8)) != AIR)
        .unwrap() as f64
        + 1.;
    entities.spawn(
        EntityKind::Dropped(ItemStack::new(DIRT, 1)),
        DVec3::new(8.5, y + 2., 8.5),
        DVec3::ZERO,
    );
    let reg = registry();
    let mut inv = Inventory::default();
    let mut first_ground = None;
    for tick in 1..40 {
        entities.begin_tick();
        entities.tick(&world, DVec3::ZERO, &mut inv, &reg);
        let actor = entities.extended_entities().next().unwrap();
        if (actor.pose.position.y - (y + 0.125)).abs() < 1e-7 {
            first_ground.get_or_insert(tick);
        }
        if first_ground.is_some() {
            assert!((actor.pose.position.y - (y + 0.125)).abs() < 1e-7);
            assert_eq!(actor.velocity.y, 0.);
        }
        assert_eq!(
            entities.interpolated_states(0.25).next().unwrap().age_ticks,
            tick as f32 + 0.25
        );
    }
    assert!(first_ground.is_some());
}

#[test]
fn player_bow_and_flying_butterflies_face_their_direction_of_travel() {
    use entities::{MobSpecies, WorldEntityKind};
    for (yaw, facing) in [
        (0., DVec3::Z),
        (90., DVec3::NEG_X),
        (180., DVec3::NEG_Z),
        (270., DVec3::X),
    ] {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(8., 14., 8.);
        sim.inventory.slots[0] = Some(ItemStack::new(TOOL_BOW, 1));
        sim.inventory.slots[1] = Some(ItemStack::new(16390, 8));
        sim.step(InputFrame {
            yaw: Some(yaw),
            pitch: Some(0.),
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        let arrow = sim
            .extended_entities()
            .find(|e| e.pose.kind == WorldEntityKind::Arrow)
            .unwrap();
        assert!(arrow.velocity.normalize().dot(facing) > 0.99);
        assert!((arrow.pose.position - sim.player.eye()).dot(facing) > 1.);
        let butterfly = sim.entities.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Butterfly),
            DVec3::new(8., 19., 8.),
            facing,
        );
        sim.entities.tick_extra(&mut sim.world, &mut sim.player, 0);
        let insect = sim
            .extended_entities()
            .find(|e| e.pose.id == butterfly)
            .unwrap();
        for pose in [arrow, insect] {
            let (x, z) = f64::from(pose.pose.yaw).to_radians().sin_cos();
            let motion = (pose.velocity * DVec3::new(1., 0., 1.)).normalize();
            assert!(DVec3::new(x, 0., z).dot(motion) > 0.999);
        }
    }
}

#[test]
fn mounted_boat_turns_the_view_only_when_enabled() {
    use crate::entities::WorldEntityKind;
    for enabled in [false, true] {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(4.5, 7.0, 4.5);
        let boat = sim.entities.spawn_extended(
            WorldEntityKind::Boat,
            DVec3::new(4.5, 8.6, 6.0),
            DVec3::ZERO,
        );
        sim.turn_with_vehicle = enabled;
        sim.step(InputFrame {
            yaw: Some(0.0),
            pitch: Some(0.0),
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.mounted_entity(), Some(boat));
        sim.step(InputFrame {
            strafe: 1.0,
            ..Default::default()
        })
        .unwrap();
        let turned = sim.player.yaw;
        assert_eq!(turned > 0.0, enabled);
        sim.step(InputFrame::default()).unwrap();
        if enabled {
            assert!(
                sim.player.yaw > turned,
                "remaining turn is smoothed over later ticks"
            );
        } else {
            assert_eq!(sim.player.yaw, 0.0);
        }
    }
}

/// SAVE-17: a negative `Lifetime` never despawns the item.
#[test]
fn imported_item_with_negative_lifetime_stays() {
    use bta_core::nbt::NbtTag as Tag;
    let mut sim = Sim::new(flat()).unwrap();
    let doubles = |values: [f64; 3]| Tag::List {
        elem_tag: 6,
        items: values.into_iter().map(Tag::Double).collect(),
    };
    let item = |lifetime: i32| {
        Tag::compound([
            ("id", Tag::String("minecraft:item".into())),
            ("Pos", doubles([12.5, 7., 12.5])),
            ("Lifetime", Tag::Int(lifetime)),
            (
                "Item",
                Tag::Compound(save_state::write_stack(ItemStack::new(STONE, 1))),
            ),
        ])
    };
    assert!(sim.entities.load(&item(-1)));
    assert!(sim.entities.load(&item(0)));
    for _ in 0..3 {
        sim.step(InputFrame::default()).unwrap();
    }
    let lifetimes: Vec<_> = sim.entities.records()[&ChunkPos::default()]
        .iter()
        .map(|t| t.get_int("Lifetime"))
        .collect();
    assert_eq!(lifetimes, [Some(-1)]);
}

#[test]
fn falling_block_without_removal_flag_keeps_its_source() {
    // SAVE-36: Java reads a missing `hasRemovedBlock` as true.
    use bta_core::nbt::NbtTag as Tag;
    let mut sim = Sim::new(flat()).unwrap();
    let doubles = |values: [f64; 3]| Tag::List {
        elem_tag: 6,
        items: values.into_iter().map(Tag::Double).collect(),
    };
    let falling = |x: f64, flag: Option<u8>| {
        let mut t = Tag::compound([
            ("id", Tag::String("minecraft:falling_block".into())),
            ("Pos", doubles([x, 12.5, 4.5])),
            ("Tile", Tag::Short(SAND as i16)),
        ]);
        if let (Tag::Compound(c), Some(v)) = (&mut t, flag) {
            c.insert("hasRemovedBlock".into(), Tag::Byte(v as i8));
        }
        t
    };
    sim.world.set_block(p(4, 12, 4), SAND, 0);
    sim.world.set_block(p(8, 12, 4), SAND, 0);
    assert!(sim.entities.load(&falling(4.5, None)));
    assert!(sim.entities.load(&falling(8.5, Some(0))));
    sim.step(InputFrame::default()).unwrap();
    assert_eq!(sim.world.block(p(4, 12, 4)), SAND);
    assert_ne!(sim.world.block(p(8, 12, 4)), SAND);
}
