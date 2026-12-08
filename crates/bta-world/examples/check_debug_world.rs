//! Verify a local fixture made by crates/bta-prepare/java/BtaDebugWorld.java.
use anyhow::{Context, Result, ensure};
use bta_core::nbt::NbtTag;
use bta_world::{
    BlockPos, ChunkData, ChunkPos, InputFrame, Sim, World, WorldStorage, WorldType,
    entities::WorldEntityKind,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

const BTA_8_0_1_BLOCK_IDS: usize = 454;
const BTA_8_0_1_EXHIBITS: usize = 619;
const BTA_8_0_1_MOBS: usize = 39;

fn check_count(label: &str, actual: usize, expected: usize) -> Result<()> {
    ensure!(
        actual == expected,
        "{label}: expected {expected}, found {actual}"
    );
    Ok(())
}

fn read_table<const N: usize>(path: &Path) -> Result<Vec<[String; N]>> {
    fs::read_to_string(path)
        .with_context(|| format!("reading {}", path.display()))?
        .lines()
        .skip(1)
        .map(|line| {
            line.split('\t')
                .map(str::to_owned)
                .collect::<Vec<_>>()
                .try_into()
                .map_err(|_| anyhow::anyhow!("wrong column count: {line}"))
        })
        .collect()
}

#[derive(Default)]
struct Chunks(BTreeMap<ChunkPos, ChunkData>);

impl Chunks {
    fn get(&mut self, storage: &WorldStorage, pos: ChunkPos) -> Result<&ChunkData> {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.0.entry(pos) {
            entry.insert(
                storage
                    .load_chunk(pos)?
                    .with_context(|| format!("missing saved chunk {pos:?}"))?,
            );
        }
        Ok(&self.0[&pos])
    }

    fn check_block(
        &mut self,
        storage: &WorldStorage,
        pos: BlockPos,
        id: u16,
        meta: u8,
    ) -> Result<()> {
        let chunk = self.get(storage, pos.chunk())?;
        let (x, y, z) = ((pos.x & 15) as usize, pos.y as usize, (pos.z & 15) as usize);
        let actual_meta = chunk.sections[y >> 4]
            .as_ref()
            .map_or(0, |section| section.get_meta(x, y & 15, z));
        let actual = (chunk.get_block(x, y, z), actual_meta);
        ensure!(
            actual == (id, meta),
            "{pos:?}: expected {id}:{meta}, got {actual:?}"
        );
        Ok(())
    }
}

fn main() -> Result<()> {
    let root = PathBuf::from(env::args_os().nth(1).context("pass a fixture directory")?);
    let gallery_path = root.join("BTA Debug Gallery");
    let mut chunks = Chunks::default();
    let gallery = WorldStorage::open(&gallery_path)?;
    let raw_path = root.join("BTA Raw Metadata");
    let raw = WorldStorage::open(&raw_path)?;
    ensure!(World::open_save_dir(raw_path)?.generator.world_type == WorldType::Debug);

    let exhibit_rows = read_table::<6>(&root.join("gallery-blocks.tsv"))?;
    check_count(
        "gallery block exhibits",
        exhibit_rows.len(),
        BTA_8_0_1_EXHIBITS,
    )?;
    let mut gallery_ids = BTreeSet::new();
    let mut gallery_states = BTreeSet::new();
    let mut gallery_positions = BTreeSet::new();
    for [id, _, meta, x, y, z] in &exhibit_rows {
        let pos = BlockPos {
            x: x.parse()?,
            y: y.parse()?,
            z: z.parse()?,
        };
        let id = id.parse()?;
        let meta = meta.parse()?;
        ensure!(
            gallery_states.insert((id, meta)),
            "duplicate gallery state {id}:{meta}"
        );
        ensure!(
            gallery_positions.insert((pos.x, pos.y, pos.z)),
            "duplicate gallery exhibit at {pos:?}"
        );
        chunks.check_block(&gallery, pos, id, meta)?;
        gallery_ids.insert(id);
    }
    let mob_rows = read_table::<5>(&root.join("gallery-mobs.tsv"))?;
    check_count("gallery mobs", mob_rows.len(), BTA_8_0_1_MOBS)?;
    let mut labels = BTreeSet::new();
    let mut native_mobs = BTreeMap::new();
    for [id, label, x, y, z] in &mob_rows {
        ensure!(labels.insert(label), "duplicate gallery mob label {label}");
        let pos = BlockPos {
            x: x.parse()?,
            y: y.parse()?,
            z: z.parse()?,
        };
        let chunk = chunks.get(&gallery, pos.chunk())?;
        let entity = chunk
            .entities
            .iter()
            .find(|tag| tag.get_string("Nickname") == Some(label))
            .with_context(|| format!("missing mob {label} in {:?}", pos.chunk()))?;
        ensure!(entity.get_string("id") == Some(id) && entity.get_byte("noAI") == Some(1));
        // Java's legacy human mob has no native actor. Its NBT is still checked above.
        if id != "minecraft:human" {
            native_mobs.insert(
                label.clone(),
                (
                    id.clone(),
                    [pos.x as f64 + 0.5, pos.y as f64, pos.z as f64 + 0.5],
                ),
            );
        }
    }
    let mut world = World::open_save_dir(gallery_path)?;
    ensure!(world.generator.world_type == WorldType::Debug);
    world.ensure_chunks(chunks.0.keys().copied())?;
    let mut sim = Sim::new(world)?;
    let world_time = sim.seasons.time;
    for _ in 0..40 {
        sim.step(InputFrame {
            forward: 1.,
            ..Default::default()
        })?;
    }
    ensure!(sim.seasons.time == world_time && sim.player.position.z > 2.5);
    let named_positions = sim
        .entities
        .named_mobs(1.)
        .map(|(name, _, feet, _)| (name.to_owned(), feet.to_array()))
        .collect::<BTreeMap<_, _>>();
    for (name, (_, expected)) in &native_mobs {
        ensure!(
            named_positions.get(name) == Some(expected),
            "missing or misplaced label for {name}"
        );
    }
    let actual_mobs = sim
        .extended_entities()
        .filter_map(|entity| {
            let WorldEntityKind::Mob(_) = entity.pose.kind else {
                return None;
            };
            let NbtTag::String(label) = entity.data.get("Nickname")? else {
                return None;
            };
            Some((
                label.clone(),
                (
                    entity.pose.kind.key().to_owned(),
                    entity.pose.position.to_array(),
                ),
            ))
        })
        .collect::<BTreeMap<_, _>>();
    ensure!(
        actual_mobs == native_mobs,
        "native mob grid changed after 40 player ticks"
    );

    let mut chunks = Chunks::default();
    let raw_rows = read_table::<4>(&root.join("raw-metadata-columns.tsv"))?;
    check_count(
        "raw metadata block IDs",
        raw_rows.len(),
        BTA_8_0_1_BLOCK_IDS,
    )?;
    let mut raw_ids = BTreeSet::new();
    let mut columns = BTreeSet::new();
    for [id, _, x, z] in &raw_rows {
        let (id, x, z) = (id.parse()?, x.parse()?, z.parse()?);
        ensure!(raw_ids.insert(id) && columns.insert((x, z)));
        for meta in 0..=u8::MAX {
            chunks.check_block(
                &raw,
                BlockPos {
                    x,
                    y: i32::from(meta),
                    z,
                },
                id,
                meta,
            )?;
        }
    }
    ensure!(
        raw_ids == gallery_ids,
        "gallery and raw metadata block IDs differ"
    );
    println!(
        "PASS: {} gallery block exhibits, {} saved mobs ({} native actors held still), {} raw metadata cases",
        exhibit_rows.len(),
        mob_rows.len(),
        actual_mobs.len(),
        raw_rows.len() * 256,
    );
    Ok(())
}
