//! Nether portals: `BlockLogicPortal` frame/colour rules and `PortalHandler`
//! destination search and generation.

use crate::{
    BlockPos, ChunkPos, World, WorldType,
    ids::{AIR, BEDROCK, FIRE, GLOWSTONE, OBSIDIAN, PORTAL_DRIFT, PORTAL_NETHER},
};
use glam::DVec3;

/// `DyeColor.PURPLE.blockMeta`, the colour of uncoloured portals.
pub const PURPLE: u8 = 10;
/// `Player.heightOffset`: Java keeps the player's `y` at eye level.
pub const PLAYER_HEIGHT_OFFSET: f64 = 1.62;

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

/// `BlockLogicPortal.fromMetadata` as a `DyeColor.blockMeta`.
pub const fn color_from_meta(meta: u8) -> u8 {
    if meta & 8 == 0 { PURPLE } else { meta >> 4 }
}
/// `DyeColor.colorFromItemMeta(meta).blockMeta`.
pub const fn color_from_dye_item(item_meta: u16) -> u8 {
    15 - (item_meta & 15) as u8
}

/// `PortalHandler`'s Y remap: the entity's feet are scaled from the old world
/// type's portal span into the new one and clamped to it.
pub fn scaled_portal_y(from: WorldType, to: WorldType, feet_y: f64) -> f64 {
    let (old_min, old_max) = from.portal_y_bounds();
    let (new_min, new_max) = to.portal_y_bounds();
    let mut y = feet_y - f64::from(old_min);
    y /= f64::from(old_max - old_min);
    y *= f64::from(new_max - new_min);
    y += f64::from(new_min);
    y.clamp(f64::from(new_min), f64::from(new_max))
}

/// `BlockLogicPortal.Bounds`: the frame corner (min A, bottom row) plus the
/// distances to the opposite frame column and the top row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PortalBounds {
    pub axis_z: bool,
    pub pos: BlockPos,
    pub max_a: i32,
    pub max_b: i32,
}
impl PortalBounds {
    fn interior(self) -> impl Iterator<Item = BlockPos> {
        let (dx, dz) = if self.axis_z { (0, 1) } else { (1, 0) };
        (1..self.max_a).flat_map(move |a| {
            (1..self.max_b).map(move |b| BlockPos {
                x: self.pos.x + a * dx,
                y: self.pos.y + b,
                z: self.pos.z + a * dz,
            })
        })
    }
}

impl World {
    /// `BlockLogicPortal.getPortalDims`. A failed X-first search retries with Z first.
    pub(crate) fn portal_dims(
        &self,
        tile: BlockPos,
        swap: bool,
        expect_middle: bool,
    ) -> Option<PortalBounds> {
        let (portal, border, trigger) = if expect_middle && self.block(tile) == PORTAL_DRIFT {
            (PORTAL_DRIFT, GLOWSTONE, BEDROCK)
        } else {
            (PORTAL_NETHER, OBSIDIAN, FIRE)
        };
        let frame = |x: i32, y: i32, z: i32| self.block(BlockPos { x, y, z }) == border;
        let retry = || {
            if swap {
                None
            } else {
                self.portal_dims(tile, true, expect_middle)
            }
        };
        let mut p = tile;
        let down = (0..32).find(|&r| frame(p.x, p.y - r, p.z))?;
        p.y = p.y - down + 1;
        let along_x = |p: BlockPos| (0..32).find(|&r| frame(p.x - r, p.y, p.z));
        let along_z = |p: BlockPos| (0..32).find(|&r| frame(p.x, p.y, p.z - r));
        let axis_z = if !swap {
            if let Some(r) = along_x(p) {
                p.x -= r;
                false
            } else {
                p.z -= along_z(p)?;
                true
            }
        } else if let Some(r) = along_z(p) {
            p.z -= r;
            true
        } else {
            p.x -= along_x(p)?;
            false
        };
        let (dx, dz) = if axis_z { (0, 1) } else { (1, 0) };
        let Some(max_a) = (1..32).find(|&r| frame(p.x + r * dx, p.y, p.z + r * dz)) else {
            return retry();
        };
        p.y -= 1;
        let mut max_b = 0;
        for r in 1..32 {
            if p.y + r >= 256 {
                return retry();
            }
            if frame(p.x + dx, p.y + r, p.z + dz) {
                max_b = r;
                break;
            }
        }
        if max_b == 0 {
            return retry();
        }
        for a in 0..=max_a {
            for b in 0..=max_b {
                let q = BlockPos {
                    x: p.x + a * dx,
                    y: p.y + b,
                    z: p.z + a * dz,
                };
                let ok = if a == 0 || a == max_a || b == 0 || b == max_b {
                    self.block(q) == border
                } else {
                    [AIR, trigger, portal].contains(&self.block(q))
                };
                if !ok {
                    return retry();
                }
            }
        }
        let bounds = PortalBounds {
            axis_z,
            pos: p,
            max_a,
            max_b,
        };
        if expect_middle && bounds.interior().any(|q| self.block(q) != portal) {
            return retry();
        }
        Some(bounds)
    }

    /// `BlockLogicFire.onPlacedByWorld`: fire on obsidian tries
    /// `BlockLogicPortal.tryToCreatePortal` with the default colour.
    pub(crate) fn ignite_nether_portal(&mut self, fire: BlockPos) -> bool {
        self.contains(fire)
            && self.block(fire.offset(crate::Direction::Down)) == OBSIDIAN
            && self.try_create_portal(fire, None)
    }

    /// `BlockLogicPortal.tryToCreatePortal`.
    pub(crate) fn try_create_portal(&mut self, tile: BlockPos, color: Option<u8>) -> bool {
        let Some(bounds) = self.portal_dims(tile, false, false) else {
            return false;
        };
        let axis = u8::from(bounds.axis_z);
        for q in bounds.interior() {
            self.set_block(q, PORTAL_NETHER, axis);
        }
        let (dx, dz) = if bounds.axis_z { (0, 1) } else { (1, 0) };
        let source = BlockPos {
            x: bounds.pos.x + dx,
            y: bounds.pos.y + 1,
            z: bounds.pos.z + dz,
        };
        self.set_block(source, PORTAL_NETHER, 2 | axis);
        self.set_portal_color(source, color.unwrap_or(PURPLE));
        true
    }

    /// `BlockLogicPortal.setColor`: recolour the whole portal, or remove a
    /// portal block that no longer has a complete frame.
    pub fn set_portal_color(&mut self, tile: BlockPos, color: u8) {
        let Some(bounds) = self.portal_dims(tile, false, true) else {
            self.set_block(tile, AIR, 0);
            return;
        };
        for q in bounds.interior() {
            let meta = self.meta(q) & 0x0f;
            self.set_block(q, self.block(q), meta | (color << 4) | 8);
        }
    }

    /// `BlockLogicPortal.onNeighborChanged`. Java's `setBlockTypeNotify`
    /// recursion removes every connected portal block in the same update, so
    /// follow the removal through neighbouring portal blocks here.
    pub(crate) fn portal_neighbor_changed(&mut self, tile: BlockPos) {
        let mut queue = vec![tile];
        while let Some(p) = queue.pop() {
            if self.block(p) != PORTAL_NETHER || self.portal_dims(p, false, true).is_some() {
                continue;
            }
            self.set_block(p, AIR, 0);
            queue.extend(crate::Direction::ALL.map(|d| p.offset(d)));
        }
    }

    /// `PortalHandler.attemptToTeleportToClosestPortal`: the nearest portal of
    /// `color` within 128 blocks horizontally of `(x, z)` in resident or saved
    /// chunks, refined by 3D distance to `scaled_y` among its 3x3 neighbours.
    /// Returns the arrival feet position.
    pub(crate) fn find_portal_exit(
        &mut self,
        x: f64,
        z: f64,
        scaled_y: f64,
        color: Option<u8>,
    ) -> std::io::Result<Option<DVec3>> {
        const RADIUS: i32 = 128;
        let (min_y, max_y) = self.generator.world_type.portal_y_bounds();
        let (bx, bz) = (x.floor() as i32, z.floor() as i32);
        let (min_x, max_x, min_z, max_z) = (bx - RADIUS, bx + RADIUS, bz - RADIUS, bz + RADIUS);
        let chunks: Vec<ChunkPos> = ((min_x >> 4)..=(max_x >> 4))
            .flat_map(|cx| ((min_z >> 4)..=(max_z >> 4)).map(move |cz| ChunkPos { x: cx, z: cz }))
            .collect();
        let present = self.load_existing_chunks(chunks)?;
        let color_ok =
            |w: &World, q: BlockPos| color.is_none_or(|c| color_from_meta(w.meta(q)) == c);
        let mut best_xz = -1.0f64;
        let mut closest = (0, 0);
        for cp in present {
            let Some(read) = self.chunk_reader(cp) else {
                continue;
            };
            let (x0, z0) = (cp.x * 16, cp.z * 16);
            for wx in min_x.max(x0)..=max_x.min(x0 + 15) {
                let ex = f64::from(wx) + 0.5 - x;
                for wz in min_z.max(z0)..=max_z.min(z0 + 15) {
                    let ez = f64::from(wz) + 0.5 - z;
                    let (lx, lz) = (wx - x0, wz - z0);
                    let mut y = max_y - 1;
                    while y >= min_y {
                        if read(lx, y, lz) == PORTAL_NETHER
                            && color_ok(self, BlockPos { x: wx, y, z: wz })
                        {
                            while y > 0 && read(lx, y - 1, lz) == PORTAL_NETHER {
                                y -= 1;
                            }
                            let d = ex * ex + ez * ez;
                            if best_xz < 0.0 || d < best_xz {
                                best_xz = d;
                                closest = (wx, wz);
                            }
                        }
                        y -= 1;
                    }
                }
            }
        }
        if best_xz < 0.0 {
            return Ok(None);
        }
        let mut best = -1.0f64;
        let mut found = BlockPos::default();
        for wx in closest.0 - 1..=closest.0 + 1 {
            let ex = f64::from(wx) + 0.5 - x;
            for wz in closest.1 - 1..=closest.1 + 1 {
                let ez = f64::from(wz) + 0.5 - z;
                let mut y = max_y - 1;
                while y >= min_y {
                    let q = BlockPos { x: wx, y, z: wz };
                    if self.block(q) == PORTAL_NETHER && color_ok(self, q) {
                        while self.block(BlockPos { y: y - 1, ..q }) == PORTAL_NETHER {
                            y -= 1;
                        }
                        let ey = f64::from(y) + 0.5 - scaled_y;
                        let d = ex * ex + ey * ey + ez * ez;
                        if best < 0.0 || d < best {
                            best = d;
                            found = BlockPos { x: wx, y, z: wz };
                        }
                    }
                    y -= 1;
                }
            }
        }
        if best < 0.0 {
            return Ok(None);
        }
        let mut arrival = DVec3::new(
            f64::from(found.x) + 0.5,
            f64::from(found.y) + 0.5,
            f64::from(found.z) + 0.5,
        );
        let portal = |dx: i32, dz: i32| {
            self.block(BlockPos {
                x: found.x + dx,
                z: found.z + dz,
                ..found
            }) == PORTAL_NETHER
        };
        if portal(-1, 0) {
            arrival.x -= 0.5;
        }
        if portal(1, 0) {
            arrival.x += 0.5;
        }
        if portal(0, -1) {
            arrival.z -= 0.5;
        }
        if portal(0, 1) {
            arrival.z += 0.5;
        }
        Ok(Some(arrival))
    }

    /// `PortalHandler.generatePortal`. `orientation` is Java's unseeded
    /// `rand.nextInt(4)`; `material_solid` is `Material.isSolid`.
    pub(crate) fn generate_portal(
        &mut self,
        x: f64,
        z: f64,
        scaled_y: f64,
        color: Option<u8>,
        orientation: i32,
        material_solid: impl Fn(u16) -> bool,
    ) -> std::io::Result<()> {
        const RADIUS: i32 = 16;
        let (min_y, max_y) = self.generator.world_type.portal_y_bounds();
        let (bx, by, bz) = (x.floor() as i32, scaled_y.floor() as i32, z.floor() as i32);
        // Java's World.getBlock loads or generates every chunk the search touches.
        let reach = RADIUS + 3;
        self.ensure_chunks(((bx - reach) >> 4..=(bx + reach) >> 4).flat_map(|cx| {
            ((bz - reach) >> 4..=(bz + reach) >> 4).map(move |cz| ChunkPos { x: cx, z: cz })
        }))?;
        let air = |w: &World, x: i32, y: i32, z: i32| w.block(BlockPos { x, y, z }) == AIR;
        let solid =
            |w: &World, x: i32, y: i32, z: i32| material_solid(w.block(BlockPos { x, y, z }));
        let mut best = -1.0f64;
        let (mut px, mut py, mut pz) = (bx, by, bz);
        let mut k1 = 0;
        for dx in bx - RADIUS..=bx + RADIUS {
            let ex = f64::from(dx) + 0.5 - x;
            for dz in bz - RADIUS..=bz + RADIUS {
                let ez = f64::from(dz) + 0.5 - z;
                let mut dy = max_y - 1;
                'column: while dy >= min_y {
                    if air(self, dx, dy, dz) {
                        while dy > 0 && air(self, dx, dy - 1, dz) {
                            dy -= 1;
                        }
                        for k5 in orientation..orientation + 4 {
                            let (mut fx, mut fz) = (k5 % 2, 1 - k5 % 2);
                            if k5 % 4 >= 2 {
                                fx = -fx;
                                fz = -fz;
                            }
                            for j9 in 0..3 {
                                for o in 0..4 {
                                    for yo in -1..4 {
                                        let lx = dx + (o - 1) * fx + j9 * fz;
                                        let ly = dy + yo;
                                        let lz = dz + (o - 1) * fz - j9 * fx;
                                        if (yo < 0 && !solid(self, lx, ly, lz))
                                            || (yo >= 0 && !air(self, lx, ly, lz))
                                        {
                                            dy -= 1;
                                            continue 'column;
                                        }
                                    }
                                }
                            }
                            let ey = f64::from(dy) + 0.5 - scaled_y;
                            let d = ex * ex + ey * ey + ez * ez;
                            if best < 0.0 || d < best {
                                best = d;
                                (px, py, pz) = (dx, dy, dz);
                                k1 = k5 % 4;
                            }
                        }
                    }
                    dy -= 1;
                }
            }
        }
        if best < 0.0 {
            for dx in bx - RADIUS..=bx + RADIUS {
                let ex = f64::from(dx) + 0.5 - x;
                for dz in bz - RADIUS..=bz + RADIUS {
                    let ez = f64::from(dz) + 0.5 - z;
                    let mut dy = max_y - 1;
                    'column: while dy >= min_y {
                        if air(self, dx, dy, dz) {
                            while air(self, dx, dy - 1, dz) && dy > 0 {
                                dy -= 1;
                            }
                            for l5 in orientation..orientation + 2 {
                                let (i7, j8) = (l5 % 2, 1 - l5 % 2);
                                for k9 in 0..4 {
                                    for yo in -1..4 {
                                        let lx = dx + (k9 - 1) * i7;
                                        let ly = dy + yo;
                                        let lz = dz + (k9 - 1) * j8;
                                        if (yo < 0 && !solid(self, lx, ly, lz))
                                            || (yo >= 0 && !air(self, lx, ly, lz))
                                        {
                                            dy -= 1;
                                            continue 'column;
                                        }
                                    }
                                }
                                let ey = f64::from(dy) + 0.5 - scaled_y;
                                let d = ex * ex + ey * ey + ez * ez;
                                if best < 0.0 || d < best {
                                    best = d;
                                    (px, py, pz) = (dx, dy, dz);
                                    k1 = l5 % 2;
                                }
                            }
                        }
                        dy -= 1;
                    }
                }
            }
        }
        let (mut fx, mut fz) = (k1 % 2, 1 - k1 % 2);
        if k1 % 4 >= 2 {
            fx = -fx;
            fz = -fz;
        }
        if best < 0.0 {
            // No site: clear a 3x2x4 room on an obsidian floor.
            for i5 in -1..=1 {
                for i6 in 1..3 {
                    for j7 in -1..3 {
                        let q = BlockPos {
                            x: px + (i6 - 1) * fx + i5 * fz,
                            y: py + j7,
                            z: pz + (i6 - 1) * fz - i5 * fx,
                        };
                        self.set_block(q, if j7 < 0 { OBSIDIAN } else { AIR }, 0);
                    }
                }
            }
        }
        for _ in 0..4 {
            for o in 0..4 {
                for yo in -1..4 {
                    let q = BlockPos {
                        x: px + (o - 1) * fx,
                        y: py + yo,
                        z: pz + (o - 1) * fz,
                    };
                    let border = o == 0 || o == 3 || yo == -1 || yo == 3;
                    self.set_block(q, if border { OBSIDIAN } else { AIR }, 0);
                }
            }
            self.try_create_portal(
                BlockPos {
                    x: px,
                    y: py,
                    z: pz,
                },
                color,
            );
        }
        Ok(())
    }
}
