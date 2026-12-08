//! GUI views of the simulation's machine and sign tile entities.
//!
//! Blast furnaces, trommels and dispensers live in the world's native tile-entity NBT
//! and tick inside `Sim::step`. [`machine`] reads one as a GUI-friendly [`Machine`],
//! [`set_machine_slot`] writes a slot back, and [`sign`]/[`set_sign`] go through
//! `Sim::set_sign_lines`.

use bta_world::{
    BlockPos, ItemStack, Sim,
    containers::Container,
    machines::{BlastFurnace, Trommel},
};

pub(crate) const DISPENSER: u16 = 560;
pub(crate) const BLAST_FURNACE_IDLE: u16 = 662;
const BLAST_FURNACE_ACTIVE: u16 = 663;
pub(crate) const TROMMEL_IDLE: u16 = 670;
const TROMMEL_ACTIVE: u16 = 671;

/// Blast furnaces cook twice as fast as a furnace (`bta_world::machines`).
const BLAST_COOK_TICKS: u16 = 100;
/// Trommel sieve time per item (`bta_world::machines::Trommel`).
const TROMMEL_SIEVE_TICKS: u16 = 50;
/// Characters per sign line.
pub(crate) const SIGN_LINE_LIMIT: usize = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MachineKind {
    /// Slots: 0..2 inputs, 2 fuel, 3 output.
    BlastFurnace,
    /// Slots: 0..4 inputs, 4 fuel. Outputs are thrown out as item entities.
    Trommel,
    /// Slots: 0..9.
    Dispenser,
}

impl MachineKind {
    pub(crate) fn of_block(id: u16) -> Option<Self> {
        match id {
            BLAST_FURNACE_IDLE | BLAST_FURNACE_ACTIVE => Some(Self::BlastFurnace),
            TROMMEL_IDLE | TROMMEL_ACTIVE => Some(Self::Trommel),
            DISPENSER => Some(Self::Dispenser),
            _ => None,
        }
    }

    pub(crate) fn slots(self) -> usize {
        match self {
            Self::BlastFurnace => 4,
            Self::Trommel => 5,
            Self::Dispenser => 9,
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::BlastFurnace => "Blast Furnace",
            Self::Trommel => "Trommel",
            Self::Dispenser => "Dispenser",
        }
    }

    /// Slots the player may put items into (outputs are take-only).
    pub(crate) fn is_output(self, slot: usize) -> bool {
        matches!((self, slot), (Self::BlastFurnace, 3))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Machine {
    pub(crate) kind: MachineKind,
    pub(crate) slots: Vec<Option<ItemStack>>,
    pub(crate) burn_ticks: u16,
    pub(crate) max_burn_ticks: u16,
    pub(crate) cook_ticks: u16,
}

impl Machine {
    pub(crate) fn new(kind: MachineKind) -> Self {
        Self {
            kind,
            slots: vec![None; kind.slots()],
            burn_ticks: 0,
            max_burn_ticks: 0,
            cook_ticks: 0,
        }
    }

    /// The GUI view of a native machine container.
    pub(crate) fn from_container(c: &Container) -> Option<Self> {
        Some(match c {
            Container::BlastFurnace(f) => Self {
                kind: MachineKind::BlastFurnace,
                slots: f.slots.to_vec(),
                burn_ticks: f.burn_ticks,
                max_burn_ticks: f.max_burn_ticks,
                cook_ticks: f.cook_ticks,
            },
            Container::Trommel(t) => Self {
                kind: MachineKind::Trommel,
                slots: t.slots.to_vec(),
                burn_ticks: t.burn_ticks,
                max_burn_ticks: t.max_burn_ticks,
                cook_ticks: t.cook_ticks,
            },
            Container::Dispenser(s) => Self {
                kind: MachineKind::Dispenser,
                slots: s.to_vec(),
                ..Self::new(MachineKind::Dispenser)
            },
            _ => return None,
        })
    }

    /// The native container for this machine (fresh progress for a new trommel).
    pub(crate) fn to_container(&self) -> Container {
        let slots = |n: usize| -> Vec<Option<ItemStack>> {
            let mut v = self.slots.clone();
            v.resize(n, None);
            v
        };
        match self.kind {
            MachineKind::BlastFurnace => Container::BlastFurnace(BlastFurnace {
                slots: slots(4).try_into().unwrap_or_default(),
                burn_ticks: self.burn_ticks,
                max_burn_ticks: self.max_burn_ticks,
                cook_ticks: self.cook_ticks,
            }),
            MachineKind::Trommel => Container::Trommel(Trommel {
                slots: slots(5).try_into().unwrap_or_default(),
                burn_ticks: self.burn_ticks,
                max_burn_ticks: self.max_burn_ticks,
                cook_ticks: self.cook_ticks,
                next_input: 0,
            }),
            MachineKind::Dispenser => {
                Container::Dispenser(slots(9).try_into().unwrap_or([None; 9]))
            }
        }
    }

    /// Flame height 0..=1 (`getBurnTimeRemainingScaled`).
    pub(crate) fn burn_fraction(&self) -> f32 {
        if self.max_burn_ticks == 0 {
            0.0
        } else {
            f32::from(self.burn_ticks) / f32::from(self.max_burn_ticks)
        }
    }

    /// Arrow progress 0..=1 (`getCookProgressScaled`).
    pub(crate) fn cook_fraction(&self) -> f32 {
        let total = match self.kind {
            MachineKind::BlastFurnace => BLAST_COOK_TICKS,
            MachineKind::Trommel => TROMMEL_SIEVE_TICKS,
            MachineKind::Dispenser => return 0.0,
        };
        (f32::from(self.cook_ticks) / f32::from(total)).min(1.0)
    }

    pub(crate) fn active(&self) -> bool {
        self.burn_ticks > 0
    }
}

/// Blast furnace, trommel or dispenser at `pos`, read from the simulation.
pub(crate) fn machine(sim: &Sim, pos: BlockPos) -> Option<Machine> {
    MachineKind::of_block(sim.world.block(pos))?;
    Machine::from_container(&sim.world.container(pos)?)
}

/// Write one machine slot back into the world's tile entity.
pub(crate) fn set_machine_slot(
    sim: &mut Sim,
    pos: BlockPos,
    slot: usize,
    v: Option<ItemStack>,
) -> bool {
    let Some(mut m) = machine(sim, pos) else {
        return false;
    };
    let Some(s) = m.slots.get_mut(slot) else {
        return false;
    };
    *s = v;
    let mut c = m.to_container();
    // Keep the trommel's round-robin input pointer.
    if let (Container::Trommel(t), Some(Container::Trommel(old))) =
        (&mut c, sim.world.container(pos))
    {
        t.next_input = old.next_input;
    }
    sim.world.set_container(pos, c)
}

/// Which machine screen a used block opens.
pub(crate) fn open_machine(sim: &Sim, pos: BlockPos) -> Option<MachineKind> {
    MachineKind::of_block(sim.world.block(pos))
}

/// A sign's four lines (`TileEntitySign.signText`).
pub(crate) fn sign(sim: &Sim, pos: BlockPos) -> Option<[String; 4]> {
    match sim.world.container(pos)? {
        Container::Sign(lines) => Some(lines),
        _ => None,
    }
}

/// Edit a sign through `Sim::set_sign_lines` (lines are clipped to 15 characters).
pub(crate) fn set_sign(sim: &mut Sim, pos: BlockPos, lines: [String; 4]) -> bool {
    let lines = lines.map(|l| l.chars().take(SIGN_LINE_LIMIT).collect());
    sim.set_sign_lines(pos, lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{World, WorldType};

    fn sim_with(block: u16) -> (Sim, BlockPos) {
        let mut s = Sim::new(World::new(5, WorldType::Flat)).unwrap();
        s.world
            .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
            .unwrap();
        let p = BlockPos { x: 3, y: 10, z: 3 };
        assert!(s.world.set_block(p, block, 0));
        (s, p)
    }

    #[test]
    fn machines_round_trip_through_sim_containers() {
        for (block, kind) in [
            (DISPENSER, MachineKind::Dispenser),
            (BLAST_FURNACE_IDLE, MachineKind::BlastFurnace),
            (TROMMEL_IDLE, MachineKind::Trommel),
        ] {
            let (mut s, p) = sim_with(block);
            assert_eq!(open_machine(&s, p), Some(kind));
            let m = machine(&s, p).expect("world created the tile entity");
            assert_eq!(m.kind, kind);
            assert_eq!(m.slots.len(), kind.slots());
            assert!(set_machine_slot(&mut s, p, 1, Some(ItemStack::new(7, 3))));
            assert_eq!(machine(&s, p).unwrap().slots[1], Some(ItemStack::new(7, 3)));
            // Native NBT: the slot shows up in Sim::container_slots too.
            assert_eq!(s.container_slots(p)[1], Some(ItemStack::new(7, 3)));
        }
        assert!(MachineKind::BlastFurnace.is_output(3));
        assert_eq!(
            MachineKind::of_block(TROMMEL_ACTIVE),
            Some(MachineKind::Trommel)
        );
    }
}
