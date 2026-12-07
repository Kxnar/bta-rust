use super::*;
use crate::{BlockPos, ItemStack, containers::Container};
use bta_core::nbt::NbtTag as Tag;

// The last weight (239) is the empty result. Each record has its own unit weight.
const LOOT: &[(u16, u16, u16)] = &[
    (16457, 100, 1),
    (16393, 100, 4),
    (16425, 100, 1),
    (16424, 100, 4),
    (16417, 100, 4),
    (16415, 100, 4),
    (16562, 100, 1),
    (16450, 1, 1),
    (16459, 50, 4),
    (18384, 1, 1),
    (18385, 1, 1),
    (18386, 1, 1),
    (18387, 1, 1),
    (18388, 1, 1),
    (18389, 1, 1),
    (18390, 1, 1),
    (18391, 1, 1),
    (18392, 1, 1),
    (317, 100, 1),
    (230, 100, 4),
    (16480, 100, 4),
    (16388, 100, 1),
    (0, 239, 0),
];
fn chest(r: &mut JavaRandom, pos: BlockPos) -> Tag {
    let mut slots = [None; 27];
    for _ in 0..8 {
        let mut roll = r.next_double() * 1399.;
        for &(item, weight, max) in LOOT {
            roll -= f64::from(weight);
            if roll <= 0. {
                if item != 0 {
                    let count = if max == 1 {
                        1
                    } else {
                        1 + r.next_int_bounded(i32::from(max)) as u16
                    };
                    slots[r.next_int_bounded(27) as usize] = Some(ItemStack::new(item, count));
                }
                break;
            }
        }
    }
    Container::Chest(slots).encode(pos, None)
}
fn solid(id: u16) -> bool {
    !matches!(id,AIR | 270..=273 | 310..=345 | SUGARCANE | OVERLAY_PEBBLES)
}
pub(super) fn chest_direction(c: &Area, p: IVec3) -> u8 {
    let west = solid(get(c, p - IVec3::X));
    let east = solid(get(c, p + IVec3::X));
    if west && !east {
        1
    } else if east && !west {
        3
    } else if solid(get(c, p - IVec3::Z)) && !solid(get(c, p + IVec3::Z)) {
        2
    } else {
        0
    }
}
pub(super) fn place(c: &mut Area, r: &mut JavaRandom, p: IVec3, walls: u16, floor: u16) {
    let rx = 2 + r.next_int_bounded(2);
    let rz = 2 + r.next_int_bounded(2);
    let xs = -rx - 1..=rx + 1;
    let zs = -rz - 1..=rz + 1;
    let mut doors = 0;
    for x in xs.clone() {
        for z in zs.clone() {
            let q = p + IVec3::new(x, 0, z);
            if !solid(get(c, q - IVec3::Y)) || !solid(get(c, q + 4 * IVec3::Y)) {
                return;
            }
            if (x.abs() == rx + 1 || z.abs() == rz + 1)
                && get(c, q) == AIR
                && get(c, q + IVec3::Y) == AIR
            {
                doors += 1;
            }
        }
    }
    if !(1..=5).contains(&doors) {
        return;
    }
    for x in xs {
        for y in (-1..=3).rev() {
            for z in zs.clone() {
                let q = p + IVec3::new(x, y, z);
                if (x.abs() < rx + 1 && z.abs() < rz + 1 && y >= 0) || !solid(get(c, q - IVec3::Y))
                {
                    set(c, q, AIR);
                } else if solid(get(c, q)) {
                    set(
                        c,
                        q,
                        if y == -1 && r.next_int_bounded(4) != 0 {
                            floor
                        } else {
                            walls
                        },
                    );
                }
            }
        }
    }
    for _ in 0..2 {
        for _ in 0..3 {
            let q = p + IVec3::new(
                r.next_int_bounded(rx * 2 + 1) - rx,
                0,
                r.next_int_bounded(rz * 2 + 1) - rz,
            );
            if get(c, q) != AIR || neighbors(q).filter(|&v| solid(get(c, v))).count() != 1 {
                continue;
            }
            c.put(q, CHEST_PLANKS_OAK, chest_direction(c, q));
            let pos = c.world_pos(q);
            c.tile_entity(q, CHEST_PLANKS_OAK, chest(r, pos));
            break;
        }
    }
    set(c, p, 640);
    let roll = r.next_double() * 4.;
    let mob = if roll <= 1. {
        "minecraft:skeleton"
    } else if roll <= 3. {
        "minecraft:zombie"
    } else {
        "minecraft:spider"
    };
    let pos = c.world_pos(p);
    c.tile_entity(
        p,
        640,
        Tag::compound([
            ("id", Tag::String("minecraft:mob_spawner".into())),
            ("EntityId", Tag::String(mob.into())),
            ("Delay", Tag::Short(20)),
            ("x", Tag::Int(pos.x)),
            ("y", Tag::Int(pos.y)),
            ("z", Tag::Int(pos.z)),
        ]),
    );
}
pub(super) fn populate(c: &mut Area, r: &mut JavaRandom, height: i32) {
    for _ in 0..8 * height / 128 {
        let p = IVec3::new(
            8 + r.next_int_bounded(16),
            r.next_int_bounded(height),
            8 + r.next_int_bounded(16),
        );
        let (walls, floor) = if r.next_int_bounded(2) == 0 {
            (120, 120)
        } else {
            match get(c, p) {
                LIMESTONE => (13, 17),
                GRANITE => (14, 18),
                BASALT => (12, 16),
                _ => (10, 11),
            }
        };
        place(c, r, p, walls, floor);
    }
    labyrinth::attempt(c, r, false);
}
