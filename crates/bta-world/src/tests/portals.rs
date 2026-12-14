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
        sim.dismount();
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
}
