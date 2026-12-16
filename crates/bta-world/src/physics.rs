use crate::{Aabb, BlockPos, ChunkPos, Direction, World};
use glam::DVec3;
use std::sync::OnceLock;

#[derive(Default, Clone, Copy)]
pub(crate) struct MobContacts {
    pub cactus: bool,
    pub cobweb: bool,
    pub spikes: bool,
    pub burning: bool,
    pub hot_surface: bool,
}

pub(crate) fn mob_contacts(world: &World, body: Aabb) -> MobContacts {
    let mut contacts = MobContacts::default();
    let inset = crate::player::liquid::inset(body, 0.001);
    // Entity.move calls block contact handlers for cells inside the inset AABB.
    let [x0, y0, z0] = [body.min_x, body.min_y, body.min_z].map(|v| (v + 0.001).floor() as i32);
    let [x1, y1, z1] = [body.max_x, body.max_y, body.max_z].map(|v| (v - 0.001).floor() as i32);
    for x in (x0 >> 4)..=(x1 >> 4) {
        for z in (z0 >> 4)..=(z1 >> 4) {
            if !world.has_chunk(ChunkPos { x, z }) {
                return contacts;
            }
        }
    }
    for x in x0..=x1 {
        for y in y0.max(0)..=y1.min(255) {
            for z in z0..=z1 {
                let pos = BlockPos { x, y, z };
                match world.block(pos) {
                    crate::ids::CACTUS => contacts.cactus = true,
                    crate::ids::COBWEB => contacts.cobweb = true,
                    crate::ids::MAGMA | crate::ids::BRIMTHAW => contacts.hot_surface = true,
                    550 if world.meta(pos) & 1 == 0 => contacts.spikes = true,
                    crate::ids::FIRE | 633 | 634 => {
                        contacts.burning |= crate::player::fire_touches(world, pos, inset)
                    }
                    crate::ids::FLUID_LAVA_STILL | crate::ids::FLUID_LAVA_FLOWING => {
                        contacts.burning |=
                            crate::player::liquid::Liquid::Lava.intersects_at(world, inset, pos);
                    }
                    _ => {}
                }
            }
        }
    }
    contacts
}

pub(crate) fn is_on_ladder(world: &World, feet: DVec3) -> bool {
    let p = BlockPos::from_coords(feet.to_array());
    match world.block(p) {
        70 | 111 | 890 => true,
        570..=574 if world.meta(p) & 4 != 0 => {
            let below = p.offset(Direction::Down);
            world.block(below) == 70
                && world.meta(below) == [2, 3, 4, 5][usize::from(world.meta(p) & 3)]
        }
        _ => false,
    }
}

pub fn bounds_at(world: &World, p: BlockPos, id: u16, meta: u8) -> Aabb {
    let mut b = world.blocks.bounds(id);
    use crate::ids::*;
    match id {
        691 => {
            let size = if meta <= 4 {
                f32::from(meta + 3) / 8.
            } else {
                0.
            };
            let min = 0.5 - size / 2.;
            let max = 0.5 + size / 2.;
            b = [min, 0., min, max, size, max];
        }
        523 => {
            if let Some((bounds, _)) = world
                .tile_tag(p)
                .and_then(|tag| piston_motion(world, p, tag))
            {
                return bounds;
            }
        }
        520 | 521 | 524 => {
            // PistonCommon.validateBaseData accepts both save formats.
            let extended = if meta & 128 != 0 {
                meta & 64 != 0
            } else {
                meta & 8 != 0
            };
            if extended {
                let (axis, negative) = piston_axis(meta);
                let depth = if id == 524 { 0.375 } else { 0.25 };
                if negative {
                    b[axis] = depth;
                } else {
                    b[axis + 3] = 1. - depth;
                }
            }
        }
        522 | 525 => return local_bounds(p, piston_head_parts(id, meta)[0]),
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
        550 => b = spikes_bounds(meta),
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
    local_bounds(p, b.map(f64::from))
}

/// Bounds used to target and outline a block.
pub fn selection_bounds_at(world: &World, p: BlockPos, id: u16, meta: u8) -> Aabb {
    use crate::ids::{LEVER_COBBLE_STONE, REDSTONE_TORCH_ACTIVE, REDSTONE_TORCH_IDLE, TORCH_COAL};

    let bounds = match id {
        80 | 81 | 890..=892 => fence_selector(world, p, id),
        90 | 91 if meta & 1 == 0 => [0., 0., 0.375, 1., 1., 0.625],
        90 | 91 => [0.375, 0., 0., 0.625, 1., 1.],
        111 => rope_selector(world, p),
        630 | 633 | 634 => {
            let mut parts = fire_parts(fire_mask(world, p));
            let first = parts.next().unwrap_or([0., 0., 0., 1., 1., 1.]);
            parts.fold(first, |mut bounds, part| {
                for axis in 0..3 {
                    bounds[axis] = bounds[axis].min(part[axis]);
                    bounds[axis + 3] = bounds[axis + 3].max(part[axis + 3]);
                }
                bounds
            })
        }
        LEVER_COBBLE_STONE => match meta & 15 {
            1 => [
                0.,
                f64::from(0.2f32),
                0.3125,
                0.375,
                f64::from(0.8f32),
                0.6875,
            ],
            2 => [
                0.625,
                f64::from(0.2f32),
                0.3125,
                1.,
                f64::from(0.8f32),
                0.6875,
            ],
            3 => [
                0.3125,
                f64::from(0.2f32),
                0.,
                0.6875,
                f64::from(0.8f32),
                0.375,
            ],
            4 => [
                0.3125,
                f64::from(0.2f32),
                0.625,
                0.6875,
                f64::from(0.8f32),
                1.,
            ],
            5 | 6 => [0.25, 0., 0.25, 0.75, f64::from(0.6f32), 0.75],
            _ => [0.25, 0.4, 0.25, 0.75, 1., 0.75],
        },
        TORCH_COAL | REDSTONE_TORCH_ACTIVE | REDSTONE_TORCH_IDLE => {
            return bounds_at(world, p, TORCH_COAL, meta);
        }
        540..=542 => {
            let direction = if id == 540 { meta } else { meta & 7 };
            let height = if matches!(direction, 2..=5) {
                f64::from(0.725f32)
            } else {
                0.125
            };
            [0., 0., 0., 1., height, 1.]
        }
        720..=723 => [0., 0., 0., 1., f64::from((meta & 7).min(6) + 1) / 8., 1.],
        810 => [0., 0., 0., 1., 1., 1.],
        id if crate::redstone::plate(id) => {
            let mut bounds = [0.0625, 0.0625, 0.0625, 0.9375, 0.9375, 0.9375];
            let thickness = if meta & 1 == 0 { 0.0625 } else { 0.03125 };
            let side = (meta >> 1) & 7;
            let axis = [1, 1, 2, 2, 0, 0, 0, 0][usize::from(side)];
            if matches!(side, 0 | 2 | 4) {
                bounds[axis] = 0.;
                bounds[axis + 3] = thickness;
            } else {
                bounds[axis] = 1. - thickness;
                bounds[axis + 3] = 1.;
            }
            bounds
        }
        _ => return bounds_at(world, p, id, meta),
    };
    local_bounds(p, bounds)
}

fn rope_selector(world: &World, p: BlockPos) -> [f64; 6] {
    use Direction::{Down, East, North, South, Up, West};
    let mut bounds = [0.3125, 0.3125, 0.3125, 0.6875, 0.6875, 0.6875];
    for (index, side) in [West, Down, North, East, Up, South].into_iter().enumerate() {
        let neighbor = world.block(p.offset(side));
        if neighbor == 111 || (side == Up && world.blocks.is_opaque(neighbor)) {
            bounds[index] = f64::from(index >= 3);
        }
    }
    bounds
}

fn fence_selector(world: &World, p: BlockPos, id: u16) -> [f64; 6] {
    use Direction::{East, North, South, West};
    let mut bounds = [0.375, 0., 0.375, 0.625, 1., 0.625];
    for (side, bound, edge) in [(West, 0, 0.), (North, 2, 0.), (East, 3, 1.), (South, 5, 1.)] {
        if fence_connects(world, p.offset(side), side.opposite(), id) {
            bounds[bound] = edge;
        }
    }
    bounds
}

fn fire_mask(world: &World, p: BlockPos) -> usize {
    use Direction::{Down, East, North, South, Up, West};
    let support = p.offset(Down);
    let below = world.block(support);
    if world.blocks.is_normal_cube(below, world.meta(support)) || world.blocks.catches_fire(below) {
        return 0;
    }
    [West, East, North, South, Up]
        .into_iter()
        .enumerate()
        .fold(0, |mask, (bit, side)| {
            mask | (usize::from(world.blocks.catches_fire(world.block(p.offset(side)))) << bit)
        })
}

fn fire_parts(mask: usize) -> impl Iterator<Item = [f64; 6]> {
    const PARTS: [[f64; 6]; 5] = [
        [0., 0., 0., 0.0625, 1., 1.],
        [0.9375, 0., 0., 1., 1., 1.],
        [0., 0., 0., 1., 1., 0.0625],
        [0., 0., 0.9375, 1., 1., 1.],
        [0., 0.9375, 0., 1., 1., 1.],
    ];
    (mask == 0)
        .then_some([0., 0., 0., 1., 1., 1.])
        .into_iter()
        .chain(
            PARTS
                .into_iter()
                .enumerate()
                .filter_map(move |(bit, part)| (mask & (1 << bit) != 0).then_some(part)),
        )
}

type SelectionEdge = [[f32; 3]; 2];

/// Block-local wireframe edges for selectors formed by the union of multiple boxes.
pub fn selection_outline(world: &World, p: BlockPos) -> Option<&'static [SelectionEdge]> {
    static STAIRS: [OnceLock<Box<[SelectionEdge]>>; 8] = [const { OnceLock::new() }; 8];
    static FIRE: [OnceLock<Box<[SelectionEdge]>>; 32] = [const { OnceLock::new() }; 32];
    let id = world.block(p);
    if crate::block_props::is_stairs(id) {
        let meta = world.meta(p) & 11;
        let orient = usize::from((meta & 3) | ((meta & 8) >> 1));
        return Some(STAIRS[orient].get_or_init(|| outline_edges(&stair_parts(meta))));
    }
    if matches!(id, 630 | 633 | 634) {
        let mask = fire_mask(world, p);
        return Some(
            FIRE[mask].get_or_init(|| outline_edges(&fire_parts(mask).collect::<Vec<_>>())),
        );
    }
    None
}

fn outline_edges(parts: &[[f64; 6]]) -> Box<[SelectionEdge]> {
    // Each segment has four incident voxels. Flat faces cancel; a corner or a
    // meeting of diagonally opposite voxels leaves a visible segment.
    fn solid(parts: &[[f64; 6]], cell: [i32; 3]) -> bool {
        let p = cell.map(|v| (f64::from(v) + 0.5) / 16.);
        parts
            .iter()
            .any(|b| (0..3).all(|i| (b[i]..=b[i + 3]).contains(&p[i])))
    }
    let mut edges = Vec::new();
    for axis in 0..3 {
        for a in 0..=16 {
            for b in 0..=16 {
                let u = (axis + 1) % 3;
                let v = (axis + 2) % 3;
                let mut run = None;
                for along in 0..=16 {
                    let visible = along < 16 && {
                        let occupied = [(0, 0), (-1, 0), (0, -1), (-1, -1)].map(|(du, dv)| {
                            let mut cell = [0; 3];
                            cell[axis] = along;
                            cell[u] = a + du;
                            cell[v] = b + dv;
                            solid(parts, cell)
                        });
                        occupied.iter().filter(|&&filled| filled).count() % 2 == 1
                            || occupied[0] == occupied[3]
                                && occupied[1] == occupied[2]
                                && occupied[0] != occupied[1]
                    };
                    if visible {
                        run.get_or_insert(along);
                    } else if let Some(first) = run.take() {
                        edges.push([first, along].map(|at| {
                            let mut endpoint = [0.; 3];
                            endpoint[axis] = at as f32 / 16.;
                            endpoint[u] = a as f32 / 16.;
                            endpoint[v] = b as f32 / 16.;
                            endpoint
                        }));
                    }
                }
            }
        }
    }
    edges.into_boxed_slice()
}

fn local_bounds(p: BlockPos, bounds: [f64; 6]) -> Aabb {
    let [min_x, min_y, min_z, max_x, max_y, max_z] = bounds;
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
    obstacles_matching(world, b, |_, _| true)
}

fn obstacles_matching(
    world: &World,
    b: Aabb,
    collides: impl Fn(BlockPos, u16) -> bool,
) -> Option<Vec<Aabb>> {
    const MAX_SWEEP_CELLS: u64 = 32_768;
    let min = [b.min_x, b.min_y, b.min_z];
    let max = [b.max_x, b.max_y, b.max_z];
    if !min.into_iter().chain(max).all(f64::is_finite) {
        return None;
    }
    let [x0, y0, z0] = min.map(|v| v.floor() as i32);
    let [x1, y1, z1] = max.map(|v| v.floor() as i32);
    // Fences and gates extend into the cell above their base.
    let (y0, y1) = (y0.saturating_sub(1).max(0), y1.min(255));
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
                let p = BlockPos { x, y, z };
                let id = world.block(p);
                if id != crate::ids::AIR && collides(p, id) {
                    visit_block_collision_boxes(world, p, id, |part| {
                        if part.intersects(&b) {
                            out.push(part);
                        }
                    });
                }
            }
        }
    }
    Some(out)
}
/// Physical collision boxes contributed by the block at `p`, in world coordinates.
pub fn collision_boxes(world: &World, p: BlockPos) -> Vec<Aabb> {
    let mut boxes = Vec::new();
    visit_collision_boxes(world, p, |part| boxes.push(part));
    boxes
}

pub(crate) fn visit_collision_boxes(world: &World, p: BlockPos, visit: impl FnMut(Aabb)) {
    let id = world.block(p);
    if id != crate::ids::AIR {
        visit_block_collision_boxes(world, p, id, visit);
    }
}

fn visit_block_collision_boxes(world: &World, p: BlockPos, id: u16, mut visit: impl FnMut(Aabb)) {
    if id == 523 {
        let Some(tile) = world.tile_tag(p) else {
            return;
        };
        let Some((block, _, offset)) = moving_state(tile) else {
            return;
        };
        visit_static_boxes(world, p, block, |part| {
            visit(part.offset(offset.x, offset.y, offset.z))
        });
        // Retracting source pistons also collide with the stationary base.
        if matches!(block, 520 | 521 | 524) && world.meta(p) & 64 != 0 {
            visit(local_bounds(p, [0., 0., 0., 1., 1., 1.]));
        }
        return;
    }
    visit_static_boxes(world, p, id, visit);
}

fn moving_state(tile: &bta_core::nbt::NbtTag) -> Option<(u16, DVec3, DVec3)> {
    let block = u16::try_from(tile.get_int("blockId")?).ok()?;
    if block == 523 || !crate::world::known_block(block) {
        return None;
    }
    let dir = Direction::ALL.get(tile.get_int("facing")? as usize)?;
    let (x, y, z) = dir.normal();
    let step = if tile.get_byte("extending") == Some(1) {
        0.5
    } else {
        -0.5
    };
    let delta = DVec3::new(x.into(), y.into(), z.into()) * step;
    let age = tile.get_int("lifetime").unwrap_or(0).clamp(0, 2);
    Some((block, delta, delta * f64::from(age - 2)))
}

pub(crate) fn piston_motion(
    world: &World,
    p: BlockPos,
    tile: &bta_core::nbt::NbtTag,
) -> Option<(Aabb, DVec3)> {
    let (block, delta, offset) = moving_state(tile)?;
    let bounds = bounds_at(world, p, block, world.meta(p)).offset(offset.x, offset.y, offset.z);
    Some((bounds, delta))
}

fn visit_static_boxes(world: &World, p: BlockPos, id: u16, mut visit: impl FnMut(Aabb)) {
    let meta = world.meta(p);
    let mut emit = |bounds| visit(local_bounds(p, bounds));
    match id {
        // Dirt path and farmland have a recessed surface but support a body at full height.
        210 | 700 => emit([0., 0., 0., 1., 1., 1.]),
        80 | 81 | 890..=892 => fence_collision(world, p, id, emit),
        522 | 525 => {
            for part in piston_head_parts(id, meta) {
                emit(part);
            }
        }
        90 | 91 => {
            if meta & 4 == 0 {
                emit(if meta & 1 == 0 {
                    [0., 0., 0.375, 1., 1.5, 0.625]
                } else {
                    [0.375, 0., 0., 0.625, 1.5, 1.]
                });
            }
        }
        id if crate::block_props::is_stairs(id) => {
            for bounds in stair_parts(meta) {
                emit(bounds);
            }
        }
        691 if meta != 0 => visit(bounds_at(world, p, id, meta)),
        691 => {}
        crate::ids::LAYER_SNOW | 722 | 723 => {
            let depth = (meta & 7).min(6) + u8::from(id != crate::ids::LAYER_SNOW);
            emit([0., 0., 0., 1., f64::from(depth) / 8., 1.]);
        }
        870..=873 | 920..=923 => {
            let y = if meta & 1 == 0 { 0.0_f32 } else { 0.3875_f32 };
            emit([
                0.3125,
                f64::from(y),
                0.3125,
                0.6875,
                f64::from(y + 0.5),
                0.6875,
            ]);
        }
        801 | 1092 => emit([0., 0., 0., 1., 0.875, 1.]),
        823 | 1065 => emit([0., 0., 0., 1., 0.984375, 1.]),
        825 => {
            if let Some(bounds) = rubyglass_growth_collision(meta) {
                emit(bounds);
            }
        }
        111 | 620 | 712 | 721 => {}
        _ if id == 70 || world.blocks.is_collidable(id) => visit(bounds_at(world, p, id, meta)),
        _ => {}
    }
}

fn piston_axis(meta: u8) -> (usize, bool) {
    // Invalid direction fields are reset to DOWN by PistonCommon.
    match meta & 7 {
        1 => (1, false),
        2 | 3 => (2, meta & 1 == 0),
        4 | 5 => (0, meta & 1 == 0),
        _ => (1, true),
    }
}

fn piston_head_parts(id: u16, meta: u8) -> [[f64; 6]; 2] {
    let (axis, negative) = piston_axis(meta);
    let (depth, inset) = if id == 525 {
        (0.375, 0.25)
    } else {
        (0.25, 0.375)
    };
    let mut face = [0., 0., 0., 1., 1., 1.];
    if negative {
        face[axis + 3] = depth;
    } else {
        face[axis] = 1. - depth;
    }
    let mut rod = [inset, inset, inset, 1. - inset, 1. - inset, 1. - inset];
    rod[axis] = if negative { depth } else { -depth };
    rod[axis + 3] = rod[axis] + 1.;
    [face, rod]
}

fn stair_parts(meta: u8) -> [[f64; 6]; 2] {
    let mut parts = [[0., 0., 0., 1., 1., 1.]; 2];
    let axis = if meta & 2 == 0 { 0 } else { 2 };
    parts[0][axis + 3] = 0.5;
    parts[1][axis] = 0.5;
    let half = &mut parts[usize::from(meta & 1)];
    if meta & 8 == 0 {
        half[4] = 0.5;
    } else {
        half[1] = 0.5;
    }
    parts
}

fn fence_collision(world: &World, p: BlockPos, id: u16, mut emit: impl FnMut([f64; 6])) {
    use Direction::{East, North, South, West};
    let top = if matches!(id, 80 | 81) { 1.5 } else { 1. };
    let post = [0.375, 0., 0.375, 0.625, top, 0.625];
    let mut connected = false;
    for (side, bound, edge) in [(East, 3, 1.), (West, 0, 0.), (South, 5, 1.), (North, 2, 0.)] {
        if fence_connects(world, p.offset(side), side.opposite(), id) {
            let mut arm = post;
            arm[bound] = edge;
            emit(arm);
            connected = true;
        }
    }
    if !connected {
        emit(post);
    }
}

fn fence_connects(world: &World, neighbor: BlockPos, toward_fence: Direction, fence: u16) -> bool {
    let id = world.block(neighbor);
    world
        .blocks
        .fence_connects_to(id, matches!(fence, 890 | 892))
        || matches!(id, 710 | 711 | 713 | 714)
            && (world.meta(neighbor) & 15) == toward_fence.opposite() as u8
}

fn spikes_bounds(meta: u8) -> [f32; 6] {
    let mut bounds = [0., 0., 0., 1., 1., 1.];
    match (meta >> 1) & 7 {
        1 => bounds[1] = 0.8125,
        2 => bounds[5] = 0.1875,
        3 => bounds[2] = 0.8125,
        4 => bounds[3] = 0.1875,
        5 => bounds[0] = 0.8125,
        _ => bounds[4] = 0.1875,
    }
    bounds
}

fn rubyglass_growth_collision(meta: u8) -> Option<[f64; 6]> {
    let (min, max, length) = match meta & 0x18 {
        0 => return None,
        8 => (0.1875, 0.8125, 1.),
        16 => (0.3125, 0.6875, 0.6875),
        _ => (0.3125, 0.6875, 0.75),
    };
    let mut bounds = [min, min, min, max, max, max];
    let (axis, negative) = match meta & 7 {
        0 => (1, true),
        2 => (2, true),
        3 => (2, false),
        4 => (0, true),
        5 => (0, false),
        _ => (1, false),
    };
    bounds[axis] = if negative { 1. - length } else { 0. };
    bounds[axis + 3] = if negative { 1. } else { length };
    Some(bounds)
}

#[cfg(test)]
mod collision_tests {
    use super::*;
    use crate::{ChunkPos, WorldType};

    fn fixture() -> (World, BlockPos) {
        let mut world = World::new(0, WorldType::Empty);
        world.ensure_chunk(ChunkPos::default()).unwrap();
        (world, BlockPos { x: 8, y: 10, z: 8 })
    }

    // PICK-03: the ceiling lever uses a double lower bound in Java.
    #[test]
    fn block_selection_ray_and_outline_bounds() {
        {
            let (mut world, p) = fixture();
            // BlockLogic.collisionRayTrace uses the state selector, including non-solid blocks.
            for (id, meta, near) in [
                (470, 4, 0.875),
                (1120, 12, 0.9375),
                (570, 4, 0.8125),
                (574, 5, 0.),
                (60, 4, f64::from(0.7f32)),
                (460, 4, f64::from(0.7f32)),
                (461, 4, f64::from(0.7f32)),
                (480, 4, 0.625),
                (490, 7, 0.96875),
                (80, 0, 0.375),
            ] {
                world.set_block(p, id, meta);
                let origin = DVec3::new(8.5, 10.5, 6.5);
                let hit = raycast_block(&world, origin, DVec3::Z, 3.).unwrap();
                assert_eq!(hit.distance, 1.5 + near, "id={id} meta={meta}");
                assert_eq!(
                    raycast_selection(&world, origin, DVec3::Z, 3.)
                        .unwrap()
                        .distance,
                    hit.distance
                );
                if id != 570 && id != 574 {
                    assert!(
                        raycast_selection(&world, origin - 0.49 * DVec3::X, DVec3::Z, 3.).is_none()
                    );
                }
            }
            for (id, meta, top) in [(570, 0, 0.1875), (574, 8, 1.), (140, 0, 0.5)] {
                world.set_block(p, id, meta);
                let hit =
                    raycast_selection(&world, DVec3::new(8.5, 12., 8.5), -DVec3::Y, 3.).unwrap();
                assert_eq!(hit.distance, 2. - top);
                assert!(
                    raycast_selection(&world, DVec3::new(8.5, 10.75, 6.5), DVec3::Z, 3.).is_none()
                );
            }
            world.set_block(p, 480, 7);
            assert_eq!(
                selection_bounds_at(&world, p, 480, 7).min_y,
                f64::from(p.y) + 0.4
            );
            world.set_block(p, 111, 0);
            let origin = DVec3::new(8.5, 10.5, 6.5);
            let hit = raycast_selection(&world, origin, DVec3::Z, 3.).unwrap();
            assert_eq!(hit.distance, 1.8125);
            // PICK-03: a wall torch hugs its wall, a fence extends only toward its neighbor.
            for id in [460, 461] {
                world.set_block(p, id, 1);
                assert_eq!(
                    selection_bounds_at(&world, p, id, 1).max_x,
                    8. + f64::from(0.3f32)
                );
            }
            world.set_block(p, 80, 0);
            world.set_block(p.offset(Direction::East), 80, 0);
            assert_eq!(
                selection_bounds_at(&world, p, 80, 0),
                local_bounds(p, [0.375, 0., 0.375, 1., 1., 0.625])
            );
            // PICK-10: the stair outline includes the internal step.
            world.set_block(p, 160, 0);
            assert!(
                selection_outline(&world, p)
                    .unwrap()
                    .iter()
                    .flatten()
                    .any(|point| point[0] == 0.5 && point[1] == 0.5)
            );
        }
        {
            let (mut world, p) = fixture();
            world.set_block(p, crate::ids::STONE, 0);
            let inside = DVec3::new(8.5, 10.5, 8.5);
            assert!(raycast_selection(&world, inside, DVec3::Z, 0.49).is_none());
            let hit = raycast_selection(&world, inside, DVec3::Z, 0.5).unwrap();
            assert_eq!(
                (hit.pos, hit.face, hit.distance),
                (p, Direction::South, 0.5)
            );

            let corner = DVec3::new(7.5, 11.5, 7.5);
            let direction = DVec3::new(8.9, 10.1, 8.9) - corner;
            let hit = raycast_selection(&world, corner, direction, direction.length()).unwrap();
            assert_eq!((hit.pos, hit.face), (p, Direction::West));
            assert!((hit.distance - 0.75f64.sqrt()).abs() < 1e-12);
        }
        {
            let (mut world, p) = fixture();
            let origin = DVec3::new(8.5, 11.5, 8.5);
            for (id, data, height) in [
                (540, 2, f64::from(0.725f32)),
                (541, 10, f64::from(0.725f32)),
                (542, 8, 0.125),
                (490, 0, 0.0625),
                (493, 241, 0.03125),
                (720, 2, 0.375),
                (721, 7, 0.875),
                (723, 12, 0.625),
                (810, 0, 1.),
            ] {
                world.set_block(p, id, data);
                let hit = raycast_selection(&world, origin, -DVec3::Y, 2.).unwrap();
                assert_eq!(
                    (hit.pos, hit.face, hit.distance),
                    (p, Direction::Up, 1.5 - height)
                );
            }
            assert_eq!(collision_boxes(&world, p)[0].max_y, 10.875);
        }
        {
            fn min_x(w: &World, p: BlockPos) -> f32 {
                selection_outline(w, p)
                    .unwrap()
                    .iter()
                    .flatten()
                    .map(|point| point[0])
                    .fold(f32::INFINITY, f32::min)
            }

            let (mut world, p) = fixture();
            world.set_block(p, crate::ids::FIRE, 0);
            world.set_block(p.offset(Direction::East), crate::ids::PLANKS_OAK, 0);
            world.set_block(p.offset(Direction::Down), crate::ids::SLAB_COBBLE_STONE, 0);
            assert_eq!(min_x(&world, p), 0.9375);
            world.set_block(p.offset(Direction::Down), crate::ids::SLAB_COBBLE_STONE, 1);
            assert_eq!(min_x(&world, p), 0.);
        }
    }

    // COLL-04/06: selectable portals have no physical shape, while the
    // decoration material on repeaters and timers still supports a step.
    #[test]
    fn block_collision_shapes_and_spikes() {
        {
            let (mut world, p) = fixture();
            for id in [830, 831] {
                world.set_block(p, id, 0);
                assert!(collision_boxes(&world, p).is_empty(), "{id}");
            }
            for id in [510, 511, 512] {
                world.set_block(p, id, 8);
                assert_eq!(
                    collision_boxes(&world, p),
                    [local_bounds(p, [0., 0., 0., 1., 0.125, 1.])],
                    "{id}"
                );
            }
        }
        {
            let (mut world, p) = fixture();
            for (id, meta, end) in [
                (520, 13, 0.75),
                (521, 197, 0.75),
                (524, 197, 0.625),
                (524, 141, 1.),
            ] {
                world.set_block(p, id, meta);
                assert_eq!(
                    collision_boxes(&world, p),
                    [local_bounds(p, [0., 0., 0., end, 1., 1.])]
                );
            }
            for (id, meta, face, rod) in [
                (
                    522,
                    2,
                    [0., 0., 0., 1., 1., 0.25],
                    [0.375, 0.375, 0.25, 0.625, 0.625, 1.25],
                ),
                (
                    525,
                    1,
                    [0., 0.625, 0., 1., 1., 1.],
                    [0.25, -0.375, 0.25, 0.75, 0.625, 0.75],
                ),
            ] {
                world.set_block(p, id, meta);
                assert_eq!(
                    collision_boxes(&world, p),
                    [local_bounds(p, face), local_bounds(p, rod)]
                );
                assert_eq!(
                    selection_bounds_at(&world, p, id, meta),
                    local_bounds(p, face)
                );
            }
        }
        {
            let (mut world, p) = fixture();
            world.set_block(p, 160, 0);
            let body = local_bounds(p, [-0.5, 0., 0.375, -0.25, 1., 0.625]);
            let velocity = DVec3::new(0.625, -0.0625, 0.);
            let m = move_body(&world, body, velocity, true, 0.5);
            assert_eq!(m.delta, DVec3::new(0.625, 0.5, 0.));
            assert!(m.grounded);

            world.set_block(p, 160, 8);
            let body = local_bounds(p, [-0.5, 0., 0.375, -0.25, 0.375, 0.625]);
            let velocity = DVec3::new(0.625, 0., 0.);
            assert_eq!(move_body(&world, body, velocity, false, 0.).delta, velocity);
        }
        {
            let (mut world, p) = fixture();
            let body = local_bounds(p, [0.4375, 1.125, -0.25, 0.5625, 2., 0.]);
            let velocity = DVec3::Z;
            for id in [80, 90] {
                world.set_block(p, id, 0);
                assert_eq!(move_body(&world, body, velocity, false, 0.).delta.z, 0.375);
            }
            for (id, data) in [(90, 4), (892, 0)] {
                world.set_block(p, id, data);
                assert_eq!(move_body(&world, body, velocity, false, 0.).delta, velocity);
            }
        }
    }

    #[test]
    fn spikes_collision_and_placement_orientation() {
        {
            let (mut world, p) = fixture();
            world.set_block(p, 550, 0);
            let body = local_bounds(p, [0.375, 0.5, 0.375, 0.625, 0.75, 0.625]);
            let velocity = -DVec3::Y;
            assert_eq!(
                move_body(&world, body, velocity, false, 0.).delta.y,
                -0.3125
            );
            assert_eq!(
                move_dropped_item(&world, body, velocity, false, crate::ItemStack::new(1, 1)).delta,
                velocity
            );
        }
        {
            let (world, p) = fixture();
            let mut sim = crate::Sim::with_registry(world, Default::default()).unwrap();
            sim.world.set_block(p, crate::ids::STONE, 0);
            let above = p.offset(Direction::Up);
            for (lock, direction, powered) in [
                (None, Direction::Down, false),
                (None, Direction::Down, true),
                (Some([0., -90.]), Direction::Up, false),
                (Some([0., -90.]), Direction::Up, true),
                (Some([-90., 0.]), Direction::East, false),
                (Some([-90., 0.]), Direction::East, true),
            ] {
                sim.world.set_block(above, 0, 0);
                sim.world.set_block(
                    above.offset(Direction::East),
                    if powered { 434 } else { 0 },
                    0,
                );
                sim.player.position = DVec3::new(8.5, 13., 8.5);
                sim.player.velocity = DVec3::ZERO;
                sim.player.pitch = 90.;
                sim.placement_rotation = lock;
                let mut stack = crate::ItemStack::new(550, 1);
                stack.meta = 255;
                sim.inventory.slots[0] = Some(stack);
                sim.step(crate::InputFrame {
                    use_pressed: true,
                    ..Default::default()
                })
                .unwrap();
                assert_eq!(sim.world.block(above), 550);
                assert_eq!(
                    sim.world.meta(above),
                    ((direction as u8) << 1) | u8::from(powered)
                );
            }
        }
    }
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
                let mut intersects = false;
                visit_collision_boxes(world, p, |part| intersects |= part.intersects(&probe));
                if intersects {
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
    move_body_with(world, body, velocity, grounded, step, |_, _| true)
}

pub(crate) fn move_dropped_item(
    world: &World,
    body: Aabb,
    velocity: DVec3,
    grounded: bool,
    stack: crate::ItemStack,
) -> Motion {
    move_body_with(world, body, velocity, grounded, 0., |p, id| {
        drop_collides(world, p, id, stack)
    })
}

pub(crate) fn drop_collides(world: &World, p: BlockPos, id: u16, stack: crate::ItemStack) -> bool {
    match id {
        550 | 600 => false,
        601 => {
            !matches!(world.container(p), Some(crate::containers::Container::MeshGold { filter: Some(f) }) if stack.can_stack_with(f))
        }
        _ => true,
    }
}

fn move_body_with(
    world: &World,
    body: Aabb,
    velocity: DVec3,
    grounded: bool,
    step: f64,
    collides: impl Fn(BlockPos, u16) -> bool,
) -> Motion {
    let sweep = body.expand(velocity.x, velocity.y, velocity.z);
    let Some(hits) = obstacles_matching(world, sweep, &collides).filter(|_| velocity.is_finite())
    else {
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
        if let Some(above) =
            obstacles_matching(world, body.expand(lifted.x, step, lifted.z), &collides)
        {
            let mut next = clip(body, lifted, &above);
            let moved = body.offset(next.x, next.y, next.z);
            let down = velocity.y - next.y;
            if let Some(support) = obstacles_matching(world, moved.expand(0., down, 0.), &collides)
            {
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

/// Target blocks using their selectors and the pinned client's cell traversal.
pub fn raycast_selection(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
) -> Option<RaycastHit> {
    raycast_selection_with_sources(world, origin, direction, reach, false)
}

pub(crate) fn raycast_selection_with_sources(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
    sources: bool,
) -> Option<RaycastHit> {
    let length = direction.length();
    if !origin.is_finite()
        || !length.is_finite()
        || length == 0.
        || !reach.is_finite()
        || reach < 0.
    {
        return None;
    }
    let end = origin + direction * (reach / length);
    if !end.is_finite() {
        return None;
    }
    let destination = end.floor().as_ivec3();
    let mut cell = origin.floor().as_ivec3();
    let mut start = origin;
    let trace = |cell: glam::IVec3, start| {
        let p = BlockPos {
            x: cell.x,
            y: cell.y,
            z: cell.z,
        };
        let id = world.block(p);
        if id == 0 || world.blocks.is_liquid(id) && (!sources || world.meta(p) != 0) {
            return None;
        }
        let meta = world.meta(p);
        let tile = cell.as_dvec3();
        let part_hit = |part| trace_selection_box(start, end, tile, local_bounds(p, part));
        let nearest = |a: &(DVec3, Direction), b: &(DVec3, Direction)| {
            a.0.distance_squared(start)
                .total_cmp(&b.0.distance_squared(start))
        };
        let (location, face) = if crate::block_props::is_stairs(id) {
            stair_parts(meta)
                .into_iter()
                .filter_map(part_hit)
                .min_by(nearest)?
        } else if matches!(id, 630 | 633 | 634) {
            fire_parts(fire_mask(world, p))
                .filter_map(part_hit)
                .min_by(nearest)?
        } else {
            trace_selection_box(start, end, tile, selection_bounds_at(world, p, id, meta))?
        };
        Some(RaycastHit {
            pos: p,
            face,
            distance: location.distance(origin),
        })
    };
    if let Some(hit) = trace(cell, start) {
        return Some(hit);
    }
    for _ in 0..=200 {
        if cell == destination {
            break;
        }
        let remaining = end - start;
        let boundary = cell.as_dvec3()
            + DVec3::new(
                f64::from(destination.x > cell.x),
                f64::from(destination.y > cell.y),
                f64::from(destination.z > cell.z),
            );
        let mut next = DVec3::splat(f64::INFINITY);
        for axis in 0..3 {
            if destination[axis] != cell[axis] {
                next[axis] = (boundary[axis] - start[axis]) / remaining[axis];
            }
        }
        let axis = if next.x < next.y && next.x < next.z {
            0
        } else if next.y < next.z {
            1
        } else {
            2
        };
        let backwards = destination[axis] < cell[axis];
        start += remaining * next[axis];
        start[axis] = boundary[axis];
        if !start.is_finite() {
            break;
        }
        cell = start.floor().as_ivec3();
        cell[axis] = cell[axis].checked_sub(i32::from(backwards))?;
        if let Some(hit) = trace(cell, start) {
            return Some(hit);
        }
    }
    None
}

fn trace_selection_box(
    start: DVec3,
    end: DVec3,
    tile: DVec3,
    bounds: Aabb,
) -> Option<(DVec3, Direction)> {
    use Direction::{Down, East, North, South, Up, West};

    let origin = start - tile;
    let delta = end - tile - origin;
    let min = DVec3::new(bounds.min_x, bounds.min_y, bounds.min_z) - tile;
    let max = DVec3::new(bounds.max_x, bounds.max_y, bounds.max_z) - tile;
    let mut closest = None;
    let mut closest_dist = f64::INFINITY;
    for (axis, low, high) in [(0, West, East), (1, Down, Up), (2, North, South)] {
        let component = delta[axis];
        let tolerance = if axis == 0 { 1e-7 } else { f64::from(1e-7f32) };
        if component * component < tolerance {
            continue;
        }
        for (plane, face) in [(min[axis], low), (max[axis], high)] {
            let fraction = (plane - origin[axis]) / component;
            if !(0. ..=1.).contains(&fraction) {
                continue;
            }
            let hit = origin + delta * fraction;
            if (0..3).any(|a| a != axis && !(min[a]..=max[a]).contains(&hit[a])) {
                continue;
            }
            let distance = hit.distance_squared(origin);
            if distance < closest_dist {
                closest_dist = distance;
                closest = Some((hit + tile, face));
            }
        }
    }
    closest
}

pub(crate) fn raycast(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
    fluids: bool,
) -> Option<RaycastHit> {
    raycast_matching(world, origin, direction, reach, |p, id| {
        (id != 0 && (fluids || !world.blocks.is_liquid(id)))
            .then(|| selection_bounds_at(world, p, id, world.meta(p)))
    })
}

/// Direction used by EntityCameraThirdPersonRear, including MathHelper rounding.
pub fn camera_direction(yaw: f32, pitch: f32) -> DVec3 {
    use crate::math::trig;
    let yaw = yaw / 180. * std::f32::consts::PI;
    let pitch = pitch / 180. * std::f32::consts::PI;
    let horizontal = trig(pitch, true);
    DVec3::new(
        f64::from(-trig(yaw, false) * horizontal),
        f64::from(-trig(pitch, false)),
        f64::from(trig(yaw, true) * horizontal),
    )
}

pub fn raycast_colliders(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
) -> Option<RaycastHit> {
    raycast_matching(world, origin, direction, reach, |p, id| {
        (id != 0 && world.blocks.is_collidable(id) && !world.blocks.is_liquid(id))
            .then(|| bounds_at(world, p, id, world.meta(p)))
    })
}

fn raycast_matching(
    world: &World,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
    hit_bounds: impl Fn(BlockPos, u16) -> Option<Aabb>,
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
        if let Some(bounds) = hit_bounds(p, id)
            && let Some((distance, face)) = ray_box(origin, d, bounds, reach)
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
