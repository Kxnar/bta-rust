use crate::{
    BlockPos,
    ids::*,
    inventory::{Furnace, ItemStack},
    machines::{BlastFurnace, Trommel},
};
use bta_core::nbt::{Compound, NbtTag as Tag};
use std::collections::BTreeMap;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Container {
    Basket {
        items: BTreeMap<(u16, i16), u32>,
    },
    Flag {
        pixels: [u8; 384],
        colors: [Option<ItemStack>; 3],
        /// `TileEntityFlag.flipped` (`Flip`): new flags start flipped.
        flipped: bool,
    },
    Activator {
        slots: [Option<ItemStack>; 9],
        stack_selector: u8,
        locked_slots: u16,
    },
    Sensor {
        range: i32,
        active: bool,
    },
    Seat {
        occupied: bool,
    },
    Timer {
        delay: u16,
        remaining: u16,
    },
    FlowerJar {
        flower_id: u16,
        flower_meta: u8,
    },
    JarButterfly {
        color: u8,
    },
    MeshGold {
        filter: Option<ItemStack>,
    },
    NoteBlock {
        note: u8,
    },
    Chest([Option<ItemStack>; 27]),
    Furnace(Furnace),
    BlastFurnace(BlastFurnace),
    Trommel(Trommel),
    Dispenser([Option<ItemStack>; 9]),
    Sign([String; 4]),
    Jukebox(Option<u16>),
    Statue {
        pose: u8,
        armor: [Option<ItemStack>; 4],
        held: Option<ItemStack>,
    },
    MobSpawner {
        entity_id: String,
        delay: i16,
    },
}
impl Container {
    pub(crate) fn empty(id: u16) -> Option<Self> {
        match id {
            1010 | 1012 | 1014 | 1016 | 1018 | 1020 | 1075 | 1077 | 1079 | 1081 => {
                Some(Self::Statue {
                    pose: 0,
                    armor: [None; 4],
                    held: None,
                })
            }

            900 => Some(Self::Basket {
                items: Default::default(),
            }),
            712 => Some(Self::Flag {
                pixels: [0; 384],
                colors: [None; 3],
                flipped: true,
            }),
            561 => Some(Self::Activator {
                slots: [None; 9],
                stack_selector: 0,
                locked_slots: 0,
            }),
            500 | 501 => Some(Self::Sensor {
                range: 4,
                active: id == 501,
            }),
            611 => Some(Self::Seat { occupied: false }),
            512 => Some(Self::Timer {
                delay: 2,
                remaining: 2,
            }),
            874 => Some(Self::FlowerJar {
                flower_id: 0,
                flower_meta: 0,
            }),
            920..=923 => Some(Self::JarButterfly {
                color: (id - 920) as u8,
            }),
            601 => Some(Self::MeshGold { filter: None }),
            NOTE_BLOCK => Some(Self::NoteBlock { note: 0 }),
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
            Self::Dispenser(s) | Self::Activator { slots: s, .. } => s.to_vec(),
            Self::Flag { colors, .. } => colors.to_vec(),
            _ => Vec::new(),
        }
    }
    pub(crate) fn slot_mut(
        &mut self,
        slot: usize,
        deposit: bool,
    ) -> Option<&mut Option<ItemStack>> {
        match self {
            Self::Chest(s) => s.get_mut(slot),
            Self::Dispenser(s) | Self::Activator { slots: s, .. } => s.get_mut(slot),
            Self::Flag { colors, .. } => colors.get_mut(slot),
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
    pub fn decode(t: &Tag) -> Option<Self> {
        let ticks = |k| t.get_short(k).unwrap_or(0);
        match t.get_string("id")? {
            "minecraft:basket" | "Basket" => {
                let mut items = BTreeMap::<_, u32>::new();
                for tag in t.get_list("Items").unwrap_or_default() {
                    if let Some((key, n)) = basket_entry(tag) {
                        *items.entry(key).or_default() += n;
                    }
                }
                Some(Self::Basket { items })
            }
            "minecraft:flag" | "Flag" => {
                let packed = t.get_byte_array("Colors").unwrap_or_default();
                let pixels = std::array::from_fn(|i| {
                    packed.get(i / 4).copied().unwrap_or(0) >> (i % 4 * 2) & 3
                });
                Some(Self::Flag {
                    pixels,
                    colors: decode_slots(t),
                    flipped: t.get_byte("Flip").is_some_and(|b| b != 0),
                })
            }
            "minecraft:activator" | "Activator" => Some(Self::Activator {
                slots: decode_slots(t),
                locked_slots: t.get_short("LockedSlots").unwrap_or(0) as u16,
                stack_selector: t.get_byte("Selector").unwrap_or(0) as u8 % 9,
            }),
            "minecraft:sensor" | "Sensor" => Some(Self::Sensor {
                range: t.get_int("BtaRustRange").unwrap_or(4),
                active: t.get_byte("BtaRustActive") == Some(1),
            }),
            "minecraft:seat" | "Seat" => Some(Self::Seat {
                occupied: t.get_byte("BtaRustOccupied") == Some(1),
            }),
            "minecraft:timer" => Some(Self::Timer {
                delay: t.get_short("BtaRustDelay").unwrap_or(2) as u16,
                remaining: t.get_short("BtaRustRemaining").unwrap_or(2) as u16,
            }),
            "minecraft:jar_flower" | "FlowerJar" => Some(Self::FlowerJar {
                flower_id: t.get_int("PlantedId").unwrap_or(0) as u16,
                flower_meta: t.get_byte("PlantedData").unwrap_or(0) as u8,
            }),
            // TileEntityJarButterfly: an unregistered colour becomes blue (SAVE-28).
            "minecraft:jar_butterfly" => Some(Self::JarButterfly {
                color: Some(t.get_byte("color").unwrap_or(0) as u8)
                    .filter(|c| *c < 4)
                    .unwrap_or(0),
            }),
            "minecraft:mesh_gold" | "MeshGold" => Some(Self::MeshGold {
                filter: t
                    .get("item")
                    .filter(|_| t.get_byte("hasItem") == Some(1))
                    .and_then(crate::save_state::stack),
            }),
            "minecraft:noteblock" | "Music" => Some(Self::NoteBlock {
                note: t.get_byte("note").unwrap_or(0).clamp(0, 24) as u8,
            }),
            "minecraft:chest" | "Chest" => Some(Self::Chest(decode_slots(t))),
            "minecraft:furnace" | "Furnace" => {
                let [input, fuel, output] = decode_slots(t);
                Some(Self::Furnace(Furnace {
                    input,
                    fuel,
                    output,
                    burn_ticks: ticks("BurnTime"),
                    cook_ticks: ticks("CookTime"),
                    max_burn_ticks: ticks("MaxBurnTime"),
                }))
            }
            "minecraft:furnace_blast" | "BlastFurnace" => Some(Self::BlastFurnace(BlastFurnace {
                slots: decode_slots(t),
                burn_ticks: ticks("BurnTime"),
                cook_ticks: ticks("CookTime"),
                max_burn_ticks: ticks("MaxBurnTime"),
            })),
            "minecraft:trommel" | "Trommel" => Some(Self::Trommel(Trommel {
                slots: decode_slots(t),
                burn_ticks: ticks("BurnTime"),
                cook_ticks: ticks("CookTime"),
                max_burn_ticks: ticks("MaxBurnTime"),
                next_input: t.get_byte("NextInput").unwrap_or(0) as u8 % 4,
            })),
            "minecraft:dispenser" | "Trap" => Some(Self::Dispenser(decode_slots(t))),
            // TileEntitySign keeps at most 15 UTF-16 code units per row (SAVE-26).
            "minecraft:sign" | "Sign" => Some(Self::Sign(std::array::from_fn(|i| {
                let line = t.get_string(&format!("Text{}", i + 1)).unwrap_or("");
                let units: Vec<u16> = line.encode_utf16().take(16).collect();
                if units.len() <= 15 {
                    line.into()
                } else {
                    String::from_utf16_lossy(&units[..15])
                }
            }))),
            "minecraft:statue_stone" => Some(Self::Statue {
                pose: t
                    .get_byte("Pose")
                    .filter(|p| (0..=8).contains(p))
                    .unwrap_or(0) as u8,
                armor: decode_slot_list(t, "Armor"),
                held: t.get("HeldItem").and_then(crate::save_state::stack),
            }),
            // TileEntityMobSpawner.readAdditionalData: `getString` and
            // `getShort` default to "" and 0 (SAVE-27); setMobId turns "none"
            // into no mob and resolves legacy names (SAVE-15).
            "minecraft:mob_spawner" | "MobSpawner" => Some(Self::MobSpawner {
                entity_id: spawner_mob_id(t.get_string("EntityId").unwrap_or("")),
                delay: t.get_short("Delay").unwrap_or(0),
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
            Self::Basket { items } => {
                fields.remove(BASKET_CACHE);
                fields.insert("Items".into(), basket_tags(items, old));
                "minecraft:basket"
            }
            Self::Flag {
                pixels, flipped, ..
            } => {
                let packed = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| {
                        p.iter()
                            .enumerate()
                            .fold(0, |b, (i, v)| b | (v & 3) << (2 * i))
                    })
                    .collect();
                fields.insert("Flip".into(), Tag::Byte(i8::from(*flipped)));
                fields.insert("Colors".into(), Tag::ByteArray(packed));
                "minecraft:flag"
            }
            Self::Activator {
                stack_selector,
                locked_slots,
                ..
            } => {
                fields.insert("LockedSlots".into(), Tag::Short(*locked_slots as i16));
                fields.insert("Selector".into(), Tag::Byte(*stack_selector as i8));
                "minecraft:activator"
            }
            Self::Sensor { range, active } => {
                fields.insert("BtaRustRange".into(), Tag::Int(*range));
                fields.insert("BtaRustActive".into(), Tag::Byte((*active).into()));
                "minecraft:sensor"
            }
            Self::Seat { occupied } => {
                fields.insert("BtaRustOccupied".into(), Tag::Byte((*occupied).into()));
                "minecraft:seat"
            }
            Self::Timer { delay, remaining } => {
                fields.insert("BtaRustDelay".into(), Tag::Short(*delay as i16));
                fields.insert("BtaRustRemaining".into(), Tag::Short(*remaining as i16));
                "minecraft:timer"
            }
            Self::FlowerJar {
                flower_id,
                flower_meta,
            } => {
                fields.insert("PlantedId".into(), Tag::Int(i32::from(*flower_id)));
                fields.insert("PlantedData".into(), Tag::Byte(*flower_meta as i8));
                "minecraft:jar_flower"
            }
            Self::JarButterfly { color } => {
                fields.insert("color".into(), Tag::Byte(*color as i8));
                "minecraft:jar_butterfly"
            }
            Self::MeshGold { filter } => {
                fields.insert("hasItem".into(), Tag::Byte(filter.is_some().into()));
                if let Some(s) = filter {
                    fields.insert(
                        "item".into(),
                        Tag::Compound(crate::save_state::write_stack(*s)),
                    );
                } else {
                    fields.remove("item");
                }
                "minecraft:mesh_gold"
            }
            Self::NoteBlock { note } => {
                fields.insert("note".into(), Tag::Byte((*note).min(24) as i8));
                "minecraft:noteblock"
            }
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
            Self::Statue { pose, armor, held } => {
                fields.insert("Pose".into(), Tag::Byte(*pose as i8));
                let items = armor
                    .iter()
                    .enumerate()
                    .filter_map(|(slot, item)| {
                        let mut entry = crate::save_state::write_stack((*item)?);
                        entry.insert("Slot".into(), Tag::Byte(slot as i8));
                        Some(Tag::Compound(entry))
                    })
                    .collect();
                fields.insert(
                    "Armor".into(),
                    Tag::List {
                        elem_tag: 10,
                        items,
                    },
                );
                if let Some(item) = held {
                    fields.insert(
                        "HeldItem".into(),
                        Tag::Compound(crate::save_state::write_stack(*item)),
                    );
                } else {
                    fields.remove("HeldItem");
                }
                "minecraft:statue_stone"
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
                fields.insert(k.into(), Tag::Short(n));
            }
        }
        if !self.slots().is_empty() {
            let items = self
                .slots()
                .into_iter()
                .enumerate()
                .filter_map(|(slot, s)| {
                    let mut v = crate::save_state::write_stack(s?);
                    v.insert("Slot".into(), Tag::Byte(slot as i8));
                    Some(Tag::Compound(v))
                })
                .collect();
            fields.insert(
                "Items".into(),
                Tag::List {
                    elem_tag: 10,
                    items,
                },
            );
        }
        for (k, t) in [
            ("x", Tag::Int(p.x)),
            ("y", Tag::Int(p.y)),
            ("z", Tag::Int(p.z)),
            ("id", Tag::String(id.into())),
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

/// Java recalculates basket fill and resets the sieve slot on load.
pub(crate) fn strip_tile_state(tile: &mut Tag) {
    let Tag::Compound(fields) = tile else { return };
    let Some(Tag::String(id)) = fields.get("id") else {
        return;
    };
    match id.as_str() {
        "minecraft:basket" | "Basket" => {
            fields.remove(BASKET_CACHE);
        }
        "minecraft:trommel" | "Trommel" => {
            fields.remove("NextInput");
            fields.remove("MaxBurnTime");
        }
        "minecraft:piston_moving" => {
            if let Some(nested) = fields.get_mut("tileEntity") {
                strip_tile_state(nested);
            }
        }
        _ => {}
    }
}

pub(crate) fn decode_slots<const N: usize>(t: &Tag) -> [Option<ItemStack>; N] {
    decode_slot_list(t, "Items")
}

fn decode_slot_list<const N: usize>(t: &Tag, key: &str) -> [Option<ItemStack>; N] {
    let mut out = [None; N];
    for v in t.get_list(key).unwrap_or_default() {
        let index = v.get_byte("Slot").unwrap_or_default() as u8;
        if let Some(slot) = out.get_mut(usize::from(index)) {
            *slot = crate::save_state::stack(v);
        }
    }
    out
}

fn basket_entry(t: &Tag) -> Option<((u16, i16), u32)> {
    Some((
        (
            t.get_short("id")? as u16,
            t.get_short("Damage").unwrap_or(0),
        ),
        u32::try_from(t.get_short("Count")?).ok()?,
    ))
}

pub(crate) const BASKET_CAPACITY: u64 = 1728;

// Only stored when the final rejected pickup left the Java cache stale.
pub(crate) const BASKET_CACHE: &str = "BtaRustBasketUnits";
/// BlockLogicBasket.getFillLevel, in sixteenths above the basket floor.
pub fn basket_fill_level(tile: &Tag, blocks: &crate::BlockTable) -> u8 {
    let fraction = basket_fill(tile, blocks) as f32 / BASKET_CAPACITY as f32;
    (10.0 * fraction.min(1.0)).ceil() as u8
}

pub(crate) fn basket_fill(tile: &Tag, blocks: &crate::BlockTable) -> u64 {
    tile.get_int(BASKET_CACHE).map_or_else(
        || basket_units(tile.get_list("Items").unwrap_or_default(), blocks),
        |n| n as u64,
    )
}

pub(crate) fn basket_units(entries: &[Tag], blocks: &crate::BlockTable) -> u64 {
    entries
        .iter()
        .filter_map(basket_entry)
        .map(|((id, _), count)| u64::from(count) * u64::from(blocks.basket_unit_cost(id)))
        .sum()
}

fn basket_data_matters(entry: &Tag) -> bool {
    entry
        .get("Data")
        .and_then(Tag::as_compound)
        .is_some_and(|data| {
            data.len() > 2 || data.contains_key("State") || data.contains_key("Charges")
        })
}

pub(crate) fn add_basket_stack(entries: &mut Vec<Tag>, stack: ItemStack) {
    let mut fields = crate::save_state::write_stack(stack);
    fields.remove("Expanded");
    fields.remove("Slot");
    fields
        .entry("Data".into())
        .or_insert_with(|| Tag::Compound(Compound::new()));
    fields.insert("Count".into(), Tag::Short(stack.count as i16));
    let incoming = Tag::Compound(fields);
    for entry in entries.iter_mut() {
        if entry.get_short("id") == incoming.get_short("id")
            && entry.get_short("Damage").unwrap_or(0) == incoming.get_short("Damage").unwrap_or(0)
            && (!(basket_data_matters(entry) || basket_data_matters(&incoming))
                || entry.get("Data") == incoming.get("Data"))
        {
            let count = entry.get_short("Count").unwrap_or(0) + stack.count as i16;
            if let Tag::Compound(fields) = entry {
                fields.insert("Count".into(), Tag::Short(count));
            }
            return;
        }
    }
    entries.push(incoming);
}

// Java can store several distinct item tags with the same id and damage.
// Keep each original compound while distributing the new aggregate count.
fn basket_tags(items: &BTreeMap<(u16, i16), u32>, old: Option<&Tag>) -> Tag {
    let mut remaining = items.clone();
    let mut tags = Vec::new();
    for original in old.and_then(|t| t.get_list("Items")).unwrap_or_default() {
        let Some((key, count)) = basket_entry(original) else {
            tags.push(original.clone());
            continue;
        };
        let Some(total) = remaining.get_mut(&key) else {
            continue;
        };
        let kept = count.min(*total);
        if kept > 0 {
            let mut t = original.as_compound().unwrap().clone();
            t.insert("Count".into(), Tag::Short(kept as i16));
            tags.push(Tag::Compound(t));
            *total -= kept;
        }
    }
    for ((id, meta), n) in remaining {
        if n == 0 {
            continue;
        }
        let fields = Compound::from([
            ("Version".into(), Tag::Int(19135)),
            ("Data".into(), Tag::Compound(Compound::new())),
            ("id".into(), Tag::Short(id as i16)),
            ("Damage".into(), Tag::Short(meta)),
            ("Count".into(), Tag::Short(n.min(i16::MAX as u32) as i16)),
        ]);
        tags.push(Tag::Compound(fields));
    }
    Tag::List {
        elem_tag: 10,
        items: tags,
    }
}

/// `EntityDispatcher.Legacy` names and the registered entity each resolves to.
const LEGACY_ENTITY_IDS: [(&str, &str); 35] = [
    ("Item", "minecraft:item"),
    ("Lightning", "minecraft:lightning"),
    ("Painting", "minecraft:painting"),
    ("Arrow", "minecraft:arrow"),
    ("Snowball", "minecraft:snowball"),
    ("Fireball", "minecraft:fireball"),
    ("PrimedTnt", "minecraft:primed_tnt"),
    ("FallingSand", "minecraft:falling_block"),
    ("Minecart", "minecraft:minecart"),
    ("Boat", "minecraft:boat"),
    ("ArmouredZombie", "minecraft:zombie_armored"),
    ("ArrowGolden", "minecraft:arrow_golden"),
    ("Cannonball", "minecraft:cannonball"),
    ("ArrowPurple", "minecraft:arrow_purple"),
    ("Pebble", "minecraft:pebble"),
    ("FireflyCluster", "minecraft:firefly_cluster"),
    ("Mob", "minecraft:mob"),
    ("MobMonster", "minecraft:human"),
    ("Creeper", "minecraft:creeper"),
    ("Skeleton", "minecraft:skeleton"),
    ("Spider", "minecraft:spider"),
    ("Giant", "minecraft:giant"),
    ("Zombie", "minecraft:zombie"),
    ("Slime", "minecraft:slime"),
    ("Ghast", "minecraft:ghast"),
    ("PigZombie", "minecraft:zombie_pigman"),
    ("Snowman", "minecraft:snowman"),
    ("Scorpion", "minecraft:scorpion"),
    ("Pig", "minecraft:pig"),
    ("Sheep", "minecraft:sheep"),
    ("Cow", "minecraft:cow"),
    ("Chicken", "minecraft:chicken"),
    ("Squid", "minecraft:squid"),
    ("Wolf", "minecraft:wolf"),
    ("FlamingArrow", "minecraft:arrow_flaming"),
];

/// `TileEntityMobSpawner.setMobId`: "none" (any case) means no mob, which is
/// saved back as "none"; a legacy name resolves to its registered key.
pub(crate) fn spawner_mob_id(id: &str) -> String {
    if id.eq_ignore_ascii_case("none") {
        return "none".into();
    }
    LEGACY_ENTITY_IDS
        .iter()
        .find(|(legacy, _)| *legacy == id)
        .map_or(id, |(_, key)| key)
        .into()
}
