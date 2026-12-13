//! Singleplayer CommandClone. The source scan is inclusive and ordered X, Y, Z.
use super::Sim;
use crate::{BlockPos, World, world::CommandBlock};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneMode {
    Normal,
    Force,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneError {
    Inside,
    Source,
    Destination,
    Both,
}

fn horizontal_bounds(p: BlockPos) -> bool {
    (-32_000_000..=32_000_000).contains(&p.x) && (-32_000_000..=32_000_000).contains(&p.z)
}

impl Sim {
    /// ClientCommandSource creates a separate, initially unloaded WorldClient
    /// for each request for a dimension other than the current one.
    pub fn clone_blocks(
        &mut self,
        source_dimension: i32,
        [a, b]: [BlockPos; 2],
        destination_dimension: i32,
        dest: BlockPos,
        filter: Option<&CommandBlock>,
        mode: CloneMode,
    ) -> Result<i32, CloneError> {
        let [lx, ly, lz] = [a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)];
        let [hx, hy, hz] = [a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)];
        // JOML containsPoint excludes all six faces. Only the destination
        // origin is tested, so a partially overlapping box can still be copied.
        if mode == CloneMode::Normal
            && source_dimension == self.dimension
            && destination_dimension == self.dimension
            && lx < dest.x
            && dest.x < hx
            && ly < dest.y
            && dest.y < hy
            && lz < dest.z
            && dest.z < hz
        {
            return Err(CloneError::Inside);
        }
        let dest_loaded = destination_dimension == self.dimension
            && horizontal_bounds(dest)
            && self.world.contains(dest);
        let positions = || {
            (lx..=hx).flat_map(move |x| {
                (ly..=hy).flat_map(move |y| (lz..=hz).map(move |z| BlockPos { x, y, z }))
            })
        };
        // Preserve the snapshot for overlapping copies without allocating an
        // NBT compound per ordinary block or trusting the requested volume.
        let mut blocks = Vec::new();
        let mut tiles = BTreeMap::new();
        for pos in positions() {
            if source_dimension != self.dimension
                || !horizontal_bounds(pos)
                || !self.world.contains(pos)
            {
                return Err(if dest_loaded {
                    CloneError::Source
                } else {
                    CloneError::Both
                });
            }
            let data = self.world.command_tile_data(pos);
            if !data.is_empty() {
                tiles.insert(blocks.len(), data);
            }
            blocks.push((self.world.block(pos), self.world.meta(pos)));
            // Java clears *every* visited source cell in move mode, even if
            // a later cell fails validation or the filter rejects the target.
            if mode == CloneMode::Move {
                self.world.set_block(pos, 0, 0);
            }
        }
        if !dest_loaded {
            return Err(CloneError::Destination);
        }
        let mut changed = 0_i32;
        for (i, (pos, (id, meta))) in positions().zip(blocks).enumerate() {
            let target = BlockPos {
                x: dest.x + (pos.x - lx),
                y: dest.y + (pos.y - ly),
                z: dest.z + (pos.z - lz),
            };
            // Only the origin must already be loaded. getTileEntity accesses
            // adjacent chunks when the translated region crosses a boundary.
            let valid = horizontal_bounds(target) && (0..256).contains(&target.y);
            if valid && !self.world.contains(target) {
                self.world
                    .ensure_chunk(target.chunk())
                    .map_err(|_| CloneError::Destination)?;
            }
            let (old_id, old_meta) = if valid {
                (self.world.block(target), self.world.meta(target))
            } else {
                (0, 0)
            };
            if let Some(filter) = filter
                && (!filter.matches_state(old_id, old_meta)
                    || !filter.data.is_empty()
                        && !World::command_tiles_equal(
                            &self.world.command_tile_data(target),
                            &filter.data,
                        ))
            {
                continue;
            }
            // Tile-only changes are written but never counted.
            if (old_id, old_meta) != (id, meta) {
                changed = changed.wrapping_add(1);
            }
            if valid {
                self.world.set_command_block(
                    target,
                    id,
                    meta,
                    tiles.remove(&i).unwrap_or_default(),
                );
            }
        }
        Ok(changed)
    }
}
