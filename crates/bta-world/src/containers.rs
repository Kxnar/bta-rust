use crate::{
    BlockPos,
    ids::*,
    inventory::{Furnace, ItemStack},
    machines::{BlastFurnace, Trommel},
};
use bta_core::nbt::NbtTag as Tag;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Container {
    Chest([Option<ItemStack>; 27]),
    Furnace(Furnace),
    BlastFurnace(BlastFurnace),
    Trommel(Trommel),
    Dispenser([Option<ItemStack>; 9]),
    Sign([String; 4]),
    Jukebox(Option<u16>),
    MobSpawner { entity_id: String, delay: i16 },
}
impl Container {
    pub(crate) fn empty(id: u16) -> Option<Self> {
        match id {
            680..=683 => Some(Self::Chest([None; 27])),
            FURNACE_STONE_IDLE | FURNACE_STONE_ACTIVE => Some(Self::Furnace(Furnace::default())),
            FURNACE_BLAST_IDLE | FURNACE_BLAST_ACTIVE => {
                Some(Self::BlastFurnace(Default::default()))
            }
            TROMMEL_IDLE | TROMMEL_ACTIVE => Some(Self::Trommel(Default::default())),
            DISPENSER => Some(Self::Dispenser([None; 9])),
            710 | 711 | 713 | 714 => Some(Self::Sign(Default::default())),
            JUKEBOX => Some(Self::Jukebox(None)),
            MOB_SPAWNER => Some(Self::MobSpawner {
                entity_id: "minecraft:pig".into(),
                delay: 20,
            }),
            _ => None,
        }
    }
    pub fn slots(&self) -> Vec<Option<ItemStack>> {
        match self {
            Self::Chest(s) => s.to_vec(),
            Self::Furnace(f) => vec![f.input, f.fuel, f.output],
            Self::BlastFurnace(f) => f.slots.to_vec(),
            Self::Trommel(t) => t.slots.to_vec(),
            Self::Dispenser(s) => s.to_vec(),
            Self::Sign(_) | Self::Jukebox(_) | Self::MobSpawner { .. } => Vec::new(),
        }
    }
    pub(crate) fn slot_mut(
        &mut self,
        slot: usize,
        deposit: bool,
    ) -> Option<&mut Option<ItemStack>> {
        match self {
            Self::Chest(s) => s.get_mut(slot),
            Self::Dispenser(s) => s.get_mut(slot),
            Self::Trommel(t) => t.slots.get_mut(slot),
            Self::BlastFurnace(f) if !deposit || slot != 3 => f.slots.get_mut(slot),
            Self::Furnace(f) => match slot {
                0 => Some(&mut f.input),
                1 => Some(&mut f.fuel),
                2 if !deposit => Some(&mut f.output),
                _ => None,
            },
            _ => None,
        }
    }
    pub(crate) fn decode(t: &Tag) -> Option<Self> {
        let ticks = |k| t.get_short(k).unwrap_or(0).max(0) as u16;
        match t.get_string("id")? {
            "minecraft:chest" | "Chest" => Some(Self::Chest(decode_slots(t))),
            "minecraft:furnace" | "Furnace" => {
                let [input, fuel, output] = decode_slots(t);
                Some(Self::Furnace(Furnace {
                    input,
                    fuel,
                    output,
                    burn_ticks: t.get_short("BurnTime").unwrap_or(0).max(0) as u16,
                    cook_ticks: t.get_short("CookTime").unwrap_or(0).max(0) as u16,
                    max_burn_ticks: t.get_short("MaxBurnTime").unwrap_or(0).max(0) as u16,
                }))
            }
            "minecraft:furnace_blast" => Some(Self::BlastFurnace(BlastFurnace {
                slots: decode_slots(t),
                burn_ticks: ticks("BurnTime"),
                cook_ticks: ticks("CookTime"),
                max_burn_ticks: ticks("MaxBurnTime"),
            })),
            "minecraft:trommel" => Some(Self::Trommel(Trommel {
                slots: decode_slots(t),
                burn_ticks: ticks("BurnTime"),
                cook_ticks: ticks("CookTime"),
                max_burn_ticks: ticks("MaxBurnTime"),
                next_input: t.get_byte("NextInput").unwrap_or(0) as u8 % 4,
            })),
            "minecraft:dispenser" | "Trap" => Some(Self::Dispenser(decode_slots(t))),
            "minecraft:sign" | "Sign" => Some(Self::Sign(std::array::from_fn(|i| {
                t.get_string(&format!("Text{}", i + 1)).unwrap_or("").into()
            }))),
            "minecraft:mob_spawner" | "MobSpawner" => Some(Self::MobSpawner {
                entity_id: t.get_string("EntityId").unwrap_or("minecraft:pig").into(),
                delay: t.get_short("Delay").unwrap_or(20),
            }),
            "minecraft:jukebox" | "RecordPlayer" => {
                let mut record = t.get_int("Record").unwrap_or(0);
                if t.get_byte("Expanded").unwrap_or(0) == 0 && record >= 256 {
                    record = record.saturating_add(16384 - 256);
                }
                Some(Self::Jukebox(
                    u16::try_from(record).ok().filter(|&n| n != 0),
                ))
            }
            _ => None,
        }
    }
    pub(crate) fn encode(&self, p: BlockPos, old: Option<&Tag>) -> Tag {
        let mut fields = old.and_then(Tag::as_compound).cloned().unwrap_or_default();
        let id = match self {
            Self::Chest(_) => "minecraft:chest",
            Self::Dispenser(_) => "minecraft:dispenser",
            Self::Furnace(_) => "minecraft:furnace",
            Self::BlastFurnace(_) => "minecraft:furnace_blast",
            Self::Trommel(t) => {
                fields.insert("NextInput".into(), Tag::Byte(t.next_input as i8));
                "minecraft:trommel"
            }
            Self::Sign(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    fields.insert(format!("Text{}", i + 1), Tag::String(line.clone()));
                }
                "minecraft:sign"
            }
            Self::MobSpawner { entity_id, delay } => {
                fields.insert("Delay".into(), Tag::Short(*delay));
                fields.insert("EntityId".into(), Tag::String(entity_id.clone()));
                "minecraft:mob_spawner"
            }
            Self::Jukebox(record) => {
                fields.remove("Record");
                if let Some(id) = record {
                    fields.insert("Record".into(), Tag::Int(i32::from(*id)));
                    fields.insert("Expanded".into(), Tag::Byte(1));
                }
                "minecraft:jukebox"
            }
        };
        let times = match self {
            Self::Furnace(f) => Some([f.burn_ticks, f.cook_ticks, f.max_burn_ticks]),
            Self::BlastFurnace(f) => Some([f.burn_ticks, f.cook_ticks, f.max_burn_ticks]),
            Self::Trommel(f) => Some([f.burn_ticks, f.cook_ticks, f.max_burn_ticks]),
            _ => None,
        };
        if let Some(times) = times {
            for (k, n) in ["BurnTime", "CookTime", "MaxBurnTime"]
                .into_iter()
                .zip(times)
            {
                fields.insert(k.into(), Tag::Short(n as i16));
            }
        }
        let items = self
            .slots()
            .into_iter()
            .enumerate()
            .filter_map(|(slot, s)| {
                let s = s?;
                let prev = old
                    .and_then(|t| t.get_list("Items"))
                    .and_then(|v| v.iter().find(|t| t.get_byte("Slot") == Some(slot as i8)));
                let mut v = crate::save_state::write_stack(s, prev);
                v.insert("Slot".into(), Tag::Byte(slot as i8));
                Some(Tag::Compound(v))
            })
            .collect();
        for (k, t) in [
            ("x", Tag::Int(p.x)),
            ("y", Tag::Int(p.y)),
            ("z", Tag::Int(p.z)),
            ("id", Tag::String(id.into())),
            (
                "Items",
                Tag::List {
                    elem_tag: 10,
                    items,
                },
            ),
        ] {
            fields.insert(k.into(), t);
        }
        Tag::Compound(fields)
    }
}
pub(crate) fn position(t: &Tag) -> Option<BlockPos> {
    Some(BlockPos {
        x: t.get_int("x")?,
        y: t.get_int("y")?,
        z: t.get_int("z")?,
    })
}

pub(crate) fn decode_slots<const N: usize>(t: &Tag) -> [Option<ItemStack>; N] {
    let mut out = [None; N];
    for v in t.get_list("Items").unwrap_or_default() {
        if let Some(slot) = v
            .get_byte("Slot")
            .and_then(|i| out.get_mut(i as u8 as usize))
        {
            *slot = crate::save_state::stack(v);
        }
    }
    out
}
