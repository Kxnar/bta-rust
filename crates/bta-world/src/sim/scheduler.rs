//! `World.tickNextTickList`: one queue of scheduled block updates.
//!
//! Java orders entries by deadline and then by creation order
//! (`NextTickListEntry.compareTo`), keeps one entry per position and block
//! (`NextTickListEntry.equals`) and runs at most 1,000 entries per tick
//! (`World.tickPendingTicks`). The queue is not saved: BTA 8.0.1 writes an
//! empty `TicksList` and reads none back.
use crate::BlockPos;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;

/// `World.tickPendingTicks` handles at most this many entries per tick.
pub(super) const MAX_TICKS_PER_STEP: usize = 1000;

#[derive(Default)]
pub(super) struct TickQueue {
    order: BTreeMap<(u64, u64), (BlockPos, u16)>,
    entries: FxHashMap<(BlockPos, u16), (u64, u64)>,
    next_id: u64,
}

impl TickQueue {
    /// Add an entry unless one for the same position and block is queued.
    pub(super) fn schedule(&mut self, pos: BlockPos, id: u16, deadline: u64) -> bool {
        if self.entries.contains_key(&(pos, id)) {
            return false;
        }
        let key = (deadline, self.next_id);
        self.next_id += 1;
        self.entries.insert((pos, id), key);
        self.order.insert(key, (pos, id));
        true
    }
    pub(super) fn contains(&self, pos: BlockPos, id: u16) -> bool {
        self.entries.contains_key(&(pos, id))
    }
    pub(super) fn len(&self) -> usize {
        self.order.len()
    }
    /// Remove the earliest entry if its deadline has passed.
    pub(super) fn pop_due(&mut self, now: u64) -> Option<(BlockPos, u16)> {
        let entry = self.order.first_entry()?;
        if entry.key().0 > now {
            return None;
        }
        let value = entry.remove();
        self.entries.remove(&value);
        Some(value)
    }
    pub(super) fn clear(&mut self) {
        self.order.clear();
        self.entries.clear();
    }
    #[cfg(test)]
    pub(super) fn deadline(&self, pos: BlockPos, id: u16) -> Option<u64> {
        self.entries.get(&(pos, id)).map(|k| k.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(x: i32) -> BlockPos {
        BlockPos { x, y: 0, z: 0 }
    }
    // SCHED-02: equal deadlines run in insertion order, not coordinate order.
    #[test]
    fn same_deadline_runs_in_insertion_order_and_dedupes() {
        let mut q = TickQueue::default();
        assert!(q.schedule(p(5), 1, 10));
        assert!(q.schedule(p(1), 1, 10));
        assert!(q.schedule(p(3), 1, 9));
        assert!(!q.schedule(p(5), 1, 2));
        assert!(q.schedule(p(5), 2, 10));
        assert_eq!(q.pop_due(8), None);
        let order: Vec<_> = std::iter::from_fn(|| q.pop_due(10)).collect();
        assert_eq!(order, [(p(3), 1), (p(5), 1), (p(1), 1), (p(5), 2)]);
        assert!(!q.contains(p(5), 1));
        assert_eq!(q.len(), 0);
    }
}
