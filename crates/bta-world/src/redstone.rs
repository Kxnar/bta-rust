//! Signal queries use the direction from the receiving block to its neighbor.
pub(crate) mod conduit;
use crate::{BlockPos, Direction, World, block_props, ids::*, world::BlockCursor};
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
/// `TileEntityTimer.tick`: the metadata after a clock tick, if the timer
/// switches. Java uses the signed remainder of the total world time.
pub(crate) fn timer_meta(m: u8, time: i64) -> Option<u8> {
    let interval = 2 * i64::from(1 + ((m >> 2) & 3));
    (time % interval == 0).then(|| {
        let output = if time % (interval * 2) == 0 { 0 } else { 2 };
        m & 0xc | output | m & 1
    })
}
pub(crate) enum NeighborUpdate {
    Through(Direction),
    Vertical,
    Shell,
}

pub(crate) fn extended_update(old: u16, data: u8, id: u16, meta: u8) -> Option<NeighborUpdate> {
    let shell = |b| {
        matches!(
            b,
            REDSTONE_TORCH_IDLE | REDSTONE_TORCH_ACTIVE | PUMPKIN_REDSTONE
        )
    };
    if old != id && (shell(old) || shell(id)) {
        return Some(NeighborUpdate::Shell);
    }
    // Timer and repeater removal notifies through the old output, even
    // when idle. Scheduled repeater flips already notify synchronously.
    if old != id && matches!(old, 510..=512) && !(old != 512 && matches!(id, 510 | 511)) {
        return Some(NeighborUpdate::Through(repeater_input(data).opposite()));
    }
    if old != id && (old == REDSTONE_WIRE || id == REDSTONE_WIRE) {
        return Some(NeighborUpdate::Vertical);
    }
    // onRemoved uses the old mounting face and only fires while powered.
    let bit = match old {
        LEVER_COBBLE_STONE => 16,
        b if block_props::is_button(b) => 8,
        b if plate(b) => 1,
        _ => return None,
    };
    let next = if old == id { meta } else { 0 };
    if (data ^ next) & bit == 0 {
        return None;
    }
    switch_mount(old, data).map(NeighborUpdate::Through)
}

/// Direction of the extra neighbor updates on a power transition or removal.
/// Invalid switch rotations map to Java Direction.NONE (adjacent cells only).
pub(crate) fn switch_mount(id: u16, meta: u8) -> Option<Direction> {
    match id {
        LEVER_COBBLE_STONE if (1..=8).contains(&(meta & 15)) => Some(support(meta)),
        id if block_props::is_button(id) => match meta & 7 {
            5 => Some(Direction::Up),
            n @ (1..=4 | 6) => Some(support(n)),
            _ => None,
        },
        id if plate(id) => side_from_id((meta >> 1) & 7),
        _ => None,
    }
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
/// `Side.fromId`: metadata 0-5 name a side; other values name none.
fn side_from_id(m: u8) -> Option<Direction> {
    Direction::ALL.get(usize::from(m)).copied()
}
/// `Axis` index of a direction: 0 for Y, 1 for Z, 2 for X.
fn axis(d: Direction) -> u8 {
    d as u8 / 2
}
/// `BlockLogicAxisAligned.metaToAxis`.
fn matcher_axis(m: u8) -> u8 {
    match m {
        1 => 1,
        2 => 2,
        _ => 0,
    }
}
pub(crate) const CONDUIT: u16 = 824;
pub(crate) const MATCHER: u16 = 1040;
pub(crate) const MATCHER_ACTIVE: u16 = 1041;
pub(crate) const PUMPKIN_REDSTONE: u16 = 793;
/// `BlockLogicConduit.STATE_TABLE` as direction bit masks.
const CONDUIT_STATES: [u8; 16] = {
    use Direction::*;
    const fn b(a: Direction, c: Direction) -> u8 {
        1 << a as u8 | 1 << c as u8
    }
    [
        0,
        b(Down, Up),
        b(North, South),
        b(West, East),
        b(Down, North),
        b(Down, South),
        b(Down, West),
        b(Down, East),
        b(Up, North),
        b(Up, South),
        b(Up, West),
        b(Up, East),
        b(North, West),
        b(North, East),
        b(South, West),
        b(South, East),
    ]
};
/// `BlockLogicConduit.getOpenSides` as a direction bit mask.
pub(crate) fn conduit_open(m: u8) -> u8 {
    match (m & 15, (m >> 4) & 7) {
        (0, cap @ 1..=6) => 1 << (cap - 1),
        (state, _) => CONDUIT_STATES[usize::from(state)],
    }
}
/// `BlockLogicConduit.getPower(int)`.
fn conduit_power(m: u8) -> u8 {
    match (m & 15, (m >> 4) & 7) {
        (0, 1..=6) => m >> 7,
        (0, _) => 0,
        _ => m >> 4,
    }
}
/// `BlockLogicWireRedstone.shouldConnectTo`: whether dust connects to this
/// neighbor, with `d` pointing from the wire.
pub fn wire_connects(id: u16, d: Direction, m: u8) -> bool {
    match id {
        REPEATER_IDLE | REPEATER_ACTIVE | 512 => [d, d.opposite()].contains(&repeater_input(m)),
        PUMPKIN_REDSTONE => d.is_horizontal() && side_from_id(m) == Some(d.opposite()),
        MATCHER | MATCHER_ACTIVE => matcher_axis(m) != axis(d),
        CONDUIT => conduit_open(m) & 1 << d.opposite() as u8 != 0,
        _ => signal_source(id),
    }
}
/// `Block.isSignalSource`.
pub(crate) fn signal_source(id: u16) -> bool {
    matches!(
        id,
        REDSTONE_WIRE
            | REDSTONE_TORCH_IDLE
            | REDSTONE_TORCH_ACTIVE
            | LEVER_COBBLE_STONE
            | 390..=394
            | 400..=404
            | 434
            | 500
            | 501
            | REPEATER_IDLE
            | REPEATER_ACTIVE
            | 512
            | 542
            | PUMPKIN_REDSTONE
            | CONDUIT
            | MATCHER
            | MATCHER_ACTIVE
            | BASKET
    ) || plate(id)
        || block_props::is_button(id)
}
/// `World.isBlockNormalCube`.
pub(crate) fn normal_cube(w: &World, p: BlockPos) -> bool {
    w.blocks.is_normal_cube(w.block(p), w.meta(p))
}
fn diagonal(w: &World, p: BlockPos, d: Direction) -> Option<BlockPos> {
    let adjacent = p.offset(d);
    if normal_cube(w, adjacent) {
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
        if wire_connects(w.block(q), d, w.meta(q))
            || diagonal(w, p, d).is_some_and(|q| w.block(q) == REDSTONE_WIRE)
        {
            mask |= 1 << (d as u8 - 2);
        }
    }
    mask
}
pub(crate) fn emits(w: &World, p: BlockPos, side: Direction, strong: bool, wires: bool) -> bool {
    let id = w.block(p);
    let m = w.meta(p);
    match id {
        BASKET => w.tile_tag(p).is_some_and(|tile| {
            crate::containers::basket_fill(tile, &w.blocks) >= crate::containers::BASKET_CAPACITY
        }),
        // BlockLogicRedstone emits weak and direct power on every side.
        434 => true,
        // Lit redstone ore emits weak power only.
        400..=404 => !strong,
        PUMPKIN_REDSTONE => side_from_id(m) == Some(side.opposite()),
        MATCHER_ACTIVE => !strong && matcher_axis(m) != axis(side),
        CONDUIT if wires => {
            let toward = side.opposite();
            conduit_power(m) != 0
                && conduit_open(m) & 1 << toward as u8 != 0
                && !matches!(w.block(p.offset(toward)), REDSTONE_WIRE | CONDUIT)
        }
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
            // BlockLogicWireRedstone.isEmittingSignal recomputes the
            // connections on every query instead of trusting the saved mask.
            let mask = wire_connections(w, p);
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
/// `World.hasSignal`: the block's own output, or strong power relayed
/// through a normal cube. Redstone pumpkins relay strong power from any
/// side except the one they face.
pub(crate) fn signal(w: &World, p: BlockPos, side: Direction, wires: bool) -> bool {
    let id = w.block(p);
    let strong_from = |except: Option<Direction>| {
        Direction::ALL
            .into_iter()
            .any(|d| Some(d) != except && emits(w, p.offset(d), d, true, wires))
    };
    if !matches!(id, 434 | PUMPKIN_REDSTONE | MATCHER | MATCHER_ACTIVE)
        && normal_cube(w, p)
        && strong_from(None)
    {
        return true;
    }
    if id == PUMPKIN_REDSTONE && strong_from(side_from_id(w.meta(p))) {
        return true;
    }
    emits(w, p, side, false, wires)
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
/// `p`, its neighbors and their neighbors: every cell a change at `p` can notify.
pub(crate) fn notified_cells(p: BlockPos) -> impl Iterator<Item = BlockPos> {
    (-2i32..=2).flat_map(move |x| {
        let side = 2 - x.abs();
        (-side..=side).flat_map(move |y| {
            let side = side - y.abs();
            (-side..=side).map(move |z| BlockPos {
                x: p.x + x,
                y: p.y + y,
                z: p.z + z,
            })
        })
    })
}
fn add_neighbors(candidates: &mut BTreeSet<BlockPos>, w: &mut BlockCursor<'_>, p: BlockPos) {
    candidates.extend(notified_cells(p).filter(|&n| matches!(w.block(n), REDSTONE_WIRE | CONDUIT)));
}
fn wire_strength(w: &World, p: BlockPos) -> u8 {
    if Direction::ALL
        .into_iter()
        .any(|d| signal(w, p.offset(d), d, false))
    {
        return 15;
    }
    Direction::ALL
        .into_iter()
        .map(|d| {
            let q = p.offset(d);
            let direct = match w.block(q) {
                REDSTONE_WIRE if d.is_horizontal() => w.meta(q) & 15,
                CONDUIT if wire_connects(CONDUIT, d, w.meta(q)) => conduit_power(w.meta(q)),
                _ => 0,
            };
            if !d.is_horizontal() {
                return direct;
            }
            let slope = diagonal(w, p, d)
                .filter(|&n| w.block(n) == REDSTONE_WIRE)
                .map_or(0, |n| w.meta(n) & 15);
            direct.max(slope)
        })
        .max()
        .unwrap_or(0)
        .saturating_sub(1)
}

/// Relax affected wires and conduits after block or metadata changes. A removed source may
/// require several passes as both ends of a previously powered loop discharge.
pub(crate) fn propagate(w: &mut World, changed: &mut BTreeSet<BlockPos>) {
    let mut queue = BTreeSet::new();
    let mut cursor = w.cursor();
    for &p in changed.iter() {
        add_neighbors(&mut queue, &mut cursor, p);
    }
    while let Some(p) = queue.pop_first() {
        let id = w.block(p);
        let metadata = if id == CONDUIT {
            conduit::updated_data(w, p)
        } else {
            wire_connections(w, p) << 4 | wire_strength(w, p)
        };
        if w.set_block(p, id, metadata) {
            changed.insert(p);
            add_neighbors(&mut queue, &mut w.cursor(), p);
        } else if id == CONDUIT && metadata & 0x8f == 0x80 && conduit_open(metadata) != 0 {
            // A cap's input can change strength without changing its powered
            // bit. Neighboring matchers still need a notification.
            let side = Direction::ALL[conduit_open(metadata).trailing_zeros() as usize];
            if changed.contains(&p.offset(side)) {
                changed.insert(p);
            }
        }
    }
}

pub(crate) fn piston_base_data(id: u16, meta: u8) -> u8 {
    let kind = match id {
        521 => 8,
        524 => 16,
        _ => 0,
    };
    let direction = if meta & 7 < 6 { meta & 7 } else { 0 };
    let flags = if meta & 128 == 0 {
        (meta & 8) << 3
    } else {
        meta & 96
    };
    128 | flags | kind | direction
}

/// The low five bits encode the common direction and type on both halves.
pub(crate) fn piston_mate(w: &World, p: BlockPos) -> Option<BlockPos> {
    let id = w.block(p);
    let meta = w.meta(p);
    let dir = Direction::ALL
        .get(usize::from(meta & 7))
        .copied()
        .unwrap_or(Direction::Down);
    let (base, head, other) = match id {
        520 | 521 | 524 => (p, p.offset(dir), p.offset(dir)),
        522 | 525 => (p.offset(dir.opposite()), p, p.offset(dir.opposite())),
        _ => return None,
    };
    if base == p
        && w.block(head) == 523
        && let Some(tile) = w.tile_tag(head)
        && matches!(tile.get_int("blockId"), Some(522 | 525))
        && tile.get_int("facing") == Some(dir as i32)
    {
        return Some(head);
    }
    (matches!(w.block(base), 520 | 521 | 524)
        && matches!(w.block(head), 522 | 525)
        && (piston_base_data(w.block(base), w.meta(base)) ^ w.meta(head)) & 31 == 0)
        .then_some(other)
}

pub(crate) fn make_sticky(w: &mut World, pos: BlockPos, face: Direction) -> bool {
    let data = w.meta(pos);
    if data & 24 != 0 {
        return false;
    }
    match w.block(pos) {
        520 if data & 64 == 0 && data & 7 == face as u8 => w.set_block(pos, 521, data | 8),
        522 => {
            if let Some(base) = piston_mate(w, pos) {
                let validated = piston_base_data(w.block(base), w.meta(base));
                if validated & 64 != 0 {
                    // ItemSlimeball changes both halves without firing onRemoved.
                    w.set_piston_part(base, 521, validated);
                }
            }
            w.set_block(pos, 522, data | 8)
        }
        _ => false,
    }
}

pub(crate) fn piston_movable(w: &World, p: BlockPos) -> bool {
    let id = w.block(p);
    w.contains(p)
        && !matches!(
            id,
            AIR | BEDROCK | OBSIDIAN | MOB_SPAWNER | 522 | 523 | 525 | 710..=714
        )
        && w.blocks.hardness(id) >= 0.
        && !(matches!(id, 520 | 521 | 524) && piston_base_data(id, w.meta(p)) & 64 != 0)
}

/// Length of the movable line, excluding the breakable or crushed tail.
pub fn piston_push_length(w: &World, base: BlockPos, dir: Direction) -> Option<usize> {
    let mut p = base;
    let limit = if w.block(base) == 524 { 24 } else { 12 };
    for length in 0..=limit {
        p = p.offset(dir);
        if !w.contains(p) {
            return None;
        }
        let id = w.block(p);
        if matches!(id, AIR | 710..=714) || w.blocks.is_replaceable(id) {
            return Some(length);
        }
        if length == 1 && matches!(id, OBSIDIAN | BEDROCK) {
            return Some(0);
        }
        if !piston_movable(w, p) {
            return None;
        }
    }
    None
}

/// `BlockLogicRail` powered-rail input: a signal at the rail or above it, or
/// a chain of powered rails (each with its power bit set) along the same
/// axis that reaches one within eight links.
pub(crate) fn rail_powered(w: &World, p: BlockPos) -> bool {
    rail_source(w, p)
        || [true, false]
            .into_iter()
            .any(|forward| rail_chain(w, p, forward, 0))
}
fn rail_source(w: &World, p: BlockPos) -> bool {
    powered(w, p) || powered(w, p.offset(Direction::Up))
}
/// Rail axis: `Some(true)` along X, `Some(false)` along Z.
fn rail_axis(m: u8) -> Option<bool> {
    match m & 7 {
        1..=3 => Some(true),
        0 | 4 | 5 => Some(false),
        _ => None,
    }
}
/// `BlockLogicRail.isConnectedPoweredRail1/2` (RAIL-05).
fn rail_chain(w: &World, p: BlockPos, forward: bool, distance: u8) -> bool {
    if distance >= 8 {
        return false;
    }
    let m = w.meta(p) & 7;
    let axis = rail_axis(m);
    let dir = match (axis == Some(true), forward) {
        (true, true) => Direction::East,
        (true, false) => Direction::West,
        (false, true) => Direction::South,
        (false, false) => Direction::North,
    };
    let rises = matches!(
        (m, dir),
        (2, Direction::East) | (3, Direction::West) | (4, Direction::North) | (5, Direction::South)
    );
    let ahead = p.offset(dir);
    let next = if rises {
        ahead.offset(Direction::Up)
    } else {
        ahead
    };
    [next, next.offset(Direction::Down)].into_iter().any(|q| {
        let n = w.meta(q);
        w.block(q) == 541
            && !matches!((axis, rail_axis(n)), (Some(a), Some(b)) if a != b)
            && n & 8 != 0
            && (rail_source(w, q) || rail_chain(w, q, forward, distance + 1))
    })
}
fn track_neighbor(w: &World, p: BlockPos, d: Direction) -> Option<BlockPos> {
    let q = p.offset(d);
    [q, q.offset(Direction::Up), q.offset(Direction::Down)]
        .into_iter()
        .find(|&n| matches!(w.block(n), 540..=542))
}

fn turn([n, e, s, w]: [bool; 4], powered: bool) -> u8 {
    match (n && (powered || !s), w && (powered || !e)) {
        (false, false) => 6,
        (false, true) => 7,
        (true, true) => 8,
        (true, false) => 9,
    }
}

fn rail_shape(w: &World, p: BlockPos) -> u8 {
    if w.block(p) == 540 {
        w.meta(p)
    } else {
        w.meta(p) & 7
    }
}

/// RailDirection endpoints, in the order used by Rail.setConnections.
fn track_ends(shape: u8) -> [Direction; 2] {
    use Direction::*;
    match shape {
        1..=3 => [West, East],
        6 => [South, East],
        7 => [South, West],
        8 => [North, West],
        9 => [North, East],
        _ => [South, North],
    }
}

fn end_neighbor(w: &World, p: BlockPos, shape: u8, d: Direction) -> Option<BlockPos> {
    let high = matches!(
        (shape, d),
        (2, Direction::East) | (3, Direction::West) | (4, Direction::North) | (5, Direction::South)
    );
    track_neighbor(w, if high { p.offset(Direction::Up) } else { p }, d)
}

/// Keep only reciprocal connections. A rail with both ends occupied cannot
/// turn toward a third track unless it is already connected to that track.
fn connect_track(w: &World, p: BlockPos, side: Direction) -> Option<[bool; 4]> {
    let shape = rail_shape(w, p);
    let ends = track_ends(shape);
    let mut links = Direction::HORIZONTAL.map(|d| {
        ends.contains(&d)
            && end_neighbor(w, p, shape, d)
                .is_some_and(|q| track_ends(rail_shape(w, q)).contains(&d.opposite()))
    });
    let index = Direction::HORIZONTAL.iter().position(|&d| d == side)?;
    if !links[index] && links.iter().filter(|&&link| link).count() == 2 {
        return None;
    }
    links[index] = true;
    Some(links)
}

fn shape_for_links(w: &World, p: BlockPos, links: [bool; 4]) -> u8 {
    let [n, e, s, west] = links;
    let x = e || west;
    let z = n || s;
    if w.block(p) == 540 && x && z {
        return turn(links, powered(w, p));
    }
    let mut shape = u8::from(!z || x);
    let slopes = if shape == 0 {
        [(Direction::North, 4), (Direction::South, 5)]
    } else {
        [(Direction::East, 2), (Direction::West, 3)]
    };
    for (side, slope) in slopes {
        if matches!(w.block(p.offset(side).offset(Direction::Up)), 540..=542) {
            shape = slope;
        }
    }
    shape
}

fn set_track_shape(w: &mut World, p: BlockPos, shape: u8) -> bool {
    let id = w.block(p);
    let power = if id == 540 { 0 } else { w.meta(p) & 8 };
    w.set_block(p, id, shape | power)
}

pub(crate) fn switch_junction(w: &mut World, p: BlockPos) {
    if Direction::HORIZONTAL
        .into_iter()
        .filter(|&d| track_neighbor(w, p, d).is_some())
        .count()
        == 3
    {
        turn_track(w, p, false);
    }
}

pub(crate) fn place_track(w: &mut World, p: BlockPos) {
    turn_track(w, p, true);
}

fn turn_track(w: &mut World, p: BlockPos, force: bool) {
    let links = Direction::HORIZONTAL.map(|d| {
        track_neighbor(w, p, d).is_some_and(|q| connect_track(w, q, d.opposite()).is_some())
    });
    let shape = shape_for_links(w, p, links);
    if !set_track_shape(w, p, shape) && !force {
        return;
    }
    // setBlockDataNotify runs the detector's signal-source notification
    // before Rail.railTurn updates its two connected neighbors.
    if w.block(p) == 542 {
        for d in Direction::HORIZONTAL {
            let q = p.offset(d);
            if w.block(q) == 540 {
                switch_junction(w, q);
            }
        }
    }
    for d in track_ends(shape) {
        if let Some(q) = end_neighbor(w, p, shape, d)
            && let Some(links) = connect_track(w, q, d.opposite())
        {
            set_track_shape(w, q, shape_for_links(w, q, links));
        }
    }
}

#[cfg(test)]
#[test]
fn rail_turn_only_updates_connectable_endpoints() {
    use Direction::*;
    let mut world = World::new(12345, crate::WorldType::Empty);
    world.ensure_chunk(crate::ChunkPos::default()).unwrap();
    let p = BlockPos { x: 8, y: 10, z: 8 };
    let north = p.offset(North);
    for q in [
        p,
        north,
        p.offset(East),
        p.offset(South),
        north.offset(East),
        north.offset(West),
    ] {
        world.set_block(q.offset(Down), STONE, 0);
    }
    // With three options, a new unpowered curve connects south and east.
    // Its northern neighbor keeps the existing east-west alignment.
    for q in [north, p.offset(East), p.offset(South)] {
        world.set_block(q, 540, 1);
    }
    world.set_block(p, 540, 0);
    place_track(&mut world, p);
    assert_eq!(world.meta(p), 6);
    assert_eq!(world.meta(north), 1);
    assert_eq!(world.meta(p.offset(South)), 0);

    // A completed line cannot turn toward a new ordinary rail. A detector
    // notifies the junction as a signal source before updating its neighbors.
    for q in [p.offset(South), p.offset(East)] {
        world.set_block(q, AIR, 0);
    }
    for q in [north.offset(East), north.offset(West)] {
        world.set_block(q, 540, 1);
    }
    place_track(&mut world, p);
    assert_eq!(world.meta(p), 1);
    assert_eq!(world.meta(north), 1);
    world.set_block(p, 542, 0);
    place_track(&mut world, p);
    assert_eq!(world.meta(p), 0);
    assert_eq!(world.meta(north), 6);
}
