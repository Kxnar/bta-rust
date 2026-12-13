//! Java's `World.setBlock` callbacks while `scheduledUpdatesAreImmediate` is set.
//! Every write runs `onRemoved`, the sky column update, then `onPlacedByWorld`.
//! The notifying writes follow with `onNeighborChanged` in `NeighborUpdates.diamondD1` order.
use super::traits::*;
use super::*;

const FIRE_SULFURIC: u16 = 634;
const ACID_FLOWING: u16 = 1062;
const MAGMA: u16 = 801;
const BRIMTHAW: u16 = 1092;
const BRIMSTONE: u16 = 1086;
const SULFUR: u16 = 1098;
const VENT: u16 = 1025;
const GROWTH: u16 = 825;

/// `NeighborUpdates.D1_OFFSETS`.
const D1: [IVec3; 6] = [
    IVec3::NEG_X,
    IVec3::X,
    IVec3::NEG_Y,
    IVec3::Y,
    IVec3::NEG_Z,
    IVec3::Z,
];
/// `BlockLogicFluid.CHECK_HARDEN_DIRECTIONS`.
const HARDEN: [IVec3; 5] = [IVec3::NEG_Z, IVec3::Z, IVec3::NEG_X, IVec3::X, IVec3::Y];

#[derive(Clone, Copy, PartialEq)]
enum Fluid {
    Water,
    Lava,
    Acid,
}
fn fluid(id: u16) -> Option<Fluid> {
    Some(match id {
        270 | 271 => Fluid::Water,
        272 | 273 => Fluid::Lava,
        1062 | 1063 => Fluid::Acid,
        _ => return None,
    })
}
/// `BlockLogicFlower` survival, including the subclasses that only need an opaque floor.
fn flower(id: u16) -> bool {
    matches!(id, 310..=323 | 330..=341 | 690..=691 | 1030..=1031 | 1060..=1061)
}

impl Area<'_> {
    /// `World.setBlockTypeData`: no neighbor notification.
    pub(crate) fn put(&mut self, p: IVec3, id: u16, meta: u8) -> bool {
        if self.locate(p).is_none() {
            return false;
        }
        let previous = self.block(p);
        let previous_meta = self.meta(p);
        if previous == id && previous_meta == meta {
            return false;
        }
        self.write(p, id, meta);
        // `BlockLogicLog.onRemoved` and `BlockLogicLeavesBase.onRemoved`.
        match previous {
            280..=287 => self.mark_decay(p, 4),
            290..=300 if !self.disable_leaf_decay => self.mark_decay(p, 1),
            _ => {}
        }
        self.placed(p, id);
        true
    }
    /// `World.setBlockTypeDataNotify`.
    pub(crate) fn put_notify(&mut self, p: IVec3, id: u16, meta: u8) {
        if self.put(p, id, meta) {
            self.notify_neighbors(p);
        }
    }
    /// `World.setBlockTypeNotify`.
    pub(crate) fn set_notify(&mut self, p: IVec3, id: u16) {
        self.put_notify(p, id, 0);
    }
    fn mark_decay(&mut self, p: IVec3, radius: i32) {
        if !self.neighborhood_loaded(p, radius + 1) {
            return;
        }
        for x in -radius..=radius {
            for y in -radius..=radius {
                for z in -radius..=radius {
                    let q = p + IVec3::new(x, y, z);
                    let leaf = self.block(q);
                    if matches!(leaf, 290..=300) {
                        let meta = self.meta(q);
                        if meta & 9 == 0 {
                            self.write(q, leaf, meta | 8);
                        }
                    }
                }
            }
        }
    }
    fn placed(&mut self, p: IVec3, id: u16) {
        match id {
            270..=273 | 1062..=1063 => {
                if !self.harden(p) && matches!(id, 270 | 272 | 1062) {
                    self.schedule(p, id);
                }
            }
            SAND | GRAVEL | MUD | MUD_BAKED => self.schedule(p, id),
            // BlockLogicMagma and BlockLogicSulfur vary their delay before scheduling.
            MAGMA | BRIMTHAW | SULFUR => self.schedule_varied(p, id),
            CACTUS => self.neighbor_changed(p),
            FIRE | FIRE_SULFURIC => {
                if has(self.block(p - IVec3::Y), OPAQUE) {
                    self.schedule(p, id);
                } else {
                    self.set_notify(p, AIR);
                }
            }
            VENT => {
                let tag = bta_core::nbt::NbtTag::Compound(entity(
                    "minecraft:thermal_vent",
                    self.world_pos(p),
                ));
                self.tile_entity(p, id, tag);
                let state = if self.block(p - IVec3::Y) == VENT {
                    self.callback_rng.next_int_bounded(4) as u8
                } else {
                    0
                };
                self.write(p, id, state);
            }
            _ => {}
        }
    }
    fn schedule_varied(&mut self, p: IVec3, id: u16) {
        self.callback_rng.next_int_bounded(5);
        self.callback_rng.next_int_bounded(5);
        self.schedule(p, id);
    }
    fn schedule(&mut self, p: IVec3, id: u16) {
        if !self.immediate_updates || !self.immediate_tick(p, id) {
            return;
        }
        match id {
            270 | 272 | 1062 => self.flow(p, id),
            SAND | GRAVEL => self.fall(p, id, |b| has(b, OVERWRITE)),
            MUD | MUD_BAKED => self.mud(p, id),
            MAGMA | BRIMTHAW => {
                let (melts, stops, result) = if id == MAGMA {
                    (Fluid::Lava, Fluid::Acid, FLUID_LAVA_FLOWING)
                } else {
                    (Fluid::Acid, Fluid::Lava, ACID_FLOWING)
                };
                let around = D1.map(|d| fluid(self.block(p + d)));
                if around.contains(&Some(melts))
                    && !around.contains(&Some(Fluid::Water))
                    && !around.contains(&Some(stops))
                {
                    self.set_notify(p, result);
                }
            }
            FIRE | FIRE_SULFURIC => {
                let meta = self.meta(p);
                let age = self.callback_rng.next_int_bounded(3) / 2;
                self.write(p, id, meta + if meta < 15 { age as u8 } else { 0 });
                if nether::infinite_burn(self.block(p - IVec3::Y), id) {
                    for bound in [300, 300, 250, 250, 300, 300] {
                        self.callback_rng.next_int_bounded(bound);
                    }
                }
            }
            _ => {}
        }
    }
    /// `BlockLogicFallingBlock.tryToFall` with `fallInstantly`. The block replaces its landing.
    fn fall(&mut self, p: IVec3, id: u16, passes: fn(u16) -> bool) {
        let mut landing = p - IVec3::Y;
        if !passes(self.block(landing)) {
            return;
        }
        self.set_notify(p, AIR);
        while landing.y > 0 && passes(self.block(landing)) {
            landing.y -= 1;
        }
        if landing.y > 0 {
            self.set_notify(landing, id);
        }
    }
    /// `BlockLogicMud.updateTick`.
    fn mud(&mut self, p: IVec3, id: u16) {
        let hot = self.world_type.is_nether() || self.world_type == crate::WorldType::OverworldHell;
        let near = |area: &Self, range: i32, test: fn(u16) -> bool| {
            (-range..=range).any(|x| {
                (-range..=range)
                    .any(|y| (-range..=range).any(|z| test(area.block(p + IVec3::new(x, y, z)))))
            })
        };
        let lava = near(self, 1, |b| fluid(b) == Some(Fluid::Lava));
        if id == MUD_BAKED {
            if !hot
                && !lava
                && (near(self, 1, is_water)
                    || (near(self, 3, is_water) && near(self, 1, |b| b == MUD)))
            {
                self.set_notify(p, MUD);
            }
        } else if hot || lava {
            self.callback_rng.next_float();
            self.callback_rng.next_float();
            self.set_notify(p, MUD_BAKED);
        } else if self.neighborhood_loaded(p, 32) {
            // Mud ignores `fallInstantly`. A falling entity carries it to the next floor.
            let mut floor = p - IVec3::Y;
            if mud_falls(self.block(floor)) {
                self.set_notify(p, AIR);
                while floor.y >= 0 && mud_falls(self.block(floor)) {
                    floor.y -= 1;
                }
                if floor.y >= 0 {
                    self.set_notify(floor + IVec3::Y, MUD);
                }
            }
        } else {
            self.fall(p, id, mud_falls);
        }
    }
    pub(super) fn notify_neighbors(&mut self, p: IVec3) {
        for d in D1 {
            self.neighbor_changed(p + d);
        }
    }
    /// `Block.onNeighborChanged`.
    fn neighbor_changed(&mut self, p: IVec3) {
        let id = self.block(p);
        // Stone, soil, wood and leaves have no callback.
        if matches!(id, 0..=51 | 200..=222 | 240..=243 | 260..=261 | 280..=300 | 350..=440) {
            return;
        }
        let below = p - IVec3::Y;
        match id {
            270 | 272 | 1062 => {
                if !self.harden(p) {
                    self.schedule(p, id);
                }
            }
            271 | 273 | 1063 => {
                if !self.harden(p) {
                    let meta = self.meta(p);
                    self.put(p, id - 1, meta);
                    self.schedule(p, id - 1);
                }
            }
            SAND | GRAVEL | MUD | MUD_BAKED => self.schedule(p, id),
            MAGMA | BRIMTHAW | SULFUR => self.schedule_varied(p, id),
            324 => {
                if !is_water(self.block(below)) || self.meta(below) != 0 {
                    self.put(p, AIR, 0);
                }
            }
            CACTUS => {
                if !plants::cactus_can_stay(self, p) {
                    self.drop_items(1);
                    self.set_notify(p, AIR);
                }
            }
            SUGARCANE => {
                if !plants::cane_can_stay(self, p) {
                    self.drop_items(1);
                    self.set_notify(p, AIR);
                }
            }
            LAYER_SNOW | 721 | 723 | OVERLAY_PEBBLES => {
                if !has(self.block(below), SUPPORTS) {
                    if id == OVERLAY_PEBBLES {
                        self.drop_items(i32::from(self.meta(p) & 3) + 1);
                    }
                    self.set_notify(p, AIR);
                }
            }
            FIRE | FIRE_SULFURIC => {
                if !has(self.block(below), OPAQUE) {
                    self.set_notify(p, AIR);
                }
            }
            VENT => {
                if self.block(below) != VENT && self.meta(p) & 7 != 0 {
                    self.write(p, VENT, 0);
                }
            }
            GROWTH => self.growth_changed(p),
            _ if flower(id) && !plants::can_stay(self, p, id) => {
                match id {
                    DEADBUSH => {
                        let sticks = self.callback_rng.next_int_bounded(3);
                        self.drop_items(sticks);
                    }
                    1030 => {
                        let drops = self.callback_rng.next_int_bounded(4) == 0;
                        self.drop_items(i32::from(drops));
                    }
                    1060..=1061 => {
                        let pebbles = 1 + self.callback_rng.next_int_bounded(2);
                        let coal = self.callback_rng.next_int_bounded(4) == 0;
                        self.drop_items(pebbles + i32::from(coal));
                    }
                    330..=335 => self.drop_items(i32::from(self.meta(p) >> 5 & 3) + 1),
                    310..=319 | 340..=341 => self.drop_items(1),
                    _ => {}
                }
                self.set_notify(p, AIR);
            }
            _ => {}
        }
    }
    /// `World.dropItem` scatters every dropped stack with three shared-random doubles.
    fn drop_items(&mut self, count: i32) {
        for _ in 0..3 * count {
            self.callback_rng.next_double();
        }
    }
    fn growth_changed(&mut self, p: IVec3) {
        const SIDES: [IVec3; 6] = [
            IVec3::NEG_Y,
            IVec3::Y,
            IVec3::NEG_Z,
            IVec3::Z,
            IVec3::NEG_X,
            IVec3::X,
        ];
        let meta = self.meta(p);
        let Some(&dir) = SIDES.get(usize::from(meta & 7)) else {
            return;
        };
        let anchor = p - dir;
        let stays = if meta & 24 == 16 {
            self.block(anchor) == GROWTH && self.meta(anchor) & 24 == 8
        } else {
            has(self.block(anchor), OPAQUE)
        };
        if !stays {
            self.set_notify(p, AIR);
        } else if meta & 24 == 8 && self.meta(p + dir) & 24 != 16 {
            self.put_notify(p, GROWTH, meta & 7);
        }
    }
    /// `BlockLogicFluid.checkForHarden`. Returns true when the fluid was replaced.
    fn harden(&mut self, p: IVec3) -> bool {
        use Fluid::*;
        let Some(own) = fluid(self.block(p)) else {
            return false;
        };
        let nether = self.world_type.is_nether();
        let data = self.meta(p) & 15;
        for d in HARDEN {
            let Some(other) = fluid(self.block(p + d)) else {
                continue;
            };
            // Four rock tiers by flow depth: source, up to 2, up to 4, beyond.
            let tier = |rock: [u16; 4]| {
                rock[match data {
                    0 => 0,
                    1..=2 => 1,
                    3..=4 => 2,
                    _ => 3,
                }]
            };
            let source = |a, b| if data == 0 { a } else { b };
            let above = d == IVec3::Y || fluid(self.block(p + IVec3::Y)) == Some(other);
            let block = match (own, other, nether) {
                (Water, Lava | Acid, _) if !above => continue,
                (Water, Lava, true) => source(OBSIDIAN, 1033),
                (Water, Lava, false) => 13,
                (Water, Acid, true) => source(OBSIDIAN, 1032),
                (Water, Acid, false) => LIMESTONE,
                (Lava, Water, true) => source(MAGMA, 800),
                (Lava, Acid, true) => source(MAGMA, 803),
                (Lava, Water, false) => tier([OBSIDIAN, 14, COBBLE_STONE, 12]),
                (Lava, Acid, false) => tier([OBSIDIAN, GRANITE, STONE, BASALT]),
                (Acid, Lava | Water, true) => source(BRIMTHAW, BRIMSTONE),
                (Acid, Lava, false) => tier([BRIMTHAW, GRANITE, STONE, BASALT]),
                (Acid, Water, false) => tier([SULFUR, GRANITE, STONE, BASALT]),
                _ => continue,
            };
            self.set_notify(p, block);
            // The fizz sound draws its pitch. Nether acid hardens silently.
            if own != Acid || !nether {
                self.callback_rng.next_float();
                self.callback_rng.next_float();
            }
            return true;
        }
        false
    }
    /// `BlockLogicFluidFlowing.canSpreadTo`.
    fn spreads_to(&self, p: IVec3) -> bool {
        let id = self.block(p);
        !is_fluid(id) && fluid_passes(id)
    }
    /// `BlockLogicFluidFlowing.updateTick`.
    pub(super) fn flow(&mut self, p: IVec3, flowing: u16) {
        // A spreading search reads up to seven cells away and their floors.
        self.include_margin(p, 8);
        let own = fluid(flowing);
        let nether = self.world_type.is_nether();
        let step = if own == Some(Fluid::Water) || nether {
            1
        } else {
            2
        };
        let depth = |area: &Self, q: IVec3| {
            (fluid(area.block(q)) == own).then(|| i32::from(area.meta(q) & 15))
        };
        let down = p - IVec3::Y;
        let original = depth(self, p).unwrap_or(-1);
        let mut level = original;
        if level > 0 {
            let mut sources = 0;
            let mut lowest = None;
            for d in [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z] {
                if let Some(depth) = depth(self, p + d) {
                    sources += i32::from(depth == 0);
                    let depth = if depth >= 8 { 0 } else { depth };
                    lowest = Some(lowest.map_or(depth, |l: i32| l.min(depth)));
                }
            }
            level = lowest.map(|l| l + step).filter(|&l| l < 8).unwrap_or(-1);
            if let Some(above) = depth(self, p + IVec3::Y) {
                level = above.max(8);
            }
            if sources >= 2
                && own == Some(Fluid::Water)
                && !nether
                && (has(self.block(down), SOLID) || depth(self, down) == Some(0))
            {
                level = 0;
            }
        }
        if level != original {
            if level < 0 {
                self.set_notify(p, AIR);
            } else {
                // setBlockDataNotify changes the depth without the placement callbacks.
                self.write(p, flowing, level as u8);
                self.notify_neighbors(p);
            }
        } else {
            let meta = self.meta(p);
            self.put(p, flowing + 1, meta);
        }
        if self.spreads_to(down) {
            self.put_notify(down, flowing, 8);
        } else if level >= 0 && (level == 0 || !fluid_passes(self.block(down))) {
            let next = if level < 8 { level + step } else { 1 };
            let distance = (8 - next) / step;
            if distance <= 0 {
                return;
            }
            let mask = self.spread_directions(p, distance, own);
            for (i, d) in [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z]
                .into_iter()
                .enumerate()
            {
                if mask & 1 << i != 0 && self.spreads_to(p + d) {
                    if own == Some(Fluid::Lava) {
                        self.callback_rng.next_float();
                        self.callback_rng.next_float();
                    }
                    self.put_notify(p + d, flowing, next as u8);
                }
            }
        }
    }
    /// `BlockLogicFluidFlowing.getSpreadDirections`. Bits are west, east, north and south.
    fn spread_directions(&self, p: IVec3, distance: i32, own: Option<Fluid>) -> u8 {
        const OBSTRUCTED: i32 = i32::MAX;
        const EMPTY: i32 = i32::MAX - 1;
        let index = |x: i32, z: i32| (x & 15 | (z & 15) << 4) as usize;
        let unpack = |i: u8| {
            let sign = |v: u8| {
                if v >= 8 {
                    i32::from(v) - 16
                } else {
                    i32::from(v)
                }
            };
            (sign(i & 15), sign(i >> 4))
        };
        let side = |x: i32, z: i32| {
            if x != 0 {
                if x < 0 { 1 } else { 2 }
            } else if z < 0 {
                4
            } else {
                8
            }
        };
        let mut distances = [EMPTY; 256];
        let mut holes = [0u8; 1024];
        let (mut count, mut obstacles) = (0, 0);
        let mut blocked = 0u8;
        let mut layer = 1;
        while layer <= distance {
            let before = obstacles;
            for x in -layer..=layer {
                let rz = layer - x.abs();
                for z in [-rz, rz].into_iter().take(if rz == 0 { 1 } else { 2 }) {
                    let q = p + IVec3::new(x, 0, z);
                    let id = self.block(q);
                    let i = index(x, z);
                    if id != AIR && (!fluid_passes(id) || (fluid(id) == own && self.meta(q) == 0)) {
                        obstacles += 1;
                        distances[i] = OBSTRUCTED;
                        if layer == 1 {
                            blocked |= side(x, z);
                        }
                    } else if fluid_passes(self.block(q - IVec3::Y)) {
                        holes[count] = i as u8;
                        count += 1;
                        distances[i] = 0;
                    }
                }
            }
            let ring = 4 * layer;
            if before == 0 && count != 0 {
                if count as i32 == ring {
                    return 15;
                }
                return holes[..count].iter().fold(0, |mask, &i| {
                    let (x, z) = unpack(i);
                    mask | u8::from(x < 0)
                        | u8::from(x > 0) << 1
                        | u8::from(z < 0) << 2
                        | u8::from(z > 0) << 3
                });
            }
            if obstacles - before == ring {
                break;
            }
            layer += 1;
        }
        if count == 0 {
            return !blocked;
        }
        let mut next = 0;
        while next < count {
            let i = holes[next];
            next += 1;
            let d = distances[i as usize];
            if d == OBSTRUCTED {
                continue;
            }
            let (x, z) = unpack(i);
            for (x, z) in [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)] {
                let out = x.abs() + z.abs();
                if out >= layer || out == 0 {
                    continue;
                }
                let j = index(x, z);
                if distances[j] == OBSTRUCTED || distances[j] <= d + 1 {
                    continue;
                }
                distances[j] = d + 1;
                if count < holes.len() {
                    holes[count] = j as u8;
                    count += 1;
                }
            }
        }
        let around = [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(x, z)| distances[index(x, z)]);
        let best = around.into_iter().min().unwrap();
        around
            .into_iter()
            .enumerate()
            .fold(0, |mask, (i, d)| mask | u8::from(d == best) << i)
    }
}
/// `BlockLogicMud.canFallBelow`.
fn mud_falls(id: u16) -> bool {
    matches!(id, AIR | FIRE | 270..=273)
}
