use super::*;

fn fixture() -> (Sim, BlockPos) {
    let world = World::new(555, WorldType::Flat);
    (Sim::new(world).unwrap(), BlockPos { x: 8, y: 14, z: 8 })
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
fn rubyglass_and_ember_mechanics() {
    // Wiki: Rubyglass Growth. Buds attach to all six faces and stack only twice.
    for face in Direction::ALL {
        let (mut sim, anchor) = fixture();
        sim.world.blocks.palette.push(825);
        let bud = anchor.offset(face);
        let tip = bud.offset(face);
        sim.world.set_block(anchor, STONE, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(825, 3));
        use_on(&mut sim, anchor, face);
        sim.scheduled_blocks();
        assert_eq!(
            (sim.world.block(bud), sim.world.meta(bud)),
            (825, face as u8)
        );
        let side = if matches!(face, Direction::Up | Direction::Down) {
            Direction::East
        } else {
            Direction::Up
        };
        sim.world.set_block(tip, STONE, 0);
        use_on(&mut sim, bud, side);
        assert_eq!(sim.world.block(tip), STONE);
        assert_eq!(sim.inventory.held().unwrap().count, 2);
        sim.world.set_block(tip, AIR, 0);
        use_on(
            &mut sim,
            bud,
            if face == Direction::Up { side } else { face },
        );
        sim.scheduled_blocks();
        assert_eq!(sim.world.meta(bud), 8 | face as u8);
        assert_eq!(
            (sim.world.block(tip), sim.world.meta(tip)),
            (825, 16 | face as u8)
        );
        assert_eq!(sim.world.block(bud.offset(side)), AIR);
        use_on(&mut sim, tip, face);
        assert_eq!(sim.world.block(tip.offset(face)), AIR);
        assert_eq!(sim.inventory.held().unwrap().count, 1);
    }
    for (tool, yields_growth) in [
        (None, false),
        (Some(TOOL_SHOVEL_IRON), false),
        (Some(TOOL_PICKAXE_WOOD), true),
        (Some(16487), true),
        (Some(TOOL_PICKAXE_GOLD), true),
    ] {
        let (mut sim, pos) = fixture();
        sim.world.set_block(pos.offset(Direction::Down), STONE, 0);
        sim.world.set_block(pos, 825, 9);
        sim.world.set_block(pos.offset(Direction::Up), 825, 17);
        sim.inventory.slots[0] = tool.map(|id| ItemStack::new(id, 1));
        sim.player.grounded = true;
        mine(&mut sim, pos);
        sim.scheduled_blocks();
        assert_eq!(sim.world.block(pos.offset(Direction::Up)), AIR);
        let count: u16 = drops(&sim)
            .iter()
            .filter(|s| s.id == 825)
            .map(|s| s.count)
            .sum();
        assert_eq!(count, if yields_growth { 2 } else { 0 }, "{tool:?}");
    }
    // PROJ-02: tile-specific fire callbacks take priority over adjacent fire.
    for (id, result, adjacent) in [
        (BRAZIER, BRAZIER_LIT, AIR),
        (580, AIR, AIR),
        (ICE, FLUID_WATER_STILL, AIR),
        (STONE, STONE, FIRE),
        (820, 820, FIRE_SULFURIC),
    ] {
        let (mut sim, pos) = fixture();
        sim.world.set_block(pos, id, 0);
        sim.flaming_arrow_hit(RaycastHit {
            pos,
            face: Direction::Up,
            distance: 1.,
        });
        assert_eq!(sim.world.block(pos), result);
        assert_eq!(sim.world.block(pos.offset(Direction::Up)), adjacent);
    }
    // HAZ-05: standing on ash is safe until a step callback fires.
    for (distance, trigger) in [(0., false), (2., true)] {
        let (mut sim, pos) = fixture();
        sim.world.set_block(pos, EMBER, 0);
        sim.world.set_block(pos.offset(Direction::Up), 723, 0);
        sim.player.position = effects::center(pos) + DVec3::Y * 0.625;
        sim.player.walk_dist = distance;
        sim.step(InputFrame::default()).unwrap();
        assert_eq!(sim.world.block(pos) != EMBER, trigger);
        assert_eq!(sim.player.fire_ticks > 0, trigger);
    }
    {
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
    {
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
    {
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
    {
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
    {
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
fn signs_flags_beds_and_paint_colors() {
    // BLOCK-45: painting either half preserves hinge, open state and rotation.
    for top in [false, true] {
        let (mut sim, pos) = fixture();
        let other = pos.offset(Direction::Up);
        sim.world.set_block(pos, 590, 13);
        sim.world.set_block(other, 591, 13);
        let mut brush = ItemStack::new(PAINTBRUSH, 1);
        brush.set_brush_color(Some(14));
        sim.inventory.slots[0] = Some(brush);
        sim.player.crouched = true;
        use_on(&mut sim, if top { other } else { pos }, Direction::North);
        for (cell, id) in [(pos, 594), (other, 595)] {
            assert_eq!((sim.world.block(cell), sim.world.meta(cell)), (id, 29));
            assert!(!sim.paint_block(cell));
        }
        assert_eq!(sim.inventory.held().unwrap().meta, brush.meta + 1);
    }
    // BLOCK-46: paint a complete frame, preserving the source and axis bits.
    for (id, frame, axis) in [(830, OBSIDIAN, 0), (831, 820, 1)] {
        let (mut sim, pos) = fixture();
        let at = |a, b| BlockPos {
            x: pos.x + a * (1 - axis),
            y: pos.y + b,
            z: pos.z + a * axis,
        };
        for a in 0..4 {
            for b in 0..5 {
                if a == 0 || a == 3 || b == 0 || b == 4 {
                    sim.world.set_block(at(a, b), frame, 0);
                } else {
                    sim.world.set_block(
                        at(a, b),
                        id,
                        axis as u8 | if (a, b) == (1, 1) { 2 } else { 0 },
                    );
                }
            }
        }
        let mut brush = ItemStack::new(PAINTBRUSH, 1);
        brush.set_brush_color(Some(14));
        sim.inventory.slots[0] = Some(brush);
        use_on(&mut sim, at(2, 2), Direction::North);
        for a in 1..3 {
            for b in 1..4 {
                let cell = at(a, b);
                assert_eq!(
                    (sim.world.block(cell), sim.world.meta(cell)),
                    (id, 24 | axis as u8 | if (a, b) == (1, 1) { 2 } else { 0 })
                );
            }
        }
        assert!(!sim.paint_block(at(1, 1)));
        assert_eq!(sim.inventory.held().unwrap().meta, brush.meta + 1);
    }
    {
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
    {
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
    {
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
    {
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
    {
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
        let Some(bta_core::nbt::NbtTag::Compound(mut fields)) = sim.world.tile_tag(pos).cloned()
        else {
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
    {
        use bta_core::nbt::NbtTag as Tag;
        let (mut sim, pos) = fixture();
        sim.world.ensure_chunk(pos.chunk()).unwrap();
        sim.world.set_block(pos, 712, 0);
        let mut pixels = [0; 384];
        pixels[0..4].copy_from_slice(&[3, 1, 0, 2]);
        let colors = [Some(ItemStack::new(16486, 1)), None, None];
        sim.world.set_container(
            pos,
            Container::Flag {
                pixels,
                colors,
                flipped: false,
            },
        );
        let Some(Tag::Compound(mut tile)) = sim.world.tile_tag(pos).cloned() else {
            panic!("missing flag")
        };
        tile.insert("OwnerUUID_msb".into(), Tag::Long(13));
        tile.insert("OwnerUUID_lsb".into(), Tag::Long(17));
        sim.world.restore_tile(pos, Tag::Compound(tile));
        sim.inventory.slots[0] = Some(ItemStack::new(16387, 1));
        let mut events = Vec::new();
        for tick in 0..1800 {
            sim.mine(
                RaycastHit {
                    pos,
                    face: Direction::Up,
                    distance: 1.,
                },
                tick == 0,
                &mut events,
            );
            if sim.world.block(pos) == AIR {
                break;
            }
        }
        assert_eq!(sim.world.block(pos), AIR);
        let drops = sim
            .entities
            .render_states()
            .filter_map(|e| match e.kind {
                EntityKind::Dropped(stack) => Some(stack),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(drops.len(), 1);
        let stack = drops[0];
        assert_eq!(stack.id, 16526);
        let data = stack.data.get();
        let flag = data["FlagData"].as_compound().unwrap();
        assert!(!flag.contains_key("x"));
        assert_eq!(flag.get("OwnerUUID_msb"), Some(&Tag::Long(13)));
        let floor = pos.offset(Direction::Down);
        sim.world.set_block(floor, STONE, 0);
        sim.inventory.slots[0] = Some(stack);
        sim.place_held_block(
            RaycastHit {
                pos: floor,
                face: Direction::Up,
                distance: 1.,
            },
            stack,
            &mut events,
        );
        assert!(sim.screen.is_none());
        assert!(sim.inventory.held().is_none());
        let Some(Container::Flag {
            pixels: actual,
            colors: items,
            flipped,
        }) = sim.world.container(pos)
        else {
            panic!("missing placed flag")
        };
        assert_eq!(actual, pixels);
        assert_eq!(items, colors);
        assert!(!flipped);
        assert_eq!(
            sim.world.tile_tag(pos).unwrap().get_long("OwnerUUID_lsb"),
            Some(17)
        );
    }
    {
        let (mut sim, pos) = fixture();
        sim.world.set_block(pos, 712, 0);
        let colors = [Some(ItemStack::new(16486, 1)), None, None];
        sim.world.set_container(
            pos,
            Container::Flag {
                pixels: [0; 384],
                colors,
                flipped: true,
            },
        );
        let mut flag = ItemStack::new(16526, 1);
        flag.data = sim.flag_item_data(pos).unwrap();
        sim.inventory.slots[0] = Some(flag);
        sim.world.set_container(
            pos,
            Container::Flag {
                pixels: [2; 384],
                colors: [None; 3],
                flipped: false,
            },
        );
        let hit = RaycastHit {
            pos,
            face: Direction::North,
            distance: 2.,
        };
        let mut events = Vec::new();
        assert!(sim.use_block(hit, &mut events));
        assert_eq!(
            events.pop(),
            Some(SimEvent::StatusMessage {
                key: "messages.flag.copied"
            })
        );
        let copied = sim.inventory.held().unwrap();
        assert_eq!(copied.flag_contents(), (true, true));
        assert_eq!(copied.data.get()["FlagData"].get_byte("Flip"), Some(0));
        sim.world.set_container(
            pos,
            Container::Flag {
                pixels: [1; 384],
                colors: [None; 3],
                flipped: true,
            },
        );
        assert!(!sim.use_block(hit, &mut events));
        assert_eq!(
            events.pop(),
            Some(SimEvent::StatusMessage {
                key: "messages.flag.overwrite"
            })
        );
        assert_eq!(sim.inventory.held(), Some(copied));
    }
}

#[test]
fn specimens_jars_lanterns_and_decorations() {
    // FARM-02: a rejected flower stays in hand. Losing grass drops it.
    {
        let (mut sim, pos) = fixture();
        let below = pos.offset(Direction::Down);
        sim.world.blocks.palette.extend([FLOWER_YELLOW]);
        sim.inventory.slots[0] = Some(ItemStack::new(FLOWER_YELLOW, 1));
        sim.world.set_block(below, STONE, 0);
        use_on(&mut sim, below, Direction::Up);
        assert_eq!(sim.world.block(pos), AIR);
        assert!(sim.inventory.held().is_some());
        sim.world.set_block(below, GRASS, 0);
        use_on(&mut sim, below, Direction::Up);
        assert_eq!(
            (sim.world.block(pos), sim.world.meta(pos)),
            (FLOWER_YELLOW, 128)
        );
        sim.world.set_block(below, STONE, 0);
        sim.react_to_changes(0);
        assert_eq!(sim.world.block(pos), AIR);
        assert_eq!(drops(&sim), [ItemStack::new(FLOWER_YELLOW, 1)]);
    }
    // FARM-12: both player clicks and activators harvest, only players hear pickup.
    for (id, meta, drop) in [
        (LEAVES_CHERRY_FLOWERING, 17, ItemStack::new(FOOD_CHERRY, 2)),
        (LEAVES_CACAO, 65, ItemStack::with_meta(DYE, 2, 3)),
    ] {
        for action in 0..3 {
            let (mut sim, pos) = fixture();
            sim.world.set_block(pos, id, meta);
            sim.inventory.slots[0] = None;
            sim.drop_rng = bta_core::rng::JavaRandom::new(0);
            match action {
                0 => use_on(&mut sim, pos, Direction::Up),
                1 => sim.mine(
                    RaycastHit {
                        pos,
                        face: Direction::Up,
                        distance: 2.,
                    },
                    true,
                    &mut Vec::new(),
                ),
                _ => {
                    let source = pos.offset(Direction::West);
                    sim.world
                        .set_block(source, ACTIVATOR, Direction::East as u8);
                    sim.fire_activator(source);
                }
            }
            assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (id, 1));
            assert_eq!(drops(&sim), [drop]);
            assert_eq!(
                sim.interaction_sounds().contains(&(pos, "item.pickup")),
                action != 2
            );
        }
    }
    {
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
    {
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
    {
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
    {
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
    {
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
    {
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
    {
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
    {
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
    {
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
fn mud_pumice_sponge_brazier_and_gold_mesh() {
    // BLOCK-59: only placing the sponge runs absorption.
    for water in [FLUID_WATER_FLOWING, FLUID_WATER_STILL] {
        let (mut sim, pos) = fixture();
        sim.world.set_block(pos, 230, 0);
        sim.react_to_changes(0);
        for side in Direction::ALL {
            sim.world.set_block(pos.offset(side), water, 0);
            sim.react_to_changes(0);
            assert_eq!(sim.world.block(pos), 230);
        }
        sim.world.set_block(pos, AIR, 0);
        sim.react_to_changes(0);
        sim.world.set_block(pos, 230, 0);
        sim.react_to_changes(0);
        assert_eq!(sim.world.block(pos), SPONGE_WET);
    }
    {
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
    {
        for world_type in [
            WorldType::Empty,
            WorldType::OverworldHell,
            WorldType::Nether,
            WorldType::NetherSkyblock,
            WorldType::NetherBeta173,
        ] {
            for distance in [0, 1, 2] {
                let (mut sim, pos) = fixture();
                sim.world.generator.world_type = world_type;
                let dries = world_type != WorldType::Empty || distance == 1;
                if distance != 0 {
                    sim.world.set_block(
                        BlockPos {
                            x: pos.x + distance,
                            ..pos
                        },
                        801,
                        0,
                    );
                }
                sim.world.set_block(pos, SPONGE_WET, 0);
                let mut expected = sim.drop_rng.clone();
                sim.neighborhood_fluids(pos, false);
                assert_eq!(sim.world.block(pos), if dries { 230 } else { SPONGE_WET });
                if dries {
                    let pitch = 2.6 + (expected.next_float() - expected.next_float()) * 0.8;
                    let sound = sim.entities.sounds.last().unwrap();
                    assert_eq!(
                        (sound.key, sound.volume, sound.pitch),
                        ("random.fizz", 0.5, pitch)
                    );
                    assert_eq!(
                        sim.particles
                            .iter()
                            .filter(|p| p.kind == ParticleKind::LargeSmoke)
                            .count(),
                        8
                    );
                }
                assert_eq!(sim.drop_rng.next_int(), expected.next_int());
            }
        }
        let (mut sim, pos) = fixture();
        sim.world.set_block(pos, SPONGE_WET, 0);
        sim.react_to_changes(0);
        sim.world.set_block(pos.offset(Direction::East), 801, 0);
        sim.react_to_changes(0);
        assert_eq!(sim.world.block(pos), SPONGE_WET);
    }
    {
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
    {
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
    {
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
    {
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
    {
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
    {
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
}

#[test]
fn layers_moss_ladders_ropes_doors_and_gates() {
    // PLACE-07: neither attachment can hang from the clicked ceiling.
    for (id, side, meta) in [
        (TORCH_COAL, Direction::Down, 5),
        (LADDER, Direction::South, 2),
    ] {
        let (mut sim, pos) = fixture();
        let ceiling = pos.offset(Direction::Up);
        sim.world.set_block(ceiling, STONE, 0);
        sim.world.set_block(pos.offset(side), STONE, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(id, 1));
        use_on(&mut sim, ceiling, Direction::Down);
        assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (id, meta));
        assert!(sim.inventory.held().is_none());
    }
    // BLOCK-22: dust loses support when an upper slab becomes a lower slab.
    {
        let (mut sim, pos) = fixture();
        let floor = pos.offset(Direction::Down);
        sim.world.set_block(floor, 140, 2);
        sim.world.set_block(pos, REDSTONE_WIRE, 0);
        sim.react_to_changes(0);
        assert_eq!(sim.world.block(pos), REDSTONE_WIRE);
        sim.world.set_block(floor, 140, 0);
        sim.react_to_changes(0);
        assert_eq!(sim.world.block(pos), AIR);
        assert!(!sim.can_place_at(pos, REDSTONE_WIRE, Direction::Up));
    }
    {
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
    {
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
    {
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
    {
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

        // Moss takes priority over the generic GROWS_FLOWERS dye handler.
        sim.inventory.slots[0] = Some(ItemStack::with_meta(DYE, 10, 15));
        for (base, moss) in [
            (STONE, 240),
            (BASALT, 241),
            (LIMESTONE, 242),
            (GRANITE, 243),
            (10, 11),
            (12, 16),
            (13, 17),
            (14, 18),
            (121, 122),
            (LOG_OAK, 285),
        ] {
            sim.world.set_block(target, base, 0);
            use_on(&mut sim, pos, Direction::Up);
            assert_eq!(sim.world.block(target), moss);
            assert_eq!(sim.world.block(pos.offset(Direction::Up)), AIR);
        }
        assert_eq!(sim.inventory.held(), None);
        sim.world.set_block(target, STONE, 0);
        sim.world.set_block(light, TORCH_COAL, 5);
        assert!(!sim.bonemeal_moss(pos));
        assert_eq!(sim.world.block(target), STONE);
    }
    {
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
    {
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
    {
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
    // Activation checks support even when the other half is missing.
    {
        let (mut sim, pos) = fixture();
        let upper = pos.offset(Direction::Up);
        sim.world.set_block(pos, 594, 0x68);
        use_on(&mut sim, pos, Direction::Up);
        assert_eq!(sim.world.block(pos), AIR);
        assert_eq!(drops(&sim), [ItemStack::with_meta(16532, 1, 9)]);

        sim.world.set_block(pos.offset(Direction::Down), STONE, 0);
        sim.world.set_block(pos, 590, 0);
        use_on(&mut sim, pos, Direction::Up);
        assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (590, 4));
        sim.world.set_block(upper, 591, 4);
        use_on(&mut sim, upper, Direction::Up);
        assert_eq!((sim.world.meta(pos), sim.world.meta(upper)), (0, 0));
        sim.world.set_block(pos.offset(Direction::Down), AIR, 0);
        use_on(&mut sim, upper, Direction::Up);
        assert_eq!((sim.world.block(pos), sim.world.block(upper)), (AIR, AIR));
    }
    {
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
    {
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
}

#[test]
fn switches_rails_conduits_and_junctions() {
    // A switch reaches through its mounting cell, even when that cell is air.
    for (id, meta, face) in [
        (LEVER_COBBLE_STONE, 1, Direction::West),
        (LEVER_COBBLE_STONE, 24, Direction::Up),
        (470, 6, Direction::Down),
        (472, 0xa5, Direction::Up),
        (1129, 4, Direction::South),
    ] {
        let (mut sim, p) = fixture();
        let mount = p.offset(face);
        let target = mount.offset(face);
        let outside = p.offset(face.opposite()).offset(face.opposite());
        sim.world.set_block(p, id, meta);
        for q in [target, outside] {
            sim.world.set_block(q, LEVER_COBBLE_STONE, 1);
        }
        sim.world.take_changes();
        use_on(&mut sim, p, Direction::Up);
        let bit = if id == LEVER_COBBLE_STONE { 16 } else { 8 };
        assert_eq!(sim.world.meta(p), meta ^ bit);
        assert_eq!(sim.world.block(target), AIR, "{id} facing {face:?}");
        assert_eq!(sim.world.block(p), id);
        assert_eq!(sim.world.block(outside), LEVER_COBBLE_STONE);
        assert_eq!(drops(&sim).len(), 1);
    }
    // Release, powered removal and repeater output use the same reach.
    for (id, meta, face) in [
        (470, 14, Direction::Down),
        (492, 1, Direction::Down),
        (542, 8, Direction::Down),
        (REPEATER_IDLE, 0, Direction::North),
        (LEVER_COBBLE_STONE, 18, Direction::East),
        (LEVER_COBBLE_STONE, 2, Direction::East),
    ] {
        let (mut sim, p) = fixture();
        let target = p.offset(face).offset(face);
        sim.world.set_block(p, id, meta);
        sim.world.set_block(target, TORCH_COAL, 5);
        sim.world.take_changes();
        match id {
            LEVER_COBBLE_STONE => {
                sim.world.set_block(p, AIR, 0);
            }
            470 => {
                sim.button_releases.insert(p, sim.ticks);
                sim.scheduled_blocks();
            }
            _ => sim.scheduled_update(p, id, &mut Vec::new()),
        }
        sim.react_to_changes(sim.ticks);
        let idle_removal = id == LEVER_COBBLE_STONE && meta == 2;
        assert_eq!(sim.world.block(target) == AIR, !idle_removal, "{id}:{meta}");
        assert_eq!(drops(&sim).len(), usize::from(!idle_removal));
    }
    for id in [
        REDSTONE_TORCH_ACTIVE,
        crate::redstone::PUMPKIN_REDSTONE,
        REDSTONE_WIRE,
    ] {
        let (mut sim, p) = fixture();
        let east = p.offset(Direction::East);
        sim.world.set_block(p.offset(Direction::Down), STONE, 0);
        let diagonal = east.offset(Direction::Up);
        let axial = east.offset(Direction::East);
        for q in [diagonal, axial] {
            sim.world.set_block(q, TORCH_COAL, 5);
        }
        sim.world.take_changes();
        sim.world
            .set_block(p, id, if id == REDSTONE_WIRE { 0 } else { 5 });
        sim.react_to_changes(sim.ticks);
        assert_eq!(sim.world.block(diagonal), AIR);
        assert_eq!(sim.world.block(axial) == AIR, id != REDSTONE_WIRE);
        assert_eq!(drops(&sim).len(), 1 + usize::from(id != REDSTONE_WIRE));
    }
    // Each click notifies the wire and its lamp before the next world tick.
    for (off, on) in [(850, 851), (853, 852)] {
        let (mut sim, lever) = fixture();
        let wire = lever.offset(Direction::North);
        let lamp = wire.offset(Direction::North);
        for pos in [lever, wire] {
            sim.world.set_block(pos.offset(Direction::Down), STONE, 0);
        }
        sim.world.set_block(lever, LEVER_COBBLE_STONE, 6);
        sim.world.set_block(wire, REDSTONE_WIRE, 0);
        sim.world.set_block(lamp, off, 9);
        for (power, id) in [(15, on), (0, off)] {
            use_on(&mut sim, lever, Direction::Up);
            assert_eq!(sim.world.meta(wire) & 15, power);
            assert_eq!((sim.world.block(lamp), sim.world.meta(lamp)), (id, 9));
        }
    }
    // RAIL-01/02: isolated placement, three-way switching and lost support.
    {
        use Direction::*;
        let (mut sim, p) = fixture();
        for d in [North, East, South, West] {
            sim.world.set_block(p.offset(d).offset(Down), STONE, 0);
        }
        sim.world.set_block(p.offset(Down), STONE, 0);
        sim.world.set_block(p, 540, 0);
        redstone::place_track(&mut sim.world, p);
        assert_eq!(sim.world.meta(p), 1);
        for d in [North, East, South] {
            sim.world.set_block(p.offset(d), 540, 0);
        }
        for (lever, shape) in [(5, 6), (21, 9), (5, 6)] {
            sim.world
                .set_block(p.offset(West), LEVER_COBBLE_STONE, lever);
            sim.check_block_support(p, LEVER_COBBLE_STONE);
            assert_eq!(sim.world.meta(p), shape);
        }
        for (slope, flat) in [(2, 1), (3, 1), (4, 0), (5, 0)] {
            sim.world.set_block(p, 540, slope);
            sim.check_block_support(p, STONE);
            assert_eq!(sim.world.meta(p), flat);
        }
        // RAIL-02: flattening writes the bare direction, clearing the detector bit.
        sim.world.set_block(p, 542, 10);
        sim.check_block_support(p, STONE);
        assert_eq!(sim.world.meta(p), 1);
        sim.world.set_block(p, 540, 1);
        sim.world.set_block(p.offset(Down), AIR, 0);
        sim.check_block_support(p, STONE);
        assert_eq!(sim.world.block(p), AIR);
        assert_eq!(drops(&sim)[0].id, 540);
    }
    // RED-10: a cart grazing the outside eighth must not trip the detector.
    for (offset, expected) in [(0.90, 1), (0.85, 9)] {
        let (mut sim, p) = fixture();
        sim.world.set_block(p, 542, 1);
        sim.entities.spawn_extended(
            entities::WorldEntityKind::Minecart,
            effects::center(p) + DVec3::X * offset,
            DVec3::ZERO,
        );
        sim.check_detector(p, 1, 0);
        assert_eq!(sim.world.meta(p), expected);
    }

    // BLOCK-19: a closed conduit does not relay a powered torch below it.
    {
        let (mut sim, pos) = fixture();
        sim.world
            .set_block(pos.offset(Direction::Down), REDSTONE_TORCH_ACTIVE, 5);
        for (id, powered) in [(STONE, true), (redstone::CONDUIT, false)] {
            sim.world.set_block(pos, id, 0);
            assert_eq!(
                redstone::signal(&sim.world, pos, Direction::West, true),
                powered
            );
        }
    }
    // BLOCK-41/44/47: try block use first, then fall through from a pressed button.
    {
        let (mut sim, pos) = fixture();
        sim.player.crouched = true;
        sim.inventory.slots[0] = None;
        sim.world.set_block(pos, LEVER_COBBLE_STONE, 1);
        use_on(&mut sim, pos, Direction::Up);
        assert_eq!(sim.world.meta(pos), 17);
        sim.player.crouched = false;
        let mut brush = ItemStack::new(PAINTBRUSH, 1);
        brush.set_brush_color(Some(14));
        sim.inventory.slots[0] = Some(brush);
        for (id, meta, expected) in [(90, 0, 4), (570, 0, 4), (471, 6, 14)] {
            sim.world.set_block(pos, id, meta);
            use_on(&mut sim, pos, Direction::Up);
            assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (id, expected));
            assert_eq!(sim.inventory.held(), Some(brush));
        }
        sim.inventory.slots[0] = Some(ItemStack::new(STONE, 1));
        use_on(&mut sim, pos, Direction::Up);
        assert_eq!(sim.world.block(pos.offset(Direction::Up)), STONE);
    }
    // BLOCK-38: BlockLogicLamp.invertLamp preserves dye metadata.
    for (id, powered, next) in [
        (850, false, 853),
        (850, true, 852),
        (851, false, 852),
        (852, false, 850),
        (852, true, 851),
        (853, false, 850),
    ] {
        let (mut sim, pos) = fixture();
        if powered {
            sim.world.set_block(pos.offset(Direction::West), 434, 0);
        }
        sim.inventory.slots[0] = None;
        sim.world.set_block(pos, id, 13);
        use_on(&mut sim, pos, Direction::North);
        assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (next, 13));
    }
    {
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
    {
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
    {
        let (mut sim, mut p) = fixture();
        p.x = 2;
        for x in 1..=11 {
            let q = BlockPos { x, ..p };
            sim.world.set_block(q.offset(Direction::Down), STONE, 0);
            if x > 1 {
                sim.world.set_block(q, 541, 1);
            }
        }
        // RAIL-05: power cannot traverse an inactive intermediate rail.
        let source = p.offset(Direction::West);
        sim.world.set_block(source, LEVER_COBBLE_STONE, 21);
        sim.world.set_block(p, 541, 9);
        let bridge = p.offset(Direction::East);
        let far = bridge.offset(Direction::East);
        assert!(!redstone::rail_powered(&sim.world, far));
        sim.world.set_block(bridge, 541, 9);
        assert!(redstone::rail_powered(&sim.world, far));
        sim.world.set_block(p, 541, 1);
        sim.world.set_block(bridge, 541, 1);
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
    {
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
    {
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
        // rideTick checks the sneak state set by the preceding Player.tick.
        assert_eq!(sim.mounted_entity(), Some(cart));
        let events = sim.step(Default::default()).unwrap();
        assert!(events.contains(&SimEvent::CartEjected));
        assert_eq!(sim.mounted_entity(), None);
        assert_eq!(
            sim.player.position,
            effects::center(p) - DVec3::new(1., 0.5, 0.)
        );
        sim.entities = entities::Entities::default();
        // The ejection tick above also advances the detector's scheduled check.
        for _ in 0..15 {
            sim.step(Default::default()).unwrap();
        }
        assert_eq!(sim.world.meta(p), 9);
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.world.meta(p), 1);
    }
    {
        use crate::redstone::CONDUIT;
        for (mode, expected, below) in [
            (0, 0, 0),
            (1, 4, 0),
            (2, 7, 0),
            (3, 5, 0),
            (4, 5, 0),
            (5, 4, 32),
        ] {
            let (mut sim, pos) = fixture();
            let floor = pos.offset(Direction::Down);
            sim.world.set_block(
                floor,
                match mode {
                    0 => STONE,
                    5 => CONDUIT,
                    _ => NOTE_BLOCK,
                },
                0,
            );
            if (2..=4).contains(&mode) {
                sim.world
                    .set_block(pos.offset(Direction::East), NOTE_BLOCK, 0);
            }
            if mode == 3 || mode == 4 {
                sim.world.set_block(
                    pos.offset(Direction::South),
                    if mode == 3 { NOTE_BLOCK } else { REDSTONE_WIRE },
                    0,
                );
            }
            let stack = ItemStack::new(CONDUIT, 2);
            sim.inventory.slots[0] = Some(stack);
            sim.player.position = DVec3::new(8.5, 14., 5.5);
            sim.player.yaw = 0.;
            sim.player.pitch = 0.;
            sim.player.crouched = mode == 5;
            sim.place_held_block(
                RaycastHit {
                    pos: floor,
                    face: Direction::Up,
                    distance: 3.,
                },
                stack,
                &mut Vec::new(),
            );
            assert_eq!(sim.world.block(pos), CONDUIT, "mode {mode}");
            assert_eq!(
                (sim.world.meta(pos), sim.world.meta(floor)),
                (expected, below),
                "mode {mode}"
            );
        }
    }
    {
        let (mut sim, pos) = fixture();
        sim.world.set_block(pos, crate::redstone::CONDUIT, 0);
        sim.inventory.slots[0] = None;
        for (sneak, expected, handled) in [
            (true, 240, true),
            (false, 240, false),
            (true, 0, true),
            (false, 32, true),
            (false, 0, true),
        ] {
            sim.player.crouched = sneak;
            let mut events = Vec::new();
            assert_eq!(
                sim.use_block(
                    RaycastHit {
                        pos,
                        face: Direction::Up,
                        distance: 2.
                    },
                    &mut events
                ),
                handled
            );
            assert_eq!(sim.world.meta(pos), expected);
            assert_eq!(
                events.len(),
                if !handled {
                    0
                } else if expected == 240 {
                    3
                } else {
                    2
                }
            );
        }
    }
    {
        let (mut sim, p) = fixture();
        let south = p.offset(Direction::South);
        for q in [
            p,
            p.offset(Direction::West),
            p.offset(Direction::East),
            south,
        ] {
            sim.world.set_block(q.offset(Direction::Down), STONE, 0);
            sim.world.set_block(q, 540, 1);
        }
        sim.world.set_block(south, 540, 0);
        sim.react_to_changes(0);
        assert_eq!(sim.world.meta(p), 1);
        sim.world.set_block(p.offset(Direction::Down), 434, 0);
        sim.react_to_changes(1);
        assert_eq!(sim.world.meta(p), 7);
        sim.world.set_block(p.offset(Direction::Down), STONE, 0);
        sim.world.set_block(south, 542, 0);
        sim.react_to_changes(2);
        assert_eq!(sim.world.meta(p), 6);
    }
}

// HAZ-10: contact sets the timer without dealing immediate damage.
#[test]
fn block_hazards_spawners_and_machine_breaks() {
    // BLOCK-51: onPlacedOnSide clears the tile constructor's default pig.
    {
        let (mut sim, floor) = fixture();
        sim.world.blocks.palette.extend([MOB_SPAWNER]);
        sim.world.set_block(floor, STONE, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(MOB_SPAWNER, 1));
        use_on(&mut sim, floor, Direction::Up);
        assert_eq!(
            sim.world.container(floor.offset(Direction::Up)),
            Some(Container::MobSpawner {
                entity_id: "none".into(),
                delay: 20
            })
        );
        let pos = floor.offset(Direction::Up);
        use_on(&mut sim, pos, Direction::North);
        assert_eq!(sim.take_item_editor(), None);
        sim.player.set_creative(true);
        use_on(&mut sim, pos, Direction::North);
        assert_eq!(sim.take_item_editor(), Some(ItemEditor::Spawner { pos }));
        sim.set_spawner_mob(pos, "minecraft:cow".into());
        assert_eq!(
            sim.world.container(pos),
            Some(Container::MobSpawner {
                entity_id: "minecraft:cow".into(),
                delay: 20
            })
        );
    }
    {
        let (mut sim, pos) = fixture();
        sim.world.ensure_chunk(pos.chunk()).unwrap();
        sim.player.position = effects::center(pos);
        sim.entities.spawn(
            EntityKind::Passive(crate::entities::MobKind::Pig),
            sim.player.position,
            DVec3::ZERO,
        );
        for (block, fire) in [(AIR, 0), (1060, 100)] {
            sim.world.set_block(pos, block, 0);
            sim.player.tick(&sim.world, &InputFrame::default());
            sim.entity_block_contacts();
            assert_eq!(sim.player.health, 20);
            assert_eq!(sim.player.fire_ticks, fire);
            assert!(
                sim.entities
                    .records(None)
                    .values()
                    .flatten()
                    .any(|tag| tag.get_short("Fire") == Some(fire as i16))
            );
        }
    }
    {
        let (mut sim, pos) = fixture();
        sim.world.ensure_chunk(pos.chunk()).unwrap();
        sim.player.position = effects::center(pos) - DVec3::Y * 0.5;
        assert!(sim.world.set_block(
            BlockPos {
                y: pos.y + 1,
                ..pos
            },
            FLUID_LAVA_STILL,
            0
        ));
        sim.player.tick(&sim.world, &InputFrame::default());
        assert_eq!(sim.player.health, 16);
        assert!(sim.player.fire_ticks > 0);
    }
    {
        for (id, hp, timer, sulfuric) in [
            (MAGMA, 19, 300, false),
            (BRIMTHAW, 19, 300, true),
            (BOULDER_MAGMATIC, 20, 100, false),
            (BOULDER_SULFURIC, 20, 100, true),
        ] {
            let (mut sim, p) = fixture();
            sim.world.ensure_chunk(p.chunk()).unwrap();
            sim.world.set_block(p, id, 0);
            for (height, contact) in [(0.875, true), (1., false)] {
                let position = effects::center(p) + DVec3::Y * (height - 0.5);
                sim.player = crate::Player::new(position);
                sim.player.grounded = true;
                sim.player.tick(&sim.world, &InputFrame::default());
                assert_eq!(
                    sim.player.health,
                    if contact { hp } else { 20 },
                    "id {id} y {height}"
                );
                assert_eq!(
                    sim.player.fire_ticks,
                    if contact { timer } else { 0 },
                    "id {id} y {height}"
                );
                assert_eq!(sim.player.uses_sulfuric_fire_overlay(), contact && sulfuric);
            }
            if matches!(id, MAGMA | BRIMTHAW) {
                sim.entities.spawn(
                    EntityKind::Dropped(ItemStack::new(STONE, 1)),
                    effects::center(p) + DVec3::Y * 0.5,
                    DVec3::ZERO,
                );
                for _ in 0..12 {
                    sim.entities
                        .tick(&sim.world, DVec3::ZERO, &mut sim.inventory, &sim.registry);
                }
                assert_eq!(sim.entities.loaded_count(), 1);
            }
        }
    }
    {
        for (mob, expected) in [
            (
                "minecraft:skeleton",
                vec![
                    16390, 16390, 16480, 16480, 16390, 16480, 16390, 16480, 16480, 16390,
                ],
            ),
            ("minecraft:zombie", vec![16504; 10]),
            ("minecraft:zombie_armored", vec![16503; 10]),
            ("minecraft:spider", vec![16415; 10]),
            ("minecraft:snowman", vec![16460; 10]),
            ("minecraft:pig", vec![]),
            ("none", vec![]),
        ] {
            let (mut sim, pos) = fixture();
            sim.world.ensure_chunk(pos.chunk()).unwrap();
            sim.world.set_block(pos, MOB_SPAWNER, 0);
            sim.world.set_container(
                pos,
                Container::MobSpawner {
                    entity_id: mob.into(),
                    delay: 20,
                },
            );
            sim.drop_rng = bta_core::rng::JavaRandom::new(0);
            sim.world.set_block(pos, MOB_SPAWNER, 1);
            sim.react_to_changes(0);
            assert_eq!(sim.entities.loaded_count(), 0);
            sim.world.set_block(pos, AIR, 0);
            sim.react_to_changes(0);
            sim.react_to_changes(0);
            let drops = sim
                .entities
                .render_states()
                .filter_map(|e| match e.kind {
                    EntityKind::Dropped(stack) => {
                        assert_eq!(stack.count, 1);
                        Some(stack.id)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(drops, expected, "{mob}");
            for (tool, block) in [(16385, None), (16413, Some(641))] {
                let drops = inventory::mined_drops(
                    &sim.registry,
                    MOB_SPAWNER,
                    0,
                    Some(ItemStack::new(tool, 1)),
                    &mut sim.drop_rng,
                );
                assert_eq!(drops[0].map(|item| item.id), block);
            }
        }
    }
    {
        for block in [
            FURNACE_STONE_IDLE,
            FURNACE_BLAST_IDLE,
            TROMMEL_IDLE,
            DISPENSER,
            CHEST_PLANKS_OAK,
            ACTIVATOR,
        ] {
            for charges in 1..=3 {
                let (mut sim, pos) = fixture();
                sim.player.set_creative(true);
                sim.world.set_block(pos, block, 2);
                let mut tile = sim.world.container(pos).unwrap();
                let full = ItemStack::new(BUCKET_STEEL, 1)
                    .filled_bucket("minecraft:lava", charges)
                    .unwrap();
                *tile.slot_mut(0, true).unwrap() = Some(full);
                sim.world.set_container(pos, tile);
                mine(&mut sim, pos);
                let expected = if matches!(block, CHEST_PLANKS_OAK | ACTIVATOR) {
                    full
                } else {
                    ItemStack::new(BUCKET_STEEL, 1)
                };
                assert_eq!(drops(&sim), [expected], "block {block} charges {charges}");
            }
        }
    }
}

#[test]
fn pistons_statues_and_placement_modes() {
    // All 8.0.1 slab and stair families can be mounted upside down.
    // Harvesting strips the orientation, retaining painted oak's high nibble.
    {
        let (mut sim, pos) = fixture();
        let ceiling = pos.offset(Direction::Up);
        sim.world.set_block(ceiling, STONE, 0);
        for id in 140..=1091 {
            let (mask, upper) = match id {
                140..=159 | 805..=807 | 998..=1009 | 1035..=1037 | 1071 | 1087 | 1090 => (3, 2),
                160..=177 | 808..=809 | 1038..=1039 | 1048..=1055 | 1088 | 1091 => (8, 8),
                _ => continue,
            };
            sim.world.blocks.palette.push(id);
            sim.world.set_block(pos, AIR, 0);
            let color = if matches!(id, 154 | 171) { 0xa0 } else { 0 };
            let stack = ItemStack::with_meta(id, 1, color);
            sim.inventory.slots[0] = Some(stack);
            use_on(&mut sim, ceiling, Direction::Down);
            assert_eq!(sim.world.block(pos), id);
            let meta = sim.world.meta(pos);
            assert_eq!(meta & mask, upper, "block {id}");
            assert_eq!(
                crate::inventory::harvest_drop(
                    &sim.registry,
                    id,
                    meta,
                    Some(ItemStack::new(TOOL_PICKAXE_IRON, 1)),
                    &mut sim.drop_rng
                ),
                Some(stack)
            );
        }
    }
    // ItemBed stores the opposite heading's legacy index. Rotatable machines
    // store the opposite heading's Direction.id instead.
    for (yaw, heading, bed, front) in [
        (0., Direction::South, 0, 2),
        (90., Direction::West, 1, 5),
        (180., Direction::North, 2, 3),
        (270., Direction::East, 3, 4),
    ] {
        let (mut sim, base) = fixture();
        sim.world.blocks.palette.extend([610, 660, 662, 670, 561]);
        sim.world.ensure_chunk(base.chunk()).unwrap();
        sim.player.yaw = yaw;
        sim.player.pitch = 0.;
        sim.player.position = DVec3::new(4.5, 15., 4.5);
        let pos = base.offset(Direction::Up);
        let head = pos.offset(heading);
        sim.world.set_block(base, STONE, 0);
        sim.world.set_block(base.offset(heading), STONE, 0);
        let hit = RaycastHit {
            pos: base,
            face: Direction::Up,
            distance: 1.,
        };
        for item_id in [660, 662, 670, 561, 16483] {
            sim.world.set_block(pos, AIR, 0);
            let item = ItemStack::new(item_id, 1);
            sim.inventory.slots[0] = Some(item);
            sim.place_held_block(hit, item, &mut Vec::new());
            let expected = if item_id == 16483 {
                (610, bed)
            } else {
                (item_id, front)
            };
            let check = |world: &World| {
                assert_eq!((world.block(pos), world.meta(pos)), expected, "yaw {yaw}");
                if item_id == 16483 {
                    assert_eq!((world.block(head), world.meta(head)), (610, bed | 8));
                }
            };
            check(&sim.world);
            let mut reopened = World::new(555, WorldType::Flat);
            reopened.insert_chunk(sim.world.chunk_data(base.chunk()).unwrap(), false);
            check(&reopened);
        }
    }
    // BLOCK-42/43: target both body halves, swap the display, then break either half.
    for break_top in [false, true] {
        let (mut sim, base) = fixture();
        let top = base.offset(Direction::Up);
        sim.world.set_block(base, 1010, 0);
        sim.world.set_block(top, 1011, 0);
        sim.inventory.slots = [None; 36];
        for (slot, (pos, face)) in [
            (top, Direction::Up),
            (top, Direction::Down),
            (base, Direction::Up),
            (base, Direction::Down),
        ]
        .into_iter()
        .enumerate()
        {
            let stack = ItemStack::new(16426 + slot as u16, 1);
            sim.inventory.slots[0] = Some(stack);
            use_on(&mut sim, pos, face);
            assert!(sim.inventory.held().is_none());
            let Some(Container::Statue { armor, .. }) = sim.world.container(base) else {
                panic!()
            };
            assert_eq!(armor[slot], Some(stack));
        }
        sim.inventory.slots[0] = Some(ItemStack::new(STONE, 2));
        use_on(&mut sim, base, Direction::North);
        assert_eq!(sim.inventory.held(), Some(ItemStack::new(STONE, 1)));
        sim.inventory.slots[0] = Some(ItemStack::new(DIRT, 1));
        use_on(&mut sim, top, Direction::North);
        assert_eq!(sim.inventory.slots[1], Some(ItemStack::new(STONE, 1)));
        assert!(sim.inventory.held().is_none());
        sim.player.crouched = true;
        for n in 1..=9 {
            use_on(&mut sim, top, Direction::North);
            let Some(Container::Statue { pose, .. }) = sim.world.container(base) else {
                panic!()
            };
            assert_eq!(pose, n % 9);
        }
        sim.player.crouched = false;
        sim.player.set_creative(true);
        mine(&mut sim, if break_top { top } else { base });
        assert_eq!((sim.world.block(base), sim.world.block(top)), (AIR, AIR));
        assert_eq!(
            drops(&sim).iter().map(|s| s.id).collect::<Vec<_>>(),
            [16426, 16427, 16428, 16429, DIRT]
        );
    }
    // PLACE-13/14: accumulate in the second cell only if the full cube is clear.
    for blocked in [false, true] {
        use crate::entities::{MobSpecies, WorldEntityKind};
        let (mut sim, base) = fixture();
        let dest = base.offset(Direction::East);
        sim.world.set_block(base, STONE, 0);
        sim.world.set_block(dest, SLAB_COBBLE_STONE, 0);
        if blocked {
            sim.entities.spawn_extended(
                WorldEntityKind::Mob(MobSpecies::Cow),
                effects::center(dest),
                DVec3::ZERO,
            );
        }
        let item = ItemStack::new(SLAB_COBBLE_STONE, 1);
        sim.inventory.slots[0] = Some(item);
        let hit = RaycastHit {
            pos: base,
            face: Direction::East,
            distance: 0.,
        };
        sim.place_held_block_at(hit, item, 0.75, &mut Vec::new());
        assert_eq!(sim.world.meta(dest), u8::from(!blocked));
        assert_eq!(sim.inventory.held(), blocked.then_some(item));
    }
    {
        let (mut sim, base) = fixture();
        sim.world
            .blocks
            .palette
            .extend([524, redstone::MATCHER, 160, 570]);
        sim.world.ensure_chunk(base.chunk()).unwrap();
        sim.world.set_block(base, STONE, 0);
        let dest = base.offset(Direction::East);
        sim.player.position = DVec3::new(8.5, 14.75 - 1.62, 5.5);
        let hit = RaycastHit {
            pos: base,
            face: Direction::East,
            distance: 0.,
        };
        // East face, upper half. Lock captures yaw and pitch before looking up.
        for (id, expected) in [
            (DISPENSER, [2, 2, 4, 2]),
            (520, [130, 130, 132, 130]),
            (524, [146, 146, 148, 146]),
            (redstone::MATCHER, [1, 1, 2, 1]),
            (SLAB_COBBLE_STONE, [2, 0, 2, 0]),
            (160, [10, 2, 9, 2]),
            (570, [11, 0, 11, 0]),
        ] {
            for (index, mode) in [
                PlacementMode::Default,
                PlacementMode::Facing,
                PlacementMode::Side,
                PlacementMode::Side,
            ]
            .into_iter()
            .enumerate()
            {
                sim.placement_mode = mode;
                sim.placement_rotation = (index == 3).then_some([0., 0.]);
                sim.player.yaw = if index == 3 { 90. } else { 0. };
                sim.player.pitch = if index == 3 { -60. } else { 0. };
                sim.world.set_block(dest, AIR, 0);
                let item = ItemStack::new(id, 1);
                sim.inventory.slots[0] = Some(item);
                sim.place_held_block(hit, item, &mut Vec::new());
                assert_eq!(
                    (sim.world.block(dest), sim.world.meta(dest)),
                    (id, expected[index]),
                    "block {id}, case {index}"
                );
            }
        }
    }
    {
        let (mut sim, floor) = fixture();
        sim.world.set_block(floor, STONE, 0);
        let base = floor.offset(Direction::Up);
        let top = base.offset(Direction::Up);
        sim.player.yaw = 33.;
        for (item, id) in [(16543, 1010), (16574, 1081)] {
            sim.world.blocks.palette.extend([id, id + 1]);
            sim.placement_rotation = None;
            sim.inventory.slots[0] = Some(ItemStack::new(item, 2));
            sim.world.set_block(top, STONE, 0);
            use_on(&mut sim, floor, Direction::Up);
            assert_eq!(sim.world.block(base), AIR);
            sim.world.set_block(top, AIR, 0);
            use_on(&mut sim, floor, Direction::Up);
            assert_eq!((sim.world.block(base), sim.world.block(top)), (id, id + 1));
            assert_eq!((sim.world.meta(base), sim.world.meta(top)), (9, 9));
            sim.world.set_block(top, AIR, 0);
            assert_eq!(sim.world.block(base), AIR);
            sim.placement_rotation = Some([33., 0.]);
            use_on(&mut sim, floor, Direction::Up);
            assert_eq!((sim.world.meta(base), sim.world.meta(top)), (8, 8));
            sim.world.set_block(base, AIR, 0);
            assert_eq!(sim.world.block(top), AIR);
            assert!(sim.inventory.held().is_none());
        }
    }
    // ItemSlimeball sets bit 3 before onPlacedByWorld checks the signal.
    // In legacy data it also means extended, even without a matching head.
    for (meta, powered, clicked, settled) in [
        (0, false, (523, 200), (521, 136)),
        (0, true, (521, 8), (521, 8)),
        (128, true, (521, 200), (521, 200)),
    ] {
        let (mut sim, p) = fixture();
        let head = p.offset(Direction::Down);
        let power = p.offset(Direction::Up);
        sim.world.set_block(p, 520, meta);
        sim.world.set_block(head, STONE, 0);
        sim.world.set_block(head.offset(Direction::Down), AIR, 0);
        if powered {
            sim.world.set_block(power, 434, 0);
        }
        sim.world.take_changes();
        sim.inventory.slots[0] = Some(ItemStack::new(SLIMEBALL, 5));
        use_on(&mut sim, p, Direction::Down);
        let state = |sim: &Sim| (sim.world.block(p), sim.world.meta(p));
        assert_eq!(sim.inventory.held().unwrap().count, 4);
        for _ in 0..3 {
            assert_eq!(state(&sim), clicked);
            sim.react_to_changes(0);
            sim.tick_machines();
        }
        assert_eq!(state(&sim), settled);
        if powered {
            sim.world.set_block(power, AIR, 0);
            sim.react_to_changes(0);
            assert_eq!(state(&sim), if meta == 0 { (521, 136) } else { (523, 200) });
            for _ in 0..3 {
                sim.tick_machines();
            }
        }
        assert_eq!(state(&sim), (521, 136));
        assert_eq!(sim.world.block(head), if powered { STONE } else { AIR });
        sim.world.set_block(power, 434, 0);
        sim.react_to_changes(0);
        assert_eq!(state(&sim), (521, 200));
        assert_eq!((sim.world.block(head), sim.world.meta(head)), (523, 8));
        for _ in 0..3 {
            sim.tick_machines();
        }
        assert_eq!((sim.world.block(head), sim.world.meta(head)), (522, 8));
    }
    {
        let (mut sim, p) = fixture();
        let head = p.offset(Direction::East);
        sim.world.set_block(p, 520, 133);
        sim.inventory.slots[0] = Some(ItemStack::new(SLIMEBALL, 3));
        use_on(&mut sim, p, Direction::Up);
        assert_eq!(sim.world.block(p), 520);
        use_on(&mut sim, p, Direction::East);
        assert_eq!((sim.world.block(p), sim.world.meta(p)), (521, 141));
        assert_eq!(sim.inventory.held().unwrap().count, 2);
        sim.world.set_block(p, 520, 197);
        sim.world.set_block(head, 522, 5);
        sim.world.set_block(p.offset(Direction::West), 434, 0);
        use_on(&mut sim, p, Direction::East);
        assert_eq!(sim.world.block(p), 520);
        use_on(&mut sim, head, Direction::Down);
        assert_eq!((sim.world.block(p), sim.world.meta(p)), (521, 197));
        assert_eq!(sim.world.meta(head), 13);
        assert_eq!(sim.inventory.held().unwrap().count, 1);
        sim.world.set_block(head, AIR, 0);
        assert_eq!(sim.world.block(p), AIR);
    }
    {
        let (mut sim, p) = fixture();
        let head = p.offset(Direction::East);
        for (base, meta, part, data) in
            [(520, 197, 522, 5), (521, 13, 522, 13), (524, 213, 525, 21)]
        {
            for removed in [p, head] {
                sim.world.set_block(p, base, meta);
                sim.world.set_block(head, part, data);
                sim.world.set_block(removed, AIR, 0);
                assert_eq!((sim.world.block(p), sim.world.block(head)), (AIR, AIR));
            }
        }
        for meta in [4, 13] {
            sim.world.set_block(p, 520, 197);
            sim.world.set_block(head, 522, meta);
            sim.world.set_block(p, AIR, 0);
            assert_eq!(sim.world.block(head), 522);
        }
    }
    {
        for (block, meta, item) in [
            (710, 0, 16451),
            (714, 0xa3, 16549),
            (712, 0, 16526),
            (PLANKS_OAK, 0, PLANKS_OAK),
        ] {
            let (mut sim, p) = fixture();
            let head = p.offset(Direction::East);
            let wall = head.offset(Direction::East);
            sim.world.set_block(p, 520, 133);
            sim.world.set_block(p.offset(Direction::West), 434, 0);
            sim.world.set_block(head, block, meta);
            sim.world.set_block(wall, OBSIDIAN, 0);
            sim.circuit_reactions(&mut [p].into(), 0);
            for _ in 0..3 {
                sim.tick_machines();
            }
            assert_eq!(
                (sim.world.block(head), sim.world.block(wall)),
                (522, OBSIDIAN)
            );
            let stacks = drops(&sim);
            assert_eq!(stacks.len(), 1);
            assert_eq!(stacks[0].id, item);
            assert_eq!(stacks[0].data.get().contains_key("FlagData"), block == 712);
            if block == 714 {
                assert_eq!(stacks[0].meta, 5);
            }
        }
    }
    {
        // RED-03: a short pulse finalizes an extending payload without
        // pulling it back. The tile and its inventory must survive both phases.
        let (mut sim, base) = fixture();
        let power = base.offset(Direction::West);
        let head = base.offset(Direction::East);
        let dest = head.offset(Direction::East);
        sim.world.set_block(base, 521, 141);
        sim.world.set_block(head, CHEST_PLANKS_OAK, 3);
        let mut chest = sim.world.container(head).unwrap();
        *chest.slot_mut(1, true).unwrap() = Some(ItemStack::new(STONE, 37));
        sim.world.set_container(head, chest.clone());
        sim.world.set_block(power, 434, 0);
        sim.circuit_reactions(&mut [base].into(), 0);
        assert_eq!(sim.world.block(dest), 523);
        assert!(
            sim.world
                .tile_tag(dest)
                .unwrap()
                .get("tileEntity")
                .is_some()
        );
        sim.player.position = effects::center(dest) - DVec3::Y * 0.5;
        sim.tick_machines();
        assert_eq!(sim.player.position.x, f64::from(dest.x) + 1.);
        sim.world.set_block(power, AIR, 0);
        sim.circuit_reactions(&mut [base].into(), 1);
        assert_eq!(sim.world.block(head), AIR);
        assert_eq!(sim.world.meta(head), 13);
        assert_eq!(sim.world.block(base), 523);
        assert_eq!(sim.world.container(dest), Some(chest));
        for _ in 0..3 {
            sim.tick_machines();
        }
        assert_eq!(sim.world.block(base), 521);
    }
    {
        for n in [1, 24, 25] {
            let (mut sim, p) = fixture();
            let at = |i| BlockPos { x: p.x + i, ..p };
            for i in 0..=n + 1 {
                sim.world.ensure_chunk(at(i).chunk()).unwrap();
            }
            sim.world.set_block(p, 524, 149);
            sim.world.set_block(at(-1), 434, 0);
            for i in 1..=n {
                sim.world.set_block(at(i), PLANKS_OAK, 0);
            }
            sim.circuit_reactions(&mut [p].into(), 0);
            for _ in 0..3 {
                sim.tick_machines();
            }
            assert_eq!(
                sim.world.block(at(1)),
                if n <= 24 { 525 } else { PLANKS_OAK }
            );
            assert_eq!(
                sim.world.block(at(n + 1)),
                if n == 24 { PLANKS_OAK } else { AIR }
            );
            if n == 1 {
                assert_eq!(
                    sim.extended_entities().next().unwrap().velocity,
                    DVec3::X * 2.
                );
            }
        }
    }
}

// Wiki: Door and its four material pages, Trapdoor, Fence Gate.
// Painted variants share the manual controls and retain their color bits.
#[test]
fn wiki_barrier_manual_controls() {
    let (mut sim, pos) = fixture();
    let top = pos.offset(Direction::Up);
    sim.world.set_block(pos.offset(Direction::Down), STONE, 0);
    sim.inventory.slots[0] = None;
    for (id, manual) in [
        (590, true),
        (592, false),
        (594, true),
        (596, true),
        (598, false),
        (570, true),
        (571, false),
        (572, true),
        (573, true),
        (574, false),
        (90, true),
        (91, true),
    ] {
        let initial = if matches!(id, 594 | 573 | 91) {
            0xd0
        } else {
            0
        };
        sim.world.set_block(pos, id, initial);
        let door = id >= 590;
        sim.world
            .set_block(top, if door { id + 1 } else { AIR }, initial);
        use_on(&mut sim, if door { top } else { pos }, Direction::North);
        let expected = initial | if manual { 4 } else { 0 };
        assert_eq!(sim.world.meta(pos), expected, "{id}");
        if door {
            assert_eq!(sim.world.meta(top), expected, "{id}");
        }
        use_on(&mut sim, pos, Direction::North);
        assert_eq!(sim.world.meta(pos), initial, "{id}");
        if door {
            assert_eq!(sim.world.meta(top), initial, "{id}");
        }
    }
}

// Wiki: Music Disc and Jukebox. A record survives saving and can be ejected once.
#[test]
fn wiki_jukebox_record_roundtrip() {
    let (mut sim, pos) = fixture();
    let hit = RaycastHit {
        pos,
        face: Direction::Up,
        distance: 2.5,
    };
    sim.world.set_block(pos, JUKEBOX, 0);
    sim.world.set_container(pos, Container::Jukebox(None));
    for (index, event) in [
        "record.13",
        "record.cat",
        "record.blocks",
        "record.chirp",
        "record.far",
        "record.mall",
        "record.mellohi",
        "record.stal",
        "record.strad",
        "record.ward",
        "record.wait",
        "record.dog",
    ]
    .into_iter()
    .enumerate()
    {
        let id = 18384 + index as u16;
        let record = ItemStack::new(id, 1);
        sim.inventory.slots[0] = Some(record);
        let mut events = Vec::new();
        assert!(sim.use_block(hit, &mut events));
        assert!(sim.inventory.held().is_none());
        assert!(
            matches!(events.as_slice(), [SimEvent::Record { event: Some(key), .. }] if *key == event)
        );
        let chunk = sim.world.chunk_data(pos.chunk()).unwrap();
        sim.world = World::new(555, WorldType::Flat);
        sim.world.insert_chunk(chunk, false);
        assert!(
            matches!(sim.world.container(pos), Some(Container::Jukebox(Some(stored))) if stored == id)
        );
        events.clear();
        assert!(sim.use_block(hit, &mut events));
        assert!(matches!(
            events.as_slice(),
            [SimEvent::Record { event: None, .. }]
        ));
        assert!(matches!(
            sim.world.container(pos),
            Some(Container::Jukebox(None))
        ));
        assert_eq!(drops(&sim).last(), Some(&record));
        assert_eq!(drops(&sim).len(), index + 1);
    }
}

// Wiki: Statue. The four additional materials in 8.0.1 start on an odd block ID.
#[test]
fn wiki_statue_item_variants_and_pose_cycle() {
    let (mut sim, base) = fixture();
    let top = base.offset(Direction::Up);
    let floor = base.offset(Direction::Down);
    sim.world.set_block(floor, STONE, 0);
    sim.player.position = DVec3::new(4.5, 15., 4.5);
    for (item, lower) in (16543..=16548)
        .chain(16571..=16574)
        .zip([1010, 1012, 1014, 1016, 1018, 1020, 1075, 1077, 1079, 1081])
    {
        sim.world.blocks.palette.extend([lower, lower + 1]);
        sim.inventory.slots[0] = Some(ItemStack::new(item, 1));
        use_on(&mut sim, floor, Direction::Up);
        assert_eq!(
            (sim.world.block(base), sim.world.block(top)),
            (lower, lower + 1)
        );
        assert!(sim.inventory.held().is_none());
        for n in 1..=9 {
            use_on(&mut sim, top, Direction::North);
            assert!(
                matches!(sim.world.container(base), Some(Container::Statue { pose, .. }) if pose == n % 9)
            );
        }
        sim.world.set_block(top, AIR, 0);
        sim.world.set_block(base, AIR, 0);
    }
}

#[test]
fn statue_pose_change_plays_java_scrape_cue() {
    let (mut sim, base) = fixture();
    let top = base.offset(Direction::Up);
    let floor = base.offset(Direction::Down);
    sim.world.set_block(floor, STONE, 0);
    sim.player.position = DVec3::new(4.5, 15., 4.5);
    sim.world.blocks.palette.extend([1010, 1011]);
    sim.inventory.slots[0] = Some(ItemStack::new(16543, 1));
    use_on(&mut sim, floor, Direction::Up);
    sim.inventory.slots[0] = None;

    let pose_click = |sim: &mut Sim, crouched: bool| {
        sim.player.crouched = crouched;
        let mut events = Vec::new();
        assert!(sim.use_block(
            RaycastHit {
                pos: top,
                face: Direction::North,
                distance: 2.5,
            },
            &mut events,
        ));
        let cues: Vec<_> = events
            .iter()
            .filter_map(|event| match *event {
                SimEvent::WorldSound {
                    key,
                    at,
                    volume,
                    pitch,
                } => Some((key, at, volume, pitch)),
                _ => None,
            })
            .collect();
        assert_eq!(cues.len(), 1, "{cues:?}");
        cues[0]
    };

    let (key, at, volume, pitch) = pose_click(&mut sim, false);
    assert_eq!(key, "tile.scrape");
    assert_eq!(at, DVec3::new(8.5, 15.5, 8.5));
    assert_eq!(volume, 1.0);
    assert!((0.15..0.85).contains(&pitch), "{pitch}");
    assert!(matches!(
        sim.world.container(base),
        Some(Container::Statue { pose: 1, .. })
    ));

    let (key, _, volume, pitch) = pose_click(&mut sim, true);
    assert_eq!(key, "tile.scrape");
    assert_eq!(volume, 0.7);
    assert!((0.2..0.6).contains(&pitch), "{pitch}");
    assert!(matches!(
        sim.world.container(base),
        Some(Container::Statue { pose: 2, .. })
    ));
}

#[test]
fn fire_striker_wear_requires_successful_ignition() {
    for (id, durability) in [(16387, 192), (16529, 4608)] {
        let (mut sim, pos) = fixture();
        let above = pos.offset(Direction::Up);
        sim.world.set_block(pos, STONE, 0);
        sim.world.set_block(above, STONE, 0);
        sim.inventory.slots[0] = Some(ItemStack::with_meta(id, 1, durability));
        use_on(&mut sim, pos, Direction::Up);
        assert_eq!(sim.inventory.held().unwrap().meta, durability);
        sim.world.set_block(above, AIR, 0);
        use_on(&mut sim, pos, Direction::Up);
        assert_eq!(sim.world.block(above), FIRE);
        assert!(sim.inventory.held().is_none());

        sim.world.set_block(pos, 580, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(id, 1));
        use_on(&mut sim, pos, Direction::Up);
        assert_eq!(sim.inventory.held().unwrap().meta, 1);
        assert_eq!(sim.world.block(pos), AIR);
        let tnt = sim
            .extended_entities()
            .find(|e| e.pose.kind == crate::entities::WorldEntityKind::PrimedTnt)
            .unwrap();
        assert_eq!(tnt.fuse, Some(80));
    }
}
