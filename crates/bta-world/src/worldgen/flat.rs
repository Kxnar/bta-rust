use super::*;
use crate::ids::*;
pub(super) fn fill(c: &mut ChunkData) {
    c.temperature_map.fill(0.5);
    biomes::store(c, &[biomes::PLAINS; 256]);
    for (y, id) in [BEDROCK, STONE, STONE, STONE, DIRT, DIRT, GRASS]
        .into_iter()
        .enumerate()
    {
        c.sections[0].as_mut().unwrap().blocks[y * 256..(y + 1) * 256].fill(id);
    }
}
