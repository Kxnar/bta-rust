use super::*;
use crate::inventory;

#[test]
fn seat_item_places_and_swings() {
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

#[test]
fn mining_placement_pickup_and_furnace() {
    let mut sim = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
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

#[test]
fn creative_placement_overlap_and_interactions() {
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
    s.step(use_key.clone()).unwrap();
    assert_eq!(s.world.meta(p(4, 8, 6)), 21);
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

#[test]
fn tools_mining_levels_and_drops() {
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
    assert_eq!(drop(ORE_DIAMOND_STONE, wood, &mut rng), None);
    assert_eq!(
        drop(ORE_DIAMOND_STONE, iron, &mut rng),
        Some(ItemStack::new(DIAMOND, 1))
    );
    assert_eq!(
        drop(ORE_COAL_STONE, wood, &mut rng),
        Some(ItemStack::new(COAL, 1))
    );
    assert_eq!(
        drop(ORE_IRON_STONE, iron, &mut rng),
        Some(ItemStack::new(ORE_RAW_IRON, 1))
    );
    assert_eq!(drop(GRASS, hand, &mut rng), Some(ItemStack::new(DIRT, 1)));
    assert_eq!(drop(GLASS, iron, &mut rng), None);
}

#[test]
fn aimed_placement_torches_slabs_and_doors() {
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
    s.player.position.x = 4.05;
    s.step(click.clone()).unwrap();
    assert_ne!(s.world.meta(slab) & 4, 0);
    assert_eq!(s.interaction_sounds().len(), 1);
    // The open door occupies the east side of the block.
    s.player.position.x = 4.95;
    s.step(click).unwrap();
    assert_eq!(s.world.meta(slab) & 4, 0);
}

#[test]
fn bridge_preview_places_the_highlighted_face_without_opening_support() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.position = DVec3::new(8.5, 21., 8.95);
    sim.player.pitch = 60.;
    sim.player.grounded = true;
    sim.player.velocity.y = -0.08;
    let support = p(8, 20, 8);
    sim.world.set_block(support, CHEST_PLANKS_OAK, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(PLANKS_OAK, 2));
    assert_eq!(sim.easy_bridge_target(), Some((support, Direction::South)));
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

fn count_paintings(s: &Sim) -> usize {
    s.extended_entities()
        .filter(|e| e.pose.kind == crate::entities::WorldEntityKind::Painting)
        .count()
}

#[test]
fn painting_places_selected_art_or_opens_the_picker() {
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
    assert!(
        (e.pose.position - DVec3::new(4.5, 8.5, 4.97)).length() < 1e-9,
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
    assert!((at - DVec3::new(8.0, 9.0, 4.97)).length() < 1e-9);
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

#[test]
fn mining_middle_cane_drops_two_inventory_items_and_leaves_root() {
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

#[test]
fn fern_only_drops_for_silk_touch_or_shears() {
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

#[test]
fn pebble_use_accumulates_then_throws_and_breaks_back_into_items() {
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
