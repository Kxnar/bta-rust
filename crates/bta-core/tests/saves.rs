mod common;
use anyhow::{Context, Result, ensure};
use bta_core::{
    chunk::ChunkData,
    level::{DimensionData, LevelData},
    nbt::{read_gzip_file, write_gzip_file},
    region::RegionFile,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            walk(&e.path(), out)?
        } else {
            out.push(e.path())
        }
    }
    Ok(())
}
#[test]
#[ignore = "slow local Prism save scan; run with --ignored or gate.py --parity"]
fn prism_saves() -> Result<()> {
    let prism = common::prism();
    if !prism.try_exists()? {
        println!("Prism directory absent; skipping save scan");
        return Ok(());
    }
    let mut count = 0;
    let mut regions = 0;
    let mut levels = 0;
    let mut dimensions = 0;
    for instance in ["bta.v8.0.1.mmc", "BTA-Legacy-Reborn"] {
        let base = prism
            .join("instances")
            .join(instance)
            .join("minecraft/saves");
        for name in [
            "New World",
            if instance.starts_with("bta.") {
                "flat test"
            } else {
                "legacyui_tutorial"
            },
        ] {
            ensure!(base.join(name).join("dimensions/0/dimension.dat").is_file());
            ensure!(base.join(name).join("level.dat").is_file());
        }
        let mut files = vec![];
        walk(&base, &mut files)?;
        files.sort();
        for p in files {
            if p.extension().is_some_and(|e| e == "mcr") {
                let mut region =
                    RegionFile::open_readonly(&p).with_context(|| p.display().to_string())?;
                regions += 1;
                for (x, z) in region.list_present_slots().collect::<Vec<_>>() {
                    let (_, tag) = region
                        .read_chunk_nbt(x, z)
                        .with_context(|| format!("{p:?} {x},{z}"))?;
                    let c = ChunkData::from_nbt(&tag).with_context(|| format!("{p:?} {x},{z}"))?;
                    ensure!((c.x_pos & 31, c.z_pos & 31) == (x, z));
                    count += 1;
                }
            } else if p.file_name().is_some_and(|n| n == "level.dat") {
                let t = read_gzip_file(&p)?.1;
                let l = LevelData::from_nbt(&t)?;
                ensure!(l.version == 19135);
                assert_eq!(l.to_nbt(), t);
                levels += 1;
            } else if p.file_name().is_some_and(|n| n == "dimension.dat") {
                let t = read_gzip_file(&p)?.1;
                let d = DimensionData::from_nbt(&t)?;
                ensure!(!d.world_type.is_empty());
                assert_eq!(d.to_nbt(), t);
                dimensions += 1;
            }
        }
    }
    println!(
        "Decoded {count} chunks in {regions} regions, {levels} level.dat files and {dimensions} dimension.dat files, 0 errors."
    );
    let world = prism.join("instances/bta.v8.0.1.mmc/minecraft/saves/New World");
    let tmp = common::TempDir::new();
    let region = tmp.0.join("copy.mcr");
    fs::copy(world.join("dimensions/0/region/r.0.2.mcr"), &region)?;
    fs::copy(world.join("level.dat"), tmp.0.join("level.dat"))?;
    let level = LevelData::from_world_dir(&tmp.0)?;
    write_gzip_file(tmp.0.join("level.dat"), "", &level.to_nbt())?;
    assert_eq!(LevelData::from_world_dir(&tmp.0)?, level);
    let mut r = RegionFile::open_or_create(&region)?;
    let (_, raw) = r.read_chunk_nbt(11, 4)?;
    let c = ChunkData::from_nbt(&raw)?;
    assert_eq!((c.x_pos, c.z_pos, c.height_map[0]), (11, 68, 128));
    assert_eq!(
        (0..6).map(|y| c.get_block(0, y, 0)).collect::<Vec<_>>(),
        [260, 2, 260, 2, 2, 2]
    );
    for k in [
        "minecraft:overworld.seasonal_forest",
        "minecraft:overworld.birch_forest",
    ] {
        ensure!(c.biome_registry.contains_key(k));
    }
    let slots = r.list_present_slots().collect::<Vec<_>>();
    for &(x, z) in &slots {
        let (name, raw) = r.read_chunk_nbt(x, z)?;
        r.write_chunk_nbt(x, z, &name, &ChunkData::from_nbt(&raw)?.to_nbt())?;
    }
    drop(r);
    let mut rewritten = RegionFile::open_readonly(region)?;
    let mut original = RegionFile::open_readonly(world.join("dimensions/0/region/r.0.2.mcr"))?;
    for &(x, z) in &slots {
        let (old_name, old) = original.read_chunk_nbt(x, z)?;
        let (new_name, new) = rewritten.read_chunk_nbt(x, z)?;
        assert_eq!(old_name, new_name);
        assert_eq!(ChunkData::from_nbt(&old)?, ChunkData::from_nbt(&new)?);
    }
    println!(
        "Reopened and compared all {} rewritten chunks in the temporary region copy.",
        slots.len()
    );
    fs::rename(tmp.0.join("level.dat"), tmp.0.join("level.dat_old"))?;
    fs::write(tmp.0.join("level.dat"), b"broken primary")?;
    assert_eq!(LevelData::from_world_dir(&tmp.0)?, level);
    Ok(())
}

#[test]
fn corrupt_region_slot_recovery() -> Result<()> {
    let tmp = common::TempDir::new();
    let path = tmp.0.join("r.0.0.mcr");
    let good = ChunkData {
        x_pos: 1,
        ..Default::default()
    }
    .to_nbt();
    let bad = ChunkData::default().to_nbt();
    for corrupt in ["alias", "past EOF", "overstated count"] {
        fs::File::create(&path)?;
        let mut region = RegionFile::open_or_create(&path)?;
        region.write_chunks_batch([(0, 0, "", &bad), (1, 0, "", &good)])?;
        drop(region);

        let mut bytes = fs::read(&path)?;
        let location = match corrupt {
            "alias" => u32::from_be_bytes(bytes[4..8].try_into().unwrap()),
            "past EOF" => ((bytes.len() / 4096) as u32) << 8 | 1,
            _ => u32::from_be_bytes(bytes[..4].try_into().unwrap()) + 1,
        };
        bytes[..4].copy_from_slice(&location.to_be_bytes());
        fs::write(&path, bytes)?;

        let mut region = RegionFile::open_readonly(&path)?;
        assert_eq!(region.read_chunk_nbt(1, 0)?.1, good, "{corrupt}");
        assert_eq!(
            region.read_chunk_nbt(0, 0).unwrap_err().kind(),
            io::ErrorKind::NotFound,
            "{corrupt}"
        );
        drop(region);

        let mut region = RegionFile::open_or_create(&path)?;
        region.write_chunk_nbt(0, 0, "", &bad)?;
        drop(region);
        let mut region = RegionFile::open_readonly(&path)?;
        assert_eq!(region.read_chunk_nbt(0, 0)?.1, bad);
        assert_eq!(region.read_chunk_nbt(1, 0)?.1, good);
    }
    Ok(())
}
