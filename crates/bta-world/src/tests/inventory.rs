use super::*;

#[test]
fn crafting_groups_mirror_and_atomic_consumption() {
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

#[test]
fn saved_stack_counts_stay_positive() {
    for (count, expected) in [(0, 1), (1, 1), (127, 127), (128, 127), (u16::MAX, 127)] {
        let stack = ItemStack::new(STONE, count);
        let tag = bta_core::nbt::NbtTag::Compound(crate::save_state::write_stack(stack, None));
        assert_eq!(tag.get_byte("Count"), Some(expected));
    }
}

#[test]
fn bucket_charges_follow_the_stack_through_native_nbt() {
    use crate::bucket::BucketContent;
    use bta_core::nbt::NbtTag as Tag;
    let mut bucket = ItemStack::new(16563, 1);
    bucket.bucket_fill(BucketContent::Lava, 3);
    let tag = Tag::Compound(crate::save_state::write_stack(bucket, None));
    assert_eq!(tag.get_short("Damage"), Some(0));
    assert_eq!(tag.get("Data").unwrap().get_int("Charges"), Some(3));
    assert_eq!(crate::save_state::stack(&tag), Some(bucket));
    bucket.bucket_fill(BucketContent::Lava, 0);
    let empty = Tag::Compound(crate::save_state::write_stack(bucket, Some(&tag)));
    assert!(empty.get("Data").is_none());
}

#[test]
fn storage_minecart_slots_and_sneak_chest_pickup() {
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
        Some(ItemStack {
            id: COBBLE_STONE,
            meta: i as i16,
            count: (i + 1) as u16,
        })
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
