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
    sim.player.creative = true;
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
    let plate = p(4, 7, 6);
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
        min_x: 4.125,
        min_y: 7.,
        min_z: 6.125,
        max_x: 4.875,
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
