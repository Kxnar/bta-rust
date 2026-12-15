//! Nether portal transit, frame and colour rules (PORTAL-01..04).
use super::*;

/// A 4x5 obsidian frame with its lower-left interior cell at `origin`.
fn frame(w: &mut World, origin: BlockPos, axis_z: bool) {
    let (dx, dz) = if axis_z { (0, 1) } else { (1, 0) };
    for u in -1..3 {
        for v in -1..4 {
            if u == -1 || u == 2 || v == -1 || v == 3 {
                let q = p(origin.x + u * dx, origin.y + v, origin.z + u * dz);
                w.set_block(q, OBSIDIAN, 0);
            }
        }
    }
}
fn interior(origin: BlockPos, axis_z: bool) -> Vec<BlockPos> {
    let (dx, dz) = if axis_z { (0, 1) } else { (1, 0) };
    (0..2)
        .flat_map(|u| (0..3).map(move |v| p(origin.x + u * dx, origin.y + v, origin.z + u * dz)))
        .collect()
}

#[test]
fn portal_charging_lighting_and_recoloring() {
    {
        // PORTAL-01: the request waits for `timeInPortal` to reach 1. The float
        // sum of 0.0125f first reaches 1 after 81 increments, plus the contact tick.
        use crate::Gamemode::{Creative, Spectator, Survival};
        for (mode, ticks) in [(Survival, 82), (Creative, 2), (Spectator, 2)] {
            let mut sim = Sim::new(flat()).unwrap();
            let origin = p(3, 21, 2);
            frame(&mut sim.world, origin, false);
            sim.world.set_block(origin, FIRE, 0);
            assert_eq!(sim.world.block(origin), PORTAL_NETHER);
            sim.player.position = DVec3::new(3.5, 21., 2.5);
            sim.player.gamemode = mode;
            sim.portal_cooldown = 0;
            for tick in 1..=ticks {
                assert!(!sim.portal_travel_requested(), "tick {tick}");
                sim.step(InputFrame::default()).unwrap();
            }
            assert!(sim.portal_travel_requested(), "{mode:?}");
            assert_eq!(sim.time_in_portal, 1.0);
        }
    }
    {
        // Player.handlePortal resets timeUntilPortal while it is above zero.
        let mut sim = Sim::new(flat()).unwrap();
        let origin = p(3, 21, 2);
        frame(&mut sim.world, origin, false);
        sim.world.set_block(origin, FIRE, 0);
        sim.player.position = DVec3::new(3.5, 21., 2.5);
        for _ in 0..200 {
            sim.step(InputFrame::default()).unwrap();
        }
        assert!(!sim.portal_travel_requested());
        assert_eq!(sim.time_in_portal, 0.0);
    }
    {
        // PORTAL-04: tryToCreatePortal accepts existing portal blocks.
        let mut w = flat();
        let origin = p(3, 21, 2);
        frame(&mut w, origin, true);
        // Fire above air (not obsidian) never creates a portal.
        assert!(!w.ignite_nether_portal(p(3, 22, 3)));
        let cells = interior(origin, true);
        w.set_block(cells[4], PORTAL_NETHER, 1);
        w.set_block(cells[5], PORTAL_NETHER, 1);
        w.set_block(origin, FIRE, 0);
        for (i, &q) in cells.iter().enumerate() {
            assert_eq!(w.block(q), PORTAL_NETHER, "cell {i}");
            let source = if i == 0 { 2 } else { 0 };
            assert_eq!(w.meta(q), 0xa8 | 1 | source, "cell {i}");
        }
    }
    {
        // PORTAL-03: onNeighborChanged and dye collision.
        let mut sim = Sim::new(flat()).unwrap();
        let origin = p(3, 21, 2);
        frame(&mut sim.world, origin, false);
        sim.world.set_block(origin, FIRE, 0);
        let cells = interior(origin, false);
        sim.step(InputFrame::default()).unwrap();
        assert!(cells.iter().all(|&q| sim.world.block(q) == PORTAL_NETHER));

        // A red dye (item meta 1, block colour 14) recolours every cell and is used up.
        let dye = ItemStack::with_meta(DYE, 2, 1);
        sim.entities.spawn(
            EntityKind::Dropped(dye),
            DVec3::new(3.5, 22.5, 2.5),
            DVec3::ZERO,
        );
        sim.step(InputFrame::default()).unwrap();
        for &q in &cells {
            assert_eq!(sim.world.meta(q) & 0xf8, (14 << 4) | 8, "{q:?}");
        }
        let left: u16 = sim
            .entities
            .render_states()
            .filter_map(|e| match e.kind {
                EntityKind::Dropped(s) if s.id == DYE => Some(s.count),
                _ => None,
            })
            .sum();
        assert_eq!(left, 1);

        // Removing one frame block collapses the whole portal on the next update.
        sim.world.set_block(p(2, 22, 2), AIR, 0);
        sim.step(InputFrame::default()).unwrap();
        for &q in &cells {
            assert_eq!(sim.world.block(q), AIR, "{q:?}");
        }
    }
}

#[test]
fn portal_destination_mapping_and_reuse() {
    {
        // PORTAL-02: PortalHandler scales feet Y between portal bounds.
        use crate::portal::scaled_portal_y;
        let y = scaled_portal_y(WorldType::OverworldDefault, WorldType::Nether, 64.0 + 1.62);
        assert!((y - (65.62 / 255.0 * 192.0 + 63.0)).abs() < 1e-9);
        assert_eq!(
            scaled_portal_y(WorldType::Nether, WorldType::Flat, 10.0),
            0.0
        );
        assert_eq!(
            scaled_portal_y(WorldType::NetherBeta173, WorldType::OverworldBeta173, 200.0),
            127.0
        );
    }
    {
        // PORTAL-02: usePortal searches for a same-colour portal and builds one
        // when none is found; the return trip finds the original portal.
        let dir = std::env::temp_dir().join(format!(
            "bta-world-portal-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut world = World::create_new(&dir, "Portal", 12345, WorldType::Flat).unwrap();
        // Flat worlds spawn at a searched column (WORLD-13), not at the origin.
        world.ensure_chunk(ChunkPos::default()).unwrap();
        let mut sim = Sim::new(world).unwrap();
        let origin = p(3, 21, 2);
        frame(&mut sim.world, origin, false);
        sim.world.set_block(origin, FIRE, 0);
        sim.player.position = DVec3::new(3.5, 21., 2.5);
        sim.portal_cooldown = 0;
        sim.player.gamemode = crate::player::Gamemode::Creative;
        sim.step(InputFrame::default()).unwrap();
        sim.step(InputFrame::default()).unwrap();
        // PORTAL-05: a ridden pig travels with the player and stays mounted.
        let pig = sim.entities.spawn(
            EntityKind::Passive(crate::entities::MobKind::Pig),
            DVec3::new(3.5, 21., 2.5),
            DVec3::ZERO,
        );
        sim.mounted = Some(pig);
        assert!(sim.use_portal().unwrap());
        assert_eq!(sim.dimension, 1);
        let arrive = sim.player.position;
        let pigs = |sim: &Sim| {
            sim.entities
                .render_states()
                .filter(|e| e.kind == EntityKind::Passive(crate::entities::MobKind::Pig))
                .map(|e| e.position)
                .collect::<Vec<_>>()
        };
        sim.mounted_entity().expect("remounted");
        assert_eq!(pigs(&sim), vec![arrive + DVec3::Y * 1.62]);
        // Reopen immediately after OW -> Nether to verify the ridden pig and arrival are persisted.
        drop(sim);
        let mut sim = Sim::new(World::open_save_dir(&dir).unwrap()).unwrap();
        assert_eq!(sim.dimension, 1);
        assert_eq!(sim.player.position, arrive);
        sim.mounted_entity().expect("remounted after reopen");
        sim.dismount();
        sim.player.gamemode = crate::player::Gamemode::Creative;
        let below = BlockPos::from_coords([arrive.x, arrive.y - 0.5, arrive.z]);
        assert_eq!(arrive.y.fract(), 0.5, "{arrive}");
        assert_eq!(sim.world.block(below), PORTAL_NETHER, "{arrive}");
        assert_eq!(sim.world.block(below.offset(Direction::Down)), OBSIDIAN);
        assert_eq!(sim.world.meta(below) & 0xf8, (portal::PURPLE << 4) | 8);
        // The arrival sits within the 33x33 generation search around the scaled X/Z.
        assert!((arrive.x - 3.5 * 0.125).abs() <= 17.0 && (arrive.z - 2.5 * 0.125).abs() <= 17.0);

        // Back home: the original portal is within 128 blocks of the scaled exit.
        sim.player.position = arrive;
        sim.portal_cooldown = 0;
        sim.step(InputFrame::default()).unwrap();
        sim.step(InputFrame::default()).unwrap();
        assert!(sim.use_portal().unwrap());
        assert_eq!(sim.dimension, 0);
        assert!(pigs(&sim).is_empty(), "the pig left the Overworld");
        let home = sim.player.position;
        assert_eq!(home.y, 21.5, "{home}");
        assert!((3.0..=4.0).contains(&home.x) && home.z == 2.5, "{home}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    {
        // Distance-ordered saved-chunk portal search: exact Java (cx, cz, wx, wz)
        // tie-breaking, colour filtering, wave pruning, async-pending chunks, and
        // resident-only post-generation lookup.
        let dir = std::env::temp_dir().join(format!(
            "bta-world-portal-search-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut world = World::create_new(&dir, "PortalSearch", 12345, WorldType::Flat).unwrap();
        // Populate chunks across several rings, including two symmetric ties and a distant portal.
        let coords = [
            ChunkPos { x: 0, z: 0 },
            ChunkPos { x: -2, z: 0 },
            ChunkPos { x: 1, z: 0 },
            ChunkPos { x: 3, z: 0 },
            ChunkPos { x: 5, z: 5 },
        ];
        world.ensure_chunks(coords).unwrap();
        // Closer red portal in (0, 0) must be ignored when searching for purple.
        let red_origin = p(2, 21, 2);
        frame(&mut world, red_origin, false);
        world.set_block(red_origin, FIRE, 0);
        world.set_portal_color(red_origin, 14);
        // Exact horizontal distance tie from (0.0, 2.5):
        // (-17, 2) -> (-16.5)^2 + 0.0^2 = 272.25 (cx = -2)
        // ( 16, 2) -> ( 16.5)^2 + 0.0^2 = 272.25 (cx =  1)
        // Java visits cx = -2 before cx = 1, so (-17, 2) must win.
        let west_origin = p(-17, 21, 2);
        frame(&mut world, west_origin, true);
        world.set_block(west_origin, FIRE, 0);
        assert_eq!(world.block(west_origin), PORTAL_NETHER);
        let east_origin = p(16, 21, 2);
        frame(&mut world, east_origin, true);
        world.set_block(east_origin, FIRE, 0);
        assert_eq!(world.block(east_origin), PORTAL_NETHER);
        // Far purple portal (~115 blocks from origin, inside 128-block radius).
        let far_origin = p(82, 21, 82);
        frame(&mut world, far_origin, false);
        world.set_block(far_origin, FIRE, 0);
        assert_eq!(world.block(far_origin), PORTAL_NETHER);
        world.save_dirty_chunks().unwrap();
        drop(world);

        // Fresh unopened chunks: search scans disk without inserting distant chunks.
        let mut world = World::open_save_dir(&dir).unwrap();
        let exit = world
            .find_portal_exit(0.0, 2.5, 21.0, Some(portal::PURPLE))
            .unwrap()
            .expect("purple portal found");
        assert_eq!(exit, DVec3::new(-16.5, 21.5, 3.0));
        assert!(
            !world.has_chunk(ChunkPos { x: 5, z: 5 }),
            "distant non-winning chunk must not be inserted into World"
        );
        // Searching for red finds the closer red portal.
        let red_exit = world
            .find_portal_exit(0.0, 2.5, 21.0, Some(14))
            .unwrap()
            .expect("red portal found");
        assert_eq!(red_exit, DVec3::new(3.0, 21.5, 2.5));
        // Searching near the distant portal finds it even across waves.
        let far_exit = world
            .find_portal_exit(82.0, 82.0, 21.0, Some(portal::PURPLE))
            .unwrap()
            .expect("far portal found");
        assert_eq!(far_exit, DVec3::new(83.0, 21.5, 82.5));

        // Async-evicted chunk in the storage pending queue is still discovered.
        world.set_async_eviction(true);
        let async_origin = p(50, 21, 2);
        world.ensure_chunk(async_origin.chunk()).unwrap();
        frame(&mut world, async_origin, false);
        world.set_block(async_origin, FIRE, 0);
        world
            .unload_chunks(|cp| cp != async_origin.chunk())
            .unwrap();
        assert!(!world.has_chunk(async_origin.chunk()));
        let async_exit = world
            .find_portal_exit(50.5, 2.5, 21.0, Some(portal::PURPLE))
            .unwrap()
            .expect("async-evicted portal found");
        assert_eq!(async_exit, DVec3::new(51.0, 21.5, 2.5));

        // Resident-only lookup after generate_portal finds the freshly lit frame
        // with proper portal block light (11).
        let mut gen_world = World::new(42, WorldType::Flat);
        let blocks = gen_world.blocks.clone();
        gen_world
            .generate_portal(0.5, 0.5, 21.0, Some(portal::PURPLE), 0, |id| {
                blocks.is_solid(id)
            })
            .unwrap();
        let gen_exit = gen_world
            .find_portal_exit_resident(0.5, 0.5, 21.0, Some(portal::PURPLE))
            .unwrap()
            .expect("generated portal found");
        let cell = BlockPos::from_coords([gen_exit.x, gen_exit.y - 0.5, gen_exit.z]);
        assert_eq!(gen_world.block(cell), PORTAL_NETHER);
        assert_eq!(gen_world.packed_light(cell) & 15, 11);

        drop(world);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
