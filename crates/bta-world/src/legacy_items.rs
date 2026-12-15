//! Item tag migrations of `ItemStack.readFromNBT` and `BasketEntry.read`.

use bta_core::nbt::{Compound, NbtTag as Tag};
use std::borrow::Cow;

/// `ChunkConverter.converters[0]`'s `MappingSimple` targets by 19132 block ID.
/// Zero marks an ID with another mapping or none.
const BLOCKS: [u16; 149] = [
    0, 1, 200, 220, 10, 50, 0, 260, 270, 271, 272, 273, 250, 251, 0, 0, 0, 0, 0, 230, 190, 0, 433,
    560, 30, 530, 610, 541, 542, 521, 620, 0, 322, 520, 522, 110, 523, 330, 331, 340, 341, 432,
    431, 0, 0, 120, 500, 100, 11, 180, 60, 630, 640, 160, 680, 450, 0, 435, 650, 690, 700, 660,
    661, 710, 590, 70, 540, 161, 711, 480, 490, 592, 491, 0, 0, 460, 461, 470, 720, 730, 740, 750,
    760, 770, 780, 80, 791, 800, 810, 820, 830, 792, 840, 510, 511, 0, 570, 121, 122, 123, 124,
    125, 210, 162, 91, 550, 600, 2, 3, 4, 0, 420, 662, 663, 437, 231, 492, 12, 13, 14, 126, 127,
    128, 500, 501, 140, 141, 142, 143, 144, 146, 591, 593, 0, 721, 831, 201, 291, 671, 790, 670,
    801, 5, 20, 129, 163, 145, 222, 221,
];

/// `ChunkConverter.convertBlocksAndMetadata` (19132 to 19133) for one block.
const fn convert_block(id: u16, meta: i8) -> (u16, i8) {
    const fn by_meta(ids: &[u16], meta: i8) -> (u16, i8) {
        if meta >= 0 && (meta as usize) < ids.len() {
            (ids[meta as usize], 0)
        } else {
            (0, 0)
        }
    }
    match id {
        6 => by_meta(&[310, 312, 313, 314], meta),
        14 => by_meta(&[370, 371, 372, 373], meta),
        15 => by_meta(&[360, 361, 362, 363], meta),
        16 => by_meta(&[350, 351, 352, 353], meta),
        17 => by_meta(&[280, 281, 282, 283], meta),
        18 => (by_meta(&[290, 292, 293, 294], meta & 3).0, meta & 12),
        21 => by_meta(&[380, 381, 382, 383], meta),
        31 => by_meta(&[322, 320, 321], meta),
        43 => {
            let (slab, _) = by_meta(&[144, 142, 140, 141, 143], meta);
            (slab, (slab != 0) as i8)
        }
        44 => by_meta(&[144, 142, 140, 141, 143], meta),
        56 => by_meta(&[410, 411, 412, 413], meta),
        73 => by_meta(&[390, 391, 392, 393], meta),
        74 => by_meta(&[400, 401, 402, 403], meta),
        110 => by_meta(&[240, 241, 242, 243], meta),
        _ => match BLOCKS[id as usize] {
            0 => (0, 0),
            block => (block, meta),
        },
    }
}

/// The pre-19135 bucket items and the `State` each stored.
const fn legacy_bucket(id: u16) -> Option<Option<&'static str>> {
    Some(match id {
        16453 => None,
        16454 => Some("minecraft:water"),
        16455 => Some("minecraft:lava"),
        16463 => Some("minecraft:milk"),
        16516 => Some("minecraft:icecream"),
        _ => return None,
    })
}

/// Replace a legacy bucket ID and store its fluid as item data.
pub(crate) fn convert_bucket(id: &mut u16, data: &mut Compound) {
    let Some(state) = legacy_bucket(*id) else {
        return;
    };
    *id = crate::ids::BUCKET_IRON;
    if let Some(state) = state {
        data.insert("State".into(), Tag::String(state.into()));
        data.insert("Charges".into(), Tag::Int(1));
    }
}

/// The current ID, damage and `Data` of a saved stack tag (SAVE-02).
pub(crate) fn read(t: &Tag) -> Option<(u16, i16, Option<Cow<'_, Tag>>)> {
    let mut id = t.get_short("id")? as u16;
    let mut damage = t.get_short("Damage").unwrap_or(0);
    let version = t.get_int("Version").unwrap_or(0);
    if t.get_byte("Expanded").unwrap_or(0) == 0 && (256..=0x7fff).contains(&id) {
        id = id.wrapping_add(16384 - 256);
    }
    // Java fails on an ID past the mapping table; such a stack is kept as is.
    if version < 19133 && usize::from(id) < BLOCKS.len() {
        let (block, meta) = convert_block(id, damage as i8);
        (id, damage) = (block, meta.into());
    }
    let mut data = t.get("Data").map(Cow::Borrowed);
    if version < 19135 && legacy_bucket(id).is_some() {
        let mut fields = t.get_compound("Data").cloned().unwrap_or_default();
        convert_bucket(&mut id, &mut fields);
        data = Some(Cow::Owned(Tag::Compound(fields)));
    }
    // Chest items always became the current ones, whatever their version.
    match id {
        crate::ids::AIR => return None,
        680 => id = 682,
        681 => id = 683,
        _ => {}
    }
    Some((id, damage, data))
}

/// `BasketEntry.read`: baskets keep their own entry codec, which converts
/// only legacy buckets (SAVE-25). Returns whether any entry was rewritten.
pub(crate) fn convert_basket(tile: &mut Compound) -> bool {
    if !matches!(
        tile.get("id"),
        Some(Tag::String(id)) if matches!(id.as_str(), "minecraft:basket" | "Basket")
    ) {
        return false;
    }
    let Some(Tag::List { items, .. }) = tile.get_mut("Items") else {
        return false;
    };
    let mut changed = false;
    for entry in items {
        let version = entry.get_int("Version").unwrap_or(0);
        let Some(mut id) = entry.get_short("id").map(|id| id as u16) else {
            continue;
        };
        if version >= 19135 || legacy_bucket(id).is_none() {
            continue;
        }
        let mut data = entry.get_compound("Data").cloned().unwrap_or_default();
        convert_bucket(&mut id, &mut data);
        if let Tag::Compound(fields) = entry {
            fields.insert("id".into(), Tag::Short(id as i16));
            fields.insert("Data".into(), Tag::Compound(data));
            fields.insert("Version".into(), Tag::Int(19135));
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{containers::Container, save_state::stack};

    fn tag(id: i16, damage: i16, version: Option<i32>, expanded: bool) -> Tag {
        let mut fields = Compound::from([
            ("id".into(), Tag::Short(id)),
            ("Count".into(), Tag::Byte(1)),
            ("Damage".into(), Tag::Short(damage)),
        ]);
        if let Some(v) = version {
            fields.insert("Version".into(), Tag::Int(v));
        }
        if expanded {
            fields.insert("Expanded".into(), Tag::Byte(1));
        }
        Tag::Compound(fields)
    }

    /// SAVE-02: `ItemStack.readFromNBT` expansion, block table and chests.
    #[test]
    fn legacy_item_and_bucket_migrations() {
        {
            let read = |id, damage, version, expanded| {
                stack(&tag(id, damage, version, expanded)).map(|s| (s.id, s.native_damage()))
            };
            // Unexpanded item IDs shift past the block table.
            assert_eq!(read(256, 7, None, false), Some((16384, 7)));
            // 19132 block IDs: simple, metadata-to-ID, leaves and double slabs.
            assert_eq!(read(4, 0, None, false), Some((10, 0)));
            assert_eq!(read(17, 1, None, false), Some((281, 0)));
            assert_eq!(read(18, 9, None, false), Some((292, 8)));
            assert_eq!(read(43, 2, None, false), Some((140, 1)));
            assert_eq!(read(54, 0, None, false), Some((682, 0)));
            assert_eq!(read(95, 0, None, false), None);
            // Newer tags keep their block IDs.
            assert_eq!(read(4, 3, Some(19133), true), Some((4, 3)));
            assert_eq!(read(681, 5, Some(19135), true), Some((683, 5)));
            assert_eq!(read(16384, 7, Some(19135), true), Some((16384, 7)));
        }
        {
            for (id, state) in [
                (16453, None),
                (16454, Some("minecraft:water")),
                (16455, Some("minecraft:lava")),
                (16463, Some("minecraft:milk")),
                (16516, Some("minecraft:icecream")),
            ] {
                let bucket = stack(&tag(id, 0, Some(19134), true)).unwrap();
                assert_eq!(bucket.id, crate::ids::BUCKET_IRON);
                let saved = Tag::Compound(crate::save_state::write_stack(bucket));
                let data = saved.get("Data");
                assert_eq!(data.and_then(|d| d.get_string("State")), state);
                assert_eq!(
                    data.and_then(|d| d.get_int("Charges")),
                    state.is_some().then_some(1)
                );
                // The same ID in a current tag is left alone.
                assert_eq!(stack(&tag(id, 0, Some(19135), true)).unwrap().id, id as u16);
            }
        }
        {
            let entry = |id: i16, version: i32| {
                Tag::compound([
                    ("id", Tag::Short(id)),
                    ("Damage", Tag::Short(0)),
                    ("Count", Tag::Short(1)),
                    ("Version", Tag::Int(version)),
                ])
            };
            let mut tile = Compound::from([
                ("id".into(), Tag::String("minecraft:basket".into())),
                (
                    "Items".into(),
                    Tag::List {
                        elem_tag: 10,
                        items: vec![entry(16454, 19134), entry(17, 0), entry(16455, 19135)],
                    },
                ),
            ]);
            convert_basket(&mut tile);
            let tile = Tag::Compound(tile);
            let items = tile.get_list("Items").unwrap();
            assert_eq!(items[0].get_short("id"), Some(16562));
            assert_eq!(
                items[0].get("Data").unwrap().get_string("State"),
                Some("minecraft:water")
            );
            assert_eq!(items[1], entry(17, 0));
            assert_eq!(items[2], entry(16455, 19135));
            let Some(Container::Basket { items }) = Container::decode(&tile) else {
                panic!("basket");
            };
            assert_eq!(items[&(crate::ids::BUCKET_IRON, 0)], 1);
        }
    }
}
