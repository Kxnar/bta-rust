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
fn seasonal_cycle_and_tints() {
    use crate::seasons::{SEASON_TICKS, Season};
    let mut s = SeasonState {
        time: SEASON_TICKS / 2,
    };
    assert_eq!(s.season(), Season::Spring);
    assert_eq!(s.day_length(), 0.5);
    s.time += SEASON_TICKS;
    assert_eq!(s.season(), Season::Summer);
    assert_eq!(s.day_length(), 0.6);
    s.time = SEASON_TICKS * 3 + SEASON_TICKS / 2;
    assert_eq!(s.season(), Season::Winter);
    assert_eq!(s.day_length(), 0.3);
    let colors = [0xff0000, 0x00ff00, 0x0000ff, 0x000000].map(|v| vec![v; 65536]);
    assert_eq!(
        s.tint(colors.each_ref().map(Vec::as_slice), 0.5, 0.5),
        Some([0, 0, 0])
    );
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
    assert_eq!(state.position, DVec3::new(14.5, 14.92, -5.5));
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
