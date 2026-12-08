use crate::{Aabb, BlockPos, Direction, World};
use glam::DVec3;

pub(crate) fn is_on_ladder(world: &World, feet: DVec3) -> bool {
    matches!(
        world.block(BlockPos::from_coords(feet.to_array())),
        70 | 111
    )
}

pub fn bounds_at(world: &World, p: BlockPos, id: u16, meta: u8) -> Aabb {
    let mut b = world.blocks.bounds(id);
    use crate::ids::*;
    match id {
        590..=599 => {
            b = [0., 0., 0., 1., 1., 1.];
            match (meta.wrapping_sub(u8::from(meta & 4 == 0))) & 3 {
                0 => b[5] = 0.1875,
                1 => b[0] = 0.8125,
                2 => b[2] = 0.8125,
                _ => b[3] = 0.1875,
            }
        }
        70 => {
            b = [0., 0., 0., 1., 1., 1.];
            match meta {
                3 => b[5] = 0.1875,
                4 => b[0] = 0.8125,
                5 => b[3] = 0.1875,
                _ => b[2] = 0.8125,
            }
        }
        810 => b[4] = 0.875,
        550 => {
            let face = (meta >> 1) & 7;
            b = [0., 0., 0., 1., 1., 1.];
            match face {
                0 => b[1] = 0.8125,
                2 => b[2] = 0.8125,
                3 => b[5] = 0.1875,
                4 => b[0] = 0.8125,
                5 => b[3] = 0.1875,
                _ => b[4] = 0.1875,
            }
        }
        PUMPKIN_PIE => {
            b = [
                if meta >= 2 { 0.5 } else { 0.0625 },
                0.,
                if meta >= 3 { 0.5 } else { 0.0625 },
                0.9375,
                0.375,
                0.9375,
            ]
        }
        CAKE => {
            b = [
                (1. + 2. * f32::from(meta)) / 16.,
                0.,
                0.0625,
                0.9375,
                0.5,
                0.9375,
            ]
        }
        id if crate::block_props::is_button(id) => {
            let d = if meta & 8 == 0 { 0.125 } else { 0.0625 };
            b = match meta & 7 {
                1 => [0., 0.375, 0.3125, d, 0.625, 0.6875],
                2 => [1. - d, 0.375, 0.3125, 1., 0.625, 0.6875],
                3 => [0.3125, 0.375, 0., 0.6875, 0.625, d],
                4 => [0.3125, 0.375, 1. - d, 0.6875, 0.625, 1.],
                5 => [0.3125, 1. - d, 0.375, 0.6875, 1., 0.625],
                6 => [0.3125, 0., 0.375, 0.6875, d, 0.625],
                _ => b,
            };
        }
        TORCH_COAL => {
            b = match meta & 7 {
                1 => [0., 0.2, 0.35, 0.3, 0.8, 0.65],
                2 => [0.7, 0.2, 0.35, 1., 0.8, 0.65],
                3 => [0.35, 0.2, 0., 0.65, 0.8, 0.3],
                4 => [0.35, 0.2, 0.7, 0.65, 0.8, 1.],
                _ => [0.4, 0., 0.4, 0.6, 0.6, 0.6],
            };
        }
        id if crate::block_props::is_slab(id) => {
            b = [0., 0., 0., 1., 1., 1.];
            match meta & 3 {
                0 => b[4] = 0.5,
                1 => {}
                _ => b[1] = 0.5,
            }
        }
        570..=574 => {
            b = [0., 0., 0., 1., 1., 1.];
            if meta & 4 != 0 {
                match meta & 3 {
                    0 => b[2] = 0.8125,
                    1 => b[5] = 0.1875,
                    2 => b[0] = 0.8125,
                    _ => b[3] = 0.1875,
                }
            } else if meta & 8 != 0 {
                b[1] = 0.8125;
            } else {
                b[4] = 0.1875;
            }
        }
        _ => {}
    }
    let [min_x, min_y, min_z, max_x, max_y, max_z] = b.map(f64::from);
    Aabb {
        min_x,
        min_y,
        min_z,
        max_x,
        max_y,
        max_z,
    }
    .offset(p.x as f64, p.y as f64, p.z as f64)
}
pub(crate) fn obstacles(world: &World, b: Aabb) -> Vec<Aabb> {
    bounded_obstacles(world, b).unwrap_or_default()
}

pub(crate) fn is_any_liquid(world: &World, b: Aabb) -> bool {
    let min = [b.min_x, b.min_y, b.min_z];
    let max = [b.max_x, b.max_y, b.max_z];
    if !min.into_iter().chain(max).all(f64::is_finite) {
        return false;
    }
    let [x0, y0, z0] = min.map(|v| v.floor() as i32);
    let [x1, y1, z1] = max.map(|v| v.floor() as i32);
    let (y0, y1) = (y0.max(0), y1.min(255));
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if world.blocks.is_liquid(world.block(BlockPos { x, y, z })) {
                    return true;
                }
            }
        }
    }
    false
}

/// Java `Entity.isFree` (`isOffsetPositionInLiquid`): true when `b` intersects
/// neither collidable blocks nor liquids.
pub(crate) fn is_free(world: &World, b: Aabb) -> bool {
    bounded_obstacles(world, b).is_some_and(|obs| obs.is_empty()) && !is_any_liquid(world, b)
}

fn bounded_obstacles(world: &World, b: Aabb) -> Option<Vec<Aabb>> {
    const MAX_SWEEP_CELLS: u64 = 32_768;
    let min = [b.min_x, b.min_y, b.min_z];
    let max = [b.max_x, b.max_y, b.max_z];
    if !min.into_iter().chain(max).all(f64::is_finite) {
        return None;
    }
    let [x0, y0, z0] = min.map(|v| v.floor() as i32);
    let [x1, y1, z1] = max.map(|v| v.floor() as i32);
    let (y0, y1) = (y0.max(0), y1.min(255));
    let span = |lo, hi| (i64::from(hi) - i64::from(lo) + 1).max(0) as u64;
    let volume = span(x0, x1)
        .saturating_mul(span(y0, y1))
        .saturating_mul(span(z0, z1));
    if volume == 0 {
        return Some(Vec::new());
    }
    if volume > MAX_SWEEP_CELLS {
        return None;
    }
    let mut out = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if let Some(a) = collision_box(world, BlockPos { x, y, z })
                    && a.intersects(&b)
                {
                    out.push(a);
                }
            }
        }
    }
    Some(out)
}
/// The collision box `bounded_obstacles` uses for one block, if it has one.
pub(crate) fn collision_box(world: &World, p: BlockPos) -> Option<Aabb> {
    let id = world.block(p);
    (id == 70 || !matches!(id, 111 | 620) && world.blocks.is_collidable(id))
        .then(|| bounds_at(world, p, id, world.meta(p)))
}

/// `Entity.move`'s step-sound probe: the first block (x, then z, then y order) in
/// the 3x3x2 cells under the feet whose collision box meets the 0.02-block cube
/// at `(x, min_y, z)`, unless a block tagged `OVERRIDE_STEPSOUND` (snow and ash
/// layers, pumpkin crops) sits in the cell at the top of that cube.
pub(crate) fn block_walked_on(
    world: &World,
    override_step_sound: impl Fn(u16) -> bool,
    x: f64,
    min_y: f64,
    z: f64,
) -> Option<(BlockPos, u16)> {
    let probe = Aabb {
        min_x: x - 0.01,
        min_y: min_y - 0.01,
        min_z: z - 0.01,
        max_x: x + 0.01,
        max_y: min_y + 0.01,
        max_z: z + 0.01,
    };
    let (bx, by, bz) = (
        x.floor() as i32,
        probe.min_y.floor() as i32,
        z.floor() as i32,
    );
    let mut found = None;
    'search: for cx in bx - 1..=bx + 1 {
        for cz in bz - 1..=bz + 1 {
            for cy in by - 1..by + 1 {
                let p = BlockPos {
                    x: cx,
                    y: cy,
                    z: cz,
                };
                if collision_box(world, p).is_some_and(|a| a.intersects(&probe)) {
                    found = Some(p);
                    break 'search;
                }
            }
        }
    }
    let base = found.unwrap_or(BlockPos {
        x: bx,
        y: by,
        z: bz,
    });
    let above = BlockPos {
        y: probe.max_y.floor() as i32,
        ..base
    };
    let above_id = world.block(above);
    if above_id != 0 && override_step_sound(above_id) {
        return Some((above, above_id));
    }
    found.map(|p| (p, world.block(p)))
}
pub(crate) struct Motion {
    pub(crate) delta: DVec3,
    pub(crate) grounded: bool,
}
pub(crate) fn move_body(
    world: &World,
    body: Aabb,
    velocity: DVec3,
    grounded: bool,
    step: f64,
) -> Motion {
    let sweep = body.expand(velocity.x, velocity.y, velocity.z);
    let Some(hits) = bounded_obstacles(world, sweep).filter(|_| velocity.is_finite()) else {
        return Motion {
            delta: DVec3::ZERO,
            grounded,
        };
    };
    let clip = |b: Aabb, v: DVec3, obs: &[Aabb]| {
        let (x, y, z) = b.clip_movement(obs, v.x, v.y, v.z);
        DVec3::new(x, y, z)
    };
    let mut delta = clip(body, velocity, &hits);
    let mut floor = velocity.y < 0. && delta.y != velocity.y;
    if step > 0. && (grounded || floor) && (delta.x != velocity.x || delta.z != velocity.z) {
        let lifted = velocity.with_y(step);
        if let Some(above) = bounded_obstacles(world, body.expand(lifted.x, step, lifted.z)) {
            let mut next = clip(body, lifted, &above);
            let moved = body.offset(next.x, next.y, next.z);
            let down = velocity.y - next.y;
            if let Some(support) = bounded_obstacles(world, moved.expand(0., down, 0.)) {
                let descend = clip(moved, DVec3::Y * down, &support).y;
                next.y += descend;
                if next.x * next.x + next.z * next.z > delta.x * delta.x + delta.z * delta.z {
                    delta = next;
                    floor = descend != down;
                }
            }
        }
    }
    Motion {
        delta,
        grounded: floor,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaycastHit {
    pub pos: BlockPos,
    pub face: Direction,
    pub distance: f64,
}
pub(crate) fn ray_box(o: DVec3, d: DVec3, b: Aabb, reach: f64) -> Option<(f64, Direction)> {
    let mut near = 0.;
    let mut far = reach;
    let mut face = Direction::Up;
    for (axis, (lo, hi, neg, pos)) in [
        (b.min_x, b.max_x, Direction::West, Direction::East),
        (b.min_y, b.max_y, Direction::Down, Direction::Up),
        (b.min_z, b.max_z, Direction::North, Direction::South),
    ]
    .into_iter()
    .enumerate()
    {
        if d[axis] == 0. {
            if o[axis] < lo || o[axis] > hi {
                return None;
            }
            continue;
        }
        let a = (lo - o[axis]) / d[axis];
        let b = (hi - o[axis]) / d[axis];
        if a.min(b) >= near {
            near = a.min(b);
            face = if d[axis] > 0. { neg } else { pos };
        }
        far = far.min(a.max(b));
        if far < near {
            return None;
        }
    }
    Some((near, face))
}
pub fn raycast_block(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
) -> Option<RaycastHit> {
    raycast(world, origin, direction, reach, false)
}
pub(crate) fn raycast(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
    fluids: bool,
) -> Option<RaycastHit> {
    raycast_matching(world, origin, direction, reach, |id| {
        id != 0 && (fluids || !world.blocks.is_liquid(id))
    })
}

pub(crate) fn raycast_colliders(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
) -> Option<RaycastHit> {
    raycast_matching(world, origin, direction, reach, |id| {
        id != 0 && world.blocks.is_collidable(id) && !world.blocks.is_liquid(id)
    })
}

fn raycast_matching(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
    can_hit: impl Fn(u16) -> bool,
) -> Option<RaycastHit> {
    let d = direction.try_normalize()?;
    if !origin.is_finite() || !reach.is_finite() || reach < 0. {
        return None;
    }
    let mut cell = origin.floor().as_ivec3();
    let mut next = DVec3::splat(f64::INFINITY);
    for i in 0..3 {
        if d[i] != 0. {
            next[i] = (f64::from(cell[i]) + f64::from(d[i] > 0.) - origin[i]) / d[i];
        }
    }
    loop {
        let p = BlockPos {
            x: cell.x,
            y: cell.y,
            z: cell.z,
        };
        let id = world.block(p);
        if can_hit(id)
            && let Some((distance, face)) =
                ray_box(origin, d, bounds_at(world, p, id, world.meta(p)), reach)
        {
            return Some(RaycastHit {
                pos: p,
                face,
                distance,
            });
        }
        let i = if next.x < next.y && next.x < next.z {
            0
        } else if next.y < next.z {
            1
        } else {
            2
        };
        if next[i] > reach {
            return None;
        }
        cell[i] = cell[i].checked_add(if d[i] > 0. { 1 } else { -1 })?;
        next[i] += 1. / d[i].abs();
    }
}

/// Entity.move step cadence shared by players and walking mobs.
pub(crate) fn advance_steps(
    walk_dist: &mut f32,
    next_step: &mut i32,
    w: &World,
    override_step_sound: impl Fn(u16) -> bool,
    p: DVec3,
    moved: DVec3,
    can_interact: bool,
) -> Option<(BlockPos, u16)> {
    let horizontal = (moved.x * moved.x + moved.z * moved.z).sqrt() as f32;
    *walk_dist += (f64::from(horizontal) * 0.6) as f32;
    let walked_on = block_walked_on(w, override_step_sound, p.x, p.y, p.z);
    if !can_interact {
        return None;
    }
    if *next_step as f32 > *walk_dist + 1. {
        *next_step = *walk_dist as i32 + 1;
    }
    let walked_steps = (*walk_dist - *next_step as f32) as i32;
    if walked_steps > 0 && walked_on.is_some() {
        *next_step += walked_steps;
        walked_on
    } else {
        None
    }
}
