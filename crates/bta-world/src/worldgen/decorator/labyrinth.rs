//! Branches, corridor segments and rooms share a structure-local random stream.
use super::*;
use bta_core::nbt::NbtTag as Tag;
mod rooms;
use crate::{ItemStack, containers::Container};
const STEPS: [IVec3; 4] = [IVec3::Z, IVec3::NEG_X, IVec3::NEG_Z, IVec3::X];

struct Palette {
    wall: u16,
    moss: u16,
    brick: u16,
    aged_brick: u16,
    slab: u16,
    plate: u16,
}
struct Labyrinth<'a, 'w> {
    c: &'a mut Area<'w>,
    r: &'a mut JavaRandom,
    palette: Palette,
    size: i32,
    dungeons: i32,
    library: bool,
    treasure: bool,
    cold: bool,
    last: Option<(IVec3, usize)>,
    platform: Option<(IVec3, usize)>,
}
pub(super) fn attempt(c: &mut Area, r: &mut JavaRandom, hell: bool) {
    let x = 8 + r.next_int_bounded(16);
    let z = 8 + r.next_int_bounded(16);
    let mut y = height_value(c, x, z) - (2 + r.next_int_bounded(2));
    if r.next_int_bounded(if hell { 10 } else { 5 }) == 0 {
        y -= 30 + r.next_int_bounded(10);
    }
    if r.next_int_bounded(if hell { 512 } else { 700 }) != 0 {
        return;
    }
    let p = IVec3::new(x, y, z);
    c.expand();
    let seed = c.generator.as_ref().map_or(0, |g| g.seed);
    let x = c.x_pos;
    let z = c.z_pos;
    let structure_seed = seed
        .wrapping_add(i64::from(x.wrapping_mul(x)) * 4987142)
        .wrapping_add(i64::from(x) * 5947611)
        .wrapping_add(i64::from(z.wrapping_mul(z)) * 4392871)
        .wrapping_add(i64::from(z) * 389711)
        ^ 75644760;
    let mut local = JavaRandom::new(structure_seed);
    let r = if hell { r } else { &mut local };
    let biome = c.biome_at(p);
    let cold = matches!(biome, TAIGA | TUNDRA | GLACIER);
    let [wall, moss, brick, aged_brick, slab, plate] = if cold {
        [PERMAFROST, 15, 132, 132, 1003, 1103]
    } else if matches!(biome, DESERT | OUTBACK) {
        [30, 30, 123, 123, 142, 1116]
    } else {
        match get(c, p - IVec3::Y * 5) {
            LIMESTONE => [13, 17, 127, 127, 158, 1101],
            GRANITE => [14, 18, 128, 128, 157, 1102],
            BASALT => [12, 16, 126, 126, 159, 1100],
            _ => [10, 11, 121, 122, 144, 492],
        }
    };
    let mut g = Labyrinth {
        c,
        r,
        palette: Palette {
            wall,
            moss,
            brick,
            aged_brick,
            slab,
            plate,
        },
        size: 0,
        dungeons: 0,
        library: false,
        treasure: false,
        cold,
        last: None,
        platform: None,
    };
    if !g.replaceable(p) {
        return;
    }
    g.branch(p);
    if !g.treasure
        && let Some((last, rot)) = g.last
    {
        g.hall(last, Some(rot));
    }
    if let Some((platform, rot)) = g.platform {
        g.statue(platform, rot);
    }
}
impl Labyrinth<'_, '_> {
    fn replaceable(&mut self, p: IVec3) -> bool {
        if p.y <= 11 {
            return false;
        }
        self.c.include_structure_position(p);
        let id = get(self.c, p);
        if id == self.palette.brick
            || id == self.palette.aged_brick
            || matches!(id, PLANKS_OAK | 620 | 100 | 640)
        {
            return false;
        }
        if matches!(id, 500 | 501 | 560) {
            if id == 560
                && self.c.meta(p) & 7 == 1
                && get(self.c, p + IVec3::Y) == self.palette.plate
            {
                self.c.set_notify(p + IVec3::Y, AIR);
            }
            self.c.set_notify(p, AIR);
            return true;
        }
        // Blocks tagged for cave carving, and grass, dirt, stone, sand or moss materials.
        matches!(id, 1..=7 | 10..=18 | 20..=21 | 30 | 40..=46 | 120..=123 | 125..=132 | 135..=137 | 141..=153 | 155..=159 | 161..=170 | 172..=177 | 180 | 200..=202 | 210 | 220..=222 | 225..=226 | 232..=233 | 240..=243 | 250..=251 | 260..=261 | 350..=354 | 360..=364 | 370..=374 | 380..=384 | 390..=394 | 400..=404 | 410..=414 | 420..=422 | 430 | 433..=436 | 438..=440 | 490 | 492 | 560..=561 | 640..=641 | 660..=661 | 670..=671 | 700 | 722 | 740..=741 | 771..=772 | 800..=811 | 820..=824 | 826..=827 | 850..=853 | 860..=867 | 998..=1003 | 1007..=1021 | 1025 | 1032..=1041 | 1048..=1049 | 1053..=1055 | 1065 | 1070..=1071 | 1075..=1082 | 1085..=1092 | 1098 | 1100..=1105 | 1110..=1119)
    }
    fn branch(&mut self, p: IVec3) {
        for x in -2i32..=2 {
            for y in -2..=1 {
                for z in -2i32..=2 {
                    let q = p + IVec3::new(x, y, z);
                    if !self.replaceable(q) {
                        continue;
                    }
                    let x_wall = x.abs() == 2;
                    let z_wall = z.abs() == 2;
                    let block = if x_wall && z_wall {
                        if self.r.next_int_bounded(4) == 0 {
                            self.palette.aged_brick
                        } else {
                            self.palette.brick
                        }
                    } else if x_wall || z_wall || y == -2 {
                        self.palette.moss
                    } else {
                        AIR
                    };
                    self.c.set_notify(q, block);
                    let face = if x_wall {
                        if x < 0 { 5 } else { 4 }
                    } else if z < 0 {
                        3
                    } else {
                        2
                    };
                    self.trap(q, y, block == AIR, face);
                }
            }
        }
        self.extend(p);
    }
    fn trap(&mut self, p: IVec3, dy: i32, hollow: bool, face: u8) {
        if dy == 0 && !hollow && self.r.next_int_bounded(32) == 0 {
            self.c.put_notify(p, 500, face);
            self.dispenser(p - IVec3::Y, face);
        } else if dy == -1 && hollow && self.r.next_int_bounded(64) == 0 {
            self.floor_trap(p);
        }
    }
    fn floor_trap(&mut self, p: IVec3) {
        self.dispenser(p - IVec3::Y, 1);
        set(self.c, p, self.palette.plate);
    }
    fn extend(&mut self, p: IVec3) {
        if self.size >= 10 {
            return;
        }
        self.size += 1;
        let count = 1 + self.r.next_int_bounded(4);
        for _ in 0..count {
            let rot = self.r.next_int_bounded(4) as usize;
            self.corridor(p + STEPS[rot] * 4, rot, 0);
        }
    }
    fn corridor(&mut self, p: IVec3, rot: usize, iteration: i32) {
        for x in -2i32..=2 {
            for y in -2..=1 {
                for z in -2i32..=2 {
                    let q = p + IVec3::new(x, y, z);
                    if !self.replaceable(q) {
                        continue;
                    }
                    let x_wall = x.abs() == 2;
                    let z_wall = z.abs() == 2;
                    if (y == -2 || x_wall || z_wall)
                        && get(self.c, q + IVec3::Y) == AIR
                        && self.r.next_int_bounded(3) > 0
                    {
                        continue;
                    }
                    let mut block = if y == -2 {
                        if self.r.next_int_bounded(3) == 0 {
                            self.palette.moss
                        } else {
                            self.palette.wall
                        }
                    } else if (if rot & 1 == 0 { x_wall } else { z_wall })
                        || IVec3::new(x, 0, z).dot(STEPS[rot]) == 2
                    {
                        self.palette.wall
                    } else {
                        AIR
                    };
                    let hollow = block == AIR;
                    if hollow && !x_wall && !z_wall && y == 1 && self.r.next_int_bounded(20) == 0 {
                        block = 620;
                    }
                    self.c.set_notify(q, block);
                    let face = if rot & 1 == 0 {
                        if x < 0 { 5 } else { 4 }
                    } else if z < 0 {
                        3
                    } else {
                        2
                    };
                    self.trap(q, y, hollow, face);
                }
            }
        }
        if self.r.next_int_bounded(2) == 0 && iteration > 1 {
            if self.r.next_int_bounded(2) == 0 {
                self.branch(p);
            } else {
                self.drop_shaft(p);
            }
        } else if (self.r.next_int_bounded(2) == 0 && iteration > 1 && self.size > 3)
            || (self.size >= 10 && self.dungeons < 1)
        {
            self.create_room(p, rot);
            self.dungeons += 1;
        } else if self.r.next_int_bounded(10) != 0 || iteration <= 1 || self.size <= 5 {
            self.corridor(p + STEPS[rot] * 4, rot, iteration + 1);
        }
    }
    fn create_room(&mut self, p: IVec3, rot: usize) {
        let step = STEPS[rot];
        if !self.replaceable(p + step * 5) {
            return;
        }
        let center = p + step * 4;
        if !self.treasure && self.size == 10 {
            self.treasure = true;
            self.hall(center, Some(rot));
        } else if !self.library && self.r.next_int_bounded(3) == 0 {
            self.library = true;
            self.hall(center, None);
        } else {
            self.dungeon(center, true);
            // Java uses the X displacement for both coordinates in lastDungeon.
            self.last = Some((p + IVec3::new(step.x, 0, step.x) * 4, rot));
        }
    }
    fn drop_shaft(&mut self, p: IVec3) {
        if self.r.next_boolean() {
            self.dungeon(p, false);
        }
        let depth = 10 + self.r.next_int_bounded(10);
        for x in -2i32..=2 {
            for y in -depth..=1 {
                for z in -2i32..=2 {
                    let q = p + IVec3::new(x, y, z);
                    if !self.replaceable(q) {
                        continue;
                    }
                    let block = if x.abs() == 2 || z.abs() == 2 || y == -depth {
                        self.palette.moss
                    } else if x != 0
                        && z != 0
                        && self.r.next_int_bounded(20) == 0
                        && get(self.c, q + IVec3::Y) != self.palette.slab
                    {
                        self.palette.slab
                    } else {
                        AIR
                    };
                    self.c.set_notify(q, block);
                    if x.abs() < 2 && z.abs() < 2 && y == -depth && self.size >= 10 {
                        self.c.set_notify(q + IVec3::Y, 550);
                    }
                }
            }
        }
        self.extend(p - IVec3::Y * (depth - 2));
    }
}

#[cfg(test)]
pub(super) fn test_dungeon(c: &mut Area, r: &mut JavaRandom, p: IVec3) {
    Labyrinth {
        c,
        r,
        palette: Palette {
            wall: 10,
            moss: 11,
            brick: 121,
            aged_brick: 122,
            slab: 144,
            plate: 492,
        },
        size: 0,
        dungeons: 0,
        library: false,
        treasure: false,
        cold: false,
        last: None,
        platform: None,
    }
    .dungeon(p, true);
}
