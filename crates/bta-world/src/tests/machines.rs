use super::*;

#[test]
fn basket_storage_pickup_and_discharge() {
    let blocks = flat().blocks;
    for (count, level) in [(0, 0), (1, 1), (172, 1), (173, 2), (1728, 10), (1750, 10)] {
        let tile = crate::containers::Container::Basket {
            items: [((STONE, 0), count)].into(),
        }
        .encode(p(4, 7, 6), None);
        assert_eq!(crate::containers::basket_fill_level(&tile, &blocks), level);
    }
    // MECH-13/14: the loop guard sees real contents, importItemStack uses
    // cached fill, and only the last eligible candidate controls refresh.
    for (initial, count, last, total, cached) in [
        (1690, 30, ItemStack::new(STONE, 30), 1750, 1750),
        (1700, 5, ItemStack::new(QUIVER, 1), 1705, 1700),
    ] {
        let mut sim = Sim::new(flat()).unwrap();
        let pos = p(4, 7, 6);
        sim.world.set_block(pos, BASKET, 0);
        assert!(sim.set_basket(pos, [((STONE, 0), initial)].into()));
        let spawn = |s: &mut Sim, stack| {
            s.entities.spawn(
                EntityKind::Dropped(stack),
                DVec3::new(4.5, 8., 6.5),
                DVec3::ZERO,
            );
        };
        spawn(&mut sim, ItemStack::new(STONE, count));
        spawn(&mut sim, last);
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.basket(pos).unwrap()[&(STONE, 0)], total);
        let tile = sim.world.tile_tag(pos).unwrap();
        assert_eq!(
            crate::containers::basket_fill(tile, &sim.world.blocks),
            cached
        );
        let saved = sim.world.chunk_data(pos.chunk()).unwrap();
        let tile = saved
            .tile_entities
            .iter()
            .find(|t| crate::containers::position(t) == Some(pos))
            .unwrap();
        assert_eq!(
            crate::containers::basket_fill(tile, &sim.world.blocks),
            u64::from(total)
        );
        if initial == 1700 {
            spawn(&mut sim, ItemStack::new(STONE, 28));
            sim.step(Default::default()).unwrap();
            assert_eq!(sim.basket(pos).unwrap()[&(STONE, 0)], 1733);
        }
    }

    {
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
    {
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
                    Some(ItemStack::with_meta(STONE, 31, i as i16))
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
                    EntityKind::Dropped(ItemStack::with_meta(COBBLE_STONE, 8, 5)),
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
    {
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
    {
        let mut s = Sim::new(flat()).unwrap();
        let p = p(4, 7, 6);
        s.world.set_block(p, BASKET, 0);
        s.set_basket(p, [((COBBLE_STONE, 6), 100)].into());
        assert!(s.basket_drop_contents(p));
        let mut random = bta_core::rng::JavaRandom::new(s.world.generator.seed);
        let entities = s.entities.records(None);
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
    {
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
            let mut stack = ItemStack::new(STONE, 3);
            stack.data = ItemData::intern([("State".into(), Tag::String(name.into()))].into());
            s.entities
                .spawn(EntityKind::Dropped(stack), s.player.position, DVec3::ZERO);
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
    {
        use bta_core::nbt::NbtTag as Tag;
        let mut sim = Sim::new(flat()).unwrap();
        let pos = p(4, 7, 6);
        sim.world.set_block(pos, BASKET, 0);
        let tagged = |count, charges| {
            let mut stack = ItemStack::new(STONE, count);
            stack.data = crate::ItemData::intern([("Charges".into(), Tag::Int(charges))].into());
            stack
        };
        let mut entries = Vec::new();
        for stack in [tagged(70, 1), tagged(4, 2)] {
            crate::containers::add_basket_stack(&mut entries, stack);
        }
        let Tag::Compound(mut tile) = sim.world.tile_tag(pos).unwrap().clone() else {
            panic!()
        };
        tile.insert(
            "Items".into(),
            Tag::List {
                elem_tag: 10,
                items: entries,
            },
        );
        for (free, left) in [
            (36, vec![]),
            (2, vec![(4, 2)]),
            (1, vec![(6, 1), (4, 2)]),
            (0, vec![(70, 1), (4, 2)]),
        ] {
            sim.world.restore_tile(pos, Tag::Compound(tile.clone()));
            sim.inventory.slots.fill(Some(ItemStack::new(DIRT, 64)));
            sim.inventory.slots[..free].fill(None);
            assert!(sim.withdraw_basket(pos));
            let stacks = [tagged(64, 1), tagged(6, 1), tagged(4, 2)];
            assert_eq!(
                sim.inventory.slots[..free]
                    .iter()
                    .flatten()
                    .copied()
                    .collect::<Vec<_>>(),
                stacks[..free.min(3)]
            );
            let mut expected = Vec::new();
            for (count, charges) in left {
                crate::containers::add_basket_stack(&mut expected, tagged(count, charges));
            }
            assert_eq!(
                sim.world.tile_tag(pos).unwrap().get_list("Items").unwrap(),
                expected.as_slice()
            );
        }
    }
}

#[test]
fn activator_and_machine_tile_motion() {
    {
        use bta_core::nbt::NbtTag as Tag;
        let mut s = Sim::new(flat()).unwrap();
        let a = p(11, 7, 11);
        let front = a.offset(Direction::East);
        let power = a.offset(Direction::West);
        s.world.set_block(a, ACTIVATOR, Direction::East as u8);
        // Lit redstone ore gives weak power only. A redstone block would also
        // directly power the activator, which hasSignal(self) then reads.
        s.world.set_block(front, 400, 0);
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
        // The update scheduled two ticks after the edge fires on this step even
        // though the power is gone (BlockLogicActivator.updateTick).
        s.step(Default::default()).unwrap();
        assert_eq!(s.world.meta(a) & 8, 0);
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
    {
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
        // The power edge happened before the world tick, so the activator's
        // two-tick update runs on the second step (Java runtime + 2).
        for _ in 0..2 {
            s.step(Default::default()).unwrap();
        }
        assert!(s.basket(b).unwrap().is_empty());
        assert_eq!(s.activator(a).unwrap().1, 6);
    }
    {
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
}

/// SAVE-15, SAVE-23, SAVE-26, SAVE-27, SAVE-28: Java's tile readers.
#[test]
fn legacy_tiles_netherrack_and_trommel_save() {
    // MECH-11: WeightedRandomBag owns the selector. Each selected loot
    // object consumes its own yield and metadata draws.
    {
        use bta_core::registry::WeightedOutputSpec;
        use bta_core::rng::JavaRandom;
        let mut reg = registry();
        let mut recipe = reg.recipes[2].clone();
        recipe.weighted_outputs = ["log", "plank"]
            .map(|id| WeightedOutputSpec {
                stack: spec(id, 1),
                weight: 1.,
                min_yield: 1,
                max_yield: 5,
                meta_range: Some([0, 7]),
            })
            .to_vec();
        reg.trommel_recipes.push(recipe);
        let mut streams = crate::machines::MachineRandom::new(123);
        let mut seeds = JavaRandom::new(123);
        let mut selector = JavaRandom::new(seeds.next_long());
        let mut loot = [None, None];
        for _ in 0..16 {
            let i = usize::from(selector.next_double() > 0.5);
            let rng = loot[i].get_or_insert_with(|| JavaRandom::new(seeds.next_long()));
            let expected = ItemStack::with_meta(
                [LOG_OAK, PLANKS_OAK][i],
                1 + rng.next_int_bounded(5) as u16,
                rng.next_int_bounded(8) as i16,
            );
            assert_eq!(streams.roll(&reg, 0), Some(expected));
        }
    }

    {
        use bta_core::nbt::NbtTag as Tag;
        let tile = |id: &str, fields: Vec<(&str, Tag)>| {
            let mut c = bta_core::nbt::Compound::from([("id".into(), Tag::String(id.into()))]);
            for (k, v) in fields {
                c.insert(k.into(), v);
            }
            Container::decode(&Tag::Compound(c))
        };
        let sign = tile(
            "minecraft:sign",
            vec![("Text1", Tag::String("ABCDEFGHIJKLMNOP".into()))],
        );
        let Some(Container::Sign(lines)) = sign else {
            panic!()
        };
        assert_eq!(lines[0], "ABCDEFGHIJKLMNO");
        for (saved, color) in [(3, 3), (4, 0), (-1, 0)] {
            assert_eq!(
                tile("minecraft:jar_butterfly", vec![("color", Tag::Byte(saved))]),
                Some(Container::JarButterfly { color })
            );
        }
        let spawner = |fields| match tile("minecraft:mob_spawner", fields) {
            Some(Container::MobSpawner { entity_id, delay }) => (entity_id, delay),
            other => panic!("{other:?}"),
        };
        assert_eq!(spawner(vec![]), (String::new(), 0));
        assert_eq!(
            spawner(vec![("EntityId", Tag::String("Pig".into()))]),
            ("minecraft:pig".into(), 0)
        );
        assert_eq!(
            spawner(vec![("EntityId", Tag::String("NONE".into()))]),
            ("none".into(), 0)
        );
        assert!(matches!(
            tile("BlastFurnace", vec![]),
            Some(Container::BlastFurnace(_))
        ));
        for legacy in [
            "Trommel",
            "Basket",
            "Activator",
            "Flag",
            "Seat",
            "FlowerJar",
            "MeshGold",
        ] {
            assert!(tile(legacy, vec![]).is_some(), "{legacy}");
        }
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let mut w = World::new(12345, WorldType::Flat);
        let mut c = w.generator.generate(1, 0);
        let pos = p(20, 10, 3);
        let i = ((10 & 15) << 8 | 3 << 4 | (20 & 15)) as usize;
        let section = c.sections[0].as_mut().unwrap();
        section.blocks[i] = NOTE_BLOCK;
        section.data[i] = 0;
        c.tile_entities.push(Tag::compound([
            ("id", Tag::String("Music".into())),
            ("x", Tag::Int(pos.x)),
            ("y", Tag::Int(pos.y)),
            ("z", Tag::Int(pos.z)),
            ("note", Tag::Byte(30)),
        ]));
        w.insert_chunk(c, false);
        assert_eq!(w.meta(pos) & 63, 24);
        assert!(w.tile_tag(pos).is_none());
    }
    {
        for (block, slot) in [
            (FURNACE_STONE_IDLE, 1),
            (FURNACE_BLAST_IDLE, 2),
            (TROMMEL_IDLE, 4),
        ] {
            for input in [false, true] {
                let mut sim = Sim::new(flat()).unwrap();
                let pos = p(5, 12, 5);
                sim.world.set_block(pos, block, 2);
                let mut machine = sim.world.container(pos).unwrap();
                *machine.slot_mut(slot, true).unwrap() = Some(ItemStack::new(COBBLE_NETHERRACK, 2));
                if input {
                    *machine.slot_mut(0, true).unwrap() = Some(ItemStack::new(STONE, 1));
                }
                sim.world.set_container(pos, machine);
                for _ in 0..3 {
                    sim.step(Default::default()).unwrap();
                    assert_eq!(sim.world.block(pos), block + u16::from(!input));
                    assert_eq!(
                        sim.world.container(pos).unwrap().slots()[slot]
                            .unwrap()
                            .count,
                        1 + u16::from(input)
                    );
                    assert_eq!(
                        sim.world.tile_tag(pos).unwrap().get_short("BurnTime"),
                        Some(0)
                    );
                }
            }
        }
    }
    {
        use crate::machines::Trommel;
        for (fuel, ticks) in [(Some(COAL), 1600), (None, 0), (Some(COBBLE_NETHERRACK), 0)] {
            let mut s = Sim::new(flat()).unwrap();
            let pos = p(5, 12, 5);
            s.world.set_block(pos, TROMMEL_ACTIVE, 2);
            let mut t = Trommel {
                burn_ticks: 25,
                cook_ticks: 9,
                max_burn_ticks: 900,
                next_input: 3,
                ..Default::default()
            };
            t.slots[4] = fuel.map(|id| ItemStack::new(id, 3));
            s.world.set_container(pos, Container::Trommel(t.clone()));
            let saved = s.world.chunk_data(pos.chunk()).unwrap();
            assert_eq!(s.world.container(pos), Some(Container::Trommel(t.clone())));
            let tile = saved
                .tile_entities
                .iter()
                .find(|tag| crate::containers::position(tag) == Some(pos))
                .unwrap();
            assert!(tile.get("MaxBurnTime").is_none() && tile.get("NextInput").is_none());
            let mut w = World::new(12345, WorldType::Flat);
            w.set_block_table(BlockTable::from_registry(&s.registry));
            w.insert_chunk(saved, false);
            t.max_burn_ticks = ticks;
            t.next_input = 0;
            assert_eq!(w.container(pos), Some(Container::Trommel(t)));
        }
    }
}

#[test]
fn furnace_and_blast_keep_named_output_when_smelting_to_capacity() {
    use crate::machines::BlastFurnace;
    use bta_core::nbt::NbtTag as Tag;
    let mut reg = registry();
    let mut recipe = reg
        .recipes
        .iter()
        .find(|r| r.name == "smelt")
        .unwrap()
        .clone();
    recipe.recipe_type = "minecraft:smelting/blast".into();
    reg.blast_furnace_recipes.push(recipe);
    let mut stored = ItemStack::new(PLANKS_OAK, 63);
    stored.data = ItemData::intern(
        [
            ("name".into(), Tag::String("Home".into())),
            ("overrideName".into(), Tag::Byte(1)),
        ]
        .into(),
    );
    let input = Some(ItemStack::new(LOG_OAK, 2));
    let mut furnace = Furnace {
        input,
        fuel: Some(ItemStack::new(1, 1)),
        output: Some(stored),
        ..Default::default()
    };
    let mut blast = BlastFurnace {
        slots: [None, input, Some(ItemStack::new(16488, 1)), Some(stored)],
        ..Default::default()
    };
    for _ in 0..99 {
        furnace.tick(&reg);
        blast.tick(&reg);
    }
    assert_eq!(blast.slots[3], Some(stored));
    blast.tick(&reg);
    stored.count = 64;
    assert_eq!(blast.slots[3], Some(stored));
    for _ in 99..199 {
        furnace.tick(&reg);
    }
    assert_eq!(furnace.output.unwrap().count, 63);
    furnace.tick(&reg);
    for _ in 0..200 {
        furnace.tick(&reg);
        blast.tick(&reg);
    }
    assert_eq!(furnace.output, Some(stored));
    assert_eq!(blast.slots[3], Some(stored));
    assert_eq!(furnace.input, Some(ItemStack::new(LOG_OAK, 1)));
    assert_eq!(blast.slots[1], furnace.input);
}
