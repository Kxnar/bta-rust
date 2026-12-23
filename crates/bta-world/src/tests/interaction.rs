use super::*;
use crate::inventory;

#[test]
fn slot_use_buckets_food_and_picking() {
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.world.set_block(p(3, 8, 5), STONE, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(COBBLE_STONE, 1));
        sim.inventory.slots[1] = Some(ItemStack::new(DIRT, 1));
        sim.step(InputFrame {
            commands: vec![InputCommand::SelectHotbar(1)],
            use_pressed: true,
            defer_hotbar_controls: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.world.block(p(3, 8, 4)), COBBLE_STONE);
        assert_eq!(sim.inventory.selected, 1);
        assert_eq!(sim.inventory.held(), Some(ItemStack::new(DIRT, 1)));
    }
    {
        use crate::bucket::BucketContent;

        let right_click = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        for (kind, still, flowing) in [
            (BucketContent::Water, FLUID_WATER_STILL, FLUID_WATER_FLOWING),
            (BucketContent::Lava, FLUID_LAVA_STILL, FLUID_LAVA_FLOWING),
            (BucketContent::Acid, FLUID_ACID_STILL, FLUID_ACID_FLOWING),
        ] {
            for (id, capacity) in [(BUCKET_IRON, 1), (BUCKET_STEEL, 3)] {
                let mut sim = Sim::new(flat()).unwrap();
                let source = p(3, 8, 5);
                sim.world.set_block(p(3, 8, 6), STONE, 0);
                let empty = ItemStack::new(id, 1);
                for n in 1..=capacity {
                    sim.player.position = DVec3::new(3.5, 7., 3.5);
                    sim.player.velocity = DVec3::ZERO;
                    sim.world.set_block(source, still, 0);
                    let before = empty.filled_bucket(kind.key(), n - 1).unwrap_or(empty);
                    sim.inventory.slots[0] = Some(before);
                    sim.step(right_click.clone()).unwrap();
                    assert_eq!(sim.world.block(source), AIR);
                    assert_eq!(sim.inventory.held(), empty.filled_bucket(kind.key(), n));
                    sim.step(right_click.clone()).unwrap();
                    assert_eq!(sim.world.block(source), flowing);
                    assert_eq!(sim.inventory.held(), Some(before));
                }
            }
        }
        let mut sim = Sim::new(flat()).unwrap();
        for (id, capacity) in [(BUCKET_IRON, 1), (BUCKET_STEEL, 3)] {
            for kind in [BucketContent::Milk, BucketContent::IceCream] {
                let empty = ItemStack::new(id, 1);
                sim.inventory.slots[0] = empty.filled_bucket(kind.key(), capacity);
                for remaining in (0..capacity).rev() {
                    sim.player.health = 10;
                    sim.step(right_click.clone()).unwrap();
                    let expected = empty.filled_bucket(kind.key(), remaining).unwrap_or(empty);
                    assert_eq!(sim.inventory.held(), Some(expected));
                }
            }
        }
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        let chest = p(3, 8, 5);
        sim.world.set_block(chest, CHEST_PLANKS_OAK, 2);
        let lava = ItemStack::new(BUCKET_STEEL, 1).filled_bucket("minecraft:lava", 2);
        sim.inventory.slots[0] = lava;
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.screen, Some(crate::sim::Screen::Chest(chest)));
        assert_eq!(sim.inventory.held(), lava);
        assert_eq!(sim.world.block(p(3, 8, 4)), AIR);
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.player.health = 15;
        let cake = p(3, 8, 5);
        sim.world.set_block(cake.offset(Direction::Down), STONE, 0);
        sim.world.set_block(cake, CAKE, 0);
        sim.step(InputFrame {
            sneak: true,
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.player.health, 18);
        assert_eq!(sim.world.meta(cake), 1);
        for _ in 0..2 {
            sim.step(InputFrame {
                sneak: true,
                ..Default::default()
            })
            .unwrap();
        }
        assert!(sim.player.swing_progress > 0.0);
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(8., 14., 8.);
        sim.player.gamemode = crate::player::Gamemode::Creative;
        let right_click = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        let milk = ItemStack::new(BUCKET_STEEL, 1)
            .filled_bucket("minecraft:milk", 2)
            .unwrap();
        sim.inventory.slots[0] = Some(milk);
        sim.step(right_click.clone()).unwrap();
        assert_eq!(
            sim.inventory.held(),
            milk.filled_bucket("minecraft:milk", 1)
        );

        sim.player.health = 10;
        for bucket in [BUCKET_IRON, BUCKET_STEEL] {
            sim.inventory.slots[0] =
                ItemStack::new(bucket, 1).filled_bucket("minecraft:icecream", 1);
            sim.step(right_click.clone()).unwrap();
            assert_eq!(sim.inventory.held(), Some(ItemStack::new(bucket, 1)));
        }
        assert_eq!(sim.player.queued_healing(), 30);
        for _ in 0..3 {
            sim.step(InputFrame::default()).unwrap();
        }
        assert_eq!(sim.player.health, 11);
        sim.step(InputFrame::default()).unwrap();
        assert_eq!(sim.player.health, 12);
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(8., 14., 8.);
        sim.player.gamemode = crate::player::Gamemode::Creative;
        sim.player.health = 12;
        let use_item = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        let apple = ItemStack::new(FOOD_APPLE, 2);
        sim.inventory.slots[0] = Some(apple);
        sim.step(use_item.clone()).unwrap();
        assert!(sim.player.health + sim.player.remaining_healing() > 12);
        assert_eq!(sim.inventory.held(), Some(apple));

        let leather_boots = ItemStack::new(16429, 1);
        let skates = ItemStack::new(ICE_SKATES, 1);
        sim.player.armor[3] = Some(leather_boots);
        sim.inventory.slots[0] = Some(skates);
        sim.step(use_item).unwrap();
        assert_eq!(sim.player.armor[3], Some(skates));
        assert_eq!(sim.inventory.held(), Some(leather_boots));
    }
}

#[test]
fn pick_block_and_creative_copy() {
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        let target = p(3, 8, 12);
        sim.world.set_block(target, 110, 3);
        assert!(sim.target().is_none());
        assert_eq!(sim.pick_target().unwrap().pos, target);
        sim.inventory.slots[0] = Some(ItemStack::new(STONE, 4));
        sim.inventory.slots[12] = Some(ItemStack::with_meta(110, 8, 3));
        sim.inventory.slots[13] = Some(ItemStack::with_meta(110, 2, 3));
        sim.step(InputFrame {
            commands: vec![InputCommand::PickBlock { pos: [3, 8, 12] }],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.inventory.selected, 1);
        assert_eq!(sim.inventory.held(), Some(ItemStack::with_meta(110, 2, 3)));
        assert!(sim.inventory.slots[13].is_none());
    }
    {
        let sim = Sim::new(flat()).unwrap();
        for (block, meta, item, damage) in [
            (81, 0xab, 81, 11),
            (91, 0xab, 91, 160),
            (160, 0xab, 160, 160),
            (330, 0xe0, 330, 0),
            (404, 0, 394, 0),
            (522, 11, 521, 0),
            (525, 18, 524, 0),
            (874, 0, 16519, 0),
        ] {
            assert_eq!(
                inventory::pick_block_stack(&sim.registry, block, meta),
                Some(ItemStack::with_meta(item, 1, damage))
            );
        }
        for block in [270, 273, 523, FIRE, MOB_SPAWNER, PORTAL_NETHER, 1063] {
            assert_eq!(inventory::pick_block_stack(&sim.registry, block, 0), None);
        }
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.player.set_creative(true);
        let source = p(8, 8, 8);
        let dest = p(3, 8, 4);
        sim.world.set_block(p(3, 8, 5), STONE, 0);
        sim.world.set_block(source, CHEST_PLANKS_OAK, 2);
        let chest = Container::Chest(std::array::from_fn(|i| {
            (i == 2).then_some(ItemStack::new(STONE, 7))
        }));
        sim.world.set_container(source, chest.clone());
        let plain = ItemStack::new(CHEST_PLANKS_OAK, 3);
        sim.inventory.slots[0] = Some(plain);
        let pick = InputFrame {
            commands: vec![InputCommand::PickBlockWithData { pos: [8, 8, 8] }],
            ..Default::default()
        };
        sim.step(pick.clone()).unwrap();
        assert_eq!(sim.inventory.selected, 1);
        let copied = sim.inventory.held().unwrap();
        let data = copied.data.get();
        let tile = data["tileEntityData"].as_compound().unwrap();
        assert_eq!(tile.keys().collect::<Vec<_>>(), ["Items"]);
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.world.container(dest), Some(chest));
        sim.inventory.select(0);
        sim.step(pick.clone()).unwrap();
        assert_eq!(sim.inventory.selected, 1);
        assert_eq!(sim.inventory.slots[2], None);
        sim.player.set_creative(false);
        sim.step(pick).unwrap();
        assert_eq!(sim.inventory.held(), Some(plain));
    }
}

#[test]
fn mining_tools_drops_and_progress() {
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.inventory.slots[0] = None;
        let fire = p(3, 8, 5);
        let support = fire.offset(Direction::Down);
        sim.world.set_block(support, STONE, 0);
        sim.world.set_block(fire, FIRE, 0);
        let events = sim
            .step(InputFrame {
                attack_held: true,
                ..Default::default()
            })
            .unwrap();
        assert!(events.contains(&SimEvent::BlockBroken {
            pos: fire,
            id: FIRE
        }));
        assert_eq!(sim.world.block(fire), AIR);
        assert_eq!(sim.world.block(support), STONE);
        assert!(
            !sim.entities
                .render_states()
                .any(|e| matches!(e.kind, EntityKind::Dropped(_)))
        );
    }
    {
        for (tool, opened) in [(None, true), (Some(TOOL_PICKAXE_IRON), false)] {
            let mut sim = Sim::new(flat()).unwrap();
            sim.player.position = DVec3::new(3.5, 7., 3.5);
            let door = p(3, 8, 5);
            sim.world.blocks.palette.extend([590, 591]);
            sim.world.set_block(door.offset(Direction::Down), STONE, 0);
            sim.world.set_block(door, 590, 1);
            sim.world.set_block(door.offset(Direction::Up), 591, 1);
            sim.inventory.slots[0] = tool.map(|id| ItemStack::new(id, 1));
            sim.step(InputFrame {
                attack_held: true,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(sim.world.meta(door) & 4 != 0, opened);
            assert!(sim.mining.is_some());
        }
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        let target = p(3, 8, 5);
        sim.world.set_block(target, STONE, 0);
        let attack = InputFrame {
            attack_held: true,
            ..Default::default()
        };
        sim.step(attack.clone()).unwrap();
        let before = sim.mining.unwrap().progress;
        for _ in 0..12 {
            sim.step(InputFrame {
                attack_suppressed: true,
                ..Default::default()
            })
            .unwrap();
        }
        assert_eq!(sim.mining.unwrap().progress, before);
        sim.player.held_object = Some(crate::HeldObject {
            block: DIRT,
            meta: 0,
            entity: None,
        });
        sim.step(attack.clone()).unwrap();
        assert_eq!(sim.mining.unwrap().progress, before);
        assert_eq!(sim.player.swing_progress, 0.0);
        sim.player.held_object = None;
        sim.step(attack).unwrap();
        assert!(sim.mining.unwrap().progress > before);
    }
    {
        let mut sim = Sim::with_registry(flat_area(), Arc::new(registry())).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.world.set_block(p(3, 8, 5), DIRT, 0);
        sim.world.set_block(p(3, 8, 6), STONE, 0);
        let mut broken = false;
        for _ in 0..20 {
            let e = sim
                .step(InputFrame {
                    attack_held: true,
                    ..Default::default()
                })
                .unwrap();
            if e.contains(&SimEvent::BlockBroken {
                pos: p(3, 8, 5),
                id: DIRT,
            }) {
                broken = true;
                break;
            }
        }
        assert!(broken);
        assert_eq!(sim.world.block(p(3, 8, 5)), AIR);
        sim.inventory.slots[0] = Some(ItemStack::new(PLANKS_OAK, 2));
        let e = sim
            .step(InputFrame {
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
        assert!(e.contains(&SimEvent::BlockPlaced {
            pos: p(3, 8, 5),
            id: PLANKS_OAK
        }));
        assert_eq!(sim.inventory.held().unwrap().count, 1);
        sim.entities.spawn(
            EntityKind::Dropped(ItemStack::new(LOG_OAK, 1)),
            sim.player.position,
            DVec3::ZERO,
        );
        let mut picked = false;
        for _ in 0..14 {
            picked |= sim
                .step(Default::default())
                .unwrap()
                .contains(&SimEvent::Pickup(ItemStack::new(LOG_OAK, 1)));
        }
        assert!(picked);
        let pos = p(4, 7, 4);
        sim.world.set_block(pos, FURNACE_STONE_IDLE, 2);
        let f = Furnace {
            input: Some(ItemStack::new(LOG_OAK, 1)),
            fuel: Some(ItemStack::new(1, 1)),
            ..Default::default()
        };
        assert!(sim.world.set_container(pos, Container::Furnace(f)));
        for _ in 0..200 {
            sim.step(Default::default()).unwrap();
        }
        let Some(Container::Furnace(f)) = sim.world.container(pos) else {
            panic!()
        };
        assert_eq!(f.output, Some(ItemStack::new(PLANKS_OAK, 1)));
        assert_eq!(sim.world.block(pos), FURNACE_STONE_ACTIVE);
    }
    {
        use crate::inventory::{MiningProperties, harvest_drop};
        let reg = inventory::fallback_registry();
        let mut rng = bta_core::rng::JavaRandom::new(17);
        let hand = None;
        let wood = Some(ItemStack::new(TOOL_PICKAXE_WOOD, 1));
        let iron = Some(ItemStack::new(TOOL_PICKAXE_IRON, 1));
        let drop = |id, tool, r: &mut bta_core::rng::JavaRandom| harvest_drop(&reg, id, 0, tool, r);
        let progress = |held| MiningProperties::for_block(&reg, STONE, held).progress(1.5, 1.);
        assert!(progress(wood) > progress(hand) * 6.);
        assert_eq!(drop(STONE, hand, &mut rng), None);
        assert_eq!(
            drop(STONE, wood, &mut rng),
            Some(ItemStack::new(COBBLE_STONE, 1))
        );
        let stone = Some(ItemStack::new(TOOL_PICKAXE_STONE, 1));
        let gold = Some(ItemStack::new(TOOL_PICKAXE_GOLD, 1));
        // Wiki ore and mineral pages, with the pinned 8.0.1 mining levels.
        // Permafrost ores have no level override, unlike the other four hosts.
        for host in 0..5 {
            for (ore, item, level) in [
                (350, COAL, 0),
                (360, ORE_RAW_IRON, 1),
                (370, ORE_RAW_GOLD, 2),
                (380, DYE, 1),
                (390, DUST_REDSTONE, 2),
                (400, DUST_REDSTONE, 2),
                (410, DIAMOND, 2),
            ] {
                let id = ore + host;
                assert_eq!(drop(id, hand, &mut rng), None);
                assert_eq!(drop(id, wood, &mut rng).is_some(), host == 4 || level == 0);
                assert_eq!(drop(id, stone, &mut rng).is_some(), host == 4 || level <= 1);
                let stack = drop(id, iron, &mut rng).unwrap();
                assert_eq!(stack.id, item);
                match item {
                    DYE => assert!(stack.meta == 4 && (4..=8).contains(&stack.count)),
                    DUST_REDSTONE => assert!((4..=5).contains(&stack.count)),
                    _ => assert_eq!(stack.count, 1),
                }
                let normal = if ore == 400 { id - 10 } else { id };
                assert_eq!(drop(id, gold, &mut rng), Some(ItemStack::new(normal, 1)));
            }
        }
        for id in [420, 421, 422, 431, 432, 433, 434, 435, 437] {
            assert_eq!(drop(id, wood, &mut rng), None);
            assert_eq!(drop(id, stone, &mut rng).is_some(), matches!(id, 431 | 433));
            let item = if id <= 422 { 16488 } else { id };
            assert_eq!(drop(id, iron, &mut rng), Some(ItemStack::new(item, 1)));
            assert_eq!(drop(id, gold, &mut rng), Some(ItemStack::new(id, 1)));
        }
        for (block, item) in [(BLOCK_CLAY, 16465), (GLOWSTONE, 16476)] {
            assert_eq!(drop(block, iron, &mut rng), Some(ItemStack::new(item, 4)));
            assert_eq!(drop(block, gold, &mut rng), Some(ItemStack::new(block, 1)));
        }
        assert_eq!(drop(GRASS, hand, &mut rng), Some(ItemStack::new(DIRT, 1)));
        assert_eq!(drop(GLASS, iron, &mut rng), None);
    }
    {
        use crate::inventory::MiningProperties;
        let reg = inventory::fallback_registry();
        let hardness = BlockTable::default().hardness(BONESHALE);
        let iron = Some(ItemStack::new(TOOL_PICKAXE_IRON, 1));
        let proper = MiningProperties::for_block(&reg, BONESHALE, iron);
        let improper = MiningProperties::for_block(&reg, BONESHALE, None);
        for face in Direction::ALL {
            let data = face as u8;
            assert_eq!(
                proper.block_progress(BONESHALE, data, face, hardness, 1.),
                0.0125
            );
            assert_eq!(
                proper.block_progress(BONESHALE, data, face.opposite(), hardness, 1.),
                6. / (16. * 66.6) / 30.
            );
            assert_eq!(
                improper.block_progress(BONESHALE, data, face, hardness, 25.),
                1. / 16. / 30.
            );
        }
    }
    {
        use crate::inventory::{MiningProperties, harvest_drop};
        let reg = inventory::fallback_registry();
        let mut inventory = Inventory::default();
        let mut rng = bta_core::rng::JavaRandom::new(4096);

        inventory.slots[0] = Some(ItemStack::new(16420, 1));
        assert_eq!(
            MiningProperties::for_block(&reg, LEAVES_OAK, inventory.held()).speed,
            6.
        );
        assert!(inventory.hoe_seed_drop(TALLGRASS_FERN, &mut rng));
        inventory.wear_tool(0., TALLGRASS_FERN, true, &reg);
        assert_eq!(inventory.held().unwrap().meta, 1);

        inventory.slots[0] = Some(ItemStack::new(16395, 1));
        assert_eq!(
            MiningProperties::for_block(&reg, DIRT, inventory.held()).speed,
            1.5
        );
        assert_eq!(
            harvest_drop(&reg, COBWEB, 0, inventory.held(), &mut rng),
            Some(ItemStack::new(16415, 1))
        );
        inventory.wear_tool(4., COBWEB, false, &reg);
        assert_eq!(inventory.held().unwrap().meta, 2);

        inventory.slots[0] = Some(ItemStack::new(16528, 1));
        assert_eq!(
            MiningProperties::for_block(&reg, 110, inventory.held()).speed,
            10.
        );
        assert_eq!(
            harvest_drop(&reg, LEAVES_OAK, 0, inventory.held(), &mut rng),
            Some(ItemStack::new(LEAVES_OAK, 1))
        );
        // Tall grass triggers the shears callback at zero hardness.
        inventory.wear_tool(0., TALLGRASS, false, &reg);
        assert_eq!(inventory.held().unwrap().meta, 1);
        inventory.wear_tool(0.5, DIRT, false, &reg);
        assert_eq!(inventory.held().unwrap().meta, 1);
    }
    {
        let mut sim = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.world.set_block(p(3, 6, 6), SAND, 0);
        sim.world.set_block(p(4, 6, 6), FLUID_WATER_STILL, 0);
        for y in 7..=9 {
            sim.world.set_block(p(3, y, 6), SUGARCANE, 0);
        }
        let events = sim
            .step(InputFrame {
                attack_held: true,
                ..Default::default()
            })
            .unwrap();
        assert!(events.contains(&SimEvent::BlockBroken {
            pos: p(3, 8, 6),
            id: SUGARCANE
        }));
        assert_eq!(sim.world.block(p(3, 7, 6)), SUGARCANE);
        assert_eq!(sim.world.block(p(3, 8, 6)), AIR);
        assert_eq!(sim.world.block(p(3, 9, 6)), AIR);
        let count: u16 = sim
            .entities
            .render_states()
            .filter_map(|e| match e.kind {
                EntityKind::Dropped(stack) if stack.id == SUGARCANE_ITEM => Some(stack.count),
                _ => None,
            })
            .sum();
        assert_eq!(count, 2);
        assert_eq!(
            inventory::placed_block(&sim.registry, SUGARCANE_ITEM),
            Some(SUGARCANE)
        );
    }
    {
        let reg = registry();
        let mut rng = bta_core::rng::JavaRandom::new(0);
        for (tool, drops) in [
            (None, false),
            (Some(TOOL_AXE_WOOD), false),
            (Some(16487), true),
            (Some(16528), true),
            (Some(TOOL_AXE_GOLD), true),
        ] {
            assert_eq!(
                inventory::harvest_drop(
                    &reg,
                    TALLGRASS_FERN,
                    0,
                    tool.map(|id| ItemStack::new(id, 1)),
                    &mut rng
                ),
                drops.then_some(ItemStack::new(TALLGRASS_FERN, 1))
            );
        }
    }
    {
        for id in [16395, 16396, 16400, 16404, 16411, 16493, TOOL_PICKAXE_IRON] {
            let mut sim = Sim::new(flat()).unwrap();
            sim.player.set_creative(true);
            sim.player.position = DVec3::new(3.5, 7., 3.5);
            let target = p(3, 8, 5);
            sim.world.set_block(target, STONE, 0);
            sim.inventory.slots[0] = Some(ItemStack::new(id, 1));
            for _ in 0..6 {
                sim.step(InputFrame {
                    attack_held: true,
                    ..Default::default()
                })
                .unwrap();
                assert_eq!(
                    sim.world.block(target),
                    if id == TOOL_PICKAXE_IRON { AIR } else { STONE },
                    "item {id}"
                );
                assert!(sim.mining.is_none());
            }
            assert!(sim.player.swing_progress > 0.);
        }
    }
}

#[test]
fn block_placement_bridging_and_paintings() {
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.world.blocks.palette.extend([690, 700]);
        sim.world.set_block(p(3, 8, 6), STONE, 0);
        sim.world.set_block(p(3, 7, 5), 700, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(SEEDS_WHEAT, 2));
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.world.block(p(3, 8, 5)), 690);
        assert_eq!(sim.inventory.held(), Some(ItemStack::new(SEEDS_WHEAT, 1)));
    }
    {
        let cases = [
            (90, 0, None, true),
            (DOOR_PLANKS_OAK_BOTTOM, 1, None, true),
            (TRAPDOOR_PLANKS_OAK, 4, None, true),
            (592, 1, None, false),
            (LEVER_COBBLE_STONE, 1, None, true),
            (WORKBENCH, 0, None, true),
            (CHEST_PLANKS_OAK, 0, None, true),
            (WORKBENCH, 0, Some(16460), true),
            (STONE, 0, None, false),
            (STONE, 0, Some(16460), false),
            (STONE, 0, Some(16474), true),
            (AIR, 0, None, false),
        ];
        for (block, meta, held, swings) in cases {
            let mut sim = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
            sim.player.position = DVec3::new(3.5, 7., 3.5);
            let target = p(3, 8, 5);
            sim.world.blocks.palette.extend([block, block + 1]);
            sim.world
                .set_block(target.offset(Direction::Down), STONE, 0);
            sim.world
                .set_block(target.offset(Direction::West), STONE, 0);
            sim.world.set_block(target, block, meta);
            if matches!(block, DOOR_PLANKS_OAK_BOTTOM | 592) {
                sim.world
                    .set_block(target.offset(Direction::Up), block + 1, meta);
            }
            if block == LEVER_COBBLE_STONE {
                sim.player.position.x = 3.2;
            }
            sim.inventory.slots[0] = held.map(|id| ItemStack::new(id, 1));
            sim.step(InputFrame {
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
            for _ in 0..2 {
                sim.step(Default::default()).unwrap();
            }
            assert_eq!(sim.player.swing_progress > 0., swings, "{block}, {held:?}");
            if block == WORKBENCH {
                assert_eq!(sim.screen, Some(crate::sim::Screen::Workbench(target)));
                assert_eq!(sim.inventory.held().map(|stack| stack.id), held);
            }
        }
    }
    {
        let mut sim = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
        sim.world.blocks.palette.push(611);
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.world.set_block(p(3, 8, 6), STONE, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(16531, 2));
        let events = sim
            .step(InputFrame {
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
        let seat = p(3, 8, 5);
        assert!(events.contains(&SimEvent::BlockPlaced { pos: seat, id: 611 }));
        assert_eq!(sim.seat(seat), Some(false));
        assert_eq!(sim.inventory.held(), Some(ItemStack::new(16531, 1)));
        for _ in 0..2 {
            sim.step(Default::default()).unwrap();
        }
        assert!(sim.player.swing_progress > 0.);
    }
    {
        let mut s = Sim::new(flat()).unwrap();
        s.player.position = DVec3::new(4.5, 7., 4.5);
        s.world.set_block(p(4, 8, 5), STONE, 0);
        let commands = vec![
            InputCommand::ToggleGamemode,
            InputCommand::PickCreative(LOG_OAK),
        ];
        let e = s
            .step(InputFrame {
                commands,
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
        assert!(
            !e.iter()
                .any(|ev| matches!(ev, SimEvent::BlockPlaced { .. }))
        );
        assert_eq!(s.world.block(p(4, 8, 4)), AIR);
        let e = s
            .step(InputFrame {
                attack_held: true,
                ..Default::default()
            })
            .unwrap();
        assert!(e.contains(&SimEvent::BlockBroken {
            pos: p(4, 8, 5),
            id: STONE
        }));
        let use_key = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        s.world.set_block(p(4, 8, 6), LEVER_COBBLE_STONE, 5);
        assert!(s.target().is_none());
        s.player.pitch = 3.;
        s.step(use_key.clone()).unwrap();
        assert_eq!(s.world.meta(p(4, 8, 6)), 21);
        s.player.pitch = 0.;
        s.world.set_block(p(4, 8, 6), DOOR_PLANKS_OAK_TOP, 1);
        s.world.set_block(p(4, 7, 6), DOOR_PLANKS_OAK_BOTTOM, 1);
        s.step(use_key.clone()).unwrap();
        assert_eq!(s.world.meta(p(4, 8, 6)), 5);
        assert_eq!(s.world.meta(p(4, 7, 6)), 5);
        s.world.set_block(p(4, 8, 6), CHEST_PLANKS_OAK, 0);
        s.step(use_key).unwrap();
        s.step(InputFrame {
            commands: vec![InputCommand::StoreItem {
                player_slot: 0,
                container_slot: 3,
            }],
            ..Default::default()
        })
        .unwrap();
        let Some(Container::Chest(chest)) = s.world.container(p(4, 8, 6)) else {
            panic!()
        };
        assert_eq!(chest[3], Some(ItemStack::new(LOG_OAK, 64)));
        assert_eq!(s.inventory.held(), None);
        s.step(InputFrame {
            commands: vec![
                InputCommand::TakeItem { container_slot: 3 },
                InputCommand::Craft("minecraft:workbench/oak_log_to_wooden_planks".into()),
            ],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.inventory.held(), Some(ItemStack::new(LOG_OAK, 63)));
        assert_eq!(s.inventory.slots[1], Some(ItemStack::new(PLANKS_OAK, 4)));
    }
    {
        let mut s = Sim::new(flat()).unwrap();
        s.player.position = DVec3::new(4.5, 7., 4.5);
        s.player.set_creative(true);
        let click = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        s.world.set_block(p(4, 8, 7), STONE, 0);
        s.select_creative(TORCH_COAL);
        s.step(click.clone()).unwrap();
        assert_eq!(
            (s.world.block(p(4, 8, 6)), s.world.meta(p(4, 8, 6))),
            (TORCH_COAL, 4)
        );
        s.player.pitch = 35.;
        s.step(click.clone()).unwrap();
        assert_eq!(
            (s.world.block(p(4, 7, 6)), s.world.meta(p(4, 7, 6))),
            (TORCH_COAL, 5)
        );
        s.world.set_block(p(4, 7, 6), AIR, 0);
        s.select_creative(SLAB_COBBLE_STONE);
        s.step(click.clone()).unwrap();
        let slab = p(4, 7, 6);
        assert_eq!(
            (s.world.block(slab), s.world.meta(slab)),
            (SLAB_COBBLE_STONE, 0)
        );
        s.player.pitch = 28.;
        s.step(click.clone()).unwrap();
        assert_eq!(s.world.meta(slab), 1);
        let full = physics::bounds_at(&s.world, slab, SLAB_COBBLE_STONE, 1);
        let upper = physics::bounds_at(&s.world, slab, SLAB_COBBLE_STONE, 2);
        assert_eq!(
            (full.min_y, full.max_y, upper.min_y, upper.max_y),
            (7., 8., 7.5, 8.)
        );
        s.world.set_block(slab, AIR, 0);
        s.world.set_block(slab.offset(Direction::Up), AIR, 0);
        s.player.pitch = 35.;
        s.inventory.slots[0] = Some(ItemStack::new(DOOR_OAK, 1));
        s.step(click.clone()).unwrap();
        assert_eq!(
            (
                s.world.block(slab),
                s.world.block(slab.offset(Direction::Up))
            ),
            (DOOR_PLANKS_OAK_BOTTOM, DOOR_PLANKS_OAK_TOP)
        );
        assert_eq!(s.world.meta(slab) & 0xf0, 0xf0);
        assert_eq!(s.world.meta(slab.offset(Direction::Up)), s.world.meta(slab));
        s.player.position.x = 4.05;
        let events = s.step(click.clone()).unwrap();
        assert_ne!(s.world.meta(slab) & 4, 0);
        // AUDIO-22: the door sound is level event 1003, a positional world sound.
        assert_eq!(
        events
            .iter()
            .filter(
                |e| matches!(e, SimEvent::WorldSound { key, .. } if key.starts_with("random.door_"))
            )
            .count(),
        1
    );
        // The open door occupies the east side of the block.
        s.player.position.x = 4.95;
        s.step(click).unwrap();
        assert_eq!(s.world.meta(slab) & 4, 0);
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(8.5, 21., 8.95);
        sim.player.pitch = 60.;
        sim.player.grounded = true;
        sim.player.velocity.y = -0.08;
        let support = p(8, 20, 8);
        sim.world.set_block(support, CHEST_PLANKS_OAK, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(PLANKS_OAK, 2));
        assert_eq!(
            sim.easy_bridge_target(),
            Some((support.offset(Direction::South), Direction::Up))
        );
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert!(sim.screen.is_none());
        assert_eq!(
            sim.world.block(support.offset(Direction::South)),
            PLANKS_OAK
        );
        assert_eq!(sim.inventory.held().unwrap().count, 1);
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        // Only the back corner of the player overlaps solid ground.
        sim.world.set_block(p(7, 20, 7), STONE, 0);
        sim.player.position = DVec3::new(8.1, 21., 8.1);
        sim.player.velocity.y = -0.08;
        sim.player.pitch = 60.;
        sim.player.grounded = true;
        sim.inventory.slots[0] = Some(ItemStack::new(SLAB_COBBLE_STONE, 2));
        sim.placement_rotation = Some([180., 0.]);
        assert_eq!(sim.easy_bridge_target(), None);
        sim.placement_rotation = Some([180., 60.]);
        sim.player.pitch = 0.;
        let dest = p(8, 20, 8);
        assert_eq!(sim.easy_bridge_target(), Some((dest, Direction::Up)));
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            (sim.world.block(dest), sim.world.meta(dest)),
            (SLAB_COBBLE_STONE, 0)
        );
    }
    {
        use crate::art::{ART, PAINTING_ITEM};
        let mut s = Sim::new(flat()).unwrap();
        s.player.position = DVec3::new(4.5, 7., 4.5);
        s.world.set_block(p(4, 8, 5), STONE, 0);
        s.inventory.slots = [None; 36];
        s.inventory.slots[0] = Some(ItemStack::new(PAINTING_ITEM, 3));
        let use_key = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        // Kebab (index 0) on the north face of the stone.
        s.step(use_key.clone()).unwrap();
        assert_eq!(count_paintings(&s), 1);
        let e = s
            .extended_entities()
            .find(|e| e.pose.kind == crate::entities::WorldEntityKind::Painting)
            .unwrap();
        assert_eq!(
            e.data.get("Motive"),
            Some(&bta_core::nbt::NbtTag::String("Kebab".into()))
        );
        assert_eq!(e.pose.yaw, 0.0);
        let java_wall_inset = 4.9700000286102295;
        assert!(
            (e.pose.position - DVec3::new(4.5, 8.5, java_wall_inset)).length() < 1e-9,
            "{:?}",
            e.pose.position
        );
        assert_eq!(s.inventory.held().map(|i| i.count), Some(2));
        assert!(!s.take_painting_picker_request());
        // The spot is taken: placement fails, so the item use opens the picker instead.
        s.step(use_key.clone()).unwrap();
        assert_eq!(count_paintings(&s), 1);
        assert!(s.take_painting_picker_request());
        assert!(!s.take_painting_picker_request());
        // A 2x2 art needs a 2x2 wall; a single stone block cannot hold it.
        s.set_painting_art(22);
        assert_eq!(s.painting_art().key, "SkullAndRoses");
        let art = s.painting_art();
        s.world.set_block(p(8, 8, 5), STONE, 0);
        let at = sim::painting_position(p(8, 8, 5), 0, art);
        assert!((at - DVec3::new(8.0, 9.0, java_wall_inset)).length() < 1e-9);
        assert!(!s.painting_can_stay(at, 0, art));
        for (x, y) in [(7, 8), (7, 9), (8, 9)] {
            s.world.set_block(p(x, y, 5), STONE, 0);
        }
        assert!(s.painting_can_stay(at, 0, art));
        // ...but not over the Kebab already hanging at (4, 8).
        let over = sim::painting_position(p(4, 8, 5), 0, art);
        for (x, y) in [(3, 8), (3, 9), (4, 9)] {
            s.world.set_block(p(x, y, 5), STONE, 0);
        }
        assert!(!s.painting_can_stay(over, 0, art));
        // Sneaking never opens the picker; looking at the sky (air) without sneaking does.
        s.set_painting_art(ART.len() + 1);
        assert_eq!(s.painting_art().key, "Aztec");
        s.player.pitch = -90.;
        s.step(InputFrame {
            use_pressed: true,
            sneak: true,
            ..Default::default()
        })
        .unwrap();
        assert!(!s.take_painting_picker_request());
        s.step(use_key).unwrap();
        assert!(s.take_painting_picker_request());
        assert_eq!(sim::painting_direction(Direction::Up), None);
        assert_eq!(sim::painting_direction(Direction::East), Some(3));
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(4.5, 7., 4.5);
        sim.player.pitch = 35.;
        let plant = p(4, 7, 6);
        sim.world.set_block(plant.offset(Direction::Down), GRASS, 0);
        sim.inventory.slots[0] = Some(ItemStack::with_meta(FLOWER_YELLOW, 1, 32));
        let events = sim
            .step(InputFrame {
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
        assert!(events.contains(&SimEvent::BlockPlaced {
            pos: plant,
            id: FLOWER_YELLOW
        }));
        assert_eq!(sim.world.meta(plant), 160);
    }
}

fn count_paintings(s: &Sim) -> usize {
    s.extended_entities()
        .filter(|e| e.pose.kind == crate::entities::WorldEntityKind::Painting)
        .count()
}

#[test]
fn pebbles_jukebox_snowballs_and_switches() {
    {
        use crate::entities::WorldEntityKind;

        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(3.5, 7., 3.5);
        sim.player.pitch = 55.;
        sim.inventory.slots[0] = Some(ItemStack::new(AMMO_PEBBLE, 4));
        let aim = sim.target().unwrap();
        assert_eq!(aim.face, Direction::Up);
        let overlay = aim.pos.offset(Direction::Up);
        let use_pebble = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        for meta in 0..=2 {
            let events = sim.step(use_pebble.clone()).unwrap();
            assert!(events.contains(&SimEvent::BlockPlaced {
                pos: overlay,
                id: OVERLAY_PEBBLES,
            }));
            assert_eq!(sim.world.block(overlay), OVERLAY_PEBBLES);
            assert_eq!(sim.world.meta(overlay), meta);
            assert_eq!(sim.inventory.held().unwrap().count, 3 - u16::from(meta));
            assert!(
                !sim.extended_entities()
                    .any(|e| e.pose.kind == WorldEntityKind::Pebble)
            );
        }
        sim.step(use_pebble).unwrap();
        assert_eq!(sim.world.meta(overlay), 2);
        assert!(sim.inventory.held().is_none());
        assert!(
            sim.extended_entities()
                .any(|e| e.pose.kind == WorldEntityKind::Pebble)
        );

        let events = sim
            .step(InputFrame {
                attack_held: true,
                ..Default::default()
            })
            .unwrap();
        assert!(events.contains(&SimEvent::BlockBroken {
            pos: overlay,
            id: OVERLAY_PEBBLES
        }));
        assert!(
            sim.entities
                .render_states()
                .any(|e| e.kind == EntityKind::Dropped(ItemStack::new(AMMO_PEBBLE, 3)))
        );
    }
    {
        let mut sim = Sim::new(flat_area()).unwrap();
        sim.player.position = DVec3::new(4.5, 7., 4.5);
        let pos = p(4, 8, 7);
        sim.world.set_block(pos, JUKEBOX, 0);
        let click = InputFrame {
            use_pressed: true,
            ..Default::default()
        };

        for (id, event) in [
            (18384, "record.13"),
            (18385, "record.cat"),
            (18386, "record.blocks"),
            (18387, "record.chirp"),
            (18388, "record.far"),
            (18389, "record.mall"),
            (18390, "record.mellohi"),
            (18391, "record.stal"),
            (18392, "record.strad"),
            (18393, "record.ward"),
            (18394, "record.wait"),
            (18395, "record.dog"),
        ] {
            sim.inventory.slots[0] = Some(ItemStack::new(id, 1));
            let insert = sim.step(click.clone()).unwrap();
            assert!(insert.contains(&SimEvent::Record {
                pos,
                event: Some(event)
            }));
            assert!(sim.inventory.held().is_none());
            assert_eq!(sim.world.meta(pos), 1);
            assert_eq!(sim.world.container(pos), Some(Container::Jukebox(Some(id))));

            let eject = sim.step(click.clone()).unwrap();
            assert!(eject.contains(&SimEvent::Record { pos, event: None }));
            assert_eq!(sim.world.meta(pos), 0);
            assert_eq!(sim.world.container(pos), Some(Container::Jukebox(None)));
        }

        sim.inventory.slots[0] = Some(ItemStack::new(18385, 1));
        sim.player.gamemode = crate::player::Gamemode::Creative;
        let mut tap = click;
        tap.defer_hotbar_controls = true;
        sim.step(tap.clone()).unwrap();
        for _ in 0..10 {
            let idle = sim.step(InputFrame::default()).unwrap();
            assert!(!idle.iter().any(|e| matches!(e, SimEvent::Record { .. })));
            assert_eq!(
                sim.world.container(pos),
                Some(Container::Jukebox(Some(18385)))
            );
        }
        sim.step(tap.clone()).unwrap();
        let disc = sim.entities.render_states().last().unwrap();
        let (entity, start) = (disc.id, disc.position);
        sim.step(InputFrame::default()).unwrap();
        let end = sim
            .entities
            .render_states()
            .find(|e| e.id == entity)
            .unwrap()
            .position;
        assert!(end.y > start.y && (end.x != start.x || end.z != start.z));
        sim.step(tap).unwrap();
        let broken = sim
            .step(InputFrame {
                attack_held: true,
                ..Default::default()
            })
            .unwrap();
        assert!(broken.contains(&SimEvent::Record { pos, event: None }));
        assert!(broken.contains(&SimEvent::BlockBroken { pos, id: JUKEBOX }));
    }
    {
        let mut sim = Sim::new(World::new(42 ^ 0x5eed, WorldType::Flat)).unwrap();
        sim.player.position = DVec3::new(4.5, 7., 4.5);
        sim.inventory.slots[0] = Some(ItemStack::new(16460, 1));
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();

        let cue = sim
            .entity_sounds()
            .iter()
            .find(|cue| cue.key == "random.bow")
            .unwrap();
        assert_eq!(cue.position, sim.player.position);
        assert_eq!(cue.volume, 0.5);
        assert_eq!(cue.pitch, 0.36662757);
        assert!(
            sim.interaction_sounds()
                .iter()
                .all(|(_, key)| *key != "random.bow")
        );
    }
    {
        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(4.5, 7., 4.5);
        let pos = p(4, 8, 7);
        sim.world.set_block(p(4, 8, 8), STONE, 0);
        sim.world.set_block(pos, LEVER_COBBLE_STONE, 4);
        let click = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        sim.step(click.clone()).unwrap();
        assert_eq!(sim.switch_sounds(), [(pos, true)]);
        sim.step(click.clone()).unwrap();
        assert_eq!(sim.switch_sounds(), [(pos, false)]);

        sim.world.set_block(pos, BUTTON_STONE, 4);
        sim.step(click).unwrap();
        assert_eq!(sim.switch_sounds(), [(pos, true)]);
        let mut release = false;
        for _ in 0..=20 {
            sim.step(Default::default()).unwrap();
            release |= sim.switch_sounds().contains(&(pos, false));
        }
        assert!(release);
    }
}

#[test]
fn pickaxe_tiers_for_storage_blocks_and_nether_coal() {
    let sim = Sim::new(flat()).unwrap();
    for (pick, level) in [
        (TOOL_PICKAXE_WOOD, 0),
        (TOOL_PICKAXE_STONE, 1),
        (TOOL_PICKAXE_IRON, 2),
        (TOOL_PICKAXE_GOLD, 2),
        (TOOL_PICKAXE_DIAMOND, 3),
        (TOOL_PICKAXE_STEEL, 3),
    ] {
        let held = Some(ItemStack::new(pick, 1));
        for block in [420, 421, 422, 431, 432, 433, 434, 435, 437] {
            let required = if matches!(block, 431 | 433) { 1 } else { 2 };
            let props = inventory::MiningProperties::for_block(&sim.registry, block, held);
            assert_eq!(props.harvestable, level >= required, "{pick} on {block}");
            assert_eq!(props.silk_touch, pick == TOOL_PICKAXE_GOLD);
        }
    }
}

#[test]
fn tool_materials_have_distinct_damage_wear_and_fuel() {
    let reg = inventory::fallback_registry();
    for (ids, sword, durability, fuel) in [
        ([16396, 16397, 16398, 16399, 16418], 4, 64, 500),
        ([16400, 16401, 16402, 16403, 16419], 6, 128, 0),
        ([16395, 16384, 16385, 16386, 16420], 8, 384, 0),
        ([16411, 16412, 16413, 16414, 16422], 8, 384, 0),
        ([16404, 16405, 16406, 16407, 16421], 12, 1536, 0),
        ([16493, 16494, 16495, 16496, 16497], 10, 4608, 0),
    ] {
        let axe = sword / 2 + 1;
        for (id, damage) in ids.into_iter().zip([sword, axe - 2, axe - 1, axe, axe]) {
            let stack = ItemStack::new(id, 1);
            assert_eq!(stack.max_stack_size(&reg), 1);
            assert_eq!(Furnace::fuel_ticks(&reg, stack), fuel);
            assert_eq!(reg.item_props(id).unwrap().attack_damage, damage);
            let wear = if id == ids[0] { 1 } else { 2 };
            assert_eq!(inventory::attack_tool_wear(id), Some((wear, durability)));
        }
    }
}

#[test]
fn mining_swing_matches_java_hold_cadence() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.position = DVec3::new(3.5, 7., 3.5);
    sim.world.set_block(p(3, 8, 5), STONE, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_WOOD, 1));
    let mut progress = Vec::new();
    for tick in 0..12 {
        sim.step(InputFrame {
            attack_held: true,
            attack_click: Some(if tick % 4 == 0 {
                AttackClick::Any
            } else {
                AttackClick::Inactive
            }),
            ..Default::default()
        })
        .unwrap();
        progress.push(sim.player.swing_progress);
    }
    assert!(
        sim.mining.is_some(),
        "wood pickaxe should still be mining stone"
    );
    // Live 8.0.1 hold: clickMouse force-swings every 4 ticks, so progress
    // runs 0, 1/8, 2/8, 3/8 and restarts instead of completing an 8-tick loop.
    let expected: Vec<f32> = (0..12).map(|tick| (tick % 4) as f32 / 8.).collect();
    assert_eq!(progress, expected);

    let mut held_only = Sim::new(flat()).unwrap();
    held_only.player.position = DVec3::new(3.5, 7., 3.5);
    held_only.world.set_block(p(3, 8, 5), STONE, 0);
    held_only.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_WOOD, 1));
    let mut held_progress = Vec::new();
    for _ in 0..12 {
        held_only
            .step(InputFrame {
                attack_held: true,
                ..Default::default()
            })
            .unwrap();
        held_progress.push(held_only.player.swing_progress);
    }
    assert_eq!(held_progress, expected);

    // After the opening click, Inactive hold uses continueDestroyBlock's
    // unforced swingItem(false), which waits out the 5-tick cooldown.
    let mut unforced = Sim::new(flat()).unwrap();
    unforced.player.position = DVec3::new(3.5, 7., 3.5);
    unforced.world.set_block(p(3, 8, 5), STONE, 0);
    unforced.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_WOOD, 1));
    let mut unforced_progress = Vec::new();
    for tick in 0..12 {
        unforced
            .step(InputFrame {
                attack_held: true,
                attack_click: Some(if tick == 0 {
                    AttackClick::Any
                } else {
                    AttackClick::Inactive
                }),
                ..Default::default()
            })
            .unwrap();
        unforced_progress.push(unforced.player.swing_progress);
    }
    assert!(
        unforced.mining.is_some(),
        "wood pickaxe should still be mining stone"
    );
    let unforced_expected: Vec<f32> = (0..12).map(|tick| (tick % 5) as f32 / 8.).collect();
    assert_eq!(unforced_progress, unforced_expected);

    // Auto Hit off repeats as Tile. A nearer actor is the mouse-over, so the
    // block behind it must not force another clickMouse swing.
    let mut actor_front = Sim::new(flat()).unwrap();
    actor_front.player.position = DVec3::new(3.5, 7., 3.5);
    actor_front.world.set_block(p(3, 7, 4), STONE, 0);
    actor_front.world.set_block(p(3, 8, 5), STONE, 0);
    actor_front.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_WOOD, 1));
    actor_front.entities.spawn_extended(
        crate::entities::WorldEntityKind::Mob(crate::entities::MobSpecies::Cow),
        DVec3::new(3.5, 8., 4.4),
        DVec3::ZERO,
    );
    assert!(
        actor_front.target().is_some(),
        "stone remains behind the cow"
    );
    assert!(
        actor_front
            .hovered_entity(actor_front.target(), 1.)
            .is_some(),
        "cow should be nearer than the stone"
    );
    let mut actor_progress = Vec::new();
    for tick in 0..12 {
        actor_front
            .step(InputFrame {
                attack_held: true,
                attack_click: Some(if tick == 0 {
                    AttackClick::Any
                } else if tick % 4 == 0 {
                    AttackClick::Tile
                } else {
                    AttackClick::Inactive
                }),
                ..Default::default()
            })
            .unwrap();
        actor_progress.push(actor_front.player.swing_progress);
        assert!(
            actor_front
                .hovered_entity(actor_front.target(), 1.)
                .is_some(),
            "cow stays in front of the stone"
        );
    }
    assert!(actor_front.mining.is_none());
    assert_eq!(actor_front.world.block(p(3, 8, 5)), STONE);
    let actor_expected: Vec<f32> = (0..12)
        .map(|tick| {
            if tick == 0 || tick >= 8 {
                0.
            } else {
                tick as f32 / 8.
            }
        })
        .collect();
    assert_eq!(actor_progress, actor_expected);

    // A carried block only holds back the swing at a tile, not at a miss. Spectators
    // swing as well, without mining.
    for (held, tile, click, swings) in [
        (true, false, AttackClick::Any, true),
        (true, false, AttackClick::Tile, false),
        (true, true, AttackClick::Any, false),
        (false, true, AttackClick::Any, true),
    ] {
        let mut clicker = Sim::new(flat()).unwrap();
        clicker.player.position = DVec3::new(3.5, 7., 3.5);
        if tile {
            clicker.world.set_block(p(3, 8, 5), STONE, 0);
        }
        if held {
            clicker.player.held_object = Some(crate::HeldObject {
                block: DIRT,
                meta: 0,
                entity: None,
            });
        } else {
            clicker.player.gamemode = crate::Gamemode::Spectator;
        }
        for click in [click, AttackClick::Inactive] {
            clicker
                .step(InputFrame {
                    attack_held: true,
                    attack_click: Some(click),
                    ..Default::default()
                })
                .unwrap();
        }
        assert_eq!(
            clicker.player.swing_progress > 0.,
            swings,
            "{held}, {tile}, {click:?}"
        );
        assert!(clicker.mining.is_none());
    }
}
