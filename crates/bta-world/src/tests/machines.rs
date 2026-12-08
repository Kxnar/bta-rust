use super::*;

#[test]
fn basket_withdraws_without_a_gui_and_absorbs_drops_up_to_1728_units() {
    let mut s = Sim::new(flat()).unwrap();
    s.player.position = DVec3::new(4.5, 7., 4.5);
    let b = p(4, 7, 6);
    s.world.set_block(b, 900, 0);
    // Withdrawing an empty basket does nothing (the use falls through).
    assert!(!s.withdraw_basket(b));
    let mut items = std::collections::BTreeMap::new();
    items.insert((COBBLE_STONE, 0), 100);
    items.insert((QUIVER, 0), 2);
    assert!(s.set_basket(b, items.clone()));
    assert_eq!(s.basket_units(&items), 100 + 2 * 64);
    // Only one free slot: 64 cobblestone fit, the rest stays in the basket.
    s.inventory.slots = [Some(ItemStack::new(LOG_OAK, 64)); 36];
    s.inventory.slots[5] = None;
    assert!(s.withdraw_basket(b));
    assert_eq!(s.inventory.slots[5], Some(ItemStack::new(COBBLE_STONE, 64)));
    let left = s.basket(b).unwrap();
    assert_eq!(left.get(&(COBBLE_STONE, 0)), Some(&36));
    assert_eq!(left.get(&(QUIVER, 0)), Some(&2));
    // A held stack is never inserted; the use withdraws instead (no screen opens).
    s.inventory.slots = [None; 36];
    s.inventory.slots[0] = Some(ItemStack::new(LOG_OAK, 10));
    s.player.pitch = 40.;
    s.step(InputFrame {
        use_pressed: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(s.screen, None);
    assert!(s.basket(b).unwrap().is_empty());
    assert_eq!(s.inventory.slots[0], Some(ItemStack::new(LOG_OAK, 10)));
    // Absorb drops above the basket: 1728 units of 64-stack items, no more.
    s.player.position = DVec3::new(30.5, 7., 30.5);
    let b2 = p(12, 7, 12);
    s.world.set_block(b2, 900, 0);
    for _ in 0..28 {
        s.entities.spawn(
            EntityKind::Dropped(ItemStack::new(COBBLE_STONE, 64)),
            DVec3::new(12.5, 7.6, 12.5),
            DVec3::ZERO,
        );
    }
    s.step(Default::default()).unwrap();
    let got = s.basket(b2).unwrap();
    assert_eq!(got.get(&(COBBLE_STONE, 0)), Some(&1728));
    let loose: u32 = s
        .entities
        .render_states()
        .filter_map(|e| match e.kind {
            EntityKind::Dropped(st) => Some(u32::from(st.count)),
            _ => None,
        })
        .sum();
    assert_eq!(loose, 28 * 64 - 1728);
    // `dropContents` empties the basket into item entities.
    assert!(s.basket_drop_contents(b2));
    assert!(s.basket(b2).unwrap().is_empty());
}

#[test]
fn sneak_pickup_place_roundtrip_and_carried_basket_capacity() {
    use bta_core::nbt::NbtTag as Tag;
    let use_key = InputFrame {
        sneak: true,
        use_pressed: true,
        ..Default::default()
    };
    for block in [BASKET, 683] {
        let mut s = Sim::new(flat()).unwrap();
        s.player.position = DVec3::new(4.5, 7., 4.5);
        s.player.pitch = 40.;
        s.inventory.slots = [None; 36];
        let pos = p(4, 7, 6);
        let meta = if block == BASKET { 0 } else { 0xb0 };
        s.world.set_block(pos, block, meta);
        let container = if block == BASKET {
            Container::Basket {
                items: [((QUIVER, 0), 26), ((COBBLE_STONE, 5), 61)].into(),
            }
        } else {
            Container::Chest(std::array::from_fn(|i| {
                Some(ItemStack {
                    id: STONE,
                    meta: i as i16,
                    count: 31,
                })
            }))
        };
        s.world.set_container(pos, container.clone());
        let mut tile = s.world.tile_tag(pos).unwrap().clone();
        let Tag::Compound(fields) = &mut tile else {
            panic!()
        };
        fields.insert("CustomName".into(), Tag::String("Sample".into()));
        s.world.restore_tile(pos, tile.clone());
        s.step(use_key.clone()).unwrap();
        assert_eq!(s.world.block(pos), AIR);
        assert_eq!(s.screen, None);
        assert_eq!(s.player.held_object.as_ref().unwrap().entity, Some(tile));
        if block == BASKET {
            // The item's center lies outside the carried AABB; its box overlaps.
            let drop = s.player.position + DVec3::new(0.55, 1.8, 0.);
            s.entities.spawn(
                EntityKind::Dropped(ItemStack {
                    id: COBBLE_STONE,
                    meta: 5,
                    count: 8,
                }),
                drop,
                DVec3::ZERO,
            );
            s.step(Default::default()).unwrap();
            assert!(
                s.entities
                    .render_states()
                    .any(|e| matches!(e.kind, EntityKind::Dropped(ItemStack { count: 5, .. })))
            );
        }
        // The newly selected hotbar item must not handle this click.
        s.inventory.slots[0] = Some(ItemStack::new(PLANKS_OAK, 12));
        s.world.set_block(p(4, 7, 7), STONE, 0);
        s.player.pitch = 18.;
        let events = s.step(use_key.clone()).unwrap();
        let dest = events
            .iter()
            .find_map(|e| match e {
                SimEvent::BlockPlaced { pos, id } if *id == block => Some(*pos),
                _ => None,
            })
            .unwrap();
        assert_eq!(s.world.meta(dest), meta);
        assert!(s.player.held_object.is_none());
        assert_eq!(
            s.world.tile_tag(dest).unwrap().get_string("CustomName"),
            Some("Sample")
        );
        assert_eq!(s.inventory.held(), Some(ItemStack::new(PLANKS_OAK, 12)));
        if block == BASKET {
            assert_eq!(s.basket(dest).unwrap().get(&(COBBLE_STONE, 5)), Some(&64));
            assert_eq!(s.basket_units(&s.basket(dest).unwrap()), 1728);
        } else {
            assert_eq!(s.world.container(dest), Some(container));
        }
    }
}

#[test]
fn activator_edges_delay_locks_and_native_basket_drops() {
    use bta_core::nbt::NbtTag as Tag;
    let mut s = Sim::new(flat()).unwrap();
    let a = p(11, 7, 11);
    let front = a.offset(Direction::East);
    let power = a.offset(Direction::West);
    s.world.set_block(a, ACTIVATOR, Direction::East as u8);
    s.world.set_block(front, 434, 0);
    s.step(Default::default()).unwrap();
    assert_eq!(
        s.world.meta(a) & 8,
        0,
        "a weak source on the output face is ignored"
    );
    s.world.set_block(front, BASKET, 0);
    let contents = [((COBBLE_STONE, 4), 70), ((QUIVER, 1), 2)].into();
    assert!(s.set_basket(front, contents));
    let mut tile = s.world.tile_tag(front).unwrap().clone();
    let Tag::Compound(fields) = &mut tile else {
        panic!()
    };
    let Some(Tag::List { items, .. }) = fields.get_mut("Items") else {
        panic!()
    };
    let Tag::Compound(first) = &mut items[0] else {
        panic!()
    };
    first.insert(
        "Data".into(),
        Tag::Compound([("State".into(), Tag::String("sample".into()))].into()),
    );
    s.world.restore_tile(front, tile);
    let mut slots = [None; 9];
    slots[2] = Some(ItemStack::new(STONE, 7));
    let Some(Container::Activator { locked_slots, .. }) = s.world.container(a) else {
        panic!()
    };
    assert!(s.world.set_container(
        a,
        Container::Activator {
            slots,
            stack_selector: 8,
            locked_slots,
        }
    ));
    assert!(s.toggle_activator_lock(a, 0));
    s.world.set_block(power, 434, 0);
    s.step(Default::default()).unwrap();
    assert_ne!(s.world.meta(a) & 8, 0);
    assert_eq!(s.activator(a), Some((slots, 8)));
    s.world.set_block(power, AIR, 0);
    s.step(Default::default()).unwrap();
    assert_eq!(s.world.meta(a) & 8, 0);
    assert_eq!(s.activator(a), Some((slots, 8)));
    s.step(Default::default()).unwrap();
    assert!(s.basket(front).unwrap().is_empty());
    assert_eq!(s.activator(a), Some((slots, 1)));
    let drops: Vec<_> = s
        .entities
        .render_states()
        .filter_map(|e| match e.kind {
            EntityKind::Dropped(st) => Some((e.id, st)),
            _ => None,
        })
        .collect();
    let mut counts: Vec<_> = drops.iter().map(|(_, s)| (s.id, s.meta, s.count)).collect();
    counts.sort();
    assert_eq!(
        counts,
        [
            (COBBLE_STONE, 4, 6),
            (COBBLE_STONE, 4, 64),
            (QUIVER, 1, 1),
            (QUIVER, 1, 1)
        ]
    );
    for (id, stack) in drops {
        if stack.id == COBBLE_STONE {
            let tag = &s.entities.data_mut(id).unwrap()["Item"];
            assert_eq!(tag.get("Data").unwrap().get_string("State"), Some("sample"));
        }
    }
    assert!(s.toggle_activator_lock(a, 1)); // advances to the occupied slot
    s.world.set_block(power, 434, 0);
    for _ in 0..6 {
        s.step(Default::default()).unwrap();
    }
    assert_eq!(
        s.activator(a),
        Some((slots, 3)),
        "sustained power fires once"
    );
    assert!(
        !s.basket(front).unwrap().is_empty(),
        "occupied slot did not discharge"
    );
}

#[test]
fn carried_basket_drops_once_on_death_even_with_keep_inventory() {
    let mut s = Sim::new(flat()).unwrap();
    s.player.position = DVec3::new(4.5, 7., 4.5);
    s.player.pitch = 40.;
    s.inventory.slots = [None; 36];
    let pos = p(4, 7, 6);
    s.world.set_block(pos, BASKET, 0);
    s.set_basket(pos, [((COBBLE_STONE, 7), 70)].into());
    s.step(InputFrame {
        use_pressed: true,
        sneak: true,
        ..Default::default()
    })
    .unwrap();
    assert!(s.player.held_object.is_some());
    s.inventory.slots[0] = Some(ItemStack::new(STONE, 5));
    s.execute_command("/gamerule keepInventory true");
    let center = BlockPos::from_coords(s.player.eye().to_array());
    for y in center.y - 1..=center.y + 1 {
        for x in center.x - 1..=center.x + 1 {
            for z in center.z - 1..=center.z + 1 {
                s.world.set_block(p(x, y, z), STONE, 0);
            }
        }
    }
    s.player.dead = true;
    for _ in 0..2 {
        s.step(Default::default()).unwrap();
    }
    assert!(s.player.held_object.is_none());
    assert_eq!(s.inventory.held(), Some(ItemStack::new(STONE, 5)));
    let mut drops: Vec<_> = s
        .entities
        .render_states()
        .filter_map(|e| match e.kind {
            EntityKind::Dropped(st) => Some((st.id, st.meta, st.count)),
            _ => None,
        })
        .collect();
    drops.sort();
    assert_eq!(
        drops,
        [
            (COBBLE_STONE, 7, 6),
            (COBBLE_STONE, 7, 64),
            (BASKET_ITEM, 0, 1)
        ]
    );
}

#[test]
fn basket_discharge_positions_and_velocities_follow_java_float_arithmetic() {
    let mut s = Sim::new(flat()).unwrap();
    let p = p(4, 7, 6);
    s.world.set_block(p, BASKET, 0);
    s.set_basket(p, [((COBBLE_STONE, 6), 100)].into());
    assert!(s.basket_drop_contents(p));
    let mut random = bta_core::rng::JavaRandom::new(s.world.generator.seed);
    let entities = s.entities.records();
    let drops = &entities[&p.chunk()];
    assert_eq!(drops.len(), 2);
    for (record, size) in drops.iter().zip([64, 36]) {
        let offset = [p.x, p.y, p.z]
            .map(|coord| f64::from(coord as f32 + (random.next_float() * 0.8 + 0.1)));
        assert_eq!(
            save_state::vector(record, "Pos").unwrap().to_array(),
            offset
        );
        let speed =
            [0., 0.25, 0.].map(|bias| f64::from(random.next_gaussian() as f32 * 0.05 + bias));
        assert_eq!(
            save_state::vector(record, "Motion").unwrap().to_array(),
            speed
        );
        assert_eq!(record.get("Item").unwrap().get_byte("Count"), Some(size));
    }
}

#[test]
fn all_locked_activator_skips_reaction_and_resumes_at_unlocked_slot() {
    let mut s = Sim::new(flat()).unwrap();
    let a = p(11, 7, 11);
    let b = a.offset(Direction::North);
    let power = a.offset(Direction::South);
    s.world.set_block(a, ACTIVATOR, Direction::North as u8);
    s.world.set_block(b, BASKET, 0);
    s.set_basket(b, [((LOG_OAK, 0), 1)].into());
    for i in 0..9 {
        assert!(s.toggle_activator_lock(a, i));
    }
    s.world.set_block(power, 434, 0);
    for _ in 0..3 {
        s.step(Default::default()).unwrap();
    }
    assert_eq!(s.basket(b).unwrap().len(), 1);
    assert_eq!(s.activator(a).unwrap().1, 0);
    assert_eq!(
        s.world.tile_tag(a).unwrap().get_short("LockedSlots"),
        Some(511)
    );
    assert!(s.toggle_activator_lock(a, 6));
    assert_eq!(s.activator(a).unwrap().1, 6);
    s.world.set_block(power, AIR, 0);
    s.step(Default::default()).unwrap();
    s.world.set_block(power, 434, 0);
    for _ in 0..3 {
        s.step(Default::default()).unwrap();
    }
    assert!(s.basket(b).unwrap().is_empty());
    assert_eq!(s.activator(a).unwrap().1, 6);
}

#[test]
fn supported_machine_tiles_move_with_payload_and_butterfly_jars_are_collected() {
    for block in [
        FURNACE_STONE_IDLE,
        FURNACE_BLAST_IDLE,
        TROMMEL_IDLE,
        DISPENSER,
        ACTIVATOR,
        874,
        920,
    ] {
        let mut s = Sim::new(flat()).unwrap();
        s.player.position = DVec3::new(4.5, 7., 4.5);
        s.player.pitch = 40.;
        s.inventory.slots = [None; 36];
        let pos = p(4, 7, 6);
        if block == 920 {
            s.player.pitch = 25.;
            s.world.set_block(pos.offset(Direction::Up), STONE, 0);
        }
        s.world.set_block(pos, block, 5);
        let carriable = !matches!(block, 874 | 920);
        let mut tile = s.world.container(pos).unwrap();
        if carriable {
            let slot = tile.slot_mut(0, false).unwrap();
            *slot = Some(ItemStack::new(COBBLE_STONE, 11));
            s.world.set_container(pos, tile.clone());
        }
        s.step(InputFrame {
            use_pressed: true,
            sneak: true,
            ..Default::default()
        })
        .unwrap();
        if !carriable {
            assert!(s.player.held_object.is_none());
            if block == 920 {
                assert_eq!(s.world.block(pos), AIR);
                assert!(s.entities.render_states().any(
                    |entity| matches!(entity.kind, EntityKind::Dropped(item) if item.id == 16539)
                ));
            } else {
                assert_eq!(s.world.block(pos), block);
            }
            continue;
        }
        let held = s.player.held_object.as_ref().unwrap();
        assert_eq!((held.block, held.meta), (block, Direction::North as u8));
        let carried = Container::decode(held.entity.as_ref().unwrap()).unwrap();
        assert_eq!(carried.slots(), tile.slots());
        if let Container::Trommel(t) = carried {
            assert_eq!(t.next_input, 1, "heldTick ran the machine once");
        }
        s.step(InputFrame {
            commands: vec![InputCommand::DropItem],
            ..Default::default()
        })
        .unwrap();
        assert!(s.player.held_object.is_none());
        assert!(
            s.tile_entities()
                .any(|(p, c)| s.world.block(p) == block && c.slots() == tile.slots())
        );
    }
}

#[test]
fn empty_native_carried_basket_collects_distinct_item_data() {
    use bta_core::nbt::NbtTag as Tag;
    let mut s = Sim::new(flat()).unwrap();
    s.player.position = DVec3::new(4.5, 7., 4.5);
    let mut entity = Container::Basket {
        items: Default::default(),
    }
    .encode(p(1, 7, 1), None);
    let Tag::Compound(fields) = &mut entity else {
        panic!()
    };
    fields.insert(
        "Items".into(),
        Tag::List {
            elem_tag: 0,
            items: Vec::new(),
        },
    );
    s.player.held_object = Some(HeldObject {
        block: BASKET,
        meta: 0,
        entity: Some(entity),
    });
    for name in ["first", "second", "first"] {
        let stack = ItemStack::new(STONE, 3);
        let id = s
            .entities
            .spawn(EntityKind::Dropped(stack), s.player.position, DVec3::ZERO);
        let mut fields = save_state::write_stack(stack, None);
        fields.insert(
            "Data".into(),
            Tag::Compound([("State".into(), Tag::String(name.into()))].into()),
        );
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("Item".into(), Tag::Compound(fields));
    }
    s.step(Default::default()).unwrap();
    let tile = s.player.held_object.unwrap().entity.unwrap();
    let Tag::List { elem_tag, items } = tile.get("Items").unwrap() else {
        panic!()
    };
    assert_eq!(*elem_tag, 10);
    let counts: Vec<_> = items
        .iter()
        .map(|entry| {
            (
                entry.get("Data").unwrap().get_string("State").unwrap(),
                entry.get_short("Count").unwrap(),
            )
        })
        .collect();
    assert_eq!(counts, [("first", 6), ("second", 3)]);
}
