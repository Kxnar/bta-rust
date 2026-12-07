use super::*;

// Item id, weight, minimum/maximum count and minimum/maximum damage.
const CHEST_LOOT: &[(u16, f64, i32, i32, i32, i32)] = &[
    (16393, 100.0, 1, 6, 0, 0),
    (16394, 100.0, 1, 4, 0, 0),
    (16417, 100.0, 3, 8, 0, 0),
    (16392, 2.0, 1, 4, 0, 0),
    (16450, 1.0, 1, 1, 0, 0),
    (16459, 100.0, 1, 4, 0, 0),
    (18384, 1.0, 1, 1, 0, 0),
    (18385, 1.0, 1, 1, 0, 0),
    (18386, 1.0, 1, 1, 0, 0),
    (18387, 1.0, 1, 1, 0, 0),
    (18388, 1.0, 1, 1, 0, 0),
    (18389, 1.0, 1, 1, 0, 0),
    (18390, 1.0, 1, 1, 0, 0),
    (18391, 1.0, 1, 1, 0, 0),
    (18392, 1.0, 1, 1, 0, 0),
    (16388, 100.0, 1, 1, 0, 0),
    (230, 100.0, 1, 4, 0, 0),
    (16506, 0.5, 1, 1, 0, 0),
    (16502, 4.5, 1, 1, 0, 0),
    (16430, 20.0, 1, 1, 109, 218),
    (16431, 20.0, 1, 1, 120, 240),
    (16432, 20.0, 1, 1, 116, 232),
    (16433, 20.0, 1, 1, 112, 225),
    (16557, 20.0, 1, 1, 120, 240),
    (16499, 10.0, 1, 1, 0, 0),
    (0, 892.0, 1, 1, 0, 0),
];
const DISPENSER_LOOT: &[(u16, f64, i32, i32, i32, i32)] = &[
    (16390, 300.0, 5, 7, 0, 0),
    (16507, 10.0, 1, 1, 0, 0),
    (16505, 0.5, 1, 1, 0, 0),
    (0, 289.5, 1, 1, 0, 0),
];
fn roll(r: &mut JavaRandom, dispenser: bool) -> Option<ItemStack> {
    let table = if dispenser {
        DISPENSER_LOOT
    } else {
        CHEST_LOOT
    };
    let total: f64 = table.iter().map(|e| e.1).sum();
    let mut choice = r.next_double() * total;
    for &(id, weight, lo, hi, low_meta, high_meta) in table {
        choice -= weight;
        if choice <= 0. {
            return (id != 0).then(|| ItemStack {
                id,
                count: (if hi > lo {
                    lo + r.next_int_bounded(hi - lo + 1)
                } else {
                    lo
                }) as u16,
                meta: (if high_meta > low_meta {
                    low_meta + r.next_int_bounded(high_meta - low_meta + 1)
                } else {
                    0
                }) as i16,
            });
        }
    }
    None
}
fn entity(key: &str, p: BlockPos) -> bta_core::nbt::Compound {
    [
        ("id".into(), Tag::String(key.into())),
        ("x".into(), Tag::Int(p.x)),
        ("y".into(), Tag::Int(p.y)),
        ("z".into(), Tag::Int(p.z)),
    ]
    .into()
}
impl Labyrinth<'_> {
    pub(super) fn dispenser(&mut self, p: IVec3, face: u8) {
        self.c.put(p, 560, face);
        let mut slots = [None; 9];
        for _ in 0..3 {
            if let Some(item) = roll(self.r, true) {
                slots[self.r.next_int_bounded(9) as usize] = Some(item);
            }
        }
        let items = slots
            .into_iter()
            .enumerate()
            .filter_map(|(slot, item)| {
                let mut fields = crate::save_state::write_stack(item?, None);
                fields.insert("Slot".into(), Tag::Byte(slot as i8));
                Some(Tag::Compound(fields))
            })
            .collect();
        let mut fields = entity("minecraft:dispenser", self.c.world_pos(p));
        fields.insert(
            "Items".into(),
            Tag::List {
                elem_tag: 10,
                items,
            },
        );
        self.c.tile_entity(p, 560, Tag::Compound(fields));
    }
    pub(super) fn dungeon(&mut self, p: IVec3, spawn: bool) {
        if p.y < 10 {
            return;
        }
        for x in -4i32..=4 {
            for y in -2..=2 {
                for z in -4i32..=4 {
                    let q = p + IVec3::new(x, y, z);
                    if self.replaceable(q) {
                        let block = if x.abs() == 4 || z.abs() == 4 {
                            self.palette.moss
                        } else if y == -2 {
                            if self.r.next_int_bounded(5) == 0 {
                                self.palette.moss
                            } else {
                                self.palette.wall
                            }
                        } else {
                            AIR
                        };
                        self.c.set_notify(q, block);
                    }
                }
            }
        }
        let chest = p + IVec3::new(
            self.r.next_int_bounded(3) - 3,
            -1,
            self.r.next_int_bounded(3) - 3,
        );
        if self.replaceable(chest - IVec3::Y) {
            let mut slots = [None; 27];
            for _ in 0..10 {
                if let Some(item) = roll(self.r, false) {
                    slots[self.r.next_int_bounded(27) as usize] = Some(item);
                }
            }
            self.c.put(
                chest,
                CHEST_PLANKS_OAK,
                dungeon::chest_direction(self.c, chest),
            );
            let tag = Container::Chest(slots).encode(self.c.world_pos(chest), None);
            self.c.tile_entity(chest, CHEST_PLANKS_OAK, tag);
        }
        if spawn {
            let q = p - IVec3::Y;
            let choice = self.r.next_double() * 4.;
            let id = if choice <= 1. {
                "minecraft:skeleton"
            } else if choice <= 2. {
                "minecraft:zombie"
            } else if self.cold && choice <= 3. {
                "minecraft:snowman"
            } else {
                "minecraft:zombie_armored"
            };
            set(self.c, q, 640);
            let mut fields = entity("minecraft:mob_spawner", self.c.world_pos(q));
            fields.insert("EntityId".into(), Tag::String(id.into()));
            fields.insert("Delay".into(), Tag::Short(20));
            self.c.tile_entity(q, 640, Tag::Compound(fields));
        }
    }
    pub(super) fn hall(&mut self, p: IVec3, trophy: Option<usize>) {
        if p.y < 10 {
            return;
        }
        let radius = if trophy.is_some() { 8 } else { 10 };
        let ceiling = if trophy.is_some() { 6 } else { 3 };
        for x in -radius..=radius {
            for y in -2..=ceiling {
                for z in -radius..=radius {
                    let q = p + IVec3::new(x, y, z);
                    if !self.replaceable(q) {
                        continue;
                    }
                    let mut meta = 0;
                    let x_wall = x.abs() == radius;
                    let z_wall = z.abs() == radius;
                    let block = if x_wall || z_wall {
                        if (if x_wall { z + radius } else { x + radius }) % 4 == 0 {
                            self.palette.brick
                        } else {
                            self.palette.moss
                        }
                    } else if y == -2 {
                        let block = if x.abs() < 2 || z.abs() < 2 {
                            if trophy.is_none() {
                                PLANKS_OAK
                            } else if x == 0 || z == 0 {
                                if self.cold {
                                    OBSIDIAN
                                } else {
                                    FLUID_LAVA_FLOWING
                                }
                            } else {
                                meta = 1;
                                self.palette.slab
                            }
                        } else if self.r.next_int_bounded(5) == 0 {
                            self.palette.moss
                        } else {
                            self.palette.wall
                        };
                        if x.abs() < 3 && z.abs() < 3 {
                            meta = 0;
                            self.palette.moss
                        } else {
                            block
                        }
                    } else if y == ceiling {
                        if self.r.next_int_bounded(5) == 0 {
                            self.palette.moss
                        } else {
                            self.palette.wall
                        }
                    } else if trophy.is_none()
                        && (x + radius) % 4 != 0
                        && (z + radius) % 2 == 0
                        && x.abs() >= 2
                        && z != 0
                        && y < 2
                    {
                        if (x + radius) % 2 == 0 {
                            100
                        } else if self.r.next_int_bounded(5) == 0 {
                            LOG_OAK_MOSSY
                        } else {
                            LOG_OAK
                        }
                    } else {
                        if trophy.is_none()
                            && y == -1
                            && x.abs().min(z.abs()) >= 2
                            && self.r.next_int_bounded(64) == 0
                        {
                            self.floor_trap(q);
                            continue;
                        }
                        AIR
                    };
                    self.c.put(
                        q,
                        if x.abs() == 2 && z.abs() == 2 {
                            self.palette.brick
                        } else {
                            block
                        },
                        meta,
                    );
                }
            }
        }
        if let Some(rot) = trophy {
            self.platform = Some((p, rot));
        } else {
            self.drop_shaft(p);
        }
    }
    pub(super) fn statue(&mut self, p: IVec3, rot: usize) {
        for x in -1..=1 {
            for z in -1..=1 {
                self.c.put(
                    p + IVec3::new(x, -1, z),
                    self.palette.slab,
                    u8::from(x == 0 && z == 0),
                );
            }
        }
        let meta = [8, 12, 0, 4][rot];
        self.c.put(p, 1020, meta);
        self.c.put(p + IVec3::Y, 1021, meta);
        let (id, slot) = if self.cold { (16527, 3) } else { (16501, 1) };
        let mut armor = crate::save_state::write_stack(ItemStack::new(id, 1), None);
        armor.insert("Slot".into(), Tag::Byte(slot));
        let mut fields = entity("minecraft:statue_stone", self.c.world_pos(p));
        fields.insert("Pose".into(), Tag::Byte(5));
        fields.insert(
            "Armor".into(),
            Tag::List {
                elem_tag: 10,
                items: vec![Tag::Compound(armor)],
            },
        );
        self.c.tile_entity(p, 1020, Tag::Compound(fields));
    }
}
