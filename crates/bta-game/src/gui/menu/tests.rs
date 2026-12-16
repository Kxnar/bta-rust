use super::*;
use bta_world::{World, WorldType, entities::EntityKind};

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
fn menu_clicks_drag_sort_and_modifiers() {
    {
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
    {
        let mut s = sim();
        let mut st = MenuState::default();
        let stones = |count| Some(ItemStack::new(1, count));
        s.inventory.slots[9..12].fill(stones(40));
        let book = RecipeBook::build(&s.registry);
        apply(&mut st, MenuOp::Sort(SlotRef::Inv(9)), &mut s, &book);
        assert_eq!(
            s.inventory.slots[9..12],
            [stones(64), stones(40), stones(16)]
        );
    }
    {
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
    {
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
    {
        use MoveAction::*;
        // (shift, ctrl, alt, space)
        assert_eq!(MoveAction::from_modifiers(false, false, false, false), None);
        assert_eq!(
            MoveAction::from_modifiers(true, false, false, false),
            Some(Stack)
        );
        assert_eq!(
            MoveAction::from_modifiers(false, false, true, false),
            Some(Stack)
        );
        assert_eq!(
            MoveAction::from_modifiers(false, true, false, false),
            Some(Single)
        );
        assert_eq!(
            MoveAction::from_modifiers(true, true, false, false),
            Some(Similar)
        );
        assert_eq!(
            MoveAction::from_modifiers(true, true, true, true),
            Some(All)
        );
    }
    {
        let mut s = sim();
        let mut st = MenuState::default();
        s.inventory.slots[9] = Some(ItemStack::new(5, 10));
        s.inventory.slots[10] = Some(ItemStack::new(5, 4));
        s.inventory.slots[11] = Some(ItemStack::new(6, 3));
        mv(&mut st, &mut s, SlotRef::Inv(9), MoveAction::Single, false);
        assert_eq!(s.inventory.slots[9], Some(ItemStack::new(5, 9)));
        assert_eq!(s.inventory.slots[0], Some(ItemStack::new(5, 1)));
        mv(&mut st, &mut s, SlotRef::Inv(9), MoveAction::Similar, false);
        // Both stacks of item 5 go to the hotbar; item 6 stays.
        assert_eq!(s.inventory.slots[9], None);
        assert_eq!(s.inventory.slots[10], None);
        assert_eq!(s.inventory.slots[11], Some(ItemStack::new(6, 3)));
        let moved: u16 = s.inventory.slots[..9]
            .iter()
            .flatten()
            .map(|s| s.count)
            .sum();
        assert_eq!(moved, 14);
    }
    {
        let mut s = sim();
        let mut st = MenuState::default();
        s.inventory.slots[9] = Some(ItemStack::new(5, 3));
        s.inventory.slots[12] = Some(ItemStack::new(6, 2));
        s.inventory.slots[2] = Some(ItemStack::new(7, 2));
        mv(&mut st, &mut s, SlotRef::Inv(9), MoveAction::All, false);
        // Main inventory stacks go to the hotbar; the hotbar stack is untouched.
        assert!(s.inventory.slots[9..].iter().all(Option::is_none));
        assert_eq!(s.inventory.slots[2], Some(ItemStack::new(7, 2)));
        let main_moved: u16 = s.inventory.slots[..9]
            .iter()
            .flatten()
            .filter(|s| s.id != 7)
            .map(|s| s.count)
            .sum();
        assert_eq!(main_moved, 5);

        let mut s = sim();
        s.inventory.slots[9] = Some(ItemStack::new(5, 3));
        mv(&mut st, &mut s, SlotRef::Inv(9), MoveAction::Stack, true);
        assert_eq!(s.inventory.slots[9], None);
        assert_eq!(st.craft.iter().flatten().map(|c| c.count).sum::<u16>(), 3);
    }
}

#[test]
fn menu_quiver_brush_armor_and_close_order() {
    {
        let mut s = sim();
        let mut st = MenuState::default();
        let quiver = |meta| ItemStack {
            meta,
            ..ItemStack::new(bta_world::ids::QUIVER, 1)
        };
        let arrows = |count| ItemStack::new(16390, count);
        let slot = SlotRef::Inv(9);

        s.inventory.slots[9] = Some(quiver(170));
        click(&mut st, &mut s, slot, Button::Right, false);
        assert_eq!(s.inventory.slots[9], Some(quiver(192)));
        assert_eq!(st.cursor, Some(arrows(22)));
        click(&mut st, &mut s, slot, Button::Right, true);
        assert_eq!(s.inventory.slots[9], Some(quiver(170)));
        assert_eq!(st.cursor, None);

        st.cursor = Some(quiver(10));
        s.inventory.slots[9] = Some(arrows(22));
        click(&mut st, &mut s, slot, Button::Right, false);
        assert_eq!(st.cursor, Some(quiver(0)));
        assert_eq!(s.inventory.slots[9], Some(arrows(12)));
        s.inventory.slots[9] = Some(ItemStack::new(16507, 5));
        click(&mut st, &mut s, slot, Button::Right, false);
        assert_eq!(st.cursor, Some(quiver(0)));
        assert_eq!(s.inventory.slots[9], Some(ItemStack::new(16507, 5)));
        s.inventory.slots[9] = None;
        click(&mut st, &mut s, slot, Button::Right, false);
        assert_eq!(st.cursor, Some(quiver(64)));
        assert_eq!(s.inventory.slots[9], Some(arrows(64)));
        click(&mut st, &mut s, SlotRef::Armor(1), Button::Right, false);
        assert_eq!(st.cursor, Some(quiver(64)));
        assert_eq!(s.player.armor[1], None);
    }
    {
        use bta_world::ids::PAINTBRUSH;
        let mut s = sim();
        let mut st = MenuState::default();
        let dye = |meta| ItemStack::with_meta(16479, 2, meta);
        s.inventory.slots[9] = Some(ItemStack::new(PAINTBRUSH, 1));
        st.cursor = Some(dye(3));
        click(&mut st, &mut s, SlotRef::Inv(9), Button::Right, false);
        let brush = s.inventory.slots[9].unwrap();
        assert_eq!(brush.meta & 127, 56);
        assert_eq!(st.cursor.map(|c| c.count), Some(1));
        // The same colour adds eight more uses.
        click(&mut st, &mut s, SlotRef::Inv(9), Button::Right, false);
        assert_eq!(s.inventory.slots[9].unwrap().meta & 127, 48);
        assert_eq!(st.cursor, None);
    }
    {
        let mut s = sim();
        let book = RecipeBook::build(&s.registry);
        let mut st = MenuState {
            cursor: Some(ItemStack::new(1, 9)),
            ..Default::default()
        };
        s.inventory.slots[9] = Some(ItemStack::new(1, 64));
        let head = SlotRef::Armor(0);
        click(&mut st, &mut s, head, Button::Left, false);
        assert_eq!(s.player.armor[0], Some(ItemStack::new(1, 1)));
        assert_eq!(st.cursor, Some(ItemStack::new(1, 8)));
        apply(&mut st, MenuOp::Gather(head), &mut s, &book);
        assert_eq!(s.player.armor[0], None);
        assert_eq!(st.cursor, Some(ItemStack::new(1, 9)));
        assert_eq!(s.inventory.slots[9], Some(ItemStack::new(1, 64)));
        s.inventory.slots[1] = Some(ItemStack::new(1, 5));
        apply(
            &mut st,
            MenuOp::Hotbar { slot: head, key: 1 },
            &mut s,
            &book,
        );
        assert_eq!(s.player.armor[0], Some(ItemStack::new(1, 1)));
        assert_eq!(s.inventory.slots[0], Some(ItemStack::new(1, 4)));
        assert_eq!(s.inventory.slots[1], None);
    }
    {
        let mut s = sim();
        let mut st = MenuState::default();
        // MenuInventory rows and ItemArmor.onUse share HumanArmorShape's order.
        for (slot, (leather, diamond)) in (16426..=16429).zip(16438..=16441).enumerate() {
            for id in [leather, diamond] {
                std::sync::Arc::make_mut(&mut s.registry)
                    .item_properties
                    .entry(id)
                    .or_default()
                    .armor_slot = Some(slot as u8);
            }
            let worn = Some(ItemStack::new(leather, 1));
            let piece = Some(ItemStack::new(diamond, 1));
            s.inventory.slots[18] = worn;
            click(&mut st, &mut s, SlotRef::Inv(18), Button::Left, true);
            assert_eq!(s.player.armor[slot], worn);
            s.inventory.slots[0] = piece;
            s.step(bta_world::InputFrame {
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(s.player.armor[slot], piece);
            assert_eq!(s.inventory.held(), worn);
            click(&mut st, &mut s, SlotRef::Armor(slot), Button::Left, false);
            assert_eq!(st.cursor, piece);
            click(&mut st, &mut s, SlotRef::Armor(slot), Button::Left, false);
            assert_eq!(s.player.armor[slot], piece);
        }
    }
    {
        let mut s = sim();
        let item = 16438;
        std::sync::Arc::make_mut(&mut s.registry)
            .item_properties
            .entry(item)
            .or_default()
            .armor_slot = Some(0);
        let mut st = MenuState::default();
        let worn = Some(ItemStack::new(item, 1));
        let spare = Some(ItemStack {
            meta: 3,
            ..ItemStack::new(item, 1)
        });
        s.player.armor[0] = worn;
        s.inventory.slots[18] = spare;
        click(&mut st, &mut s, SlotRef::Inv(18), Button::Left, true);
        assert_eq!(s.player.armor[0], worn);
        assert_eq!(s.inventory.slots[18], spare);
    }
    for kind in [
        MenuKind::Player,
        MenuKind::Creative,
        MenuKind::Workbench(bta_world::BlockPos { x: 0, y: 0, z: 0 }),
    ] {
        let mut s = sim();
        let cursor = ItemStack::new(4, 1);
        let ingredient = ItemStack::new(5, 1);
        let mut st = MenuState {
            kind,
            cursor: Some(cursor),
            ..Default::default()
        };
        s.inventory.slots = [Some(ItemStack::new(1, 64)); 36];
        s.inventory.slots[12] = None;
        st.craft[0] = Some(ingredient);
        close(&mut st, &mut s);
        assert_eq!(s.inventory.slots[12], Some(cursor));
        assert_eq!(
            s.entities.render_states().next().unwrap().kind,
            EntityKind::Dropped(ingredient)
        );
    }
}

#[test]
fn menu_containers_activator_cart_and_creative() {
    {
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
    {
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
    {
        let mut s = sim();
        let p = BlockPos { x: 1, y: 8, z: 1 };
        let lava = ItemStack::new(16563, 1)
            .filled_bucket("minecraft:lava", 2)
            .unwrap();
        for (id, kind, stack, fuel_slot) in [
            (
                bta_world::ids::FURNACE_STONE_IDLE,
                MenuKind::Furnace(p),
                lava,
                1,
            ),
            (
                bta_world::ids::FURNACE_BLAST_IDLE,
                MenuKind::Machine(p, MachineKind::BlastFurnace),
                ItemStack::new(16513, 2),
                2,
            ),
            (670, MenuKind::Machine(p, MachineKind::Trommel), lava, 4),
            (
                670,
                MenuKind::Machine(p, MachineKind::Trommel),
                ItemStack::new(4, 1),
                0,
            ),
        ] {
            s.world.set_block(p, 0, 0);
            s.world.set_block(p, id, 0);
            let mut st = MenuState {
                kind,
                ..Default::default()
            };
            s.inventory.slots[12] = Some(stack);
            click(&mut st, &mut s, SlotRef::Inv(12), Button::Left, true);
            assert_eq!(
                s.world.container(p).unwrap().slots()[fuel_slot],
                Some(stack)
            );
            assert_eq!(s.inventory.slots[12], None);
        }
    }
    {
        let mut s = sim();
        let mut st = MenuState::default();
        click(
            &mut st,
            &mut s,
            SlotRef::Palette(Some(ItemStack::new(4, 1))),
            Button::Left,
            false,
        );
        assert_eq!(st.cursor.map(|c| c.count), Some(1));
        click(
            &mut st,
            &mut s,
            SlotRef::Palette(Some(ItemStack::new(4, 1))),
            Button::Left,
            false,
        );
        assert_eq!(st.cursor.map(|c| c.count), Some(2));
        st.cursor = None;
        click(
            &mut st,
            &mut s,
            SlotRef::Palette(Some(ItemStack::new(4, 1))),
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
            SlotRef::Palette(Some(filled)),
            Button::Left,
            false,
        );
        assert_eq!(st.cursor, Some(filled));
        let before = s.inventory.slots;
        for button in [Button::Middle, Button::Left, Button::Right] {
            st.cursor = Some(filled);
            click(&mut st, &mut s, SlotRef::Palette(None), button, false);
            assert_eq!(st.cursor, (button == Button::Middle).then_some(filled));
            assert_eq!(s.inventory.slots, before);
            assert!(s.entities.render_states().next().is_none());
        }
    }
    {
        let mut s = sim();
        let mut st = MenuState::default();
        s.inventory.slots = [Some(ItemStack::new(1, 64)); 36];
        s.inventory.slots[12] = Some(ItemStack::new(4, 60));
        click(
            &mut st,
            &mut s,
            SlotRef::Palette(Some(ItemStack::new(4, 1))),
            Button::Left,
            true,
        );
        assert_eq!(s.inventory.slots[12], Some(ItemStack::new(4, 64)));
        assert!(s.entities.render_states().next().is_none());
    }
    {
        let mut s = sim();
        s.player.set_creative(true);
        let stack = Some(ItemStack::new(1, 4));
        s.inventory.slots.fill(stack);
        s.player.armor.fill(stack);
        let mut state = MenuState {
            kind: MenuKind::Creative,
            cursor: stack,
            craft: [stack; 9],
            ..Default::default()
        };
        let book = RecipeBook::build(&s.registry);
        let held = Some(ItemStack::new(4, 2));
        state.cursor = held;
        apply(
            &mut state,
            MenuOp::DeleteCreative(SlotRef::Inv(9)),
            &mut s,
            &book,
        );
        assert_eq!(s.inventory.slots[9], None);
        assert_eq!(s.inventory.slots[10], stack);
        assert_eq!(state.cursor, held);
        s.inventory.slots.fill(None);
        s.inventory.slots[12] = held;
        s.inventory.slots[14] = stack;
        click(&mut state, &mut s, SlotRef::Inv(9), Button::Middle, false);
        assert_eq!(s.inventory.slots[9], stack);
        assert_eq!(s.inventory.slots[10], held);
        assert_eq!(state.cursor, held);
        click(&mut state, &mut s, SlotRef::Inv(9), Button::Middle, false);
        assert_eq!(state.cursor, Some(ItemStack::new(1, 64)));
        assert_eq!(s.inventory.slots[9], stack);
        state.cursor = stack;
        s.inventory.slots.fill(stack);
        apply(&mut state, MenuOp::ClearCreative, &mut s, &book);
        assert!(
            s.inventory
                .slots
                .iter()
                .chain(&s.player.armor)
                .chain(&state.craft)
                .all(Option::is_none)
        );
        assert!(state.matched.is_none());
        assert_eq!(state.cursor, stack);
    }
}

// Use the exported parent graph and actual slot gestures. Seed ancestors only,
// so a missing pickup, recipe match or onTake callback fails the case.
fn prepared_achievement_actions() {
    use bta_assets::paths;
    let Some(dir) = paths::current_cache_dir(&paths::version_root()) else {
        return;
    };
    let Ok(data) = std::fs::read(dir.join(paths::REGISTRY_JSON)) else {
        return;
    };
    let reg: std::sync::Arc<bta_core::registry::RegistryBundle> =
        std::sync::Arc::new(serde_json::from_slice(&data).unwrap());
    let book = RecipeBook::build(&reg);
    let p = BlockPos { x: 5, y: 12, z: 5 };
    let mut sim = Sim::with_registry(World::new(42, WorldType::Flat), reg.clone()).unwrap();
    let prepare = |s: &mut Sim, key: &str| {
        s.clear_stats();
        s.inventory.slots.fill(None);
        s.player.armor.fill(None);
        let target = format!("achievement/{key}");
        let mut node = reg.achievements.iter().find(|a| a.key == target).unwrap();
        while let Some(parent) = &node.parent_key {
            s.restore_achievement_unlocks([parent.as_str()]);
            node = reg.achievements.iter().find(|a| &a.key == parent).unwrap();
        }
    };
    let check = |s: &mut Sim, key: &str| {
        let id = format!("minecraft:achievement/{key}");
        assert_eq!(s.stats().get(&id), Some(&1), "{key}");
        assert_eq!(s.drain_achievement_toasts(), [id], "{key}");
        eprintln!("trigger {key}");
    };
    let take = |st: &mut MenuState, s: &mut Sim, slot| {
        apply(
            st,
            MenuOp::Click {
                slot,
                button: Button::Left,
                shift: false,
            },
            s,
            &book,
        );
    };
    for (recipe, key) in [
        ("workbench", "build_workbench"),
        ("wooden_pickaxe", "build_pickaxe"),
        ("stone_pickaxe", "build_better_pickaxe"),
        ("furnace", "build_furnace"),
        ("wooden_hoe", "build_hoe"),
        ("cake", "bake_cake"),
        ("icecream_bucket_iron_from_milk", "craft_icecream"),
        ("icecream_bucket_steel_from_milk", "craft_icecream"),
        ("icecream_bucket_steel_upgrade_1_to_2", "craft_icecream"),
        ("icecream_bucket_steel_upgrade_2_to_3", "craft_icecream"),
        ("pumpkin_pie", "craft_pumpkin_pie"),
        ("wooden_sword", "build_sword"),
        ("hand_cannon", "craft_hand_cannon"),
        ("repair_chainmail_boots", "repair_armor"),
        ("conduit", "craft_conduit"),
        (
            "acid_conversion_tile_cobble_stone",
            "acid_cobble_conversion",
        ),
        ("blast_furnace", "blast_furnace"),
        ("crude_steel_to_steel_ingot", "obtain_steel"),
        ("steel_bucket", "craft_steel_bucket"),
    ] {
        prepare(&mut sim, key);
        let name = format!("minecraft:workbench/{recipe}");
        let i = reg.recipes.iter().position(|r| r.name == name).unwrap();
        let mut st = MenuState {
            kind: MenuKind::Workbench(p),
            ..Default::default()
        };
        st.craft = book.entries[i]
            .grid
            .each_ref()
            .map(|c| c.as_ref()?.shown(0));
        if key == "repair_armor" {
            st.craft[0].as_mut().unwrap().meta = 4;
        }
        st.refresh(&book);
        assert_eq!(st.matched.map(|m| m.0), Some(i), "{name}");
        take(&mut st, &mut sim, SlotRef::CraftOut);
        let result = st.cursor.expect("crafted output");
        if key == "craft_icecream" {
            // SlotResult tests the pooled state by identity in 8.0.1.
            let charges = match recipe {
                "icecream_bucket_steel_upgrade_1_to_2" => 2,
                "icecream_bucket_steel_upgrade_2_to_3" => 3,
                _ => 1,
            };
            assert_eq!(
                result.filled_bucket("minecraft:icecream", charges),
                Some(result)
            );
            assert!(
                !sim.unlocked_achievements()
                    .contains("minecraft:achievement/craft_icecream")
            );
            assert!(sim.drain_achievement_toasts().is_empty());
            eprintln!("locked {key} {recipe}");
        } else {
            check(&mut sim, key);
        }
    }
    for (id, key) in [
        (16393, "acquire_iron"),
        (16425, "make_bread"),
        (16478, "cook_fish"),
    ] {
        prepare(&mut sim, key);
        sim.world
            .set_block(p, bta_world::ids::FURNACE_STONE_IDLE, 0);
        let result = ItemStack::new(id, 1);
        sim.world.set_container(
            p,
            Container::Furnace(Furnace {
                output: Some(result),
                ..Default::default()
            }),
        );
        let mut st = MenuState {
            kind: MenuKind::Furnace(p),
            ..Default::default()
        };
        take(&mut st, &mut sim, SlotRef::Furnace(2));
        assert_eq!(st.cursor, Some(result));
        check(&mut sim, key);
    }
    for (gear, key) in [
        ([16430, 16431, 16432, 16433], "get_chainmail"),
        ([16426, 16431, 16436, 16441], "all_armor_types"),
    ] {
        prepare(&mut sim, key);
        let mut st = MenuState::default();
        for (i, id) in gear.into_iter().enumerate() {
            assert!(sim.drain_achievement_toasts().is_empty());
            st.cursor = Some(ItemStack::new(id, 1));
            take(&mut st, &mut sim, SlotRef::Armor(i));
            assert_eq!(st.cursor, None, "{key} {id}");
        }
        check(&mut sim, key);
    }
    sim.player.position = glam::DVec3::new(4.5, 7., 4.5);
    sim.world
        .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| bta_world::ChunkPos { x, z })))
        .unwrap();
    for (ids, key) in [
        (280..=280, "mine_wood"),
        (16462..=16462, "kill_cow"),
        (16392..=16392, "get_diamonds"),
        (16488..=16488, "get_nethercoal"),
        (16498..=16498, "obtain_steel"),
        (16555..=16555, "collect_rubyglass"),
        (233..=233, "collect_pumice"),
        (730..=730, "crush_blocks"),
        (16520..=16523, "caught_em_all"),
        (18384..=18395, "all_music_discs"),
    ] {
        prepare(&mut sim, key);
        for id in ids {
            assert!(sim.drain_achievement_toasts().is_empty());
            sim.entities.spawn(
                EntityKind::Dropped(ItemStack::new(id, 1)),
                sim.player.position,
                glam::DVec3::ZERO,
            );
            for _ in 0..11 {
                sim.step(Default::default()).unwrap();
            }
            assert!(
                sim.inventory.slots.iter().flatten().any(|it| it.id == id),
                "{key} {id}"
            );
        }
        check(&mut sim, key);
    }
}

#[test]
fn menu_furnace_crafting_and_result_slots() {
    prepared_achievement_actions();
    {
        let mut s = sim();
        let p = BlockPos { x: 1, y: 8, z: 1 };
        let result = ItemStack::new(16393, 10);
        for (id, kind, slot) in [
            (
                bta_world::ids::FURNACE_STONE_IDLE,
                MenuKind::Furnace(p),
                SlotRef::Furnace(2),
            ),
            (
                bta_world::ids::FURNACE_BLAST_IDLE,
                MenuKind::Machine(p, MachineKind::BlastFurnace),
                SlotRef::Machine(3),
            ),
        ] {
            s.world.set_block(p, id, 0);
            let book = RecipeBook::build(&s.registry);
            let mut st = MenuState {
                kind,
                ..Default::default()
            };
            let mut m = Menu {
                st: &mut st,
                sim: &mut s,
                book: &book,
                events: vec![],
            };
            m.set(slot, Some(result));
            let full = Some(ItemStack::new(1, 64));
            m.sim.inventory.slots = [full; 36];
            m.quick_move(slot);
            assert_eq!(m.get(slot), Some(result));
            assert_eq!(m.sim.inventory.slots, [full; 36]);
            assert_eq!(m.events, [MenuEvent::Smelted(result)]);
            m.sim.inventory.slots[24] = Some(ItemStack::new(result.id, 60));
            m.quick_move(slot);
            assert_eq!(m.get(slot), Some(ItemStack::new(result.id, 6)));
            assert_eq!(
                m.sim.inventory.slots[24],
                Some(ItemStack::new(result.id, 64))
            );
            m.sim.inventory.slots = [None; 36];
            m.quick_move(slot);
            assert_eq!(m.get(slot), None);
            assert_eq!(m.sim.inventory.slots[8], Some(ItemStack::new(result.id, 6)));
            assert!(m.sim.entities.render_states().next().is_none());
        }
    }
    {
        let mut s = sim();
        let p = BlockPos { x: 1, y: 8, z: 1 };
        s.world.set_block(p, bta_world::ids::FURNACE_STONE_IDLE, 0);
        let book = RecipeBook::build(&s.registry);
        let mut st = MenuState {
            kind: MenuKind::Furnace(p),
            ..Default::default()
        };
        let mut m = Menu {
            st: &mut st,
            sim: &mut s,
            book: &book,
            events: vec![],
        };
        let slot = SlotRef::Furnace(2);
        let ingots = |count| ItemStack::new(16393, count);
        m.set(slot, Some(ingots(11)));
        m.click(slot, Button::Right, false);
        assert_eq!(m.st.cursor, Some(ingots(6)));
        assert_eq!(m.get(slot), Some(ingots(5)));
        m.drop_slot(slot, false);
        assert_eq!(m.get(slot), Some(ingots(4)));
        assert_eq!(
            m.events,
            [MenuEvent::Smelted(ingots(6)), MenuEvent::Smelted(ingots(1))]
        );
        assert_eq!(
            m.sim
                .entities
                .render_states()
                .map(|entity| entity.kind)
                .collect::<Vec<_>>(),
            [EntityKind::Dropped(ingots(1))]
        );
    }
    {
        use bta_core::registry::{ItemDef, ItemStackSpec, RecipeDef, RecipeIngredient};

        let mut s = sim();
        let registry = std::sync::Arc::make_mut(&mut s.registry);
        let crafted_stat = "minecraft:block/pumice_wet_stat_crafted";
        registry.stats.push(
            serde_json::from_value(serde_json::json!({ "key": crafted_stat, "item_id": 233 }))
                .unwrap(),
        );
        for (id, key) in [
            (232, "minecraft:block/pumice_dry"),
            (233, "minecraft:block/pumice_wet"),
            (16563, "minecraft:item/bucket_steel"),
        ] {
            registry.items.push(ItemDef {
                id,
                namespace_id: key.into(),
                translation_key: key.into(),
                max_stack_size: 64,
                max_damage: 0,
                has_subtypes: false,
                is_block_item: false,
                block_id: None,
                icon_texture: None,
            });
        }
        let spec = |id: &str| ItemStackSpec {
            id: id.into(),
            amount: 1,
            meta: 0,
        };
        registry.item_groups.insert(
            "minecraft:lava_buckets".into(),
            vec![spec("minecraft:item/bucket_steel")],
        );
        registry.recipes.push(RecipeDef {
            name: "minecraft:workbench/pumice_to_wet_pumice".into(),
            recipe_type: "minecraft:crafting/shapeless".into(),
            pattern: vec![],
            symbols: Default::default(),
            inputs: vec![
                RecipeIngredient {
                    stack: Some(spec("minecraft:block/pumice_dry")),
                    group: None,
                },
                RecipeIngredient {
                    stack: None,
                    group: Some("minecraft:lava_buckets".into()),
                },
            ],
            output: Some(spec("minecraft:block/pumice_wet")),
            weighted_outputs: vec![],
        });
        let mut st = MenuState::default();
        let bucket = ItemStack::new(16563, 1);
        let lava = |charges| bucket.filled_bucket("minecraft:lava", charges);
        st.craft[0] = Some(ItemStack::new(232, 3));
        st.craft[1] = lava(2);
        for remainder in [lava(1), Some(bucket)] {
            click(&mut st, &mut s, SlotRef::CraftOut, Button::Left, false);
            assert_eq!(st.craft[1], remainder);
        }
        assert_eq!(st.cursor, Some(ItemStack::new(233, 2)));
        assert_eq!(st.craft[0], Some(ItemStack::new(232, 1)));
        assert_eq!(st.output(), None);
        assert_eq!(s.stats().get(crafted_stat), Some(&2));
    }
    {
        let mut s = sim();
        let book = RecipeBook::build(&s.registry);
        let mut st = MenuState::default();
        let stone = ItemStack::new(bta_world::ids::STONE, 64);
        s.inventory.slots[0] = Some(stone);
        st.craft[0] = Some(ItemStack::new(bta_world::ids::LOG_OAK, 2));
        let events = apply(
            &mut st,
            MenuOp::Hotbar {
                slot: SlotRef::CraftOut,
                key: 0,
            },
            &mut s,
            &book,
        );
        let planks = ItemStack::new(50, 4);
        assert_eq!(s.inventory.slots[0], Some(planks));
        assert_eq!(s.inventory.slots[1], Some(stone));
        assert_eq!(
            st.craft[0],
            Some(ItemStack::new(bta_world::ids::LOG_OAK, 1))
        );
        assert_eq!(events, [MenuEvent::Crafted(planks)]);

        let p = BlockPos { x: 1, y: 8, z: 1 };
        s.world.set_block(p, bta_world::ids::FURNACE_STONE_IDLE, 0);
        let ingots = ItemStack::new(16393, 10);
        assert!(s.world.set_container(
            p,
            Container::Furnace(bta_world::inventory::Furnace {
                output: Some(ingots),
                ..Default::default()
            })
        ));
        st.kind = MenuKind::Furnace(p);
        s.inventory.slots = [Some(stone); 36];
        let events = apply(
            &mut st,
            MenuOp::Hotbar {
                slot: SlotRef::Furnace(2),
                key: 0,
            },
            &mut s,
            &book,
        );
        assert_eq!(s.inventory.slots[0], Some(ingots));
        assert_eq!(events, [MenuEvent::Smelted(ingots)]);
        assert_eq!(
            s.entities
                .render_states()
                .map(|entity| entity.kind)
                .collect::<Vec<_>>(),
            [EntityKind::Dropped(stone)]
        );
    }
    {
        // Controller X is a synthetic Shift click (Java mouse button 10), so the
        // shift argument below is what `quick_move` feeds in for both inputs.
        assert_eq!(
            CraftAmount::modifiers(true, false, false),
            Some(CraftAmount::Stack)
        );
        assert_eq!(
            CraftAmount::modifiers(true, false, true),
            Some(CraftAmount::Once)
        );
        assert_eq!(
            CraftAmount::modifiers(false, true, false),
            Some(CraftAmount::Once)
        );
        assert_eq!(
            CraftAmount::modifiers(false, true, true),
            Some(CraftAmount::Stack)
        );
        assert_eq!(
            CraftAmount::modifiers(true, true, true),
            Some(CraftAmount::All)
        );
        assert_eq!(CraftAmount::modifiers(false, false, true), None);
    }
}

fn mv(st: &mut MenuState, s: &mut Sim, slot: SlotRef, action: MoveAction, alt: bool) {
    let book = RecipeBook::build(&s.registry);
    apply(st, MenuOp::Move { slot, action, alt }, s, &book);
}

// Wiki: Label and Dye. The Java recipe book has no static symbols for these two entries.
#[test]
fn wiki_label_dye_and_reuse_in_both_crafting_grids() {
    use bta_core::nbt::NbtTag as Tag;
    let mut s = sim();
    for kind in ["RecipeEntryLabel", "RecipeEntryLabelDye"] {
        std::sync::Arc::make_mut(&mut s.registry).recipes.push(
            serde_json::from_value(serde_json::json!({
                "name": kind, "recipe_type": format!("procedural:{kind}")
            }))
            .unwrap(),
        );
    }
    let mut st = MenuState::default();
    s.inventory.slots[0] = Some(ItemStack::new(16518, 1));
    st.craft[4] = s.inventory.slots[0];
    st.craft[0] = Some(ItemStack::new(16479, 1));
    assert_eq!(s.craft_3x3(&mut st.craft), None);
    s.finish_label(0, "Fern");
    let plain = s.inventory.slots[0];
    for dye in 0..16 {
        st.craft[4] = plain;
        st.craft[0] = Some(ItemStack::with_meta(16479, 2, dye));
        let mut grid = st.craft;
        let dyed = s.craft_3x3(&mut grid).unwrap();
        assert_eq!(dyed.id, 16518);
        assert_eq!(
            dyed.data.get().get("color"),
            Some(&Tag::Byte(15 - dye as i8))
        );
        click(&mut st, &mut s, SlotRef::CraftOut, Button::Left, false);
        assert_eq!(st.cursor.take(), Some(dyed));
        assert_eq!(st.craft, grid);
        assert_eq!(grid[4], None);
        assert_eq!(grid[0].unwrap().count, 1);
        // A colored label applied to another dye names the dye.
        grid[8] = Some(dyed);
        assert_eq!(s.craft_3x3(&mut grid).unwrap().id, 16479);
        assert_eq!(grid[8], Some(dyed));
    }
    st.craft[4] = plain;
    st.craft[0] = Some(ItemStack::with_meta(16479, 1, 1));
    let colored = s.craft_3x3(&mut st.craft);
    st.craft[4] = colored;
    let mut target = ItemStack::with_meta(16534, 2, 5);
    target.data = bta_world::ItemData::intern([("extra".into(), Tag::Int(7))].into());
    st.craft[0] = Some(target);
    let label = st.craft[4];
    click(&mut st, &mut s, SlotRef::CraftOut, Button::Left, false);
    let named = st.cursor.unwrap();
    assert_eq!((named.count, named.meta), (1, 5));
    assert_eq!(named.data.get().get("extra"), Some(&Tag::Int(7)));
    assert_eq!(
        named.data.get().get("name"),
        Some(&Tag::String("Fern".into()))
    );
    assert_eq!(st.craft[4], label);
    assert_eq!(st.craft[0].unwrap().count, 1);
    st.craft[0] = Some(named);
    assert_eq!(s.craft_3x3(&mut st.craft), None);
    s.finish_label(0, "Oak");
    st.craft[4] = s.inventory.slots[0];
    assert_eq!(
        s.craft_3x3(&mut st.craft).unwrap().data.get().get("color"),
        Some(&Tag::Byte(14))
    );
}
