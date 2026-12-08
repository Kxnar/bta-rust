use super::*;

#[test]
fn gravity_step_and_raycast() {
    let mut w = flat();
    let mut player = Player::new(DVec3::new(3.5, 12., 3.5));
    player.tick(&w, &InputFrame::default());
    assert_eq!(player.velocity.y, -0.08 * 0.98);
    for _ in 0..40 {
        player.tick(&w, &InputFrame::default());
    }
    assert_eq!(player.position.y, 7.);
    assert!(player.grounded);
    w.set_block(p(3, 7, 5), SLAB_COBBLE_STONE, 0);
    let ahead = InputFrame {
        forward: 1.,
        ..Default::default()
    };
    for _ in 0..10 {
        player.tick(&w, &ahead);
        if player.position.y > 7. {
            break;
        }
    }
    assert_eq!(player.position.y, 7.5);
    let hit = physics::raycast_block(&w, DVec3::new(3.5, 8.5, 5.5), -DVec3::Y, 4.5).unwrap();
    assert_eq!(
        (hit.pos, hit.face, hit.distance),
        (p(3, 7, 5), Direction::Up, 1.)
    );
    assert!(physics::raycast_block(&w, DVec3::new(3.5, 8.5, 5.5), -DVec3::Y, 0.99).is_none());
    w.set_block(p(3, 7, 6), STONE, 0);
    w.set_block(p(3, 8, 6), STONE, 0);
    for _ in 0..25 {
        player.tick(&w, &ahead);
    }
    assert!(player.position.z <= 5.7 + 1e-9);
}

#[test]
fn creative_attack_repeats_every_four_ticks_and_resets_on_release() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.position = DVec3::new(3.5, 7., 3.5);
    sim.player.set_creative(true);
    for z in 5..8 {
        sim.world.set_block(p(3, 8, z), STONE, 0);
    }
    let attack = InputFrame {
        attack_held: true,
        ..Default::default()
    };
    for tick in 0..5 {
        let events = sim.step(attack.clone()).unwrap();
        assert_eq!(
            events
                .iter()
                .any(|e| matches!(e, SimEvent::BlockBroken { .. })),
            tick % 4 == 0
        );
    }
    sim.step(Default::default()).unwrap();
    let events = sim.step(attack).unwrap();
    assert!(events.contains(&SimEvent::BlockBroken {
        pos: p(3, 8, 7),
        id: STONE
    }));
}

#[test]
fn swimming_player_can_exit_onto_sand() {
    let mut world = flat();
    for z in 2..5 {
        world.set_block(p(3, 7, z), FLUID_WATER_STILL, 0);
    }
    for z in 5..9 {
        world.set_block(p(3, 7, z), SAND, 0);
    }
    let mut player = Player::new(DVec3::new(3.5, 7., 3.5));
    let input = InputFrame {
        forward: 1.,
        jump: true,
        ..Default::default()
    };
    for _ in 0..80 {
        player.tick(&world, &input);
        if player.position.z > 5.3 && player.position.y >= 8. {
            return;
        }
    }
    panic!("player stalled at {:?}", player.position);
}

#[test]
fn huge_entity_motion_is_zeroed_and_large_sweeps_stop() {
    use bta_core::nbt::NbtTag as Tag;
    let mut sim = Sim::new(flat()).unwrap();
    let doubles = |values: [f64; 3]| Tag::List {
        elem_tag: 6,
        items: values.into_iter().map(Tag::Double).collect(),
    };
    // SAVE-08: Entity.load zeroes each component above ten instead of clamping.
    let entity = Tag::compound([
        ("id", Tag::String("minecraft:pig".into())),
        ("Pos", doubles([4.5, 25., 4.5])),
        ("Motion", doubles([1e9, -3., -10.000_001])),
    ]);
    assert!(sim.entities.load(&entity));
    let records = sim.entities.records();
    let saved = &records[&ChunkPos::default()][0];
    assert_eq!(
        crate::save_state::vector(saved, "Motion"),
        Some(DVec3::new(0., -3., 0.))
    );
    // Exactly ten (and a value that rounds to ten as a float) is kept.
    let edge = Tag::compound([("Motion", doubles([10., -10.000_000_1, 9.5]))]);
    assert_eq!(
        crate::save_state::motion(&edge),
        DVec3::new(10., -10.000_000_1, 9.5)
    );
    let huge = DVec3::new(1e9, 0., -1e9);
    assert_eq!(
        physics::move_body(&sim.world, sim.player.bounds(), huge, false, 0.).delta,
        DVec3::ZERO
    );
    assert!(physics::obstacles(&sim.world, sim.player.bounds().expand(1e9, 0., 1e9)).is_empty());
}

#[test]
fn fall_damage_air_and_respawn() {
    let mut sim = Sim::new(flat()).unwrap();
    let spawn = sim.player.position;
    // The landing tick uses distance accumulated on previous airborne ticks.
    sim.player.position = DVec3::new(4.5, 7.1, 4.5);
    sim.player.velocity.y = -0.2;
    sim.player.fall_distance = 6.25;
    sim.step(Default::default()).unwrap();
    assert_eq!((sim.player.health, sim.player.fall_distance), (16, 0.));
    sim.player.set_creative(true);
    sim.player.fall_distance = 100.;
    sim.step(Default::default()).unwrap();
    assert_eq!((sim.player.health, sim.player.fall_distance), (16, 0.));

    let mut player = Player::new(DVec3::new(4.5, 7., 4.5));
    for y in 7..=9 {
        sim.world.set_block(p(4, y, 4), FLUID_WATER_STILL, 0);
    }
    for _ in 0..300 {
        player.tick(&sim.world, &Default::default());
    }
    assert_eq!((player.air_supply, player.health), (0, 20));
    for _ in 0..20 {
        player.tick(&sim.world, &Default::default());
    }
    assert_eq!((player.air_supply, player.health), (0, 18));
    player.position.x += 2.;
    player.tick(&sim.world, &Default::default());
    assert_eq!(player.air_supply, 300);
    sim.player = player;
    sim.player.invulnerable_ticks = 0;
    sim.player.damage(40);
    assert!(sim.player.dead);
    sim.step(InputFrame {
        commands: vec![InputCommand::Respawn],
        ..Default::default()
    })
    .unwrap();
    assert!(!sim.player.dead);
    assert_eq!(sim.player.health, 20);
    assert_eq!(sim.player.position, spawn);
}

#[test]
fn food_heals_on_the_item_clock_and_cake_is_sliced() {
    let mut s = Sim::new(flat()).unwrap();
    s.player.position = DVec3::new(4.5, 7., 4.5);
    s.player.health = 10;
    s.inventory.slots[0] = Some(ItemStack::new(FOOD_APPLE, 2));
    let use_item = InputFrame {
        use_pressed: true,
        ..Default::default()
    };
    s.step(use_item.clone()).unwrap();
    assert_eq!(s.player.remaining_healing(), 4);
    assert_eq!(s.inventory.held().unwrap().count, 1);
    for _ in 0..7 {
        s.step(Default::default()).unwrap();
    }
    assert_eq!(s.player.health, 10);
    s.step(Default::default()).unwrap();
    assert_eq!(s.player.health, 11);
    for _ in 0..24 {
        s.step(Default::default()).unwrap();
    }
    assert_eq!((s.player.health, s.player.remaining_healing()), (14, 0));
    s.inventory.slots[0] = Some(ItemStack::new(FOOD_COOKIE, 2));
    s.step(use_item.clone()).unwrap();
    assert_eq!(s.player.health, 15);
    s.player.health = 20;
    s.step(use_item.clone()).unwrap();
    assert_eq!(s.inventory.held().unwrap().count, 1);
    s.inventory.slots[0] = Some(ItemStack::new(FOOD_CAKE, 1));
    let cake = p(4, 7, 6);
    s.player.pitch = 35.;
    s.step(use_item.clone()).unwrap();
    assert_eq!(s.world.block(cake), CAKE);
    assert!(s.inventory.held().is_none());
    // As slices disappear the remaining cake occupies the east side.
    s.player.position.x = 4.84;
    for i in 1..=6 {
        s.player.health = 10;
        s.step(use_item.clone()).unwrap();
        assert_eq!(s.player.health, 13);
        if i < 6 {
            assert_eq!(s.world.meta(cake), i);
        } else {
            assert_eq!(s.world.block(cake), AIR);
        }
    }
}

#[test]
fn equipment_and_eight_tick_swing() {
    let mut s = Sim::new(flat()).unwrap();
    s.step(InputFrame {
        attack_held: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        (s.player.swing_progress, s.player.equip_progress),
        (0., 0.4)
    );
    for i in 1..=8 {
        s.step(Default::default()).unwrap();
        assert_eq!(s.player.swing_progress, (i % 8) as f32 / 8.);
        assert_eq!(s.player.prev_swing_progress, (i - 1) as f32 / 8.);
    }
    s.inventory.slots[0] = Some(ItemStack::new(FOOD_APPLE, 1));
    s.step(Default::default()).unwrap();
    assert_eq!(s.player.prev_equip_progress, 1.);
    assert_eq!(s.player.equip_progress, 0.6);
}

#[test]
fn native_armor_swap_absorption_and_save() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.inventory.slots[0] = Some(ItemStack::new(16435, 1)); // Iron chestplate.
    sim.step(InputFrame {
        use_pressed: true,
        ..Default::default()
    })
    .unwrap();
    assert!(sim.inventory.held().is_none());
    assert_eq!(sim.player.armor_points, 4);
    sim.player.damage(20);
    assert!((3..=4).contains(&sim.player.health));
    let before = sim.player.armor;
    let blank = bta_core::nbt::NbtTag::Compound(Default::default());
    let saved = save_state::write_player(&blank, &sim.player, &sim.inventory);
    let mut restored = Player::new(DVec3::ZERO);
    save_state::read_player(&saved, &mut restored, &mut Inventory::default());
    assert_eq!(restored.armor, before);
    assert_eq!(restored.armor_points, 4);
    assert_eq!(restored.health, sim.player.health);
}

/// WORLD-03 / SAVE-13: every registered game mode, and the legacy integer
/// ids, survive the player codec; unresolved values load as Survival.
#[test]
fn player_codec_keeps_every_game_mode() {
    use crate::Gamemode;
    use bta_core::nbt::{Compound, NbtTag as Tag};
    let load = |mode: Tag| {
        let tag = Tag::Compound(Compound::from([("Gamemode".into(), mode)]));
        let mut player = Player::new(DVec3::ZERO);
        save_state::read_player(&tag, &mut player, &mut Inventory::default());
        player
    };
    for mode in [
        Gamemode::Survival,
        Gamemode::Creative,
        Gamemode::Hardcore,
        Gamemode::Adventure,
        Gamemode::Spectator,
    ] {
        let player = load(Tag::String(mode.id().into()));
        assert_eq!(player.gamemode, mode);
        let blank = Tag::Compound(Compound::new());
        let saved = save_state::write_player(&blank, &player, &Inventory::default());
        assert_eq!(saved.get_string("Gamemode"), Some(mode.id()));
    }
    for (legacy, mode) in [
        (0, Gamemode::Survival),
        (1, Gamemode::Creative),
        (2, Gamemode::Hardcore),
        (3, Gamemode::Adventure),
        (4, Gamemode::Spectator),
        (5, Gamemode::Survival),
        (-1, Gamemode::Survival),
    ] {
        assert_eq!(load(Tag::Int(legacy)).gamemode, mode, "legacy {legacy}");
    }
    assert_eq!(
        load(Tag::String("example:mode".into())).gamemode,
        Gamemode::Survival
    );
    // Noclip only restores for a mode with player flight.
    let tag = Tag::Compound(Compound::from([
        ("Gamemode".into(), Tag::Int(4)),
        ("Noclip".into(), Tag::Byte(2)),
    ]));
    let mut player = Player::new(DVec3::ZERO);
    save_state::read_player(&tag, &mut player, &mut Inventory::default());
    assert!(player.flying);
}

/// WORLD-01 / WORLD-40: Hardcore death turns the player into a Spectator,
/// respawning keeps the game mode, and a Spectator takes no damage.
#[test]
fn hardcore_death_becomes_spectator_and_respawn_keeps_mode() {
    use crate::Gamemode;
    let respawn = InputFrame {
        commands: vec![InputCommand::Respawn],
        ..Default::default()
    };
    let mut sim = Sim::new(flat()).unwrap();
    sim.start_new_world(Gamemode::Hardcore);
    sim.player.damage(40);
    sim.step(Default::default()).unwrap();
    assert!(sim.player.dead);
    assert_eq!(sim.player.gamemode, Gamemode::Spectator);
    sim.step(respawn.clone()).unwrap();
    assert!(!sim.player.dead);
    assert_eq!(sim.player.gamemode, Gamemode::Spectator);
    sim.player.damage(40);
    assert_eq!(sim.player.health, 20);

    let mut sim = Sim::new(flat()).unwrap();
    sim.player.set_creative(true);
    sim.player.dead = true;
    sim.player.health = 0;
    sim.step(respawn).unwrap();
    assert_eq!(sim.player.gamemode, Gamemode::Creative);
}

/// WORLD-02: an Adventure world starts with a wooden axe, and mining needs a
/// tool whose strength beats the bare-hand 1.01.
#[test]
fn adventure_needs_a_proper_tool_to_mine() {
    use crate::Gamemode;
    let mut sim = Sim::new(flat()).unwrap();
    sim.start_new_world(Gamemode::Adventure);
    assert_eq!(
        sim.inventory.slots[0],
        Some(ItemStack::new(TOOL_AXE_WOOD, 1))
    );
    sim.player.position = DVec3::new(3.5, 7., 3.5);
    sim.world.set_block(p(3, 8, 5), PLANKS_OAK, 0);
    sim.world.set_block(p(3, 7, 5), PLANKS_OAK, 0);
    let attack = InputFrame {
        attack_held: true,
        ..Default::default()
    };
    // Bare hands never break the planks.
    sim.inventory.select(1);
    for _ in 0..400 {
        sim.step(attack.clone()).unwrap();
    }
    assert_eq!(sim.world.block(p(3, 8, 5)), PLANKS_OAK);
    // The axe does.
    sim.inventory.select(0);
    let mut broken = false;
    for _ in 0..400 {
        broken |= sim
            .step(attack.clone())
            .unwrap()
            .iter()
            .any(|e| matches!(e, SimEvent::BlockBroken { .. }));
    }
    assert!(broken);
}
