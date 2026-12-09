//! Signal queries use the direction from the receiving block to its neighbor.
use crate::{BlockPos, Direction, World, block_props, ids::*};
use bta_core::rng::JavaRandom;
use glam::DVec3;
use std::collections::BTreeSet;

pub(crate) const REDSTONE_ORE: std::ops::RangeInclusive<u16> = 390..=394;
pub const GLOWING_REDSTONE_ORE: std::ops::RangeInclusive<u16> = 400..=404;
pub(crate) const ORE_VARIANT_OFFSET: u16 = 10;

pub(crate) fn unlit_ore_id(id: u16) -> u16 {
    if GLOWING_REDSTONE_ORE.contains(&id) {
        id - ORE_VARIANT_OFFSET
    } else {
        id
    }
}

/// BlockLogicOreRedstone samples three coordinates for each face, including
/// covered faces. Its final bounds test uses world zero for the lower Y bound.
pub fn ore_dust_positions(
    world: &World,
    pos: BlockPos,
    rng: &mut JavaRandom,
) -> impl Iterator<Item = DVec3> + use<> {
    let origin = DVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
    Direction::ALL
        .map(|side| {
            let mut point = DVec3::from_array(std::array::from_fn(|axis| {
                origin[axis] + f64::from(rng.next_float())
            }));
            if !world.blocks.is_opaque(world.block(pos.offset(side))) {
                let (axis, offset) = match side {
                    Direction::Down => (1, -0.0625),
                    Direction::Up => (1, 1.0625),
                    Direction::North => (2, -0.0625),
                    Direction::South => (2, 1.0625),
                    Direction::West => (0, -0.0625),
                    Direction::East => (0, 1.0625),
                };
                point[axis] = origin[axis] + offset;
            }
            (point.x < origin.x
                || point.x > origin.x + 1.
                || point.y < 0.
                || point.y > origin.y + 1.
                || point.z < origin.z
                || point.z > origin.z + 1.)
                .then_some(point)
        })
        .into_iter()
        .flatten()
}
pub(crate) fn plate(id: u16) -> bool {
    matches!(id,490..=493|1100..=1105|1110..=1119)
}
pub(crate) fn repeater_input(meta: u8) -> Direction {
    [
        Direction::South,
        Direction::West,
        Direction::North,
        Direction::East,
    ][usize::from(meta & 3)]
}
pub(crate) fn support(meta: u8) -> Direction {
    match meta & 15 {
        1 => Direction::West,
        2 => Direction::East,
        3 => Direction::North,
        4 => Direction::South,
        7 | 8 => Direction::Up,
        _ => Direction::Down,
    }
}
fn connects(id: u16, d: Direction, m: u8) -> bool {
    match id {
        REPEATER_IDLE | REPEATER_ACTIVE => [d, d.opposite()].contains(&repeater_input(m)),
        REDSTONE_WIRE
        | REDSTONE_TORCH_IDLE
        | REDSTONE_TORCH_ACTIVE
        | LEVER_COBBLE_STONE
        | 434
        | 500
        | 501
        | 512
        | 542
        | 390..=394
        | 400..=404
        | BASKET => true,
        _ => plate(id) || block_props::is_button(id),
    }
}
fn diagonal(w: &World, p: BlockPos, d: Direction) -> Option<BlockPos> {
    let adjacent = p.offset(d);
    if w.blocks.is_opaque(w.block(adjacent)) {
        (!w.blocks.is_opaque(w.block(p.offset(Direction::Up))))
            .then(|| adjacent.offset(Direction::Up))
    } else {
        Some(adjacent.offset(Direction::Down))
    }
}
fn wire_connections(w: &World, p: BlockPos) -> u8 {
    let mut mask = 0;
    for d in Direction::HORIZONTAL {
        let q = p.offset(d);
        if connects(w.block(q), d, w.meta(q))
            || diagonal(w, p, d).is_some_and(|q| w.block(q) == REDSTONE_WIRE)
        {
            mask |= 1 << (d as u8 - 2);
        }
    }
    mask
}
fn emits(w: &World, p: BlockPos, side: Direction, strong: bool, wires: bool) -> bool {
    let id = w.block(p);
    let m = w.meta(p);
    match id {
        BASKET => w
            .tile_tag(p)
            .and_then(|tile| tile.get_list("Items"))
            .is_some_and(|items| {
                crate::containers::basket_units(items, &w.blocks)
                    >= crate::containers::BASKET_CAPACITY
            }),
        434 | 400..=404 => !strong,
        501 => true,
        512 => {
            side == [
                Direction::South,
                Direction::West,
                Direction::North,
                Direction::East,
            ][usize::from(m & 3)]
        }
        542 => m & 8 != 0 && (!strong || side == Direction::Up),
        LEVER_COBBLE_STONE => m & 16 != 0 && (!strong || side == support(m & 15).opposite()),
        id if block_props::is_button(id) => {
            m & 8 != 0
                && (!strong
                    || side
                        == match m & 7 {
                            5 => Direction::Down,
                            6 => Direction::Up,
                            n => support(n).opposite(),
                        })
        }
        id if plate(id) => {
            m & 1 != 0
                && (!strong
                    || Direction::ALL.get(usize::from((m >> 1) & 7)) == Some(&side.opposite()))
        }
        REDSTONE_TORCH_ACTIVE => {
            (!strong || side == Direction::Down) && side != support(m & 7).opposite()
        }
        REPEATER_ACTIVE => side == repeater_input(m),
        REDSTONE_WIRE if wires && m & 15 != 0 => {
            if !side.is_horizontal() {
                return side == Direction::Up;
            }
            let mask = m >> 4;
            let along = if matches!(side, Direction::West | Direction::East) {
                12
            } else {
                3
            };
            mask == 0 || mask & (1 << (side.opposite() as u8 - 2)) != 0 || mask & !along == 0
        }
        _ => false,
    }
}
pub(crate) fn signal(w: &World, p: BlockPos, side: Direction, wires: bool) -> bool {
    emits(w, p, side, false, wires)
        || (w.blocks.is_opaque(w.block(p))
            && w.block(p) != 434
            && Direction::ALL
                .into_iter()
                .any(|d| emits(w, p.offset(d), d, true, wires)))
}
impl World {
    /// Native weak and direct output as seen from the supplied receiving direction.
    pub fn block_signal(&self, p: BlockPos, side: Direction) -> (bool, bool, Option<u8>) {
        let id = self.block(p);
        let strength = if id == REDSTONE_WIRE {
            Some(self.meta(p) & 15)
        } else if matches!(
            id,
            BASKET
                | 434
                | 500
                | 501
                | 512
                | 542
                | LEVER_COBBLE_STONE
                | REDSTONE_TORCH_ACTIVE
                | REDSTONE_TORCH_IDLE
                | REPEATER_ACTIVE
                | REPEATER_IDLE
                | 390..=394
                | 400..=404
        ) || block_props::is_button(id)
            || plate(id)
        {
            Some(
                if Direction::ALL.into_iter().any(|d| signal(self, p, d, true)) {
                    15
                } else {
                    0
                },
            )
        } else {
            None
        };
        (
            signal(self, p, side, true),
            emits(self, p, side, true, true),
            strength,
        )
    }
}

pub(crate) fn powered(w: &World, p: BlockPos) -> bool {
    Direction::ALL
        .into_iter()
        .any(|d| signal(w, p.offset(d), d, true))
}
fn add_neighbors(candidates: &mut BTreeSet<BlockPos>, w: &World, p: BlockPos) {
    for q in std::iter::once(p).chain(Direction::ALL.map(|d| p.offset(d))) {
        for n in std::iter::once(q).chain(Direction::ALL.map(|d| q.offset(d))) {
            if w.block(n) == REDSTONE_WIRE {
                candidates.insert(n);
            }
        }
    }
}
/// Relax affected wires after block or metadata changes. A removed source may
/// require several passes as both ends of a previously powered loop discharge.
pub(crate) fn propagate(w: &mut World, changed: &mut BTreeSet<BlockPos>) {
    let mut queue = BTreeSet::new();
    for &p in changed.iter() {
        add_neighbors(&mut queue, w, p);
    }
    while let Some(p) = queue.pop_first() {
        let direct = Direction::ALL
            .into_iter()
            .any(|d| signal(w, p.offset(d), d, false));
        let value = if direct {
            15
        } else {
            Direction::HORIZONTAL
                .into_iter()
                .flat_map(|d| std::iter::once(p.offset(d)).chain(diagonal(w, p, d)))
                .filter(|&n| w.block(n) == REDSTONE_WIRE)
                .map(|n| w.meta(n) & 15)
                .max()
                .unwrap_or(0)
                .saturating_sub(1)
        };
        let metadata = wire_connections(w, p) << 4 | value;
        if w.set_block(p, REDSTONE_WIRE, metadata) {
            changed.insert(p);
            add_neighbors(&mut queue, w, p);
        }
    }
}

pub(crate) fn piston_movable(w: &World, p: BlockPos) -> bool {
    let id = w.block(p);
    w.contains(p)
        && p.y < w.generator.world_type.height() as i32
        && !matches!(id, AIR | BEDROCK | OBSIDIAN | MOB_SPAWNER | 522 | 523)
        && w.blocks.hardness(id) >= 0.
        && !(matches!(id, 520 | 521 | 524) && w.meta(p) & 64 != 0)
}

/// Length of the movable line ahead of a normal or sticky piston.
pub fn piston_push_length(w: &World, base: BlockPos, dir: Direction) -> Option<usize> {
    let mut p = base;
    for length in 0..=12 {
        p = p.offset(dir);
        if !w.contains(p) || p.y >= w.generator.world_type.height() as i32 {
            return None;
        }
        let id = w.block(p);
        if id == AIR || w.blocks.is_replaceable(id) {
            return Some(length);
        }
        if !piston_movable(w, p) {
            return None;
        }
    }
    None
}

/// Follow each end of a straight or ascending powered rail for eight rail links.
pub(crate) fn rail_powered(w: &World, p: BlockPos) -> bool {
    let source = |q: BlockPos| powered(w, q) || powered(w, q.offset(Direction::Up));
    if source(p) {
        return true;
    }
    let along_x = matches!(w.meta(p) & 7, 1..=3);
    let ends = if along_x {
        [Direction::West, Direction::East]
    } else {
        [Direction::North, Direction::South]
    };
    ends.into_iter().any(|dir| {
        let mut cursor = p;
        for _ in 0..8 {
            let rises = matches!(
                (w.meta(cursor) & 7, dir),
                (2, Direction::East)
                    | (3, Direction::West)
                    | (4, Direction::North)
                    | (5, Direction::South)
            );
            let ahead = cursor.offset(dir);
            let q = if rises {
                ahead.offset(Direction::Up)
            } else {
                ahead
            };
            let Some(next) = [q, q.offset(Direction::Down)]
                .into_iter()
                .find(|&r| w.block(r) == 541 && matches!(w.meta(r) & 7, 1..=3) == along_x)
            else {
                return false;
            };
            if source(next) {
                return true;
            }
            cursor = next;
        }
        false
    })
}
pub(crate) fn place_track(w: &mut World, p: BlockPos) {
    let dimensions = |w: &World, p: BlockPos, d: Direction| {
        let q = p.offset(d);
        [q, q.offset(Direction::Up), q.offset(Direction::Down)]
            .into_iter()
            .find(|&n| matches!(w.block(n), 540..=542))
    };
    let mut neighbors = vec![p];
    for dir in Direction::HORIZONTAL {
        if let Some(q) = dimensions(w, p, dir) {
            neighbors.push(q)
        }
    }
    for q in neighbors {
        let [n, e, s, west] = Direction::HORIZONTAL.map(|d| dimensions(w, q, d));
        let x = e.is_some() || west.is_some();
        let z = n.is_some() || s.is_some();
        let id = w.block(q);
        let m = w.meta(q);
        let mut shape = if x && !z { 1 } else { 0 };
        if id == 540 && x && z {
            if n.is_none() && west.is_none() {
                shape = 6;
            }
            if n.is_none() && e.is_none() {
                shape = 7;
            }
            if s.is_none() && e.is_none() {
                shape = 8;
            }
            if s.is_none() && west.is_none() {
                shape = 9;
            }
        }
        if shape <= 1 {
            let slopes = if shape == 0 {
                [(n, 4), (s, 5)]
            } else {
                [(e, 2), (west, 3)]
            };
            for (end, slope) in slopes {
                if end.is_some_and(|a| a.y > q.y) {
                    shape = slope;
                }
            }
        }
        w.set_block(q, id, shape | if id == 540 { 0 } else { m & 8 });
    }
}
