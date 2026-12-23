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
fn scheduled_updates_sand_and_torches() {
    {
        // Each cell a change can notify is visited once: the neighbors of the neighbors.
        let around = |p: BlockPos| std::iter::once(p).chain(Direction::ALL.map(|d| p.offset(d)));
        let center = p(-1, 64, 15);
        let expected: std::collections::BTreeSet<_> = around(center).flat_map(around).collect();
        let cells: Vec<_> = crate::redstone::notified_cells(center).collect();
        assert_eq!(cells.len(), expected.len());
        assert_eq!(
            cells.into_iter().collect::<std::collections::BTreeSet<_>>(),
            expected
        );
    }
    {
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
    {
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
    {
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
    {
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
    {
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
    {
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
}

// RED-29 / RED-27: a dead player neither presses plates nor trips sensors.
#[test]
fn plates_timers_and_sneak_use() {
    {
        // Loading a supported powered repeater is not a power update.
        let mut source = flat();
        let pos = p(8, 7, 8);
        source.set_block(pos, REPEATER_ACTIVE, 0);
        let mut world = World::new(12345, WorldType::Flat);
        world.insert_chunk(source.chunk_data(pos.chunk()).unwrap(), false);
        world
            .ensure_chunks((-1..=1).flat_map(|x| (-1..=1).map(move |z| ChunkPos { x, z })))
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        step(&mut sim, 4);
        assert_eq!(sim.world.block(pos), REPEATER_ACTIVE);
    }
    {
        // Java Debug grid across the repeater/timer chunk boundary.
        let mut world = World::new(801, WorldType::Debug);
        world
            .ensure_chunks((62..=65).flat_map(|x| (3..=6).map(move |z| ChunkPos { x, z })))
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        for tick in 1..=16 {
            step(&mut sim, 1);
            for m in 32..48 {
                let delay = 2 * (1 + (m >> 2 & 3));
                for id in 510..=512 {
                    let pos = p(id * 2, 0, m * 2);
                    // The first timer also reaches the previous group's last cell.
                    let removed =
                        (tick >= delay || (m == 47 && tick >= 2)) && (id == 512 || m % 4 == 3);
                    let expected = if removed {
                        (AIR, 0)
                    } else {
                        (id as u16, m as u8)
                    };
                    assert_eq!(
                        (sim.world.block(pos), sim.world.meta(pos)),
                        expected,
                        "tick {tick} at {pos:?}"
                    );
                }
            }
        }
    }
    {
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
    {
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
    {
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
    {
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
fn redstone_signals_ore_and_matchers() {
    {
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
    {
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
    {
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
    {
        let (mut sim, ore) = facing_ore(390);
        sim.step(InputFrame {
            attack_held: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.world.block(ore), 400);
        assert!(sim.scheduled_deadline(ore, 400).is_some());
    }
    {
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
    {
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

// RED-06: a piston also reads the cell above each neighbor.
#[test]
fn pistons_and_trapdoors_redstone_response() {
    {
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
    {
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
    {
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
fn dispenser_dispatch_and_feedback() {
    {
        let (sim, d, _) = dispense_once(Some(ItemStack::new(16505, 2)));
        assert_eq!(extended(&sim, WorldEntityKind::Cannonball).len(), 1);
        assert_eq!(dispenser_slot(&sim, d), Some(ItemStack::new(16505, 1)));
        assert!(dropped(&sim).is_empty());
    }
    {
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
    {
        let (sim, d, _) = dispense_once(Some(ItemStack::new(16501, 1)));
        assert_eq!(extended(&sim, WorldEntityKind::PurpleArrow).len(), 1);
        assert_eq!(dispenser_slot(&sim, d), Some(ItemStack::new(16501, 1)));
        assert!(dropped(&sim).is_empty());
    }
    {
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
    {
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
    {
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
    {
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
}

// Wiki: Conduit, Redstone Dust and Spike Trap. A mixed line crosses a chunk
// boundary, powers a device on its open end and discharges when disconnected.
#[test]
fn conduit_line_attenuates_and_releases_spikes() {
    let mut sim = loaded(2);
    let at = |x| p(x, 12, 5);
    for x in 1..=16 {
        sim.world.set_block(at(x).offset(Direction::Down), STONE, 0);
        let (id, m) = if (5..=6).contains(&x) {
            (REDSTONE_WIRE, 0)
        } else {
            (824, 3)
        };
        sim.world.set_block(at(x), id, m);
    }
    let spikes = at(16);
    let closed = at(2).offset(Direction::North);
    sim.world.set_block(closed, 850, 0);
    sim.world.set_block(at(0), 434, 0);
    step(&mut sim, 1);
    for x in 1..=16 {
        let m = sim.world.meta(at(x));
        let power = if (5..=6).contains(&x) { m & 15 } else { m >> 4 };
        assert_eq!(power, (16 - x) as u8, "hop {x}");
    }
    assert_eq!(sim.world.block(closed), 850);
    sim.world.set_block(spikes, 550, 6);
    step(&mut sim, 1);
    assert_eq!(sim.world.meta(spikes), 7);
    for (state, expected) in [(2, 6), (3, 7)] {
        sim.world.set_block(at(4), 824, state);
        step(&mut sim, 1);
        assert_eq!(sim.world.meta(spikes), expected);
    }
    sim.world.set_block(at(0), AIR, 0);
    step(&mut sim, 1);
    assert_eq!(sim.world.meta(spikes), 6);
    assert_eq!(sim.world.meta(at(1)), 3);
}

// Wiki: Matcher. Rails compare shape and power, chests compare size and dye.
#[test]
fn matcher_ignores_rail_and_chest_facing() {
    let mut sim = loaded(2);
    let eye = p(8, 12, 8);
    sim.world.set_block(eye, 1040, 2);
    for d in [Direction::West, Direction::East] {
        sim.world
            .set_block(eye.offset(d).offset(Direction::Down), STONE, 0);
    }
    for (id, left, right, active) in [
        (540, 0, 1, true),
        (540, 1, 6, false),
        (540, 6, 9, true),
        (541, 0, 1, true),
        (542, 0, 1, true),
        (682, 0, 3, true),
        (682, 0, 8, false),
        (683, 0x14, 0x18, true),
        (683, 0x14, 0x28, false),
    ] {
        if id == 682 || id == 683 {
            // Complete the outer halves so neighbor events keep the double chests intact.
            if left & 12 != 0 {
                sim.world.set_block(p(6, 12, 8), id, left ^ 12);
            }
            if right & 12 != 0 {
                sim.world.set_block(p(10, 12, 8), id, right ^ 12);
            }
        }
        sim.world.set_block(eye.offset(Direction::West), id, left);
        sim.world.set_block(eye.offset(Direction::East), id, right);
        step(&mut sim, 3);
        assert_eq!(sim.world.block(eye) == 1041, active, "{id} {left} {right}");
    }
}

// 8.0.1 Blocks registers Mob for stone and Player for cobble, the reverse
// of the wiki descriptions. Wood accepts nonliving entities as well.
#[test]
fn pressure_plate_material_filters() {
    let mut sim = loaded(2);
    sim.player.position = DVec3::new(2.5, 7., 2.5);
    let plates = (490..=493).chain(1100..=1105).chain(1110..=1119);
    for (i, id) in plates.enumerate() {
        let x = 4 + i as i32;
        sim.world.set_block(p(x, 7, 5), id, 0);
        sim.world.set_block(p(x, 7, 9), id, 0);
        sim.entities.spawn_extended(
            WorldEntityKind::Mob(crate::entities::MobSpecies::Pig),
            DVec3::new(x as f64 + 0.5, 7., 5.5),
            DVec3::ZERO,
        );
        sim.entities.spawn(
            EntityKind::Dropped(ItemStack::new(STONE, 1)),
            DVec3::new(x as f64 + 0.5, 7.05, 9.5),
            DVec3::ZERO,
        );
    }
    step(&mut sim, 1);
    for (i, id) in (490..=493)
        .chain(1100..=1105)
        .chain(1110..=1119)
        .enumerate()
    {
        let x = 4 + i as i32;
        assert_eq!(
            sim.world.meta(p(x, 7, 5)) & 1 != 0,
            !matches!(id, 492 | 1100..=1105),
            "pig on {id}"
        );
        assert_eq!(
            sim.world.meta(p(x, 7, 9)) & 1 != 0,
            matches!(id, 491 | 493),
            "item on {id}"
        );
    }
}

// Wooden Button's article lists 20 ticks, but BlockLogicButtonPlanksOak
// overrides tickDelay to 10 for both unpainted and painted wood.
#[test]
fn button_release_times_and_paint() {
    let mut sim = loaded(2);
    let buttons = (470..=472).chain(1120..=1129);
    for (x, id) in buttons.clone().enumerate() {
        let pos = p(x as i32 + 1, 7, 12);
        sim.world
            .set_block(pos, id, if id == 472 { 0xae } else { 14 });
    }
    for tick in [9, 10, 19, 20] {
        let elapsed = sim.ticks as usize;
        step(&mut sim, tick - elapsed);
        for (x, id) in buttons.clone().enumerate() {
            let pos = p(x as i32 + 1, 7, 12);
            let delay = if matches!(id, 471 | 472) { 10 } else { 20 };
            let idle = if id == 472 { 0xa6 } else { 6 };
            assert_eq!(
                sim.world.meta(pos),
                idle | if tick < delay { 8 } else { 0 },
                "{id} at {tick}"
            );
        }
    }
}

#[test]
fn motion_sensor_glass_extends_range_but_stone_blocks_it() {
    let mut sim = loaded(1);
    let sensor = p(2, 8, 2);
    sim.world.set_block(sensor, 500, Direction::East as u8);
    for (lens, distance, expected) in [
        (AIR, 4, 501),
        (AIR, 5, 500),
        (GLASS, 8, 501),
        (GLASS, 9, 500),
        (STONE, 2, 500),
    ] {
        sim.world.set_block(sensor.offset(Direction::East), lens, 0);
        sim.player.position = DVec3::new(2.5 + distance as f64, 7., 2.5);
        step(&mut sim, 1);
        assert_eq!(sim.world.block(sensor), expected, "{lens} at {distance}");
    }
}

// Minecart with Chest: sneak-use removes the chest, not its cargo. Putting
// it back into another cart must preserve both ends of the inventory.
#[test]
fn minecart_chest_transfer_preserves_slots() {
    let mut sim = loaded(1);
    let src = sim.spawn_storage_minecart(DVec3::new(3.5, 7.5, 5.5));
    let dst = sim.entities.spawn_extended(
        WorldEntityKind::Minecart,
        DVec3::new(6.5, 7.5, 5.5),
        DVec3::ZERO,
    );
    let mut items = [None; 27];
    items[0] = Some(ItemStack::new(434, 4));
    items[26] = Some(ItemStack::new(16459, 15));
    assert!(sim.set_cart_slots(src, items));
    sim.inventory.slots[0] = None;
    sim.player.crouched = true;
    assert!(sim.use_actor(src, WorldEntityKind::Minecart));
    assert_eq!(sim.cart_slots(src), None);
    assert!(sim.use_actor(dst, WorldEntityKind::Minecart));
    assert_eq!(sim.cart_slots(dst), Some(items));
    assert!(sim.player.held_object.is_none());
}

#[test]
fn vertical_conduit_drives_dust_only_through_open_port() {
    let mut sim = loaded(1);
    let dust = p(8, 7, 8);
    let link = dust.offset(Direction::Up);
    sim.world.set_block(dust, REDSTONE_WIRE, 0);
    sim.world.set_block(link.offset(Direction::Up), 434, 0);
    for (shape, strength) in [(1, 14), (2, 0), (8, 0)] {
        sim.world.set_block(link, 824, shape);
        step(&mut sim, 1);
        assert_eq!(sim.world.meta(dust) & 15, strength);
    }
}

// BlockLogicConduit.isEquivalent compares actual input levels for powered
// caps even though the saved state has only one bit left for power.
#[test]
fn matcher_reads_capped_conduit_strength() {
    let mut sim = loaded(1);
    let eye = p(8, 7, 8);
    sim.world.set_block(eye, 1040, 2);
    for x in [7, 9] {
        sim.world.set_block(p(x, 7, 8), 824, 0x30); // North port
        sim.world.set_block(p(x, 7, 7), REDSTONE_WIRE, 0);
        sim.world.set_block(p(x, 7, 6), 434, 0);
    }
    step(&mut sim, 3);
    assert_eq!(sim.world.block(eye), 1041);
    sim.world.set_block(p(9, 7, 6), REDSTONE_WIRE, 0);
    sim.world.set_block(p(9, 7, 5), 434, 0);
    step(&mut sim, 3);
    assert_eq!(sim.world.meta(p(7, 7, 8)), 0xb0);
    assert_eq!(sim.world.meta(p(9, 7, 8)), 0xb0);
    assert_eq!(sim.world.block(eye), 1040);
}

// Steel Piston: a single block trapped against obsidian is crushed rather
// than launched. Check the item entity, including charcoal's coal subtype.
#[test]
fn steel_piston_crush_drops() {
    for (piston, block, item, meta) in [
        (524, LOG_SCORCHED, COAL, 1),
        (520, LOG_SCORCHED, LOG_SCORCHED, 0),
        (521, LOG_SCORCHED, LOG_SCORCHED, 0),
        (524, COBBLE_STONE, GRAVEL, 0),
        (524, 18, GRAVEL, 0),
        (524, COBBLE_NETHERRACK, COBBLE_NETHERRACK, 0),
        (524, GRAVEL, SAND, 0),
        (524, SANDSTONE, SAND, 0),
        (524, 1086, 1085, 0),
        (524, 1033, 741, 0),
        (524, 811, 810, 0),
    ] {
        let mut sim = loaded(1);
        sim.world
            .set_block(p(8, 12, 8), piston, Direction::East as u8);
        sim.world.set_block(p(9, 12, 8), block, 0);
        sim.world.set_block(p(10, 12, 8), OBSIDIAN, 0);
        sim.world.set_block(p(7, 12, 8), 434, 0);
        step(&mut sim, 1);
        let drops = dropped(&sim);
        assert_eq!(drops.len(), 1, "{piston} crushing {block}");
        assert_eq!(
            (drops[0].id, drops[0].meta),
            (item, meta),
            "{piston} crushing {block}"
        );
        let limit = if matches!(block, SANDSTONE | 1086) {
            2
        } else {
            1
        };
        assert!((1..=limit).contains(&drops[0].count));
    }
}
