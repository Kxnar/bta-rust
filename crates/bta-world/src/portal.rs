use crate::{
    BlockPos, World,
    ids::{AIR, FIRE, OBSIDIAN, PORTAL_NETHER},
};
use glam::DVec3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortalDestination {
    pub dimension: i32,
    pub position: DVec3,
}
/// BTA Dimension.getCoordScale changes horizontal position only.
pub fn destination(dimension: i32, position: DVec3) -> Option<PortalDestination> {
    let (dimension, scale) = match dimension {
        0 => (1, 0.125),
        1 | -1 => (0, 8.),
        _ => return None,
    };
    Some(PortalDestination {
        dimension,
        position: DVec3::new(position.x * scale, position.y, position.z * scale),
    })
}
impl World {
    /// Validate the entire frame before changing any block. Both vertical
    /// orientations require obsidian corners in BTA.
    pub(crate) fn ignite_nether_portal(&mut self, fire: BlockPos) -> bool {
        if !matches!(self.block(fire), AIR | FIRE) || !self.contains(fire) {
            return false;
        }
        for (dx, dz, axis) in [(1, 0, 0), (0, 1, 1)] {
            let at = |u: i32, v: i32| BlockPos {
                x: fire.x + u * dx,
                y: fire.y + v,
                z: fire.z + u * dz,
            };
            let frame = |u, v| self.block(at(u, v)) == OBSIDIAN;
            let Some(bottom) = (1..32).find(|&n| frame(0, -n)).map(|n| -n) else {
                continue;
            };
            let Some(left) = (1..32).find(|&n| frame(-n, bottom + 1)).map(|n| -n) else {
                continue;
            };
            let Some(right) = (left + 2..left + 32).find(|&u| frame(u, bottom + 1)) else {
                continue;
            };
            let Some(top) = (bottom + 2..bottom + 32).find(|&v| frame(left + 1, v)) else {
                continue;
            };
            if !(left < 0 && right > 0 && top > 0) {
                continue;
            }
            if !(left..=right).all(|u| {
                (bottom..=top).all(|v| {
                    if u == left || u == right || v == bottom || v == top {
                        frame(u, v)
                    } else {
                        self.contains(at(u, v)) && matches!(self.block(at(u, v)), AIR | FIRE)
                    }
                })
            }) {
                continue;
            }
            for u in left + 1..right {
                for v in bottom + 1..top {
                    let source = u == left + 1 && v == bottom + 1;
                    let meta = 0xa8 | axis | if source { 2 } else { 0 };
                    self.set_block(at(u, v), PORTAL_NETHER, meta);
                }
            }
            return true;
        }
        false
    }
}
