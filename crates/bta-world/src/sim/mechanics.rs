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
            self.schedule_tick(pos, glowing, self.ticks + delay);
            self.world.set_block(pos, glowing, 0);
        }
    }

    /// `Block.updateTick` for an entry popped from the scheduled-tick queue.
    pub(super) fn scheduled_update(
        &mut self,
        p: BlockPos,
        id: u16,
        activators: &mut Vec<BlockPos>,
    ) {
        let m = self.world.meta(p);
        let now = self.ticks;
        let result = match id {
            REDSTONE_TORCH_ACTIVE | REDSTONE_TORCH_IDLE => {
                let d = support(m & 7);
                if signal(&self.world, p.offset(d), d, true) {
                    REDSTONE_TORCH_IDLE
                } else {
                    REDSTONE_TORCH_ACTIVE
                }
            }
            REPEATER_IDLE => {
                // BlockLogicRepeater.updateTick: an idle repeater always
                // lights, and schedules its own release when unpowered.
                if !self.repeater_power(p, m) {
                    let delay = 2 * u64::from(1 + ((m >> 2) & 3));
                    self.schedule_tick(p, REPEATER_ACTIVE, now + delay);
                }
                REPEATER_ACTIVE
            }
            REPEATER_ACTIVE if !self.repeater_power(p, m) => REPEATER_IDLE,
            FIRE | FIRE_COLD | FIRE_SULFURIC => {
                self.fire_tick(p);
                if self.world.block(p) == id {
                    self.schedule_tick(p, id, now + 40);
                }
                return;
            }
            700 => {
                self.hydrate(p);
                if self.world.block(p) == 700 {
                    let delay = 60 - self.drop_rng.next_int_bounded(10)
                        + self.drop_rng.next_int_bounded(10);
                    self.schedule_tick(p, 700, now + delay as u64);
                }
                return;
            }
            FLUID_WATER_FLOWING | FLUID_LAVA_FLOWING | FLUID_ACID_FLOWING => {
                self.flow(p, id);
                return;
            }
            LEAVES_CHERRY_FLOWERING | LEAVES_CACAO => {
                self.tick_leaves(p, id);
                return;
            }
            MAGMA | BRIMTHAW => {
                self.melt_block(p, id);
                return;
            }
            MUD | MUD_BAKED => {
                self.update_mud(p, id);
                return;
            }
            SAND | GRAVEL => {
                self.try_to_fall(p, id);
                return;
            }
            ACTIVATOR => {
                activators.push(p);
                return;
            }
            DISPENSER => {
                self.dispense(p, m);
                return;
            }
            crate::redstone::MATCHER | crate::redstone::MATCHER_ACTIVE => {
                self.update_matcher(p, id);
                return;
            }
            542 => {
                if m & 8 != 0 {
                    self.check_detector(p, m, now);
                }
                return;
            }
            // BlockLogicOreRedstone.updateTick: lit ore goes dark.
            400..=404 => id - 10,
            id if crate::redstone::plate(id) => {
                if m & 1 != 0 {
                    self.update_plate(p, id, m, now);
                }
                return;
            }
            _ => return,
        };
        self.world.set_block(p, result, m);
        if matches!(id, REPEATER_ACTIVE | REPEATER_IDLE) {
            self.notify_through(p, repeater_input(m).opposite(), now);
        }
    }
    /// Neighbor callbacks of redstone devices around changed blocks.
    pub(super) fn circuit_reactions(&mut self, changed: &mut BTreeSet<BlockPos>, base: u64) {
        propagate(&mut self.world, changed);
        let mut devices = BTreeSet::new();
        for &p in changed.iter() {
            for q in std::iter::once(p).chain(Direction::ALL.map(|d| p.offset(d))) {
                for n in std::iter::once(q).chain(Direction::ALL.map(|d| q.offset(d))) {
                    let id = self.world.block(n);
                    // onPlacedByWorld only checks lit lamps. Idle lamps wait
                    // for a neighbor notification before switching on.
                    if matches!(id,90|91|460|461|510|511|530|541|550|560|561|570..=574|590..=599|520|521|524|580|851|853)
                        || (n != p && matches!(id, 850 | 852))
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
                        self.schedule_tick(p, id, base + 2);
                    }
                }
                REPEATER_ACTIVE | REPEATER_IDLE => {
                    // The radius-two power scan also sees unrelated repeaters.
                    // An unsupported one can only drop on a real notification,
                    // never schedule a power transition.
                    if (id == REPEATER_ACTIVE) != self.repeater_power(p, m)
                        && self.full_support_below(p)
                    {
                        self.schedule_tick(p, id, base + 2 * u64::from(1 + ((m >> 2) & 3)));
                    }
                }
                550 => {
                    let retracted = powered(&self.world, p);
                    if retracted != (m & 1 != 0) {
                        self.world.set_block(p, id, m ^ 1);
                        self.piston_sound(
                            p,
                            if retracted {
                                "tile.piston.in"
                            } else {
                                "tile.piston.out"
                            },
                        );
                    }
                }
                541 => {
                    let powered = crate::redstone::rail_powered(&self.world, p);
                    if powered != (m & 8 != 0) {
                        self.world.set_block(p, id, m ^ 8);
                        self.notify_through(p, Direction::Down, base);
                        if matches!(m & 7, 2..=5) {
                            self.notify_through(p, Direction::Up, base);
                        }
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
                520 | 521 | 524 => self.piston(p, id, m, changed.contains(&p)),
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
                ACTIVATOR | DISPENSER => self.update_device_signal(p, id, m, base),
                850..=853 => {
                    // BlockLogicLamp.onNeighborChanged keeps the dye and inversion.
                    let lit = powered(&self.world, p) ^ (id >= 852);
                    if lit != (id & 1 != 0) {
                        self.world.set_block(p, id ^ 1, m);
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
                    // RED-26: Java rechecks when a neighboring signal source
                    // changes and compares the power with the open bit, so a
                    // manually closed powered door reopens on a new source.
                    let parts = if door { [p, up] } else { [p, p] };
                    let source_changed = parts.iter().any(|&q| {
                        Direction::ALL.into_iter().any(|d| {
                            let c = q.offset(d);
                            !parts.contains(&c)
                                && changed.contains(&c)
                                && crate::redstone::signal_source(self.world.block(c))
                        })
                    });
                    let open = on ^ (door && m & 8 != 0);
                    if (edge || source_changed) && (m & 4 != 0) != open {
                        let n = m ^ 4;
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
    }
    /// Powered doors, gates and trapdoors share `RenderGlobal.levelEvent` 1003.
    fn door_sound(&mut self, p: BlockPos, _open: bool) {
        self.door_event(p);
    }
    fn repeater_power(&self, p: BlockPos, m: u8) -> bool {
        let d = repeater_input(m);
        let input = p.offset(d);
        signal(&self.world, input, d, true)
            || self.world.block(input) == REDSTONE_WIRE && self.world.meta(input) & 15 != 0
    }
    pub(super) fn update_device_signal(&mut self, p: BlockPos, id: u16, m: u8, base: u64) {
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
                self.schedule_tick(p, id, base + delay);
            }
        }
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
            self.sounds.push((p, "tile.dispenser.click"));
            return;
        };
        let item = slots[i].unwrap();
        let dir = Direction::ALL
            .get(usize::from(m & 7))
            .copied()
            .unwrap_or(Direction::North);
        let (x, y, z) = dir.normal();
        let axis = DVec3::new(x.into(), y.into(), z.into());
        let origin = super::effects::center(p) + axis * 0.6;
        // Projectile.setHeading(dir + 0.1 up, 1.1, 6.0) draws its scatter
        // from the projectile's own random, not the world's.
        let mut aim = bta_core::rng::JavaRandom::new(
            (self.ticks as i64).wrapping_mul(31)
                ^ i64::from(p.x) << 20
                ^ i64::from(p.z) << 4
                ^ i64::from(p.y),
        );
        let mut heading = || {
            let v = axis + DVec3::Y * 0.1;
            let v = v / f64::from(v.length() as f32);
            let scatter = DVec3::new(
                aim.next_gaussian(),
                aim.next_gaussian(),
                aim.next_gaussian(),
            );
            (v + scatter * (0.0075 * 6.)) * f64::from(1.1f32)
        };
        use crate::entities::WorldEntityKind::*;
        // BlockLogicDispenser.dispenseItem: IDispensable items run their own
        // callback; only plain and golden arrows and explosive charges are
        // fired directly; everything else is ejected.
        let (fired, consumed) = match item.id {
            16460 | 16472 | AMMO_PEBBLE | 16390 | 16507 | 16505 => {
                let kind = match item.id {
                    16460 => Snowball,
                    16472 => Egg,
                    AMMO_PEBBLE => Pebble,
                    16390 => Arrow,
                    16507 => GoldenArrow,
                    _ => Cannonball,
                };
                self.entities.spawn_extended(kind, origin, heading());
                (true, true)
            }
            // ItemQuiverEndless: a purple arrow; the quiver stays.
            16501 => {
                self.entities.spawn_extended(PurpleArrow, origin, heading());
                (true, false)
            }
            // ItemQuiver: one stored arrow while the metadata is below 192.
            16508 => {
                if item.meta < 192 {
                    self.entities.spawn_extended(Arrow, origin, heading());
                    if let Some(s) = slots[i].as_mut() {
                        s.meta += 1;
                    }
                }
                (true, false)
            }
            SPAWNER_WAND => {
                self.spawn_from_wand(item, origin + axis * 0.5);
                (true, false)
            }
            _ => {
                let up = dir == Direction::Up;
                let at = origin + DVec3::Y * if up { 0.25 } else { -0.3 };
                let r = self.drop_rng.next_double() * 0.1 + 0.2;
                let mut v = DVec3::new(
                    axis.x * r,
                    axis.y + if up { -0.65 } else { 0.2 },
                    axis.z * r,
                );
                v.x += self.drop_rng.next_gaussian() * 0.0075 * 6.;
                v.y += self.drop_rng.next_gaussian() * 0.0075 * 6.;
                v.z += self.drop_rng.next_gaussian() * 0.0075 * 6.;
                let mut one = item;
                one.count = 1;
                self.drop_stack(one, at, v);
                (false, true)
            }
        };
        if consumed {
            inventory::consume(&mut slots[i], 1);
        }
        self.world.set_container(p, Container::Dispenser(slots));
        self.sounds.push((
            p,
            if fired {
                "tile.dispenser.fire"
            } else {
                "tile.dispenser.eject"
            },
        ));
        self.directional_smoke(p, dir);
    }

    /// RenderGlobal.levelEvent(2000), shared by dispensers and activators.
    pub(super) fn directional_smoke(&mut self, p: BlockPos, dir: Direction) {
        let (x, y, z) = dir.normal();
        let axis = DVec3::new(x.into(), y.into(), z.into());
        let origin =
            DVec3::new(p.x.into(), p.y.into(), p.z.into()) + axis * 0.6 + DVec3::splat(0.5);
        for _ in 0..10 {
            let speed = self.drop_rng.next_double() * 0.2 + 0.01;
            let position = DVec3::new(
                origin.x + axis.x * 0.01 + (self.drop_rng.next_double() - 0.5) * axis.z * 0.5,
                origin.y + axis.y * 0.01 + (self.drop_rng.next_double() - 0.5) * axis.y * 0.5,
                origin.z + axis.z * 0.01 + (self.drop_rng.next_double() - 0.5) * axis.x * 0.5,
            );
            let velocity = axis * speed
                + DVec3::new(
                    self.drop_rng.next_gaussian(),
                    self.drop_rng.next_gaussian(),
                    self.drop_rng.next_gaussian(),
                ) * 0.01;
            self.particle(ParticleKind::DirectionalSmoke { velocity }, position);
        }
    }
}

impl Sim {
    /// `BlockLogicPistonBase.triggerEvent` (AUDIO-23): volume 0.5, pitch
    /// `rand * 0.25 + 0.6` from the world random.
    fn piston_sound(&mut self, p: BlockPos, key: &'static str) {
        let pitch = self.drop_rng.next_float() * 0.25 + 0.6;
        self.world_sound(key, super::effects::center(p), 0.5, pitch);
    }
    fn steel_piston_fling(&mut self, head: BlockPos, direction: Direction, fling_block: bool) {
        use bta_core::nbt::NbtTag as Tag;
        let center = effects::center(head);
        let impulse = (effects::center(head.offset(direction)) - center) * 2.;
        let area = Aabb {
            min_x: center.x - 0.5,
            min_y: center.y - 0.5,
            min_z: center.z - 0.5,
            max_x: center.x + 0.5,
            max_y: center.y + 0.5,
            max_z: center.z + 0.5,
        };
        self.entities.fling_in(area, impulse);
        if area.intersects(&self.player.bounds()) && !self.player.flying {
            self.player.fall_distance = 0.;
            self.player.push.fling(&mut self.player.velocity, impulse);
        }
        if fling_block {
            let handle = self.entities.spawn_extended(
                entities::WorldEntityKind::FallingBlock,
                center,
                impulse,
            );
            let data = self.entities.data_mut(handle).unwrap();
            data.insert("Tile".into(), Tag::Short(self.world.block(head) as i16));
            data.insert(
                "TileData".into(),
                Tag::Short(i16::from(self.world.meta(head))),
            );
            data.insert("hasRemovedBlock".into(), Tag::Byte(1));
            if let Some(tile) = self.world.tile_tag(head) {
                data.insert("TileEntity".into(), tile.clone());
            }
            self.world.set_block(head, AIR, 0);
        }
    }

    fn break_piston_tail(&mut self, pos: BlockPos, piston: u16) {
        let id = self.world.block(pos);
        if id == AIR || self.world.blocks.is_liquid(id) {
            return;
        }
        let meta = self.world.meta(pos);
        // A solid tail is the single block trapped against a crushing surface.
        let crushed = !matches!(id, 710..=714) && !self.world.blocks.is_replaceable(id);
        // Steel uses PISTON_CRUSH for a trapped block. A fragile tail
        // broken while pushing still uses WORLD, like an ordinary break.
        let crush_drop = if crushed && piston == 524 {
            match id {
                LOG_SCORCHED => Some(ItemStack::with_meta(COAL, 1, 1)),
                10..=18 => Some(ItemStack::new(GRAVEL, 1)),
                GRAVEL => Some(ItemStack::new(SAND, 1)),
                SANDSTONE | 1086 => {
                    let sand = if id == SANDSTONE { SAND } else { 1085 };
                    Some(ItemStack::new(
                        sand,
                        1 + self.drop_rng.next_int_bounded(2) as u16,
                    ))
                }
                1033 => Some(ItemStack::new(741, 1)), // Cobbled gloomstone to ash.
                811 => Some(ItemStack::new(810, 1)),  // Soul schist to soul sand.
                _ => None,
            }
        } else {
            None
        };
        let drops = if let Some(stack) = crush_drop {
            [Some(stack), None]
        } else if crushed && piston != 524 {
            [
                inventory::block_drop(&self.registry, id, meta, true, &mut self.drop_rng),
                None,
            ]
        } else {
            inventory::world_break_drops(&self.registry, id, meta, &mut self.drop_rng)
        };
        for mut stack in drops.into_iter().flatten() {
            if id == 712
                && let Some(data) = self.flag_item_data(pos)
            {
                stack.data = data;
            }
            self.drop_mined_item(pos, stack);
        }
        self.world.set_block(pos, AIR, 0);
    }

    // RED-03: MovingLine and both source parts use the same Java tile format.
    fn start_piston_move(
        &mut self,
        to: BlockPos,
        dir: Direction,
        extending: bool,
        source: Option<(u16, u8)>,
    ) {
        use bta_core::nbt::{Compound, NbtTag as Tag};
        let from = to.offset(if extending { dir.opposite() } else { dir });
        let (id, data) = source.unwrap_or_else(|| (self.world.block(from), self.world.meta(from)));
        let mut fields = Compound::from([
            ("id".into(), Tag::String("minecraft:piston_moving".into())),
            ("blockId".into(), Tag::Int(id.into())),
            ("blockData".into(), Tag::Int(data.into())),
            ("facing".into(), Tag::Int(dir as i32)),
            ("lifetime".into(), Tag::Int(0)),
            ("extending".into(), Tag::Byte(i8::from(extending))),
        ]);
        if source.is_none() {
            if let Some(tile) = self.world.take_tile(from) {
                fields.insert("tileEntity".into(), tile);
            }
            // MovingLine clears the ID with setBlockTypeRaw, retaining data.
            self.world.set_block(from, AIR, data);
        }
        let meta = if source.is_some() && !extending {
            data | 64
        } else {
            data
        };
        self.world.set_piston_part(to, 523, meta);
        self.world.restore_tile(to, Tag::Compound(fields));
    }

    pub(super) fn piston(&mut self, p: BlockPos, id: u16, meta: u8, placed: bool) {
        let mut data = redstone::piston_base_data(id, meta);
        // onPlacedByWorld validates legacy bit 3 without writing back.
        // Only onNeighborChanged calls fixLegacyBaseData, which infers
        // extension from a matching head instead of that bit.
        if !placed && meta & 128 == 0 {
            data = redstone::piston_base_data(id, meta | 128);
            if meta & 7 < 6
                && let Some(head) = redstone::piston_mate(&self.world, p)
                && self.world.meta(head) & 31 == data & 31
            {
                data |= 64;
            }
            self.world.set_block(p, id, data);
        }
        let dir = Direction::ALL[usize::from(data & 7)];
        // RED-06: BlockLogicPistonBase.hasNeighborSignal also reads the
        // cell above each neighbor (except below, and above for an upward
        // piston), with the same side as the neighbor itself.
        let power = Direction::ALL.into_iter().any(|d| {
            let q = p.offset(d);
            (d != dir && signal(&self.world, q, d, true))
                || (d != Direction::Down
                    && !(dir == Direction::Up && d == Direction::Up)
                    && signal(&self.world, q.offset(Direction::Up), d, true))
        });
        if (data & 64 != 0) == power {
            return;
        }
        let base = data & !64;
        let head = p.offset(dir);
        let head_id = if id == 524 { 525 } else { 522 };
        if power {
            let Some(length) = redstone::piston_push_length(&self.world, p, dir) else {
                return;
            };
            let mut far = head;
            for _ in 0..length {
                far = far.offset(dir);
            }
            let fling_block = id == 524 && length == 1;
            if id == 524 {
                self.steel_piston_fling(head, dir, fling_block);
            }
            if !fling_block {
                self.break_piston_tail(far, id);
                for _ in 0..length {
                    let from = far.offset(dir.opposite());
                    self.start_piston_move(far, dir, true, None);
                    far = from;
                }
            }
            self.start_piston_move(head, dir, true, Some((head_id, base & 31)));
            self.world.set_block(p, id, base | 64);
            self.piston_sound(p, "tile.piston.out");
        } else {
            let q = head.offset(dir);
            // testPullLine runs before retract finalizes a still-extending block.
            // Movability.test never returns PULLS in 8.0.1 (RED-02).
            let pull = id == 521
                && redstone::piston_movable(&self.world, q)
                && !self.world.blocks.is_replaceable(self.world.block(q));
            self.world.set_piston_part(head, AIR, self.world.meta(head));
            self.start_piston_move(p, dir, false, Some((id, base)));
            if self.world.block(q) == 523
                && self.world.tile_tag(q).and_then(|t| t.get_byte("extending")) == Some(1)
            {
                self.finish_piston_move(q);
            }
            if pull {
                self.start_piston_move(head, dir, false, None);
            }
            self.piston_sound(p, "tile.piston.in");
        }
    }
}

impl Sim {
    /// `BlockLogicPressurePlate.updateState`.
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
            // `BlockLogicPressurePlate.updateState` (AUDIO-21): 0.3 volume, pitch 0.6 on
            // press and 0.5 on release, 0.1 above the plate's cell floor.
            self.world_sound(
                "random.click",
                DVec3::new(p.x as f64 + 0.5, p.y as f64 + 0.1, p.z as f64 + 0.5),
                0.3,
                if on { 0.6 } else { 0.5 },
            );
        }
        if on {
            self.schedule_tick(p, id, base + 20);
        }
    }
    /// `BlockLogicRailDetector.checkForMinecart` (RED-10): carts count only
    /// inside the block inset by 1/8, and a detection rechecks 20 ticks on.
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
            self.notify_through(p, Direction::Down, base);
        }
        if present {
            self.schedule_tick(p, 542, base + 20);
        }
    }
    /// `BlockTags.EXTENDS_MOTION_SENSOR_RANGE`.
    fn extends_sensor(&self, q: BlockPos) -> bool {
        let id = self.world.block(q);
        matches!(id, 190 | 192)
            || self
                .registry
                .block_props(id)
                .is_some_and(|b| b.tags.iter().any(|k| k == "EXTENDS_MOTION_SENSOR_RANGE"))
    }
    /// `TileEntitySensor.heldTick`: whether the sensor a player carries sees any
    /// other entity. It measures from the player's feet.
    pub(super) fn held_sensor_sees(&self, meta: u8) -> bool {
        let Some(&d) = Direction::ALL.get(usize::from(meta & 7)) else {
            return false;
        };
        let feet = self.player.position;
        let step = BlockPos { x: 0, y: 0, z: 0 }.offset(d);
        let step = DVec3::new(step.x as f64, step.y as f64, step.z as f64);
        // MathHelper.round: truncate, then go up past one half.
        let round = |v: f64| v as i32 + i32::from(v > f64::from(v as i32) + 0.5);
        let cell = |i: i32| {
            let p = feet + step * f64::from(i);
            BlockPos {
                x: round(p.x),
                y: round(p.y),
                z: round(p.z),
            }
        };
        let limit = if self.extends_sensor(cell(1)) { 8 } else { 4 };
        let range = (1..=limit)
            .find(|&i| {
                let q = cell(i);
                self.world.blocks.is_opaque(self.world.block(q)) && !self.extends_sensor(q)
            })
            .map_or(limit, |i| i - 1);
        if range == 0 {
            return false;
        }
        let (a, b) = (feet + step, feet + step * f64::from(range));
        let (min, max) = (a.min(b), a.max(b) + DVec3::ONE);
        let area = Aabb {
            min_x: min.x,
            min_y: min.y,
            min_z: min.z,
            max_x: max.x,
            max_y: max.y,
            max_z: max.z,
        };
        self.entities
            .trigger_bounds(true)
            .any(|b| b.intersects(&area))
    }
    pub(super) fn update_sensors(&mut self) {
        for p in self.world.triggers.iter().copied().collect::<Vec<_>>() {
            let id = self.world.block(p);
            let m = self.world.meta(p);
            let pressed = crate::redstone::plate(id);
            if id == 512 {
                // TileEntityTimer.tick uses Java's signed remainder of the
                // total world time.
                let delay = 2 * (1 + u16::from((m >> 2) & 3));
                let interval = i64::from(delay);
                let time = self
                    .world
                    .storage
                    .as_ref()
                    .map_or(self.ticks as i64, |s| s.level.total_time);
                let remaining = delay - time.rem_euclid(interval) as u16;
                if let Some(n) = crate::redstone::timer_meta(m, time) {
                    self.world.set_block(p, id, n);
                    // TileEntityTimer notifies both ends even when the output
                    // bit was already correct. Both neighborhoods include the
                    // timer itself. Resolve support before the next tile ticks.
                    let axis = repeater_input(m);
                    self.check_block_support(p, id);
                    for face in [axis, axis.opposite()] {
                        self.notify_through(p, face, self.ticks);
                    }
                    if self.world.block(p) != id {
                        continue;
                    }
                }
                self.world
                    .set_container(p, Container::Timer { delay, remaining });
            } else if matches!(id, 500 | 501) {
                let Some(&d) = Direction::ALL.get(usize::from(m & 7)) else {
                    continue;
                };
                let first = p.offset(d);
                let extender = |q| self.extends_sensor(q);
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
                    // TileEntitySensor skips entities that cannot interact.
                    let player = !self.player.dead && self.player.bounds().intersects(&area);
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
                        // `TileEntitySensor.tick` (AUDIO-23): pitch is `world.rand.nextFloat()`.
                        let pitch = self.drop_rng.next_float();
                        self.world_sound(
                            "tile.sensor_block.sense",
                            super::effects::center(p),
                            1.0,
                            pitch,
                        );
                    }
                }
                if self.world.container(p).as_ref() != Some(&sensor) {
                    self.world.set_container(p, sensor);
                }
            } else if pressed {
                // BlockLogicPressurePlate.onEntityCollision only updates an
                // unpressed plate. A pressed plate rechecks on its own
                // scheduled update, 20 ticks after the last press.
                if m & 1 == 0 {
                    self.update_plate(p, id, m, self.ticks.saturating_sub(1));
                }
            } else if id == 542 && m & 8 == 0 {
                // BlockLogicRailDetector.onEntityCollision checks only while
                // unpowered; a powered rail rechecks on its scheduled update.
                self.check_detector(p, m, self.ticks.saturating_sub(1));
            }
        }
    }
}
