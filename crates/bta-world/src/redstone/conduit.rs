//! Signal strength, face editing and placement from BlockLogicConduit.
use super::*;

/// BlockLogicConduit.getAndConvertNeighborSignal. Only mutually open
/// ports conduct. Dust and conduits lose one level at each hop.
pub(crate) fn input(w: &World, p: BlockPos, m: u8) -> u8 {
    let open = conduit_open(m);
    Direction::ALL
        .into_iter()
        .filter(|&d| open & (1 << d as u8) != 0)
        .map(|d| {
            let q = p.offset(d);
            match w.block(q) {
                REDSTONE_WIRE => (w.meta(q) & 15).saturating_sub(1),
                CONDUIT if wire_connects(CONDUIT, d, w.meta(q)) => {
                    conduit_power(w.meta(q)).saturating_sub(1)
                }
                CONDUIT => 0,
                _ if signal(w, q, d, false) => 15,
                _ => 0,
            }
        })
        .max()
        .unwrap_or(0)
}

pub(super) fn updated_data(w: &World, p: BlockPos) -> u8 {
    let m = w.meta(p);
    if conduit_open(m) == 0 {
        return m;
    }
    let power = input(w, p, m);
    if m & 15 == 0 {
        // A single port stores its side and a powered bit instead of a level.
        (m & 127) | (u8::from(power != 0) << 7)
    } else {
        (m & 15) | power << 4
    }
}

fn cap(side: Direction) -> u8 {
    (side as u8 + 1) << 4
}

fn pair(a: Direction, b: Direction) -> u8 {
    if a == b {
        return cap(a);
    }
    let mask = (1 << a as u8) | (1 << b as u8);
    CONDUIT_STATES.iter().position(|&v| v == mask).unwrap() as u8
}

// Higher priorities win. Ports facing away from the conduit do not connect.
fn priority(w: &World, p: BlockPos, side: Direction) -> i8 {
    let q = p.offset(side);
    let m = w.meta(q);
    let facing = side_from_id(m & 7) == Some(side.opposite());
    match w.block(q) {
        CONDUIT if conduit_open(m) & (1 << side.opposite() as u8) != 0 => 17,
        REDSTONE_WIRE => 16,
        REPEATER_IDLE | REPEATER_ACTIVE if axis(side) == axis(repeater_input(m)) => 15,
        512 if axis(side) == axis(repeater_input(m)) => 14,
        MATCHER | MATCHER_ACTIVE if axis(side) != matcher_axis(m) => 13,
        500 | 501 if !facing => 12,
        434 => 11,
        390..=394 | 400..=404 => 10,
        PUMPKIN_REDSTONE if facing => 9,
        REDSTONE_TORCH_ACTIVE | REDSTONE_TORCH_IDLE => 8,
        LEVER_COBBLE_STONE => 7,
        id if block_props::is_button(id) => 6,
        561 if !facing => 5,
        520 | 521 | 524 if !facing => 4,
        DISPENSER if !facing => 3,
        550 => 2,
        NOTE_BLOCK => 1,
        541 => 0,
        _ => -1,
    }
}

fn add_face(w: &World, p: BlockPos, m: u8, side: Direction) -> u8 {
    let mask = conduit_open(m);
    let mut open = Direction::ALL
        .into_iter()
        .filter(|&d| mask & (1 << d as u8) != 0);
    let Some(first) = open.next() else {
        return cap(side);
    };
    let Some(second) = open.next() else {
        return pair(first, side);
    };
    let rank = |d| (priority(w, p, d), w.block(p.offset(d)) != AIR);
    match rank(first).cmp(&rank(second)) {
        std::cmp::Ordering::Greater => pair(first, side),
        std::cmp::Ordering::Less => pair(second, side),
        std::cmp::Ordering::Equal => m,
    }
}

pub(crate) fn edit(
    w: &World,
    p: BlockPos,
    side: Direction,
    sneak: bool,
    holding: bool,
) -> Option<u8> {
    let m = w.meta(p);
    if sneak && !holding && matches!(m, 0 | 240) {
        return Some(m ^ 240);
    }
    if m == 240 {
        return None;
    }
    let mask = conduit_open(m);
    let bit = 1 << side as u8;
    let next = if mask & bit != 0 {
        if holding && w.block(p.offset(side)) == AIR {
            return None;
        }
        let other = mask & !bit;
        if other == 0 {
            0
        } else {
            cap(Direction::ALL[other.trailing_zeros() as usize])
        }
    } else {
        add_face(w, p, m, side)
    };
    (m != next).then_some(next)
}

pub(crate) fn placed(
    w: &mut World,
    p: BlockPos,
    anchor: Direction,
    toward_player: Direction,
    sneak: bool,
) {
    let state = if sneak {
        let q = p.offset(anchor);
        let m = w.meta(q);
        if w.block(q) == CONDUIT
            && m != 240
            && conduit_open(m) & (1 << anchor.opposite() as u8) == 0
        {
            let next = add_face(w, q, m, anchor.opposite());
            if next != m {
                w.set_block(q, CONDUIT, next);
            }
        }
        pair(anchor, toward_player)
    } else {
        let mut sides = Direction::ALL.map(|side| {
            let rank = if side == anchor {
                0
            } else if side == toward_player {
                1
            } else {
                2
            };
            (priority(w, p, side), rank, side)
        });
        sides.sort_unstable_by_key(|&(score, rank, side)| (-score, rank, side as u8));
        if sides[0].0 < 0 {
            return;
        }
        pair(
            sides[0].2,
            if sides[1].0 < 0 {
                toward_player
            } else {
                sides[1].2
            },
        )
    };
    w.set_block(p, CONDUIT, state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldType;

    #[test]
    fn all_face_edits_match_pinned_conduit_callback() {
        // BLOCK-39: FNV-1a of (updated metadata | handled << 8), iterating
        // byte values 0..255 and Java Side IDs 0..5 in an empty chunk.
        let mut w = World::new(555, WorldType::Empty);
        let p = BlockPos { x: 8, y: 12, z: 8 };
        w.ensure_chunk(p.chunk()).unwrap();
        for (sneak, held, expected) in [
            (false, false, 0xe762efbfb9fa28e9),
            (true, false, 0xceef8faeb698d059),
            (false, true, 0xa4cef9c20ec62de1),
        ] {
            let mut hash = 0xcbf29ce484222325_u64;
            for m in 0..=255 {
                w.set_block(p, CONDUIT, m);
                for side in Direction::ALL {
                    let next = edit(&w, p, side, sneak, held);
                    let result = u64::from(next.unwrap_or(m)) | (u64::from(next.is_some()) << 8);
                    hash = (hash ^ result).wrapping_mul(0x100000001b3);
                }
            }
            assert_eq!(hash, expected);
        }
    }
}
