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
struct Temp(PathBuf);
impl Temp {
    fn new() -> io::Result<Self> {
        let p = std::env::temp_dir().join(format!(
            "bta-world-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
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
    println!(
        "Prism flat test copy reopened with torch ID {}, metadata 5, light levels 14 and 13",
        TORCH_COAL
    );
    Ok(())
}
#[test]
fn new_negative_region_and_chest() -> io::Result<()> {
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
    Ok(())
}

#[test]
fn sim_checkpoint_roundtrip() -> io::Result<()> {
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
    assert!(sim.player.creative);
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
    Ok(())
}

#[test]
fn concurrent_region_writes() -> io::Result<()> {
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
    Ok(())
}
