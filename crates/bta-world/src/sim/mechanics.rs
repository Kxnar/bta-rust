use super::*;
use crate::redstone::{
    GLOWING_REDSTONE_ORE, ORE_VARIANT_OFFSET, REDSTONE_ORE, ore_dust_positions, powered, propagate,
    repeater_input, signal, support,
};

impl Sim {
    pub(super) fn activate_redstone_ore(&mut self, pos: BlockPos, id: u16) {
        if !(REDSTONE_ORE.contains(&id) || GLOWING_REDSTONE_ORE.contains(&id)) {
            return;
        }
        for point in ore_dust_positions(&self.world, pos, &mut self.drop_rng) {
            self.particle(ParticleKind::RedstoneDust, point);
        }
        if REDSTONE_ORE.contains(&id) {
            let glowing = id + ORE_VARIANT_OFFSET;
            let delay = 30 + self.drop_rng.next_int_bounded(180) as u64;
            if self.ore_tick_area_loaded(pos) {
                self.glowing_ore_ticks
                    .entry((pos, glowing))
                    .or_insert(self.ticks + delay);
            }
            self.world.set_block(pos, glowing, 0);
        }
    }

    pub(super) fn tick_glowing_ores(&mut self) {
        for (pos, id) in take_due_ticks(&mut self.glowing_ore_ticks, self.ticks) {
            if self.world.block(pos) == id && self.ore_tick_area_loaded(pos) {
                self.world.set_block(pos, id - ORE_VARIANT_OFFSET, 0);
            }
        }
    }

    fn ore_tick_area_loaded(&self, pos: BlockPos) -> bool {
        // World.scheduleBlockUpdate and tickPendingTicks both require radius 8.
        [-8, 8].into_iter().all(|dx| {
            [-8, 8].into_iter().all(|dz| {
                self.world.contains(BlockPos {
                    x: pos.x + dx,
                    z: pos.z + dz,
                    ..pos
                })
            })
        })
    }

    pub(super) fn update_circuits(&mut self, changed: &mut BTreeSet<BlockPos>) -> Vec<BlockPos> {
        let mut activators = Vec::new();
        let due = take_due_ticks(&mut self.circuit_ticks, self.ticks);
        for (p, id) in due {
            if self.world.block(p) != id {
                continue;
            }
            let m = self.world.meta(p);
            let result = match id {
                id if crate::redstone::plate(id) => {
                    if m & 1 != 0 {
                        self.update_plate(p, id, m, self.ticks);
                        changed.insert(p);
                    }
                    continue;
                }
                542 => {
                    if m & 8 != 0 {
                        self.check_detector(p, m, self.ticks);
                        changed.insert(p);
                    }
                    continue;
                }
                REDSTONE_TORCH_ACTIVE | REDSTONE_TORCH_IDLE => {
                    let d = support(m & 7);
                    if signal(&self.world, p.offset(d), d, true) {
                        REDSTONE_TORCH_IDLE
                    } else {
                        REDSTONE_TORCH_ACTIVE
                    }
                }
                REPEATER_IDLE => REPEATER_ACTIVE,
                REPEATER_ACTIVE if !self.repeater_power(p, m) => REPEATER_IDLE,
                FIRE | FIRE_COLD | FIRE_SULFURIC => {
                    self.fire_tick(p);
                    if self.world.block(p) == id {
                        self.circuit_ticks.insert((p, id), self.ticks + 40);
                    }
                    continue;
                }
                LEAVES_CHERRY_FLOWERING | LEAVES_CACAO => {
                    self.tick_leaves(p, id);
                    continue;
                }
                700 => {
                    self.hydrate(p);
                    if self.world.block(p) == 700 {
                        let delay = 60 - self.drop_rng.next_int_bounded(10)
                            + self.drop_rng.next_int_bounded(10);
                        self.circuit_ticks
                            .insert((p, 700), self.ticks + delay as u64);
                    }
                    continue;
                }
                MUD | MUD_BAKED => {
                    self.update_mud(p, id);
                    continue;
                }
                ACTIVATOR => {
                    activators.push(p);
                    continue;
                }
                DISPENSER => {
                    self.dispense(p, m);
                    continue;
                }
                _ => continue,
            };
            if self.world.set_block(p, result, m) {
                changed.insert(p);
            }
        }
        propagate(&mut self.world, changed);
        let mut devices = BTreeSet::new();
        for &p in changed.iter() {
            for q in std::iter::once(p).chain(Direction::ALL.map(|d| p.offset(d))) {
                for n in std::iter::once(q).chain(Direction::ALL.map(|d| q.offset(d))) {
                    if matches!(self.world.block(n),90|91|460|461|510|511|530|540|541|560|561|570..=574|590..=599|520|521|580)
                    {
                        devices.insert(n);
                    }
                }
            }
        }
        while let Some(p) = devices.pop_first() {
            let id = self.world.block(p);
            let m = self.world.meta(p);
            match id {
                REDSTONE_TORCH_IDLE | REDSTONE_TORCH_ACTIVE => {
                    let d = support(m & 7);
                    if (id == REDSTONE_TORCH_ACTIVE) == signal(&self.world, p.offset(d), d, true) {
                        self.circuit_ticks.entry((p, id)).or_insert(self.ticks + 2);
                    }
                }
                REPEATER_ACTIVE | REPEATER_IDLE => {
                    if (id == REPEATER_ACTIVE) != self.repeater_power(p, m) {
                        self.circuit_ticks
                            .entry((p, id))
                            .or_insert(self.ticks + 2 * u64::from(1 + ((m >> 2) & 3)));
                    }
                }
                540 => redstone::switch_junction(&mut self.world, p),
                541 => {
                    let powered = crate::redstone::rail_powered(&self.world, p);
                    if powered != (m & 8 != 0) {
                        self.world.set_block(p, id, m ^ 8);
                        // A changed power bit notifies adjacent rails in this tick.
                        for d in Direction::HORIZONTAL {
                            let q = p.offset(d);
                            for rail in [q, q.offset(Direction::Down), q.offset(Direction::Up)] {
                                if self.world.block(rail) == 541 {
                                    devices.insert(rail);
                                }
                            }
                        }
                    }
                }
                520 | 521 => self.piston(p, id, m),
                NOTE_BLOCK => {
                    let on = powered(&self.world, p);
                    if (m & 128 != 0) != on {
                        self.world.set_block(p, id, m ^ 128);
                        if on {
                            self.play_note(p, m);
                        }
                    }
                }
                580 if powered(&self.world, p) => self.ignite_tnt(p, false),
                ACTIVATOR | DISPENSER => {
                    let on = if id == ACTIVATOR {
                        Direction::ALL
                            .into_iter()
                            .any(|d| d as u8 != m & 7 && signal(&self.world, p.offset(d), d, true))
                            || signal(&self.world, p, Direction::Down, true)
                    } else {
                        powered(&self.world, p)
                    };
                    if (m & 8 != 0) != on {
                        self.world.set_block(p, id, m ^ 8);
                        if on {
                            let delay = if id == ACTIVATOR { 2 } else { 4 };
                            self.circuit_ticks
                                .entry((p, id))
                                .or_insert(self.ticks + delay);
                        }
                    }
                }
                90 | 91 => {
                    let on = powered(&self.world, p);
                    if (m & 8 != 0) != on {
                        self.world
                            .set_block(p, id, if on { m | 12 } else { m & !12 });
                        self.door_sound(p, on);
                    }
                }
                570..=574 | 590..=599 => {
                    let door = id >= 590;
                    if door && id % 2 == 1 {
                        continue;
                    }
                    let up = p.offset(Direction::Up);
                    let on = powered(&self.world, p) || (door && powered(&self.world, up));
                    let edge = if on {
                        self.powered_doors.insert(p)
                    } else {
                        self.powered_doors.remove(&p)
                    };
                    if edge {
                        let open = on ^ (door && m & 8 != 0);
                        let n = if open { m | 4 } else { m & !4 };
                        self.world.set_block(p, id, n);
                        if door && self.world.block(up) == id + 1 {
                            self.world.set_block(up, id + 1, n);
                        }
                        self.door_sound(p, on);
                    }
                }
                _ => {}
            }
        }
        activators
    }
    fn door_sound(&mut self, p: BlockPos, open: bool) {
        self.sounds.push((
            p,
            if open {
                "random.door_open"
            } else {
                "random.door_close"
            },
        ));
    }
    fn repeater_power(&self, p: BlockPos, m: u8) -> bool {
        let d = repeater_input(m);
        let input = p.offset(d);
        signal(&self.world, input, d, true)
            || self.world.block(input) == REDSTONE_WIRE && self.world.meta(input) & 15 != 0
    }
    fn dispense(&mut self, p: BlockPos, m: u8) {
        let Some(Container::Dispenser(mut slots)) = self.world.container(p) else {
            return;
        };
        let mut chosen = None;
        let mut seen = 0;
        for (i, slot) in slots.iter().enumerate() {
            if slot.is_some() {
                seen += 1;
                if self.drop_rng.next_int_bounded(seen) == 0 {
                    chosen = Some(i)
                }
            }
        }
        let Some(i) = chosen else {
            self.sounds.push((p, "random.click"));
            return;
        };
        let mut item = slots[i].unwrap();
        item.count = 1;
        inventory::consume(&mut slots[i], 1);
        self.world.set_container(p, Container::Dispenser(slots));
        let dir = Direction::ALL
            .get(usize::from(m & 7))
            .copied()
            .unwrap_or(Direction::North);
        let (x, y, z) = dir.normal();
        let axis = DVec3::new(x.into(), y.into(), z.into());
        let origin = super::effects::center(p) + axis * 0.6;
        use crate::entities::WorldEntityKind::*;
        let projectile = match item.id {
            16390 => Some(Arrow),
            16507 => Some(GoldenArrow),
            16517 => Some(PurpleArrow),
            16568 => Some(FlamingArrow),
            16472 => Some(Egg),
            16460 => Some(Snowball),
            AMMO_PEBBLE => Some(Pebble),
            _ => None,
        };
        if let Some(kind) = projectile {
            self.entities
                .spawn_extended(kind, origin, axis * 1.1 + DVec3::Y * 0.1);
        } else {
            self.drop_stack(item, origin, axis * 0.2 + DVec3::Y * 0.2);
        }
        self.sounds.push((p, "random.click"));
    }
}

impl Sim {
    fn piston(&mut self, p: BlockPos, id: u16, meta: u8) {
        let Some(&dir) = Direction::ALL.get(usize::from(meta & 7)) else {
            return;
        };
        let power = Direction::ALL
            .into_iter()
            .filter(|&d| d != dir)
            .any(|d| signal(&self.world, p.offset(d), d, true));
        let extended = if meta & 128 != 0 {
            meta & 64 != 0
        } else {
            meta & 8 != 0
        };
        if extended == power {
            return;
        }
        let base = 128 | (meta & 7) | if id == 521 { 8 } else { 0 };
        let head = p.offset(dir);
        if power {
            let Some(length) = crate::redstone::piston_push_length(&self.world, p, dir) else {
                return;
            };
            let mut far = head;
            for _ in 0..length {
                far = far.offset(dir);
            }
            for _ in 0..length {
                let from = far.offset(dir.opposite());
                self.world.move_block(from, far);
                far = from;
            }
            self.world.set_block(head, 522, base & 31);
            self.world.set_block(p, id, base | 64);
            self.sounds.push((p, "tile.piston.out"));
        } else {
            if self.world.block(head) == 522 {
                self.world.set_block(head, AIR, 0);
                let q = head.offset(dir);
                if id == 521
                    && crate::redstone::piston_movable(&self.world, q)
                    && !self.world.blocks.is_replaceable(self.world.block(q))
                {
                    self.world.move_block(q, head);
                }
            }
            self.world.set_block(p, id, base);
            self.sounds.push((p, "tile.piston.in"));
        }
    }
}

impl Sim {
    pub(super) fn update_plate(&mut self, p: BlockPos, id: u16, m: u8, base: u64) {
        let was = m & 1 != 0;
        let half = if was { 0.0625 } else { 0.125 };
        let mut area = Aabb {
            min_x: p.x as f64 + 0.125,
            min_y: p.y as f64 + 0.125,
            min_z: p.z as f64 + 0.125,
            max_x: p.x as f64 + 0.875,
            max_y: p.y as f64 + 0.875,
            max_z: p.z as f64 + 0.875,
        };
        match Direction::ALL.get(usize::from((m >> 1) & 7)) {
            Some(Direction::Down) => {
                area.min_y = p.y as f64;
                area.max_y = area.min_y + half;
            }
            Some(Direction::Up) => {
                area.max_y = p.y as f64 + 1.;
                area.min_y = area.max_y - half;
            }
            Some(Direction::North) => {
                area.min_z = p.z as f64;
                area.max_z = area.min_z + half;
            }
            Some(Direction::South) => {
                area.max_z = p.z as f64 + 1.;
                area.min_z = area.max_z - half;
            }
            Some(Direction::West) => {
                area.min_x = p.x as f64;
                area.max_x = area.min_x + half;
            }
            _ => {
                area.max_x = p.x as f64 + 1.;
                area.min_x = area.max_x - half;
            }
        }
        // Entity.canInteract rejects a dead player; a vehicle counts for its
        // rider when the rider matches the plate's entity class.
        let alive = !self.player.dead;
        let player_only = matches!(id, 492 | 1100..=1105);
        let on = alive && self.player.bounds().intersects(&area)
            || (!player_only
                && self
                    .entities
                    .trigger_bounds(matches!(id, 491 | 493))
                    .any(|b| b.intersects(&area)))
            || alive
                && self
                    .mounted
                    .and_then(|v| self.entities.actor_bounds(v))
                    .is_some_and(|b| b.intersects(&area));
        if on != was {
            self.world.set_block(p, id, m ^ 1);
            self.sounds.push((p, "random.click"));
        }
        if on {
            self.circuit_ticks.insert((p, id), base + 20);
        }
    }
    pub(super) fn check_detector(&mut self, p: BlockPos, m: u8, base: u64) {
        let inset = 0.125;
        let area = Aabb {
            min_x: p.x as f64 + inset,
            min_y: p.y as f64 + inset,
            min_z: p.z as f64 + inset,
            max_x: (p.x + 1) as f64 - inset,
            max_y: (p.y + 1) as f64 - inset,
            max_z: (p.z + 1) as f64 - inset,
        };
        let present = self.entities.cart_in(area);
        if present != (m & 8 != 0) {
            self.world.set_block(p, 542, m ^ 8);
        }
        if present {
            self.circuit_ticks.insert((p, 542), base + 20);
        }
    }
    pub(super) fn update_sensors(&mut self) {
        for p in self.world.triggers.iter().copied().collect::<Vec<_>>() {
            let id = self.world.block(p);
            let m = self.world.meta(p);
            let pressed = crate::redstone::plate(id);
            if id == 512 {
                let delay = 2 * (1 + u16::from((m >> 2) & 3));
                let time = self
                    .world
                    .storage
                    .as_ref()
                    .map_or(self.ticks, |s| s.level.total_time as u64);
                let remaining = delay - (time % u64::from(delay)) as u16;
                if remaining == delay {
                    let phase = (time / u64::from(delay)) as u8 & 1;
                    self.world.set_block(p, id, m & !2 | (phase << 1));
                }
                self.world
                    .set_container(p, Container::Timer { delay, remaining });
            } else if matches!(id, 500 | 501) {
                let Some(&d) = Direction::ALL.get(usize::from(m & 7)) else {
                    continue;
                };
                let first = p.offset(d);
                let extender = |q| {
                    matches!(self.world.block(q), 190 | 192)
                        || self
                            .registry
                            .block_props(self.world.block(q))
                            .is_some_and(|b| {
                                b.tags.iter().any(|k| k == "EXTENDS_MOTION_SENSOR_RANGE")
                            })
                };
                let mut last = p;
                for _ in 0..if extender(first) { 8 } else { 4 } {
                    let q = last.offset(d);
                    if self.world.blocks.is_opaque(self.world.block(q)) && !extender(q) {
                        break;
                    }
                    last = q;
                }
                let on = if last == p {
                    false
                } else {
                    let area = Aabb {
                        min_x: first.x.min(last.x) as f64,
                        min_y: first.y.min(last.y) as f64,
                        min_z: first.z.min(last.z) as f64,
                        max_x: first.x.max(last.x) as f64 + 1.,
                        max_y: first.y.max(last.y) as f64 + 1.,
                        max_z: first.z.max(last.z) as f64 + 1.,
                    };
                    let player = self.player.bounds().intersects(&area);
                    if player {
                        self.award("get_sensed");
                    }
                    player
                        || self
                            .entities
                            .trigger_bounds(true)
                            .any(|b| b.intersects(&area))
                };
                let range = (last.x - p.x).abs() + (last.y - p.y).abs() + (last.z - p.z).abs();
                let sensor = Container::Sensor { range, active: on };
                if on != (id == 501) {
                    self.world.set_block(p, if on { 501 } else { 500 }, m);
                    if on {
                        self.sounds.push((p, "tile.sensor_block.sense"));
                    }
                }
                if self.world.container(p).as_ref() != Some(&sensor) {
                    self.world.set_container(p, sensor);
                }
            } else if pressed && m & 1 == 0 {
                self.update_plate(p, id, m, self.ticks);
            } else if id == 542 && m & 8 == 0 {
                self.check_detector(p, m, self.ticks);
            }
        }
    }
}
