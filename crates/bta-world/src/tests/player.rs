use super::*;

#[test]
fn player_bounds_movement_and_climbing() {
    // PLAYER-14: Mob.moveEntityWithHeading on every SKATEABLE floor.
    for floor in [ICE, PERMAICE, 823] {
        let mut w = flat();
        w.set_block(p(8, 6, 8), floor, 0);
        let mut skater = Player::new(DVec3::new(8.5, 7., 8.5));
        skater.armor[3] = Some(ItemStack::new(ICE_SKATES, 1));
        skater.velocity.z = 0.1;
        skater.tick(
            &w,
            &InputFrame {
                strafe: 1.,
                ..Default::default()
            },
        );
        assert!(skater.is_skating());
        assert_eq!(skater.velocity.z, 0.1 * 0.99);
        skater.tick(
            &w,
            &InputFrame {
                strafe: -1.,
                ..Default::default()
            },
        );
        assert_eq!(skater.velocity.z, 0.1 * 0.99 * 0.99 + f64::from(0.025f32));
        let speed = skater.velocity.z;
        // Rubyglass is 1/64 below the cell top. Start the braking sample
        // above it so floor(minY) - 1 still selects the tagged block.
        skater.position.y = 7.;
        skater.tick(
            &w,
            &InputFrame {
                sneak: true,
                ..Default::default()
            },
        );
        assert_eq!(skater.velocity.z, speed * 0.99 * 0.8);
    }
    {
        // MODEL-10: `ItemRenderer.renderOverlays` with the head in a wall.
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(8.5, 20., 8.5);
        let eye = sim.player.eye();
        let at = BlockPos::from_coords(eye.to_array());
        assert_eq!(sim.view_obstruction(eye), None);
        sim.world.set_block(at, STONE, 0);
        assert_eq!(sim.view_obstruction(eye), Some((STONE, 0)));
        sim.player.sleeping = true;
        assert_eq!(sim.view_obstruction(eye), None);
        sim.player.sleeping = false;
        sim.player.flying = true;
        assert_eq!(sim.view_obstruction(eye), None, "hasNoPhysics");
        sim.player.flying = false;

        // With only the hitbox's edge in the wall, Java looks at the lower neighbors.
        sim.world.set_block(at, AIR, 0);
        sim.world
            .set_block(BlockPos { x: at.x - 1, ..at }, STONE, 0);
        sim.player.position.x = 8.2;
        let eye = sim.player.eye();
        assert_eq!(sim.view_obstruction(eye), Some((STONE, 0)));
        sim.world.set_block(BlockPos { x: at.x - 1, ..at }, AIR, 0);
        sim.world
            .set_block(BlockPos { x: at.x + 1, ..at }, STONE, 0);
        sim.player.position.x = 8.8;
        let eye = sim.player.eye();
        assert_eq!(
            sim.view_obstruction(eye),
            None,
            "the upper side has no texture"
        );
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        let pos = DVec3::new(8.5, 7., 8.5);
        sim.player.position = pos;
        // 8.0.1 Player.setupScale, Entity.setBounds and Player.getHeadHeight at origin.
        for (dwarf, sneak, height, eye, ride) in [
            (true, false, 0.800000011920929, 0.6200000047683716, 0.05),
            (true, true, 0.5, 0.3199999928474426, 0.05),
            (false, false, 1.7999999523162842, 1.619999885559082, -0.5),
            (false, true, 1.5, 1.3199999332427979, -0.5),
        ] {
            sim.execute_command(&format!("/gamerule dwarfMode {dwarf}"));
            sim.step(InputFrame {
                sneak,
                ..Default::default()
            })
            .unwrap();
            let b = sim.player.bounds();
            assert_eq!(b.min_x, pos.x - 0.30000001192092896);
            assert_eq!(b.max_y, pos.y + height);
            assert_eq!(sim.player.eye().y, pos.y + eye);
            assert_eq!(sim.player.riding_height(), ride);
        }
        sim.execute_command("/gamerule dwarfMode true");
        sim.world.set_block(p(8, 8, 8), STONE, 0);
        sim.step(InputFrame::default()).unwrap();
        // Clearance runs before setupScale reads the changed rule.
        assert!(sim.player.crouched);
        assert_eq!(sim.player.bounds().max_y, pos.y + 0.5);
        sim.step(InputFrame::default()).unwrap();
        assert!(!sim.player.crouched);
        assert_eq!(sim.player.position, pos);
        sim.world.set_block(p(8, 7, 8), SLAB_COBBLE_STONE, 2);
        sim.step(InputFrame::default()).unwrap();
        assert!(sim.player.crouched);
        assert_eq!(sim.player.position, pos);
    }
    {
        let mut world = flat();
        let pos = DVec3::new(8.5, 7., 8.5);
        let input = InputFrame::default();
        world.set_block(p(8, 8, 8), SLAB_COBBLE_STONE, 2);
        let mut player = Player::new(pos);
        player.tick(&world, &input);
        assert!(player.crouched);

        world.set_block(p(8, 8, 8), AIR, 0);
        player.tick(&world, &input);
        assert!(!player.crouched);

        world.set_block(p(8, 7, 8), GLASS, 0);
        player.tick(&world, &input);
        assert_eq!(player.position.x, pos.x + f64::from(0.1f32));
        assert_eq!(player.position.z, pos.z);
    }
    {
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
    {
        let mut world = flat();
        for x in 3..=5 {
            for z in 3..=7 {
                world.set_block(p(x, 7, z), ICE, 0);
            }
        }
        let mut player = Player::new(DVec3::new(4.5, 8., 4.5));
        player.velocity.z = 0.25;
        player.grounded = true;
        player.armor[3] = Some(ItemStack::new(16527, 1));
        for strafe in [1., -1.] {
            player.tick(
                &world,
                &InputFrame {
                    strafe,
                    ..Default::default()
                },
            );
        }
        assert!((player.velocity.z - 0.270025000372529).abs() < 1e-9);
        let before = player.velocity.z;
        player.tick(
            &world,
            &InputFrame {
                sneak: true,
                ..Default::default()
            },
        );
        assert!((player.velocity.z - before * 0.99 * 0.8).abs() < 1e-9);
    }
    {
        let mut world = flat();
        let feet = p(4, 8, 4);
        world.set_block(feet.offset(Direction::Down), 70, 2);
        for (id, meta, climbs) in [
            (890, 0, true),
            (892, 0, false),
            (570, 4, true),
            (570, 5, false),
            (573, 148, true),
            (570, 0, false),
        ] {
            world.set_block(feet, id, meta);
            let mut player = Player::new(DVec3::new(4.5, 8., 4.5));
            player.velocity.y = 0.1;
            player.tick(
                &world,
                &InputFrame {
                    jump: true,
                    ..Default::default()
                },
            );
            let expected = if climbs { 0.1666 } else { 0.0196 };
            assert!((player.velocity.y - expected).abs() < 1e-9);
        }
    }
    {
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
        let records = sim.entities.records(None);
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
        assert!(
            physics::obstacles(&sim.world, sim.player.bounds().expand(1e9, 0., 1e9)).is_empty()
        );
    }
}

#[test]
fn player_combat_food_equipment_and_modes() {
    {
        // MODEL-14: `Player.getNextArrow`.
        let mut sim = Sim::new(flat()).unwrap();
        sim.inventory.slots = [const { None }; 36];
        assert_eq!(sim.next_arrow(), None);
        for (slot, id) in [(3, 16390), (2, 16507), (9, 16568)] {
            sim.inventory.slots[slot] = Some(ItemStack::new(id, 1));
            assert_eq!(sim.next_arrow(), Some(id));
        }
        for (quiver, meta, arrow) in [
            (QUIVER, 191, 16390),
            (QUIVER, 192, 16568),
            (QUIVER_GOLD, 0, 16517),
        ] {
            sim.player.armor[1] = Some(ItemStack::with_meta(quiver, 1, meta));
            assert_eq!(sim.next_arrow(), Some(arrow));
        }
    }
    {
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
    {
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
    {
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
        // One click starts `Player.swingItem`; `updateAI` then walks 0..7/8.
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
    {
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
    {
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
    {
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
        // Spectator uses the normal flight toggle and inventory, without block interaction.
        assert!(!sim.player.flying);
        let before = sim.entities.records(None);
        sim.throw_player_stack(ItemStack::new(STONE, 1));
        assert_eq!(sim.entities.records(None), before);
        sim.mounted = Some(1);
        sim.step(InputFrame {
            commands: vec![InputCommand::ToggleNoclip],
            ..Default::default()
        })
        .unwrap();
        assert!(!sim.player.flying);
        sim.dismount();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.player.velocity = DVec3::ZERO;
        sim.world.set_block(p(3, 9, 3), STONE, 0);
        sim.step(InputFrame {
            commands: vec![InputCommand::ToggleNoclip],
            jump: true,
            attack_held: true,
            use_pressed: true,
            pitch: Some(-90.),
            ..Default::default()
        })
        .unwrap();
        assert!(sim.player.flying && sim.player.position.y > 7.2);
        assert!(sim.mining.is_none());
        assert_eq!(sim.world.block(p(3, 9, 3)), STONE);
        sim.step(InputFrame {
            commands: vec![InputCommand::ToggleNoclip, InputCommand::OpenInventory],
            ..Default::default()
        })
        .unwrap();
        assert!(!sim.player.flying);
        assert!(matches!(sim.screen, Some(crate::sim::Screen::Inventory)));

        let mut sim = Sim::new(flat()).unwrap();
        sim.player.set_creative(true);
        sim.player.dead = true;
        sim.player.health = 0;
        sim.step(respawn).unwrap();
        assert_eq!(sim.player.gamemode, Gamemode::Creative);
    }
    {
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
    {
        use crate::ids::TOOL_BOW;
        let mut reg = registry();
        reg.items.push(ItemDef {
            max_damage: 384,
            ..item(TOOL_BOW, "bow")
        });
        let mut s = Sim::with_registry(flat(), Arc::new(reg)).unwrap();
        s.inventory.slots[0] = Some(ItemStack::new(TOOL_BOW, 1));
        for _ in 0..4 {
            s.step(Default::default()).unwrap();
        }
        assert_eq!(s.player.equip_progress, 1.);
        // The same stack gains wear in place.
        s.inventory.slots[0] = Some(ItemStack::with_meta(TOOL_BOW, 1, 3));
        s.step(Default::default()).unwrap();
        assert_eq!(s.player.equip_progress, 1., "wear alone does not re-equip");
        // Another item in the slot does.
        s.inventory.slots[0] = Some(ItemStack::new(FOOD_APPLE, 1));
        s.step(Default::default()).unwrap();
        assert_eq!(s.player.equip_progress, 0.6);

        // Throwing one of a stack of snowballs snaps the hand to height 0.
        let mut s = Sim::new(flat()).unwrap();
        s.inventory.slots[0] = Some(ItemStack::new(16460, 5));
        for _ in 0..4 {
            s.step(Default::default()).unwrap();
        }
        assert_eq!(s.player.equip_progress, 1.);
        s.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.inventory.held().map(|s| s.count), Some(4));
        assert_eq!(
            s.player.equip_progress, 0.4,
            "reset to 0 during the tick, then one 0.4 step toward 1"
        );
    }
}

#[test]
fn player_fluid_fire_and_fall_mechanics() {
    {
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
        let mut exited = false;
        for _ in 0..80 {
            player.tick(&world, &input);
            if player.position.z > 5.3 && player.position.y >= 8. {
                exited = true;
                break;
            }
        }
        assert!(exited, "player stalled at {:?}", player.position);
    }
    {
        let mut world = flat();
        for x in 2..=7 {
            for z in 2..=7 {
                for y in 7..=9 {
                    world.set_block(p(x, y, z), FLUID_ACID_STILL, 0);
                }
            }
        }
        let mut player = Player::new(DVec3::new(4.5, 7., 4.5));
        player.tick(
            &world,
            &InputFrame {
                forward: 1.,
                jump: true,
                ..Default::default()
            },
        );
        assert!((player.position.y - 7.02).abs() < 1e-9);
        assert!((player.velocity.z - 0.004900000058114529).abs() < 1e-9);
        assert_eq!(
            (player.health, player.air_supply, player.velocity.y),
            (20, 299, 0.)
        );
        for _ in 1..80 {
            player.tick(&world, &InputFrame::default());
        }
        assert_eq!((player.health, player.air_supply), (8, 220));
    }
    {
        let mut world = flat();
        world.set_block(p(4, 8, 4), FLUID_WATER_FLOWING, 1);
        world.set_block(p(5, 8, 4), FLUID_WATER_FLOWING, 4);
        let mut player = Player::new(DVec3::new(4.5, 7., 4.5));
        player.tick(&world, &InputFrame::default());
        assert!((player.position.x - 4.514).abs() < 1e-9);
        assert_eq!(player.velocity, DVec3::new(0.014 * 0.8, -0.02, 0.));
    }
    {
        let mut world = flat();
        world.set_block(p(5, 7, 4), STONE, 0);
        for (fluid, expected) in [(FLUID_WATER_FLOWING, 0.3), (FLUID_ACID_FLOWING, 0.2)] {
            world.set_block(p(4, 7, 4), fluid, 4);
            for (height, expected_y) in [(7.1, expected), (7.4, -0.0784)] {
                let mut player = Player::new(DVec3::new(4.68, height, 4.5));
                player.velocity.x = 0.1;
                player.tick(
                    &world,
                    &InputFrame {
                        strafe: 1.,
                        ..Default::default()
                    },
                );
                assert!((player.velocity.y - expected_y).abs() < 1e-9);
            }
        }
    }
    {
        let mut world = flat();
        for (block, start) in [
            (p(5, 7, 4), DVec3::new(4.8, 7., 4.5)),
            (p(4, 8, 4), DVec3::new(4.5, 7., 4.5)),
        ] {
            world.set_block(block, FIRE, 0);
            let mut player = Player::new(start);
            player.tick(&world, &InputFrame::default());
            assert_eq!((player.health, player.fire_ticks), (19, 1));
            world.set_block(block, AIR, 0);
        }
        world.set_block(p(5, 8, 4), FIRE, 0);
        world.set_block(p(6, 8, 4), PLANKS_OAK, 0);
        let mut player = Player::new(DVec3::new(4.8, 7., 4.5));
        player.tick(&world, &InputFrame::default());
        assert_eq!((player.health, player.fire_ticks), (20, 0));
    }
    {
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
    {
        // HUD-02: `fireBar = (int)min(remaining / maxFireTicks * 20, 20)`.
        let mut sim = Sim::new(flat()).unwrap();
        assert_eq!(sim.player.fire_bar(), 0);
        sim.player.fire_ticks = 80;
        sim.player.track_fire();
        assert_eq!(sim.player.fire_bar(), 20);
        sim.player.fire_ticks = 40;
        sim.player.track_fire();
        assert_eq!(sim.player.fire_bar(), 10);
    }
}

#[test]
fn armor_specialties_and_wolf_body_protection() {
    use crate::entities::DamageType::{Blast, Combat, Fall, Fire};
    // Full suits and WolfArmorShape.BODY use 20 and 10 protection points.
    for (first, wolf, kind, resistance) in [
        (16426, 16556, Fall, 1.20),
        (16430, 16557, Combat, 1.20),
        (16434, 16558, Combat, 0.45),
        (16438, 16559, Fire, 1.24),
        (16442, 16560, Combat, 0.70),
        (16489, 16561, Blast, 1.50),
    ] {
        let mut player = Player::new(DVec3::ZERO);
        player.armor = [0, 1, 2, 3].map(|slot| Some(ItemStack::new(first + slot, 1)));
        assert!(player.hurt(2, 10, kind, None));
        // Java adds four f32 contributions. For gold the sum is just over
        // 70%, so rounding down a ten-point hit can yield two damage.
        let total: f32 = [3., 8., 6., 3.]
            .into_iter()
            .map(|points| resistance * (points / 20.0_f32))
            .sum();
        let damage = 10.0 * (1.0_f32 - total).max(0.01);
        assert!(((damage.floor() as i32)..=(damage.ceil() as i32)).contains(&(20 - player.health)));
        assert!(player.armor.iter().all(|slot| slot.unwrap().meta > 0));
        let body = crate::entities::wolf_armor_material(wolf).unwrap();
        assert_eq!(
            body.weight * body.resist[kind.resist_index().unwrap()],
            resistance / 2.
        );
    }
}

#[test]
fn wiki_hand_food_nutrition_stacks_and_bowl_return() {
    // Food table, with ItemFood's instant cookie and capped golden apple.
    for (id, limit, healing, immediate) in [
        (FOOD_APPLE, 8, 4, false),
        (FOOD_BREAD, 8, 5, false),
        (FOOD_CHERRY, 2, 2, false),
        (FOOD_COOKIE, 16, 1, true),
        (FOOD_FISH_RAW, 8, 2, false),
        (FOOD_FISH_COOKED, 8, 5, false),
        (FOOD_APPLE_GOLD, 1, 19, true),
        (FOOD_STEW_MUSHROOM, 1, 10, false),
        (FOOD_PORKCHOP_RAW, 4, 3, false),
        (FOOD_PORKCHOP_COOKED, 4, 8, false),
        (FOOD_VENISON_RAW, 4, 3, false),
        (FOOD_VENISON_COOKED, 4, 12, false),
    ] {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(4.5, 7., 4.5);
        sim.player.health = 1;
        let stack = ItemStack::new(id, 1);
        assert_eq!(stack.max_stack_size(&sim.registry), limit);
        sim.inventory.slots[0] = Some(stack);
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            sim.inventory.held(),
            (id == FOOD_STEW_MUSHROOM).then(|| ItemStack::new(BOWL, 1))
        );
        assert_eq!(
            sim.player.health,
            if immediate { 1 + healing } else { 1 },
            "{id}"
        );
        assert_eq!(
            sim.player.queued_healing(),
            if immediate { 0 } else { healing },
            "{id}"
        );
    }
}

#[test]
fn wiki_pumpkin_pie_has_four_five_point_slices() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.position = DVec3::new(4.5, 7., 4.5);
    sim.player.pitch = 35.;
    sim.inventory.slots[0] = Some(ItemStack::new(FOOD_PUMPKIN_PIE, 1));
    let eat = InputFrame {
        use_pressed: true,
        ..Default::default()
    };
    sim.step(eat.clone()).unwrap();
    sim.player.position.x = 4.75;
    sim.player.pitch = 30.;
    let pie = p(4, 7, 6);
    assert!(sim.inventory.held().is_none());
    for slice in 0..4 {
        assert_eq!(
            (sim.world.block(pie), sim.world.meta(pie)),
            (PUMPKIN_PIE, slice)
        );
        sim.player.health = 10;
        sim.step(eat.clone()).unwrap();
        assert_eq!(sim.player.health, 15);
    }
    assert_eq!(sim.world.block(pie), AIR);
}

#[test]
fn wiki_different_foods_heal_concurrently() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.position = DVec3::new(4.5, 7., 4.5);
    sim.player.health = 5;
    for id in [FOOD_APPLE, FOOD_CHERRY] {
        sim.inventory.slots[0] = Some(ItemStack::new(id, 1));
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
    }
    for _ in 0..7 {
        sim.step(InputFrame::default()).unwrap();
    }
    // Both cherry points and the apple's first point have arrived.
    assert_eq!((sim.player.health, sim.player.queued_healing()), (8, 3));
}

#[test]
fn spectator_and_creative_keep_full_air_while_submerged() {
    // Mob.trySuffocate drains air only when alive, the head is under water or
    // acid, and !canBreatheUnderwater(). Player.canBreatheUnderwater is
    // gamemode.hasInvulnerablePlayer(), true for Creative and Spectator.
    let mut world = flat();
    for x in 3..=5 {
        for z in 3..=5 {
            for y in 7..=10 {
                world.set_block(p(x, y, z), FLUID_WATER_STILL, 0);
            }
        }
    }
    let spawn = DVec3::new(4.5, 7., 4.5);
    let submerged_tick = |player: &mut Player| {
        player.position = spawn;
        player.velocity = DVec3::ZERO;
        player.tick(&world, &Default::default());
        assert!(player.head_in_water_or_acid(&world));
    };

    for mode in [Gamemode::Spectator, Gamemode::Creative] {
        let mut player = Player::new(spawn);
        player.gamemode = mode;
        for _ in 0..400 {
            submerged_tick(&mut player);
        }
        assert_eq!(
            (player.air_supply, player.health),
            (300, 20),
            "{mode:?} must keep full air and take no drown damage"
        );

        player.gamemode = Gamemode::Survival;
        for _ in 0..319 {
            submerged_tick(&mut player);
        }
        assert_eq!(
            (player.air_supply, player.health),
            (-19, 20),
            "{mode:?} switch to Survival underwater starts a fresh drain"
        );
        submerged_tick(&mut player);
        assert_eq!(
            (player.air_supply, player.health),
            (0, 18),
            "{mode:?} switch to Survival first drown damage at 320 ticks"
        );
    }

    let mut survival = Player::new(spawn);
    for _ in 0..319 {
        submerged_tick(&mut survival);
    }
    assert_eq!((survival.air_supply, survival.health), (-19, 20));
    submerged_tick(&mut survival);
    assert_eq!((survival.air_supply, survival.health), (0, 18));
}
