use super::*;
use std::collections::VecDeque;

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
            self.check_block_support(q, self.world.block(p));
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
        if !self.world.contains(p) {
            return true;
        }
        let id = self.world.block(p);
        id != AIR
            && flowing_id(id).is_none()
            && !self.registry.block_props(id).map_or_else(
                || {
                    // The built-in test registry has no exported block tags.
                    matches!(id, 60 | 111 | 310..=324 | 330..=335 | 340..=341
                        | 450 | 460..=461 | 470..=472 | 480 | 510..=512 | 540..=542
                        | 630 | 633..=634 | 690..=691 | 720..=721 | 723 | 750 | 770
                        | 830..=831 | 840..=841 | 870..=874 | 880 | 920..=923 | 1030..=1031
                        | 1060..=1061 | 1120..=1129)
                },
                |props| {
                    props
                        .tags
                        .iter()
                        .any(|tag| matches!(tag.as_str(), "BROKEN_BY_FLUIDS" | "PLACE_OVERWRITES"))
                },
            )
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
            let directions = self.fluid_directions(p, fluid, radius);
            for dir in directions {
                let q = p.offset(dir);
                if self.can_flow_into(q) {
                    self.displace_with_fluid(q, fluid, next, false);
                }
            }
        }
    }

    fn fluid_directions(&self, p: BlockPos, fluid: u16, radius: u8) -> Vec<Direction> {
        // Search inward from the outlets. Detours can make a hole on a farther
        // ring closer by path length than one on a nearer ring.
        let mut distances = BTreeMap::new();
        let mut outlets = VecDeque::new();
        let mut has_obstacles = false;
        for layer in 1..=i32::from(radius) {
            let outlets_before = outlets.len();
            let mut blocked = 0;
            for dx in -layer..=layer {
                let z = layer - dx.abs();
                for dz in [-z, z].into_iter().take(if z == 0 { 1 } else { 2 }) {
                    let q = BlockPos {
                        x: p.x + dx,
                        y: p.y,
                        z: p.z + dz,
                    };
                    if self.fluid_blocks(q)
                        || (flowing_id(self.world.block(q)) == Some(fluid)
                            && self.world.meta(q) == 0)
                    {
                        blocked += 1;
                    } else if self.fluid_blocks(q.offset(Direction::Down)) {
                        distances.insert(q, u16::MAX);
                    } else {
                        distances.insert(q, 0);
                        outlets.push_back(q);
                    }
                }
            }
            if !has_obstacles && outlets.len() > outlets_before {
                return SPREAD_ORDER
                    .into_iter()
                    .filter(|dir| {
                        outlets.iter().any(|q| match dir {
                            Direction::West => q.x < p.x,
                            Direction::East => q.x > p.x,
                            Direction::North => q.z < p.z,
                            Direction::South => q.z > p.z,
                            _ => unreachable!(),
                        })
                    })
                    .collect();
            }
            if blocked == 4 * layer {
                break;
            }
            has_obstacles |= blocked != 0;
        }
        while let Some(q) = outlets.pop_front() {
            let distance = distances[&q] + 1;
            for dir in SPREAD_ORDER {
                let next = q.offset(dir);
                if let Some(cost) = distances.get_mut(&next)
                    && distance < *cost
                {
                    *cost = distance;
                    outlets.push_back(next);
                }
            }
        }
        let candidates = SPREAD_ORDER.into_iter().filter_map(|dir| {
            distances
                .get(&p.offset(dir))
                .map(|&distance| (dir, distance))
        });
        let best = candidates.clone().map(|(_, distance)| distance).min();
        candidates
            .filter_map(|(dir, distance)| (Some(distance) == best).then_some(dir))
            .collect()
    }
}

#[cfg(test)]
mod tests;
