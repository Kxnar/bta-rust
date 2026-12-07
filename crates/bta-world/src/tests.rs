use super::*;
use crate::{
    containers::Container,
    entities::EntityKind,
    ids::*,
    inventory::{Furnace, craft_grid},
};
use bta_core::registry::*;
use glam::DVec3;
use std::sync::Arc;
fn p(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos { x, y, z }
}
fn flat() -> World {
    let mut w = World::new(12345, WorldType::Flat);
    w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
    w
}
#[test]
fn lighting_overhang_and_cross_chunk_removal() {
    let mut w = flat();
    w.ensure_chunk(ChunkPos { x: 1, z: 0 }).unwrap();
    for x in 4..=8 {
        for z in 4..=8 {
            w.set_block(p(x, 10, z), STONE, 0);
        }
    }
    assert_eq!(w.packed_light(p(6, 9, 6)) >> 4, 12);
    assert_eq!(w.packed_light(p(3, 9, 6)) >> 4, 15);
    let source = p(15, 8, 5);
    w.set_block(source, TORCH_COAL, 5);
    for i in 0..=15 {
        assert_eq!(
            w.packed_light(p(15 + i, 8, 5)) & 15,
            14u8.saturating_sub(i as u8)
        );
    }
    w.set_block(source, AIR, 0);
    for i in 0..=15 {
        assert_eq!(w.packed_light(p(15 + i, 8, 5)) & 15, 0);
    }
    w.set_block(p(6, 10, 6), AIR, 0);
    assert_eq!(w.packed_light(p(6, 9, 6)) >> 4, 15);
}
#[test]
fn snapshot_ownership_and_neighbor_revisions() {
    let mut w = flat();
    w.ensure_chunk(ChunkPos { x: 1, z: 0 }).unwrap();
    let pos = p(15, 6, 3);
    let s = pos.section();
    let before = w.snapshot_section_3x3(s).unwrap();
    let neighbor = p(16, 6, 3).section();
    let other = w.snapshot_section_3x3(neighbor).unwrap();
    w.take_dirty_sections();
    assert!(w.set_block(pos, STONE, 2));
    assert!(!w.set_block(pos, STONE, 2));
    let after = w.snapshot_section_3x3(s).unwrap();
    assert!(after.revision > before.revision);
    assert_eq!(before.get(0, 0, 0).unwrap().get_block(15, 6, 3), GRASS);
    assert!(Arc::ptr_eq(
        before.get(1, 0, 0).unwrap(),
        after.get(1, 0, 0).unwrap()
    ));
    assert!(w.snapshot_section_3x3(neighbor).unwrap().revision > other.revision);
    let dirty = w.take_dirty_sections();
    assert!(dirty.contains(&s) && dirty.contains(&neighbor));
    assert!(w.take_dirty_sections().is_empty());
}
#[test]
fn gravity_step_and_raycast() {
    let mut w = flat();
    let mut player = Player::new(DVec3::new(3.5, 12., 3.5));
    player.tick(&w, &InputFrame::default());
    assert_eq!(player.velocity.y, -0.08 * 0.98);
    for _ in 0..40 {
        player.tick(&w, &InputFrame::default());
    }
    assert_eq!(player.position.y, 7.);
    assert!(player.grounded);
    w.set_block(p(3, 7, 5), SLAB_COBBLE_STONE, 0);
    let ahead = InputFrame {
        forward: 1.,
        ..Default::default()
    };
    for _ in 0..10 {
        player.tick(&w, &ahead);
        if player.position.y > 7. {
            break;
        }
    }
    assert_eq!(player.position.y, 7.5);
    let hit = physics::raycast_block(&w, DVec3::new(3.5, 8.5, 5.5), -DVec3::Y, 4.5).unwrap();
    assert_eq!(
        (hit.pos, hit.face, hit.distance),
        (p(3, 7, 5), Direction::Up, 1.)
    );
    assert!(physics::raycast_block(&w, DVec3::new(3.5, 8.5, 5.5), -DVec3::Y, 0.99).is_none());
    w.set_block(p(3, 7, 6), STONE, 0);
    w.set_block(p(3, 8, 6), STONE, 0);
    for _ in 0..25 {
        player.tick(&w, &ahead);
    }
    assert!(player.position.z <= 5.7 + 1e-9);
}
fn item(id: u16, name: &str) -> ItemDef {
    ItemDef {
        id,
        namespace_id: name.into(),
        translation_key: String::new(),
        max_stack_size: 64,
        max_damage: 0,
        has_subtypes: false,
        is_block_item: true,
        block_id: Some(id),
        icon_texture: None,
    }
}
fn spec(id: &str, count: u16) -> ItemStackSpec {
    ItemStackSpec {
        id: id.into(),
        meta: 0,
        amount: count,
    }
}
fn exact(id: &str) -> RecipeIngredient {
    RecipeIngredient {
        stack: Some(spec(id, 1)),
        group: None,
    }
}
fn registry() -> RegistryBundle {
    let mut r = RegistryBundle {
        items: vec![
            item(LOG_OAK, "log"),
            item(PLANKS_OAK, "plank"),
            item(WORKBENCH, "bench"),
            item(1, "minecraft:item/coal"),
        ],
        ..Default::default()
    };
    r.item_groups
        .insert("wood".into(), vec![spec("log", 1), spec("plank", 1)]);
    let group = RecipeIngredient {
        stack: None,
        group: Some("wood".into()),
    };
    let shaped = RecipeDef {
        name: "bench".into(),
        recipe_type: "minecraft:crafting/shaped".into(),
        pattern: vec!["LP".into(), " P".into()],
        symbols: [("L".into(), exact("log")), ("P".into(), exact("plank"))].into(),
        inputs: vec![],
        output: Some(spec("bench", 1)),
        weighted_outputs: vec![],
    };
    let shapeless = RecipeDef {
        name: "bundle".into(),
        recipe_type: "minecraft:crafting/shapeless".into(),
        pattern: vec![],
        symbols: Default::default(),
        inputs: vec![group, exact("log")],
        output: Some(spec("plank", 4)),
        weighted_outputs: vec![],
    };
    let furnace = RecipeDef {
        name: "smelt".into(),
        recipe_type: "minecraft:smelting".into(),
        inputs: vec![exact("log")],
        output: Some(spec("plank", 1)),
        ..shapeless.clone()
    };
    r.recipes = vec![shaped, shapeless, furnace];
    r
}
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
fn creative_attack_repeats_every_four_ticks_and_resets_on_release() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.position = DVec3::new(3.5, 7., 3.5);
    sim.player.creative = true;
    for z in 5..8 {
        sim.world.set_block(p(3, 8, z), STONE, 0);
    }
    let attack = InputFrame {
        attack_held: true,
        ..Default::default()
    };
    for tick in 0..5 {
        let events = sim.step(attack.clone()).unwrap();
        assert_eq!(
            events
                .iter()
                .any(|e| matches!(e, SimEvent::BlockBroken { .. })),
            tick % 4 == 0
        );
    }
    sim.step(Default::default()).unwrap();
    let events = sim.step(attack).unwrap();
    assert!(events.contains(&SimEvent::BlockBroken {
        pos: p(3, 8, 7),
        id: STONE
    }));
}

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
fn swimming_squid_pulses_and_pitches_into_motion() {
    use crate::entities::{MobSpecies, WorldEntityKind};
    let mut world = flat();
    for x in 1..15 {
        for z in 1..15 {
            for y in 7..15 {
                world.set_block(p(x, y, z), FLUID_WATER_STILL, 0);
            }
        }
    }
    let mut sim = Sim::new(world).unwrap();
    let start = DVec3::new(8., 11., 8.);
    let id =
        sim.entities
            .spawn_extended(WorldEntityKind::Mob(MobSpecies::Squid), start, DVec3::ZERO);
    let mut saw_pulse = false;
    let mut saw_rest = false;
    let mut swam = false;
    for _ in 0..64 {
        sim.entities.tick_extra(&mut sim.world, &mut sim.player);
        let squid = sim
            .entities
            .extended_entities()
            .find(|e| e.pose.id == id)
            .unwrap();
        saw_pulse |= squid.pose.limb_swing_amount > 0.2;
        saw_rest |= squid.pose.limb_swing_amount == 0.;
        swam |= squid.pose.position.distance(start) > 0.5 && squid.pose.head_pitch < 0.;
    }
    assert!(saw_pulse && saw_rest && swam);
}

#[test]
fn swimming_player_can_exit_onto_sand() {
    let mut world = flat();
    for z in 2..5 {
        world.set_block(p(3, 7, z), FLUID_WATER_STILL, 0);
    }
    for z in 5..9 {
        world.set_block(p(3, 7, z), SAND, 0);
    }
    let mut player = Player::new(DVec3::new(3.5, 7., 3.5));
    let input = InputFrame {
        forward: 1.,
        jump: true,
        ..Default::default()
    };
    for _ in 0..80 {
        player.tick(&world, &input);
        if player.position.z > 5.3 && player.position.y >= 8. {
            return;
        }
    }
    panic!("player stalled at {:?}", player.position);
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
fn falling_blocks_water_and_replay() {
    fn play() -> (DVec3, u16, u16, i64) {
        let mut sim = Sim::new(flat()).unwrap();
        sim.world.set_block(p(3, 12, 3), SAND, 0);
        sim.world.set_block(p(8, 7, 8), FLUID_WATER_STILL, 0);
        for tick in 0..28 {
            let commands = if tick == 0 {
                vec![
                    InputCommand::Teleport([2.5, 9., 2.5]),
                    InputCommand::SetTime(100),
                    InputCommand::ToggleGamemode,
                ]
            } else {
                vec![]
            };
            sim.step(InputFrame {
                forward: 0.5,
                yaw: Some(90.),
                commands,
                ..Default::default()
            })
            .unwrap();
        }
        (
            sim.player.position,
            sim.world.block(p(3, 7, 3)),
            sim.world.block(p(9, 7, 8)),
            sim.seasons.time,
        )
    }
    let first = play();
    assert_eq!(first, play());
    assert_eq!(
        (first.1, first.2, first.3),
        (SAND, FLUID_WATER_FLOWING, 128)
    );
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
fn seasonal_cycle() {
    use crate::seasons::{SEASON_TICKS, Season};
    let mut s = SeasonState::new(SEASON_TICKS / 2);
    assert_eq!(s.season(), Season::Spring);
    assert_eq!(s.day_length(), 0.5);
    s.time += SEASON_TICKS;
    assert_eq!(s.season(), Season::Summer);
    assert_eq!(s.day_length(), 0.6);
    s.time = SEASON_TICKS * 3 + SEASON_TICKS / 2;
    assert_eq!(s.season(), Season::Winter);
    assert_eq!(s.day_length(), 0.3);
    s.time = 6000;
    assert_eq!(s.sky_darkness(0.), 0);
    assert_eq!(s.ambient_brightness(0.), 1.);
    s.time = 18000;
    assert_eq!(s.sky_darkness(0.), 11);
}

#[test]
fn furnace_index_tracks_load_toggle_break_and_unload() {
    let mut w = World::new(0, WorldType::Flat);
    let pos = p(20, 7, 0);
    w.ensure_chunk(pos.chunk()).unwrap();
    assert!(w.furnaces().is_empty());
    w.set_block(pos, FURNACE_STONE_IDLE, 0);
    assert_eq!(w.furnaces(), [pos]);
    w.set_block(pos, FURNACE_STONE_ACTIVE, 0);
    assert_eq!(w.furnaces(), [pos]);
    let saved = w.chunk_data(pos.chunk()).unwrap();
    w.set_block(pos, AIR, 0);
    assert!(w.furnaces().is_empty());

    let mut w = World::new(0, WorldType::Flat);
    w.insert_chunk(saved, false);
    w.insert_chunk(
        ChunkData {
            x_pos: 1,
            ..Default::default()
        },
        false,
    );
    assert_eq!(w.furnaces(), [pos]);
    assert_eq!(w.block(pos), FURNACE_STONE_ACTIVE);
    assert_eq!(w.unload_chunks(|_| false).unwrap().len(), 16);
    assert!(w.furnaces().is_empty());

    w.insert_chunk(
        ChunkData {
            x_pos: i32::MAX,
            ..Default::default()
        },
        false,
    );
    assert_eq!(w.loaded_chunks().count(), 0);
}

#[test]
fn sparse_sections_keep_implicit_sky_and_sample_neighbor_climate() {
    let mut w = World::new(0, WorldType::Flat);
    let make_chunk = |x_pos, z_pos, climate| {
        let mut section = ChunkSection::new(7);
        for x in 0..16 {
            for z in 0..16 {
                section.set_block(x, 15, z, STONE);
            }
        }
        let mut c = ChunkData {
            x_pos,
            z_pos,
            height_map: [128; 256],
            temperature_map: std::array::from_fn(|i| climate + i as f64),
            humidity_map: std::array::from_fn(|i| climate - i as f64),
            ..Default::default()
        };
        c.sections[7] = Some(Box::new(section));
        c
    };
    w.insert_chunk(make_chunk(0, 0, 0.), false);
    w.insert_chunk(make_chunk(-1, 0, 1000.), false);
    w.insert_chunk(make_chunk(1, 1, 2000.), false);
    let above = p(5, 128, 3);
    assert_eq!(w.packed_light(above), 0xf0);
    assert_eq!(w.packed_light(p(5, 100, 3)), 0);
    let s = w.snapshot_section_3x3(above.section()).unwrap();
    assert!(s.loaded[13]);
    assert!(s.get(0, 0, 0).is_none());
    assert_eq!(s.packed_light(5, 0, 3), 0xf0);
    assert_eq!(s.packed_light(5, -1, 3), 0);
    assert_eq!(s.packed_light(-1, 0, 5), 0xf0);
    assert_eq!(s.packed_light(16, 0, 5), 0);
    assert_eq!(s.temperature_at(-1, 5), 1245.);
    assert_eq!(s.humidity_at(-1, 5), 755.);
    assert_eq!(s.temperature_at(16, 16), 2000.);
    assert_eq!(s.humidity_at(3, 6), -54.);

    assert!(w.set_block(above, STONE, 0));
    assert_eq!(w.packed_light(above), 0);
    assert_eq!(w.packed_light(p(4, 128, 3)), 0xf0);
    assert_eq!(s.packed_light(5, 0, 3), 0xf0);
}

#[test]
fn insertion_reconciles_torch_light_across_sparse_seam() {
    let mut w = World::new(0, WorldType::Flat);
    w.insert_chunk(ChunkData::default(), false);
    let torch = p(15, 128, 7);
    w.set_block(torch, TORCH_COAL, 5);
    w.insert_chunk(
        ChunkData {
            x_pos: 1,
            ..Default::default()
        },
        false,
    );
    let seam = p(16, 128, 7);
    assert_eq!(w.packed_light(seam), 0xfd);
    assert_eq!(w.packed_light(p(16, 129, 7)), 0xfc);
    w.set_block(torch, AIR, 0);
    assert_eq!(w.packed_light(seam), 0xf0);
}

#[test]
fn huge_entity_motion_is_clamped_and_large_sweeps_stop() {
    use bta_core::nbt::NbtTag as Tag;
    let mut sim = Sim::new(flat()).unwrap();
    let doubles = |values: [f64; 3]| Tag::List {
        elem_tag: 6,
        items: values.into_iter().map(Tag::Double).collect(),
    };
    let entity = Tag::compound([
        ("id", Tag::String("minecraft:pig".into())),
        ("Pos", doubles([4.5, 25., 4.5])),
        ("Motion", doubles([1e9, -1e9, -1e9])),
    ]);
    assert!(sim.entities.load(&entity));
    let records = sim.entities.records();
    let saved = &records[&ChunkPos::default()][0];
    assert_eq!(
        crate::save_state::vector(saved, "Motion"),
        Some(DVec3::new(10., -10., -10.))
    );
    sim.step(InputFrame::default()).unwrap();
    let state = sim.entities.render_states().next().unwrap();
    assert_eq!(state.position, DVec3::new(14.5, 15., -5.5));
    let huge = DVec3::new(1e9, 0., -1e9);
    assert_eq!(
        physics::move_body(&sim.world, sim.player.bounds(), huge, false, 0.).delta,
        DVec3::ZERO
    );
    assert!(physics::obstacles(&sim.world, sim.player.bounds().expand(1e9, 0., 1e9)).is_empty());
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
fn registry_lighting_is_shared_by_loaded_and_prepared_chunks() {
    let mut world = flat();
    world.ensure_chunk(ChunkPos { x: 1, z: 0 }).unwrap();
    let stone = BlockDef {
        id: STONE,
        namespace_id: "minecraft:block/stone".into(),
        translation_key: String::new(),
        hardness: 1.5,
        blast_resistance: 10.,
        light_block: 255,
        light_emission: 11,
        material: "stone".into(),
        material_color: 0,
        is_solid_render: true,
        is_cube_shaped: true,
        is_collidable: true,
        is_translucent: false,
        is_liquid: false,
        is_replaceable: false,
        friction: 0.6,
        render_layer: 0,
        bounds: [0., 0., 0., 1., 1., 1.],
        particle_texture: None,
        tint_source: "none".into(),
    };
    let pos = p(15, 10, 5);
    world.set_block(pos, STONE, 0);
    let mut sim = Sim::with_registry(
        world,
        Arc::new(RegistryBundle {
            blocks: vec![stone],
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(sim.world.packed_light(pos) & 15, 11);
    assert_eq!(sim.world.packed_light(pos.offset(Direction::East)) & 15, 10);
    let next = ChunkPos { x: 2, z: 0 };
    let generated = sim.world.generator.generate(next.x, next.z);
    sim.world.ensure_chunk(next).unwrap();
    assert_eq!(
        generated.sections,
        sim.world.chunk_data(next).unwrap().sections
    );
}

#[test]
fn fall_damage_air_and_respawn() {
    let mut sim = Sim::new(flat()).unwrap();
    let spawn = sim.player.position;
    // The landing tick uses distance accumulated on previous airborne ticks.
    sim.player.position = DVec3::new(4.5, 7.1, 4.5);
    sim.player.velocity.y = -0.2;
    sim.player.fall_distance = 6.25;
    sim.step(Default::default()).unwrap();
    assert_eq!((sim.player.health, sim.player.fall_distance), (16, 0.));
    sim.player.creative = true;
    sim.player.fall_distance = 100.;
    sim.step(Default::default()).unwrap();
    assert_eq!((sim.player.health, sim.player.fall_distance), (16, 0.));

    let mut player = Player::new(DVec3::new(4.5, 7., 4.5));
    for y in 7..=9 {
        sim.world.set_block(p(4, y, 4), FLUID_WATER_STILL, 0);
    }
    for _ in 0..300 {
        player.tick(&sim.world, &Default::default());
    }
    assert_eq!((player.air_supply, player.health), (0, 20));
    for _ in 0..20 {
        player.tick(&sim.world, &Default::default());
    }
    assert_eq!((player.air_supply, player.health), (0, 18));
    player.position.x += 2.;
    player.tick(&sim.world, &Default::default());
    assert_eq!(player.air_supply, 300);
    sim.player = player;
    sim.player.invulnerable_ticks = 0;
    sim.player.damage(40);
    assert!(sim.player.dead);
    sim.step(InputFrame {
        commands: vec![InputCommand::Respawn],
        ..Default::default()
    })
    .unwrap();
    assert!(!sim.player.dead);
    assert_eq!(sim.player.health, 20);
    assert_eq!(sim.player.position, spawn);
}

#[test]
fn food_heals_on_the_item_clock_and_cake_is_sliced() {
    let mut s = Sim::new(flat()).unwrap();
    s.player.position = DVec3::new(4.5, 7., 4.5);
    s.player.health = 10;
    s.inventory.slots[0] = Some(ItemStack::new(FOOD_APPLE, 2));
    let use_item = InputFrame {
        use_pressed: true,
        ..Default::default()
    };
    s.step(use_item.clone()).unwrap();
    assert_eq!(s.player.remaining_healing(), 4);
    assert_eq!(s.inventory.held().unwrap().count, 1);
    for _ in 0..7 {
        s.step(Default::default()).unwrap();
    }
    assert_eq!(s.player.health, 10);
    s.step(Default::default()).unwrap();
    assert_eq!(s.player.health, 11);
    for _ in 0..24 {
        s.step(Default::default()).unwrap();
    }
    assert_eq!((s.player.health, s.player.remaining_healing()), (14, 0));
    s.inventory.slots[0] = Some(ItemStack::new(FOOD_COOKIE, 2));
    s.step(use_item.clone()).unwrap();
    assert_eq!(s.player.health, 15);
    s.player.health = 20;
    s.step(use_item.clone()).unwrap();
    assert_eq!(s.inventory.held().unwrap().count, 1);
    s.inventory.slots[0] = Some(ItemStack::new(FOOD_CAKE, 1));
    let cake = p(4, 7, 6);
    s.player.pitch = 35.;
    s.step(use_item.clone()).unwrap();
    assert_eq!(s.world.block(cake), CAKE);
    assert!(s.inventory.held().is_none());
    // As slices disappear the remaining cake occupies the east side.
    s.player.position.x = 4.84;
    for i in 1..=6 {
        s.player.health = 10;
        s.step(use_item.clone()).unwrap();
        assert_eq!(s.player.health, 13);
        if i < 6 {
            assert_eq!(s.world.meta(cake), i);
        } else {
            assert_eq!(s.world.block(cake), AIR);
        }
    }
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
    s.player.creative = true;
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
fn water_replenishes_a_supported_gap_and_pushes_downstream() {
    let mut s = Sim::new(flat()).unwrap();
    let gap = p(6, 7, 6);
    for dir in [Direction::East, Direction::West] {
        s.world.set_block(gap.offset(dir), FLUID_WATER_STILL, 0);
    }
    s.world.set_block(gap, FLUID_WATER_FLOWING, 1);
    for _ in 0..8 {
        s.step(Default::default()).unwrap();
    }
    assert_eq!(
        (s.world.block(gap), s.world.meta(gap)),
        (FLUID_WATER_STILL, 0)
    );
    assert!(s.world.water_current(gap.offset(Direction::South)).z > 0.);
}

#[test]
fn clear_sky_fog_stars_glow_and_cloud_motion() {
    let mut s = Sim::new(flat()).unwrap();
    s.seasons.time = 6000;
    let day = s.atmosphere(12);
    assert_eq!(day.celestial_angle, 0.);
    assert_eq!(day.sky_color, [123., 175., 255.].map(|v| v / 255.));
    assert_eq!(day.fog_color, [0.; 3]);
    assert_eq!(day.star_brightness, 0.);
    assert_eq!(day.sunrise_sunset_color, Some([0.; 4]));
    assert_eq!(day.cloud_height, 236.);
    s.step(Default::default()).unwrap();
    assert_ne!(s.atmosphere(12).cloud_offset, day.cloud_offset);
    s.seasons.time = 18000;
    assert_eq!(s.atmosphere(12).star_brightness, 1.);
    for a in [0.25, 0.75] {
        let [r, g, b, alpha] = atmosphere::sunrise_sunset_color(a).unwrap();
        assert!(r > g && g > b && alpha > 0.99);
    }
    assert_eq!(
        atmosphere::fog_color(0., day.sky_color, 12, true),
        [0.02, 0.02, 0.2]
    );
}

#[test]
fn equipment_and_eight_tick_swing() {
    let mut s = Sim::new(flat()).unwrap();
    s.step(InputFrame {
        attack_held: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        (s.player.swing_progress, s.player.equip_progress),
        (0., 0.4)
    );
    for i in 1..=8 {
        s.step(Default::default()).unwrap();
        assert_eq!(s.player.swing_progress, (i % 8) as f32 / 8.);
        assert_eq!(s.player.prev_swing_progress, (i - 1) as f32 / 8.);
    }
    s.inventory.slots[0] = Some(ItemStack::new(FOOD_APPLE, 1));
    s.step(Default::default()).unwrap();
    assert_eq!(s.player.prev_equip_progress, 1.);
    assert_eq!(s.player.equip_progress, 0.6);
}

#[test]
fn native_armor_swap_absorption_and_save() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.inventory.slots[0] = Some(ItemStack::new(16435, 1)); // Iron chestplate.
    sim.step(InputFrame {
        use_pressed: true,
        ..Default::default()
    })
    .unwrap();
    assert!(sim.inventory.held().is_none());
    assert_eq!(sim.player.armor_points, 4);
    sim.player.damage(20);
    assert!((3..=4).contains(&sim.player.health));
    let before = sim.player.armor;
    let blank = bta_core::nbt::NbtTag::Compound(Default::default());
    let saved = save_state::write_player(&blank, &sim.player, &sim.inventory);
    let mut restored = Player::new(DVec3::ZERO);
    save_state::read_player(&saved, &mut restored, &mut Inventory::default());
    assert_eq!(restored.armor, before);
    assert_eq!(restored.armor_points, 4);
    assert_eq!(restored.health, sim.player.health);
}

#[test]
fn passive_population_and_hostile_pose_roundtrip() {
    use bta_core::nbt::NbtTag as Tag;
    let mut chunk = WorldGenerator::new(17, WorldType::Flat).generate(0, 0);
    for seed in 0..128 {
        entities::populate_animals(&mut chunk, seed);
        if !chunk.entities.is_empty() {
            break;
        }
    }
    assert!((1..=4).contains(&chunk.entities.len()));
    let mut world = flat();
    let mut mobs = entities::Entities::default();
    for tag in &chunk.entities {
        assert!(mobs.load(tag));
    }
    let mut saved = chunk.entities[0].as_compound().unwrap().clone();
    saved.insert("id".into(), Tag::String("minecraft:skeleton".into()));
    saved.insert("HurtTime".into(), Tag::Short(5));
    saved.insert(
        "Motion".into(),
        Tag::List {
            elem_tag: 6,
            items: [0.1, 0., 0.].map(Tag::Double).to_vec(),
        },
    );
    assert!(mobs.load(&Tag::Compound(saved)));
    world.ensure_chunk(ChunkPos { x: 1, z: 0 }).unwrap();
    mobs.tick(
        &world,
        DVec3::new(8., 7., 8.),
        &mut Inventory::default(),
        &inventory::fallback_registry(),
    );
    let state = mobs.hostile_render_states().next().unwrap();
    assert_eq!(state.kind, entities::HostileKind::Skeleton);
    assert_eq!(state.hurt_ticks, 4);
    assert!(state.limb_swing_amount > 0.);
    assert_eq!(state.limb_swing, state.limb_swing_amount);
    assert!(
        mobs.records()
            .values()
            .flatten()
            .any(|t| t.get_string("id") == Some("minecraft:skeleton")
                && t.get_short("HurtTime") == Some(4))
    );
}

#[test]
fn lava_clock_and_water_prefers_the_nearest_drop() {
    let mut sim = Sim::new(flat()).unwrap();
    let spring = p(8, 7, 8);
    sim.world.set_block(spring, FLUID_WATER_STILL, 0);
    sim.world.set_block(p(8, 6, 9), AIR, 0);
    for _ in 0..5 {
        sim.step(Default::default()).unwrap();
    }
    assert_eq!(sim.world.block(p(8, 7, 9)), FLUID_WATER_FLOWING);
    assert_eq!(sim.world.block(p(8, 7, 7)), AIR);
    let lava = p(3, 7, 3);
    sim.world.set_block(lava, FLUID_LAVA_STILL, 0);
    for _ in 0..29 {
        sim.step(Default::default()).unwrap();
    }
    assert_eq!(sim.world.block(lava.offset(Direction::North)), AIR);
    sim.step(Default::default()).unwrap();
    assert_eq!(sim.world.meta(lava.offset(Direction::North)), 2);
    assert_eq!(
        sim.world.block(lava.offset(Direction::North)),
        FLUID_LAVA_FLOWING
    );
}

#[test]
fn population_is_independent_of_chunk_request_order() {
    let g = WorldGenerator::new(12345, WorldType::OverworldDefault);
    let mut left = g.generate(-1, 0);
    let base = left.clone();
    let mut right = g.generate(0, 0);
    g.decorate(&mut left);
    g.decorate(&mut right);
    let another = WorldGenerator::new(12345, WorldType::OverworldDefault);
    let mut again = another.generate(0, 0);
    another.decorate(&mut again);
    assert_eq!(again.sections, right.sections);
    again = another.generate(-1, 0);
    another.decorate(&mut again);
    assert_eq!(again.sections, left.sections);
    assert_eq!(again.entities, left.entities);
    another.decorate(&mut again);
    assert_eq!(again.sections, left.sections);
    assert_ne!(base.sections, left.sections);
    assert_eq!(another.generate(-1, 0).sections, base.sections);
}

#[test]
fn command_validation_and_tick_rules() {
    let mut sim = Sim::new(flat()).unwrap();
    let old = sim.player.position;
    sim.execute_command("/tp NaN 4 0");
    assert_eq!(sim.player.position, old);
    sim.execute_command("/tp ~1 ~ ~-3");
    assert_eq!(sim.player.position, old + DVec3::new(1., 0., -3.));
    sim.execute_command("/time set 42");
    sim.execute_command("/gamerule doDaylightCycle false");
    sim.step(Default::default()).unwrap();
    assert_eq!(sim.seasons.time, 42);
    sim.execute_command("/give minecraft:block/planks_oak 5");
    assert_eq!(sim.inventory.held(), Some(ItemStack::new(PLANKS_OAK, 5)));
    sim.execute_command("/clear");
    assert!(sim.inventory.held().is_none());
    sim.execute_command("/setblock 2 12 2 stone 3");
    assert_eq!(
        (sim.world.block(p(2, 12, 2)), sim.world.meta(p(2, 12, 2))),
        (STONE, 3)
    );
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
fn piston_sticky_and_pressure_plate_drive_world_changes() {
    let mut sim = Sim::new(flat()).unwrap();
    let pos = p(3, 12, 3);
    sim.world.set_block(pos, 521, 133);
    sim.world.set_block(p(4, 12, 3), PLANKS_OAK, 3);
    sim.world.set_block(p(2, 12, 3), LEVER_COBBLE_STONE, 21);
    sim.step(Default::default()).unwrap();
    assert_eq!(sim.world.block(p(4, 12, 3)), 522);
    assert_eq!(sim.world.meta(p(5, 12, 3)), 3);
    sim.world.set_block(p(2, 12, 3), LEVER_COBBLE_STONE, 5);
    sim.step(Default::default()).unwrap();
    assert_eq!(sim.world.block(p(4, 12, 3)), PLANKS_OAK);
    assert_eq!(sim.world.block(p(5, 12, 3)), AIR);
    sim.world.set_block(p(2, 7, 2), 490, 0);
    sim.player.position = DVec3::new(2.5, 7., 2.5);
    sim.step(Default::default()).unwrap();
    assert_eq!(sim.world.meta(p(2, 7, 2)) & 1, 1);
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

#[test]
fn clumping_obeys_range_count_metadata_and_toggle() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.position = DVec3::new(1., 12., 1.);
    for (x, n, meta) in [(8., 6, 0), (9., 5, 0), (8., 2, 1), (12., 2, 0)] {
        sim.entities.spawn(
            EntityKind::Dropped(ItemStack {
                id: FOOD_APPLE,
                count: n,
                meta,
            }),
            DVec3::new(x, 12., 5.),
            DVec3::ZERO,
        );
    }
    sim.item_clumping = false;
    sim.step(Default::default()).unwrap();
    sim.item_clumping = true;
    sim.step(Default::default()).unwrap();
    let stacks: Vec<_> = sim
        .entities
        .render_states()
        .filter_map(|e| match e.kind {
            EntityKind::Dropped(s) => Some((s.count, s.meta)),
            _ => None,
        })
        .collect();
    assert_eq!(stacks, [(8, 0), (3, 0), (2, 1), (2, 0)]);
}

#[test]
fn fill_score_and_difficulty_commands_affect_simulation_state() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.execute_command("/fill 4 30 3 3 30 1 stone 5");
    for x in 3..=4 {
        for z in 1..=3 {
            let pos = p(x, 30, z);
            assert_eq!((sim.world.block(pos), sim.world.meta(pos)), (STONE, 5));
        }
    }
    sim.execute_command("/difficulty peaceful");
    assert_eq!(sim.world.difficulty, 0);
    sim.execute_command("/score set 12");
    sim.execute_command("/score add -2");
    assert_eq!(sim.player.score, 10);
    sim.player.health = 3;
    sim.execute_command("/heal");
    assert_eq!(sim.player.health, 20);
    sim.execute_command("/gamerule doInstantHealing true");
    sim.player.health = 3;
    sim.player.position = DVec3::new(1., 80., 1.);
    sim.inventory.slots[0] = Some(ItemStack::new(FOOD_VENISON_COOKED, 1));
    sim.step(InputFrame {
        use_pressed: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!((sim.player.health, sim.player.queued_healing()), (15, 0));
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
fn supported_machine_tiles_move_with_payload_and_jars_stay_in_world() {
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
            assert_eq!(s.world.block(pos), block);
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
