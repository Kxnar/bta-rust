use crate::BlockTable;
use bta_core::chunk::{ChunkData, ChunkSection};
use std::{cell::RefCell, collections::VecDeque};

struct LightScratch {
    light: Box<[u8; 65536]>,
    opacity: Box<[u8; 65536]>,
    queue: VecDeque<usize>,
}

impl Default for LightScratch {
    fn default() -> Self {
        Self {
            light: vec![0u8; 65536].into_boxed_slice().try_into().unwrap(),
            opacity: vec![1u8; 65536].into_boxed_slice().try_into().unwrap(),
            queue: VecDeque::with_capacity(4096),
        }
    }
}

thread_local! {
    static LIGHT_SCRATCH: RefCell<LightScratch> = RefCell::new(LightScratch::default());
}

/// Packed RGBA8 in texture upload order (block light varies fastest).
pub(crate) type Lightmap = [[u8; 4]; 256];
pub struct LightmapHelper;
pub(crate) fn ramp(level: u8) -> f32 {
    ramp_with_min(level, 0.05)
}
pub(crate) fn ramp_with_min(level: u8, min: f32) -> f32 {
    let darkness = 1. - f32::from(level) / 15.;
    (1. - darkness) / (darkness * 3. + 1.) * (1. - min) + min
}
fn gamma(value: f32, g: f32) -> f32 {
    let d = 1. - value;
    value * (1. - g) + (1. - d * d * d * d) * g
}
fn byte(x: f32) -> u8 {
    (x.clamp(0., 1.) * 255.) as u8
}
/// World lightmap in Java texture order, indexed by sky light then block light.
pub fn lightmap_for_world(
    sky_darken: f32,
    ambient: f32,
    brightness_setting: f32,
    colorized: bool,
    min_light: f32,
    lightning: bool,
) -> [[[u8; 3]; 16]; 16] {
    let k = brightness_setting.clamp(0., 1.) - 0.5;
    let ramp: [f32; 16] = std::array::from_fn(|i| ramp_with_min(i as u8, min_light));
    std::array::from_fn(|sky| {
        std::array::from_fn(|block| {
            if colorized {
                color_pixel(ramp[sky], ramp[block], ambient, k, lightning)
            } else {
                let level = (sky as f32 - sky_darken).clamp(block as f32, 15.);
                let lo = level as usize;
                let value = ramp[lo] + (ramp[(lo + 1).min(15)] - ramp[lo]) * level.fract();
                [byte(gamma(value, k)); 3]
            }
        })
    })
}

fn color_pixel(sky: f32, block: f32, ambient: f32, k: f32, lightning: bool) -> [u8; 3] {
    // The normalizing constants are fixed even on worlds with a different ramp floor.
    let sky = (sky - 0.05) / 0.95 * if lightning { 1. } else { ambient * 0.95 + 0.05 };
    let warm = sky * (ambient * 0.65 + 0.35);
    let b = (block - 0.05) / 0.95 * 1.5;
    [
        warm + b,
        warm + b * ((b * 0.6 + 0.4) * 0.6 + 0.4),
        sky + b * (b * b * 0.6 + 0.4),
    ]
    .map(|v| byte(gamma((v * 0.96 + 0.03).clamp(0., 1.), k) * 0.96 + 0.03))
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
            let [r, g, b] = color_pixel(
                ramp((i / 16) as u8),
                ramp((i % 16) as u8),
                ambient,
                g,
                false,
            );
            [r, g, b, 255]
        })
    }
}
pub(crate) fn direct_column(
    mut block: impl FnMut(usize) -> u16,
    table: &BlockTable,
) -> ([u8; 256], i16) {
    let mut column = [0; 256];
    let mut height = 0;
    for y in (0..256).rev() {
        let opacity = table.light_block(block(y));
        if height == 0 && opacity > 0 {
            if y < 255 {
                height = y as i16 + 1;
            } else {
                height = 256;
            }
        }
        // LightingEngineLegacy: direct skylight is 15 only above the topmost light-blocking block
        // (`canExistingBlockSeeTheSky`), and 0 below so leaves + air attenuate step-by-step.
        column[y] = if height == 0 { 15 } else { 0 };
    }
    if height == 256 {
        height = 0;
    }
    (column, height)
}
pub(crate) fn direct_sky_at(
    mut block: impl FnMut(usize) -> u16,
    target_y: usize,
    start_y: usize,
    table: &BlockTable,
) -> u8 {
    let top = start_y.min(256);
    if target_y >= top {
        return 15;
    }
    for y in (target_y..top).rev() {
        if table.light_block(block(y)) > 0 {
            return 0;
        }
    }
    15
}

fn solve_into_scratch(
    scratch: &mut LightScratch,
    sections: [Option<&ChunkSection>; 16],
    height_map: &mut [i16; 256],
    table: &BlockTable,
    has_sky: bool,
) -> ([bool; 16], usize, u8) {
    let full_sky = if has_sky { 15 } else { 0 };
    let LightScratch {
        light,
        opacity,
        queue,
    } = scratch;
    queue.clear();
    let air_emit = table.light_emission(0);
    let air_op = table.light_block(0).max(1);
    let top_section = (0..16)
        .rev()
        .find(|&s| sections[s].is_some())
        .map_or(0, |s| s + 1);
    let max_y = (top_section * 16).min(256);
    let upper_start = max_y * 256;
    if upper_start < 65536 {
        light[upper_start..].fill((full_sky << 4) | air_emit);
        opacity[upper_start..].fill(air_op);
    }
    let mut max_h: usize = 0;
    let mut any_emissive = air_emit > 0;
    for z in 0..16 {
        for x in 0..16 {
            let mut sky = full_sky;
            let mut height: i16 = 0;
            let xz = x + 16 * z;
            for sy in (0..top_section).rev() {
                let base_y = sy * 16;
                if let Some(sec) = sections[sy] {
                    for ly in (0..16).rev() {
                        let y = base_y + ly;
                        let id = sec.blocks[x + 16 * z + 256 * ly] & 0x3fff;
                        let op = table.light_block(id);
                        if op > 0 {
                            if y < 255 && height == 0 {
                                height = y as i16 + 1;
                            }
                            sky = 0;
                        }
                        let emit = table.light_emission(id);
                        if emit > 0 {
                            any_emissive = true;
                        }
                        let i = xz + 256 * y;
                        light[i] = (sky << 4) | emit;
                        opacity[i] = op.max(1);
                    }
                } else {
                    for ly in (0..16).rev() {
                        let y = base_y + ly;
                        let i = xz + 256 * y;
                        light[i] = (sky << 4) | air_emit;
                        opacity[i] = air_op;
                    }
                }
            }
            height_map[xz] = height;
            if height as usize > max_h {
                max_h = height as usize;
            }
        }
    }
    let mut spread = [false; 16];
    // Include the sunlit air layer immediately above `max_h` so direct skylight (15)
    // seeds downward into translucent canopy blocks (e.g. leaves with opacity 1).
    let seed_limit = if any_emissive {
        if air_emit > 0 {
            65536
        } else {
            ((max_h + 1).min(256) * 256).max(upper_start)
        }
    } else {
        (max_h + 1).min(256) * 256
    };
    #[inline(always)]
    fn relax_neighbor(
        light: &mut [u8; 65536],
        opacity: &[u8; 65536],
        spread: &mut [bool; 16],
        queue: &mut VecDeque<usize>,
        sky: u8,
        block: u8,
        j: usize,
    ) {
        let old = light[j];
        let op = opacity[j];
        let s = (old >> 4).max(sky.saturating_sub(op));
        let b = (old & 15).max(block.saturating_sub(op));
        let v = (s << 4) | b;
        if old != v {
            spread[j >> 12] = true;
            light[j] = v;
            queue.push_back(j);
        }
    }
    for i in 0..seed_limit {
        let lv = light[i];
        let sky = lv >> 4;
        let block = lv & 15;
        if sky <= 1 && block <= 1 {
            continue;
        }
        let x = i & 15;
        let z = (i >> 4) & 15;
        if x > 0 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i - 1);
        }
        if x < 15 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i + 1);
        }
        if z > 0 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i - 16);
        }
        if z < 15 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i + 16);
        }
        if i >= 256 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i - 256);
        }
        if (i < 65280 && (any_emissive || block > 1)) || i + 256 < seed_limit {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i + 256);
        }
    }
    while let Some(i) = queue.pop_front() {
        let lv = light[i];
        let sky = lv >> 4;
        let block = lv & 15;
        if sky <= 1 && block <= 1 {
            continue;
        }
        let x = i & 15;
        let z = (i >> 4) & 15;
        if x > 0 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i - 1);
        }
        if x < 15 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i + 1);
        }
        if z > 0 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i - 16);
        }
        if z < 15 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i + 16);
        }
        if i >= 256 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i - 256);
        }
        if i < 65280 {
            relax_neighbor(light, opacity, &mut spread, queue, sky, block, i + 256);
        }
    }
    (spread, max_h, air_emit)
}

pub(crate) fn solve_chunk_lighting(c: &mut ChunkData, table: &BlockTable, has_sky: bool) {
    LIGHT_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        let refs = c.sections.each_ref().map(|s| s.as_deref());
        let (spread, max_h, air_emit) =
            solve_into_scratch(&mut scratch, refs, &mut c.height_map, table, has_sky);
        let light = &scratch.light;
        for (i, section) in c.sections.iter_mut().enumerate() {
            if section.is_none() && !spread[i] && air_emit == 0 {
                // With no spread this section still contains only implicit direct sky.
                continue;
            }
            // Prune completely empty upper air sections that only carry implicit sky=15.
            if i > 0
                && !spread[i]
                && air_emit == 0
                && max_h <= i * 16
                && section
                    .as_deref()
                    .is_some_and(|s| s.blocks.iter().all(|&b| b == 0))
            {
                *section = None;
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
    });
}

/// Solve lighting directly on `Loaded` sections without deep-cloning a `ChunkData`.
/// Returns `(height_map, average_block_height, changed_section_mask)`.
pub(crate) fn solve_loaded_lighting(
    sections: &mut [Option<std::sync::Arc<ChunkSection>>; 16],
    table: &BlockTable,
    has_sky: bool,
) -> ([i16; 256], i32, u16) {
    let mut height_map = [0i16; 256];
    let mut changed_mask = 0u16;
    LIGHT_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        let refs = sections.each_ref().map(|s| s.as_deref());
        let (spread, max_h, air_emit) =
            solve_into_scratch(&mut scratch, refs, &mut height_map, table, has_sky);
        let light = &scratch.light;
        for (i, section) in sections.iter_mut().enumerate() {
            if section.is_none() && !spread[i] && air_emit == 0 {
                continue;
            }
            if i > 0
                && !spread[i]
                && air_emit == 0
                && max_h <= i * 16
                && section
                    .as_deref()
                    .is_some_and(|s| s.blocks.iter().all(|&b| b == 0))
            {
                *section = None;
                changed_mask |= 1 << i;
                continue;
            }
            let pairs = light[i * 4096..(i + 1) * 4096].as_chunks::<2>().0;
            if let Some(existing) = section.as_deref() {
                let differs = pairs.iter().enumerate().any(|(j, pair)| {
                    existing.sky_light[j] != (pair[0] >> 4 | (pair[1] & 0xf0))
                        || existing.block_light[j] != ((pair[0] & 15) | (pair[1] << 4))
                });
                if !differs {
                    continue;
                }
            }
            let arc =
                section.get_or_insert_with(|| std::sync::Arc::new(ChunkSection::new(i as u8)));
            let s = std::sync::Arc::make_mut(arc);
            for (j, pair) in pairs.iter().enumerate() {
                s.sky_light[j] = pair[0] >> 4 | (pair[1] & 0xf0);
                s.block_light[j] = (pair[0] & 15) | (pair[1] << 4);
            }
            changed_mask |= 1 << i;
        }
    });
    let average_block_height = height_map.iter().map(|&v| i32::from(v)).sum::<i32>() / 256;
    (height_map, average_block_height, changed_mask)
}
use crate::world::World;
use bta_core::pos::{BlockPos, Direction};
pub fn update_light_at(world: &mut World, pos: BlockPos) {
    if !world.contains(pos) {
        return;
    }
    let seeds = world.refresh_column(pos, None);
    relax(world, seeds);
}
pub(crate) fn update_light_at_with_old(world: &mut World, pos: BlockPos, old_col: [u8; 256]) {
    if !world.contains(pos) {
        return;
    }
    let seeds = world.refresh_column(pos, Some(old_col));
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
    let has_sky = world.generator.world_type.has_sky();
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
                if has_sky {
                    sky = sky.max((light >> 4).saturating_sub(cost));
                }
                block = block.max((light & 15).saturating_sub(cost));
            }
        }
        if world.write_light(pos, sky, block) {
            queue.extend(neighbors(pos).filter(|p| queued.insert(*p)));
        }
    }
}
