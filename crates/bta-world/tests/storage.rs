use bta_world::{containers::Container, ids::*, lighting::update_light_at, *};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let e = entry?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &dest)?;
        } else {
            fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}
/// A seed whose `WorldTypeFlat` spawn search lands in chunk (0, 0): the first
/// seeded step is (2, 9), and every flat column has grass at Y=6.
const FLAT_ORIGIN_SEED: i64 = 111;
struct Temp(PathBuf);
impl Temp {
    fn new() -> io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "bta-world-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir(&p)?;
        Ok(Self(p))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn storage_pause_save_corrupt_and_world_type_open() -> anyhow::Result<()> {
    prepare_chunk_for_insert_dirty_flag_and_async_coalescing()?;
    {
        let temp = Temp::new()?;
        let mut world = World::new(0, WorldType::Empty);
        world.storage = Some(WorldStorage::create(
            &temp.0,
            "Pause save",
            0,
            WorldType::Empty,
        )?);
        let mut sim = Sim::new(world)?;
        for x in 0..8 {
            let chunk = ChunkPos { x, z: 0 };
            sim.world.ensure_chunk(chunk)?;
            sim.world.set_block(
                BlockPos {
                    x: x * 16,
                    y: 64,
                    z: 0,
                },
                STONE,
                0,
            );
        }
        assert!(!sim.pause_screen_save(0)?);
        let saved_chunks = |sim: &Sim| -> io::Result<usize> {
            let storage = sim.world.storage.as_ref().unwrap();
            (0..8).try_fold(0, |n, x| {
                Ok(n + usize::from(storage.load_chunk(ChunkPos { x, z: 0 })?.is_some()))
            })
        };
        assert_eq!(saved_chunks(&sim)?, 7);
        assert!(sim.pause_screen_save(1)?);
        assert_eq!(saved_chunks(&sim)?, 8);
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        World::create_new(&tmp.0, "Players", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        let uuid = "01234567-89ab-cdef-0123-456789abcdef";
        let (name, mut level) = bta_core::nbt::read_gzip_file(tmp.0.join("level.dat"))?;
        let Tag::Compound(root) = &mut level else {
            anyhow::bail!("bad level.dat");
        };
        let Some(Tag::Compound(data)) = root.get_mut("Data") else {
            anyhow::bail!("missing Data");
        };
        data.insert("LastPlayerUUID".into(), Tag::String(uuid.into()));
        data.insert("Player".into(), Tag::compound([("Health", Tag::Short(17))]));
        bta_core::nbt::write_gzip_file(tmp.0.join("level.dat"), &name, &level)?;
        fs::create_dir_all(tmp.0.join("players"))?;
        fs::write(tmp.0.join(format!("players/{uuid}.dat")), b"not gzip")?;
        let sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!(sim.player.health, 17);
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        World::create_new(&tmp.0, "Unknown", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        let path = tmp.0.join("dimensions/0/dimension.dat");
        let (name, mut dim) = bta_core::nbt::read_gzip_file(&path)?;
        let Tag::Compound(root) = &mut dim else {
            anyhow::bail!("bad dimension.dat");
        };
        let Some(Tag::Compound(data)) = root.get_mut("Data") else {
            anyhow::bail!("missing Data");
        };
        data.insert("WorldType".into(), Tag::String("example:unknown".into()));
        bta_core::nbt::write_gzip_file(&path, &name, &dim)?;
        let w = World::open_save_dir(&tmp.0)?;
        assert_eq!(w.generator.world_type, WorldType::OverworldExtended);
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        World::create_new(&tmp.0, "Old", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        let path = tmp.0.join("level.dat");
        let (name, mut level) = bta_core::nbt::read_gzip_file(&path)?;
        if let Tag::Compound(root) = &mut level
            && let Some(Tag::Compound(data)) = root.get_mut("Data")
        {
            data.insert("version".into(), Tag::Int(19132));
        }
        bta_core::nbt::write_gzip_file(&path, &name, &level)?;
        let error = WorldStorage::open(&tmp.0).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    }
    Ok(())
}

#[test]
#[ignore = "slow local Prism save fixture; run with --ignored or gate.py --parity"]
fn copied_prism_flat_world() -> anyhow::Result<()> {
    use anyhow::Context;
    let src = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join(".local/share/PrismLauncher/instances/bta.v8.0.1.mmc/minecraft/saves/flat test");
    if !src.exists() {
        eprintln!("Skipping local Prism flat test fixture: absent");
        return Ok(());
    }
    let tmp = Temp::new()?;
    let copy = tmp.0.join("save");
    copy_tree(&src, &copy).context("copying the Prism save fixture")?;
    let p = BlockPos { x: 8, y: 160, z: 8 };
    let c = p.chunk();
    let mut w = World::open_save_dir(&copy)?;
    let original = w
        .storage
        .as_ref()
        .unwrap()
        .load_chunk(c)?
        .expect("existing on-disk chunk");
    w.ensure_chunk(c)?;
    w.set_block(p, TORCH_COAL, 5);
    update_light_at(&mut w, p);
    let neighbor = p.offset(Direction::East);
    assert_eq!(w.packed_light(neighbor) & 15, 13);
    w.save_dirty_chunks()?;
    drop(w);
    let mut w = World::open_save_dir(&copy)?;
    w.ensure_chunk(c)?;
    assert_eq!((w.block(p), w.meta(p)), (TORCH_COAL, 5));
    assert_eq!(w.packed_light(p) & 15, 14);
    assert_eq!(w.packed_light(neighbor) & 15, 13);
    let after = w.chunk_data(c).unwrap();
    assert_eq!(after.entities, original.entities);
    assert_eq!(after.biome_registry, original.biome_registry);
    let mut sim = Sim::new(w)?;
    let player_file = copy.join("players").join(format!(
        "{}.dat",
        sim.world
            .storage
            .as_ref()
            .unwrap()
            .level
            .last_player_uuid
            .as_ref()
            .context("missing player UUID")?
    ));
    let (_, java) = bta_core::nbt::read_gzip_file(&player_file)?;
    let offset = java.get_int("HotbarOffset").unwrap_or(0);
    assert_eq!(i32::from(sim.inventory.hotbar_offset), offset);
    let contents = |tag: &bta_core::nbt::NbtTag| {
        tag.get_list("Inventory")
            .unwrap_or_default()
            .iter()
            .filter_map(|s| {
                let i = s.get_byte("Slot")?;
                (0..36).contains(&i).then_some((
                    i,
                    (
                        s.get_short("id")?,
                        s.get_byte("Count")?,
                        s.get_short("Damage").unwrap_or(0),
                    ),
                ))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    for (&i, &(id, n, _)) in &contents(&java) {
        let stack = sim.inventory.slots[i as usize].context("missing Java slot")?;
        assert_eq!((stack.id, stack.count), (id as u16, n as u16));
    }
    sim.inventory.cycle_hotbar_row(false);
    sim.save_dirty_chunks()?;
    let (_, updated) = bta_core::nbt::read_gzip_file(player_file)?;
    assert_eq!(contents(&updated), contents(&java));
    assert_eq!(updated.get_int("HotbarOffset"), Some((offset + 9) % 36));
    assert_eq!(
        updated.get_int("CurrentItem"),
        Some(sim.inventory.active_slot_index() as i32)
    );
    println!(
        "Prism flat test copy reopened with torch ID {}, metadata 5, light levels 14 and 13",
        TORCH_COAL
    );
    Ok(())
}
#[test]
fn storage_regions_locks_and_unload_persistence() -> io::Result<()> {
    {
        let tmp = Temp::new()?;
        let mut w = World::create_new(&tmp.0, "Rust flat", -499, WorldType::Flat)?;
        let p = BlockPos {
            x: -528,
            y: 7,
            z: -1,
        };
        w.ensure_chunk(p.chunk())?;
        w.set_block(p, CHEST_PLANKS_OAK, 2);
        let mut slots = [None; 27];
        slots[18] = Some(ItemStack::new(SAND, 34));
        w.set_container(p, Container::Chest(slots));
        w.save_dirty_chunks()?;
        assert!(tmp.0.join("dimensions/0/region/r.-2.-1.mcr").is_file());
        let mut w = World::open_save_dir(&tmp.0)?;
        w.ensure_chunk(p.chunk())?;
        assert_eq!(w.container(p), Some(Container::Chest(slots)));
    }
    {
        use bta_world::{
            InputCommand, InputFrame,
            entities::{EntityKind, MobKind},
        };
        use glam::DVec3;
        let tmp = Temp::new()?;
        let mut sim = Sim::new(World::create_new(
            &tmp.0,
            "Checkpoint",
            12345,
            WorldType::Flat,
        )?)?;
        sim.step(InputFrame {
            commands: vec![
                InputCommand::Teleport([4.5, 8., 3.5]),
                InputCommand::ToggleGamemode,
                InputCommand::PickCreative(LOG_OAK),
            ],
            yaw: Some(37.),
            ..Default::default()
        })?;
        let kind = EntityKind::Passive(MobKind::Sheep);
        sim.entities
            .spawn(kind, DVec3::new(8.5, 7., 3.5), DVec3::ZERO);
        let item = EntityKind::Dropped(ItemStack::new(DIRT, 7));
        sim.entities
            .spawn(item, DVec3::new(3., 7., 2.), DVec3::ZERO);
        sim.save_dirty_chunks()?;
        let pos = sim.player.position;
        let time = sim.seasons.time;
        drop(sim);
        let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!(sim.player.position, pos);
        assert_eq!(sim.player.yaw, 37.);
        assert!(sim.player.creative());
        assert_eq!(sim.inventory.held(), Some(ItemStack::new(LOG_OAK, 64)));
        assert_eq!(sim.seasons.time, time);
        assert_eq!(
            sim.entities
                .render_states()
                .filter(|e| e.kind == kind || e.kind == item)
                .count(),
            2
        );
        sim.save_dirty_chunks()?;
        assert_eq!(
            sim.world
                .chunk_data(ChunkPos::default())
                .unwrap()
                .entities
                .len(),
            2
        );
    }
    {
        let tmp = Temp::new()?;
        let storage = WorldStorage::create(&tmp.0, "Region", 0, WorldType::Flat)?;
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|x| {
                    scope.spawn({
                        let s = &storage;
                        move || {
                            s.save_chunk(&ChunkData {
                                x_pos: x,
                                ..Default::default()
                            })
                        }
                    })
                })
                .collect();
            for h in handles {
                h.join().unwrap().unwrap();
            }
        });
        for x in 0..8 {
            assert_eq!(storage.load_chunk(ChunkPos { x, z: 0 })?.unwrap().x_pos, x);
        }
    }
    {
        let tmp = Temp::new()?;
        let mut world = World::create_new(&tmp.0, "Eviction", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        let furnace = BlockPos { x: 16, y: 7, z: 5 };
        let border = BlockPos { x: 15, ..furnace }.section();
        world.ensure_chunk(furnace.chunk())?;
        world.set_block(furnace, FURNACE_STONE_IDLE, 3);
        let revision = world.section_revision(border).unwrap();
        world.take_dirty_sections();

        let unloaded = world.unload_chunks(|p| p != furnace.chunk())?;
        assert_eq!(unloaded.len(), 16);
        assert!(unloaded.contains(&furnace.section()));
        assert_eq!(
            world.loaded_chunks().collect::<Vec<_>>(),
            [ChunkPos::default()]
        );
        assert!(world.container(furnace).is_none());
        assert!(world.section_revision(border).unwrap() > revision);
        let dirty = world.take_dirty_sections();
        assert!(dirty.contains(&border));
        assert!(dirty.iter().all(|p| p.x == 0 && p.z == 0));

        let mut reopened = World::open_save_dir(&tmp.0)?;
        reopened.ensure_chunk(furnace.chunk())?;
        assert_eq!(reopened.block(furnace), FURNACE_STONE_IDLE);
        assert_eq!(reopened.meta(furnace), 3);
        assert!(matches!(
            reopened.container(furnace),
            Some(Container::Furnace(_))
        ));
    }
    {
        use bta_world::entities::{EntityKind, MobKind};
        use glam::DVec3;
        let tmp = Temp::new()?;
        let mut sim = Sim::new(World::create_new(
            &tmp.0,
            "Entity eviction",
            FLAT_ORIGIN_SEED,
            WorldType::Flat,
        )?)?;
        let mob = EntityKind::Passive(MobKind::Sheep);
        sim.entities
            .spawn(mob, DVec3::new(15.5, 9., 5.5), DVec3::new(2., 0., 0.));
        sim.entities.spawn(
            EntityKind::Passive(MobKind::Cow),
            DVec3::new(5.5, 9., 5.5),
            DVec3::ZERO,
        );
        // Entities only tick with every chunk within 32 blocks loaded.
        for x in -2..=2 {
            for z in -2..=2 {
                sim.world.ensure_chunk(ChunkPos { x, z })?;
            }
        }
        sim.save_dirty_chunks()?;
        sim.step(InputFrame::default())?;

        let unloaded = sim.unload_chunks_outside_radius(0)?;
        assert!(unloaded.contains(&SectionPos { x: 1, y: 0, z: 0 }));
        assert_eq!(sim.entities.render_states().count(), 1);
        assert_eq!(
            sim.world.loaded_chunks().collect::<Vec<_>>(),
            [ChunkPos::default()]
        );

        // Reopen before another checkpoint. The old chunk must not retain a copy
        // of the sheep after its new chunk has been committed.
        let mut reopened = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!(reopened.entities.render_states().count(), 1);
        for sim in [&mut sim, &mut reopened] {
            sim.step(InputFrame::default())?;
            assert_eq!(sim.entities.render_states().count(), 2);
            let sheep = sim
                .entities
                .render_states()
                .find(|e| e.kind == mob)
                .unwrap();
            assert!(sheep.position.x >= 16.);
        }
    }
    {
        use bta_world::entities::{EntityKind, MobKind};
        use glam::DVec3;
        let tmp = Temp::new()?;
        let mut sim = Sim::new(World::new(0, WorldType::Flat))?;
        let pos = BlockPos { x: 16, y: 7, z: 5 };
        sim.world.ensure_chunk(pos.chunk())?;
        sim.world.set_block(pos, FURNACE_STONE_IDLE, 0);
        sim.entities.spawn(
            EntityKind::Passive(MobKind::Pig),
            DVec3::new(17., 8., 5.),
            DVec3::ZERO,
        );

        assert_eq!(
            sim.unload_chunks_outside_radius(0).unwrap_err().kind(),
            io::ErrorKind::NotConnected
        );
        assert_eq!(sim.entities.render_states().count(), 1);
        assert_eq!(sim.world.block(pos), FURNACE_STONE_IDLE);

        sim.world.storage = Some(WorldStorage::create(&tmp.0, "Retry", 0, WorldType::Flat)?);
        assert_eq!(sim.unload_chunks_outside_radius(0)?.len(), 16);
        assert_eq!(sim.entities.render_states().count(), 0);
        sim.step(InputFrame::default())?;
        assert_eq!(sim.entities.render_states().count(), 1);
        assert_eq!(sim.world.block(pos), FURNACE_STONE_IDLE);
    }
    {
        let tmp = Temp::new()?;
        let a = WorldStorage::create(&tmp.0, "Shared allocations", 0, WorldType::Flat)?;
        let b = WorldStorage::open(&tmp.0)?;
        for (storage, x) in [(&a, 0), (&b, 1), (&a, 2), (&b, 3)] {
            storage.save_chunk(&ChunkData {
                x_pos: x,
                ..Default::default()
            })?;
        }
        for x in 0..4 {
            assert_eq!(a.load_chunk(ChunkPos { x, z: 0 })?.unwrap().x_pos, x);
        }
    }
    {
        let tmp = Temp::new()?;
        World::create_new(&tmp.0, "Lock", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        let mut w = World::open_save_dir(&tmp.0)?;
        let pos = ChunkPos { x: 0, z: 0 };
        w.ensure_chunk(pos)?;
        let lock = tmp.0.join("session.lock");
        assert_eq!(fs::read(&lock)?.len(), 8);
        w.storage.as_ref().unwrap().save_metadata()?;
        fs::write(&lock, 1i64.to_be_bytes())?;
        let before = fs::read(tmp.0.join("level.dat"))?;
        let error = w.storage.as_ref().unwrap().save_metadata().unwrap_err();
        assert!(error.to_string().contains("accessed from another location"));
        assert_eq!(fs::read(tmp.0.join("level.dat"))?, before);
        fs::remove_file(&lock)?;
        let error = w.storage.as_ref().unwrap().save_metadata().unwrap_err();
        assert!(error.to_string().contains("Failed to check session lock"));
    }
    Ok(())
}

#[test]
#[ignore = "slow local Prism save fixture; run with --ignored or gate.py --parity"]
fn prism_omitted_sections_have_skylight() -> io::Result<()> {
    let src = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join(".local/share/PrismLauncher/instances/bta.v8.0.1.mmc/minecraft/saves/New World");
    if !src.exists() {
        eprintln!("Skipping local Prism New World fixture: absent");
        return Ok(());
    }
    let chunk = ChunkPos { x: 11, z: 68 };
    let mut data = WorldStorage::open(&src)?.load_chunk(chunk)?.unwrap();
    // Exercise the sparse encoding with the real column heights and terrain,
    // regardless of whether this local copy serializes its empty air sections.
    for section in &mut data.sections[8..] {
        if let Some(s) = section {
            assert!(s.blocks.iter().all(|&id| id == AIR));
            assert!(s.block_light.iter().all(|&light| light == 0));
        }
        *section = None;
    }
    let tmp = Temp::new()?;
    let copy = tmp.0.join("save");
    let dim = copy.join("dimensions/0");
    fs::create_dir_all(&dim)?;
    fs::copy(src.join("level.dat"), copy.join("level.dat"))?;
    fs::copy(
        src.join("dimensions/0/dimension.dat"),
        dim.join("dimension.dat"),
    )?;
    WorldStorage::open(&copy)?.save_chunk(&data)?;
    let mut world = World::open_save_dir(copy)?;
    world.ensure_chunk(chunk)?;
    let loaded = world.chunk_data(chunk).unwrap();
    let section_y = (8..16)
        .find(|&y| loaded.sections[y].is_none())
        .expect("omitted upper sections must stay sparse when loaded");
    let pos = BlockPos {
        x: chunk.x * 16,
        y: section_y as i32 * 16,
        z: chunk.z * 16,
    };
    assert_eq!(world.packed_light(pos), 0xf0);
    let snapshot = world.snapshot_section_3x3(pos.section()).unwrap();
    assert_eq!(snapshot.packed_light(0, 0, 0), 0xf0);
    Ok(())
}

#[test]
fn storage_world_init_spawns_and_headers() -> io::Result<()> {
    {
        let tmp = Temp::new()?;
        let mut storage = WorldStorage::create(&tmp.0, "Original", 0, WorldType::OverworldDefault)?;
        let pos = ChunkPos::default();
        storage.save_chunk(&ChunkData::default())?;
        storage.level.level_name = "Updated".into();
        // A failed level staging write must not rotate either dimension file.
        let dim = tmp.0.join("dimensions/0/dimension.dat");
        let original = fs::read(&dim)?;
        let blocked = tmp.0.join("level.dat_new");
        fs::create_dir(&blocked)?;
        assert!(storage.save_metadata().is_err());
        assert_eq!(fs::read(&dim)?, original);
        assert!(!tmp.0.join("dimensions/0/dimension.dat_old").exists());
        fs::remove_dir(blocked)?;
        storage.save_metadata()?;
        let backup = bta_core::nbt::read_gzip_file(tmp.0.join("level.dat_old"))?.1;
        assert_eq!(
            bta_core::level::LevelData::from_nbt(&backup)?.level_name,
            "Original"
        );
        drop(storage);

        let mut world = World::open_save_dir(&tmp.0)?;
        let generator = world.generator.clone();
        let blocks = world.blocks.clone();
        let prepared = std::thread::scope(|s| {
            s.spawn(|| World::prepare_chunk_data(world.storage.as_ref(), &generator, &blocks, pos))
                .join()
                .unwrap()
        })?;
        assert!(!prepared.terrain_populated);
        world.ensure_chunk(pos)?;
        assert!(!world.chunk_data(pos).unwrap().terrain_populated);
        world.ensure_chunks((-1..=1).flat_map(|x| (-1..=1).map(move |z| ChunkPos { x, z })))?;
        world.save_dirty_chunks()?;
        let storage = WorldStorage::open(&tmp.0)?;
        assert_eq!(storage.level.level_name, "Updated");
        assert!(storage.load_chunk(pos)?.unwrap().terrain_populated);
    }
    {
        // Coordinates returned by WorldType.getInitialSpawnLocation in v8.0.1.
        for (seed, x, y, z) in [
            (-3370000659557309914, -7, 63, 125),
            (0, 288, 65, -52),
            (1, 51, 66, -21),
            (2, 13, 63, 129),
            (42, 260, 65, 20),
        ] {
            let tmp = Temp::new()?;
            let world = World::create_new(&tmp.0, "Spawn", seed, WorldType::OverworldDefault)?;
            let stored = &world.storage.as_ref().unwrap().level;
            assert_eq!(
                (stored.spawn_x, stored.spawn_y, stored.spawn_z),
                (x, y, z),
                "seed {seed}"
            );
            let sim = Sim::new(world)?;
            assert_eq!(
                sim.player.position,
                glam::DVec3::new(x as f64 + 0.5, y as f64 + 1., z as f64 + 0.5)
            );
        }
    }
    {
        let temp = Temp::new()?;
        let seed = -3370000659557309914;
        let mut world = World::new(seed, WorldType::OverworldDefault);
        world.storage = Some(WorldStorage::create(
            &temp.0,
            "Tundra edge",
            seed,
            WorldType::OverworldDefault,
        )?);
        let positions = (-1..=5)
            .flat_map(|x| (45..=51).map(move |z| ChunkPos { x, z }))
            .collect::<Vec<_>>();
        world.ensure_chunks(positions.iter().copied())?;
        let sample = |world: &World| {
            let mut blocks = vec![];
            for z in 761..=777 {
                for x in 34..=50 {
                    for y in 58..=99 {
                        let p = BlockPos { x, y, z };
                        blocks.push((world.block(p), world.meta(p)));
                    }
                }
            }
            blocks
        };
        let before = sample(&world);
        assert!(before.iter().any(|&(id, _)| (280..=299).contains(&id)));
        world.save_dirty_chunks()?;
        drop(world);
        let mut reopened = World::open_save_dir(&temp.0)?;
        for p in positions.into_iter().rev() {
            reopened.ensure_chunk(p)?;
        }
        assert_eq!(sample(&reopened), before);
    }
    {
        for (kind, time, spawn) in [
            (WorldType::Flat, 75_000, Some((-9, 6, 1))),
            (WorldType::OverworldSkyblock, 75_000, Some((0, 66, 0))),
            (WorldType::OverworldHell, 576_000, None),
            (WorldType::Nether, 72_000, None),
            (WorldType::Empty, 0, Some((0, 1, 0))),
            (WorldType::Debug, 0, Some((0, 1, 0))),
        ] {
            let tmp = Temp::new()?;
            World::create_new(&tmp.0, "Clock", 12345, kind)?;
            let (_, level) = bta_core::nbt::read_gzip_file(tmp.0.join("level.dat"))?;
            let data = level.get("Data").unwrap();
            assert_eq!(data.get_long("Time"), Some(time), "{kind:?}");
            if let Some(spawn) = spawn {
                let saved = (
                    data.get_int("SpawnX").unwrap(),
                    data.get_int("SpawnY").unwrap(),
                    data.get_int("SpawnZ").unwrap(),
                );
                assert_eq!(saved, spawn, "{kind:?}");
            }
        }
    }
    {
        let tmp = Temp::new()?;
        let before = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let world = World::create_new(&tmp.0, "Clock", 1, WorldType::Flat)?;
        drop(world);
        let (_, level) = bta_core::nbt::read_gzip_file(tmp.0.join("level.dat"))?;
        let played = level.get("Data").unwrap().get_long("LastPlayed").unwrap();
        assert!(played >= before, "{played} < {before}");
    }
    {
        let tmp = Temp::new()?;
        World::create_new(&tmp.0, "Headers", 1, WorldType::OverworldSkyblock)?;
        let kind =
            |dim| bta_core::level::DimensionData::from_world_dir(&tmp.0, dim).map(|d| d.world_type);
        assert_eq!(kind(1)?, WorldType::NetherSkyblock.key());
        assert_eq!(kind(2)?, "minecraft:drift.default");
    }
    {
        const PLANKS: u16 = 50;
        let tmp = Temp::new()?;
        let w = World::create_new(&tmp.0, "Indev", 12345, WorldType::OverworldIndev)?;
        let level = &w.storage.as_ref().unwrap().level;
        assert_eq!((level.spawn_x, level.spawn_y, level.spawn_z), (92, 64, 131));
        drop(w);
        let mut w = World::open_save_dir(&tmp.0)?;
        for (x, y, z, id, meta) in [
            (92, 64, 131, STONE, 0),
            (92, 65, 131, 0, 0),
            (89, 65, 128, PLANKS, 0),
            (95, 68, 134, PLANKS, 0),
            (92, 65, 128, 0, 0),
            (92, 66, 128, 0, 0),
            (92, 67, 128, PLANKS, 0),
            (90, 66, 131, TORCH_COAL, 1),
            (94, 66, 131, TORCH_COAL, 2),
        ] {
            let p = BlockPos { x, y, z };
            w.ensure_chunk(p.chunk())?;
            assert_eq!((w.block(p), w.meta(p)), (id, meta), "{p:?}");
        }
    }
    Ok(())
}

#[test]
fn storage_roundtrip_portals_tiles_and_repairs() -> io::Result<()> {
    {
        use bta_world::{Sim, portal};
        let tmp = Temp::new()?;
        let mut sim = Sim::new(World::create_new(
            &tmp.0,
            "Portal trip",
            FLAT_ORIGIN_SEED,
            WorldType::Flat,
        )?)?;
        let home = glam::DVec3::new(-12., 75., 4.);
        let exit = portal::destination(0, home).unwrap();
        assert_eq!(exit.position, glam::DVec3::new(-1.5, 75., 0.5));
        let marker = BlockPos { x: 0, y: 50, z: 0 };
        sim.world.set_block(marker, STONE, 0);
        sim.travel_to(exit)?;
        assert_eq!(sim.dimension, 1);
        sim.world.ensure_chunk(marker.chunk())?;
        sim.world.set_block(marker, GLASS, 0);
        sim.save_dirty_chunks()?;
        drop(sim);
        let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!((sim.dimension, sim.player.position), (1, exit.position));
        sim.world.ensure_chunk(marker.chunk())?;
        assert_eq!(sim.world.block(marker), GLASS);
        sim.travel_to(portal::destination(-1, exit.position).unwrap())?;
        assert_eq!((sim.dimension, sim.player.position), (0, home));
        sim.world.ensure_chunk(marker.chunk())?;
        assert_eq!(sim.world.block(marker), STONE);
    }
    {
        // Portal round-trip durability: `use_portal` checkpoints both dimensions
        // and the final arrival position (and generated portal) so an immediate
        // reopen without another save lands cleanly on the portal.
        use bta_world::{Gamemode, Sim};
        const PORTAL_NETHER: u16 = 830;
        let tmp = Temp::new()?;
        let mut world =
            World::create_new(&tmp.0, "PortalDurable", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        world.ensure_chunk(ChunkPos::default())?;
        let origin = BlockPos { x: 3, y: 21, z: 2 };
        for u in -1..3 {
            for v in -1..4 {
                if u == -1 || u == 2 || v == -1 || v == 3 {
                    world.set_block(
                        BlockPos {
                            x: origin.x + u,
                            y: origin.y + v,
                            z: origin.z,
                        },
                        OBSIDIAN,
                        0,
                    );
                }
            }
        }
        world.set_block(origin, FIRE, 0);
        let marker = BlockPos { x: 8, y: 21, z: 8 };
        world.set_block(marker, GLASS, 0);
        let mut sim = Sim::new(world)?;
        sim.player.gamemode = Gamemode::Creative;
        sim.player.flying = true;
        sim.player.position = glam::DVec3::new(3.5, 31.0, 2.5);
        for _ in 0..12 {
            sim.step(InputFrame::default())?;
        }
        sim.player.position = glam::DVec3::new(3.5, 21.0, 2.5);
        sim.step(InputFrame::default())?;
        sim.step(InputFrame::default())?;
        assert!(sim.use_portal()?);
        let nether_arrive = sim.player.position;
        drop(sim);

        // Reopen immediately after OW -> Nether without an extra save call.
        let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!(sim.dimension, 1);
        assert_eq!(sim.player.position, nether_arrive);
        let below =
            BlockPos::from_coords([nether_arrive.x, nether_arrive.y - 0.5, nether_arrive.z]);
        sim.world.ensure_chunk(below.chunk())?;
        assert_eq!(sim.world.block(below), PORTAL_NETHER);
        assert_eq!(sim.world.block(below.offset(Direction::Down)), OBSIDIAN);

        // Return Nether -> OW and reopen immediately without an extra save call.
        sim.player.gamemode = Gamemode::Creative;
        sim.player.flying = true;
        sim.player.position =
            glam::DVec3::new(nether_arrive.x, nether_arrive.y + 10.0, nether_arrive.z);
        for _ in 0..12 {
            sim.step(InputFrame::default())?;
        }
        sim.player.position = nether_arrive;
        sim.step(InputFrame::default())?;
        sim.step(InputFrame::default())?;
        assert!(sim.use_portal()?);
        let ow_return = sim.player.position;
        drop(sim);

        let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!(sim.dimension, 0);
        assert_eq!(sim.player.position, ow_return);
        assert_eq!(ow_return.y, 21.5);
        let home_below = BlockPos::from_coords([ow_return.x, ow_return.y - 0.5, ow_return.z]);
        sim.world.ensure_chunk(home_below.chunk())?;
        assert_eq!(sim.world.block(home_below), PORTAL_NETHER);
        assert_eq!(sim.world.block(marker), GLASS);
    }
    {
        use bta_world::{
            entities::{MobSpecies, WorldEntityKind},
            machines::BlastFurnace,
        };
        let tmp = Temp::new()?;
        let mut sim = Sim::new(World::create_new(
            &tmp.0,
            "Machines",
            FLAT_ORIGIN_SEED,
            WorldType::Flat,
        )?)?;
        let p = |x| BlockPos { x, y: 15, z: 4 };
        let sign = p(3);
        assert!(sim.world.set_block(sign.offset(Direction::Down), STONE, 0));
        sim.player.position = glam::DVec3::new(3.5, 17., 4.5);
        let sign_item = 16451;
        sim.inventory.slots[0] = Some(ItemStack::new(sign_item, 1));
        sim.step(InputFrame {
            pitch: Some(90.),
            use_pressed: true,
            ..Default::default()
        })?;
        assert_eq!(sim.take_sign_editor_request(), Some(sign));
        let machine = Container::BlastFurnace(BlastFurnace {
            slots: [
                Some(ItemStack::new(16393, 1)),
                None,
                Some(ItemStack::new(16488, 2)),
                None,
            ],
            burn_ticks: 140,
            cook_ticks: 32,
            max_burn_ticks: 1600,
        });
        sim.world.set_block(p(2), FURNACE_BLAST_IDLE, 3);
        assert!(sim.world.set_container(p(2), machine.clone()));
        sim.world.set_block(p(2), FURNACE_BLAST_ACTIVE, 3);
        assert_eq!(sim.world.container(p(2)), Some(machine.clone()));
        let lines = [
            "quarry".into(),
            "".into(),
            "← north".into(),
            "line four".into(),
        ];
        assert!(sim.finish_sign_edit(sign, lines.clone(), 4));
        sim.world.set_block(p(4), CHEST_PLANKS_OAK, 8);
        sim.world.set_block(p(5), CHEST_PLANKS_OAK, 4);
        sim.inventory.slots[1] = Some(ItemStack::new(DIAMOND, 2));
        assert!(sim.click_container_slot(p(5), 53, Some(1)));
        assert_eq!(
            sim.container_slots(p(4))[53],
            Some(ItemStack::new(DIAMOND, 2))
        );
        assert!(sim.inventory.slots[1].is_none());
        let pos = glam::DVec3::new(8., 15., 4.);
        sim.entities.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Deer),
            pos,
            glam::DVec3::ZERO,
        );
        sim.save_dirty_chunks()?;
        let reopened = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!(reopened.world.container(p(2)), Some(machine));
        assert_eq!(reopened.world.container(p(3)), Some(Container::Sign(lines)));
        assert_eq!(reopened.sign_style(p(3)), (15, 4, false));
        assert_eq!(
            reopened.container_slots(p(5))[53],
            Some(ItemStack::new(DIAMOND, 2))
        );
        assert!(reopened.extended_entities().any(|e| e.pose.kind
            == WorldEntityKind::Mob(MobSpecies::Deer)
            && e.pose.position == pos));
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        use glam::DVec3;
        let tmp = Temp::new()?;
        let mut sim = Sim::new(World::create_new(
            &tmp.0,
            "Controls",
            FLAT_ORIGIN_SEED,
            WorldType::Flat,
        )?)?;
        sim.execute_command("/gamerule doMobSpawning false");
        sim.player.position = DVec3::new(4.5, 7., 4.5);
        for (i, slot) in sim.inventory.slots.iter_mut().enumerate() {
            *slot = Some(ItemStack::with_meta(STONE, (i + 1) as u16, 0));
        }
        sim.inventory.select(2);
        sim.inventory.cycle_hotbar_row(true);
        let foot = BlockPos { x: 4, y: 7, z: 5 };
        let head = foot.offset(Direction::South);
        sim.world.set_block(foot, 610, 0);
        sim.world.set_block(head, 610, 8);
        sim.seasons.time = 6000;
        sim.sleep_at(foot);
        assert!(!sim.player.sleeping);
        assert!(!sim.drain_feedback().is_empty());
        // This checkpoint requires a sleeping player. Java checks nightmares
        // independently of the natural mob spawning rule.
        sim.execute_command("/gamerule doNightmares false");
        sim.seasons.time = 18000;
        sim.sleep_at(foot);
        assert!(sim.player.sleeping);
        sim.execute_command("/score set 73");
        let flag = BlockPos { x: 3, y: 7, z: 5 };
        sim.world.set_block(flag, 712, 0);
        let pixels = std::array::from_fn(|i| (i % 4) as u8);
        assert!(sim.set_flag(flag, pixels, [None; 3]));
        for _ in 0..15 {
            sim.step(InputFrame::default())?;
        }
        sim.save_dirty_chunks()?;
        let slots = sim.inventory.slots;
        drop(sim);
        let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!(sim.flag(flag), Some((pixels, [None; 3])));
        assert_eq!(sim.inventory.slots, slots);
        assert_eq!(
            (
                sim.inventory.hotbar_offset,
                sim.inventory.active_slot_index()
            ),
            (27, 29)
        );
        assert_eq!(sim.player.score, 73);
        // SAVE-03: Player.readAdditionalSaveData wakes a player saved in bed and
        // stands them in the first free cell around the head.
        assert!(!sim.player.sleeping);
        assert_eq!(sim.player.sleep_pos, Some(head));
        assert_eq!(sim.world.meta(head) & 4, 0);
        assert_eq!(sim.player.position, glam::DVec3::new(3.5, 7.1, 6.5));
        sim.sleep_at(head);
        for _ in 0..99 {
            sim.step(InputFrame::default())?;
        }
        assert!(sim.player.sleeping);
        sim.step(InputFrame::default())?;
        assert!(!sim.player.sleeping);
        assert_eq!(sim.world.meta(head) & 4, 0);
        assert!(sim.seasons.time > 18100 && sim.sky_darkness(0.) < 4);
        sim.save_dirty_chunks()?;
        let saved = sim.world.storage.as_ref().unwrap().level.player.clone();
        let fields = saved.unwrap();
        assert_eq!(fields.get("Score"), Some(&Tag::Int(73)));
        assert_eq!(fields.get("SpawnZ"), Some(&Tag::Int(head.z)));
        assert_eq!(fields.get("CurrentItem"), Some(&Tag::Int(29)));
        assert_eq!(fields.get("HotbarOffset"), Some(&Tag::Int(27)));
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        let mut sim = Sim::new(World::create_new(
            &tmp.0,
            "Carry",
            FLAT_ORIGIN_SEED,
            WorldType::Flat,
        )?)?;
        sim.player.position = glam::DVec3::new(4.5, 7., 4.5);
        sim.player.pitch = 40.;
        sim.inventory.slots = [None; 36];
        let source = BlockPos { x: 4, y: 7, z: 6 };
        sim.world.set_block(source, BASKET, 0);
        let items = [((STONE, 3), 126), ((QUIVER, 0), 1)].into();
        assert!(sim.set_basket(source, items));
        sim.step(InputFrame {
            sneak: true,
            use_pressed: true,
            ..Default::default()
        })?;
        let expected = sim.player.held_object.clone().unwrap();
        sim.save_dirty_chunks()?;
        drop(sim);

        let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert_eq!(sim.world.block(source), AIR);
        assert_eq!(sim.player.held_object, Some(expected.clone()));
        let player = sim
            .world
            .storage
            .as_ref()
            .unwrap()
            .level
            .player
            .as_ref()
            .unwrap();
        let held = player.get("HeldObject").unwrap();
        assert_eq!(held.get_string("type"), Some("block"));
        assert_eq!(held.get("block"), Some(&Tag::Int(i32::from(BASKET))));
        assert_eq!(held.get("meta"), Some(&Tag::Short(0)));
        assert_eq!(held.get("entity"), expected.entity.as_ref());

        sim.step(InputFrame {
            commands: vec![InputCommand::DropItem],
            ..Default::default()
        })?;
        sim.save_dirty_chunks()?;
        drop(sim);
        let sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        assert!(sim.player.held_object.is_none());
        let player = sim
            .world
            .storage
            .as_ref()
            .unwrap()
            .level
            .player
            .as_ref()
            .unwrap();
        assert!(player.get("HeldObject").is_none());
        assert!(sim.tile_entities().any(
        |(_, c)| matches!(c, Container::Basket { items } if items.get(&(STONE, 3)) == Some(&126))
    ));
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        World::create_new(&tmp.0, "Repair", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        let section = |fill: i16| {
            Tag::compound([
                ("yPos", Tag::Int(4)),
                ("Blocks", Tag::ShortArray(vec![fill; 4096])),
            ])
        };
        let level = Tag::compound([(
            "Level",
            Tag::compound([
                ("Version", Tag::Int(3)),
                ("xPos", Tag::Int(6)),
                ("zPos", Tag::Int(0)),
                ("TerrainPopulated", Tag::Byte(1)),
                (
                    "Sections",
                    Tag::List {
                        elem_tag: 10,
                        // 16385 = stone (1) with the 0x4000 bit set.
                        items: vec![section(16385), section(STONE as i16 + 2)],
                    },
                ),
            ]),
        )]);
        bta_core::region::RegionFile::open_or_create(tmp.0.join("dimensions/0/region/r.0.0.mcr"))?
            .write_chunk_nbt(5, 0, "", &level)?;
        let mut w = World::open_save_dir(&tmp.0)?;
        let pos = BlockPos { x: 85, y: 70, z: 3 };
        w.ensure_chunk(pos.chunk())?;
        assert_eq!(w.block(pos), STONE);
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        World::create_new(&tmp.0, "Heights", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        let level = Tag::compound([(
            "Level",
            Tag::compound([
                ("Version", Tag::Int(3)),
                ("xPos", Tag::Int(4)),
                ("zPos", Tag::Int(0)),
                ("TerrainPopulated", Tag::Byte(1)),
                (
                    "Sections",
                    Tag::List {
                        elem_tag: 10,
                        items: vec![Tag::compound([
                            ("yPos", Tag::Int(3)),
                            ("Blocks", Tag::ShortArray(vec![STONE as i16; 4096])),
                        ])],
                    },
                ),
            ]),
        )]);
        bta_core::region::RegionFile::open_or_create(tmp.0.join("dimensions/0/region/r.0.0.mcr"))?
            .write_chunk_nbt(4, 0, "", &level)?;
        let mut w = World::open_save_dir(&tmp.0)?;
        w.ensure_chunk(ChunkPos { x: 4, z: 0 })?;
        assert_eq!(w.height(70, 5), Some(64));
        let data = w.chunk_data(ChunkPos { x: 4, z: 0 }).unwrap();
        assert_eq!(data.height_at(6, 5), 64);
        assert_eq!(data.average_block_height, 64);
        assert_eq!(
            data.sections[4].as_ref().unwrap().get_sky_light(6, 0, 5),
            15
        );
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        World::create_new(&tmp.0, "Tiles", FLAT_ORIGIN_SEED, WorldType::Flat)?;
        let pos = ChunkPos { x: 5, z: 2 };
        let tile = |x, y, z, count| {
            Tag::compound([
                ("id", Tag::String("minecraft:basket".into())),
                ("x", Tag::Int(x)),
                ("y", Tag::Int(y)),
                ("z", Tag::Int(z)),
                (
                    "Items",
                    Tag::List {
                        elem_tag: 10,
                        items: vec![Tag::compound([
                            ("id", Tag::Short(STONE as i16)),
                            ("Damage", Tag::Short(0)),
                            ("Count", Tag::Short(count)),
                        ])],
                    },
                ),
            ])
        };
        let entity = |x: f64| {
            Tag::compound([
                ("id", Tag::String("minecraft:pig".into())),
                (
                    "Pos",
                    Tag::List {
                        elem_tag: 6,
                        items: [x, 81., 40.].map(Tag::Double).to_vec(),
                    },
                ),
            ])
        };
        let list = |items| Tag::List {
            elem_tag: 10,
            items,
        };
        write_chunk(
            &tmp.0,
            pos,
            vec![
                (
                    "TileEntities",
                    // Wrong chunk but the right cell, then a stone cell.
                    list(vec![tile(3, 69, 5, 9), tile(84, 69, 37, 1)]),
                ),
                ("Entities", list(vec![entity(85.), entity(200.)])),
            ],
        )?;
        let mut w = World::open_save_dir(&tmp.0)?;
        w.ensure_chunk(pos)?;
        let basket = BlockPos {
            x: 83,
            y: 69,
            z: 37,
        };
        assert_eq!(w.block(basket), BASKET);
        let Some(Container::Basket { items }) = w.container(basket) else {
            panic!("the basket lost its tile");
        };
        assert_eq!(items[&(STONE, 0)], 9);
        let data = w.chunk_data(pos).unwrap();
        assert_eq!(data.tile_entities.len(), 1);
        assert_eq!(data.tile_entities[0].get_int("x"), Some(83));
        assert_eq!(data.entities.len(), 1);
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        let kind = WorldType::OverworldDefault;
        World::create_new(&tmp.0, "Climate", 12345, kind)?;
        let expected = World::new(12345, kind).generator.generate(5, 2);
        for (z, name) in [(2, "example:removed"), (3, "minecraft:overworld.desert")] {
            let pos = ChunkPos { x: 5, z };
            write_chunk(
                &tmp.0,
                pos,
                vec![(
                    "Registries",
                    Tag::compound([("Biomes", Tag::compound([(name, Tag::Int(5))]))]),
                )],
            )?;
            let mut w = World::open_save_dir(&tmp.0)?;
            w.ensure_chunk(pos)?;
            let at = BlockPos {
                x: 84,
                y: 70,
                z: z * 16 + 6,
            };
            if z == 2 {
                assert_eq!(
                    w.temperature_at(at.x, at.z),
                    Some(expected.temperature_map[4 << 4 | 6])
                );
                let id = expected.sections[4].as_ref().unwrap().get_biome(4, 6, 6);
                let native = expected
                    .biome_registry
                    .iter()
                    .find(|(_, v)| **v == i32::from(id))
                    .unwrap()
                    .0;
                assert_eq!(w.biome_at(at), Some(native.as_str()));
                assert!(!w.chunk_data(pos).unwrap().biome_registry.contains_key(name));
            } else {
                // A registered saved biome is kept.
                assert_eq!(w.biome_at(at), Some(name));
            }
        }
    }
    Ok(())
}

/// Write one version 3 chunk of stone at section 4 into the Overworld.
fn write_chunk(
    root: &Path,
    pos: ChunkPos,
    extra: Vec<(&str, bta_core::nbt::NbtTag)>,
) -> io::Result<()> {
    use bta_core::nbt::NbtTag as Tag;
    let mut blocks = vec![STONE as i16; 4096];
    // A basket at chunk-local (3, 69, 5), in Y, Z, X section order.
    blocks[5 << 8 | 5 << 4 | 3] = BASKET as i16;
    let mut fields = vec![
        ("Version", Tag::Int(3)),
        ("xPos", Tag::Int(pos.x)),
        ("zPos", Tag::Int(pos.z)),
        ("TerrainPopulated", Tag::Byte(1)),
        (
            "Sections",
            Tag::List {
                elem_tag: 10,
                items: vec![Tag::compound([
                    ("yPos", Tag::Int(4)),
                    ("Blocks", Tag::ShortArray(blocks)),
                    ("BiomeMap", Tag::ByteArray(vec![5; 512])),
                ])],
            },
        ),
    ];
    fields.extend(extra);
    let fields = fields.into_iter().map(|(k, v)| (k.into(), v)).collect();
    let level = Tag::compound([("Level", Tag::Compound(fields))]);
    bta_core::region::RegionFile::open_or_create(root.join("dimensions/0/region/r.0.0.mcr"))?
        .write_chunk_nbt(pos.x, pos.z, "", &level)
}

fn player_fields(sim: &Sim) -> bta_core::nbt::Compound {
    let storage = sim.world.storage.as_ref().unwrap();
    storage.level.player.clone().unwrap()
}

/// A flat save with a bed whose head is at (4, 7, 6), facing south.
fn bed_world(root: &Path) -> anyhow::Result<(Sim, BlockPos)> {
    let mut sim = Sim::new(World::create_new(
        root,
        "Bed",
        FLAT_ORIGIN_SEED,
        WorldType::Flat,
    )?)?;
    sim.execute_command("/gamerule doMobSpawning false");
    // An open field at night is unsafe; nightmares have their own tests.
    sim.execute_command("/gamerule doNightmares false");
    let head = BlockPos { x: 4, y: 7, z: 6 };
    sim.world.set_block(head.offset(Direction::North), 610, 0);
    sim.world.set_block(head, 610, 8);
    sim.player.position = glam::DVec3::new(4.5, 7., 3.5);
    sim.seasons.time = 18000;
    Ok((sim, head))
}

fn die_and_respawn(sim: &mut Sim) -> io::Result<()> {
    sim.player.health = 0;
    sim.player.dead = true;
    sim.step(InputFrame::default())?;
    sim.step(InputFrame {
        commands: vec![InputCommand::Respawn],
        ..Default::default()
    })?;
    Ok(())
}

/// WORLD-22: reach is three blocks per axis from the head's corner, and the
/// sleeper lies towards the head in a 0.2 block box. WORLD-42: an occupied bit
/// nobody sleeps behind does not block the bed, but is cleared by day.
#[test]
fn storage_beds_respawn_and_ridden_mount() -> anyhow::Result<()> {
    {
        let tmp = Temp::new()?;
        let (mut sim, head) = bed_world(&tmp.0)?;
        sim.player.position.z = 2.9;
        sim.sleep_at(head);
        assert!(!sim.player.sleeping && sim.drain_feedback().is_empty());
        sim.player.position.z = 3.5;
        sim.world.set_block(head, 610, 8 | 4);
        sim.seasons.time = 6000;
        sim.sleep_at(head);
        assert!(!sim.player.sleeping);
        assert_eq!(sim.world.meta(head), 8);
        assert_eq!(
            sim.drain_feedback(),
            [
                "Respawn point set.",
                "You can only sleep at night or during thunderstorms."
            ]
        );
        sim.world.set_block(head, 610, 8 | 4);
        sim.seasons.time = 18000;
        sim.sleep_at(head);
        assert!(sim.player.sleeping);
        assert!(sim.drain_feedback().is_empty(), "the spawn was already set");
        assert_eq!(sim.player.position, glam::DVec3::new(4.5, 7.9375, 6. + 0.9));
        sim.wake_up();
        assert_eq!(sim.player.position, glam::DVec3::new(3.5, 7.1, 5.5));
    }
    {
        let tmp = Temp::new()?;
        let (mut sim, head) = bed_world(&tmp.0)?;
        sim.sleep_at(head);
        sim.wake_up();
        sim.drain_feedback();
        sim.player.position = glam::DVec3::new(30.5, 7., 3.5);
        die_and_respawn(&mut sim)?;
        assert_eq!(sim.player.position.x, 3.5);
        assert_eq!(sim.player.position.z, 5.5);
        sim.save_dirty_chunks()?;
        assert_eq!(
            player_fields(&sim)["LastDeathX"],
            bta_core::nbt::NbtTag::Int(30)
        );
        sim.player.position = glam::DVec3::new(26.5, 7., 3.5);
        sim.world.set_block(head, AIR, 0);
        sim.step(InputFrame::default())?;
        sim.save_dirty_chunks()?;
        assert!(!player_fields(&sim).contains_key("LastDeathX"));
        assert!(player_fields(&sim).contains_key("SpawnX"));
        die_and_respawn(&mut sim)?;
        assert_eq!(
            sim.drain_feedback(),
            ["Your home bed was missing or obstructed."]
        );
        let spawn = sim.world_spawn_position();
        assert_eq!(sim.player.position.x, f64::from(spawn.x) + 0.5);
        assert_eq!(sim.player.position.y, f64::from(spawn.y) + 1.);
        sim.save_dirty_chunks()?;
        assert!(!player_fields(&sim).contains_key("SpawnX"));
    }
    {
        let tmp = Temp::new()?;
        let kind = WorldType::OverworldDefault;
        let mut sim = Sim::new(World::create_new(&tmp.0, "Spawn", 12345, kind)?)?;
        let old = sim.world_spawn_position();
        for y in 0..128 {
            sim.world.set_block(BlockPos { y, ..old }, AIR, 0);
        }
        die_and_respawn(&mut sim)?;
        let new = sim.world_spawn_position();
        assert_ne!((new.x, new.z), (old.x, old.z));
        assert_eq!(new.y, old.y);
        let below = BlockPos {
            y: new.y - 1,
            ..new
        };
        assert!(sim.world.block(new) != AIR || sim.world.block(below) != AIR);
    }
    {
        let tmp = Temp::new()?;
        let (mut sim, _) = bed_world(&tmp.0)?;
        sim.travel_to(portal::destination(0, sim.player.position).unwrap())?;
        assert_eq!(sim.dimension, 1);
        die_and_respawn(&mut sim)?;
        assert_eq!(sim.dimension, 0);
        assert_eq!(sim.world.generator.world_type, WorldType::Flat);
        let spawn = sim.world_spawn_position();
        assert_eq!(sim.player.position.x, f64::from(spawn.x) + 0.5);
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let tmp = Temp::new()?;
        let (mut sim, _) = bed_world(&tmp.0)?;
        sim.save_dirty_chunks()?;
        drop(sim);
        let path = tmp.0.join("level.dat");
        let (name, mut level) = bta_core::nbt::read_gzip_file(&path)?;
        let doubles = |v: [f64; 3]| Tag::List {
            elem_tag: 6,
            items: v.map(Tag::Double).to_vec(),
        };
        if let Tag::Compound(root) = &mut level
            && let Some(Tag::Compound(data)) = root.get_mut("Data")
            && let Some(Tag::Compound(player)) = data.get_mut("Player")
        {
            player.insert(
                "Vehicle".into(),
                Tag::compound([
                    ("id", Tag::String("minecraft:pig".into())),
                    ("Pos", doubles([4.5, 7., 3.5])),
                    ("Motion", doubles([0.; 3])),
                    ("Saddle", Tag::Byte(1)),
                    ("Health", Tag::Short(7)),
                ]),
            );
        }
        bta_core::nbt::write_gzip_file(&path, &name, &level)?;
        let pigs = |sim: &Sim| {
            sim.world
                .loaded_chunks()
                .flat_map(|p| sim.world.chunk_data(p).unwrap().entities)
                .filter(|t| t.get_string("id") == Some("minecraft:pig"))
                .count()
        };
        for _ in 0..2 {
            let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
            assert!(sim.mounted_entity().is_some());
            sim.save_dirty_chunks()?;
            let vehicle = &player_fields(&sim)["Vehicle"];
            assert_eq!(vehicle.get_short("Health"), Some(7));
            assert_eq!(pigs(&sim), 0);
        }
        let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
        sim.step(InputFrame {
            sneak: true,
            ..Default::default()
        })?;
        assert_eq!(sim.mounted_entity(), None);
        sim.save_dirty_chunks()?;
        assert!(!player_fields(&sim).contains_key("Vehicle"));
        assert_eq!(pigs(&sim), 1);
    }
    Ok(())
}

fn prepare_chunk_for_insert_dirty_flag_and_async_coalescing() -> anyhow::Result<()> {
    let tmp = Temp::new()?;
    let mut sim = Sim::new(World::create_new(
        &tmp.0,
        "Coalesce",
        FLAT_ORIGIN_SEED,
        WorldType::Flat,
    )?)?;
    sim.world.set_async_eviction(true);

    // Populate a row of chunks and flush via repeated async pause_screen_save ticks
    // followed by a final save_dirty_chunks (which also discards stale queued metadata).
    let positions: Vec<ChunkPos> = (0..16).map(|x| ChunkPos { x, z: 0 }).collect();
    sim.world.ensure_chunks(positions.clone())?;
    for (i, &p) in positions.iter().enumerate() {
        sim.world.set_block(
            BlockPos {
                x: p.x * 16 + 1,
                y: 8,
                z: 1,
            },
            if i % 2 == 0 { STONE } else { SAND },
            0,
        );
    }
    // Enqueue first wave asynchronously across multiple regions, then modify chunk (0, 0)
    // again so coalesced/follow-up region writes keep the newest snapshot.
    let multi_region = [
        ChunkPos { x: -1, z: -1 },
        ChunkPos { x: 33, z: 0 },
        ChunkPos { x: 0, z: 32 },
    ];
    sim.world.ensure_chunks(multi_region)?;
    for p in multi_region {
        sim.world.set_block(
            BlockPos {
                x: p.x * 16 + 2,
                y: 8,
                z: p.z * 16 + 2,
            },
            LOG_OAK,
            0,
        );
    }
    assert!(!sim.pause_screen_save(0)?);
    sim.world.set_block(BlockPos { x: 1, y: 8, z: 1 }, DIRT, 0);
    let _ = sim.pause_screen_save(1)?;
    let _ = sim.pause_screen_save(2)?;
    sim.save_dirty_chunks()?;
    drop(sim);

    // Reopening clean saved chunks must report dirty = false, while a brand-new chunk
    // reports dirty = true, and all coalesced edits must be on disk.
    let mut reopened = World::open_save_dir(&tmp.0)?;
    for p in multi_region {
        let (data, dirty) = World::prepare_chunk_for_insert(
            reopened.storage.as_ref(),
            &reopened.generator,
            &reopened.blocks,
            p,
        )?;
        assert!(!dirty, "multi-region saved chunk {p:?} should be clean");
        assert_eq!(data.get_block(2, 8, 2) & 0x3fff, LOG_OAK);
    }
    for (i, &p) in positions.iter().enumerate() {
        let (data, dirty) = World::prepare_chunk_for_insert(
            reopened.storage.as_ref(),
            &reopened.generator,
            &reopened.blocks,
            p,
        )?;
        assert!(!dirty, "clean saved chunk {p:?} should not be marked dirty");
        let expected = if i == 0 {
            DIRT
        } else if i % 2 == 0 {
            STONE
        } else {
            SAND
        };
        assert_eq!(data.get_block(1, 8, 1) & 0x3fff, expected);
    }
    let (_, fresh_dirty) = World::prepare_chunk_for_insert(
        reopened.storage.as_ref(),
        &reopened.generator,
        &reopened.blocks,
        ChunkPos { x: 99, z: 99 },
    )?;
    assert!(fresh_dirty, "newly generated chunk must be marked dirty");

    // A saved chunk needing repair (unknown block ID) must still report dirty = true.
    let repair_pos = ChunkPos { x: 2, z: 0 };
    let mut bad = reopened
        .storage
        .as_ref()
        .unwrap()
        .load_chunk(repair_pos)?
        .unwrap();
    // A relocated chunk needs rewriting, but its existing height map stays intact.
    let mut misplaced = bad.clone();
    misplaced.height_map[0] = 42;
    bta_core::region::RegionFile::open_or_create(tmp.0.join("dimensions/0/region/r.1.0.mcr"))?
        .write_chunk_nbt(32, 0, "", &misplaced.to_nbt())?;
    let (relocated, dirty) = World::prepare_chunk_for_insert(
        reopened.storage.as_ref(),
        &reopened.generator,
        &reopened.blocks,
        ChunkPos { x: 32, z: 0 },
    )?;
    assert!(dirty);
    assert_eq!((relocated.x_pos, relocated.z_pos), (32, 0));
    assert_eq!(relocated.height_map[0], 42);

    bad.sections[0].as_mut().unwrap().blocks[0] = 0x3ffe;
    reopened.storage.as_ref().unwrap().save_chunk(&bad)?;
    let (repaired, repaired_dirty) = World::prepare_chunk_for_insert(
        reopened.storage.as_ref(),
        &reopened.generator,
        &reopened.blocks,
        repair_pos,
    )?;
    assert!(repaired_dirty, "repaired chunk must be marked dirty");
    assert_eq!(repaired.get_block(0, 0, 0) & 0x3fff, AIR);

    // Batch loading during travel must also persist both kinds of repair.
    let moved = ChunkPos { x: 32, z: 0 };
    reopened.ensure_chunks([repair_pos, moved])?;
    reopened.save_dirty_chunks()?;
    let storage = reopened.storage.as_ref().unwrap();
    assert_eq!(
        storage.load_chunk(repair_pos)?.unwrap().get_block(0, 0, 0) & 0x3fff,
        AIR
    );
    let (_, still_dirty) = World::prepare_chunk_for_insert(
        Some(storage),
        &reopened.generator,
        &reopened.blocks,
        moved,
    )?;
    assert!(!still_dirty, "batch load failed to persist relocation");
    Ok(())
}

fn region_snapshot(root: &Path) -> anyhow::Result<Vec<(PathBuf, Vec<u8>)>> {
    let dir = root.join("dimensions/0/region");
    let mut files = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "mcr") {
                files.push((path.clone(), fs::read(&path)?));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

#[test]
fn clean_reopen_quit_save_does_not_rewrite_region_files() -> anyhow::Result<()> {
    let tmp = Temp::new()?;
    let mut sim = Sim::new(World::create_new(
        &tmp.0,
        "CleanQuit",
        FLAT_ORIGIN_SEED,
        WorldType::Flat,
    )?)?;
    let positions: Vec<ChunkPos> = (-2..=2)
        .flat_map(|z| (-2..=2).map(move |x| ChunkPos { x, z }))
        .collect();
    sim.world.ensure_chunks(positions.clone())?;
    sim.world.set_block(BlockPos { x: 1, y: 8, z: 1 }, STONE, 0);
    sim.save_dirty_chunks()?;
    drop(sim);

    let mut reopened = Sim::new(World::open_save_dir(&tmp.0)?)?;
    reopened.world.ensure_chunks(positions.clone())?;
    for &p in &positions {
        let (_, dirty) = World::prepare_chunk_for_insert(
            reopened.world.storage.as_ref(),
            &reopened.world.generator,
            &reopened.world.blocks,
            p,
        )?;
        assert!(!dirty, "saved chunk {p:?} should load clean");
    }
    let before = region_snapshot(&tmp.0)?;
    assert!(
        !before.is_empty(),
        "expected region files before clean quit save"
    );
    reopened.save_dirty_chunks()?;
    let after = region_snapshot(&tmp.0)?;
    assert_eq!(before, after, "clean quit save rewrote region files");

    reopened
        .world
        .set_block(BlockPos { x: 2, y: 8, z: 2 }, DIRT, 0);
    reopened.save_dirty_chunks()?;
    drop(reopened);

    let edited = World::open_save_dir(&tmp.0)?;
    assert_eq!(
        edited
            .storage
            .as_ref()
            .unwrap()
            .load_chunk(ChunkPos { x: 0, z: 0 })?
            .unwrap()
            .get_block(2, 8, 2)
            & 0x3fff,
        DIRT
    );
    Ok(())
}

#[test]
fn immediate_quit_needs_no_pause_checkpoint() -> anyhow::Result<()> {
    use bta_world::entities::{EntityKind, MobKind};
    use glam::DVec3;

    let tmp = Temp::new()?;
    let mut sim = Sim::new(World::create_new(
        &tmp.0,
        "ImmediateQuit",
        FLAT_ORIGIN_SEED,
        WorldType::Flat,
    )?)?;
    let repaired = ChunkPos { x: 2, z: 0 };
    sim.world.ensure_chunk(repaired)?;
    sim.save_dirty_chunks()?;
    let storage = sim.world.storage.as_ref().unwrap();
    let mut bad = storage.load_chunk(repaired)?.unwrap();
    bad.sections[0].as_mut().unwrap().blocks[0] = 0x3ffe;
    storage.save_chunk(&bad)?;
    drop(sim);

    let mut sim = Sim::new(World::open_save_dir(&tmp.0)?)?;
    sim.world.set_async_eviction(true);
    let generated = ChunkPos { x: 3, z: 0 };
    sim.world.ensure_chunks([repaired, generated])?;
    sim.entities.spawn(
        EntityKind::Passive(MobKind::Pig),
        DVec3::new(4., 7., 4.),
        DVec3::ZERO,
    );
    sim.world.set_block(BlockPos { x: 0, y: 8, z: 0 }, STONE, 0);
    // A press on the first pause frame goes straight to the close worker.
    sim.save_dirty_chunks()?;
    drop(sim);

    let storage = WorldStorage::open(&tmp.0)?;
    let origin = storage.load_chunk(ChunkPos { x: 0, z: 0 })?.unwrap();
    assert_eq!(origin.get_block(0, 8, 0) & 0x3fff, STONE);
    assert_eq!(origin.entities.len(), 1);
    assert_eq!(origin.entities[0].get_string("id"), Some("minecraft:pig"));
    assert_eq!(
        storage.load_chunk(repaired)?.unwrap().get_block(0, 0, 0) & 0x3fff,
        AIR
    );
    assert!(storage.load_chunk(generated)?.is_some());
    Ok(())
}
