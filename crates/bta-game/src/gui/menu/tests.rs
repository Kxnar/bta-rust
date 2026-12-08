use super::*;
use bta_world::{World, WorldType};

fn sim() -> Sim {
    let mut s = Sim::new(World::new(1, WorldType::Empty)).unwrap();
    s.inventory.slots = [None; 36];
    s
}

fn click(st: &mut MenuState, s: &mut Sim, slot: SlotRef, button: Button, shift: bool) {
    let book = RecipeBook::build(&s.registry);
    apply(
        st,
        MenuOp::Click {
            slot,
            button,
            shift,
        },
        s,
        &book,
    );
}

#[test]
fn left_right_clicks_split_merge_and_swap() {
    let mut s = sim();
    let mut st = MenuState::default();
    s.inventory.slots[9] = Some(ItemStack::new(5, 10));
    click(&mut st, &mut s, SlotRef::Inv(9), Button::Right, false);
    assert_eq!(st.cursor, Some(ItemStack::new(5, 5)));
    assert_eq!(s.inventory.slots[9], Some(ItemStack::new(5, 5)));
    click(&mut st, &mut s, SlotRef::Inv(10), Button::Right, false);
    assert_eq!(s.inventory.slots[10], Some(ItemStack::new(5, 1)));
    click(&mut st, &mut s, SlotRef::Inv(9), Button::Left, false);
    assert_eq!(s.inventory.slots[9], Some(ItemStack::new(5, 9)));
    assert_eq!(st.cursor, None);
    // Swap differing stacks.
    s.inventory.slots[11] = Some(ItemStack::new(6, 2));
    click(&mut st, &mut s, SlotRef::Inv(9), Button::Left, false);
    click(&mut st, &mut s, SlotRef::Inv(11), Button::Left, false);
    assert_eq!(s.inventory.slots[11], Some(ItemStack::new(5, 9)));
    assert_eq!(st.cursor, Some(ItemStack::new(6, 2)));
    // Shift-click moves main -> hotbar.
    st.cursor = None;
    click(&mut st, &mut s, SlotRef::Inv(11), Button::Left, true);
    assert_eq!(s.inventory.slots[11], None);
    assert_eq!(s.inventory.slots[0], Some(ItemStack::new(5, 9)));
}

#[test]
fn activator_right_click_toggles_empty_slot_lock_and_updates_selector() {
    let mut s = sim();
    let p = BlockPos { x: 1, y: 8, z: 1 };
    s.world.set_block(p, bta_world::ids::ACTIVATOR, 0);
    let mut st = MenuState {
        kind: MenuKind::Tile(p, TileUi::Activator),
        ..Default::default()
    };
    click(&mut st, &mut s, SlotRef::Tile(0), Button::Right, false);
    assert!(matches!(
        s.world.container(p),
        Some(Container::Activator {
            locked_slots: 1,
            stack_selector: 1,
            ..
        })
    ));
    click(&mut st, &mut s, SlotRef::Tile(0), Button::Right, false);
    assert!(matches!(
        s.world.container(p),
        Some(Container::Activator {
            locked_slots: 0,
            ..
        })
    ));
    st.cursor = Some(ItemStack::new(5, 2));
    click(&mut st, &mut s, SlotRef::Tile(1), Button::Right, false);
    assert_eq!(s.activator(p).unwrap().0[1], Some(ItemStack::new(5, 1)));
    assert_eq!(st.cursor, Some(ItemStack::new(5, 1)));
}

#[test]
fn storage_minecart_27_slot_clicks_and_shift_click() {
    let mut s = sim();
    let id = s.spawn_storage_minecart(glam::DVec3::new(0.5, 1.0, 0.5));
    let mut st = MenuState {
        kind: MenuKind::Cart(id),
        ..Default::default()
    };
    // Put a stack into the last cart slot from the cursor.
    st.cursor = Some(ItemStack::new(4, 20));
    click(&mut st, &mut s, SlotRef::Chest(26), Button::Left, false);
    assert_eq!(st.cursor, None);
    assert_eq!(s.cart_slots(id).unwrap()[26], Some(ItemStack::new(4, 20)));
    // Right-click picks up half.
    click(&mut st, &mut s, SlotRef::Chest(26), Button::Right, false);
    assert_eq!(st.cursor, Some(ItemStack::new(4, 10)));
    click(&mut st, &mut s, SlotRef::Chest(0), Button::Left, false);
    let slots = s.cart_slots(id).unwrap();
    assert_eq!(
        (slots[0], slots[26]),
        (Some(ItemStack::new(4, 10)), Some(ItemStack::new(4, 10)))
    );
    // Shift-click cart -> player (hotbar last, reversed), and back.
    click(&mut st, &mut s, SlotRef::Chest(0), Button::Left, true);
    assert_eq!(s.cart_slots(id).unwrap()[0], None);
    let held: u16 = s.inventory.slots.iter().flatten().map(|i| i.count).sum();
    assert_eq!(held, 10);
    let at = s.inventory.slots.iter().position(Option::is_some).unwrap();
    click(&mut st, &mut s, SlotRef::Inv(at), Button::Left, true);
    assert!(s.inventory.slots.iter().all(Option::is_none));
    let total: u16 = s
        .cart_slots(id)
        .unwrap()
        .iter()
        .flatten()
        .map(|i| i.count)
        .sum();
    assert_eq!(total, 20, "the stack merged back into the cart");
}

#[test]
fn distribute_gather_and_close() {
    let mut s = sim();
    let book = RecipeBook::build(&s.registry);
    let mut st = MenuState {
        cursor: Some(ItemStack::new(3, 9)),
        ..Default::default()
    };
    let slots = vec![SlotRef::Inv(9), SlotRef::Inv(10), SlotRef::Craft(0)];
    apply(
        &mut st,
        MenuOp::Distribute {
            slots,
            mode: DragMode::Even,
        },
        &mut s,
        &book,
    );
    assert_eq!(st.cursor, None);
    assert_eq!(s.inventory.slots[9], Some(ItemStack::new(3, 3)));
    assert_eq!(st.craft[0], Some(ItemStack::new(3, 3)));
    st.cursor = Some(ItemStack::new(3, 1));
    apply(&mut st, MenuOp::Gather(SlotRef::Inv(9)), &mut s, &book);
    assert_eq!(st.cursor, Some(ItemStack::new(3, 10)));
    st.craft[4] = Some(ItemStack::new(8, 2));
    close(&mut st, &mut s);
    assert!(st.cursor.is_none() && st.craft.iter().all(Option::is_none));
    let total: u16 = s.inventory.slots.iter().flatten().map(|i| i.count).sum();
    assert_eq!(total, 12);
}

#[test]
fn creative_palette() {
    let mut s = sim();
    let mut st = MenuState::default();
    click(
        &mut st,
        &mut s,
        SlotRef::Palette(ItemStack::new(4, 1)),
        Button::Left,
        false,
    );
    assert_eq!(st.cursor.map(|c| c.count), Some(64));
    click(
        &mut st,
        &mut s,
        SlotRef::Palette(ItemStack::new(4, 1)),
        Button::Left,
        false,
    );
    assert_eq!(st.cursor, None);
    click(
        &mut st,
        &mut s,
        SlotRef::Palette(ItemStack::new(4, 1)),
        Button::Left,
        true,
    );
    assert_eq!(s.inventory.slots[0].map(|c| c.count), Some(64));
    let data = bta_core::nbt::NbtTag::compound([
        (
            "State",
            bta_core::nbt::NbtTag::String("minecraft:water".into()),
        ),
        ("Charges", bta_core::nbt::NbtTag::Int(3)),
    ]);
    let filled = ItemStack::from_item_data(16563, 1, 0, Some(&data));
    click(
        &mut st,
        &mut s,
        SlotRef::Palette(filled),
        Button::Left,
        false,
    );
    assert_eq!(st.cursor, Some(filled));
}

#[test]
fn drag_plan_matches_java_preview_and_commit() {
    let mut s = sim();
    let book = RecipeBook::build(&s.registry);
    let kind = MenuKind::Player;
    let c = ItemStack::new(3, 10);
    // Even: 10 / 3 = 3 each, 1 left on the cursor; an existing 62 only takes 2.
    let slots = [
        (SlotRef::Inv(9), None),
        (SlotRef::Inv(10), Some(ItemStack::new(3, 62))),
        (SlotRef::Inv(11), None),
    ];
    let (placed, left) = drag_plan(kind, &s, c, &slots, DragMode::Even);
    assert_eq!(
        placed,
        vec![
            (SlotRef::Inv(9), ItemStack::new(3, 3)),
            (SlotRef::Inv(10), ItemStack::new(3, 64)),
            (SlotRef::Inv(11), ItemStack::new(3, 3)),
        ]
    );
    assert_eq!(left, Some(ItemStack::new(3, 2)));
    // A foreign stack and the craft output never take part.
    let slots = [
        (SlotRef::Inv(9), Some(ItemStack::new(4, 1))),
        (SlotRef::CraftOut, None),
        (SlotRef::Inv(11), None),
    ];
    let (placed, left) = drag_plan(kind, &s, c, &slots, DragMode::One);
    assert_eq!(placed, vec![(SlotRef::Inv(11), ItemStack::new(3, 1))]);
    assert_eq!(left, Some(ItemStack::new(3, 9)));
    // Creative middle drag fills to a full stack and clears the cursor.
    let mut st = MenuState {
        cursor: Some(ItemStack::new(3, 1)),
        ..Default::default()
    };
    s.inventory.slots[12] = Some(ItemStack::new(3, 5));
    apply(
        &mut st,
        MenuOp::Distribute {
            slots: vec![SlotRef::Inv(12), SlotRef::Inv(13)],
            mode: DragMode::Creative,
        },
        &mut s,
        &book,
    );
    assert_eq!(st.cursor, None);
    assert_eq!(s.inventory.slots[12], Some(ItemStack::new(3, 64)));
    assert_eq!(s.inventory.slots[13], Some(ItemStack::new(3, 64)));
}
