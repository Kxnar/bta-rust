use super::*;
fn offset(p: BlockPos, x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos {
        x: p.x + x,
        y: p.y + y,
        z: p.z + z,
    }
}
fn water(id: u16) -> bool {
    matches!(id, FLUID_WATER_STILL | FLUID_WATER_FLOWING)
}
fn lava(id: u16) -> bool {
    matches!(id, FLUID_LAVA_STILL | FLUID_LAVA_FLOWING)
}
impl Sim {
    pub(super) fn cane_can_stay(&self, p: BlockPos) -> bool {
        let soil = p.offset(Direction::Down);
        let id = self.world.block(soil);
        id == SUGARCANE
            || (self.registry.block_props(id).map_or_else(
                || matches!(id, 200..=202 | 220..=222 | 225..=226 | 240..=243 | SAND),
                |props| props.tags.iter().any(|t| t == "GROWS_SUGAR_CANE"),
            ) && Direction::HORIZONTAL
                .iter()
                .any(|&d| water(self.world.block(soil.offset(d)))))
    }

    pub(super) fn check_cane_support(&mut self, mut p: BlockPos) {
        if self.world.block(p) != SUGARCANE || self.cane_can_stay(p) {
            return;
        }
        // Each removal immediately notifies the next segment in Java.
        while self.world.block(p) == SUGARCANE {
            self.world.set_block(p, AIR, 0);
            self.drop_mined_item(p, ItemStack::new(SUGARCANE_ITEM, 1));
            p = p.offset(Direction::Up);
        }
    }

    pub(super) fn neighborhood_fluids(&mut self, p: BlockPos) {
        let id = self.world.block(p);
        let nether = self.world.generator.world_type.is_nether();
        let dose = self.world.meta(p) & 15;
        let near = |test: fn(u16) -> bool| {
            Direction::ALL
                .into_iter()
                .any(|d| test(self.world.block(p.offset(d))))
        };
        let solid = if lava(id)
            && Direction::ALL
                .into_iter()
                .filter(|d| *d != Direction::Down)
                .any(|d| water(self.world.block(p.offset(d))))
        {
            Some(if nether {
                if dose == 0 { 801 } else { 800 }
            } else {
                match dose {
                    0 => OBSIDIAN,
                    1..=2 => 14,
                    3..=4 => COBBLE_STONE,
                    _ => 12,
                }
            })
        } else if water(id) && lava(self.world.block(p.offset(Direction::Up))) {
            Some(if nether {
                if dose == 0 { OBSIDIAN } else { 1033 }
            } else {
                13
            })
        } else {
            None
        };
        if let Some(solid) = solid {
            self.world.set_block(p, solid, 0);
            self.sounds.push((p, "random.fizz"));
            return;
        }
        if id == 230 && near(water) {
            self.world.set_block(p, SPONGE_WET, 0);
            for x in -2..=2 {
                for y in -2..=2 {
                    for z in -2..=2 {
                        let q = offset(p, x, y, z);
                        if water(self.world.block(q)) {
                            self.world.set_block(q, AIR, 0);
                        }
                    }
                }
            }
        } else if id == SPONGE_WET && (nether || near(|b| lava(b) || b == 801)) {
            self.world.set_block(p, 230, 0);
            self.sounds.push((p, "random.fizz"));
        }
    }
    fn light(&self, p: BlockPos) -> u8 {
        let light = self.world.packed_light(p);
        (light >> 4)
            .saturating_sub(self.sky_darkness(0.))
            .max(light & 15)
    }
    fn seasonal_growth(&self) -> f32 {
        match self.world.generator.world_type.season_config() {
            seasons::SeasonConfig::Fixed(s) => s.crop_growth_factor(),
            seasons::SeasonConfig::Cycle => self.seasons.season().crop_growth_factor(),
            _ => 1.,
        }
    }
    /// Positional cave ambience produced on this tick by the world.
    pub fn cave_sound(&self) -> Option<(BlockPos, f32)> {
        self.cave_sound
    }

    pub(super) fn grow_random_blocks(&mut self) {
        self.cave_sound_counter = self.cave_sound_counter.saturating_sub(1);
        self.cave_sound = None;
        let active = column(self.player.position);
        let mut chunks: Vec<_> = self
            .world
            .loaded_chunks()
            .filter(|c| c.x.abs_diff(active.x) <= 8 && c.z.abs_diff(active.z) <= 8)
            .collect();
        chunks.sort_unstable();
        // GameRules.RANDOM_TICK_SPEED, 4 by default.
        let random_ticks = self.rule_int("randomTickSpeed", 4);
        for c in chunks {
            self.random_lcg = self.random_lcg.wrapping_mul(3).wrapping_add(1013904223);
            if self.cave_sound_counter == 0 {
                let v = self.random_lcg >> 2;
                let p = BlockPos {
                    x: c.x * 16 + (v & 15),
                    y: (v / 65536) & 255,
                    z: c.z * 16 + ((v / 256) & 15),
                };
                if self.world.block(p) == AIR {
                    let light = self.world.packed_light(p);
                    let threshold = self.drop_rng.next_int_bounded(8) as u8;
                    let distance = effects::center(p).distance_squared(self.player.eye());
                    if light >> 4 == 0
                        && (light & 15) <= threshold
                        && distance > 4.
                        && distance < 64.
                    {
                        self.cave_sound = Some((p, 0.8 + self.drop_rng.next_float() * 0.2));
                        self.cave_sound_counter =
                            6000 + self.drop_rng.next_int_bounded(12000) as u16;
                    }
                }
            }
            for section in 0..16 {
                for _ in 0..random_ticks {
                    self.random_lcg = self.random_lcg.wrapping_mul(3).wrapping_add(1013904223);
                    let v = self.random_lcg >> 2;
                    // The Java expression masks with (15 + section * 16).
                    let p = BlockPos {
                        x: c.x * 16 + (v & 15),
                        y: (v / 4096) & (15 + section * 16),
                        z: c.z * 16 + ((v / 256) & 15),
                    };
                    self.random_block(p);
                }
            }
        }
    }
    fn random_block(&mut self, p: BlockPos) {
        let id = self.world.block(p);
        let up = p.offset(Direction::Up);
        match id {
            GRASS | 201 | GRASS_SCORCHED => {
                let dirt = if id == GRASS_SCORCHED {
                    DIRT_SCORCHED
                } else {
                    DIRT
                };
                let light = self.light(up);
                if light < 4 && self.world.blocks.light_block(self.world.block(up)) > 2 {
                    self.world.set_block(p, dirt, 0);
                } else if light >= 9 {
                    for _ in 0..4 {
                        let q = offset(
                            p,
                            self.drop_rng.next_int_bounded(3) - 1,
                            self.drop_rng.next_int_bounded(5) - 3,
                            self.drop_rng.next_int_bounded(3) - 1,
                        );
                        let u = q.offset(Direction::Up);
                        if self.world.block(q) == dirt
                            && self.light(u) >= 4
                            && self.world.blocks.light_block(self.world.block(u)) <= 2
                        {
                            self.world.set_block(q, id, 0);
                        }
                    }
                }
            }
            CACTUS | SUGARCANE if self.world.block(up) == AIR => {
                if self.world.block(offset(p, 0, -1, 0)) != id
                    || self.world.block(offset(p, 0, -2, 0)) != id
                {
                    let age = self.world.meta(p).wrapping_add(1) & 15;
                    self.world.set_block(p, id, age);
                    if age == 0 {
                        self.world.set_block(up, id, 0);
                    }
                }
            }
            ICE if (self.world.packed_light(p) & 15)
                > 11u8.saturating_sub(self.world.blocks.light_block(ICE)) =>
            {
                self.world.set_block(p, FLUID_WATER_FLOWING, 0);
            }
            690 | 691 if self.light(up) >= 9 => self.crop(p, id),
            700 => self.hydrate(p),
            FIRE => self.fire_tick(p),
            310..=319 if self.light(up) >= 9 => {
                if self
                    .drop_rng
                    .next_int_bounded((30. / self.seasonal_growth()) as i32)
                    == 0
                {
                    let m = self.world.meta(p);
                    if m & 8 == 0 {
                        self.world.set_block(p, id, m | 8);
                    } else {
                        worldgen::decorator::grow_sapling(&mut self.world, p, &mut self.drop_rng);
                    }
                }
            }
            290..=300 if self.world.meta(p) & 9 == 8 => self.decay(p, id),
            MUSHROOM_RED | MUSHROOM_BROWN if self.drop_rng.next_int_bounded(25) == 0 => {
                let mut q = offset(
                    p,
                    self.drop_rng.next_int_bounded(3) - 1,
                    self.drop_rng.next_int_bounded(2) - self.drop_rng.next_int_bounded(2),
                    self.drop_rng.next_int_bounded(3) - 1,
                );
                let suitable = |w: &World, q| {
                    w.block(q) == AIR && w.blocks.is_solid(w.block(q.offset(Direction::Down))) && {
                        let l = w.packed_light(q);
                        (l >> 4).max(l & 15) < 13
                    }
                };
                if suitable(&self.world, q) {
                    q.x = p.x + self.drop_rng.next_int_bounded(3) - 1;
                    q.z = p.z + self.drop_rng.next_int_bounded(3) - 1;
                    if suitable(&self.world, q) {
                        self.world.set_block(q, id, 0);
                    }
                }
            }
            _ => {}
        }
    }
    fn crop(&mut self, p: BlockPos, id: u16) {
        let age = self.world.meta(p);
        if age >= if id == 690 { 7 } else { 6 } {
            return;
        }
        let mut rate = 1.;
        let mut nx = false;
        let mut nz = false;
        let mut diagonal = false;
        for x in -1..=1 {
            for z in -1..=1 {
                let q = offset(p, x, 0, z);
                if self.world.block(q) == id {
                    nx |= x != 0 && z == 0;
                    nz |= x == 0 && z != 0;
                    diagonal |= x != 0 && z != 0;
                }
                let soil = if id == 690 { p } else { q }.offset(Direction::Down);
                if self.world.block(soil) == 700 {
                    let growth = if self.world.meta(soil) > 0 { 3. } else { 1. };
                    rate += if x == 0 && z == 0 {
                        growth
                    } else {
                        growth * 0.25
                    };
                }
            }
        }
        if id == 690 && (diagonal || nx && nz) {
            rate *= 0.5;
        }
        rate *= if self.world.meta(p.offset(Direction::Down)) & 16 != 0 {
            1.5
        } else {
            self.seasonal_growth()
        };
        if self.drop_rng.next_int_bounded((100. / rate) as i32) == 0 {
            if id == 691 && age == 4 {
                self.world.set_block(p, PUMPKIN, 0);
            } else {
                self.world.set_block(p, id, age + 1);
            }
        }
    }
    pub(super) fn hydrate(&mut self, p: BlockPos) {
        if !self.drop_rng.next_boolean() {
            return;
        }
        let meta = self.world.meta(p);
        let mut close = false;
        let mut wet = false;
        let mut linked = false;
        for x in -4i32..=4 {
            for y in -4i32..=4 {
                for z in -4i32..=4 {
                    let q = offset(p, x, y, z);
                    let b = self.world.block(q);
                    let near = x.abs().max(y.abs()).max(z.abs()) <= 1;
                    wet |= water(b);
                    close |= water(b) && near;
                    linked |= near && (b == MUD || b == 700 && self.world.meta(q) & 15 != 0);
                }
            }
        }
        let h = meta & 15;
        let rain = self.precipitation_at(p.offset(Direction::Up)).is_some();
        if !wet && !rain && h == 0 && self.world.block(p.offset(Direction::Up)) != 690 {
            self.world.set_block(p, DIRT, 0);
        } else if h < 15 && (close || wet && linked) {
            self.world.set_block(p, 700, meta + 1);
        } else if h > 0 && !wet && !rain {
            self.world.set_block(p, 700, meta - 1);
        }
    }
    fn decay(&mut self, p: BlockPos, id: u16) {
        let mut frontier = vec![p];
        let mut visited = BTreeSet::from([p]);
        for _ in 0..4 {
            let mut next = Vec::new();
            for q in frontier {
                for d in Direction::ALL {
                    let n = q.offset(d);
                    if !visited.insert(n) {
                        continue;
                    }
                    match self.world.block(n) {
                        280..=289 => {
                            self.world.set_block(p, id, self.world.meta(p) & !8);
                            return;
                        }
                        290..=300 => next.push(n),
                        _ => {}
                    }
                }
            }
            frontier = next;
        }
        let meta = self.world.meta(p);
        self.world.set_block(p, AIR, 0);
        if let Some(s) = inventory::harvest_drop(&self.registry, id, meta, None, &mut self.drop_rng)
        {
            self.drop_stack(s, effects::center(p), DVec3::ZERO);
        }
    }
    pub(super) fn farm_use(&mut self, p: BlockPos, face: Direction) -> bool {
        let Some(s) = self.inventory.held() else {
            return false;
        };
        let id = self.world.block(p);
        let up = p.offset(Direction::Up);
        let planted = match s.id {
            16418..=16422 | 16497
                if face != Direction::Down
                    && self.world.block(up) == AIR
                    && matches!(id, GRASS | 201 | DIRT | 210 | MUD) =>
            {
                self.world.set_block(p, 700, u8::from(id == MUD));
                if !self.player.creative {
                    let max = self.registry.item_props(s.id).map_or_else(
                        || match s.id {
                            16418 => 64,
                            16419 => 128,
                            16421 => 1536,
                            16497 => 4608,
                            _ => 384,
                        },
                        |v| v.max_damage,
                    );
                    let i = self.inventory.active_slot_index();
                    let slot = &mut self.inventory.slots[i];
                    if let Some(tool) = slot {
                        tool.meta = tool.meta.saturating_add(1);
                        if i32::from(tool.meta) > max {
                            *slot = None;
                        }
                    }
                }
                if matches!(id, GRASS | 201) && self.drop_rng.next_int_bounded(5) == 0 {
                    self.drop_stack(ItemStack::new(16423, 1), effects::center(up), DVec3::ZERO);
                }
                return true;
            }
            16423 | 16530 if id == 700 && face == Direction::Up && self.world.block(up) == AIR => {
                self.world
                    .set_block(up, if s.id == 16423 { 690 } else { 691 }, 0)
            }
            DYE if s.meta == 15 => match id {
                690 if self.world.meta(p) < 7 => self.world.set_block(p, id, 7),
                691 if self.world.meta(p) < 5 => self.world.set_block(p, PUMPKIN, 0),
                700 if self.world.meta(p) & 16 == 0 => {
                    self.world.set_block(p, id, self.world.meta(p) | 16)
                }
                CACTUS | SUGARCANE => {
                    let mut q = up;
                    while self.world.block(q) == id {
                        q = q.offset(Direction::Up);
                    }
                    self.world.block(q) == AIR && self.world.set_block(q, id, 0)
                }
                310..=319 => {
                    worldgen::decorator::grow_sapling(&mut self.world, p, &mut self.drop_rng)
                }
                _ => false,
            },
            _ => false,
        };
        if planted && !self.player.creative {
            self.inventory.take_one();
        }
        planted
    }
}

impl Sim {
    pub(super) fn fill_bucket(&mut self, kind: crate::bucket::BucketContent) -> bool {
        let Some(mut s) = self.inventory.held() else {
            return false;
        };
        let previous = s.bucket_contents();
        let charges = previous.map_or(0, |(_, n)| n);
        if charges >= s.bucket_capacity() || previous.is_some_and(|(k, _)| k != kind) {
            return false;
        }
        s.bucket_fill(kind, charges + 1);
        if s.count == 1 {
            self.inventory.slots[self.inventory.active_slot_index()] = Some(s);
        } else {
            self.inventory.take_one();
            s.count = 1;
            if self.inventory.insert(s, &self.registry) > 0 {
                self.drop_stack(s, self.player.position, DVec3::ZERO);
            }
        }
        true
    }
    pub(super) fn use_bucket(&mut self) -> bool {
        use crate::bucket::BucketContent::*;
        let Some(mut s) = self.inventory.held().filter(|s| s.bucket_capacity() > 0) else {
            return false;
        };
        let contents = s.bucket_contents();
        if let Some((Milk, n)) = contents {
            if !self.player.creative {
                s.bucket_fill(Milk, n - 1);
                self.inventory.slots[self.inventory.active_slot_index()] = Some(s);
            }
            return true;
        }
        if let Some(h) = physics::raycast(
            &self.world,
            self.player.eye(),
            self.player.look(),
            self.player.reach(),
            true,
        ) {
            let state = match self.world.block(h.pos) {
                FLUID_WATER_FLOWING | FLUID_WATER_STILL => Some(Water),
                FLUID_LAVA_FLOWING | FLUID_LAVA_STILL => Some(Lava),
                _ => None,
            };
            if let Some(state) = state
                && self.world.meta(h.pos) == 0
                && self.fill_bucket(state)
            {
                self.world.set_block(h.pos, AIR, 0);
                self.sounds.push((h.pos, "item.pickup"));
                return true;
            }
        }
        if let Some((state @ (Water | Lava), n)) = contents
            && let Some(h) = self.target()
        {
            let p = if self.world.blocks.is_replaceable(self.world.block(h.pos)) {
                h.pos
            } else {
                h.pos.offset(h.face)
            };
            if self.world.blocks.is_replaceable(self.world.block(p))
                && self.world.set_block(
                    p,
                    if state == Water {
                        FLUID_WATER_FLOWING
                    } else {
                        FLUID_LAVA_FLOWING
                    },
                    0,
                )
            {
                if !self.player.creative {
                    s.bucket_fill(state, n - 1);
                    self.inventory.slots[self.inventory.active_slot_index()] = Some(s);
                }
                self.sounds.push((
                    p,
                    if state == Water {
                        "liquid.splash"
                    } else {
                        "liquid.lavapop"
                    },
                ));
                return true;
            }
        }
        true
    }
}

impl Sim {
    pub(super) fn fire_tick(&mut self, p: BlockPos) {
        let below = p.offset(Direction::Down);
        let floor = self.world.block(below);
        let infinite = self
            .registry
            .block_props(floor)
            .map_or(matches!(floor, 800 | 802 | 803 | 806), |b| {
                b.tags.iter().any(|t| t == "INFINITE_BURN")
            });
        let burns = |w: &World, reg: &RegistryBundle, q| {
            reg.block_props(w.block(q)).map_or(0, |b| b.flammability)
        };
        let neighbor = Direction::ALL
            .into_iter()
            .any(|d| burns(&self.world, &self.registry, p.offset(d)) > 0);
        let rain = |s: &Sim, q| {
            s.precipitation_at(q).is_some()
                && s.world.height(q.x, q.z).is_some_and(|h| q.y >= h - 1)
        };
        if (!neighbor && !self.world.blocks.is_opaque(floor))
            || (!infinite
                && std::iter::once(p)
                    .chain(Direction::HORIZONTAL.map(|d| p.offset(d)))
                    .any(|q| rain(self, q)))
        {
            self.world.set_block(p, AIR, 0);
            return;
        }
        let age = self.world.meta(p) & 15;
        if age < 15 {
            let new = age + (self.drop_rng.next_int_bounded(3) / 2) as u8;
            self.world.set_block(p, FIRE, new);
        }
        if !infinite && !neighbor {
            if age > 3 {
                self.world.set_block(p, AIR, 0);
            }
            return;
        }
        if !infinite
            && age == 15
            && burns(&self.world, &self.registry, below) == 0
            && self.drop_rng.next_int_bounded(4) == 0
        {
            self.world.set_block(p, AIR, 0);
            return;
        }
        for d in [
            Direction::East,
            Direction::West,
            Direction::Down,
            Direction::Up,
            Direction::North,
            Direction::South,
        ] {
            let q = p.offset(d);
            let id = self.world.block(q);
            let chance = if d.is_horizontal() { 300 } else { 250 };
            let catch = self.registry.block_props(id).map_or(0, |b| b.burn_chance);
            if self.drop_rng.next_int_bounded(chance) >= i32::from(catch) {
                continue;
            }
            if id == 580 {
                self.ignite_tnt(q, false);
            } else if (280..=287).contains(&id) {
                self.world.set_block(q, 1072, self.world.meta(q));
            } else if self.drop_rng.next_int_bounded(i32::from(age) + 10) < 5 && !rain(self, q) {
                let new = (age + (self.drop_rng.next_int_bounded(5) / 4) as u8).min(15);
                self.world.set_block(q, FIRE, new);
            } else {
                self.world.set_block(q, AIR, 0);
            }
        }
        for x in -1..=1 {
            for z in -1..=1 {
                for y in -1..=4 {
                    let q = offset(p, x, y, z);
                    if self.world.block(q) != AIR || rain(self, q) {
                        continue;
                    }
                    let chance = Direction::ALL
                        .into_iter()
                        .map(|d| burns(&self.world, &self.registry, q.offset(d)))
                        .max()
                        .unwrap_or(0);
                    let threshold = (i32::from(chance) + 40) / (i32::from(age) + 30);
                    if chance > 0
                        && threshold > 0
                        && self.drop_rng.next_int_bounded(100 * (1 + (y - 1).max(0))) <= threshold
                    {
                        self.world.set_block(
                            q,
                            FIRE,
                            (age + (self.drop_rng.next_int_bounded(5) / 4) as u8).min(15),
                        );
                    }
                }
            }
        }
    }
    pub fn sleep_at(&mut self, p: BlockPos) {
        if self.player.dead
            || self.player.sleeping
            || self.player.position.distance_squared(effects::center(p))
                > self.player.reach().powi(2)
        {
            return;
        }
        let m = self.world.meta(p);
        let dir = crate::redstone::repeater_input(m);
        let (head, foot) = if m & 8 == 0 {
            (p.offset(dir), p)
        } else {
            (p, p.offset(dir.opposite()))
        };
        if self.world.block(head) != 610 || self.world.block(foot) != 610 {
            return;
        }
        if self.world.generator.world_type.is_nether() {
            self.world.set_block(head, AIR, 0);
            self.world.set_block(foot, AIR, 0);
            self.award("sleep_nether");
            self.feedback.push("The bed exploded.".into());
            // BlockLogicBed: a flaming blast with no exploder.
            let blast = crate::entities::Blast {
                source: crate::entities::BlastSource::World,
                flaming: true,
            };
            self.explode_from(effects::center(p), 5., blast);
            return;
        }
        let center = effects::center(head);
        if self.world.meta(head) & 4 != 0 {
            self.feedback.push("This bed is occupied.".into());
            return;
        }
        self.bed_spawn = Some(head);
        if !self.rule_or("allowSleeping", true) {
            self.feedback
                .push("Sleeping is disabled in this world.".into());
            return;
        }
        if self.sky_darkness(0.) < 4 && self.weather().current != Weather::Storm {
            self.feedback.push("You can only sleep at night.".into());
            return;
        }
        if self.entities.extended_entities().any(|e| {
            matches!(e.pose.kind,entities::WorldEntityKind::Mob(k) if (k as u8)<30)
                && (e.pose.position - center)
                    .abs()
                    .cmple(DVec3::new(8., 5., 8.))
                    .all()
        }) {
            self.feedback
                .push("You cannot sleep while monsters are nearby.".into());
            return;
        }
        self.player.sleeping = true;
        self.player.sleep_ticks = 0;
        self.player.sleep_pos = Some(head);
        self.player.position = center;
        self.player.velocity = DVec3::ZERO;
        self.world.set_block(head, 610, self.world.meta(head) | 4);
    }
    pub fn drain_feedback(&mut self) -> Vec<String> {
        std::mem::take(&mut self.feedback)
    }
    fn safe_exit(&self, p: BlockPos) -> Option<DVec3> {
        for dy in [0, 1, -1] {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let q = offset(p, dx, dy, dz);
                    let pos = effects::center(q) - DVec3::Y * 0.5;
                    let body = Player::new(pos).bounds();
                    if self.world.contains(q)
                        && self
                            .world
                            .blocks
                            .is_solid(self.world.block(q.offset(Direction::Down)))
                        && physics::obstacles(&self.world, body).is_empty()
                        && !self.world.blocks.is_liquid(self.world.block(q))
                    {
                        return Some(pos);
                    }
                }
            }
        }
        None
    }
    pub(super) fn respawn_position(&self) -> DVec3 {
        self.bed_spawn
            .and_then(|p| self.safe_exit(p))
            .unwrap_or(self.spawn_position)
    }
    pub fn wake_up(&mut self) {
        if let Some(head) = self.player.sleep_pos.take() {
            if self.world.block(head) == 610 {
                self.world.set_block(head, 610, self.world.meta(head) & !4);
            }
            self.player.position = self
                .safe_exit(head)
                .unwrap_or(effects::center(head) + DVec3::Y * 0.5);
        }
        self.player.sleeping = false;
        self.player.sleep_ticks = 0;
    }
    pub(super) fn tick_sleep(&mut self) {
        let Some(head) = self.player.sleep_pos else {
            return;
        };
        if self.world.block(head) != 610 || self.player.dead {
            self.wake_up();
            return;
        }
        self.player.sleep_ticks = self.player.sleep_ticks.saturating_add(1);
        // Player.onLivingUpdate: daylight wakes a sleeper unless it is storming.
        if self.sky_darkness(0.) < 4 && self.weather().current != Weather::Storm {
            self.wake_up();
            return;
        }
        if self.player.sleep_ticks < 100 {
            return;
        }
        let tomorrow = self.seasons.time.saturating_add(24000);
        let sunrise = 6000 - (24000. * self.seasons.day_length()) as i64 / 2;
        self.seasons.time = tomorrow - tomorrow % 24000 + sunrise + 1000;
        self.bed_spawn = Some(head);
        self.wake_up();
        // World.wakeUpAllPlayers clears weather that makes rain particles.
        if matches!(
            self.weather().current,
            Weather::Rain | Weather::Storm | Weather::BloodRain
        ) {
            let clear = Weather::default_for(self.world.generator.world_type);
            self.weather_manager.override_weather_randomly(clear);
        }
    }
}
