use super::*;

#[test]
fn inventory_crafting_and_nbt_roundtrips() {
    {
        let r = registry();
        let mut grid = [None; 9];
        grid[4] = Some(ItemStack::new(PLANKS_OAK, 2));
        grid[5] = Some(ItemStack::new(LOG_OAK, 1));
        grid[7] = Some(ItemStack::new(PLANKS_OAK, 1));
        assert_eq!(
            craft_grid(&r, &r.recipes[0], &mut grid),
            Some(ItemStack::new(WORKBENCH, 1))
        );
        assert_eq!(grid[4].unwrap().count, 1);
        let mut inv = Inventory::default();
        inv.insert(ItemStack::new(LOG_OAK, 1), &r);
        let before = inv.clone();
        assert!(!inv.craft("bundle", &r));
        assert_eq!(inv, before);
        inv.insert(ItemStack::new(PLANKS_OAK, 1), &r);
        assert!(inv.craft("bundle", &r));
        assert_eq!(inv.slots[0], Some(ItemStack::new(PLANKS_OAK, 4)));
    }
    {
        for (count, expected) in [(0, 1), (1, 1), (127, 127), (128, 127), (u16::MAX, 127)] {
            let stack = ItemStack::new(STONE, count);
            let tag = bta_core::nbt::NbtTag::Compound(crate::save_state::write_stack(stack));
            assert_eq!(tag.get_byte("Count"), Some(expected));
        }
    }
    {
        use crate::bucket::BucketContent;
        use bta_core::nbt::NbtTag as Tag;
        let reg = registry();
        for (id, capacity) in [(BUCKET_IRON, 1), (BUCKET_STEEL, 3)] {
            let empty = ItemStack::new(id, 1);
            assert_eq!(empty.max_stack_size(&reg), 64);
            let tag = Tag::Compound(crate::save_state::write_stack(empty));
            assert!(tag.get("Data").is_none());
            for state in BucketContent::ALL {
                let mut previous = empty;
                for n in 1..=capacity {
                    let bucket = empty.filled_bucket(state.key(), n).unwrap();
                    let tag = Tag::Compound(crate::save_state::write_stack(bucket));
                    assert_eq!(tag.get_short("Damage"), Some(0));
                    let data = tag.get("Data").unwrap();
                    assert_eq!(data.get_int("Charges"), Some(i32::from(n)));
                    assert_eq!(data.get_string("State"), Some(state.key()));
                    assert_eq!(crate::save_state::stack(&tag), Some(bucket));
                    assert_eq!(bucket.max_stack_size(&reg), 1);
                    assert_eq!(bucket.bucket_crafting_remainder(), Some(previous));
                    previous = bucket;
                }
            }
        }
    }
    {
        use crate::entities::WorldEntityKind;
        let mut s = Sim::new(flat()).unwrap();
        s.player.position = DVec3::new(4.5, 7., 4.5);
        let id = s.entities.spawn_extended(
            WorldEntityKind::Minecart,
            DVec3::new(4.5, 8.6, 6.0),
            DVec3::ZERO,
        );
        assert_eq!(s.cart_slots(id), None, "a plain cart has no storage");
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("Type".into(), bta_core::nbt::NbtTag::Int(1));
        use bta_core::nbt::NbtTag as Tag;
        assert_eq!(s.cart_slots(id), Some([None; 27]));
        let slots = std::array::from_fn(|i| {
            Some(ItemStack::with_meta(COBBLE_STONE, (i + 1) as u16, i as i16))
        });
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("TypeMeta".into(), Tag::Int(0xb1));
        assert!(s.set_cart_slots(id, slots));
        assert_eq!(s.cart_slots(id).unwrap(), slots);
        let cart = s.entities.data_mut(id).unwrap();
        let Some(Tag::List { items, .. }) = cart.get_mut("Items") else {
            panic!()
        };
        let Tag::Compound(last) = &mut items[26] else {
            panic!()
        };
        last.insert(
            "Data".into(),
            Tag::Compound([("Owner".into(), Tag::String("test".into()))].into()),
        );
        let original = cart["Items"].clone();
        // SAVE-01: the stack now carries its own Data.
        let mut slots = slots;
        slots[26].as_mut().unwrap().data =
            ItemData::intern([("Owner".into(), Tag::String("test".into()))].into());
        // Using it opens the 27-slot screen.
        s.inventory.slots = [None; 36];
        s.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            s.open_cart(),
            Some(id),
            "{:?} {:?}",
            s.screen,
            s.entities.entity_position(id)
        );
        s.screen = None;
        // Sneak + empty hand: the chest and its contents move to the player.
        s.step(InputFrame {
            use_pressed: true,
            sneak: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.cart_slots(id), None);
        let held = s.player.held_object.as_ref().unwrap();
        assert_eq!((held.block, held.meta), (683, 0xb0));
        assert_eq!(held.entity.as_ref().unwrap().get("Items"), Some(&original));
        assert!(s.inventory.slots.iter().all(Option::is_none));
        assert_eq!(s.open_cart(), None);
        let cart = s.entities.data_mut(id).unwrap();
        assert_eq!(cart["TypeMeta"], Tag::Int(0));
        assert!(!cart.contains_key("Items"));
        s.step(InputFrame {
            use_pressed: true,
            sneak: true,
            ..Default::default()
        })
        .unwrap();
        assert!(s.player.held_object.is_none());
        assert_eq!(s.cart_slots(id), Some(slots));
        let cart = s.entities.data_mut(id).unwrap();
        assert_eq!(cart["TypeMeta"], Tag::Int(0xb1));
        assert_eq!(cart["Items"], original);
    }
    {
        use bta_core::nbt::{Compound, NbtTag as Tag};
        let named = |slot: i8, damage: i16, name: &str| {
            let data = Compound::from([
                ("overrideName".into(), Tag::Byte(1)),
                ("name".into(), Tag::String(name.into())),
            ]);
            Tag::Compound(Compound::from([
                ("Slot".into(), Tag::Byte(slot)),
                ("id".into(), Tag::Short(16385)),
                ("Count".into(), Tag::Byte(1)),
                ("Damage".into(), Tag::Short(damage)),
                ("Expanded".into(), Tag::Byte(1)),
                ("Version".into(), Tag::Int(19135)),
                ("Data".into(), Tag::Compound(data)),
            ]))
        };
        let saved_name = |player: &Tag, slot: i8| {
            player
                .get_list("Inventory")
                .unwrap()
                .iter()
                .find(|t| t.get_byte("Slot") == Some(slot))
                .and_then(|t| t.get("Data"))
                .and_then(|d| d.get_string("name"))
                .map(str::to_owned)
        };
        let old = Tag::Compound(Compound::from([(
            "Inventory".into(),
            Tag::List {
                elem_tag: 10,
                items: vec![named(1, 0, "Audit Beta"), named(2, 0, "Audit Alpha")],
            },
        )]));
        let round_trip = |edit: &dyn Fn(&mut Inventory)| {
            let mut player = Player::new(DVec3::ZERO);
            let mut inv = Inventory::default();
            save_state::read_player(&old, &mut player, &mut inv);
            edit(&mut inv);
            save_state::write_player(&old, &player, &inv)
        };
        // Move slot 2 into the empty slot 0.
        let moved = round_trip(&|inv| inv.slots[0] = inv.slots[2].take());
        assert_eq!(saved_name(&moved, 0).as_deref(), Some("Audit Alpha"));
        assert_eq!(saved_name(&moved, 1).as_deref(), Some("Audit Beta"));
        assert_eq!(saved_name(&moved, 2), None);
        // Swap two stacks with equal ID and metadata.
        let swapped = round_trip(&|inv| inv.slots.swap(1, 2));
        assert_eq!(saved_name(&swapped, 1).as_deref(), Some("Audit Alpha"));
        assert_eq!(saved_name(&swapped, 2).as_deref(), Some("Audit Beta"));
        // Damage a named tool in place.
        let worn = round_trip(&|inv| inv.slots[2].as_mut().unwrap().meta = 1);
        assert_eq!(saved_name(&worn, 2).as_deref(), Some("Audit Alpha"));
        // canStackWith compares Data: the two names never merge.
        let mut inv = Inventory::default();
        save_state::read_player(&old, &mut Player::new(DVec3::ZERO), &mut inv);
        let (beta, alpha) = (inv.slots[1].unwrap(), inv.slots[2].unwrap());
        assert!(!beta.can_stack_with(alpha));
        assert!(alpha.can_stack_with(alpha));
        // readFromNBT drops a name without its override flag.
        let mut bare = named(0, 0, "Plain");
        if let Tag::Compound(f) = &mut bare
            && let Some(Tag::Compound(d)) = f.get_mut("Data")
        {
            d.remove("overrideName");
        }
        let plain = save_state::stack(&bare).unwrap();
        assert_eq!(plain, ItemStack::new(16385, 1));
        assert!(!save_state::write_stack(plain).contains_key("Data"));

        // Java defaults a missing Slot to zero. Only the player loader
        // skips a null duplicate instead of clearing the earlier stack.
        let mut unnumbered = named(0, 42, "Moved");
        if let Tag::Compound(fields) = &mut unnumbered {
            fields.remove("Slot");
        }
        let mut empty = named(2, 0, "Empty");
        if let Tag::Compound(fields) = &mut empty {
            fields.insert("Count".into(), Tag::Byte(0));
        }
        let entries = Tag::List {
            elem_tag: 10,
            items: vec![unnumbered, named(2, 7, "Kept"), empty, named(80, 0, "Out")],
        };
        let chest = Tag::compound([
            ("id", Tag::String("minecraft:chest".into())),
            ("Items", entries.clone()),
        ]);
        let mut container = Container::decode(&chest).unwrap();
        let moved = container.slot_mut(0, false).unwrap().take();
        *container.slot_mut(4, true).unwrap() = moved;
        let saved = container.encode(p(0, 0, 0), Some(&chest));
        assert_eq!(saved.get_list("Items").unwrap(), &[named(4, 42, "Moved")]);

        let old = Tag::compound([("Inventory", entries)]);
        let mut player = Player::new(DVec3::ZERO);
        player.armor[0] = Some(ItemStack::new(16426, 1));
        save_state::read_player(&old, &mut player, &mut inv);
        let saved = save_state::write_player(&old, &player, &inv);
        assert_eq!(
            saved.get_list("Inventory").unwrap(),
            &[named(0, 42, "Moved"), named(2, 7, "Kept")]
        );
    }
}

#[test]
fn wiki_fallback_utility_stack_limits() {
    let sim = Sim::new(flat()).unwrap();
    for (id, limit) in [
        (16457, 1),
        (16461, 1),
        (16472, 16),
        (FISHING_ROD, 1),
        (SPAWNER_WAND, 1),
        (16473, 64),
        (16475, 64),
        (16509, 64),
        (16486, 64),
        (16553, 64),
    ] {
        assert_eq!(
            ItemStack::new(id, 1).max_stack_size(&sim.registry),
            limit,
            "{id}"
        );
    }
}
