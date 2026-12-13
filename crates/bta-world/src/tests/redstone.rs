//! Scheduled ticks, redstone devices, rails and machines (w1-redstone-mech).
use super::*;
use crate::entities::WorldEntityKind;

/// A flat world with every chunk within `radius` chunks of the origin.
fn loaded(radius: i32) -> Sim {
    let mut sim = Sim::new(flat()).unwrap();
    sim.world
        .ensure_chunks(
            (-radius..=radius).flat_map(|x| (-radius..=radius).map(move |z| ChunkPos { x, z })),
        )
        .unwrap();
    sim
}
fn step(sim: &mut Sim, n: usize) {
    for _ in 0..n {
        sim.step(Default::default()).unwrap();
    }
}
fn dropped(sim: &Sim) -> Vec<ItemStack> {
    sim.entities
        .render_states()
        .filter_map(|e| match e.kind {
            EntityKind::Dropped(s) => Some(s),
            _ => None,
        })
        .collect()
}
fn falling(sim: &Sim) -> Option<(f64, f64)> {
    sim.entities
        .extended_entities()
        .find(|e| e.pose.kind == WorldEntityKind::FallingBlock)
        .map(|e| (e.pose.position.y, e.velocity.y))
}

// SCHED-07: sand falls on its own three-tick schedule. The entity appears at
// the block center with zero motion and removes the block on its first move.
#[test]
fn sand_falls_three_ticks_after_its_edit() {
    let mut sim = loaded(3);
    let sand = p(8, 20, 8);
    sim.world.set_block(sand, SAND, 3);
    step(&mut sim, 2);
    assert_eq!((sim.world.block(sand), falling(&sim)), (SAND, None));
    step(&mut sim, 1);
    assert_eq!(sim.world.block(sand), SAND);
    assert_eq!(falling(&sim), Some((20.5, 0.)));
    step(&mut sim, 1);
    assert_eq!(sim.world.block(sand), AIR);
    let (y, vy) = falling(&sim).unwrap();
    assert!((y - 20.46).abs() < 1e-9 && (vy + 0.0392).abs() < 1e-9);
    // The scheduled fall carries metadata 0, as in BlockLogicFallingBlock.
    step(&mut sim, 40);
    assert_eq!(
        (sim.world.block(p(8, 7, 8)), sim.world.meta(p(8, 7, 8))),
        (SAND, 0)
    );
}

// SCHED-04: with the eight-block neighborhood loaded but not the 32-block
// one, Java takes the instant path and writes the block into the first cell
// that stops it.
#[test]
fn sand_near_unloaded_chunks_takes_the_instant_path() {
    let mut sim = Sim::new(flat()).unwrap();
    sim.player.set_creative(true);
    let sand = p(8, 20, 8);
    let stop = p(8, 15, 8);
    sim.world.set_block(stop, STONE, 0);
    sim.world.set_block(sand, SAND, 0);
    step(&mut sim, 3);
    assert_eq!((sim.world.block(sand), sim.world.block(stop)), (AIR, SAND));
    assert_eq!(falling(&sim), None);
}

// SCHED-03: World.scheduleBlockUpdate drops entries whose eight-block
// neighborhood is not loaded.
#[test]
fn scheduling_requires_the_loaded_neighborhood() {
    let mut sim = Sim::new(flat()).unwrap();
    step(&mut sim, 1);
    // Chunks -1..=1 are loaded around the player; x = 41 reaches chunk 3.
    sim.world.ensure_chunk(ChunkPos { x: 2, z: 0 }).unwrap();
    let edge = p(41, 20, 8);
    let inside = p(20, 20, 8);
    for q in [edge, inside] {
        sim.world.set_block(q, SAND, 0);
    }
    step(&mut sim, 1);
    assert_eq!(sim.scheduled_deadline(edge, SAND), None);
    assert_eq!(sim.scheduled_deadline(inside, SAND), Some(4));
}

// SCHED-02: at most 1,000 scheduled updates run per tick, in deadline and
// creation order. The paired fixture updated 1,000 of 1,089 sources first.
#[test]
fn scheduled_updates_are_capped_at_one_thousand_per_tick() {
    let mut sim = loaded(4);
    let mut sources = Vec::new();
    for x in (-48..=48).step_by(3) {
        for z in (-48..=48).step_by(3) {
            let q = p(x, 20, z);
            sim.world.set_block(q, FLUID_WATER_FLOWING, 0);
            sources.push(q);
        }
    }
    assert_eq!(sources.len(), 1089);
    let wet = |sim: &Sim| {
        sources
            .iter()
            .filter(|q| sim.world.block(q.offset(Direction::Down)) == FLUID_WATER_FLOWING)
            .count()
    };
    step(&mut sim, 4);
    assert_eq!(wet(&sim), 0);
    step(&mut sim, 1);
    assert_eq!(wet(&sim), 1000);
    step(&mut sim, 1);
    assert_eq!(wet(&sim), 1089);
}

// SCHED-05: torches react to support loss in the edit's neighbor callback.
#[test]
fn unsupported_torches_drop_on_the_same_tick() {
    for id in [TORCH_COAL, REDSTONE_TORCH_IDLE, REDSTONE_TORCH_ACTIVE] {
        let mut sim = loaded(2);
        let torch = p(8, 20, 8);
        sim.world.set_block(torch.offset(Direction::Down), STONE, 0);
        sim.world.set_block(torch, id, 5);
        step(&mut sim, 1);
        assert_eq!(sim.world.block(torch), id, "{id}");
        sim.world.set_block(torch.offset(Direction::Down), AIR, 0);
        step(&mut sim, 1);
        assert_eq!(sim.world.block(torch), AIR, "{id}");
        let item = if id == TORCH_COAL {
            TORCH_COAL
        } else {
            REDSTONE_TORCH_ACTIVE
        };
        assert_eq!(dropped(&sim), [ItemStack::new(item, 1)], "{id}");
    }
}

// SCHED-06: BlockLogicTorchRedstone.onChunkLoad schedules a two-tick update,
// so an unpowered idle torch lights shortly after its chunk loads.
#[test]
fn idle_torch_lights_after_chunk_load() {
    let mut world = flat();
    let mut chunk = world.generator.generate(1, 0);
    let (x, z) = (4, 4);
    let section = chunk.sections[0].as_mut().unwrap();
    section.set_block(x, 7, z, REDSTONE_TORCH_IDLE);
    section.set_meta(x, 7, z, 5);
    world.insert_chunk(chunk, false);
    let mut sim = Sim::new(world).unwrap();
    let torch = p(16 + x as i32, 7, z as i32);
    step(&mut sim, 1);
    assert_eq!(sim.world.block(torch), REDSTONE_TORCH_IDLE);
    step(&mut sim, 1);
    assert_eq!(sim.world.block(torch), REDSTONE_TORCH_ACTIVE);
}

// RED-04: a pressed plate rechecks 20 ticks after it was pressed, not on
// global ticks divisible by 20.
#[test]
fn pressure_plate_releases_twenty_ticks_after_its_press() {
    let mut sim = loaded(1);
    let plate = p(2, 7, 2);
    sim.world.set_block(plate, 490, 0);
    sim.player.position = DVec3::new(9.5, 7., 9.5);
    step(&mut sim, 4);
    sim.player.position = DVec3::new(2.5, 7., 2.5);
    step(&mut sim, 1);
    assert_eq!(sim.world.meta(plate) & 1, 1);
    let pressed_at = sim.ticks;
    sim.player.position = DVec3::new(9.5, 7., 9.5);
    while sim.world.meta(plate) & 1 == 1 {
        step(&mut sim, 1);
        assert!(sim.ticks < 60);
    }
    assert_eq!(sim.ticks, pressed_at - 1 + 20);
}

// RED-29 / RED-27: a dead player neither presses plates nor trips sensors.
#[test]
fn dead_player_triggers_no_plate_or_sensor() {
    let mut sim = loaded(1);
    let plate = p(2, 7, 2);
    sim.world.set_block(plate, 492, 0);
    let sensor = p(2, 8, 5);
    sim.world.set_block(sensor, 500, Direction::North as u8);
    sim.player.position = DVec3::new(2.5, 7., 2.5);
    step(&mut sim, 1);
    assert_eq!(sim.world.meta(plate) & 1, 1);
    assert_eq!(sim.world.block(sensor), 501);
    sim.world.set_block(plate, 492, 0);
    sim.player.dead = true;
    step(&mut sim, 1);
    assert_eq!(sim.world.meta(plate) & 1, 0);
    assert_eq!(sim.world.block(sensor), 500);
}

// RED-28: a player-only plate counts the player riding an overlapping vehicle.
#[test]
fn player_plate_counts_the_rider_of_a_vehicle() {
    let mut sim = loaded(1);
    sim.player.position = DVec3::new(4.5, 7.0, 4.5);
    let plate = p(3, 7, 6);
    sim.world.set_block(plate, 492, 0);
    let boat = sim.entities.spawn_extended(
        WorldEntityKind::Boat,
        DVec3::new(4.5, 8.6, 6.0),
        DVec3::ZERO,
    );
    sim.step(InputFrame {
        yaw: Some(0.0),
        pitch: Some(0.0),
        use_pressed: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(sim.mounted_entity(), Some(boat));
    step(&mut sim, 30);
    let area = Aabb {
        min_x: 3.125,
        min_y: 7.,
        min_z: 6.125,
        max_x: 3.875,
        max_y: 7.125,
        max_z: 6.875,
    };
    assert!(!sim.player.bounds().intersects(&area));
    assert_eq!(sim.world.meta(plate) & 1, 1);
}

// RED-21 / RED-32: repeaters and timers drop when their floor goes away.
#[test]
fn repeater_and_timer_drop_without_support() {
    for (id, item) in [(REPEATER_IDLE, 16484), (512, 16524)] {
        let mut sim = loaded(1);
        let device = p(3, 12, 3);
        sim.world
            .set_block(device.offset(Direction::Down), STONE, 0);
        sim.world.set_block(device, id, 0);
        step(&mut sim, 1);
        assert_eq!(sim.world.block(device), id);
        sim.world.set_block(device.offset(Direction::Down), AIR, 0);
        step(&mut sim, 1);
        assert_eq!(sim.world.block(device), AIR);
        assert_eq!(dropped(&sim), [ItemStack::new(item, 1)]);
    }
}

// RED-31: TileEntityTimer uses Java's signed remainder of the world clock.
#[test]
fn timer_phase_uses_signed_world_time() {
    use crate::redstone::timer_meta;
    // A six-tick timer (delay index 2) at metadata 8.
    assert_eq!(timer_meta(8, -6), Some(10));
    assert_eq!(timer_meta(8, -12), Some(8));
    assert_eq!(timer_meta(8, 6), Some(10));
    assert_eq!(timer_meta(8, 12), Some(8));
    assert_eq!(timer_meta(8, -5), None);
    assert_eq!(timer_meta(8 | 0xf0, 7), None);
    assert_eq!(timer_meta(9 | 0xf0, 18), Some(11));
}

/// The signal-matrix fixture: weak and strong outputs of the block at
/// (8,10,8) and the aggregate `World.hasSignal` mask, one bit per side.
/// Mode 1 adds an active torch below; mode 2 adds full-power dust to the
/// west and north.
fn signal_masks(w: &mut World, mode: u8, id: u16, meta: u8) -> (u8, u8, u8) {
    use crate::redstone::{emits, signal};
    let at = p(8, 10, 8);
    let torch = if mode == 1 {
        REDSTONE_TORCH_ACTIVE
    } else {
        STONE
    };
    w.set_block(at.offset(Direction::Down), torch, 5);
    for d in [Direction::West, Direction::North] {
        let wire = if mode == 2 { REDSTONE_WIRE } else { AIR };
        w.set_block(at.offset(d), wire, 15);
    }
    w.set_block(at, id, meta);
    let mut masks = (0, 0, 0);
    for (i, side) in Direction::ALL.into_iter().enumerate() {
        masks.0 |= u8::from(emits(w, at, side, false, true)) << i;
        masks.1 |= u8::from(emits(w, at, side, true, true)) << i;
        masks.2 |= u8::from(signal(w, at, side, true)) << i;
    }
    masks
}

// RED-13 / RED-12 / RED-11 / RED-16 / RED-17 / RED-14: rows from the paired
// Java signal matrix, which Rust now reproduces.
#[test]
fn signal_sources_match_the_java_matrix() {
    let mut w = flat();
    // RED-13: redstone blocks emit weak and direct power on every side.
    assert_eq!(signal_masks(&mut w, 0, 434, 0), (63, 63, 63));
    // RED-12: lit redstone ore emits weak power on every side.
    for id in 400..=404 {
        assert_eq!(signal_masks(&mut w, 0, id, 0), (63, 0, 63), "{id}");
    }
    assert_eq!(signal_masks(&mut w, 0, 390, 0), (0, 0, 0));
    // RED-11: an active matcher emits perpendicular to its axis.
    assert_eq!(signal_masks(&mut w, 0, 1041, 0), (60, 0, 60));
    assert_eq!(signal_masks(&mut w, 0, 1041, 1), (51, 0, 51));
    assert_eq!(signal_masks(&mut w, 0, 1041, 2), (15, 0, 15));
    assert_eq!(signal_masks(&mut w, 0, 1040, 0), (0, 0, 0));
    // RED-16: a powered vertical conduit emits from both open faces.
    assert_eq!(signal_masks(&mut w, 0, 824, 17), (3, 3, 3));
    assert_eq!(signal_masks(&mut w, 0, 824, 19), (48, 48, 48));
    // RED-17: dust recomputes its connections instead of using a stale mask.
    assert_eq!(signal_masks(&mut w, 0, REDSTONE_WIRE, 17), (62, 62, 62));
    assert_eq!(signal_masks(&mut w, 2, REDSTONE_WIRE, 17), (42, 42, 42));
    // RED-14: pumpkins emit away from their facing and relay direct power
    // from any other side.
    for (meta, out) in [(0, 2), (1, 1), (2, 8), (3, 4), (4, 32), (5, 16)] {
        assert_eq!(signal_masks(&mut w, 0, 793, meta), (out, out, out));
    }
    assert_eq!(signal_masks(&mut w, 1, 793, 0), (2, 2, 2));
    assert_eq!(signal_masks(&mut w, 1, 793, 1), (1, 1, 63));
    assert_eq!(signal_masks(&mut w, 1, 793, 6), (0, 0, 63));
}

// RED-15: World.isBlockNormalCube decides which blocks relay direct power.
#[test]
fn normal_cubes_relay_direct_power() {
    use bta_core::registry::{BlockDef, BlockProperties};
    let def = |id: u16, material: &str| BlockDef {
        id,
        namespace_id: format!("test:{id}"),
        translation_key: String::new(),
        hardness: 1.,
        blast_resistance: 1.,
        light_block: 255,
        light_emission: 0,
        material: material.into(),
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
    let mut reg = bta_core::registry::RegistryBundle::default();
    for (id, material) in [
        (STONE, "stone"),
        (580, "explosive"),
        (731, "ice"),
        (500, "glass"),
        (824, "stone"),
    ] {
        let mut block = def(id, material);
        // Conduits are not cube shaped.
        block.is_cube_shaped = id != 824;
        reg.blocks.push(block);
        reg.block_properties.insert(
            id,
            BlockProperties {
                blocks_motion: true,
                ..Default::default()
            },
        );
    }
    let table = BlockTable::from_registry(&reg);
    assert!(table.is_normal_cube(STONE, 0));
    for id in [580, 731, 500, 824] {
        assert!(!table.is_normal_cube(id, 0), "{id}");
    }
    // Only double slabs are normal cubes.
    assert!(table.is_normal_cube(140, 1));
    assert!(!table.is_normal_cube(140, 0) && !table.is_normal_cube(140, 2));
    let mut w = flat();
    w.blocks = table;
    assert_eq!(signal_masks(&mut w, 1, 140, 1), (0, 0, 63));
    assert_eq!(signal_masks(&mut w, 1, 140, 0), (0, 0, 0));
    for id in [580, 731, 500, 824] {
        assert_eq!(signal_masks(&mut w, 1, id, 0), (0, 0, 0), "{id}");
    }
    assert_eq!(signal_masks(&mut w, 1, STONE, 0), (0, 0, 63));
}

// RED-13: a redstone block directly powers the stone a torch hangs on.
#[test]
fn redstone_block_turns_off_a_torch_through_stone() {
    let mut sim = loaded(1);
    let stone = p(4, 12, 4);
    let torch = stone.offset(Direction::Up);
    sim.world.set_block(stone, STONE, 0);
    sim.world.set_block(torch, REDSTONE_TORCH_ACTIVE, 5);
    step(&mut sim, 4);
    assert_eq!(sim.world.block(torch), REDSTONE_TORCH_ACTIVE);
    sim.world.set_block(stone.offset(Direction::West), 434, 0);
    step(&mut sim, 4);
    assert_eq!(sim.world.block(torch), REDSTONE_TORCH_IDLE);
}

/// A simulation whose player at (3.5, 7, 3.5) faces the block at (3, 8, 5).
fn facing_ore(id: u16) -> (Sim, BlockPos) {
    let mut sim = loaded(1);
    sim.player.position = DVec3::new(3.5, 7., 3.5);
    let ore = p(3, 8, 5);
    sim.world.set_block(ore, id, 0);
    step(&mut sim, 1);
    (sim, ore)
}

// RED-22: using redstone ore lights it and schedules its return.
#[test]
fn using_redstone_ore_lights_it() {
    let (mut sim, ore) = facing_ore(390);
    let events = sim
        .step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(sim.world.block(ore), 400);
    let back = sim.scheduled_deadline(ore, 400).unwrap();
    assert!((sim.ticks - 1 + 30..sim.ticks - 1 + 210).contains(&back));
    let fizzes = events
        .iter()
        .filter(|e| matches!(e, SimEvent::WorldSound { key, .. } if *key == "random.fizz"));
    assert_eq!(fizzes.count(), 2);
    while sim.ticks < back {
        assert_eq!(sim.world.block(ore), 400);
        step(&mut sim, 1);
    }
    assert_eq!(sim.world.block(ore), 390);
}

// RED-25: the first hit of a non-instant dig lights redstone ore.
#[test]
fn hitting_redstone_ore_lights_it() {
    let (mut sim, ore) = facing_ore(390);
    sim.step(InputFrame {
        attack_held: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(sim.world.block(ore), 400);
    assert!(sim.scheduled_deadline(ore, 400).is_some());
}

// RED-12: walking over redstone ore lights it.
#[test]
fn walking_on_redstone_ore_lights_it() {
    let mut sim = loaded(1);
    sim.player.position = DVec3::new(3.5, 7., 3.5);
    for z in 3..12 {
        sim.world.set_block(p(3, 6, z), 390, 0);
    }
    for _ in 0..20 {
        sim.step(InputFrame {
            yaw: Some(0.),
            forward: 1.,
            ..Default::default()
        })
        .unwrap();
    }
    assert!((3..12).any(|z| sim.world.block(p(3, 6, z)) == 400));
}

// RED-11: a matcher compares the blocks at either end of its axis two ticks
// after a neighbor changes.
#[test]
fn matcher_compares_the_blocks_on_its_axis() {
    let mut sim = loaded(1);
    let matcher = p(4, 12, 4);
    // Metadata 2 puts the axis on X.
    sim.world.set_block(matcher, 1040, 2);
    sim.world
        .set_block(matcher.offset(Direction::West), STONE, 0);
    sim.world
        .set_block(matcher.offset(Direction::East), STONE, 0);
    step(&mut sim, 1);
    assert_eq!(sim.world.block(matcher), 1040);
    step(&mut sim, 1);
    assert_eq!(sim.world.block(matcher), 1041);
    // Different blocks no longer match.
    sim.world
        .set_block(matcher.offset(Direction::East), DIRT, 0);
    step(&mut sim, 2);
    assert_eq!(sim.world.block(matcher), 1040);
    // Pressure plates compare only their pressed bit.
    sim.world.set_block(matcher.offset(Direction::West), 490, 2);
    sim.world.set_block(matcher.offset(Direction::East), 490, 4);
    step(&mut sim, 3);
    assert_eq!(sim.world.block(matcher), 1041);
}

// RED-06: a piston also reads the cell above each neighbor.
#[test]
fn piston_reads_power_above_its_neighbors() {
    let mut sim = loaded(1);
    let piston = p(4, 12, 4);
    // An east-facing piston (metadata 5) with a plank ahead.
    sim.world.set_block(piston, 520, 5);
    sim.world
        .set_block(piston.offset(Direction::East), PLANKS_OAK, 0);
    step(&mut sim, 2);
    assert_eq!(sim.world.block(piston.offset(Direction::East)), PLANKS_OAK);
    sim.world
        .set_block(piston.offset(Direction::West).offset(Direction::Up), 434, 0);
    step(&mut sim, 4);
    assert_eq!(
        sim.world
            .block(piston.offset(Direction::East).offset(Direction::East)),
        PLANKS_OAK
    );
}

// RED-26: a trapdoor closed by hand while powered reopens when another
// source appears, because Java compares the power with the open bit.
#[test]
fn closed_powered_trapdoor_reopens_on_a_new_source() {
    let mut sim = loaded(1);
    let door = p(4, 12, 4);
    sim.world.set_block(door, 570, 0);
    sim.world.set_block(door.offset(Direction::West), 434, 0);
    step(&mut sim, 2);
    assert_eq!(sim.world.meta(door) & 4, 4);
    sim.world.set_block(door, 570, 0);
    step(&mut sim, 2);
    assert_eq!(sim.world.meta(door) & 4, 0);
    sim.world.set_block(door.offset(Direction::East), 434, 0);
    step(&mut sim, 2);
    assert_eq!(sim.world.meta(door) & 4, 4);
}

/// Load one stack into an east-facing dispenser, power it with a lever and
/// run five ticks. Returns the simulation and the dispenser position.
fn dispense_once(stack: Option<ItemStack>) -> (Sim, BlockPos, Vec<(BlockPos, &'static str)>) {
    use crate::containers::Container;
    let mut sim = loaded(2);
    let d = p(4, 7, 6);
    sim.world.set_block(d, DISPENSER, 5);
    let mut slots = [None; 9];
    slots[0] = stack;
    sim.world.set_container(d, Container::Dispenser(slots));
    sim.drain_particles();
    sim.world
        .set_block(d.offset(Direction::West), LEVER_COBBLE_STONE, 21);
    let mut sounds = Vec::new();
    for _ in 0..5 {
        sim.step(Default::default()).unwrap();
        sounds.extend_from_slice(sim.interaction_sounds());
    }
    (sim, d, sounds)
}
fn dispenser_slot(sim: &Sim, d: BlockPos) -> Option<ItemStack> {
    match sim.world.container(d) {
        Some(crate::containers::Container::Dispenser(slots)) => slots[0],
        _ => None,
    }
}
fn extended(sim: &Sim, kind: WorldEntityKind) -> Vec<crate::entities::WorldEntity> {
    sim.entities
        .extended_entities()
        .filter(|e| e.pose.kind == kind)
        .collect()
}

// RED-08: an explosive charge is fired as a cannonball.
#[test]
fn dispenser_fires_explosive_charges() {
    let (sim, d, _) = dispense_once(Some(ItemStack::new(16505, 2)));
    assert_eq!(extended(&sim, WorldEntityKind::Cannonball).len(), 1);
    assert_eq!(dispenser_slot(&sim, d), Some(ItemStack::new(16505, 1)));
    assert!(dropped(&sim).is_empty());
}

// RED-19: purple and flaming arrows are ejected, not fired.
#[test]
fn dispenser_ejects_purple_and_flaming_arrows() {
    for id in [16517, 16568] {
        let (sim, _, _) = dispense_once(Some(ItemStack::new(id, 1)));
        assert_eq!(dropped(&sim), [ItemStack::new(id, 1)], "{id}");
        assert!(
            sim.entities.extended_entities().all(|e| !matches!(
                e.pose.kind,
                WorldEntityKind::PurpleArrow | WorldEntityKind::FlamingArrow
            )),
            "{id}"
        );
    }
}

// RED-24: the endless quiver fires a purple arrow and stays.
#[test]
fn dispenser_fires_from_the_endless_quiver() {
    let (sim, d, _) = dispense_once(Some(ItemStack::new(16501, 1)));
    assert_eq!(extended(&sim, WorldEntityKind::PurpleArrow).len(), 1);
    assert_eq!(dispenser_slot(&sim, d), Some(ItemStack::new(16501, 1)));
    assert!(dropped(&sim).is_empty());
}

// RED-33: a quiver fires one stored arrow until its metadata reaches 192.
#[test]
fn dispenser_fires_from_a_quiver() {
    let mut quiver = ItemStack::new(16508, 1);
    quiver.meta = 10;
    let (sim, d, _) = dispense_once(Some(quiver));
    assert_eq!(extended(&sim, WorldEntityKind::Arrow).len(), 1);
    quiver.meta = 11;
    assert_eq!(dispenser_slot(&sim, d), Some(quiver));
    quiver.meta = 192;
    let (sim, d, _) = dispense_once(Some(quiver));
    assert!(extended(&sim, WorldEntityKind::Arrow).is_empty());
    assert_eq!(dispenser_slot(&sim, d), Some(quiver));
    assert!(dropped(&sim).is_empty());
}

// RED-18: a spawner wand spawns its mob (a pig by default) and stays.
#[test]
fn dispenser_uses_a_spawner_wand() {
    let (sim, d, _) = dispense_once(Some(ItemStack::new(16536, 1)));
    let pigs = sim
        .entities
        .render_states()
        .filter(|e| e.kind == EntityKind::Passive(crate::entities::MobKind::Pig))
        .count();
    assert_eq!(pigs, 1);
    assert_eq!(dispenser_slot(&sim, d), Some(ItemStack::new(16536, 1)));
    assert!(dropped(&sim).is_empty());
}

// RED-09: arrows carry a six-fold heading scatter and ejected items a
// random speed, so neither leaves along the bare axis.
#[test]
fn dispenser_output_is_scattered() {
    let (sim, _, _) = dispense_once(Some(ItemStack::new(16390, 1)));
    let arrow = &extended(&sim, WorldEntityKind::Arrow)[0];
    assert_ne!(arrow.velocity.z, 0.);
    // The old fixed ejection velocity had no sideways part.
    let (sim, d, _) = dispense_once(Some(ItemStack::new(DIRT, 1)));
    let z = sim
        .entities
        .render_states()
        .find(|e| matches!(e.kind, EntityKind::Dropped(_)))
        .map(|e| e.position.z)
        .unwrap();
    assert_ne!(z, f64::from(d.z) + 0.5);
}

// RED-20: distinct cues for empty, ejecting and firing activations, and
// smoke for nonempty ones.
#[test]
fn dispenser_sounds_and_smoke() {
    let (mut sim, d, sounds) = dispense_once(None);
    assert!(sounds.contains(&(d, "tile.dispenser.click")));
    assert!(
        !sim.drain_particles()
            .iter()
            .any(|e| matches!(e.kind, crate::sim::ParticleKind::DirectionalSmoke { .. }))
    );
    let (mut sim, d, sounds) = dispense_once(Some(ItemStack::new(DIRT, 1)));
    assert!(sounds.contains(&(d, "tile.dispenser.eject")));
    let smoke = sim
        .drain_particles()
        .iter()
        .filter(|e| matches!(e.kind, crate::sim::ParticleKind::DirectionalSmoke { .. }))
        .count();
    assert_eq!(smoke, 10);
    let (_, d, sounds) = dispense_once(Some(ItemStack::new(16390, 1)));
    assert!(sounds.contains(&(d, "tile.dispenser.fire")));
}

// RED-23: sneaking with an item in hand skips note-block and timer use.
#[test]
fn sneaking_with_an_item_skips_note_block_and_timer_use() {
    // Use changes the pitch of a note block and the delay bits of a timer.
    for (id, meta, mask) in [(NOTE_BLOCK, 0, 63), (512, 0, 12)] {
        let (mut sim, block) = facing_ore(id);
        sim.world.set_block(block, id, meta);
        sim.world.set_block(block.offset(Direction::Down), STONE, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(16390, 1));
        let sneak = InputFrame {
            sneak: true,
            // Low enough to hit the timer's thin box.
            pitch: Some(10.),
            ..Default::default()
        };
        sim.step(sneak.clone()).unwrap();
        sim.step(InputFrame {
            use_pressed: true,
            ..sneak.clone()
        })
        .unwrap();
        assert_eq!(sim.world.meta(block) & mask, meta, "{id} with an item");
        // An empty hand still uses the block while sneaking.
        sim.inventory.slots[0] = None;
        sim.step(InputFrame {
            use_pressed: true,
            ..sneak
        })
        .unwrap();
        assert_ne!(sim.world.meta(block) & mask, meta, "{id} empty-handed");
    }
}

// BLOCK-19: isSolidRender() is true, isCubeShaped() is false.
#[test]
fn closed_conduit_insulates_a_strong_signal() {
    let mut sim = loaded(0);
    let pos = p(8, 9, 8);
    sim.world
        .set_block(pos.offset(Direction::Down), REDSTONE_TORCH_ACTIVE, 5);
    sim.world.set_block(pos, STONE, 0);
    assert!(crate::redstone::signal(
        &sim.world,
        pos,
        Direction::West,
        true
    ));
    for data in [0, 240] {
        sim.world.set_block(pos, crate::redstone::CONDUIT, data);
        assert!(sim.world.blocks.is_opaque(crate::redstone::CONDUIT));
        assert!(!crate::redstone::signal(
            &sim.world,
            pos,
            Direction::West,
            true
        ));
    }
}

/// WORLD-19: a piston works up to the storage height, above the Default
/// Overworld's 128 blocks of terrain, and not through its top.
#[test]
fn pistons_push_above_the_terrain_height() {
    for (y, up, pushed) in [(135, false, true), (127, true, true), (254, true, false)] {
        let mut w = World::new(12345, WorldType::OverworldDefault);
        w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
        let dir = if up { Direction::Up } else { Direction::East };
        let base = p(4, y, 4);
        let ahead = base.offset(dir);
        for q in [base, ahead, ahead.offset(dir)] {
            w.set_block(q, 0, 0);
        }
        w.set_block(ahead, PLANKS_OAK, 0);
        assert_eq!(
            crate::redstone::piston_push_length(&w, base, dir),
            pushed.then_some(1),
            "{y}"
        );
    }
}
