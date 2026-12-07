//! Tile entities, backed by the authoritative `bta_world::Sim`.
//!
//! Furnaces, blast furnaces, trommels, chests, dispensers, signs, jukeboxes and mob
//! spawners all live in the world's native tile-entity NBT (persisted in the `.mcr`
//! regions) and tick inside `Sim::step`. This module is the client's view of them:
//! [`machine`] reads a blast furnace / trommel / dispenser as a GUI-friendly [`Machine`],
//! [`set_machine_slot`] writes a slot back, [`sign`]/[`set_sign`] go through
//! `Sim::set_sign_lines`, and [`render`] builds `RenderExtraState::tile_entities`.
//!
//! Older builds kept these machines in a client-side `client_tiles.json`;
//! [`migrate_legacy`] imports such a file into the world once.

use bta_render::{TileEntityKind, TileEntityRender};
use bta_world::{
    BlockPos, ItemStack, Sim,
    containers::Container,
    machines::{BlastFurnace, Trommel},
};
use serde::{Deserialize, Serialize};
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

pub const CHEST_IDS: std::ops::RangeInclusive<u16> = 680..=683;
pub const MOB_SPAWNER: u16 = bta_world::ids::MOB_SPAWNER;

/// `TileEntityBlastFurnace` cooks twice as fast as a furnace (`bta_world::machines`).
pub const BLAST_COOK_TICKS: u16 = 100;
/// `TileEntityTrommel` sieve time per item (`bta_world::machines::Trommel`).
pub const TROMMEL_SIEVE_TICKS: u16 = 50;
/// Characters per sign line.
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

    /// The GUI view of a native machine container.
    pub fn from_container(c: &Container) -> Option<Self> {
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
    pub fn to_container(&self) -> Container {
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
        (f32::from(self.cook_ticks) / f32::from(total)).min(1.0)
    }

    pub fn active(&self) -> bool {
        self.burn_ticks > 0
    }
}

/// Blast furnace, trommel or dispenser at `pos`, read from the simulation.
pub fn machine(sim: &Sim, pos: BlockPos) -> Option<Machine> {
    MachineKind::of_block(sim.world.block(pos))?;
    Machine::from_container(&sim.world.container(pos)?)
}

/// Write one machine slot back into the world's tile entity.
pub fn set_machine_slot(sim: &mut Sim, pos: BlockPos, slot: usize, v: Option<ItemStack>) -> bool {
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

/// Store a whole machine (GUI gallery, tests, legacy import).
pub fn put_machine(sim: &mut Sim, pos: BlockPos, m: &Machine) -> bool {
    sim.world.set_container(pos, m.to_container())
}

/// Which machine screen a used block opens.
pub fn open_machine(sim: &Sim, pos: BlockPos) -> Option<MachineKind> {
    MachineKind::of_block(sim.world.block(pos))
}

/// A sign's four lines (`TileEntitySign.signText`).
pub fn sign(sim: &Sim, pos: BlockPos) -> Option<[String; 4]> {
    match sim.world.container(pos)? {
        Container::Sign(lines) => Some(lines),
        _ => None,
    }
}

/// Edit a sign through `Sim::set_sign_lines` (lines are clipped to 15 characters).
pub fn set_sign(sim: &mut Sim, pos: BlockPos, lines: [String; 4]) -> bool {
    let lines = lines.map(|l| l.chars().take(SIGN_LINE_LIMIT).collect());
    sim.set_sign_lines(pos, lines)
}

/// `bta_assets` entity model for a spawner's `EntityId`.
pub fn spawner_model(entity_id: &str) -> &'static str {
    match entity_id
        .strip_prefix("minecraft:")
        .unwrap_or(entity_id)
        .to_ascii_lowercase()
        .as_str()
    {
        "pig" => "pig",
        "sheep" => "sheep",
        "cow" => "cow",
        "chicken" => "chicken",
        "zombie" | "giant" => "zombie",
        "zombie_armored" => "zombie.armored",
        "zombie_pigman" | "pigzombie" => "zombie.pig",
        "skeleton" => "skeleton",
        "creeper" => "creeper",
        "spider" => "spider",
        "slime" => "slime.inner",
        "ghast" => "ghast",
        "squid" => "squid",
        "wolf" => "wolf",
        "scorpion" => "scorpion",
        "snowman" => "snowman",
        "deer" => "deer",
        _ => "pig",
    }
}

/// `RenderExtraState::tile_entities` from the simulation: signs with their text, mob
/// spawners spinning their mob, and chests (the open one, `open_chest`, lifts its lid).
pub fn render(sim: &Sim, partial: f32, open_chest: Option<BlockPos>) -> Vec<TileEntityRender> {
    let t = sim.ticks as f32 + partial;
    sim.tile_entities()
        .filter_map(|(pos, c)| {
            let id = sim.world.block(pos);
            let meta = sim.world.meta(pos);
            let kind = match c {
                Container::Sign(lines) if is_sign(id) => TileEntityKind::Sign {
                    lines,
                    wall: matches!(id, SIGN_WALL | SIGN_WALL_PAINTED),
                    rotation: meta & 15,
                },
                Container::MobSpawner { entity_id, .. } if id == MOB_SPAWNER => {
                    // TileEntityMobSpawner.yaw advances 1000/(delay+200) deg/tick; the
                    // renderer adds its own spin, so feed a steady per-tick rotation.
                    TileEntityKind::MobSpawner {
                        mob: spawner_model(&entity_id).to_string(),
                        rotation: (t * 10.0).rem_euclid(360.0),
                    }
                }
                Container::Chest(_) if CHEST_IDS.contains(&id) => TileEntityKind::Chest {
                    lid_angle: if open_chest == Some(pos) { 1.0 } else { 0.0 },
                    facing: meta & 3,
                    double: (meta >> 2) & 3 != 0,
                },
                Container::Flag { pixels, colors, .. } if id == FLAG => TileEntityKind::Flag {
                    facing: meta & 15,
                    pixels: pixels.to_vec(),
                    palette: colors.map(|c| c.map_or([238, 238, 238], |s| flag_rgb(s.meta))),
                },
                _ => return None,
            };
            Some(TileEntityRender { pos, kind })
        })
        .collect()
}

/// `minecraft:block/flag` (`TileEntityFlag`).
pub const FLAG: u16 = 712;

/// `DyeColor` RGB in block-metadata order (white .. black).
pub const DYE_COLORS: [u32; 16] = [
    0xF0F0F0, 0xEB8844, 0xC354CD, 0x6689D3, 0xDECF2A, 0x41CD34, 0xD88198, 0x434343, 0x9A9A9A,
    0x287697, 0x7B2FBE, 0x253192, 0x51301A, 0x3B511A, 0xB3312C, 0x1E1B1B,
];

/// `textures/misc/colors_flag.png` (`Colors.allFlagColors`) in block-metadata order.
pub const FLAG_COLORS: [u32; 16] = [
    0xFFFFFF, 0xF76527, 0xC02DD0, 0x4E7ED8, 0xD6C512, 0x2AB71D, 0xE9648C, 0x484848, 0x949E9E,
    0x1E6C8D, 0x6222BC, 0x192796, 0x492B17, 0x334715, 0x9E1D1A, 0x1B1616,
];

fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// RGB of a dye stack's colour (`ItemDye` metadata 0..15, black..white).
pub fn dye_rgb(meta: i16) -> [u8; 3] {
    rgb(DYE_COLORS[15 - (meta & 15) as usize])
}

/// Flag canvas colour of a dye stack: `allFlagColors[15 - itemMeta]`.
pub fn flag_rgb(meta: i16) -> [u8; 3] {
    rgb(FLAG_COLORS[15 - (meta & 15) as usize])
}

/// Import a pre-Wave-2.5 `client_tiles.json` (machines and signs kept outside the world)
/// into the world's tile entities, then rename it so it is only imported once.
/// Returns how many tile entities were imported.
pub fn migrate_legacy(sim: &mut Sim, dir: &Path) -> usize {
    let path = dir.join(SAVE_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return 0;
    };
    let Ok(saved) = serde_json::from_str::<Saved>(&text) else {
        return 0;
    };
    let mut n = 0;
    for (p, m) in saved.machines {
        let pos = BlockPos::from(p);
        if sim.world.has_chunk(pos.chunk()) && put_machine(sim, pos, &m) {
            n += 1;
        }
    }
    for (p, lines) in saved.signs {
        let pos = BlockPos::from(p);
        if sim.world.has_chunk(pos.chunk()) && set_sign(sim, pos, lines) {
            n += 1;
        }
    }
    let _ = std::fs::rename(&path, dir.join(format!("{SAVE_FILE}.migrated")));
    n
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    machines: Vec<(BlockPos3, Machine)>,
    signs: Vec<(BlockPos3, [String; 4])>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct BlockPos3(i32, i32, i32);

impl From<BlockPos3> for BlockPos {
    fn from(p: BlockPos3) -> Self {
        BlockPos {
            x: p.0,
            y: p.1,
            z: p.2,
        }
    }
}

/// Legacy client tile-entity file name.
pub const SAVE_FILE: &str = "client_tiles.json";

pub fn is_sign(id: u16) -> bool {
    matches!(
        id,
        SIGN_POST | SIGN_WALL | SIGN_POST_PAINTED | SIGN_WALL_PAINTED
    )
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

    #[test]
    fn signs_and_spawners_render_from_sim() {
        let (mut s, p) = sim_with(SIGN_POST);
        assert!(set_sign(
            &mut s,
            p,
            [
                "hello".into(),
                "a very long sign line".into(),
                String::new(),
                "d".into()
            ]
        ));
        let lines = sign(&s, p).unwrap();
        assert_eq!(lines[0], "hello");
        assert_eq!(lines[1].chars().count(), SIGN_LINE_LIMIT);
        let q = BlockPos { x: 5, y: 10, z: 5 };
        assert!(s.world.set_block(q, MOB_SPAWNER, 0));
        let r = render(&s, 0.0, None);
        assert!(r.iter().any(|t| t.pos == p
            && matches!(&t.kind, TileEntityKind::Sign { lines, wall: false, .. } if lines[0] == "hello")));
        assert!(r.iter().any(|t| t.pos == q
            && matches!(&t.kind, TileEntityKind::MobSpawner { mob, .. } if mob == "pig")));
        assert_eq!(spawner_model("minecraft:zombie_pigman"), "zombie.pig");
    }

    #[test]
    fn legacy_client_tiles_are_imported_once() {
        let (mut s, p) = sim_with(DISPENSER);
        let dir = std::env::temp_dir().join(format!("bta-tiles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut m = Machine::new(MachineKind::Dispenser);
        m.slots[4] = Some(ItemStack::new(7, 3));
        let saved = Saved {
            machines: vec![(BlockPos3(p.x, p.y, p.z), m)],
            signs: vec![],
        };
        std::fs::write(dir.join(SAVE_FILE), serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(migrate_legacy(&mut s, &dir), 1);
        assert_eq!(machine(&s, p).unwrap().slots[4], Some(ItemStack::new(7, 3)));
        assert_eq!(migrate_legacy(&mut s, &dir), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
