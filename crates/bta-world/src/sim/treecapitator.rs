use super::*;
use std::collections::HashSet;

fn is_log(id: u16) -> bool {
    matches!(id, 280..=287 | LOG_SCORCHED)
}

fn is_leaf(id: u16) -> bool {
    (290..=300).contains(&id)
}

/// Java ChunkPosition's hash with the unsigned spread used by HashMap.
fn position_hash(pos: BlockPos) -> usize {
    let raw = pos
        .x
        .wrapping_mul(31)
        .wrapping_add(pos.y)
        .wrapping_mul(31)
        .wrapping_add(pos.z) as u32;
    (raw ^ (raw >> 16)) as usize
}

#[derive(Default)]
struct FrontierOrder {
    capacity: usize,
}

impl FrontierOrder {
    fn sort(&mut self, frontier: &mut [BlockPos]) -> Option<()> {
        self.capacity = self.capacity.max(16);
        let mut counts = vec![0; self.capacity];
        for (index, pos) in frontier.iter().enumerate() {
            let bucket = position_hash(*pos) & (self.capacity - 1);
            let collision = counts[bucket] >= 8;
            counts[bucket] += 1;
            if collision && self.capacity >= 64 {
                // Java tree buckets use JVM object identity to order identical
                // hashes. Ordinary buckets have a reproducible linked order.
                return None;
            }
            if collision || index + 1 > self.capacity * 3 / 4 {
                self.capacity *= 2;
                counts.resize(self.capacity, 0);
                counts.fill(0);
                for inserted in &frontier[..=index] {
                    counts[position_hash(*inserted) & (self.capacity - 1)] += 1;
                }
            }
        }
        frontier.sort_by_key(|pos| position_hash(*pos) & (self.capacity - 1));
        Some(())
    }
}

fn gather(
    starting: &[BlockPos],
    min_y: i32,
    range: usize,
    min_dy: i32,
    order: &mut FrontierOrder,
    mut accepts: impl FnMut(BlockPos) -> bool,
) -> Option<Vec<BlockPos>> {
    let mut frontier = starting.to_vec();
    let mut found = Vec::new();
    let mut visited: HashSet<_> = starting.iter().copied().collect();
    let mut next = Vec::new();
    for _ in 0..range {
        for &from in &frontier {
            for dx in -1..=1 {
                for dy in min_dy..=1 {
                    for dz in -1..=1 {
                        let pos = BlockPos {
                            x: from.x + dx,
                            y: from.y + dy,
                            z: from.z + dz,
                        };
                        if pos.y >= min_y && !visited.contains(&pos) && accepts(pos) {
                            visited.insert(pos);
                            next.push(pos);
                        }
                    }
                }
            }
        }
        if next.is_empty() {
            break;
        }
        order.sort(&mut next)?;
        found.extend_from_slice(&next);
        std::mem::swap(&mut frontier, &mut next);
        next.clear();
    }
    Some(found)
}

fn leaf_has_log(world: &World, pos: BlockPos) -> bool {
    let mut visited = HashSet::from([pos]);
    let mut frontier = vec![pos];
    let mut next = Vec::new();
    for _ in 0..4 {
        for &from in &frontier {
            for side in Direction::ALL {
                let pos = from.offset(side);
                let id = world.block(pos);
                if is_log(id) {
                    return true;
                }
                if is_leaf(id) && visited.insert(pos) {
                    next.push(pos);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        std::mem::swap(&mut frontier, &mut next);
        next.clear();
    }
    false
}

impl Sim {
    pub(super) fn chop_tree(&mut self, p: BlockPos, id: u16, events: &mut Vec<SimEvent>) -> bool {
        if !is_log(id) || self.player.crouched || !self.rule("treecapitator") {
            return false;
        }
        let Some(axe) = self.inventory.held() else {
            return false;
        };
        if !matches!(
            axe.id,
            TOOL_AXE_WOOD
                | TOOL_AXE_STONE
                | TOOL_AXE_GOLD
                | TOOL_AXE_IRON
                | TOOL_AXE_DIAMOND
                | TOOL_AXE_STEEL
        ) || self.item_max_damage(axe.id) <= 0
        {
            return false;
        }

        let mut order = FrontierOrder::default();
        let Some(logs) = gather(&[p], p.y, 256, 0, &mut order, |pos| {
            self.world.block(pos) == id
        }) else {
            return false;
        };
        let mut chopped = Vec::new();
        let mut items = Vec::new();
        let log = ItemStack::new(block_item(&self.registry, id), 1);
        for pos in logs.into_iter().rev().chain([p]).take(64) {
            if self.world.set_block(pos, AIR, 0) {
                chopped.push(pos);
                self.tree_drop(&mut items, pos, log);
                self.particle(
                    ParticleKind::BlockBreak { block: id, meta: 0 },
                    effects::center(pos),
                );
                events.push(SimEvent::BlockBroken { pos, id });
                self.damage_held(1);
                if self.inventory.held().is_none() {
                    break;
                }
            }
        }

        // The helper reuses the previous connectivity result when chunks are missing.
        let mut supported = true;
        if let Some(leaves) = gather(&chopped, p.y, 8, -1, &mut order, |pos| {
            if !is_leaf(self.world.block(pos)) || self.world.meta(pos) & 1 != 0 {
                return false;
            }
            if blocks::chunks_loaded_around(&self.world, pos, 5) {
                supported = leaf_has_log(&self.world, pos);
            }
            !supported
        }) {
            for pos in leaves {
                if !self.player.creative() {
                    for stack in inventory::world_break_drops(
                        &self.registry,
                        self.world.block(pos),
                        self.world.meta(pos),
                        &mut self.drop_rng,
                    )
                    .into_iter()
                    .flatten()
                    {
                        self.tree_drop(&mut items, pos, stack);
                    }
                }
                self.world.set_block(pos, AIR, 0);
            }
        }
        let drop_pos = chopped.last().copied().unwrap_or(p);
        for (mut stack, mut count) in items {
            let limit = u32::from(stack.max_stack_size(&self.registry));
            while count != 0 {
                stack.count = count.min(limit) as u16;
                self.drop_mined_item(drop_pos, stack);
                count -= u32::from(stack.count);
            }
        }
        true
    }

    fn tree_drop(
        &mut self,
        items: &mut Vec<(ItemStack, u32)>,
        pos: BlockPos,
        mut stack: ItemStack,
    ) {
        if self.player.creative() {
            return;
        }
        if self.item_clumping {
            if let Some((_, count)) = items
                .iter_mut()
                .find(|(item, _)| item.id == stack.id && item.meta == stack.meta)
            {
                *count += u32::from(stack.count);
            } else {
                items.push((stack, u32::from(stack.count)));
            }
        } else {
            let count = stack.count;
            stack.count = 1;
            for _ in 0..count {
                self.drop_mined_item(pos, stack);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // MINE-06: unlike logs, disconnected leaves can be reached downhill.
    #[test]
    fn treecapitator_traversal_and_axe_break_order() {
        {
            let mut sim = Sim::new(World::new(887, WorldType::Empty)).unwrap();
            sim.execute_command("/gamerule treecapitator true");
            let base = BlockPos { x: 8, y: 11, z: 8 };
            let leaf = |dx| BlockPos {
                x: base.x + dx,
                y: base.y + 3 - dx,
                z: base.z,
            };
            for dy in 0..=2 {
                sim.world.set_block(
                    BlockPos {
                        y: base.y + dy,
                        ..base
                    },
                    LOG_OAK,
                    0,
                );
            }
            for dx in 1..=4 {
                sim.world.set_block(leaf(dx), 290, 0);
            }
            sim.inventory.slots[0] = Some(ItemStack::new(TOOL_AXE_WOOD, 1));
            assert!(sim.chop_tree(base, LOG_OAK, &mut Vec::new()));
            assert_eq!(sim.inventory.held().unwrap().meta, 3);
            for dx in 1..=3 {
                assert_eq!(sim.world.block(leaf(dx)), AIR);
            }
            assert_eq!(sim.world.block(leaf(4)), 290);
        }
        {
            let mut sim = Sim::new(World::new(887, WorldType::Empty)).unwrap();
            sim.execute_command("/gamerule treecapitator true");
            let base = BlockPos { x: 8, y: 11, z: 8 };
            let upper = base.offset(Direction::Up);
            let branch = upper.offset(Direction::East);
            let farthest = branch.offset(Direction::East).offset(Direction::South);
            for pos in [base, upper, branch, farthest] {
                sim.world.set_block(pos, LOG_OAK, 4);
            }
            let mut axe = ItemStack::new(TOOL_AXE_WOOD, 1);
            axe.meta = 64;
            sim.inventory.slots[0] = Some(axe);
            let mut events = Vec::new();
            assert!(sim.chop_tree(base, LOG_OAK, &mut events));
            assert_eq!(
                events,
                [SimEvent::BlockBroken {
                    pos: farthest,
                    id: LOG_OAK
                }]
            );
            assert_eq!(sim.world.block(farthest), AIR);
            assert_eq!(sim.world.block(base), LOG_OAK);
            assert!(sim.inventory.held().is_none());
        }
    }
}
