//! Water contact for land mobs, using the fluid's sloped surface bounds.

use crate::{
    Aabb, BlockPos, Direction, World,
    ids::{FLUID_WATER_FLOWING, FLUID_WATER_STILL},
};
use glam::DVec3;

/// The highest water surface touching the inset body, and the combined current.
pub(super) fn water_contact(world: &World, body: Aabb) -> Option<(f64, DVec3)> {
    let min = BlockPos::from_coords([body.min_x + 0.001, body.min_y + 0.001, body.min_z + 0.001]);
    let max = BlockPos::from_coords([body.max_x - 0.001, body.max_y - 0.001, body.max_z - 0.001]);
    let mut surface: Option<f64> = None;
    let mut current = DVec3::ZERO;
    for x in min.x..=max.x {
        for y in min.y..=max.y {
            for z in min.z..=max.z {
                let pos = BlockPos { x, y, z };
                if !is_water(world, pos) {
                    continue;
                }
                let top = f64::from(y) + water_bounds_height(world, pos);
                if body.min_y + 0.001 < top {
                    surface = Some(surface.map_or(top, |previous| previous.max(top)));
                    current += world.water_current(pos);
                }
            }
        }
    }
    surface.map(|y| (y, current.normalize_or_zero() * 0.014))
}

fn is_water(world: &World, pos: BlockPos) -> bool {
    matches!(world.block(pos), FLUID_WATER_FLOWING | FLUID_WATER_STILL)
}

/// BlockLogicFluid.getBoundsFromState averages the four rendered corner heights.
fn water_bounds_height(world: &World, pos: BlockPos) -> f64 {
    if is_water(world, pos.offset(Direction::Up)) {
        return 1.;
    }
    let heights = [(0, 0), (1, 0), (0, 1), (1, 1)]
        .into_iter()
        .map(|(dx, dz)| {
            corner_height(
                world,
                BlockPos {
                    x: pos.x + dx,
                    z: pos.z + dz,
                    ..pos
                },
            )
        })
        .sum::<f64>();
    (heights / 4.).max(0.2)
}

fn corner_height(world: &World, pos: BlockPos) -> f64 {
    let mut sum = 0.;
    let mut weight = 0.;
    for (dx, dz) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
        let neighbor = BlockPos {
            x: pos.x + dx,
            z: pos.z + dz,
            ..pos
        };
        if is_water(world, neighbor.offset(Direction::Up)) {
            return 1.;
        }
        if is_water(world, neighbor) {
            let level = world.meta(neighbor) & 15;
            let depth = if level >= 8 { 0 } else { level };
            let w = if depth == 0 { 11. } else { 1. };
            sum += w * f64::from(depth + 1) / 8.;
            weight += w;
        } else if !world.blocks.is_solid(world.block(neighbor)) {
            sum += 1.;
            weight += 1.;
        }
    }
    (1. - sum / weight).max(0.015)
}
