use crate::BlockTable;
use bta_core::chunk::{ChunkData, ChunkSection};
use std::collections::VecDeque;

/// Packed RGBA8 in texture upload order (block light varies fastest).
pub type Lightmap = [[u8; 4]; 256];
pub struct LightmapHelper;
fn ramp(level: u8) -> f32 {
    let darkness = 1. - f32::from(level) / 15.;
    (1. - darkness) / (darkness * 3. + 1.) * 0.95 + 0.05
}
fn gamma(value: f32, g: f32) -> f32 {
    let d = 1. - value;
    value * (1. - g) + (1. - d * d * d * d) * g
}
fn byte(x: f32) -> u8 {
    (x.clamp(0., 1.) * 255.) as u8
}
impl LightmapHelper {
    pub fn generate_gray_lightmap(sky_darken: u8, g: f32) -> Lightmap {
        std::array::from_fn(|i| {
            let level = ((i / 16) as u8)
                .saturating_sub(sky_darken)
                .max((i % 16) as u8);
            let v = byte(gamma(ramp(level), g));
            [v, v, v, 255]
        })
    }
    pub fn generate_colorized_lightmap(ambient: f32, g: f32) -> Lightmap {
        std::array::from_fn(|i| {
            let sky = (ramp((i / 16) as u8) - 0.05) / 0.95 * (ambient * 0.95 + 0.05);
            let warm = sky * (ambient * 0.65 + 0.35);
            let b = (ramp((i % 16) as u8) - 0.05) / 0.95 * 1.5;
            let [r, g, b] = [
                warm + b,
                warm + b * ((b * 0.6 + 0.4) * 0.6 + 0.4),
                sky + b * (b * b * 0.6 + 0.4),
            ]
            .map(|v| byte(gamma((v * 0.96 + 0.03).clamp(0., 1.), g) * 0.96 + 0.03));
            [r, g, b, 255]
        })
    }
}
pub(crate) fn direct_column(
    mut block: impl FnMut(usize) -> u16,
    table: &BlockTable,
) -> ([u8; 256], i16) {
    let mut column = [0; 256];
    let mut level: u8 = 15;
    let mut height = 0;
    for y in (0..256).rev() {
        let opacity = table.light_block(block(y));
        if y < 255 && height == 0 && opacity > 0 {
            height = y as i16 + 1;
        }
        level = level.saturating_sub(opacity);
        column[y] = level;
    }
    (column, height)
}
/// Full isolated-chunk solve. World insertion also reconciles shared faces.
pub fn recalc_chunk_lighting(c: &mut ChunkData, table: &BlockTable) {
    let mut light = vec![0u8; 65536];
    let mut opacity = vec![0; 65536];
    let mut queue = VecDeque::new();
    for x in 0..16 {
        for z in 0..16 {
            let (column, height) = direct_column(|y| c.get_block(x, y, z) & 0x3fff, table);
            c.height_map[x + 16 * z] = height;
            for (y, sky) in column.into_iter().enumerate() {
                let i = x + 16 * z + 256 * y;
                let id = c.get_block(x, y, z) & 0x3fff;
                light[i] = sky << 4 | table.light_emission(id);
                opacity[i] = table.light_block(id).max(1);
                if light[i] > 0 {
                    queue.push_back(i);
                }
            }
        }
    }
    let mut spread = [false; 16];
    while let Some(i) = queue.pop_front() {
        let sky = light[i] >> 4;
        let block = light[i] & 15;
        let neighbors = [
            (i % 16 > 0, i.wrapping_sub(1)),
            (i % 16 < 15, i + 1),
            (i / 16 % 16 > 0, i.wrapping_sub(16)),
            (i / 16 % 16 < 15, i + 16),
            (i >= 256, i.wrapping_sub(256)),
            (i < 65280, i + 256),
        ];
        for (exists, j) in neighbors {
            if !exists {
                continue;
            }
            let old = light[j];
            let s = (old >> 4).max(sky.saturating_sub(opacity[j]));
            let b = (old & 15).max(block.saturating_sub(opacity[j]));
            let v = s << 4 | b;
            if old != v {
                spread[j / 4096] = true;
                light[j] = v;
                queue.push_back(j);
            }
        }
    }
    for (i, section) in c.sections.iter_mut().enumerate() {
        if section.is_none() && !spread[i] && table.light_emission(0) == 0 {
            // With no spread this section still contains only implicit direct sky.
            continue;
        }
        let s = section.get_or_insert_with(|| Box::new(ChunkSection::new(i as u8)));
        for (j, pair) in light[i * 4096..(i + 1) * 4096]
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
        {
            s.sky_light[j] = pair[0] >> 4 | (pair[1] & 0xf0);
            s.block_light[j] = (pair[0] & 15) | (pair[1] << 4);
        }
    }
    c.average_block_height = c.height_map.iter().map(|&v| i32::from(v)).sum::<i32>() / 256;
}
use crate::world::World;
use bta_core::pos::{BlockPos, Direction};
pub fn update_light_at(world: &mut World, pos: BlockPos) {
    if !world.contains(pos) {
        return;
    }
    let seeds = world.refresh_column(pos);
    relax(world, seeds);
}
pub(crate) fn neighbors(pos: BlockPos) -> impl Iterator<Item = BlockPos> {
    Direction::ALL.into_iter().filter_map(move |dir| {
        let (dx, dy, dz) = dir.normal();
        Some(BlockPos {
            x: pos.x.checked_add(dx)?,
            y: pos.y + dy,
            z: pos.z.checked_add(dz)?,
        })
    })
}
pub(crate) fn relax(world: &mut World, seeds: impl IntoIterator<Item = BlockPos>) {
    let mut queued = rustc_hash::FxHashSet::default();
    let mut queue: VecDeque<_> = seeds.into_iter().filter(|p| queued.insert(*p)).collect();
    while let Some(pos) = queue.pop_front() {
        queued.remove(&pos);
        if !world.contains(pos) {
            continue;
        }
        let id = world.block(pos);
        let cost = world.blocks.light_block(id).max(1);
        let mut sky = world.direct_sky(pos);
        let mut block = world.blocks.light_emission(id);
        if cost < 15 {
            for n in neighbors(pos) {
                let light = world.packed_light(n);
                sky = sky.max((light >> 4).saturating_sub(cost));
                block = block.max((light & 15).saturating_sub(cost));
            }
        }
        if world.write_light(pos, sky, block) {
            queue.extend(neighbors(pos).filter(|p| queued.insert(*p)));
        }
    }
}
