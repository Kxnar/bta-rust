//! Ground paths through loaded voxels. A step can climb one block or descend
//! onto a lower floor without passing through a solid ceiling.
use crate::{BlockPos, Direction, World};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};
pub(crate) fn ground_path(
    world: &World,
    from: BlockPos,
    to: BlockPos,
    max_distance: u16,
) -> Vec<BlockPos> {
    let distance =
        |p: BlockPos, q: BlockPos| p.x.abs_diff(q.x) + p.y.abs_diff(q.y) + p.z.abs_diff(q.z);
    let passable = |p| world.contains(p) && !world.blocks.is_collidable(world.block(p));
    let fits = |p: BlockPos| passable(p) && passable(p.offset(Direction::Up));
    let mut frontier = BinaryHeap::from([Reverse((distance(from, to), 0, from))]);
    let mut costs = BTreeMap::from([(from, 0u32)]);
    let mut parents = BTreeMap::new();
    let mut closest = from;
    while let Some(Reverse((_, cost, p))) = frontier.pop() {
        if cost != costs[&p] {
            continue;
        }
        if distance(p, to) < distance(closest, to) {
            closest = p;
        }
        if p == to {
            break;
        }
        if cost >= u32::from(max_distance) {
            continue;
        }
        for d in Direction::HORIZONTAL {
            let mut q = p.offset(d);
            if !fits(q) {
                if !passable(p.offset(Direction::Up).offset(Direction::Up)) {
                    continue;
                }
                q = q.offset(Direction::Up);
                if !fits(q) {
                    continue;
                }
            }
            let mut drop = 0;
            while drop < 4 && passable(q.offset(Direction::Down)) {
                q = q.offset(Direction::Down);
                drop += 1;
            }
            if drop == 4
                || !world
                    .blocks
                    .is_solid(world.block(q.offset(Direction::Down)))
            {
                continue;
            }
            let next = cost + distance(p, q);
            if next <= u32::from(max_distance) && next < costs.get(&q).copied().unwrap_or(u32::MAX)
            {
                costs.insert(q, next);
                parents.insert(q, p);
                frontier.push(Reverse((next + distance(q, to), next, q)));
            }
        }
    }
    let mut result = Vec::new();
    while closest != from {
        result.push(closest);
        closest = parents[&closest];
    }
    result.reverse();
    result
}
