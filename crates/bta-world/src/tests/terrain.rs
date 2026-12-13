use super::*;

#[test]
fn terrain_lighting_sparse_sections_and_population() {
    {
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
    {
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
    {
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
    {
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
    {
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
    {
        // GEN-18: air-only sections are omitted, so a new one takes its biomes from the column.
        use crate::{BlockPos, ChunkPos, World, WorldType};
        for kind in [WorldType::OverworldDefault, WorldType::NetherBeta173] {
            let mut world = World::new(12345, kind);
            world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
            let at = |x, y| BlockPos { x, y, z: 7 };
            let biome = world.biome_at(at(7, 4)).map(str::to_owned);
            assert!(biome.is_some());
            assert_eq!(world.biome_at(at(7, 200)), biome.as_deref());
            world.set_block(at(7, 200), 190, 0);
            assert_eq!(world.biome_at(at(7, 200)), biome.as_deref());
            assert_eq!(world.biome_at(at(8, 200)), world.biome_at(at(8, 4)));
        }
    }
}

#[test]
fn terrain_snapshots_and_furnace_index() {
    {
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
    {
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
}
