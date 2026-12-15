//! Nether portals: `BlockLogicPortal` frame/colour rules and `PortalHandler`
//! destination search and generation.

use crate::{
    BlockPos, ChunkPos, World, WorldType,
    ids::{AIR, BEDROCK, FIRE, GLOWSTONE, OBSIDIAN, PORTAL_DRIFT, PORTAL_NETHER},
};
use bta_core::{
    chunk::{ChunkData, ChunkSection},
    nbt::NbtTag,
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
        self.find_portal_exit_inner(x, z, scaled_y, color, true)
    }

    /// Resident-only variant of [`Self::find_portal_exit`], used right after
    /// [`Self::generate_portal`] when a preceding full search already proved no
    /// non-resident chunk contains a matching portal.
    pub(crate) fn find_portal_exit_resident(
        &mut self,
        x: f64,
        z: f64,
        scaled_y: f64,
        color: Option<u8>,
    ) -> std::io::Result<Option<DVec3>> {
        self.find_portal_exit_inner(x, z, scaled_y, color, false)
    }

    fn find_portal_exit_inner(
        &mut self,
        x: f64,
        z: f64,
        scaled_y: f64,
        color: Option<u8>,
        search_storage: bool,
    ) -> std::io::Result<Option<DVec3>> {
        const RADIUS: i32 = 128;
        let (min_y, max_y) = self.generator.world_type.portal_y_bounds();
        let (bx, bz) = (x.floor() as i32, z.floor() as i32);
        let (min_x, max_x, min_z, max_z) = (bx - RADIUS, bx + RADIUS, bz - RADIUS, bz + RADIUS);
        let bounds = PortalSearchBounds {
            min_x,
            max_x,
            min_z,
            max_z,
            min_y,
            max_y,
            x,
            z,
            color,
        };

        let mut resident = Vec::new();
        let mut non_resident = Vec::new();
        for cx in (min_x >> 4)..=(max_x >> 4) {
            for cz in (min_z >> 4)..=(max_z >> 4) {
                let cp = ChunkPos { x: cx, z: cz };
                let min_d_sq = chunk_min_dist_sq(cp, &bounds);
                if self.has_chunk(cp) {
                    resident.push((cp, min_d_sq));
                } else if search_storage {
                    non_resident.push((cp, min_d_sq));
                }
            }
        }
        resident.sort_unstable_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then_with(|| (a.0.x, a.0.z).cmp(&(b.0.x, b.0.z)))
        });

        let mut best: Option<PortalHit> = None;
        for (cp, min_d_sq) in resident {
            if !chunk_can_beat(min_d_sq, cp, best) {
                break;
            }
            if let Some(chunk) = self.loaded_chunk(cp)
                && let Some(hit) = scan_sections_for_portal(
                    cp,
                    std::array::from_fn(|sy| chunk.section(sy)),
                    &bounds,
                    best,
                )
            {
                best = Some(hit);
            }
        }

        if search_storage
            && !non_resident.is_empty()
            && let Some(storage) = self.storage.as_ref()
        {
            non_resident.retain(|&(cp, min_d_sq)| chunk_can_beat(min_d_sq, cp, best));
            if !non_resident.is_empty() {
                use std::sync::atomic::{AtomicU64, Ordering};
                let query: Vec<ChunkPos> = non_resident.iter().map(|&(cp, _)| cp).collect();
                let (scanner, existing) = storage.open_chunk_scanner(&query)?;
                let mut candidates: Vec<(ChunkPos, f64)> = non_resident
                    .into_iter()
                    .filter(|(cp, _)| existing.contains(cp))
                    .collect();
                candidates.sort_unstable_by(|a, b| {
                    a.1.total_cmp(&b.1)
                        .then_with(|| (a.0.x, a.0.z).cmp(&(b.0.x, b.0.z)))
                });

                let best_d_sq_bits =
                    AtomicU64::new(best.map_or(f64::INFINITY, |h| h.d_sq).to_bits());
                // Expand in distance-ordered waves reusing the scanner's open
                // RegionFile pool and pruning distant chunks atomically as soon
                // as any closer portal is found.
                let mut offset = 0;
                let mut wave_size = 16usize;
                while offset < candidates.len() {
                    let mut wave = Vec::with_capacity(wave_size.min(candidates.len() - offset));
                    while offset < candidates.len() && wave.len() < wave_size {
                        let (cp, min_d_sq) = candidates[offset];
                        if !chunk_can_beat(min_d_sq, cp, best) {
                            offset = candidates.len();
                            break;
                        }
                        wave.push((cp, min_d_sq));
                        offset += 1;
                    }
                    if wave.is_empty() {
                        break;
                    }
                    let hits = scanner.scan_wave(
                        &wave,
                        &best_d_sq_bits,
                        |hit: &Option<PortalHit>| hit.map(|h| h.d_sq),
                        |cp, data| {
                            scan_sections_for_portal(
                                cp,
                                data.sections.each_ref().map(|s| s.as_deref()),
                                &bounds,
                                None,
                            )
                        },
                        |cp, tag| scan_chunk_nbt_for_portal(cp, tag, &bounds),
                    )?;
                    for hit in hits.into_iter().flatten() {
                        if is_better_hit(hit, best) {
                            best = Some(hit);
                            best_d_sq_bits.fetch_min(hit.d_sq.to_bits(), Ordering::Relaxed);
                        }
                    }
                    wave_size = (wave_size * 2).min(64);
                }
            }
        }

        let Some(closest_hit) = best else {
            return Ok(None);
        };
        let closest = (closest_hit.wx, closest_hit.wz);
        // Load only the 1..=4 chunks overlapping Pass 2's 3x3 column refinement
        // and the arrival centering neighbors.
        let refine_chunks = ((closest.0 - 2) >> 4..=(closest.0 + 2) >> 4).flat_map(|cx| {
            ((closest.1 - 2) >> 4..=(closest.1 + 2) >> 4).map(move |cz| ChunkPos { x: cx, z: cz })
        });
        self.load_existing_chunks(refine_chunks)?;

        let color_ok =
            |w: &World, q: BlockPos| color.is_none_or(|c| color_from_meta(w.meta(q)) == c);
        let mut best_3d = -1.0f64;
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
                        if best_3d < 0.0 || d < best_3d {
                            best_3d = d;
                            found = BlockPos { x: wx, y, z: wz };
                        }
                    }
                    y -= 1;
                }
            }
        }
        if best_3d < 0.0 {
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
        let (cx_min, cx_max) = ((bx - reach) >> 4, (bx + reach) >> 4);
        let (cz_min, cz_max) = ((bz - reach) >> 4, (bz + reach) >> 4);
        self.ensure_chunks(
            (cx_min..=cx_max)
                .flat_map(|cx| (cz_min..=cz_max).map(move |cz| ChunkPos { x: cx, z: cz })),
        )?;
        let (best, px, py, pz, k1) = {
            let nz = (cz_max - cz_min + 1) as usize;
            let mut grid = Vec::with_capacity(((cx_max - cx_min + 1) as usize) * nz);
            for cx in cx_min..=cx_max {
                for cz in cz_min..=cz_max {
                    grid.push(self.loaded_chunk(ChunkPos { x: cx, z: cz }));
                }
            }
            let block = |x: i32, y: i32, z: i32| -> u16 {
                if !(0..256).contains(&y) {
                    return 0;
                }
                let cx = x >> 4;
                let cz = z >> 4;
                if cx < cx_min || cx > cx_max || cz < cz_min || cz > cz_max {
                    return self.block(BlockPos { x, y, z });
                }
                match grid[(cx - cx_min) as usize * nz + (cz - cz_min) as usize] {
                    Some(c) => {
                        c.get_block((x & 15) as usize, y as usize, (z & 15) as usize) & 0x3fff
                    }
                    None => 0,
                }
            };
            let air = |x: i32, y: i32, z: i32| block(x, y, z) == AIR;
            let solid = |x: i32, y: i32, z: i32| material_solid(block(x, y, z));
            let mut best = -1.0f64;
            let (mut px, mut py, mut pz) = (bx, by, bz);
            let mut k1 = 0;
            for dx in bx - RADIUS..=bx + RADIUS {
                let ex = f64::from(dx) + 0.5 - x;
                let ex2 = ex * ex;
                if best >= 0.0 && ex2 >= best {
                    continue;
                }
                for dz in bz - RADIUS..=bz + RADIUS {
                    let ez = f64::from(dz) + 0.5 - z;
                    let ez2 = ez * ez;
                    if best >= 0.0 && ex2 + ez2 >= best {
                        continue;
                    }
                    let mut dy = max_y - 1;
                    'column: while dy >= min_y {
                        if air(dx, dy, dz) {
                            while dy > 0 && air(dx, dy - 1, dz) {
                                dy -= 1;
                            }
                            let ey = f64::from(dy) + 0.5 - scaled_y;
                            let d = ex2 + ey * ey + ez2;
                            if best >= 0.0 && d >= best {
                                dy -= 1;
                                continue;
                            }
                            // Java's `label` jumps straight to `dy -= 1` on any check failure,
                            // and on success every later `k5` has the exact same `d`, so only
                            // `k5 = orientation` can ever update `best`.
                            let k5 = orientation;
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
                                        if (yo < 0 && !solid(lx, ly, lz))
                                            || (yo >= 0 && !air(lx, ly, lz))
                                        {
                                            dy -= 1;
                                            continue 'column;
                                        }
                                    }
                                }
                            }
                            best = d;
                            (px, py, pz) = (dx, dy, dz);
                            k1 = k5 % 4;
                        }
                        dy -= 1;
                    }
                }
            }
            if best < 0.0 {
                for dx in bx - RADIUS..=bx + RADIUS {
                    let ex = f64::from(dx) + 0.5 - x;
                    let ex2 = ex * ex;
                    if best >= 0.0 && ex2 >= best {
                        continue;
                    }
                    for dz in bz - RADIUS..=bz + RADIUS {
                        let ez = f64::from(dz) + 0.5 - z;
                        let ez2 = ez * ez;
                        if best >= 0.0 && ex2 + ez2 >= best {
                            continue;
                        }
                        let mut dy = max_y - 1;
                        'column: while dy >= min_y {
                            if air(dx, dy, dz) {
                                while air(dx, dy - 1, dz) && dy > 0 {
                                    dy -= 1;
                                }
                                let ey = f64::from(dy) + 0.5 - scaled_y;
                                let d = ex2 + ey * ey + ez2;
                                if best >= 0.0 && d >= best {
                                    dy -= 1;
                                    continue;
                                }
                                // Same Java label quirk as above: only `l5 = orientation` can win.
                                let l5 = orientation;
                                let (i7, j8) = (l5 % 2, 1 - l5 % 2);
                                for k9 in 0..4 {
                                    for yo in -1..4 {
                                        let lx = dx + (k9 - 1) * i7;
                                        let ly = dy + yo;
                                        let lz = dz + (k9 - 1) * j8;
                                        if (yo < 0 && !solid(lx, ly, lz))
                                            || (yo >= 0 && !air(lx, ly, lz))
                                        {
                                            dy -= 1;
                                            continue 'column;
                                        }
                                    }
                                }
                                best = d;
                                (px, py, pz) = (dx, dy, dz);
                                k1 = l5 % 2;
                            }
                            dy -= 1;
                        }
                    }
                }
            }
            (best, px, py, pz, k1)
        };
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
        // Java repeats this placement 4 times while `noNeighborUpdate` is toggled;
        // `World::set_block` does not run falling/fluid ticks synchronously, so a
        // single pass produces the exact same blocks, metadata, tiles and light.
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
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct PortalSearchBounds {
    min_x: i32,
    max_x: i32,
    min_z: i32,
    max_z: i32,
    min_y: i32,
    max_y: i32,
    x: f64,
    z: f64,
    color: Option<u8>,
}

#[derive(Clone, Copy, Debug)]
struct PortalHit {
    d_sq: f64,
    cx: i32,
    cz: i32,
    wx: i32,
    wz: i32,
}

#[inline]
fn is_better_hit(cand: PortalHit, best: Option<PortalHit>) -> bool {
    match best {
        None => true,
        Some(cur) => {
            cand.d_sq < cur.d_sq
                || (cand.d_sq == cur.d_sq
                    && (cand.cx, cand.cz, cand.wx, cand.wz) < (cur.cx, cur.cz, cur.wx, cur.wz))
        }
    }
}

#[inline]
fn chunk_can_beat(min_d_sq: f64, cp: ChunkPos, best: Option<PortalHit>) -> bool {
    match best {
        None => true,
        Some(cur) => {
            min_d_sq < cur.d_sq || (min_d_sq == cur.d_sq && (cp.x, cp.z) <= (cur.cx, cur.cz))
        }
    }
}

#[inline]
fn chunk_min_dist_sq(cp: ChunkPos, b: &PortalSearchBounds) -> f64 {
    let x0 = cp.x * 16;
    let z0 = cp.z * 16;
    let x_lo = f64::from(b.min_x.max(x0)) + 0.5;
    let x_hi = f64::from(b.max_x.min(x0 + 15)) + 0.5;
    let z_lo = f64::from(b.min_z.max(z0)) + 0.5;
    let z_hi = f64::from(b.max_z.min(z0 + 15)) + 0.5;
    let dx = if b.x < x_lo {
        x_lo - b.x
    } else if b.x > x_hi {
        b.x - x_hi
    } else {
        0.0
    };
    let dz = if b.z < z_lo {
        z_lo - b.z
    } else if b.z > z_hi {
        b.z - z_hi
    } else {
        0.0
    };
    dx * dx + dz * dz
}

fn scan_sections_for_portal(
    cp: ChunkPos,
    sections: [Option<&ChunkSection>; 16],
    b: &PortalSearchBounds,
    mut best: Option<PortalHit>,
) -> Option<PortalHit> {
    if b.min_y >= b.max_y || b.max_y <= 0 || b.min_y >= 256 {
        return None;
    }
    let sy_lo = (b.min_y.max(0) >> 4) as usize;
    let sy_hi = ((b.max_y - 1).min(255) >> 4) as usize;
    let mut has_portal = [false; 16];
    let mut any = false;
    for sy in sy_lo..=sy_hi {
        if let Some(sec) = sections[sy]
            && sec.blocks.iter().any(|&id| (id & 0x3fff) == PORTAL_NETHER)
        {
            has_portal[sy] = true;
            any = true;
        }
    }
    if !any {
        return None;
    }
    let mut chunk_best = None;
    let (x0, z0) = (cp.x * 16, cp.z * 16);
    for wx in b.min_x.max(x0)..=b.max_x.min(x0 + 15) {
        let ex = f64::from(wx) + 0.5 - b.x;
        let lx = (wx - x0) as usize;
        for wz in b.min_z.max(z0)..=b.max_z.min(z0 + 15) {
            let ez = f64::from(wz) + 0.5 - b.z;
            let cand = PortalHit {
                d_sq: ex * ex + ez * ez,
                cx: cp.x,
                cz: cp.z,
                wx,
                wz,
            };
            if !is_better_hit(cand, best) {
                continue;
            }
            let lz = (wz - z0) as usize;
            let mut matched = false;
            for sy in (sy_lo..=sy_hi).rev() {
                if !has_portal[sy] {
                    continue;
                }
                let sec = sections[sy].unwrap();
                let y_hi = ((sy as i32 * 16 + 15).min(b.max_y - 1) & 15) as usize;
                let y_lo = ((sy as i32 * 16).max(b.min_y) & 15) as usize;
                for ly in (y_lo..=y_hi).rev() {
                    if (sec.get_block(lx, ly, lz) & 0x3fff) == PORTAL_NETHER
                        && b.color
                            .is_none_or(|c| color_from_meta(sec.get_meta(lx, ly, lz)) == c)
                    {
                        matched = true;
                        break;
                    }
                }
                if matched {
                    break;
                }
            }
            if matched {
                best = Some(cand);
                chunk_best = Some(cand);
            }
        }
    }
    chunk_best
}

/// Scan a saved chunk NBT record directly for `PORTAL_NETHER` blocks without
/// constructing a full `ChunkData` or repairing climate/tiles/entities.
/// Matches `ChunkData::from_nbt` (SAVE-32/33/34) and falls back to it for
/// legacy dense chunks.
fn scan_chunk_nbt_for_portal(
    cp: ChunkPos,
    root: &NbtTag,
    b: &PortalSearchBounds,
) -> std::io::Result<Option<PortalHit>> {
    if b.min_y >= b.max_y || b.max_y <= 0 || b.min_y >= 256 {
        return Ok(None);
    }
    let level = root
        .get("Level")
        .filter(|v| v.as_compound().is_some())
        .ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "missing Level compound")
        })?;
    let version = level.get_int("Version").unwrap_or(-1);
    if !matches!(version, 2 | 3) {
        let data = ChunkData::from_nbt(root)?;
        return Ok(scan_sections_for_portal(
            cp,
            data.sections.each_ref().map(|s| s.as_deref()),
            b,
            None,
        ));
    }
    let sy_lo = (b.min_y.max(0) >> 4) as usize;
    let sy_hi = ((b.max_y - 1).min(255) >> 4) as usize;
    type NbtPortalSection<'a> = (&'a [i16], Option<&'a [u8]>);
    let mut seen = [false; 16];
    let mut portal_sections: [Option<NbtPortalSection<'_>>; 16] = [None; 16];
    let mut any = false;
    for section in level.get_list("Sections").unwrap_or_default() {
        if section.as_compound().is_none() {
            continue;
        }
        let y = section.get_int("yPos").unwrap_or(0);
        let Ok(sy) = usize::try_from(y) else { continue };
        if sy >= 16 || seen[sy] {
            continue;
        }
        // ChunkReaderVersion3.findSection takes the first section with matching yPos (SAVE-33).
        seen[sy] = true;
        if sy < sy_lo || sy > sy_hi {
            continue;
        }
        let Some(blocks) = section.get_short_array("Blocks") else {
            continue;
        };
        if blocks.len() < 4096 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "truncated chunk array",
            ));
        }
        if blocks[..4096]
            .iter()
            .any(|&id| (id as u16 & 0x3fff) == PORTAL_NETHER)
        {
            let data = section.get_byte_array("Data").filter(|d| d.len() == 4096);
            portal_sections[sy] = Some((&blocks[..4096], data));
            any = true;
        }
    }
    if !any {
        return Ok(None);
    }
    let mut best = None;
    let (x0, z0) = (cp.x * 16, cp.z * 16);
    for wx in b.min_x.max(x0)..=b.max_x.min(x0 + 15) {
        let ex = f64::from(wx) + 0.5 - b.x;
        let lx = (wx - x0) as usize;
        for wz in b.min_z.max(z0)..=b.max_z.min(z0 + 15) {
            let ez = f64::from(wz) + 0.5 - b.z;
            let cand = PortalHit {
                d_sq: ex * ex + ez * ez,
                cx: cp.x,
                cz: cp.z,
                wx,
                wz,
            };
            if !is_better_hit(cand, best) {
                continue;
            }
            let lz = (wz - z0) as usize;
            let xz = lx + 16 * lz;
            let mut matched = false;
            for sy in (sy_lo..=sy_hi).rev() {
                let Some((blocks, data)) = portal_sections[sy] else {
                    continue;
                };
                let y_hi = ((sy as i32 * 16 + 15).min(b.max_y - 1) & 15) as usize;
                let y_lo = ((sy as i32 * 16).max(b.min_y) & 15) as usize;
                for ly in (y_lo..=y_hi).rev() {
                    let idx = xz + 256 * ly;
                    if (blocks[idx] as u16 & 0x3fff) == PORTAL_NETHER {
                        let meta = data.map_or(0, |d| d[idx]);
                        if b.color.is_none_or(|c| color_from_meta(meta) == c) {
                            matched = true;
                            break;
                        }
                    }
                }
                if matched {
                    break;
                }
            }
            if matched {
                best = Some(cand);
            }
        }
    }
    Ok(best)
}
