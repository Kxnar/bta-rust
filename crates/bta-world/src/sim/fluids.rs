use super::*;

const NETHERRACK: u16 = 803;
const BRIMSTONE: u16 = 1086;
pub(super) const SULFUR: u16 = 1098;
const GLOOMSTONE: u16 = 1032;
const COBBLE_GLOOMSTONE: u16 = 1033;
const SPREAD_ORDER: [Direction; 4] = [
    Direction::West,
    Direction::East,
    Direction::North,
    Direction::South,
];
const CONTACT_ORDER: [Direction; 5] = [
    Direction::North,
    Direction::South,
    Direction::West,
    Direction::East,
    Direction::Up,
];

fn flowing_id(id: u16) -> Option<u16> {
    match id {
        FLUID_WATER_FLOWING | FLUID_WATER_STILL => Some(FLUID_WATER_FLOWING),
        FLUID_LAVA_FLOWING | FLUID_LAVA_STILL => Some(FLUID_LAVA_FLOWING),
        FLUID_ACID_FLOWING | FLUID_ACID_STILL => Some(FLUID_ACID_FLOWING),
        _ => None,
    }
}

fn hardening(
    fluid: u16,
    contact: u16,
    above: Option<u16>,
    depth: u8,
    nether: bool,
) -> Option<(u16, bool)> {
    let acid_stone = match depth {
        1..=2 => GRANITE,
        3..=4 => STONE,
        _ => BASALT,
    };
    let brimstone = if depth == 0 { BRIMTHAW } else { BRIMSTONE };
    let block = match (fluid, contact) {
        (FLUID_WATER_FLOWING, _) if above != Some(contact) => return None,
        (FLUID_WATER_FLOWING, FLUID_LAVA_FLOWING) => match (nether, depth) {
            (true, 0) => OBSIDIAN,
            (true, _) => COBBLE_GLOOMSTONE,
            (false, _) => 13, // Limestone cobble
        },
        (FLUID_WATER_FLOWING, FLUID_ACID_FLOWING) => match (nether, depth) {
            (true, 0) => OBSIDIAN,
            (true, _) => GLOOMSTONE,
            (false, _) => LIMESTONE,
        },
        (FLUID_LAVA_FLOWING, FLUID_WATER_FLOWING) => match (nether, depth) {
            (true, 0) => MAGMA,
            (true, _) => 800, // Netherrack cobble
            (false, 0) => OBSIDIAN,
            (false, 1..=2) => 14, // Granite cobble
            (false, 3..=4) => COBBLE_STONE,
            (false, _) => 12, // Basalt cobble
        },
        (FLUID_LAVA_FLOWING, FLUID_ACID_FLOWING) => match (nether, depth) {
            (true, 0) => MAGMA,
            (true, _) => NETHERRACK,
            (false, 0) => OBSIDIAN,
            (false, _) => acid_stone,
        },
        (FLUID_ACID_FLOWING, FLUID_WATER_FLOWING | FLUID_LAVA_FLOWING) if nether => {
            return Some((brimstone, false));
        }
        (FLUID_ACID_FLOWING, FLUID_WATER_FLOWING) if depth == 0 => SULFUR,
        (FLUID_ACID_FLOWING, FLUID_LAVA_FLOWING) if depth == 0 => BRIMTHAW,
        (FLUID_ACID_FLOWING, FLUID_WATER_FLOWING | FLUID_LAVA_FLOWING) => acid_stone,
        _ => return None,
    };
    Some((block, true))
}

impl Sim {
    fn fluid_delay(&self, flowing: u16) -> u64 {
        match flowing {
            FLUID_WATER_FLOWING => 5,
            FLUID_LAVA_FLOWING => 30,
            FLUID_ACID_FLOWING if self.world.generator.world_type.is_nether() => 25,
            FLUID_ACID_FLOWING => 40,
            _ => unreachable!("invalid flowing fluid ID"),
        }
    }

    /// Returns whether `p` holds a fluid, which schedules only while flowing.
    pub(super) fn schedule_fluid_from(&mut self, p: BlockPos, at: u64) -> bool {
        let id = self.world.block(p);
        let Some(flowing) = flowing_id(id) else {
            return false;
        };
        if id == flowing {
            let deadline = at + self.fluid_delay(flowing);
            self.schedule_tick(p, flowing, deadline);
        }
        true
    }

    // BlockLogicMagma/Brimthaw.canMelt: an incompatible liquid vetoes a
    // match on any other face, including the bottom face.
    pub(super) fn melt_block(&mut self, p: BlockPos, id: u16) {
        let product = match id {
            MAGMA => FLUID_LAVA_FLOWING,
            BRIMTHAW => FLUID_ACID_FLOWING,
            _ => return,
        };
        let mut touching = false;
        for face in Direction::ALL {
            if let Some(fluid) = flowing_id(self.world.block(p.offset(face))) {
                if fluid != product {
                    return;
                }
                touching = true;
            }
        }
        if touching && self.world.set_block(p, product, 0) {
            // setBlockTypeNotify wakes still neighbors before updateTick returns.
            self.schedule_fluid_from(p, self.ticks);
            self.notify_fluid_neighbors(p);
        }
    }

    pub(super) fn neighborhood_fluids(&mut self, p: BlockPos, neighbor_changed: bool) {
        self.check_fluid_contact(p, neighbor_changed);
        if !neighbor_changed {
            self.check_sponge(p);
        }
    }

    fn check_fluid_contact(&mut self, p: BlockPos, neighbor_changed: bool) {
        let id = self.world.block(p);
        let Some(fluid) = flowing_id(id) else {
            return;
        };
        let above = flowing_id(self.world.block(p.offset(Direction::Up)));
        let depth = self.world.meta(p) & 15;
        let nether = self.world.generator.world_type.is_nether();
        let reaction = CONTACT_ORDER.into_iter().find_map(|direction| {
            let contact = flowing_id(self.world.block(p.offset(direction)))?;
            hardening(fluid, contact, above, depth, nether)
                .map(|(block, fizz)| (block, fizz, contact))
        });
        if let Some((block, fizz, contact)) = reaction {
            self.world.set_block(p, block, 0);
            self.notify_fluid_neighbors(p);
            if !nether && (fluid == FLUID_ACID_FLOWING || contact == FLUID_ACID_FLOWING) {
                self.record_acid_hardening(p, block);
            }
            if fizz {
                self.sounds.push((p, "random.fizz"));
            }
        } else if neighbor_changed && id != fluid {
            self.world.set_fluid_phase(p, fluid);
        }
    }

    fn notify_fluid_neighbors(&mut self, p: BlockPos) {
        for dir in [
            Direction::West,
            Direction::East,
            Direction::Down,
            Direction::Up,
            Direction::North,
            Direction::South,
        ] {
            let q = p.offset(dir);
            self.check_fluid_contact(q, true);
            self.schedule_fluid_from(q, self.ticks);
            let id = self.world.block(q);
            self.check_block_support_at(q, id, |w| w.block(p));
            self.check_plant_support(q);
            if id == TORCH_COAL && !self.torch_has_support(q, self.world.meta(q)) {
                self.drop_world_block_items(q);
                self.world.set_block(q, AIR, 0);
            }
            if self.world.block(q) != id {
                self.notify_fluid_neighbors(q);
            }
        }
    }

    fn fluid_blocks(&self, p: BlockPos) -> bool {
        !self.world.contains(p) || self.world.blocks.fluid_blocks(self.world.block(p))
    }

    fn can_flow_into(&self, p: BlockPos) -> bool {
        flowing_id(self.world.block(p)).is_none() && !self.fluid_blocks(p)
    }

    pub(super) fn drop_world_block_items(&mut self, p: BlockPos) {
        let block = self.world.block(p);
        let data = self.world.meta(p);
        self.drop_replaced_block_items(p, block, data);
    }

    pub(super) fn drop_replaced_block_items(&mut self, p: BlockPos, block: u16, data: u8) {
        let drops =
            crate::inventory::world_break_drops(&self.registry, block, data, &mut self.drop_rng);
        for stack in drops.into_iter().flatten() {
            if self.item_clumping {
                self.drop_mined_item(p, stack);
            } else {
                for _ in 0..stack.count {
                    self.drop_mined_item(p, ItemStack { count: 1, ..stack });
                }
            }
        }
    }

    fn displace_with_fluid(&mut self, p: BlockPos, fluid: u16, depth: u8, falling: bool) {
        if falling || fluid != FLUID_LAVA_FLOWING {
            self.drop_world_block_items(p);
        }
        if !falling && fluid != FLUID_WATER_FLOWING {
            if fluid == FLUID_ACID_FLOWING {
                self.sounds.push((p, "tile.acidbubble"));
            }
            self.sounds.push((p, "random.fizz"));
        }
        self.world.set_block(p, fluid, depth);
        self.check_fluid_contact(p, false);
        self.schedule_fluid_from(p, self.ticks);
        self.notify_fluid_neighbors(p);
    }

    pub(super) fn flow(&mut self, p: BlockPos, fluid: u16) {
        let step = if fluid == FLUID_WATER_FLOWING || self.world.generator.world_type.is_nether() {
            1
        } else {
            2
        };
        let level =
            |q| (flowing_id(self.world.block(q)) == Some(fluid)).then(|| self.world.meta(q) & 15);
        let mut depth = level(p);
        let down = p.offset(Direction::Down);
        let previous = depth.unwrap_or_default();

        if previous > 0 {
            let sides = SPREAD_ORDER.map(|dir| level(p.offset(dir)));
            let feed = sides
                .into_iter()
                .flatten()
                .map(|side| if side >= 8 { 0 } else { side })
                .min()
                .map(|side| side + step)
                .filter(|&d| d < 8);
            depth = level(p.offset(Direction::Up))
                .map(|above| above.max(8))
                .or(feed);
            if fluid == FLUID_WATER_FLOWING
                && !matches!(self.dimension, -1 | 1)
                && sides.into_iter().filter(|side| *side == Some(0)).count() >= 2
                && (self.world.blocks.material_is_solid(self.world.block(down))
                    || level(down) == Some(0))
            {
                depth = Some(0);
            }
        }

        match depth {
            Some(new) if new == previous => {
                self.world.set_fluid_phase(p, fluid + 1);
                self.check_fluid_contact(p, false);
            }
            Some(new) => {
                self.world.set_block(p, fluid, new);
                self.notify_fluid_neighbors(p);
                self.schedule_fluid_from(p, self.ticks);
            }
            None => {
                self.world.set_block(p, AIR, 0);
                self.notify_fluid_neighbors(p);
            }
        }

        // Even an unfed cell which just disappeared can send a falling update.
        // Java sees air below y=0 and attempts a downward write that fails.
        // The world boundary therefore cannot support sideways spread.
        if down.y < 0 {
            return;
        }
        if self.can_flow_into(down) {
            self.displace_with_fluid(down, fluid, 8, true);
        } else if let Some(depth) = depth
            && (depth == 0 || self.fluid_blocks(down))
        {
            let next = if depth >= 8 { 1 } else { depth + step };
            if next >= 8 {
                return;
            }
            let radius = (8 - next) / step;
            let (directions, count) = self.fluid_directions(p, fluid, radius);
            for dir in &directions[..count] {
                let q = p.offset(*dir);
                if self.can_flow_into(q) {
                    self.displace_with_fluid(q, fluid, next, false);
                }
            }
        }
    }

    fn fluid_directions(&self, p: BlockPos, fluid: u16, radius: u8) -> ([Direction; 4], usize) {
        // Search inward from the outlets. Detours can make a hole on a farther
        // ring closer by path length than one on a nearer ring.
        const UNSET: u8 = u8::MAX;
        const REACHABLE: u8 = u8::MAX - 1;
        #[inline]
        fn idx(dx: i32, dz: i32) -> usize {
            ((dx + 7) * 15 + (dz + 7)) as usize
        }
        debug_assert!(radius <= 7);
        let mut distances = [UNSET; 225];
        let mut outlets = [(0i8, 0i8); 225];
        let mut head = 0usize;
        let mut tail = 0usize;
        let mut has_obstacles = false;
        let blocks = &self.world.blocks;
        let mut cursor = self.world.cursor();
        for layer in 1..=i32::from(radius) {
            let outlets_before = tail;
            let mut blocked = 0;
            for dx in -layer..=layer {
                let z = layer - dx.abs();
                for dz in [-z, z].into_iter().take(if z == 0 { 1 } else { 2 }) {
                    let q = BlockPos {
                        x: p.x + dx,
                        y: p.y,
                        z: p.z + dz,
                    };
                    let q_id = cursor.contains_and_block(q);
                    let q_blocked = q_id.is_none_or(|id| blocks.fluid_blocks(id));
                    if q_blocked
                        || (flowing_id(q_id.unwrap_or(0)) == Some(fluid) && cursor.meta(q) == 0)
                    {
                        blocked += 1;
                    } else if cursor
                        .contains_and_block(q.offset(Direction::Down))
                        .is_none_or(|id| blocks.fluid_blocks(id))
                    {
                        distances[idx(dx, dz)] = REACHABLE;
                    } else {
                        distances[idx(dx, dz)] = 0;
                        outlets[tail] = (dx as i8, dz as i8);
                        tail += 1;
                    }
                }
            }
            if !has_obstacles && tail > outlets_before {
                let mut out = [Direction::West; 4];
                let mut n = 0;
                for dir in SPREAD_ORDER {
                    let hit = outlets[..tail].iter().any(|&(dx, dz)| match dir {
                        Direction::West => dx < 0,
                        Direction::East => dx > 0,
                        Direction::North => dz < 0,
                        Direction::South => dz > 0,
                        _ => unreachable!(),
                    });
                    if hit {
                        out[n] = dir;
                        n += 1;
                    }
                }
                return (out, n);
            }
            if blocked == 4 * layer {
                break;
            }
            has_obstacles |= blocked != 0;
        }
        while head < tail {
            let (dx, dz) = outlets[head];
            head += 1;
            let distance = distances[idx(i32::from(dx), i32::from(dz))] + 1;
            for (ox, oz) in [(-1i8, 0i8), (1, 0), (0, -1), (0, 1)] {
                let nx = dx + ox;
                let nz = dz + oz;
                if nx.abs() > 7 || nz.abs() > 7 {
                    continue;
                }
                let cell = &mut distances[idx(i32::from(nx), i32::from(nz))];
                if *cell != UNSET && distance < *cell {
                    *cell = distance;
                    outlets[tail] = (nx, nz);
                    tail += 1;
                }
            }
        }
        let offsets = [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)];
        let mut best = UNSET;
        let mut d_vals = [UNSET; 4];
        for (i, &(ox, oz)) in offsets.iter().enumerate() {
            let d = distances[idx(ox, oz)];
            d_vals[i] = d;
            if d < best {
                best = d;
            }
        }
        let mut out = [Direction::West; 4];
        let mut n = 0;
        if best != UNSET {
            for (i, dir) in SPREAD_ORDER.into_iter().enumerate() {
                if d_vals[i] == best {
                    out[n] = dir;
                    n += 1;
                }
            }
        }
        (out, n)
    }
}

#[cfg(test)]
mod tests;
