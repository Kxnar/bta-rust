//! Client-side tile entities for the BTA 8.0.1 blocks `bta-world` does not simulate
//! yet: blast furnaces, trommels, dispensers and signs.
//!
//! Everything goes through the [`TileHost`] trait so a later `bta-world` tile-entity
//! implementation can replace [`ClientTiles`] without touching the GUI: screens only
//! ever ask the host for a machine's slots or a sign's text, and the app ticks the host
//! once per simulation tick.

use crate::gui::recipes::{self, Category, RecipeBook};
use bta_core::registry::RegistryBundle;
use bta_core::rng::JavaRandom;
use bta_render::{TileEntityKind, TileEntityRender};
use bta_world::{BlockPos, ItemStack, Sim, entities::EntityKind};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const DISPENSER: u16 = 560;
pub const BLAST_FURNACE_IDLE: u16 = 662;
pub const BLAST_FURNACE_ACTIVE: u16 = 663;
pub const TROMMEL_IDLE: u16 = 670;
pub const TROMMEL_ACTIVE: u16 = 671;
pub const SIGN_POST: u16 = 710;
pub const SIGN_WALL: u16 = 711;
pub const SIGN_POST_PAINTED: u16 = 713;
pub const SIGN_WALL_PAINTED: u16 = 714;

/// `TileEntityBlastFurnace` cooks twice as fast as a furnace.
pub const BLAST_COOK_TICKS: u16 = 100;
/// `TileEntityTrommel` sieve time per item.
pub const TROMMEL_SIEVE_TICKS: u16 = 200;
/// Fuel a trommel draws per burnt item (it burns any furnace fuel).
pub const SIGN_LINE_LIMIT: usize = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MachineKind {
    /// Slots: 0..2 inputs, 2 fuel, 3 output.
    BlastFurnace,
    /// Slots: 0..4 inputs, 4 fuel. Outputs are thrown out as item entities.
    Trommel,
    /// Slots: 0..9.
    Dispenser,
}

impl MachineKind {
    pub fn of_block(id: u16) -> Option<Self> {
        match id {
            BLAST_FURNACE_IDLE | BLAST_FURNACE_ACTIVE => Some(Self::BlastFurnace),
            TROMMEL_IDLE | TROMMEL_ACTIVE => Some(Self::Trommel),
            DISPENSER => Some(Self::Dispenser),
            _ => None,
        }
    }

    pub fn slots(self) -> usize {
        match self {
            Self::BlastFurnace => 4,
            Self::Trommel => 5,
            Self::Dispenser => 9,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::BlastFurnace => "Blast Furnace",
            Self::Trommel => "Trommel",
            Self::Dispenser => "Dispenser",
        }
    }

    /// Slots the player may put items into (outputs are take-only).
    pub fn is_output(self, slot: usize) -> bool {
        matches!((self, slot), (Self::BlastFurnace, 3))
    }

    pub fn fuel_slot(self) -> Option<usize> {
        match self {
            Self::BlastFurnace => Some(2),
            Self::Trommel => Some(4),
            Self::Dispenser => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedStack {
    pub id: u16,
    pub count: u16,
    pub meta: i16,
}

impl From<ItemStack> for SavedStack {
    fn from(s: ItemStack) -> Self {
        Self {
            id: s.id,
            count: s.count,
            meta: s.meta,
        }
    }
}

impl From<SavedStack> for ItemStack {
    fn from(s: SavedStack) -> Self {
        ItemStack {
            id: s.id,
            count: s.count,
            meta: s.meta,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    pub kind: MachineKind,
    #[serde(with = "stacks")]
    pub slots: Vec<Option<ItemStack>>,
    pub burn_ticks: u16,
    pub max_burn_ticks: u16,
    pub cook_ticks: u16,
}

mod stacks {
    use super::SavedStack;
    use bta_world::ItemStack;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &[Option<ItemStack>], s: S) -> Result<S::Ok, S::Error> {
        v.iter()
            .map(|o| o.map(SavedStack::from))
            .collect::<Vec<_>>()
            .serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Vec<Option<ItemStack>>, D::Error> {
        Ok(Vec::<Option<SavedStack>>::deserialize(d)?
            .into_iter()
            .map(|o| o.map(ItemStack::from))
            .collect())
    }
}

impl Machine {
    pub fn new(kind: MachineKind) -> Self {
        Self {
            kind,
            slots: vec![None; kind.slots()],
            burn_ticks: 0,
            max_burn_ticks: 0,
            cook_ticks: 0,
        }
    }

    /// Flame height 0..=1 (`getBurnTimeRemainingScaled`).
    pub fn burn_fraction(&self) -> f32 {
        if self.max_burn_ticks == 0 {
            0.0
        } else {
            f32::from(self.burn_ticks) / f32::from(self.max_burn_ticks)
        }
    }

    /// Arrow progress 0..=1 (`getCookProgressScaled`).
    pub fn cook_fraction(&self) -> f32 {
        let total = match self.kind {
            MachineKind::BlastFurnace => BLAST_COOK_TICKS,
            MachineKind::Trommel => TROMMEL_SIEVE_TICKS,
            MachineKind::Dispenser => return 0.0,
        };
        f32::from(self.cook_ticks) / f32::from(total)
    }

    fn take(slot: &mut Option<ItemStack>, n: u16) {
        if let Some(s) = slot {
            s.count = s.count.saturating_sub(n);
            if s.count == 0 {
                *slot = None;
            }
        }
    }

    fn refuel(&mut self, fuel: impl Fn(u16) -> u16) {
        let Some(slot) = self.kind.fuel_slot() else {
            return;
        };
        if self.burn_ticks > 0 {
            return;
        }
        if let Some(f) = self.slots[slot] {
            let t = fuel(f.id);
            if t > 0 {
                self.burn_ticks = t;
                self.max_burn_ticks = t;
                Self::take(&mut self.slots[slot], 1);
            }
        }
    }

    /// One tick. Returns item stacks a trommel throws out.
    pub fn tick(
        &mut self,
        reg: &RegistryBundle,
        book: &RecipeBook,
        rng: &mut JavaRandom,
    ) -> Vec<ItemStack> {
        let mut thrown = vec![];
        self.burn_ticks = self.burn_ticks.saturating_sub(1);
        match self.kind {
            MachineKind::Dispenser => {}
            MachineKind::BlastFurnace => {
                let fits = |out: ItemStack, cur: Option<ItemStack>| {
                    cur.is_none_or(|c| {
                        c.id == out.id && c.meta == out.meta && c.count + out.count <= 64
                    })
                };
                let out_slot = self.slots[3];
                let job = (0..2).find_map(|i| {
                    let (n, out) = book.smelt(Category::Blast, self.slots[i]?)?;
                    fits(out, out_slot).then_some((i, n, out))
                });
                match job {
                    Some((i, n, out)) => {
                        self.refuel(|id| recipes::blast_fuel_ticks(reg, id));
                        if self.burn_ticks == 0 {
                            self.cook_ticks = 0;
                        } else {
                            self.cook_ticks += 1;
                            if self.cook_ticks >= BLAST_COOK_TICKS {
                                self.cook_ticks = 0;
                                Self::take(&mut self.slots[i], n);
                                match &mut self.slots[3] {
                                    Some(s) => s.count += out.count,
                                    slot => *slot = Some(out),
                                }
                            }
                        }
                    }
                    None => self.cook_ticks = 0,
                }
            }
            MachineKind::Trommel => {
                let input = (0..4).find(|&i| self.slots[i].and_then(|s| book.trommel(s)).is_some());
                match input {
                    Some(i) => {
                        self.refuel(|id| recipes::fuel_ticks(reg, id));
                        if self.burn_ticks == 0 {
                            self.cook_ticks = 0;
                        } else {
                            self.cook_ticks += 1;
                            if self.cook_ticks >= TROMMEL_SIEVE_TICKS {
                                self.cook_ticks = 0;
                                if let Some(e) = self.slots[i].and_then(|s| book.trommel(s)) {
                                    thrown.extend(roll(&e.weighted, rng));
                                }
                                Self::take(&mut self.slots[i], 1);
                            }
                        }
                    }
                    None => self.cook_ticks = 0,
                }
            }
        }
        thrown
    }

    pub fn active(&self) -> bool {
        self.burn_ticks > 0
    }
}

/// `WeightedRandomLootObject` roll: one entry by weight, yield uniform in min..=max.
pub fn roll(table: &[recipes::WeightedOutput], rng: &mut JavaRandom) -> Option<ItemStack> {
    let total: f64 = table.iter().map(|w| w.weight).sum();
    if total <= 0.0 {
        return None;
    }
    let mut r = rng.next_double() * total;
    for w in table {
        r -= w.weight;
        if r <= 0.0 {
            let span = i32::from(w.max.saturating_sub(w.min)) + 1;
            let n = w.min + rng.next_int_bounded(span) as u16;
            return (n > 0).then_some(ItemStack {
                count: n,
                ..w.stack
            });
        }
    }
    None
}

/// The interface the GUI and app use for tile entities.
pub trait TileHost {
    fn machine(&self, pos: BlockPos) -> Option<&Machine>;
    fn machine_mut(&mut self, pos: BlockPos) -> Option<&mut Machine>;
    /// Open (creating if needed) the machine at `pos` if its block is a machine.
    fn open_machine(&mut self, sim: &Sim, pos: BlockPos) -> Option<MachineKind>;
    fn sign(&self, pos: BlockPos) -> Option<&[String; 4]>;
    fn set_sign(&mut self, pos: BlockPos, lines: [String; 4]);
    /// One 20 Hz tick: machines run, broken blocks spill their items.
    fn tick(&mut self, sim: &mut Sim);
    /// Render data (sign text) for `RenderExtraState::tile_entities`.
    fn render(&self, sim: &Sim) -> Vec<TileEntityRender>;
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    machines: Vec<(BlockPos3, Machine)>,
    signs: Vec<(BlockPos3, [String; 4])>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct BlockPos3(i32, i32, i32);

impl From<BlockPos> for BlockPos3 {
    fn from(p: BlockPos) -> Self {
        Self(p.x, p.y, p.z)
    }
}

impl From<BlockPos3> for BlockPos {
    fn from(p: BlockPos3) -> Self {
        BlockPos {
            x: p.0,
            y: p.1,
            z: p.2,
        }
    }
}

fn key(p: BlockPos) -> (i32, i32, i32) {
    (p.x, p.y, p.z)
}

/// In-memory tile entities persisted next to the world (`client_tiles.json`).
pub struct ClientTiles {
    machines: BTreeMap<(i32, i32, i32), Machine>,
    signs: BTreeMap<(i32, i32, i32), [String; 4]>,
    rng: JavaRandom,
}

impl Default for ClientTiles {
    fn default() -> Self {
        Self {
            machines: BTreeMap::new(),
            signs: BTreeMap::new(),
            rng: JavaRandom::new(0x0071_21e5),
        }
    }
}

pub const SAVE_FILE: &str = "client_tiles.json";

pub fn is_sign(id: u16) -> bool {
    matches!(
        id,
        SIGN_POST | SIGN_WALL | SIGN_POST_PAINTED | SIGN_WALL_PAINTED
    )
}

impl ClientTiles {
    pub fn load(dir: &Path) -> Self {
        let mut t = Self::default();
        if let Ok(text) = std::fs::read_to_string(dir.join(SAVE_FILE))
            && let Ok(saved) = serde_json::from_str::<Saved>(&text)
        {
            for (p, m) in saved.machines {
                t.machines.insert(key(p.into()), m);
            }
            for (p, s) in saved.signs {
                t.signs.insert(key(p.into()), s);
            }
        }
        t
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        let saved = Saved {
            machines: self
                .machines
                .iter()
                .map(|(&(x, y, z), m)| (BlockPos3(x, y, z), m.clone()))
                .collect(),
            signs: self
                .signs
                .iter()
                .map(|(&(x, y, z), s)| (BlockPos3(x, y, z), s.clone()))
                .collect(),
        };
        if saved.machines.is_empty() && saved.signs.is_empty() && !dir.join(SAVE_FILE).exists() {
            return Ok(());
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(SAVE_FILE), serde_json::to_vec(&saved)?)?;
        Ok(())
    }

    /// Add a machine directly (tests, the GUI gallery).
    pub fn insert_machine(&mut self, pos: BlockPos, m: Machine) {
        self.machines.insert(key(pos), m);
    }

    pub fn machine_count(&self) -> usize {
        self.machines.len()
    }
}

impl TileHost for ClientTiles {
    fn machine(&self, pos: BlockPos) -> Option<&Machine> {
        self.machines.get(&key(pos))
    }

    fn machine_mut(&mut self, pos: BlockPos) -> Option<&mut Machine> {
        self.machines.get_mut(&key(pos))
    }

    fn open_machine(&mut self, sim: &Sim, pos: BlockPos) -> Option<MachineKind> {
        let kind = MachineKind::of_block(sim.world.block(pos))?;
        let m = self
            .machines
            .entry(key(pos))
            .or_insert_with(|| Machine::new(kind));
        if m.kind != kind {
            *m = Machine::new(kind);
        }
        Some(kind)
    }

    fn sign(&self, pos: BlockPos) -> Option<&[String; 4]> {
        self.signs.get(&key(pos))
    }

    fn set_sign(&mut self, pos: BlockPos, lines: [String; 4]) {
        self.signs.insert(key(pos), lines);
    }

    fn tick(&mut self, sim: &mut Sim) {
        let book = RecipeBook::shared(&sim.registry);
        let mut spill = vec![];
        self.machines.retain(|&(x, y, z), m| {
            let p = BlockPos { x, y, z };
            if !sim.world.has_chunk(p.chunk()) {
                return true;
            }
            let id = sim.world.block(p);
            if MachineKind::of_block(id) != Some(m.kind) {
                spill.extend(m.slots.iter().flatten().map(|s| (p, *s)));
                return false;
            }
            true
        });
        let mut thrown = vec![];
        let mut relight = vec![];
        for (&(x, y, z), m) in &mut self.machines {
            let p = BlockPos { x, y, z };
            if !sim.world.has_chunk(p.chunk()) {
                continue;
            }
            let was = m.active();
            for s in m.tick(&sim.registry, &book, &mut self.rng) {
                thrown.push((p, s));
            }
            if was != m.active() {
                relight.push((p, m.kind, m.active()));
            }
        }
        for (p, kind, on) in relight {
            let id = match (kind, on) {
                (MachineKind::BlastFurnace, true) => BLAST_FURNACE_ACTIVE,
                (MachineKind::BlastFurnace, false) => BLAST_FURNACE_IDLE,
                (MachineKind::Trommel, true) => TROMMEL_ACTIVE,
                (MachineKind::Trommel, false) => TROMMEL_IDLE,
                (MachineKind::Dispenser, _) => continue,
            };
            let meta = sim.world.meta(p);
            sim.world.set_block(p, id, meta);
        }
        self.signs.retain(|&(x, y, z), _| {
            let p = BlockPos { x, y, z };
            !sim.world.has_chunk(p.chunk()) || is_sign(sim.world.block(p))
        });
        for (p, s) in spill.into_iter().chain(thrown) {
            let c = DVec3::new(p.x as f64 + 0.5, p.y as f64 + 1.1, p.z as f64 + 0.5);
            let v = DVec3::new(
                (self.rng.next_double() - 0.5) * 0.1,
                0.2,
                (self.rng.next_double() - 0.5) * 0.1,
            );
            sim.entities.spawn(EntityKind::Dropped(s), c, v);
        }
    }

    fn render(&self, sim: &Sim) -> Vec<TileEntityRender> {
        self.signs
            .iter()
            .filter_map(|(&(x, y, z), lines)| {
                let pos = BlockPos { x, y, z };
                let id = sim.world.block(pos);
                if !is_sign(id) {
                    return None;
                }
                let meta = sim.world.meta(pos);
                Some(TileEntityRender {
                    pos,
                    kind: TileEntityKind::Sign {
                        lines: lines.clone(),
                        wall: matches!(id, SIGN_WALL | SIGN_WALL_PAINTED),
                        rotation: meta & 15,
                    },
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::recipes::WeightedOutput;

    #[test]
    fn loot_rolls_respect_yields_and_weights() {
        let table = vec![
            WeightedOutput {
                stack: ItemStack::new(1, 1),
                weight: 3.0,
                min: 2,
                max: 3,
            },
            WeightedOutput {
                stack: ItemStack::new(2, 1),
                weight: 1.0,
                min: 1,
                max: 1,
            },
        ];
        let mut rng = JavaRandom::new(42);
        let mut counts = [0; 3];
        for _ in 0..4000 {
            let s = roll(&table, &mut rng).unwrap();
            counts[s.id as usize] += 1;
            if s.id == 1 {
                assert!((2..=3).contains(&s.count));
            } else {
                assert_eq!(s.count, 1);
            }
        }
        let ratio = f64::from(counts[1]) / f64::from(counts[2]);
        assert!((2.5..3.5).contains(&ratio), "{counts:?}");
    }

    #[test]
    fn machines_persist_round_trip() {
        let dir = std::env::temp_dir().join(format!("bta-tiles-{}", std::process::id()));
        let mut t = ClientTiles::default();
        let mut m = Machine::new(MachineKind::Dispenser);
        m.slots[4] = Some(ItemStack::new(7, 3));
        t.machines.insert((1, 2, 3), m.clone());
        t.set_sign(
            BlockPos { x: 0, y: 64, z: 0 },
            ["a".into(), "b".into(), String::new(), "d".into()],
        );
        t.save(&dir).unwrap();
        let back = ClientTiles::load(&dir);
        assert_eq!(back.machines.get(&(1, 2, 3)), Some(&m));
        assert_eq!(back.sign(BlockPos { x: 0, y: 64, z: 0 }).unwrap()[3], "d");
        let _ = std::fs::remove_dir_all(dir);
        assert!(MachineKind::BlastFurnace.is_output(3));
        assert_eq!(
            MachineKind::of_block(TROMMEL_ACTIVE),
            Some(MachineKind::Trommel)
        );
    }
}
