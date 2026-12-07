use crate::{
    BlockPos,
    ids::*,
    inventory::{Furnace, ItemStack},
};
use bta_core::nbt::NbtTag as Tag;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Container {
    Chest([Option<ItemStack>; 27]),
    Furnace(Furnace),
}
impl Container {
    pub(crate) fn empty(id: u16) -> Option<Self> {
        match id {
            CHEST_PLANKS_OAK => Some(Self::Chest([None; 27])),
            FURNACE_STONE_IDLE | FURNACE_STONE_ACTIVE => Some(Self::Furnace(Furnace::default())),
            _ => None,
        }
    }
    pub(crate) fn decode(t: &Tag) -> Option<Self> {
        fn slots<const N: usize>(t: &Tag) -> [Option<ItemStack>; N] {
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
        match t.get_string("id")? {
            "minecraft:chest" | "Chest" => Some(Self::Chest(slots(t))),
            "minecraft:furnace" | "Furnace" => {
                let [input, fuel, output] = slots(t);
                Some(Self::Furnace(Furnace {
                    input,
                    fuel,
                    output,
                    burn_ticks: t.get_short("BurnTime").unwrap_or(0).max(0) as u16,
                    cook_ticks: t.get_short("CookTime").unwrap_or(0).max(0) as u16,
                    max_burn_ticks: t.get_short("MaxBurnTime").unwrap_or(0).max(0) as u16,
                }))
            }
            _ => None,
        }
    }
    pub(crate) fn encode(&self, p: BlockPos, old: Option<&Tag>) -> Tag {
        let mut fields = old.and_then(Tag::as_compound).cloned().unwrap_or_default();
        let (id, slots) = match self {
            Self::Chest(arr) => ("minecraft:chest", arr.to_vec()),
            Self::Furnace(f) => {
                for (key, n) in [
                    ("BurnTime", f.burn_ticks),
                    ("CookTime", f.cook_ticks),
                    ("MaxBurnTime", f.max_burn_ticks),
                ] {
                    fields.insert(key.into(), Tag::Short(n as i16));
                }
                ("minecraft:furnace", vec![f.input, f.fuel, f.output])
            }
        };
        let items = slots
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
