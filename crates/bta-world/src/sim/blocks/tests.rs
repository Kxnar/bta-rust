use super::*;
use bta_core::registry::ItemDef;

fn fixture() -> (Sim, BlockPos) {
    let mut registry = crate::inventory::fallback_registry();
    registry.items.extend(
        [(16487, 384), (16387, 192)].map(|(id, max_damage)| ItemDef {
            id,
            namespace_id: String::new(),
            translation_key: String::new(),
            max_stack_size: 1,
            max_damage,
            has_subtypes: false,
            is_block_item: false,
            block_id: None,
            icon_texture: None,
        }),
    );
    let world = World::new(555, WorldType::Flat);
    (
        Sim::with_registry(world, Arc::new(registry)).unwrap(),
        BlockPos { x: 8, y: 14, z: 8 },
    )
}

fn use_on(sim: &mut Sim, pos: BlockPos, face: Direction) {
    sim.use_block(
        RaycastHit {
            pos,
            face,
            distance: 2.5,
        },
        &mut Vec::new(),
    );
}

#[test]
fn rubyglass_checks_weight_every_five_ticks_and_recovers_without_it() {
    let (mut sim, pos) = fixture();
    let standing = effects::center(pos) + DVec3::Y * 0.484375;
    sim.player.position = standing;
    assert!(sim.world.set_block(pos, RUBYGLASS_CRYSTAL, 0));
    for tick in 1..=10 {
        sim.step(InputFrame::default()).unwrap();
        assert_eq!(sim.world.meta(pos), tick / 5, "tick {tick}");
    }
    sim.player.position = standing + DVec3::X * 4.;
    for tick in 11..=20 {
        sim.step(InputFrame::default()).unwrap();
        assert_eq!(sim.world.meta(pos), 4 - tick / 5, "tick {tick}");
    }
    assert_eq!(sim.world.block(pos), RUBYGLASS_CRYSTAL);
    assert!(sim.rubyglass_ticks.is_empty());

    sim.player.position = standing;
    sim.player.velocity = DVec3::ZERO;
    for tick in 1..20 {
        sim.step(InputFrame::default()).unwrap();
        assert_eq!(sim.world.meta(pos), tick / 5);
    }
    let result = sim.step(InputFrame::default()).unwrap();
    assert_eq!(sim.world.block(pos), AIR);
    assert!(result.contains(&SimEvent::BlockBroken {
        pos,
        id: RUBYGLASS_CRYSTAL
    }));
}

#[test]
fn ember_ignites_from_player_or_wolf_contact_but_not_pig_contact() {
    use crate::entities::{MobKind, MobSpecies, WorldEntityKind};

    let (mut sim, pos) = fixture();
    let standing = effects::center(pos) + DVec3::Y * 0.484375;
    sim.player.position = standing + DVec3::X * 6.;
    assert!(sim.world.set_block(pos, EMBER, 0));
    sim.entities
        .spawn(EntityKind::Passive(MobKind::Pig), standing, DVec3::ZERO);
    sim.entity_block_contacts();
    assert_eq!(sim.world.block(pos), EMBER);
    sim.entities.spawn_extended(
        WorldEntityKind::Mob(MobSpecies::Wolf),
        standing,
        DVec3::ZERO,
    );
    sim.entity_block_contacts();
    assert_eq!(sim.world.block(pos), AIR);
    assert!(
        sim.entities
            .records(None)
            .values()
            .flatten()
            .any(|tag| tag.get_short("Fire") == Some(100))
    );

    assert!(sim.world.set_block(pos, EMBER, 0));
    sim.player.position = standing;
    let result = sim.step(InputFrame::default()).unwrap();
    assert_eq!(sim.world.block(pos), AIR);
    assert_eq!(sim.player.fire_ticks, 100);
    assert!(sim.player.health <= 12);
    assert!(sim.player.velocity.y >= 0.65);
    assert!(
        result
            .iter()
            .any(|event| matches!(event, SimEvent::WorldSound {
        key: "random.explode",
        at,
        ..
    } if *at == DVec3::new(8., 14., 8.)))
    );
}

fn drops(sim: &Sim) -> Vec<ItemStack> {
    sim.entities
        .render_states()
        .filter_map(|entity| match entity.kind {
            EntityKind::Dropped(item) => Some(item),
            _ => None,
        })
        .collect()
}

#[test]
fn signs_drop_the_matching_item_when_their_material_support_is_removed() {
    let (mut sim, pos) = fixture();
    sim.player.yaw = 90.;
    for item in [16451, 16549] {
        for (face, unpainted, meta) in [
            (Direction::Up, 710, 12),
            (Direction::North, 711, 2),
            (Direction::South, 711, 3),
            (Direction::West, 711, 4),
            (Direction::East, 711, 5),
        ] {
            let support = pos.offset(face.opposite());
            sim.world.set_block(support, 140, 0);
            let painted = item == 16549;
            let stack = ItemStack::with_meta(item, 1, if painted { 8 } else { 0 });
            sim.inventory.slots[0] = Some(stack);
            use_on(&mut sim, support, face);
            let expected = if painted {
                (unpainted + 3, meta | 0x70)
            } else {
                (unpainted, meta)
            };
            assert_eq!((sim.world.block(pos), sim.world.meta(pos)), expected);
            sim.scheduled_blocks();
            assert_eq!(sim.world.block(pos), expected.0);
            assert_eq!(sim.take_sign_editor_request(), Some(pos));
            sim.world.set_block(support, AIR, 0);
            sim.scheduled_blocks();
            assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (AIR, 0));
            assert_eq!(drops(&sim).last(), Some(&stack));
        }
    }
    let floor = pos.offset(Direction::Down);
    sim.world.set_block(floor, STONE, 0);
    sim.world.set_block(pos, 711, 0);
    sim.world.set_block(floor, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(pos), AIR);
    assert_eq!(drops(&sim).last(), Some(&ItemStack::new(16451, 1)));
}

#[test]
fn direct_bed_replacement_removes_only_its_compatible_other_half() {
    let (mut sim, start) = fixture();
    let foot = BlockPos {
        x: 15,
        z: 15,
        ..start
    };
    for (meta, direction) in [
        (0, Direction::South),
        (1, Direction::West),
        (2, Direction::North),
        (3, Direction::East),
    ] {
        let head = foot.offset(direction);
        sim.world.ensure_chunk(head.chunk()).unwrap();
        for (broken, surviving) in [(foot, head), (head, foot)] {
            sim.world.set_block(foot, 610, meta);
            sim.world.set_block(head, 610, meta | 12);
            assert!(sim.world.set_block(broken, STONE, 0));
            assert_eq!(sim.world.block(broken), STONE);
            assert_eq!(sim.world.block(surviving), AIR);
        }
        for invalid in [meta, ((meta + 1) & 3) | 8] {
            sim.world.set_block(foot, 610, meta);
            sim.world.set_block(head, 610, invalid);
            assert!(sim.world.set_block(foot, STONE, 0));
            assert_eq!(
                (sim.world.block(head), sim.world.meta(head)),
                (610, invalid)
            );
            sim.world.set_block(head, AIR, 0);
        }
    }
}

#[test]
fn repainting_with_low_nibble_only_colour_replaces_raw_data() {
    let (mut sim, pos) = fixture();
    for (block, painted) in [
        (50, 51),
        (51, 51),
        (80, 81),
        (81, 81),
        (110, 110),
        (850, 850),
        (851, 851),
        (852, 852),
        (853, 853),
    ] {
        sim.world.set_block(pos, block, 0xa7);
        let mut brush = ItemStack::new(PAINTBRUSH, 1);
        brush.set_brush_color(Some(14));
        sim.inventory.slots[0] = Some(brush);
        assert!(sim.paint_block(pos));
        assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (painted, 1));
        assert!(!sim.paint_block(pos));
        assert_eq!(sim.inventory.held().unwrap().meta & 127, 1);
    }
}

#[test]
fn specimen_placement_and_support_loss_use_the_selected_mount() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    let ceiling = pos.offset(Direction::Up);
    for block in (870..=873).chain(920..=923) {
        let item = Sim::specimen_item(block).unwrap();
        for (support, face, support_id, mount) in [
            (floor, Direction::Up, STONE, 0),
            (ceiling, Direction::Down, 80, 1),
        ] {
            sim.world.set_block(support, support_id, 0);
            sim.inventory.slots[0] = Some(ItemStack::new(item, 1));
            use_on(&mut sim, support, face);
            assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (block, mount));
            assert!(sim.inventory.held().is_none());
            sim.world.set_block(support, AIR, 0);
            sim.scheduled_blocks();
            assert_eq!(sim.world.block(pos), AIR);
            assert_eq!(drops(&sim).last(), Some(&ItemStack::new(item, 1)));
        }
    }
}

#[test]
fn recovering_any_firefly_lantern_gives_the_full_item() {
    let (mut sim, pos) = fixture();
    for block in 870..=873 {
        sim.world.set_block(pos, block, 1);
        use_on(&mut sim, pos, Direction::North);
        assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (AIR, 1));
    }
    assert_eq!(
        drops(&sim),
        [16520, 16521, 16522, 16523].map(|item| ItemStack::new(item, 1))
    );
    assert_eq!(
        sim.sounds
            .iter()
            .filter(|(_, name)| *name == "item.pickup")
            .count(),
        4
    );
}

#[test]
fn breaking_specimen_blocks_releases_matching_mobs_and_silk_touch_keeps_them() {
    use crate::entities::{MobSpecies, WorldEntityKind};
    use bta_core::nbt::NbtTag as Tag;
    let (mut sim, pos) = fixture();
    for (block, species, color, key) in [
        (871, MobSpecies::FireflyCluster, 2, "colour"),
        (923, MobSpecies::Butterfly, 3, "Color"),
    ] {
        sim.world.set_block(pos, block, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_IRON, 1));
        mine(&mut sim, pos);
        let kind = WorldEntityKind::Mob(species);
        let entity = sim
            .extended_entities()
            .find(|e| e.pose.kind == kind)
            .unwrap();
        assert_eq!(entity.data.get(key), Some(&Tag::Byte(color)));
        if species == MobSpecies::FireflyCluster {
            assert_eq!(entity.data.get("FireflyCount"), Some(&Tag::Int(1)));
            assert_eq!(entity.data.get("ClusterSize"), Some(&Tag::Int(0)));
        }
        sim.world.set_block(pos, block, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_GOLD, 1));
        mine(&mut sim, pos);
        assert_eq!(
            sim.extended_entities()
                .filter(|e| e.pose.kind == kind)
                .count(),
            1
        );
        assert_eq!(
            drops(&sim).last(),
            Some(&ItemStack::new(Sim::specimen_item(block).unwrap(), 1))
        );
    }
}

fn mine(sim: &mut Sim, pos: BlockPos) {
    let hit = RaycastHit {
        pos,
        face: Direction::North,
        distance: 2.5,
    };
    let mut events = Vec::new();
    sim.mine(hit, true, &mut events);
    for _ in 0..64 {
        if events
            .iter()
            .any(|event| matches!(event, SimEvent::BlockBroken { .. }))
        {
            return;
        }
        sim.mine(hit, false, &mut events);
    }
    panic!("mining did not break the target");
}

#[test]
fn dessert_and_nether_decorations_clear_after_floor_loss() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    for block in [CAKE, PUMPKIN_PIE, 1030, 1031, 1060, 1061] {
        sim.world.set_block(floor, STONE, 0);
        sim.world.set_block(pos, block, 0);
        sim.scheduled_blocks();
        assert_eq!(sim.world.block(pos), block);
        sim.drop_rng = bta_core::rng::JavaRandom::new(42);
        sim.world.set_block(floor, AIR, 0);
        sim.scheduled_blocks();
        assert_eq!(sim.world.block(pos), AIR);
    }
    assert_eq!(
        drops(&sim),
        [
            ItemStack::new(AMMO_PEBBLE, 2),
            ItemStack::new(16488, 1),
            ItemStack::new(AMMO_PEBBLE, 2),
            ItemStack::new(16567, 1),
        ]
    );
}

#[test]
fn boulder_mining_keeps_its_seeded_pebble_and_bonus_rolls() {
    let (sim, _) = fixture();
    let iron = Some(ItemStack::new(TOOL_PICKAXE_IRON, 1));
    let gold = Some(ItemStack::new(TOOL_PICKAXE_GOLD, 1));
    for (block, bonus) in [(1060, 16488), (1061, 16567)] {
        for (seed, count, extra) in [(0, 2, None), (42, 2, Some(bonus)), (4096, 1, None)] {
            let mut rng = bta_core::rng::JavaRandom::new(seed);
            assert_eq!(
                inventory::mined_drops(&sim.registry, block, 0, iron, &mut rng),
                [
                    Some(ItemStack::new(AMMO_PEBBLE, count)),
                    extra.map(|item| ItemStack::new(item, 1)),
                ]
            );
        }
        let mut rng = bta_core::rng::JavaRandom::new(42);
        assert_eq!(
            inventory::mined_drops(&sim.registry, block, 0, gold, &mut rng),
            [Some(ItemStack::new(block, 1)), None],
        );
    }
}

#[test]
fn rubyglass_support_loss_breaks_buds_and_returns_headless_stems_to_buds() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    let tip = pos.offset(Direction::Up);
    sim.world.set_block(floor, 826, 0);
    sim.world.set_block(pos, 825, 9);
    sim.world.set_block(tip, 825, 17);
    sim.scheduled_blocks();
    assert_eq!((sim.world.meta(pos), sim.world.meta(tip)), (9, 17));
    sim.world.set_block(tip, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (825, 1));
    sim.world.set_block(floor, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(pos), AIR);
    assert!(drops(&sim).is_empty());
    sim.world.set_block(floor, 826, 0);
    sim.world.set_block(pos, 825, 9);
    sim.world.set_block(tip, 825, 17);
    sim.world.set_block(floor, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!((sim.world.block(pos), sim.world.block(tip)), (AIR, AIR));
    for (anchor, meta, stays) in [(140, 1, true), (GLASS, 0, false), (700, 0, false)] {
        sim.world.set_block(floor, anchor, meta);
        sim.world.set_block(pos, 825, 1);
        sim.scheduled_blocks();
        assert_eq!(sim.world.block(pos) == 825, stays);
    }
}

#[test]
fn ordinary_ice_harvest_leaves_water_on_support_but_silk_touch_drops_ice() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    sim.world.set_block(floor, STONE, 0);
    sim.world.set_block(pos, ICE, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_IRON, 1));
    mine(&mut sim, pos);
    assert_eq!(sim.world.block(pos), FLUID_WATER_FLOWING);
    assert!(drops(&sim).is_empty());
    sim.world.set_block(floor, AIR, 0);
    sim.world.set_block(pos, ICE, 0);
    mine(&mut sim, pos);
    assert_eq!(sim.world.block(pos), AIR);
    sim.world.set_block(floor, STONE, 0);
    sim.world.set_block(pos, ICE, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_GOLD, 1));
    mine(&mut sim, pos);
    assert_eq!(sim.world.block(pos), AIR);
    assert_eq!(drops(&sim), [ItemStack::new(ICE, 1)]);
}

#[test]
fn flag_editor_respects_owner_and_held_map_or_flag() {
    let (mut sim, pos) = fixture();
    sim.world.set_block(pos, 712, 0);
    for item in [16486, 16526] {
        sim.inventory.slots[0] = Some(ItemStack::new(item, 1));
        use_on(&mut sim, pos, Direction::North);
        assert!(sim.screen.is_none());
    }
    sim.inventory.slots[0] = Some(ItemStack::new(DIAMOND, 1));
    use_on(&mut sim, pos, Direction::North);
    assert!(matches!(sim.screen.take(), Some(Screen::Chest(p)) if p == pos));
    sim.inventory.slots[0] = None;
    let Some(bta_core::nbt::NbtTag::Compound(mut fields)) = sim.world.tile_tag(pos).cloned() else {
        panic!("flag did not produce a tile");
    };
    fields.insert("OwnerUUID_msb".into(), bta_core::nbt::NbtTag::Long(0));
    fields.insert("OwnerUUID_lsb".into(), bta_core::nbt::NbtTag::Long(1));
    sim.world
        .restore_tile(pos, bta_core::nbt::NbtTag::Compound(fields.clone()));
    use_on(&mut sim, pos, Direction::North);
    assert!(sim.screen.is_none());
    fields.insert("OwnerUUID_lsb".into(), bta_core::nbt::NbtTag::Long(0));
    sim.world
        .restore_tile(pos, bta_core::nbt::NbtTag::Compound(fields));
    use_on(&mut sim, pos, Direction::North);
    assert!(matches!(sim.screen, Some(Screen::Chest(p)) if p == pos));
}

#[test]
fn pumice_transforms_only_on_placement_when_water_or_lava_matches() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    let face = pos.offset(Direction::East);
    let inner = BlockPos {
        x: pos.x + 2,
        y: pos.y + 2,
        z: pos.z + 2,
    };
    let outer = BlockPos {
        x: pos.x + 3,
        ..inner
    };
    sim.world.set_block(floor, STONE, 0);
    sim.world.set_block(inner, FLUID_LAVA_FLOWING, 2);
    sim.world.set_block(outer, FLUID_LAVA_STILL, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(PUMICE_DRY, 2));
    use_on(&mut sim, floor, Direction::Up);
    assert_eq!(sim.world.block(pos), PUMICE_DRY);
    assert_eq!(sim.world.block(inner), FLUID_LAVA_FLOWING);
    sim.world.set_block(pos, AIR, 0);
    sim.world.set_block(face, FLUID_LAVA_STILL, 0);
    use_on(&mut sim, floor, Direction::Up);
    assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (PUMICE_WET, 0));
    assert_eq!(sim.world.block(face), AIR);
    assert_eq!(sim.world.block(inner), AIR);
    assert_eq!(sim.world.block(outer), FLUID_LAVA_STILL);
    sim.world.set_block(pos, AIR, 0);
    sim.world.set_block(face, FLUID_WATER_STILL, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(PUMICE_WET, 1));
    use_on(&mut sim, floor, Direction::Up);
    assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (PUMICE_DRY, 0));
    assert_eq!(sim.world.block(face), FLUID_WATER_STILL);
    sim.world.set_block(pos, AIR, 0);
    let lava = pos.offset(Direction::West);
    sim.world.set_block(lava, FLUID_LAVA_STILL, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(PUMICE_DRY, 1));
    use_on(&mut sim, floor, Direction::Up);
    assert_eq!(sim.world.block(lava), AIR);
    assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (PUMICE_DRY, 0));
}

#[test]
fn unsupported_pebbles_drop_the_count_in_the_overlay() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    sim.world.set_block(floor, 140, 2);
    sim.world.set_block(pos, OVERLAY_PEBBLES, 2);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(pos), OVERLAY_PEBBLES);
    sim.world.set_block(floor, 140, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(pos), AIR);
    assert_eq!(drops(&sim), [ItemStack::new(AMMO_PEBBLE, 3)]);
    for (block, meta, placed) in [
        (STONE, 0, true),
        (80, 0, false),
        (140, 0, false),
        (140, 2, true),
        (160, 0, false),
    ] {
        sim.world.set_block(pos, AIR, 0);
        sim.world.set_block(floor, block, meta);
        sim.inventory.slots[0] = Some(ItemStack::new(AMMO_PEBBLE, 1));
        use_on(&mut sim, floor, Direction::Up);
        assert_eq!(sim.world.block(pos) == OVERLAY_PEBBLES, placed);
    }
}

#[test]
fn using_each_butterfly_jar_drops_its_corresponding_item() {
    let (mut sim, pos) = fixture();
    for id in 920..=923 {
        sim.world.set_block(pos, id, 0);
        use_on(&mut sim, pos, Direction::North);
        assert_eq!(sim.world.block(pos), AIR);
    }
    assert_eq!(
        drops(&sim),
        [16539, 16540, 16541, 16542].map(|id| ItemStack::new(id, 1))
    );
}

#[test]
fn coal_torch_needs_center_support_for_placement_and_survival() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    sim.inventory.slots[0] = Some(ItemStack::new(TORCH_COAL, 2));
    sim.world.set_block(floor, 140, 0);
    use_on(&mut sim, floor, Direction::Up);
    assert_eq!(sim.world.block(pos), AIR);
    sim.world.set_block(floor, 140, 2);
    use_on(&mut sim, floor, Direction::Up);
    assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (TORCH_COAL, 5));
    assert_eq!(sim.inventory.held(), Some(ItemStack::new(TORCH_COAL, 1)));
    sim.world.set_block(floor, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(pos), AIR);
    assert_eq!(drops(&sim), [ItemStack::new(TORCH_COAL, 1)]);
}

#[test]
fn crouching_brush_changes_sign_ink_and_an_ownerless_sign_cannot_be_edited() {
    let (mut sim, pos) = fixture();
    sim.world.set_block(pos, 713, 0x51);
    assert!(!sim.finish_sign_edit(pos, Default::default(), 4));
    sim.player.crouched = true;
    let mut brush = ItemStack::new(PAINTBRUSH, 1);
    brush.set_brush_color(Some(14));
    sim.inventory.slots[0] = Some(brush);
    use_on(&mut sim, pos, Direction::North);
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.sign_style(pos).0, 1);
    assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (713, 0x51));
    brush.meta += 1;
    assert_eq!(sim.inventory.held(), Some(brush));
}

#[test]
fn placing_eight_layers_reaches_each_full_block() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    sim.player.position = DVec3::new(8.5, 17., 8.5);
    sim.player.pitch = 90.;
    sim.world.set_block(floor, STONE, 0);
    let use_top = |sim: &mut Sim, pos: BlockPos, height: f64| {
        let distance = sim.player.eye().y - (f64::from(pos.y) + height);
        sim.use_block(
            RaycastHit {
                pos,
                face: Direction::Up,
                distance,
            },
            &mut Vec::new(),
        );
    };
    for (id, first, full, full_data) in [
        (720, 128, 740, 0),
        (721, 128, 290, 128),
        (722, 0, 6, 0),
        (723, 0, 741, 0),
    ] {
        sim.world.set_block(pos, AIR, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(id, 8));
        use_top(&mut sim, floor, 1.);
        assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (id, first));
        for depth in 1..8 {
            use_top(&mut sim, pos, f64::from(depth) / 8.);
        }
        assert_eq!(
            (sim.world.block(pos), sim.world.meta(pos)),
            (full, full_data)
        );
        assert!(sim.inventory.held().is_none());
    }
}

#[test]
fn snow_leaves_and_ash_layers_need_full_support_below() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    for id in [720, 721, 723] {
        sim.world.set_block(floor, 140, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(id, 2));
        use_on(&mut sim, floor, Direction::Up);
        assert_eq!(sim.world.block(pos), AIR);
        sim.world.set_block(floor, 140, 2);
        use_on(&mut sim, floor, Direction::Up);
        assert_eq!(sim.world.block(pos), id);
        sim.world.set_block(floor, AIR, 0);
        sim.scheduled_blocks();
        assert_eq!(sim.world.block(pos), AIR);
    }
    assert!(drops(&sim).is_empty());
}

#[test]
fn rubyglass_bud_grows_two_segments_only_with_a_node_and_empty_tip() {
    let (mut sim, pos) = fixture();
    let anchor = pos.offset(Direction::Down);
    let tip = pos.offset(Direction::Up);
    sim.world.set_block(pos, 825, 1);
    sim.drop_rng = bta_core::rng::JavaRandom::new(4608);
    sim.grow_rubyglass(pos);
    assert_eq!((sim.world.meta(pos), sim.world.block(tip)), (1, AIR));
    sim.world.set_block(anchor, 826, 0);
    sim.world.set_block(tip, STONE, 0);
    sim.drop_rng = bta_core::rng::JavaRandom::new(4608);
    sim.grow_rubyglass(pos);
    assert_eq!((sim.world.meta(pos), sim.world.block(tip)), (1, STONE));
    sim.world.set_block(tip, AIR, 0);
    sim.drop_rng = bta_core::rng::JavaRandom::new(4608);
    sim.grow_rubyglass(pos);
    assert_eq!(
        (
            sim.world.meta(pos),
            sim.world.block(tip),
            sim.world.meta(tip)
        ),
        (9, 825, 17)
    );
}

#[test]
fn moss_spreads_only_when_neighbor_light_is_zero_and_area_is_loaded() {
    let mut sim = Sim::new(World::new(555, WorldType::NetherSkyblock)).unwrap();
    let pos = BlockPos { x: 8, y: 142, z: 8 };
    let target = pos.offset(Direction::West);
    sim.world.set_block(pos, 240, 0);
    sim.world.set_block(target, STONE, 0);
    sim.drop_rng = bta_core::rng::JavaRandom::new(0);
    sim.spread_moss(pos);
    assert_eq!(sim.world.block(target), STONE);
    sim.world
        .ensure_chunks((-1..=1).flat_map(|z| (-1..=1).map(move |x| ChunkPos { x, z })))
        .unwrap();
    let light = target.offset(Direction::Up);
    sim.world.set_block(light, TORCH_COAL, 5);
    sim.drop_rng = bta_core::rng::JavaRandom::new(0);
    sim.spread_moss(pos);
    assert_eq!(sim.world.block(target), STONE);
    sim.world.set_block(light, AIR, 0);
    sim.drop_rng = bta_core::rng::JavaRandom::new(0);
    sim.spread_moss(pos);
    assert_eq!(sim.world.block(target), 240);
}

#[test]
fn ladder_extends_to_a_supported_face_and_drops_when_wall_is_removed() {
    let (mut sim, top) = fixture();
    let below = top.offset(Direction::Down);
    let wall = below.offset(Direction::South);
    sim.world.set_block(top.offset(Direction::South), GLASS, 0);
    sim.world.set_block(top, LADDER, Direction::North as u8);
    sim.world.set_block(wall, 140, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(LADDER, 2));
    use_on(&mut sim, top, Direction::North);
    assert_eq!(sim.world.block(below), AIR);
    sim.world.set_block(wall, GLASS, 0);
    use_on(&mut sim, top, Direction::North);
    assert_eq!((sim.world.block(below), sim.world.meta(below)), (LADDER, 2));
    assert_eq!(sim.inventory.held(), Some(ItemStack::new(LADDER, 1)));

    sim.world.set_block(wall, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(below), AIR);
    assert_eq!(sim.world.block(top), LADDER);
    assert_eq!(drops(&sim), [ItemStack::new(LADDER, 1)]);
}

#[test]
fn rope_extends_retrieves_and_retains_only_its_other_metadata_bits() {
    let (mut sim, top) = fixture();
    let middle = top.offset(Direction::Down);
    let bottom = middle.offset(Direction::Down);
    sim.world.set_block(top, ROPE, 5);
    sim.world.set_block(middle, ROPE, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(ROPE_ITEM, 3));
    use_on(&mut sim, top, Direction::Up);
    assert_eq!(sim.world.block(bottom), AIR);

    use_on(&mut sim, top, Direction::North);
    assert_eq!(
        (sim.world.block(bottom), sim.world.meta(bottom)),
        (ROPE, 128)
    );
    assert_eq!(sim.inventory.held(), Some(ItemStack::new(ROPE_ITEM, 1)));

    sim.inventory.slots[0] = Some(ItemStack::new(16487, 1));
    use_on(&mut sim, top, Direction::North);
    assert_eq!(sim.world.meta(top), 133);
    assert_eq!(sim.inventory.held().unwrap().meta, 1);

    sim.player.crouched = true;
    use_on(&mut sim, top, Direction::North);
    assert_eq!(sim.world.meta(top), 133);
    sim.inventory.slots[0] = None;
    use_on(&mut sim, top, Direction::North);
    assert_eq!(sim.inventory.held(), Some(ItemStack::new(ROPE_ITEM, 1)));
    assert_eq!(sim.world.block(bottom), AIR);
    assert_eq!(sim.world.block(middle), ROPE);
}

#[test]
fn gate_changes_direction_on_open_and_seat_uses_suffocation() {
    let (mut sim, pos) = fixture();
    sim.world.set_block(pos, 91, 0x68 | 2);
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.world.meta(pos), 0x64);
    sim.player.yaw = 180.;
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.world.meta(pos), 0x60);
    sim.player.crouched = true;
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.world.meta(pos), 0x66);

    let above = pos.offset(Direction::Up);
    sim.world.set_block(pos, SEAT, 0);
    sim.world.set_block(above, 700, 0);
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.seat(pos), Some(false));
    sim.world.set_block(above, GLASS, 0);
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.seat(pos), Some(true));
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.seat(pos), Some(true));
}

#[test]
fn door_keeps_hinge_support_then_drops_once_when_it_is_removed() {
    let (mut sim, pos) = fixture();
    let floor = pos.offset(Direction::Down);
    let hinge = pos.offset(Direction::East);
    let upper = pos.offset(Direction::Up);
    sim.world.set_block(floor, STONE, 0);
    sim.world.set_block(hinge, STONE, 0);
    sim.world.set_block(pos, 594, 0x61);
    sim.world.set_block(upper, 595, 0x61);
    sim.world.set_block(floor, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(pos), 594);
    assert_eq!(sim.world.block(upper), 595);
    sim.world.set_block(hinge, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(pos), AIR);
    assert_eq!(sim.world.block(upper), AIR);
    assert_eq!(drops(&sim), [ItemStack::with_meta(16532, 1, 9)]);
}

#[test]
fn flower_jar_stacks_identical_flowers_and_returns_the_contents_before_the_jar() {
    let (mut sim, pos) = fixture();
    sim.world.set_block(pos, FLOWER_JAR, 0);
    sim.inventory.slots[0] = Some(ItemStack::with_meta(330, 2, 3));
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.world.meta(pos), 1);
    assert_eq!(
        sim.world.container(pos),
        Some(Container::FlowerJar {
            flower_id: 330,
            flower_meta: 3
        })
    );
    use_on(&mut sim, pos, Direction::North);
    assert!(sim.inventory.held().is_none());
    assert_eq!(
        sim.world.container(pos),
        Some(Container::FlowerJar {
            flower_id: 330,
            flower_meta: 0xA3
        })
    );
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.world.block(pos), FLOWER_JAR);
    assert_eq!(sim.world.meta(pos), 0);
    assert_eq!(drops(&sim), [ItemStack::new(330, 1); 2]);
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(sim.world.block(pos), AIR);
    assert_eq!(drops(&sim)[2], ItemStack::new(JAR_ITEM, 1));
}

#[test]
fn brazier_lights_with_the_striker_and_extinguishes_with_an_empty_hand_or_fluid() {
    let (mut sim, pos) = fixture();
    sim.world.set_block(pos, BRAZIER, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(16387, 1));
    use_on(&mut sim, pos, Direction::Up);
    assert_eq!(sim.world.block(pos), BRAZIER_LIT);
    assert_eq!(sim.world.block(pos.offset(Direction::Up)), AIR);
    assert_eq!(sim.inventory.held().unwrap().meta, 1);

    sim.inventory.slots[0] = None;
    use_on(&mut sim, pos, Direction::Up);
    assert_eq!(sim.world.block(pos), BRAZIER);
    sim.world.set_block(pos, BRAZIER_LIT, 0);
    sim.world
        .set_block(pos.offset(Direction::East), FLUID_WATER_STILL, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(pos), BRAZIER);
}

#[test]
fn mud_schedules_five_ticks_and_tests_diagonal_water_and_lava() {
    let (mut sim, pos) = fixture();
    let diagonal = BlockPos {
        x: pos.x + 1,
        y: pos.y + 1,
        z: pos.z + 1,
    };
    sim.world.set_block(pos.offset(Direction::Down), STONE, 0);
    sim.world.set_block(pos, MUD_BAKED, 12);
    sim.world.set_block(diagonal, FLUID_WATER_STILL, 0);
    for _ in 0..4 {
        sim.step(Default::default()).unwrap();
    }
    assert_eq!(sim.world.block(pos), MUD_BAKED);
    sim.step(Default::default()).unwrap();
    assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (MUD, 0));

    sim.world.set_block(diagonal, FLUID_LAVA_STILL, 0);
    sim.update_mud(pos, MUD);
    assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (MUD_BAKED, 0));
    assert_eq!(
        sim.particles
            .iter()
            .filter(|p| p.kind == ParticleKind::LargeSmoke)
            .count(),
        8
    );
}

#[test]
fn baked_mud_needs_a_wet_neighbor_with_distant_water_and_stays_baked_in_hot_worlds() {
    let (mut sim, pos) = fixture();
    sim.world.set_block(pos.offset(Direction::Down), STONE, 0);
    sim.world.set_block(pos, MUD_BAKED, 12);
    sim.world.set_block(
        BlockPos {
            x: pos.x + 3,
            ..pos
        },
        FLUID_WATER_STILL,
        0,
    );
    let neighbor = pos.offset(Direction::East);
    sim.world.set_block(neighbor, 700, 0);
    sim.update_mud(pos, MUD_BAKED);
    assert_eq!(sim.world.block(pos), MUD_BAKED);

    sim.world.set_block(neighbor, 700, 1);
    sim.update_mud(pos, MUD_BAKED);
    assert_eq!(sim.world.block(pos), MUD);
    sim.world.generator.world_type = WorldType::OverworldHell;
    sim.update_mud(pos, MUD);
    assert_eq!(sim.world.block(pos), MUD_BAKED);
    sim.update_mud(pos, MUD_BAKED);
    assert_eq!(sim.world.block(pos), MUD_BAKED);
}

#[test]
fn gold_mesh_takes_one_filter_item_and_returns_it_on_empty_hand_use() {
    let (mut sim, pos) = fixture();
    sim.world.set_block(pos, 601, 0);
    let one = ItemStack::with_meta(110, 1, 7);
    sim.inventory.slots[0] = Some(ItemStack { count: 2, ..one });
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(
        sim.world.container(pos),
        Some(Container::MeshGold { filter: Some(one) })
    );
    assert_eq!(sim.inventory.held(), Some(one));

    sim.inventory.slots[0] = None;
    use_on(&mut sim, pos, Direction::North);
    assert_eq!(
        sim.world.container(pos),
        Some(Container::MeshGold { filter: None })
    );
    assert_eq!(sim.inventory.held(), Some(one));
}

#[test]
fn paint_mud_shears_and_gravel_drops_match_java_callbacks() {
    let reg = crate::inventory::fallback_registry();
    let mut rng = bta_core::rng::JavaRandom::new(42);
    for block in [MUD, MUD_BAKED, 51, 110] {
        let drops = crate::inventory::world_break_drops(&reg, block, 173, &mut rng);
        assert_eq!(drops[0], Some(ItemStack::with_meta(block, 1, 173)));
    }
    let flint: Vec<_> = (0..32)
        .filter(|_| {
            crate::inventory::harvest_drop(&reg, GRAVEL, 0, None, &mut rng)
                .unwrap()
                .id
                == 16446
        })
        .collect();
    assert_eq!(flint, [0, 4, 17, 20, 26, 30]);

    let shears = Some(ItemStack::new(16487, 1));
    for (id, speed) in [(COBWEB, 15.), (LEAVES_OAK, 15.), (110, 10.)] {
        let usage = crate::inventory::MiningProperties::for_block(&reg, id, shears);
        assert_eq!(usage.speed, speed);
        assert!(usage.harvestable);
    }
    assert_eq!(
        crate::inventory::harvest_drop(&reg, COBWEB, 0, shears, &mut rng),
        Some(ItemStack::new(COBWEB, 1))
    );
}

#[test]
fn wet_mud_uses_java_unloaded_neighborhood_fall_path() {
    let (mut sim, pos) = fixture();
    let support = BlockPos {
        y: pos.y - 3,
        ..pos
    };
    sim.world.set_block(support, STONE, 0);
    sim.world.set_block(pos, MUD, 10);
    sim.update_mud(pos, MUD);
    assert_eq!(sim.world.block(pos), AIR);
    assert_eq!(
        (sim.world.block(support), sim.world.meta(support)),
        (MUD, 0)
    );
}

#[test]
fn thin_blocks_refuse_stacked_placement_and_rails_drop_on_floor_loss() {
    let (mut sim, p) = fixture();
    let floor = p.offset(Direction::Down);
    sim.world.set_block(floor, STONE, 0);
    sim.world
        .blocks
        .palette
        .extend([540, 541, 542, 510, 512, 490, 450, 880]);
    for id in [540, 541, 542] {
        sim.inventory.slots[0] = Some(ItemStack::new(id, 2));
        use_on(&mut sim, floor, Direction::Up);
        assert_eq!((sim.world.block(p), sim.world.meta(p)), (id, 1));
        for item in [540, 541, 542, 16484, 512, 490, DUST_REDSTONE, 880] {
            sim.inventory.slots[0] = Some(ItemStack::new(item, 2));
            use_on(&mut sim, p, Direction::Up);
            assert_eq!(sim.world.block(p.offset(Direction::Up)), AIR, "{item}");
            assert_eq!(sim.inventory.held().unwrap().count, 2);
        }
        sim.world.set_block(p, AIR, 0);
    }
    sim.world.set_block(p, 540, 1);
    sim.world.set_block(floor, AIR, 0);
    sim.scheduled_blocks();
    assert_eq!(sim.world.block(p), AIR);
    assert_eq!(drops(&sim), [ItemStack::new(540, 1)]);
}

#[test]
fn pressure_plate_drives_dust_for_twenty_ticks_from_contact() {
    let (mut sim, p) = fixture();
    let wire = p.offset(Direction::East);
    for q in [p, wire] {
        sim.world.set_block(q.offset(Direction::Down), STONE, 0);
    }
    sim.world.set_block(p, 490, 0);
    sim.world.set_block(wire, REDSTONE_WIRE, 0);
    sim.ticks = 16;
    sim.player.position = effects::center(p) - DVec3::Y * 0.5;
    sim.step(Default::default()).unwrap();
    assert_eq!(sim.world.meta(p), 1);
    assert_eq!(sim.world.meta(wire) & 15, 15);
    sim.player.position.x += 3.;
    // World.updateEntities presses the plate before World.tick advances the
    // clock, so its 20-tick recheck runs during the 20th step from the press.
    for _ in 0..18 {
        sim.step(Default::default()).unwrap();
    }
    assert_eq!(sim.world.meta(p), 1);
    sim.step(Default::default()).unwrap();
    assert_eq!(sim.world.meta(p), 0);
    assert_eq!(sim.world.meta(wire) & 15, 0);
}

#[test]
fn aimed_switch_clicks_change_power_and_delay() {
    for (id, meta, expected) in [(480, 5, 21), (470, 6, 14), (510, 0, 4), (512, 0, 4)] {
        let (mut sim, p) = fixture();
        sim.world.set_block(p.offset(Direction::Down), STONE, 0);
        sim.world.set_block(p, id, meta);
        sim.player.position = effects::center(p) + DVec3::Y * 0.5;
        sim.player.pitch = 90.;
        assert_eq!(sim.target().unwrap().pos, p);
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.world.meta(p), expected, "{id}");
        if id == 480 || id == 470 {
            assert!(sim.world.block_signal(p, Direction::Up).1);
        }
    }
}

#[test]
fn powered_rail_chain_reacts_in_one_tick_and_stops_after_eight_links() {
    let (mut sim, mut p) = fixture();
    p.x = 2;
    for x in 1..=11 {
        let q = BlockPos { x, ..p };
        sim.world.set_block(q.offset(Direction::Down), STONE, 0);
        if x > 1 {
            sim.world.set_block(q, 541, 1);
        }
    }
    let source = p.offset(Direction::West);
    for on in [true, false] {
        sim.world
            .set_block(source, LEVER_COBBLE_STONE, if on { 21 } else { 5 });
        sim.scheduled_blocks();
        for x in 2..=11 {
            assert_eq!(
                sim.world.meta(BlockPos { x, ..p }) & 8 != 0,
                on && x <= 10,
                "{x}"
            );
        }
    }
}

#[test]
fn timer_item_places_and_switches_break_with_their_support() {
    let (mut sim, p) = fixture();
    let floor = p.offset(Direction::Down);
    sim.world.blocks.palette.push(512);
    sim.world.set_block(floor, STONE, 0);
    sim.inventory.slots[0] = Some(ItemStack::new(16524, 1));
    use_on(&mut sim, floor, Direction::Up);
    assert_eq!(sim.world.block(p), 512);
    for (id, meta) in [(512, 0), (470, 6), (480, 5), (490, 0), (510, 0), (450, 0)] {
        sim.world.set_block(floor, STONE, 0);
        sim.world.set_block(p, id, meta);
        sim.world.set_block(floor, AIR, 0);
        sim.scheduled_blocks();
        assert_eq!(sim.world.block(p), AIR, "{id}");
    }
}

#[test]
fn right_click_places_then_mounts_a_cart_and_trips_the_detector() {
    let (mut sim, p) = fixture();
    sim.world.set_block(p.offset(Direction::Down), STONE, 0);
    sim.world.set_block(p, 542, 1);
    sim.player.position = effects::center(p) + DVec3::Y * 0.5;
    sim.player.pitch = 90.;
    sim.inventory.slots[0] = Some(ItemStack::new(16456, 1));
    let click = || InputFrame {
        use_pressed: true,
        ..Default::default()
    };
    sim.step(click()).unwrap();
    assert_eq!(sim.world.meta(p), 9);
    let cart = sim
        .extended_entities()
        .find(|e| e.pose.kind == entities::WorldEntityKind::Minecart)
        .unwrap()
        .pose
        .id;
    sim.step(click()).unwrap();
    assert_eq!(sim.mounted_entity(), Some(cart));
    sim.step(InputFrame {
        sneak: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(sim.mounted_entity(), None);
    sim.entities = entities::Entities::default();
    for _ in 0..16 {
        sim.step(Default::default()).unwrap();
    }
    assert_eq!(sim.world.meta(p), 9);
    sim.step(Default::default()).unwrap();
    assert_eq!(sim.world.meta(p), 1);
}

#[test]
fn stat13_player_ember_contact_unlocks_trigger_ember() {
    let (mut sim, pos) = fixture();
    let mut registry = (*sim.registry).clone();
    registry
        .achievements
        .push(bta_core::registry::AchievementDef {
            id: String::new(),
            key: "achievement/trigger_ember".into(),
            name_key: String::new(),
            desc_key: String::new(),
            parent_key: None,
            icon_item_id: 0,
            icon_meta: 0,
            page: None,
            x: None,
            y: None,
            is_special: false,
            is_secret: false,
            clientside: false,
        });
    sim.registry = std::sync::Arc::new(registry);
    assert!(sim.world.set_block(pos, EMBER, 0));
    sim.player.position = effects::center(pos) + DVec3::Y * 0.484375;
    assert!(
        !sim.unlocked_achievements()
            .iter()
            .any(|k| k.contains("trigger_ember"))
    );
    sim.step(InputFrame::default()).unwrap();
    assert!(
        sim.unlocked_achievements()
            .iter()
            .any(|k| k.contains("trigger_ember")),
        "{:?}",
        sim.unlocked_achievements()
    );
}
