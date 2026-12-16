//! The part of `ChunkLoaderLegacy`/`ChunkLoaderRegion` that needs the block and
//! biome registries: repairs applied to every chunk read from a save.

use super::WorldGenerator;
use crate::worldgen::biomes;
use bta_core::{
    chunk::ChunkData,
    nbt::NbtTag as Tag,
    pos::{BlockPos, ChunkPos},
};
use std::collections::BTreeSet;

/// `Blocks.blocksList[id] != null` in the pinned 8.0.1 client, one bit per ID.
const KNOWN_BLOCKS: [u64; 18] = [
    0x100c7f004037fcff,
    0xff00c0100c030040,
    0xc013fffffffff3ff,
    0x0c0f03c670040701,
    0xffc01ffcff03c030,
    0xf07c1f07c030fc1f,
    0x01ffc0707c1f07c1,
    0xc0303c0101c03004,
    0x7c03004070043f01,
    0x07c0100c03ffc010,
    0x100c0f00c0f00403,
    0x010040300c0f07c0,
    0xcff00fff03c0101c,
    0x1c0107cff03c0300,
    0x000000000f004010,
    0x3fffffc000000000,
    0xe7f9c2f0ff03ffc2,
    0x000003ffffc3f41f,
];

pub(crate) const fn known_block(id: u16) -> bool {
    let word = (id >> 6) as usize;
    word < KNOWN_BLOCKS.len() && KNOWN_BLOCKS[word] >> (id & 63) & 1 != 0
}

/// `Block.isEntityTile` for the registered blocks.
const fn is_tile_block(id: u16) -> bool {
    matches!(
        id,
        500 | 501
            | 512
            | 523
            | 530
            | 560
            | 561
            | 600
            | 601
            | 611
            | 640
            | 660..=663
            | 670
            | 671
            | 680..=683
            | 710..=714
            | 780
            | 874
            | 900
            | 920..=923
            | 1010
            | 1012
            | 1014
            | 1016
            | 1018
            | 1020
            | 1025
            | 1075
            | 1077
            | 1079
            | 1081
    )
}

pub(super) fn repair_chunk(c: &mut ChunkData, generator: &WorldGenerator) -> bool {
    let mut changed = false;
    changed |= rebind_tiles(c);
    if generator.world_type == crate::WorldType::Debug && c.terrain_populated {
        changed |= crate::worldgen::ensure_debug_display_tiles(c);
    }
    changed |= drop_foreign_entities(c);
    changed |= remove_unknown_blocks(c);
    changed |= resolve_climate(c, generator);
    changed
}

/// `Chunk.addTileEntity`: a tile belongs to the cell of this chunk its X and Z
/// wrap into, and is discarded when that cell holds no tile block (SAVE-30).
/// The last tile bound to a cell replaces the others.
fn rebind_tiles(c: &mut ChunkData) -> bool {
    let (x0, z0) = (c.x_pos.wrapping_mul(16), c.z_pos.wrapping_mul(16));
    let before = c.tile_entities.len();
    let mut changed = false;
    let mut taken = BTreeSet::new();
    let mut kept: Vec<Tag> = Vec::with_capacity(before);
    for mut tile in std::mem::take(&mut c.tile_entities).into_iter().rev() {
        let [x, y, z] = ["x", "y", "z"].map(|key| tile.get_int(key).unwrap_or(0));
        let pos = BlockPos {
            x: x0 + (x & 15),
            y,
            z: z0 + (z & 15),
        };
        if !(0..256).contains(&y)
            || !is_tile_block(
                c.get_block((x & 15) as usize, y as usize, (z & 15) as usize) & 0x3fff,
            )
            || !taken.insert(pos)
        {
            changed = true;
            continue;
        }
        let Tag::Compound(fields) = &mut tile else {
            changed = true;
            continue;
        };
        if (x, z) != (pos.x, pos.z) || fields.get("y").is_none() {
            for (key, v) in [("x", pos.x), ("y", pos.y), ("z", pos.z)] {
                fields.insert(key.into(), Tag::Int(v));
            }
            changed = true;
        }
        changed |= crate::legacy_items::convert_basket(fields);
        kept.push(tile);
    }
    kept.reverse();
    c.tile_entities = kept;
    changed || c.tile_entities.len() != before
}

/// `Chunk.addEntity` refuses an entity whose position is in another chunk, so
/// it is neither simulated nor saved again (SAVE-48).
fn drop_foreign_entities(c: &mut ChunkData) -> bool {
    let here = ChunkPos {
        x: c.x_pos,
        z: c.z_pos,
    };
    let before = c.entities.len();
    c.entities.retain(|t| {
        crate::save_state::vector(t, "Pos").is_none_or(|p| crate::sim::column(p) == here)
    });
    c.entities.len() != before
}

/// `MissingBlockFixer`: an ID without a registered block becomes air (SAVE-32).
fn remove_unknown_blocks(c: &mut ChunkData) -> bool {
    let mut changed = false;
    for section in c.sections.iter_mut().flatten() {
        for id in &mut section.blocks {
            if !known_block(*id) {
                *id = crate::ids::AIR;
                changed = true;
            }
        }
    }
    changed
}

/// `World.getBlockTemperature`, `getBlockHumidity` and `getBlockBiome` ask the
/// biome provider for any cell the save left unset, and the reader unsets cells
/// whose saved biome name is not registered (SAVE-09, SAVE-37).
fn resolve_climate(c: &mut ChunkData, generator: &WorldGenerator) -> bool {
    let mut registered = [false; 128];
    for (key, &id) in &c.biome_registry {
        if let Ok(id @ 0..=127) = usize::try_from(id)
            && biomes::is_registered(key)
        {
            registered[id] = true;
        }
    }
    let before_biomes = c.biome_registry.len();
    c.biome_registry.retain(|key, _| biomes::is_registered(key));
    let mut changed = c.biome_registry.len() != before_biomes;
    let unset = |&id: &i8| id < 0 || !registered[id as usize];
    let no_biome = c
        .sections
        .iter()
        .flatten()
        .any(|s| s.biome_map.iter().any(unset));
    let missing = |map: &[f64; 256]| map.contains(&f64::NEG_INFINITY);
    let (no_temperature, no_humidity) = (missing(&c.temperature_map), missing(&c.humidity_map));
    if !(no_biome || no_temperature || no_humidity) {
        return changed;
    }
    changed = true;
    let provider = generator.climate(c.x_pos, c.z_pos);
    for i in 0..256 {
        if c.temperature_map[i] == f64::NEG_INFINITY {
            c.temperature_map[i] = provider.temperature_map[i];
        }
        if c.humidity_map[i] == f64::NEG_INFINITY {
            c.humidity_map[i] = generator.provider_humidity(
                c.x_pos.wrapping_mul(16) + (i >> 4) as i32,
                c.z_pos.wrapping_mul(16) + (i & 15) as i32,
                &provider,
            );
        }
    }
    if !no_biome {
        return changed;
    }
    // The provider's IDs are the native ones; the save may use others.
    let mut ids = [-1i8; 128];
    for (key, &native) in &provider.biome_registry {
        let used = &c.biome_registry;
        let id = used
            .get(key)
            .copied()
            .or_else(|| (0..128).find(|id| !used.values().any(|v| v == id)));
        if let Some(id) = id.and_then(|id| i8::try_from(id).ok()) {
            ids[native as usize & 127] = id;
            c.biome_registry.insert(key.clone(), id.into());
        }
    }
    for (section, source) in c.sections.iter_mut().zip(&provider.sections) {
        let (Some(section), Some(source)) = (section, source) else {
            continue;
        };
        for (id, &native) in section.biome_map.iter_mut().zip(&source.biome_map) {
            if unset(id) {
                *id = ids[native as usize & 127];
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::BlockTable;

    /// SAVE-32: the constant covers everything the default table can place.
    #[test]
    fn known_blocks_cover_the_native_palette() {
        assert!((0..=u16::MAX).filter(|&id| known_block(id)).count() == 455);
        for id in BlockTable::default().palette {
            assert!(known_block(id), "{id}");
        }
        assert!((0..=u16::MAX).all(|id| !is_tile_block(id) || known_block(id)));
    }
}
