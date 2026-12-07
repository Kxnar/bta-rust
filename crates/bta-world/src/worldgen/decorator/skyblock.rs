use super::*;
use crate::{ItemStack, containers::Container};
use bta_core::nbt::NbtTag as Tag;
pub(super) fn populate(c: &mut Area) {
    let at = |x, y, z| IVec3::new(x & 15, y, z & 15);
    let owner = (c.x_pos, c.z_pos);
    let nether = c.world_type.is_nether();
    if !nether && owner == (-1, 0) {
        trees::starter_oak(c, at(-1, 67, 1));
    }
    if nether {
        if owner == (0, 0) {
            for z in 0..=1 {
                for y in 66..=68 {
                    c.put(at(2, y, z), PORTAL_NETHER, 1);
                }
            }
            set(c, at(1, 66, 0), MUSHROOM_BROWN);
        }
        if owner == (-1, 0) {
            set(c, at(-1, 66, 1), MUSHROOM_RED);
        }
    }
    let (pos, facing, loot): (_, _, &[(u16, u16)]) = match (nether, owner) {
        (false, (0, -1)) => (at(4, 67, -3), 3, &[(16562, 1), (ICE, 1)]),
        (false, (-5, 0)) => (at(-67, 67, 0), 1, &[(OBSIDIAN, 14), (16530, 1)]),
        (true, (0, -1)) => (at(1, 66, -1), 3, &[(313, 1), (16466, 1), (ICE, 1)]),
        _ => return,
    };
    let mut slots = [None; 27];
    for (i, &(id, n)) in loot.iter().enumerate() {
        slots[i] = Some(ItemStack::new(id, n));
    }
    let mut tag = Container::Chest(slots).encode(c.world_pos(pos), None);
    if !nether
        && owner == (0, -1)
        && let Tag::Compound(fields) = &mut tag
        && let Some(Tag::List { items, .. }) = fields.get_mut("Items")
        && let Tag::Compound(bucket) = &mut items[0]
    {
        bucket.insert(
            "Data".into(),
            Tag::compound([
                ("State", Tag::String("minecraft:lava".into())),
                ("Charges", Tag::Int(1)),
            ]),
        );
    }
    c.put(pos, CHEST_PLANKS_OAK, facing);
    c.tile_entity(pos, CHEST_PLANKS_OAK, tag);
}
