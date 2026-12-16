//! `BlockLogicMatcher`: compares the blocks on either end of its axis two
//! ticks after a neighbor changes and switches between IDs 1040 and 1041.
use super::*;
use crate::redstone::{CONDUIT, MATCHER, MATCHER_ACTIVE, conduit_open};

/// How `BlockLogic.isEquivalentDataForMatcher` compares metadata: `None`
/// ignores it, otherwise both values are compared under the mask. The table
/// was read from each block's `matcherDataEquivImpl` in the pinned build.
fn data_mask(id: u16) -> Option<u8> {
    Some(match id {
        490..=493 | 550 | 1100..=1105 | 1110..=1119 => 1,
        REDSTONE_WIRE => 15,
        510 | 511 => 12,
        561 => 8,
        LEVER_COBBLE_STONE => 16,
        470..=472 | 520..=522 | 524 | 525 | 610 | 825 | 1120..=1129 => 0xf8,
        310..=319 => 0x77,
        90 | 91 => 0xf4,
        297 | 298 | 710 | 711 | 713 | 714 => 0xf0,
        320..=323 | 330..=335 | 340 | 341 | 690 | 691 | 720 | 721 | 1030 | 1031 | 1060 | 1061 => {
            0x7f
        }
        160..=177 | 512 | 808 | 809 | 830 | 831 | 1038 | 1039 | 1048..=1055 | 1088 | 1091 => 0xfc,
        51
        | 110
        | 140..=159
        | 270..=273
        | 530
        | 570..=574
        | 700
        | 722
        | 723
        | 780
        | 805..=807
        | 823
        | 840
        | 841
        | 874
        | 880
        | 998..=1009
        | 1035..=1037
        | 1062
        | 1063
        | 1071
        | 1087
        | 1090 => 0xff,
        _ => return None,
    })
}

/// Blocks whose matcher check needs a tile entity on both ends.
fn needs_tile(id: u16) -> bool {
    matches!(
        id,
        601 | 640 | 710..=714 | 900 | 920..=923 | 1010..=1021 | 1075..=1082
    )
}

/// `BlockLogicAxisAligned.metaToAxis(meta & 3)` as a direction.
fn axis_direction(m: u8) -> Direction {
    match m & 3 {
        1 => Direction::South,
        2 => Direction::East,
        _ => Direction::Up,
    }
}

impl Sim {
    /// `BlockLogicMatcher.updateState`.
    pub(super) fn update_matcher(&mut self, p: BlockPos, id: u16) {
        let m = self.world.meta(p);
        let d = axis_direction(m);
        let (front, back) = (p.offset(d), p.offset(d.opposite()));
        // Every equivalence below is symmetric, so the union and
        // intersection branches of updateState agree.
        let matches = self.equivalent(front, back) && self.equivalent(back, front);
        if (id == MATCHER_ACTIVE) != matches {
            let next = if matches { MATCHER_ACTIVE } else { MATCHER };
            self.world.set_block(p, next, m);
        }
    }

    /// `Block.isEquivalent(world, thisPos, thatPos, thatBlock)`.
    fn equivalent(&self, this: BlockPos, that: BlockPos) -> bool {
        let w = &self.world;
        let (a, b) = (w.block(this), w.block(that));
        let (ma, mb) = (w.meta(this), w.meta(that));
        let same_block = a == b
            || match (a, b) {
                // BlockLogicFluid: the same fluid, flowing or still.
                (270 | 271, 270 | 271) | (272 | 273, 272 | 273) | (1062 | 1063, 1062 | 1063) => {
                    true
                }
                // BlockLogicLamp: any lamp in the same lit state.
                (850..=853, 850..=853) => a % 2 == b % 2,
                _ => false,
            };
        if !same_block {
            return false;
        }
        match a {
            // Rail direction and the left/right half of a double chest are immaterial.
            540..=542 => {
                let mask = if a == 540 { 15 } else { 7 };
                let shape = |m: u8| match m & mask {
                    0..=1 => Some(0),
                    2..=5 => Some(1),
                    6..=9 => Some(2),
                    _ => None,
                };
                (a == 540 || ma & 8 == mb & 8) && shape(ma).is_some_and(|s| Some(s) == shape(mb))
            }
            682 | 683 => ma & 0xf0 == mb & 0xf0 && (ma & 12 == 0) == (mb & 12 == 0),
            // BlockLogicNote also compares the instrument below.
            NOTE_BLOCK => {
                ma == mb
                    && self.instrument(w.block(this.offset(Direction::Down)))
                        == self.instrument(w.block(that.offset(Direction::Down)))
            }
            // BlockLogicConduit compares its shape class and power.
            CONDUIT => {
                conduit_shape(ma) == conduit_shape(mb)
                    && conduit_power(w, this, ma) == conduit_power(w, that, mb)
            }
            // BlockLogicJukebox: equal data, then equal records.
            JUKEBOX => ma == mb && (ma == 0 || w.container(this) == w.container(that)),
            _ => {
                data_mask(a).is_none_or(|mask| ma & mask == mb & mask)
                    && (!needs_tile(a) && a != 874 || self.same_tile(this, that))
            }
        }
    }

    /// Compare two tile entities apart from their positions.
    fn same_tile(&self, this: BlockPos, that: BlockPos) -> bool {
        // BlockLogicStatue: the upper half compares the lower half's tile.
        let base = |p: BlockPos| {
            let below = p.offset(Direction::Down);
            if self.world.tile_tag(p).is_none() && self.world.block(below) == self.world.block(p) {
                below
            } else {
                p
            }
        };
        let (this, that) = (base(this), base(that));
        let strip = |p: BlockPos| {
            self.world
                .tile_tag(p)
                .and_then(|t| t.as_compound())
                .map(|c| {
                    let mut c = c.clone();
                    for key in ["x", "y", "z"] {
                        c.remove(key);
                    }
                    c
                })
        };
        match (strip(this), strip(that)) {
            (Some(a), Some(b)) => a == b,
            (None, None) => !needs_tile(self.world.block(this)),
            _ => false,
        }
    }
}

/// `BlockLogicConduit.getMatcherShape`.
fn conduit_shape(m: u8) -> u8 {
    match m & 15 {
        0 if conduit_open(m) != 0 => 1,
        0 => 0,
        1..=3 => 2,
        _ => 3,
    }
}

/// `BlockLogicConduit.getMatcherPower`: inert conduits count as full power.
fn conduit_power(w: &World, p: BlockPos, m: u8) -> u8 {
    match (m & 15, m >> 4) {
        (0, 15) => 15,
        (0, 9..=14) => match crate::redstone::conduit::input(w, p, m) {
            0 => 15,
            power => power,
        },
        (0, _) => 0,
        (_, n) => n,
    }
}
