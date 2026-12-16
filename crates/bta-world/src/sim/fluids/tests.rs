use super::*;

const ORIGIN: BlockPos = BlockPos { x: 8, y: 78, z: 8 };

fn scene(kind: WorldType) -> Sim {
    let mut sim = Sim::new(World::new(71921, kind)).unwrap();
    // World.scheduleBlockUpdate needs every chunk within eight blocks.
    sim.world
        .ensure_chunks((-1..=1).flat_map(|x| (-1..=1).map(move |z| crate::ChunkPos { x, z })))
        .unwrap();
    for x in 0..16 {
        for z in 0..16 {
            sim.world.set_block(BlockPos { x, y: 77, z }, STONE, 0);
            for y in 78..=79 {
                sim.world.set_block(BlockPos { x, y, z }, AIR, 0);
            }
        }
    }
    sim.world.take_changes();
    sim
}

fn block(sim: &Sim, p: BlockPos) -> (u16, u8) {
    (sim.world.block(p), sim.world.meta(p))
}

#[test]
fn acid_and_magma_fluid_contacts() {
    {
        let mut sim = Sim::new(World::new(801, WorldType::Debug)).unwrap();
        sim.world
            .ensure_chunks((131..=133).flat_map(|x| (17..=19).map(move |z| ChunkPos { x, z })))
            .unwrap();
        let cell = |x, z| BlockPos { x, y: 0, z };
        sim.ticks = 1;
        sim.scheduled_blocks();
        assert_eq!(block(&sim, cell(2124, 290)), (FLUID_ACID_FLOWING, 145));
        sim.ticks = 40;
        sim.scheduled_blocks();
        assert_eq!(block(&sim, cell(2124, 290)), (AIR, 0));
        assert_eq!(block(&sim, cell(2126, 290)), (FLUID_ACID_STILL, 145));
        assert_eq!(block(&sim, cell(2124, 288)), (FLUID_ACID_STILL, 144));
        assert_eq!(block(&sim, cell(2125, 288)), (AIR, 0));

        let mut saved = sim.world.generator.generate(132, 20);
        sim.world.generator.decorate(&mut saved);
        assert!(saved.terrain_populated);
        sim.world.insert_chunk(saved, false);
        assert!(!sim.world.take_changes().contains(&cell(2124, 322)));
    }
    {
        for (kind, delay, depth) in [(WorldType::Empty, 40, 2), (WorldType::Nether, 25, 1)] {
            let mut sim = scene(kind);
            sim.world.set_block(ORIGIN, FLUID_ACID_FLOWING, 0);
            let east = ORIGIN.offset(Direction::East);
            for tick in 1..delay {
                sim.ticks = tick;
                sim.scheduled_blocks();
                assert_eq!(block(&sim, east), (AIR, 0));
            }
            sim.ticks = delay;
            sim.scheduled_blocks();
            assert_eq!(block(&sim, ORIGIN), (FLUID_ACID_FLOWING, 0));
            assert_eq!(block(&sim, east), (FLUID_ACID_FLOWING, depth));
        }
    }
    {
        for (kind, contact, depth, expected) in [
            (WorldType::Empty, FLUID_WATER_STILL, 0, SULFUR),
            (WorldType::Empty, FLUID_LAVA_STILL, 0, BRIMTHAW),
            (WorldType::Empty, FLUID_LAVA_STILL, 2, GRANITE),
            (WorldType::Empty, FLUID_WATER_STILL, 4, STONE),
            (WorldType::Empty, FLUID_WATER_STILL, 8, BASALT),
            (WorldType::Nether, FLUID_WATER_STILL, 0, BRIMTHAW),
            (WorldType::Nether, FLUID_LAVA_STILL, 2, BRIMSTONE),
        ] {
            let mut sim = scene(kind);
            sim.world.set_block(ORIGIN, FLUID_ACID_FLOWING, depth);
            sim.world
                .set_block(ORIGIN.offset(Direction::West), contact, 0);
            sim.neighborhood_fluids(ORIGIN, false);
            assert_eq!(block(&sim, ORIGIN), (expected, 0));
        }
        let mut sim = scene(WorldType::Empty);
        sim.world.set_block(ORIGIN, FLUID_WATER_FLOWING, 1);
        sim.world
            .set_block(ORIGIN.offset(Direction::Down), FLUID_ACID_STILL, 0);
        sim.neighborhood_fluids(ORIGIN, false);
        assert_eq!(block(&sim, ORIGIN), (FLUID_WATER_FLOWING, 1));
        sim.world
            .set_block(ORIGIN.offset(Direction::Up), FLUID_ACID_STILL, 0);
        sim.neighborhood_fluids(ORIGIN, false);
        assert_eq!(block(&sim, ORIGIN), (LIMESTONE, 0));
    }
    {
        let mut sim = scene(WorldType::Empty);
        for (id, product, blocker) in [
            (MAGMA, FLUID_LAVA_FLOWING, FLUID_ACID_STILL),
            (BRIMTHAW, FLUID_ACID_FLOWING, FLUID_LAVA_STILL),
        ] {
            for face in Direction::ALL {
                for adjacent in [product, product + 1] {
                    for opposite in [AIR, FLUID_WATER_STILL, blocker, product] {
                        sim.world.set_block(ORIGIN, id, 0);
                        sim.world.set_block(ORIGIN.offset(face), adjacent, 0);
                        sim.world
                            .set_block(ORIGIN.offset(face.opposite()), opposite, 0);
                        sim.scheduled_update(ORIGIN, id, &mut Vec::new());
                        let expected = if opposite == AIR || opposite == product {
                            product
                        } else {
                            id
                        };
                        assert_eq!(block(&sim, ORIGIN), (expected, 0));
                        if expected == product {
                            assert_eq!(sim.world.block(ORIGIN.offset(face)), product);
                            assert!(sim.scheduled_deadline(ORIGIN, product).is_some());
                        }
                        sim.world.set_block(ORIGIN.offset(face), AIR, 0);
                        sim.world.set_block(ORIGIN.offset(face.opposite()), AIR, 0);
                    }
                }
            }
        }
    }
    {
        for id in [MAGMA, BRIMTHAW] {
            let mut sim = scene(WorldType::Empty);
            sim.world.set_block(ORIGIN, id, 0);
            let mut rng = sim.drop_rng.clone();
            let first = 20 + rng.next_int_bounded(5) - rng.next_int_bounded(5);
            sim.neighbor_changed(ORIGIN, ORIGIN, 100);
            sim.neighbor_changed(ORIGIN.offset(Direction::North), ORIGIN, 101);
            rng.next_int_bounded(5);
            rng.next_int_bounded(5);
            assert_eq!(sim.scheduled_deadline(ORIGIN, id), Some(100 + first as u64));
            assert_eq!(sim.drop_rng.next_int(), rng.next_int());
        }
    }
}

#[test]
fn water_displacement_sources_and_drains() {
    // Wiki: Water, Lava and Acid. Follow a single level channel to its last cell.
    for kind in [WorldType::Empty, WorldType::Nether] {
        let mut sim = scene(kind);
        for (z, fluid) in [
            (3, FLUID_WATER_FLOWING),
            (8, FLUID_LAVA_FLOWING),
            (13, FLUID_ACID_FLOWING),
        ] {
            let mut cell = BlockPos { z, ..ORIGIN };
            sim.world.set_block(cell.offset(Direction::East), STONE, 0);
            for x in 0..=cell.x {
                for side in [Direction::North, Direction::South] {
                    sim.world
                        .set_block(BlockPos { x, ..cell }.offset(side), STONE, 0);
                }
            }
            sim.world.set_block(cell, fluid, 0);
            let step = if kind.is_nether() || fluid == FLUID_WATER_FLOWING {
                1
            } else {
                2
            };
            for depth in (0..8).step_by(step) {
                assert_eq!(block(&sim, cell), (fluid, depth));
                sim.flow(cell, fluid);
                cell = cell.offset(Direction::West);
            }
            assert_eq!(sim.world.block(cell), AIR);
        }
    }
    {
        let mut sim = scene(WorldType::Empty);
        let west = ORIGIN.offset(Direction::West);
        let east = ORIGIN.offset(Direction::East);
        sim.world.set_block(west.offset(Direction::Down), 700, 0);
        sim.world.set_block(east.offset(Direction::Down), SAND, 0);
        sim.world.set_block(west, 690, 7);
        sim.world.set_block(east, CACTUS, 0);
        sim.world.set_block(ORIGIN, FLUID_WATER_FLOWING, 0);
        sim.flow(ORIGIN, FLUID_WATER_FLOWING);
        for p in [west, east] {
            assert_eq!(block(&sim, p), (FLUID_WATER_FLOWING, 1));
        }
        let mut drops: Vec<_> = sim
            .entities
            .render_states()
            .filter_map(|entity| match entity.kind {
                EntityKind::Dropped(stack) => Some(stack.id),
                _ => None,
            })
            .collect();
        drops.sort_unstable();
        assert_eq!(drops, [CACTUS, SEEDS_WHEAT, 16424]);
    }
    {
        for (kind, floor, expected) in [
            (WorldType::Empty, 490, 0), // Pressure plate
            (WorldType::Empty, 830, 1), // Portal
            (WorldType::Nether, STONE, 1),
        ] {
            let mut sim = scene(kind);
            sim.world
                .set_block(ORIGIN.offset(Direction::Down), floor, 0);
            sim.world
                .set_block(ORIGIN.offset(Direction::East), FLUID_WATER_STILL, 0);
            sim.world
                .set_block(ORIGIN.offset(Direction::West), FLUID_WATER_STILL, 0);
            sim.world.set_block(ORIGIN, FLUID_WATER_FLOWING, 1);
            sim.flow(ORIGIN, FLUID_WATER_FLOWING);
            assert_eq!(sim.world.meta(ORIGIN), expected, "{kind:?}, {floor}");
        }
    }
    {
        let mut sim = scene(WorldType::Empty);
        let down = ORIGIN.offset(Direction::Down);
        sim.world.set_block(down, AIR, 0);
        sim.world.set_block(ORIGIN, FLUID_WATER_FLOWING, 1);
        sim.flow(ORIGIN, FLUID_WATER_FLOWING);
        assert_eq!(block(&sim, ORIGIN), (AIR, 0));
        assert_eq!(block(&sim, down), (FLUID_WATER_FLOWING, 8));
        sim.world
            .set_block(ORIGIN.offset(Direction::Up), FLUID_WATER_STILL, 10);
        sim.world.set_block(ORIGIN, FLUID_WATER_FLOWING, 8);
        sim.flow(ORIGIN, FLUID_WATER_FLOWING);
        assert_eq!(block(&sim, ORIGIN), (FLUID_WATER_FLOWING, 10));
    }
    {
        let mut sim = scene(WorldType::Empty);
        let east = ORIGIN.offset(Direction::East);
        sim.world
            .set_block(east.offset(Direction::Down), TORCH_COAL, 0);
        sim.world.set_block(ORIGIN, FLUID_WATER_FLOWING, 0);
        sim.world.take_changes();
        sim.flow(ORIGIN, FLUID_WATER_FLOWING);
        assert_eq!(block(&sim, ORIGIN), (FLUID_WATER_FLOWING, 0));
        assert_eq!(block(&sim, east), (FLUID_WATER_FLOWING, 1));
        for direction in [Direction::West, Direction::North, Direction::South] {
            assert_eq!(block(&sim, ORIGIN.offset(direction)), (AIR, 0));
        }
        let drain = east.offset(Direction::Down);
        assert_eq!(block(&sim, drain), (AIR, 0));
        assert_eq!(sim.world.take_changes(), BTreeSet::from([east, drain]));
        for dir in SPREAD_ORDER {
            sim.world.set_block(ORIGIN.offset(dir), STONE, 0);
        }
        sim.world.take_changes();
        sim.flow(ORIGIN, FLUID_WATER_FLOWING);
        assert_eq!(block(&sim, ORIGIN), (FLUID_WATER_STILL, 0));
        assert!(sim.world.take_changes().is_empty());
    }
}
