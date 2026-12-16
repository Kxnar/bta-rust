use super::*;
pub(super) fn offset(p: BlockPos, x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos {
        x: p.x + x,
        y: p.y + y,
        z: p.z + z,
    }
}
/// `World.tickBlocksAndAmbience`: the sampled cave cell must be farther than 2 and
/// closer than 8 blocks from `getClosestPlayer`, which measures from `Entity.y`: the
/// feet, not the eye (AUDIO-42).
pub(super) fn cave_cue_in_range(cell_center: glam::DVec3, player_feet: glam::DVec3) -> bool {
    let distance = cell_center.distance_squared(player_feet);
    distance > 4. && distance < 64.
}
fn water(id: u16) -> bool {
    matches!(id, FLUID_WATER_STILL | FLUID_WATER_FLOWING)
}
fn lava(id: u16) -> bool {
    matches!(id, FLUID_LAVA_STILL | FLUID_LAVA_FLOWING)
}
impl Sim {
    pub(super) fn infinite_fire_fuel(&self, fuel: u16, fire: u16) -> bool {
        let (tag, default) = match fire {
            FIRE_COLD => ("INFINITE_BURN_COLD", fuel == 810),
            FIRE_SULFURIC => (
                "INFINITE_BURN_SULFURIC",
                matches!(fuel, 820 | 1085..=1092 | 1098),
            ),
            _ => ("INFINITE_BURN", matches!(fuel, 800 | 802 | 803 | 806)),
        };
        self.registry
            .block_props(fuel)
            .map_or(default, |props| props.tags.iter().any(|t| t == tag))
    }

    fn has_normal_fire_floor(&self, fire_pos: BlockPos) -> bool {
        let below = fire_pos.offset(Direction::Down);
        let floor = self.world.block(below);
        self.world.blocks.is_opaque(floor)
            || (block_props::is_slab(floor) && self.world.meta(below) & 3 == 1)
    }

    fn has_flammable_neighbor(&self, pos: BlockPos) -> bool {
        Direction::ALL
            .into_iter()
            .any(|d| self.flammability(self.world.block(pos.offset(d))) > 0)
    }

    pub(super) fn can_fire_stay(&self, pos: BlockPos) -> bool {
        self.has_normal_fire_floor(pos) || self.has_flammable_neighbor(pos)
    }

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

    pub(super) fn cactus_can_stay(&self, p: BlockPos) -> bool {
        let floor = self.world.block(p.offset(Direction::Down));
        self.registry.block_props(floor).map_or_else(
            || matches!(floor, 202 | 221 | 222 | 225 | 226 | SAND | CACTUS),
            |props| props.tags.iter().any(|tag| tag == "GROWS_CACTI"),
        ) && Direction::HORIZONTAL.into_iter().all(|side| {
            !self
                .world
                .blocks
                .material_is_solid(self.world.block(p.offset(side)))
        })
    }

    // BlockLogicFlower.canPlaceAt checks soil alone. Only canStay also checks light.
    pub(super) fn flower_soil(&self, id: u16, p: BlockPos) -> bool {
        let floor = self.world.block(p.offset(Direction::Down));
        match id {
            MUSHROOM_BROWN | MUSHROOM_RED => self.world.blocks.is_opaque(floor),
            310..=319 | DEADBUSH if floor == SAND => true,
            _ => self.grows_flowers(floor),
        }
    }

    pub(super) fn algae_support(&self, p: BlockPos) -> bool {
        let below = p.offset(Direction::Down);
        let soil = self.world.block(below);
        self.world.meta(below) == 0
            && self.registry.block_props(soil).map_or_else(
                || water(soil),
                |props| props.tags.iter().any(|tag| tag == "IS_WATER"),
            )
    }

    // BlockLogicAlgae.onBonemealUsed walks horizontally over contiguous sources.
    fn spread_algae(&mut self, origin: BlockPos) {
        'attempt: for i in 0..128 {
            let mut p = origin;
            for _ in 0..i / 16 {
                p.x += self.drop_rng.next_int_bounded(3) - 1;
                p.z += self.drop_rng.next_int_bounded(3) - 1;
                let below = p.offset(Direction::Down);
                if !water(self.world.block(below)) || self.world.meta(below) != 0 {
                    continue 'attempt;
                }
            }
            if self.world.block(p) == AIR && self.drop_rng.next_float() > 0.75 {
                self.world.set_block(p, ALGAE, 0);
            }
        }
    }

    pub(super) fn check_plant_support(&mut self, p: BlockPos) {
        let id = self.world.block(p);
        let can_stay = match id {
            CACTUS => self.cactus_can_stay(p),
            ALGAE => self.algae_support(p),
            MUSHROOM_BROWN | MUSHROOM_RED => self.flower_soil(id, p),
            310..=323 | 330..=335 | 690..=691 => {
                let suitable = if matches!(id, 690..=691) {
                    self.world.block(p.offset(Direction::Down)) == 700
                } else {
                    self.flower_soil(id, p)
                };
                let sees_sky = self
                    .world
                    .height(p.x, p.z)
                    .is_some_and(|height| p.y >= height);
                // World.getFullBlockLightValue ignores the time of day.
                let light = self.world.packed_light(p);
                suitable && (sees_sky || (light >> 4).max(light & 15) >= 8)
            }
            _ => true,
        };
        if !can_stay {
            if id != ALGAE {
                self.drop_world_block_items(p);
            }
            self.world.set_block(p, AIR, 0);
        }
    }

    pub(super) fn check_farmland_cover(&mut self, p: BlockPos) {
        let id = self.world.block(p);
        if !matches!(id, 210 | 700) {
            return;
        }
        let cover = self.world.block(p.offset(Direction::Up));
        if !self.world.blocks.material_is_solid(cover) {
            return;
        }
        let soil = match id {
            210 if !matches!(cover, 90 | 91 | 711) => DIRT,
            // Pumpkins use the solid vegetable material, which does not spoil farmland.
            700 if !matches!(cover, 790..=793) => {
                if self.world.meta(p) & 15 == 0 {
                    DIRT
                } else {
                    MUD
                }
            }
            _ => return,
        };
        self.world.set_block(p, soil, 0);
    }

    pub(super) fn harvested_wheat(&mut self, p: BlockPos) {
        let soil = p.offset(Direction::Down);
        let meta = self.world.meta(soil);
        if meta & 16 != 0 && self.drop_rng.next_int_bounded(3) == 2 {
            self.world
                .set_metadata_without_neighbor_updates(soil, meta & !16);
        }
    }

    pub(super) fn check_sponge(&mut self, p: BlockPos) {
        let id = self.world.block(p);
        let near = |test: fn(u16) -> bool| {
            Direction::ALL
                .into_iter()
                .any(|d| test(self.world.block(p.offset(d))))
        };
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
        } else if id == SPONGE_WET
            && (self.world.generator.world_type.is_hot() || near(|b| lava(b) || b == 801))
        {
            self.world.set_block(p, 230, 0);
            self.drying_effects(p);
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
    /// `SeasonManager.getCurrentSeason` for a world type that has one of the
    /// overworld's seasons.
    fn current_season(&self) -> Option<seasons::Season> {
        match self.world.generator.world_type.season_config() {
            seasons::SeasonConfig::Fixed(_) | seasons::SeasonConfig::Cycle => {
                Some(self.seasons.season())
            }
            _ => None,
        }
    }
    /// The tail of `BlockLogicGrass.updateTick`: a plant above the grass in Spring.
    fn seed_grass(&mut self, up: BlockPos) {
        if self.current_season() != Some(seasons::Season::Spring)
            || self.world.block(up) != AIR
            || !self.rule_or("doSeasonalGrowth", true)
            || self.drop_rng.next_int_bounded(256) != 0
        {
            return;
        }
        let plant = match self.drop_rng.next_int_bounded(400) {
            0..26 => FLOWER_RED,
            26..41 => FLOWER_YELLOW,
            41..60 => match self
                .world
                .biome_at(up)
                .and_then(|b| b.strip_prefix("minecraft:overworld."))
            {
                Some("birch_forest" | "seasonal_forest") => FLOWER_PINK,
                Some("meadow" | "boreal_forest" | "shrubland") => FLOWER_PURPLE,
                Some("forest" | "swampland" | "rainforest" | "caatinga") => FLOWER_LIGHT_BLUE,
                _ => return,
            },
            _ if self.drop_rng.next_int_bounded(8) == 0 => TALLGRASS_FERN,
            _ => TALLGRASS,
        };
        self.world.set_block(up, plant, 0);
    }
    /// `BlockLogicFlower.updateTick` for plants that Winter kills.
    fn tick_flower(&mut self, p: BlockPos) {
        self.check_plant_support(p);
        if self.current_season() == Some(seasons::Season::Winter)
            && self.world.meta(p) & 0x80 == 0
            && self.rule_or("doSeasonalGrowth", true)
            && self.drop_rng.next_int_bounded(256) == 0
        {
            self.world.set_block(p, AIR, 0);
        }
    }
    /// The tail of `BlockLogicLeavesOak.updateTick`. Its loop ends at the first
    /// block that is not air, so an existing layer never gets thicker.
    fn drop_oak_leaves(&mut self, p: BlockPos) {
        if self.drop_rng.next_int_bounded(128) != 0
            || self.current_season() != Some(seasons::Season::Fall)
        {
            return;
        }
        for y in 1..16 {
            let q = offset(p, 0, -y, 0);
            if self.world.block(q) != AIR {
                return;
            }
            let floor = self.world.block(q.offset(Direction::Down));
            if self.world.contains(q)
                && super::layers::has_layer_support(&self.world, q, LAYER_LEAVES_OAK)
                && self.world.blocks.material_blocks_motion(floor)
            {
                self.world.set_block(q, LAYER_LEAVES_OAK, 0);
                return;
            }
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
        // GameRules.RANDOM_TICK_SPEED, 4 by default.
        let random_ticks = self.rule_integer("randomTickSpeed", 4);
        let season = self.seasons.season();
        let weather = self
            .weather_manager
            .active_weather()
            .map(|_| self.weather_manager.snapshot());
        let (x0, x1) = (active.x.saturating_sub(9), active.x.saturating_add(9));
        let (z0, z1) = (active.z.saturating_sub(9), active.z.saturating_add(9));
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                let c = ChunkPos { x: cx, z: cz };
                if !self.world.has_chunk(c) {
                    continue;
                }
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
                        if light >> 4 == 0
                            && (light & 15) <= threshold
                            && cave_cue_in_range(effects::center(p), self.player.position)
                        {
                            self.cave_sound = Some((p, 0.8 + self.drop_rng.next_float() * 0.2));
                            self.cave_sound_counter =
                                6000 + self.drop_rng.next_int_bounded(12000) as u16;
                        }
                    }
                }
                // WEATHER-01: the weather column is the same generator's next sample.
                if let Some(weather) = weather {
                    self.random_lcg = self.random_lcg.wrapping_mul(3).wrapping_add(1013904223);
                    let v = self.random_lcg >> 2;
                    let column = (c.x * 16 + (v & 15), c.z * 16 + ((v / 256) & 15));
                    let (entities, player) = (&self.entities, self.player.bounds());
                    if let Some(strike) = weather::environment_update(
                        &mut self.world,
                        weather,
                        season,
                        &mut self.drop_rng,
                        column,
                        || entities.living_bounds().chain([player]).collect(),
                    ) {
                        self.lightning.strike(strike);
                    }
                }
                let mut draw = 0;
                while let Some(p) =
                    self.world
                        .next_random_tick(c, random_ticks, &mut draw, &mut self.random_lcg)
                {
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
                    self.seed_grass(up);
                }
            }
            TALLGRASS | TALLGRASS_FERN | 330..=335 => self.tick_flower(p),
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
            DEADBUSH | 323 => self.check_plant_support(p),
            // Bone piles, soul catchers and boulders inherit BlockLogicFlower.checkAlive.
            1030 | 1031 | BOULDER_MAGMATIC | BOULDER_SULFURIC => {
                self.check_block_support_at(p, id, |_| AIR);
            }
            ICE if (self.drop_rng.next_int_bounded(8) == 0
                && self.world.generator.world_type.is_hot())
                || (self.world.packed_light(p) & 15)
                    > 11u8.saturating_sub(self.world.blocks.light_block(ICE)) =>
            {
                self.world.set_block(p, FLUID_WATER_FLOWING, 0);
            }
            // The world drop cause leaves nothing behind.
            LAYER_SNOW => {
                let season = self.seasons.season();
                if weather::snow_layer_melts(&self.world, p, season) {
                    self.world.set_block(p, AIR, 0);
                }
            }
            BLOCK_SNOW if self.world.packed_light(p) & 15 > 11 => {
                self.drop_mined_item(p, ItemStack::new(AMMO_SNOWBALL, 4));
                self.world.set_block(p, AIR, 0);
            }
            LAYER_LEAVES_OAK
                if self.seasons.season() != crate::seasons::Season::Fall
                    && self.world.generator.world_type.season_config()
                        != seasons::SeasonConfig::None =>
            {
                self.thin_leaf_layer(p);
            }
            690 | 691 => {
                self.check_plant_support(p);
                if self.world.block(p) == id && self.light(up) >= 9 {
                    self.crop(p, id);
                }
            }
            700 => self.hydrate(p),
            FIRE | FIRE_COLD | FIRE_SULFURIC => self.fire_tick(p),
            MAGMA | BRIMTHAW => self.melt_block(p, id),
            THERMAL_VENT => self.tick_vent(p),
            FLUID_LAVA_STILL => self.still_lava_tick(p),
            821 | 827 if self.dimension == 1 && self.drop_rng.next_int_bounded(10) == 0 => {
                let face = Direction::ALL[self.drop_rng.next_int_bounded(6) as usize];
                if self.world.block(p.offset(face)) == AIR {
                    self.particle(
                        ParticleKind::Rubyglass { face },
                        DVec3::new(p.x.into(), p.y.into(), p.z.into()),
                    );
                }
            }
            825 => self.grow_rubyglass(p),
            240..=243 => self.spread_moss(p),
            310..=319 => {
                if id != 319 && self.world.block(p.offset(Direction::Down)) == SAND {
                    self.world.set_block(p, DEADBUSH, 0);
                }
                self.check_plant_support(p);
                // BlockLogicSaplingPine runs the base callback first, then rechecks
                // light and metadata even when the first roll already grew a tree.
                // Chunk.setBlockIDWithMetadata queues block light propagation. The
                // second callback still sees the old emitted light under the trunk.
                let block_light = if id == 312 {
                    self.world.packed_light(up) & 15
                } else {
                    0
                };
                let seasonal = (30. / self.seasonal_growth()) as i32;
                for bound in std::iter::once(seasonal).chain((id == 312).then_some(30)) {
                    if (block_light < 9 && self.light(up) < 9)
                        || self.drop_rng.next_int_bounded(bound) != 0
                    {
                        continue;
                    }
                    let meta = self.world.meta(p);
                    if meta & 8 == 0 {
                        self.world
                            .set_metadata_without_neighbor_updates(p, meta | 8);
                    } else {
                        worldgen::decorator::grow_sapling(&mut self.world, p, &mut self.drop_rng);
                    }
                }
            }
            290..=300 => self.tick_leaves(p, id),
            MUSHROOM_RED | MUSHROOM_BROWN if self.drop_rng.next_int_bounded(25) == 0 => {
                let mut q = offset(
                    p,
                    self.drop_rng.next_int_bounded(3) - 1,
                    self.drop_rng.next_int_bounded(2) - self.drop_rng.next_int_bounded(2),
                    self.drop_rng.next_int_bounded(3) - 1,
                );
                let suitable = |w: &World, q| {
                    w.contains(q)
                        && w.block(q) == AIR
                        && w.blocks.is_opaque(w.block(q.offset(Direction::Down)))
                        && {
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
    pub(super) fn tick_leaves(&mut self, p: BlockPos, id: u16) {
        use crate::seasons::Season;
        if self.world.meta(p) & 9 == 8 {
            self.decay(p, id);
        }
        if id == LEAVES_OAK {
            self.drop_oak_leaves(p);
            return;
        }
        if self.world.block(p) != id {
            return;
        }
        let meta = self.world.meta(p);
        let growth = meta >> 4;
        let season = self.seasons.season();
        let next = match id {
            LEAVES_CHERRY_FLOWERING if season == Season::Spring => {
                (self.drop_rng.next_int_bounded(20) == 0 && growth == 0).then_some(1)
            }
            LEAVES_CHERRY_FLOWERING if growth > 0 => Some(0),
            LEAVES_CACAO if self.drop_rng.next_int_bounded(50) == 0 => {
                // The Java 8.0.1 summer path checks for null block types.
                // The normal world reports AIR for empty cells.
                (season != Season::Summer && growth > 0).then_some(0)
            }
            _ => None,
        };
        if let Some(growth) = next {
            self.world.set_block(p, id, meta & 15 | growth << 4);
            self.schedule_tick(p, id, self.ticks + 10);
        }
    }

    pub(super) fn harvest_foliage(&mut self, pos: BlockPos, by_player: bool) -> bool {
        let id = self.world.block(pos);
        let meta = self.world.meta(pos);
        if !matches!(id, LEAVES_CHERRY_FLOWERING | LEAVES_CACAO) || meta >> 4 == 0 {
            return false;
        }
        if by_player {
            self.sounds.push((pos, "item.pickup"));
        }
        if let Some(drop) =
            inventory::harvest_drop(&self.registry, id, meta, None, &mut self.drop_rng)
        {
            self.drop_mined_item(pos, drop);
        }
        self.world.set_block(pos, id, meta & 15);
        self.schedule_tick(pos, id, self.ticks + 10);
        true
    }

    pub(super) fn stack_flower(&mut self, pos: BlockPos, events: &mut Vec<SimEvent>) -> bool {
        let id = self.world.block(pos);
        let meta = self.world.meta(pos);
        if !matches!(id, 330..=335)
            || meta & 0x60 == 0x60
            || !self
                .inventory
                .held()
                .is_some_and(|item| item.id == id && item.count > 0)
        {
            return false;
        }
        self.world.set_block(pos, id, (meta + 0x20) | 0x80);
        if !self.player.creative() {
            self.inventory.take_one();
        }
        events.push(SimEvent::BlockPlacementSound { pos, id });
        true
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
                        280..=287 | LOG_SCORCHED => {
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
    fn grows_flowers(&self, floor: u16) -> bool {
        self.registry.block_props(floor).map_or_else(
            || matches!(floor, 11 | 16..=18 | 122 | 200..=202 | 220..=222 | 225..=226 | 240..=243 | 285),
            |props| props.tags.iter().any(|tag| tag == "GROWS_FLOWERS"),
        )
    }

    // ItemDye and BlockLogicFlower use identical walks but independent random streams.
    fn spread_bonemeal(&mut self, origin: BlockPos, flower: Option<u16>) {
        'attempt: for i in 0..128 {
            let mut p = origin;
            for _ in 0..i / 16 {
                let rng = if flower.is_some() {
                    &mut self.drop_rng
                } else {
                    &mut self.item_rng
                };
                p.x += rng.next_int_bounded(3) - 1;
                p.y += (rng.next_int_bounded(3) - 1) * rng.next_int_bounded(3) / 2;
                p.z += rng.next_int_bounded(3) - 1;
                if !self.grows_flowers(self.world.block(p.offset(Direction::Down))) {
                    continue 'attempt;
                }
            }
            let id = self.world.block(p);
            if let Some(source) = flower {
                if matches!(id, FLOWER_YELLOW..=FLOWER_ORANGE) {
                    self.add_flower_stem(p, id);
                } else if self.registry.block_props(id).map_or_else(
                    || matches!(id, AIR | 270..=273 | 320..=324 | 630 | 633..=634 | 720..=721 | 723 | 1030..=1031 | 1062..=1063),
                    |props| props.tags.iter().any(|tag| tag == "PLACE_OVERWRITES"),
                ) && self.drop_rng.next_float() > 0.75 {
                    self.world.set_block(p, source, 0);
                }
            } else if id == AIR {
                let plant = if self.item_rng.next_int_bounded(10) != 0 {
                    match self.world.block(p.offset(Direction::Down)) {
                        DIRT_SCORCHED | DIRT_SCORCHED_RICH => SPINIFEX,
                        _ => TALLGRASS,
                    }
                } else {
                    let roll = self.item_rng.next_int_bounded(12);
                    let biome = self.world.command_biome_at(p);
                    let biome = biome
                        .as_deref()
                        .and_then(|b| b.strip_prefix("minecraft:overworld."))
                        .unwrap_or_default();
                    match biome {
                        _ if roll == 0 => FLOWER_YELLOW,
                        _ if roll == 1 => FLOWER_RED,
                        "birch_forest" | "seasonal_forest" if roll < 4 => FLOWER_PINK,
                        "meadow" | "boreal_forest" | "shrubland" if roll < 6 => FLOWER_PURPLE,
                        "forest" | "swampland" | "rainforest" | "grasslands" | "caatinga"
                            if roll < 8 =>
                        {
                            FLOWER_LIGHT_BLUE
                        }
                        "plains" | "grasslands" | "outback" | "outback.grassy" if roll < 10 => {
                            FLOWER_ORANGE
                        }
                        _ => continue,
                    }
                };
                self.world.set_block(p, plant, 0);
            }
        }
    }

    fn add_flower_stem(&mut self, p: BlockPos, id: u16) {
        let meta = self.world.meta(p);
        if meta & 0x60 != 0x60 {
            self.world.set_block(p, id, meta + 0x20);
        }
    }

    /// ItemDye also runs for activators. None rejects the interaction, while
    /// Some(false) handles it without consuming the meal (e.g. a blocked cactus).
    pub(super) fn apply_bonemeal(&mut self, p: BlockPos) -> Option<bool> {
        let id = self.world.block(p);
        let up = p.offset(Direction::Up);
        let applied = match id {
            LEAVES_CHERRY_FLOWERING | LEAVES_CACAO => {
                use crate::seasons::Season;
                let (ripe, season) = if id == LEAVES_CHERRY_FLOWERING {
                    (1, Season::Spring)
                } else {
                    (4, Season::Summer)
                };
                let meta = self.world.meta(p);
                if meta >> 4 >= ripe {
                    return None;
                }
                if self.seasons.season() != season {
                    return Some(false);
                }
                self.world.set_block(p, id, meta & 15 | ripe << 4)
            }
            690 if self.world.meta(p) < 7 => self.world.set_block(p, id, 7),
            691 if self.world.meta(p) < 5 => self.world.set_block(p, PUMPKIN, 0),
            700 if self.world.meta(p) & 16 == 0 => {
                self.world.set_block(p, id, self.world.meta(p) | 16)
            }
            ALGAE => {
                self.spread_algae(p);
                true
            }
            CACTUS | SUGARCANE => {
                let mut q = up;
                while self.world.block(q) == id {
                    q = q.offset(Direction::Up);
                }
                let grew = self.world.block(q) == AIR && self.world.set_block(q, id, 0);
                return Some(id == SUGARCANE || grew);
            }
            310..=319 => {
                worldgen::decorator::grow_sapling(&mut self.world, p, &mut self.drop_rng);
                true
            }
            DIRT | DIRT_SCORCHED => {
                if self.world.blocks.light_block(self.world.block(up)) > 2 {
                    return Some(false);
                }
                let grass = match self.world.generator.world_type {
                    _ if id == DIRT_SCORCHED => GRASS_SCORCHED,
                    WorldType::OverworldRetro
                    | WorldType::OverworldIndev
                    | WorldType::OverworldClassic => 201,
                    _ => GRASS,
                };
                self.world.set_block(p, grass, 0)
            }
            FLOWER_YELLOW..=FLOWER_ORANGE => {
                self.add_flower_stem(p, id);
                self.spread_bonemeal(p, Some(id));
                true
            }
            240..=243 if self.bonemeal_moss(p) => true,
            _ if self.grows_flowers(id) => {
                self.spread_bonemeal(up, None);
                true
            }
            _ => false,
        };
        applied.then_some(true)
    }

    pub(super) fn farm_use(
        &mut self,
        p: BlockPos,
        face: Direction,
        events: &mut Vec<SimEvent>,
    ) -> bool {
        let Some(s) = self.inventory.held() else {
            return false;
        };
        let id = self.world.block(p);
        let up = p.offset(Direction::Up);
        let planted = match s.id {
            TOOL_SHOVEL_WOOD | TOOL_SHOVEL_STONE | TOOL_SHOVEL_IRON | TOOL_SHOVEL_DIAMOND
            | TOOL_SHOVEL_GOLD | TOOL_SHOVEL_STEEL
                if face != Direction::Down
                    && self.world.block(up) == AIR
                    && matches!(id, GRASS | 201 | DIRT | 700) =>
            {
                self.world.set_block(p, 210, 0);
                self.damage_held(1);
                events.push(SimEvent::BlockPlacementSound { pos: p, id });
                return true;
            }
            16418..=16422 | 16497
                if face != Direction::Down
                    && self.world.block(up) == AIR
                    && matches!(id, GRASS | 201 | DIRT | 210 | MUD) =>
            {
                self.world.set_block(p, 700, u8::from(id == MUD));
                self.damage_held(1);
                if matches!(id, GRASS | 201) && self.drop_rng.next_int_bounded(5) == 0 {
                    self.drop_stack(ItemStack::new(16423, 1), effects::center(up), DVec3::ZERO);
                }
                return true;
            }
            SEEDS_WHEAT | 16530 => {
                let target = if self.world.blocks.is_replaceable(id) {
                    p
                } else {
                    p.offset(face)
                };
                self.world.block(target.offset(Direction::Down)) == 700
                    && self.world.blocks.is_replaceable(self.world.block(target))
                    && self
                        .world
                        .set_block(target, if s.id == SEEDS_WHEAT { 690 } else { 691 }, 0)
            }
            DYE if s.meta == 15 => match self.apply_bonemeal(p) {
                Some(true) => true,
                Some(false) => return true,
                None => return false,
            },
            _ => false,
        };
        if planted && !self.player.creative() {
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
    pub(super) fn use_bucket(&mut self, events: &mut Vec<SimEvent>) -> bool {
        use crate::bucket::BucketContent::*;
        let Some(mut s) = self.inventory.held().filter(|s| s.bucket_capacity() > 0) else {
            return false;
        };
        let contents = s.bucket_contents();
        if let Some((kind @ (Milk | IceCream), n)) = contents {
            if kind == Milk || self.player.health < 20 {
                self.player
                    .eat_bucket_food(s.id, kind == Milk, self.rule("doInstantHealing"));
                let single = s.count == 1;
                let mut remainder = ItemStack { count: 1, ..s };
                remainder.bucket_fill(kind, n - 1);
                if single {
                    self.inventory.slots[self.inventory.active_slot_index()] = Some(remainder);
                } else {
                    self.inventory.take_one();
                    if self.inventory.insert(remainder, &self.registry) > 0 {
                        self.drop_stack(remainder, self.player.position, DVec3::ZERO);
                    }
                }
                self.bite_sound(if kind == Milk { 0 } else { 4 });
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
                FLUID_ACID_FLOWING | FLUID_ACID_STILL => Some(Acid),
                _ => None,
            };
            if let Some(state) = state
                && self.world.meta(h.pos) == 0
                && self.fill_bucket(state)
            {
                self.world.set_block(h.pos, AIR, 0);
                if state == Acid && contents.is_none() {
                    self.award("collect_acid");
                }
                let center = |coordinate: i32| f64::from(coordinate as f32 + 0.5);
                events.push(SimEvent::WorldSound {
                    key: "item.pickup",
                    at: DVec3::new(center(h.pos.x), center(h.pos.y), center(h.pos.z)),
                    volume: 2.2,
                    pitch: 0.5,
                });
                self.player.swing_arm();
                return true;
            }
            // A partially filled bucket only takes another charge from a source.
            if let (Some(target), Some((held, amount))) = (state, contents)
                && target == held
                && amount < s.bucket_capacity()
            {
                return true;
            }
        }
        if let Some((state @ (Water | Lava | Acid), n)) = contents
            && let Some(h) = self.target()
        {
            let p = if self.world.blocks.is_replaceable(self.world.block(h.pos)) {
                h.pos
            } else {
                h.pos.offset(h.face)
            };
            let (fluid, sound) = match state {
                Water => (FLUID_WATER_FLOWING, "liquid.splash"),
                Lava => (FLUID_LAVA_FLOWING, "liquid.lavapop"),
                Acid => (FLUID_ACID_FLOWING, "tile.acidbubble"),
                _ => unreachable!(),
            };
            let previous = self.world.block(p);
            let previous_meta = self.world.meta(p);
            if self.world.blocks.is_replaceable(previous) && self.world.set_block(p, fluid, 0) {
                self.note_fluid_placement(state, p);
                self.drop_replaced_block_items(p, previous, previous_meta);
                if !self.player.creative() {
                    s.bucket_fill(state, n - 1);
                    self.inventory.slots[self.inventory.active_slot_index()] = Some(s);
                }
                self.sounds.push((p, sound));
                self.player.swing_arm();
                return true;
            }
        }
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FireSpread {
    None,
    Foliage,
    All,
}

fn fire_foliage(id: u16) -> bool {
    // These are the registered log, leaf and moss logic classes.
    matches!(id, 240..=243 | 280..=287 | 290..=300 | 1072)
}

impl Sim {
    fn fire_rules(&self) -> (FireSpread, bool) {
        use bta_core::nbt::NbtTag;
        let saved_rule = |name| {
            self.game_rules
                .get(name)
                .or_else(|| self.world.storage.as_ref()?.level.game_rules.get(name))
        };
        let spread = saved_rule("fireSpread");
        if spread.is_none()
            && let Some(legacy) = saved_rule("doFireSpread")
        {
            let enabled = *legacy == NbtTag::Byte(1);
            return (
                if enabled {
                    FireSpread::All
                } else {
                    FireSpread::None
                },
                enabled,
            );
        }
        let spread = match spread {
            Some(NbtTag::String(value)) if value.eq_ignore_ascii_case("none") => FireSpread::None,
            Some(NbtTag::String(value)) if value.eq_ignore_ascii_case("foliage") => {
                FireSpread::Foliage
            }
            _ => FireSpread::All,
        };
        (spread, self.rule_or("doFireBurn", true))
    }

    fn flammability(&self, id: u16) -> u16 {
        self.registry.block_props(id).map_or(0, |b| b.flammability)
    }

    fn still_lava_tick(&mut self, mut p: BlockPos) {
        if self.fire_rules().0 == FireSpread::None {
            return;
        }
        for _ in 0..self.drop_rng.next_int_bounded(3) {
            p.x += self.drop_rng.next_int_bounded(3) - 1;
            p.y += 1;
            p.z += self.drop_rng.next_int_bounded(3) - 1;
            if !self.world.contains(offset(p, -2, 0, -2))
                || !self.world.contains(offset(p, -2, 0, 2))
                || !self.world.contains(offset(p, 2, 0, -2))
                || !self.world.contains(offset(p, 2, 0, 2))
            {
                continue;
            }
            let id = self.world.block(p);
            if id == AIR {
                if Direction::ALL
                    .into_iter()
                    .any(|dir| self.flammability(self.world.block(p.offset(dir))) > 0)
                {
                    self.world.set_block(p, FIRE, 0);
                    return;
                }
            } else if self.world.blocks.material_blocks_motion(id) {
                return;
            }
        }
    }

    pub(super) fn fire_tick(&mut self, p: BlockPos) {
        let below = p.offset(Direction::Down);
        let floor = self.world.block(below);
        let fire = self.world.block(p);
        let spread_fire = if fire == FIRE_SULFURIC { fire } else { FIRE };
        let infinite = self.infinite_fire_fuel(floor, fire);
        let normal_floor = self.has_normal_fire_floor(p);
        let (spread, do_burn) = self.fire_rules();
        let neighbor = self.has_flammable_neighbor(p);
        let rain = |s: &Sim, q| {
            s.precipitation_at(q).is_some()
                && s.world.height(q.x, q.z).is_some_and(|h| q.y >= h - 1)
        };
        if !neighbor && !normal_floor {
            self.world.set_block(p, AIR, 0);
        }
        if !infinite
            && std::iter::once(p)
                .chain(Direction::HORIZONTAL.map(|d| p.offset(d)))
                .any(|q| rain(self, q))
        {
            self.world.set_block(p, AIR, 0);
            return;
        }
        let age = self.world.meta(p);
        if age < 15 {
            let new = age + (self.drop_rng.next_int_bounded(3) / 2) as u8;
            let current = self.world.block(p);
            self.world.set_block(p, current, new);
        }
        if !infinite && !(do_burn && neighbor) {
            if !normal_floor || age > 3 {
                self.world.set_block(p, AIR, 0);
            }
            return;
        }
        if !infinite
            && age == 15
            && self.flammability(floor) == 0
            && self.drop_rng.next_int_bounded(4) == 0
        {
            self.world.set_block(p, AIR, 0);
            return;
        }
        if do_burn {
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
                if self.drop_rng.next_int_bounded(chance) >= i32::from(catch)
                    || (spread == FireSpread::Foliage && !fire_foliage(id))
                {
                    continue;
                }
                let result = fire_burn_result(id);
                if matches!(id, 280..=287 | 1072) {
                    self.world.set_block(q, result, self.world.meta(q));
                } else if spread != FireSpread::None
                    && self.drop_rng.next_int_bounded(i32::from(age) + 10) < 5
                    && !rain(self, q)
                {
                    if result != AIR {
                        continue;
                    }
                    let new = (age + (self.drop_rng.next_int_bounded(5) / 4) as u8).min(15);
                    self.world.set_block(q, spread_fire, new);
                } else {
                    self.world.set_block(
                        q,
                        result,
                        if result == AIR { 0 } else { self.world.meta(q) },
                    );
                }
                self.fire_ash(q);
                if id == 580 {
                    self.ignite_tnt(q, false);
                }
            }
        }
        if spread == FireSpread::None {
            return;
        }
        for x in -1..=1 {
            for z in -1..=1 {
                for y in -1..=4 {
                    let q = offset(p, x, y, z);
                    if q == p || self.world.block(q) != AIR {
                        continue;
                    }
                    let chance = Direction::ALL
                        .into_iter()
                        .map(|d| self.world.block(q.offset(d)))
                        .filter(|&id| spread != FireSpread::Foliage || fire_foliage(id))
                        .map(|id| self.flammability(id))
                        .max()
                        .unwrap_or(0);
                    let threshold = (i32::from(chance) + 40) / (i32::from(age) + 30);
                    if chance > 0
                        && threshold > 0
                        && self.drop_rng.next_int_bounded(100 * (1 + (y - 1).max(0))) <= threshold
                        && !std::iter::once(q)
                            .chain(Direction::HORIZONTAL.map(|d| q.offset(d)))
                            .any(|p| rain(self, p))
                    {
                        self.world.set_block(
                            q,
                            spread_fire,
                            (age + (self.drop_rng.next_int_bounded(5) / 4) as u8).min(15),
                        );
                    }
                }
            }
        }
    }

    fn fire_ash(&mut self, burnt: BlockPos) {
        const ASH_LAYER: u16 = 723;
        const ASH_BLOCK: u16 = 741;
        for _ in 0..6 {
            let position = DVec3::new(
                f64::from(burnt.x as f32 + self.drop_rng.next_float()),
                f64::from(burnt.y as f32 + self.drop_rng.next_float()),
                f64::from(burnt.z as f32 + self.drop_rng.next_float()),
            );
            self.particle(ParticleKind::AshMote, position);
        }
        if self.drop_rng.next_float() >= 0.5 {
            return;
        }
        let ash_ground = |sim: &Sim, pos| {
            let id = sim.world.block(pos);
            sim.world.blocks.is_opaque(id)
                || matches!(id, 190..=192 | 600..=601 | 640..=641 | 730 | 823 | 830..=831)
        };
        for depth in 0..16 {
            let pos = offset(burnt, 0, -depth, 0);
            if pos.y <= 0 {
                break;
            }
            let id = self.world.block(pos);
            if id == ASH_LAYER {
                let height = self.world.meta(pos) & 7;
                let (next, meta) = if height < 6 {
                    (ASH_LAYER, height + 1)
                } else {
                    (ASH_BLOCK, 0)
                };
                self.world.set_block(pos, next, meta);
                break;
            }
            if matches!(id, FIRE | FIRE_COLD | FIRE_SULFURIC) {
                continue;
            }
            if ash_ground(self, pos.offset(Direction::Down))
                && self.can_place_inside(pos)
                && super::layers::has_layer_support(&self.world, pos, ASH_LAYER)
            {
                self.world.set_block(pos, ASH_LAYER, 0);
                break;
            }
            if ash_ground(self, pos) || self.world.blocks.is_liquid(id) {
                break;
            }
        }
    }
}

/// Whether [`Sim::random_block`] has a case for `id`; its match arms and this
/// list must cover the same blocks.
pub(crate) fn has_random_tick(id: u16) -> bool {
    // The predicate runs for every draw, including air and inert stone.
    static TICKS: [bool; 16384] = {
        let mut ticks = [false; 16384];
        let mut i = 0;
        while i < ticks.len() {
            ticks[i] = random_tick_block(i as u16);
            i += 1;
        }
        ticks
    };
    TICKS[id as usize]
}

const fn random_tick_block(id: u16) -> bool {
    matches!(
        id,
        GRASS
            | 201
            | GRASS_SCORCHED
            | CACTUS
            | SUGARCANE
            | ICE
            | BLOCK_SNOW
            | LAYER_SNOW
            | LAYER_LEAVES_OAK
            | TALLGRASS
            | TALLGRASS_FERN
            | DEADBUSH | 323
            | 1030 | 1031 | BOULDER_MAGMATIC | BOULDER_SULFURIC
            | 330..=335
            | 690
            | 691
            | 700
            | FIRE
            | FIRE_COLD
            | FIRE_SULFURIC
            | FLUID_LAVA_STILL
            | MAGMA | BRIMTHAW
            | THERMAL_VENT
            | 821 | 825 | 827
            | 240..=243
            | 290..=300
            | 310..=319
            | MUSHROOM_RED
            | MUSHROOM_BROWN
    )
}

fn fire_burn_result(id: u16) -> u16 {
    match id {
        280..=287 | 1072 => 1072,
        240..=243 => id - 239,
        11 => 10,
        16..=18 => id - 4,
        122 => 121,
        _ => AIR,
    }
}

#[cfg(test)]
mod plant_tests {
    use super::*;
    use bta_core::rng::JavaRandom;

    const PLANT: BlockPos = BlockPos { x: 8, y: 40, z: 8 };
    const SOIL: BlockPos = BlockPos { x: 8, y: 39, z: 8 };

    fn scene() -> Sim {
        scene_in(WorldType::Empty)
    }
    /// A world whose seasons change, with nothing at chunk (0, 0).
    fn seasonal_scene() -> Sim {
        let mut sim = scene_in(WorldType::OverworldSkyblock);
        for y in 0..256 {
            for x in 0..16 {
                for z in 0..16 {
                    sim.world.set_block(BlockPos { x, y, z }, AIR, 0);
                }
            }
        }
        sim
    }
    fn scene_in(world_type: WorldType) -> Sim {
        let mut sim = Sim::new(World::new(12345, world_type)).unwrap();
        sim.world.ensure_chunk(PLANT.chunk()).unwrap();
        sim
    }

    /// The first seed whose draws below each bound are the given values.
    fn rolls(draws: &[(i32, i32)]) -> JavaRandom {
        (0..)
            .map(JavaRandom::new)
            .find(|rng| {
                let mut rng = rng.clone();
                draws.iter().all(|&(n, v)| rng.next_int_bounded(n) == v)
            })
            .unwrap()
    }

    fn season(sim: &mut Sim, season: crate::seasons::Season) {
        sim.seasons = crate::seasons::SeasonState::fixed(0, season);
    }

    #[test]
    fn crop_ticks_recheck_support_even_in_darkness() {
        let mut sim = scene();
        for crop in [690, 691] {
            sim.world.set_block(SOIL, 700, 1);
            sim.world.set_block(PLANT, crop, 1);
            sim.world.set_block(offset(PLANT, 0, 2, 0), STONE, 0);
            sim.world.write_light(PLANT, 0, 0);
            sim.random_block(PLANT);
            assert_eq!(sim.world.block(PLANT), AIR);
        }
    }

    #[test]
    fn cactus_growth_breaks_against_a_preexisting_wall() {
        let mut sim = scene();
        let top = PLANT.offset(Direction::Up);
        sim.world.set_block(SOIL, DIRT_SCORCHED, 0);
        sim.world.set_block(PLANT, CACTUS, 15);
        sim.world.set_block(top.offset(Direction::East), STONE, 0);
        sim.scheduled_blocks();
        sim.random_block(PLANT);
        assert_eq!(sim.world.block(top), CACTUS);
        sim.scheduled_blocks();
        assert_eq!(sim.world.block(top), AIR);
        assert_eq!(sim.world.block(PLANT), CACTUS);
        assert_eq!(sim.world.meta(PLANT), 0);
    }

    #[test]
    fn bonemeal_moss_requires_exposure_and_darkness() {
        let mut sim = scene_in(WorldType::NetherSkyblock);
        let pos = BlockPos { y: 142, ..PLANT };
        let target = pos.offset(Direction::West);
        let light = target.offset(Direction::Up);
        for source in 240..=243 {
            sim.world.set_block(pos, source, 0);
            sim.world.set_block(target, LOG_OAK, 2);
            sim.inventory.slots[0] = Some(ItemStack::with_meta(DYE, 2, 15));
            sim.world.set_block(light, TORCH_COAL, 5);
            assert!(!sim.bonemeal_moss(pos));
            assert_eq!(sim.world.block(target), LOG_OAK);
            sim.world.set_block(light, AIR, 0);
            assert!(sim.farm_use(pos, Direction::Up, &mut vec![]));
            assert_eq!(sim.world.block(target), LOG_OAK_MOSSY);
            assert_eq!(sim.inventory.held().unwrap().count, 1);
        }
        for face in Direction::ALL {
            sim.world.set_block(pos.offset(face), STONE, 0);
        }
        assert!(!sim.bonemeal_moss(pos));
        assert_eq!(sim.inventory.held().unwrap().count, 1);
    }

    #[test]
    fn wheat_seed_yield_is_independent_of_tool() {
        let sim = scene();
        for held in [None, Some(ItemStack::new(16422, 1))] {
            for roll in 0..3 {
                let mut rng = rolls(&[(3, roll)]);
                for age in 0..=7 {
                    let seeds = inventory::harvest_drop(&sim.registry, 690, age, held, &mut rng);
                    let count = if age == 7 { roll as u16 + 1 } else { 1 };
                    assert_eq!(seeds, Some(ItemStack::new(SEEDS_WHEAT, count)));
                }
            }
        }
    }

    #[test]
    fn algae_targets_sources_and_spreads_only_across_water() {
        let mut sim = scene();
        sim.world.blocks.palette.push(ALGAE);
        sim.player.position = DVec3::new(8.5, 40., 5.5);
        sim.player.pitch = 30.;
        sim.world.set_block(offset(SOIL, 0, 0, -3), STONE, 0);
        for x in -3..=3 {
            for z in 0..=3 {
                sim.world
                    .set_block(offset(SOIL, x, 0, z), FLUID_WATER_STILL, 0);
            }
        }
        sim.inventory.slots[0] = Some(ItemStack::new(ALGAE, 2));
        assert_eq!(sim.target().unwrap().pos, SOIL);
        sim.step(InputFrame {
            use_pressed: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(sim.world.block(PLANT), ALGAE);
        assert_eq!(sim.inventory.held(), Some(ItemStack::new(ALGAE, 1)));
        sim.world.set_block(offset(PLANT, 1, 0, 0), STONE, 0);
        sim.world
            .set_block(offset(SOIL, -1, 0, 0), FLUID_WATER_FLOWING, 1);
        sim.world
            .set_block(offset(SOIL, 0, 0, -2), FLUID_WATER_STILL, 0);
        sim.inventory.slots[0] = Some(ItemStack::with_meta(DYE, 1, 15));
        sim.drop_rng = JavaRandom::new(42);
        assert!(sim.farm_use(PLANT, Direction::Up, &mut Vec::new()));
        assert_eq!(sim.inventory.held(), None);
        assert_eq!(sim.world.block(offset(PLANT, 1, 0, 0)), STONE);
        assert_eq!(sim.world.block(offset(PLANT, -1, 0, 0)), AIR);
        assert_eq!(sim.world.block(offset(PLANT, 0, 0, -2)), AIR);
        assert!(
            (-3..=3).any(|x| (1..=3).any(|z| sim.world.block(offset(PLANT, x, 0, z)) == ALGAE))
        );
    }

    #[test]
    fn vegetation_harvest_requires_shears_or_gold() {
        let sim = scene();
        for id in [ALGAE, SPINIFEX, TALLGRASS, TALLGRASS_FERN, DEADBUSH] {
            for tool in [16487, 16528, TOOL_SHOVEL_GOLD] {
                let held = Some(ItemStack::new(tool, 1));
                assert_eq!(
                    inventory::harvest_drop(&sim.registry, id, 0, held, &mut JavaRandom::new(0)),
                    Some(ItemStack::new(id, 1))
                );
            }
            for count in 0..3 {
                let mut rng = rolls(&[(3, count)]);
                let drop = inventory::harvest_drop(&sim.registry, id, 0, None, &mut rng);
                assert_eq!(
                    drop,
                    (id == DEADBUSH && count > 0).then(|| ItemStack::new(16408, count as u16))
                );
            }
        }
    }

    #[test]
    fn pumpkin_growth_bounds_and_carving() {
        let mut sim = scene();
        for age in 0..=4 {
            sim.world.set_block(PLANT, 691, age);
            let bounds = physics::selection_bounds_at(&sim.world, PLANT, 691, age);
            let size = f64::from(age + 3) / 8.;
            assert_eq!(bounds.max_y - bounds.min_y, size);
            assert_eq!(bounds.max_x - bounds.min_x, size);
        }
        sim.player.position = DVec3::new(8.5, 39., 5.5);
        sim.player.yaw = 0.;
        sim.player.pitch = 0.;
        sim.world.set_block(offset(SOIL, 0, -1, -3), STONE, 0);
        for sword in [16395, 16396, 16400, 16404, 16411, 16493] {
            sim.inventory.slots[0] = Some(ItemStack::new(sword, 1));
            sim.world.set_block(PLANT, PUMPKIN, Direction::East as u8);
            sim.step(InputFrame {
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(sim.world.block(PLANT), PUMPKIN_CARVED_IDLE);
            assert_eq!(sim.world.meta(PLANT), Direction::North as u8);
            assert_eq!(sim.inventory.held().unwrap().meta, 1);
        }
    }

    #[test]
    fn hoe_to_harvest() {
        let mut sim = scene();
        let mut events = vec![];
        for hoe in [16418, 16419, 16420, 16421, 16422, 16497] {
            for soil in [GRASS, 201, DIRT, 210, MUD] {
                sim.inventory.slots[0] = Some(ItemStack::new(hoe, 1));
                sim.world.set_block(SOIL, soil, 0);
                assert!(!sim.farm_use(SOIL, Direction::Down, &mut events));
                sim.world.set_block(PLANT, LAYER_SNOW, 0);
                assert!(!sim.farm_use(SOIL, Direction::Up, &mut events));
                sim.world.set_block(PLANT, AIR, 0);
                assert!(sim.farm_use(SOIL, Direction::Up, &mut events));
                assert_eq!(sim.world.block(SOIL), 700);
                assert_eq!(sim.world.meta(SOIL), u8::from(soil == MUD));
                assert_eq!(sim.inventory.held().unwrap().meta, 1);
            }
        }
        for (seed, crop, ripe, age) in [(SEEDS_WHEAT, 690, 690, 7), (16530, 691, PUMPKIN, 0)] {
            sim.world.set_block(PLANT, AIR, 0);
            sim.world.set_block(SOIL, 700, 1);
            sim.inventory.slots[0] = Some(ItemStack::new(seed, 1));
            assert!(sim.farm_use(SOIL, Direction::Up, &mut events));
            assert_eq!(sim.world.block(PLANT), crop);
            assert!(sim.inventory.held().is_none());
            sim.inventory.slots[0] = Some(ItemStack::with_meta(DYE, 2, 15));
            assert!(sim.farm_use(SOIL, Direction::Up, &mut events));
            assert!(sim.farm_use(PLANT, Direction::Up, &mut events));
            assert_eq!((sim.world.block(PLANT), sim.world.meta(PLANT)), (ripe, age));
            sim.check_farmland_cover(SOIL);
            assert_eq!((sim.world.block(SOIL), sim.world.meta(SOIL)), (700, 17));
            assert!(sim.inventory.held().is_none());
        }
    }

    /// SEASON-01: grass grows plants in Spring and Winter kills natural ones.
    #[test]
    fn seasonal_layers_grass_leaves_and_snow() {
        // FARM-20: a scorched log supports leaves and marks them when removed.
        {
            let mut sim = scene();
            sim.world.set_block(SOIL, LOG_SCORCHED, 0);
            sim.world.set_block(PLANT, LEAVES_PINE, 8);
            sim.tick_leaves(PLANT, LEAVES_PINE);
            assert_eq!(
                (sim.world.block(PLANT), sim.world.meta(PLANT)),
                (LEAVES_PINE, 0)
            );
            sim.world.set_block(SOIL, AIR, 0);
            assert_eq!(sim.world.meta(PLANT), 8);
        }
        {
            use crate::seasons::Season;
            let mut sim = seasonal_scene();
            sim.world.set_block(SOIL, GRASS, 0);
            for (roll, extra, expected) in [
                (0, None, FLOWER_RED),
                (40, None, FLOWER_YELLOW),
                (60, Some(1), TALLGRASS),
                (399, Some(0), TALLGRASS_FERN),
            ] {
                sim.world.set_block(PLANT, AIR, 0);
                let mut draws = vec![(256, 0), (400, roll)];
                draws.extend(extra.map(|v| (8, v)));
                for (now, rule, plant) in [
                    (Season::Summer, "true", AIR),
                    (Season::Spring, "false", AIR),
                    (Season::Spring, "true", expected),
                ] {
                    season(&mut sim, now);
                    sim.execute_command(&format!("/gamerule doSeasonalGrowth {rule}"));
                    sim.drop_rng = rolls(&draws);
                    sim.seed_grass(PLANT);
                    assert_eq!(sim.world.block(PLANT), plant, "{now:?} {rule}");
                }
            }
            for (now, meta, plant) in [
                (Season::Fall, 0, FLOWER_RED),
                (Season::Winter, 0x80, FLOWER_RED),
                (Season::Winter, 0, AIR),
            ] {
                season(&mut sim, now);
                sim.world.set_block(PLANT, FLOWER_RED, meta);
                sim.drop_rng = rolls(&[(256, 0)]);
                sim.random_block(PLANT);
                assert_eq!(sim.world.block(PLANT), plant, "{now:?} {meta}");
            }
            // A plant on lost ground drops whatever the season.
            season(&mut sim, Season::Summer);
            sim.world.set_block(SOIL, STONE, 0);
            sim.world.set_block(PLANT, TALLGRASS, 0);
            sim.random_block(PLANT);
            assert_eq!(sim.world.block(PLANT), AIR);
        }
        {
            use crate::seasons::Season;
            let mut sim = seasonal_scene();
            sim.world.set_block(SOIL, STONE, 0);
            for (now, leaves, height, layer) in [
                (Season::Summer, LEAVES_OAK, 5, AIR),
                (Season::Fall, 291, 5, AIR),
                (Season::Fall, LEAVES_OAK, 16, AIR),
                (Season::Fall, LEAVES_OAK, 15, LAYER_LEAVES_OAK),
                (Season::Fall, LEAVES_OAK, 5, LAYER_LEAVES_OAK),
            ] {
                season(&mut sim, now);
                sim.world.set_block(PLANT, AIR, 0);
                let tree = offset(PLANT, 0, height, 0);
                sim.world.set_block(tree, leaves, 0);
                for _ in 0..2 {
                    // The second layer finds the first in its way and leaves it alone.
                    sim.drop_rng = rolls(&[(128, 0)]);
                    sim.random_block(tree);
                    assert_eq!(sim.world.block(PLANT), layer, "{now:?} {leaves} {height}");
                    assert_eq!(sim.world.meta(PLANT), 0);
                }
                sim.world.set_block(tree, AIR, 0);
            }
        }
        {
            let mut sim = seasonal_scene();
            sim.world.set_block(SOIL, STONE, 0);
            sim.world.set_block(PLANT, 721, 2);
            sim.seasons = crate::seasons::SeasonState::fixed(0, crate::seasons::Season::Fall);
            sim.drop_rng = JavaRandom::new(4096);
            sim.random_block(PLANT);
            assert_eq!(sim.world.meta(PLANT), 2);
            sim.seasons = crate::seasons::SeasonState::fixed(0, crate::seasons::Season::Winter);
            sim.random_block(PLANT);
            assert_eq!(sim.world.meta(PLANT), 1);
            sim.world.set_block(PLANT, 721, 130);
            sim.drop_rng = JavaRandom::new(4096);
            sim.random_block(PLANT);
            assert_eq!(sim.world.meta(PLANT), 130);
            sim.world.set_block(PLANT, 721, 0);
            sim.random_block(PLANT);
            assert_eq!(sim.world.block(PLANT), AIR);
        }
        {
            use crate::seasons::{Season, SeasonState};
            let mut sim = scene();
            assert!(has_random_tick(LAYER_SNOW));
            for season in [Season::Winter, Season::Summer] {
                sim.seasons = SeasonState::fixed(6000, season);
                for light in [0, 11, 12] {
                    for meta in [0, 5, 8, 128, 135] {
                        sim.world.set_block(PLANT, LAYER_SNOW, meta);
                        sim.world.write_light(PLANT, 0, light);
                        sim.random_block(PLANT);
                        let survives = meta & 128 != 0 || season == Season::Winter && light <= 11;
                        assert_eq!(
                            sim.world.block(PLANT),
                            if survives { LAYER_SNOW } else { AIR }
                        );
                        assert_eq!(sim.entities.loaded_count(), 0);
                    }
                }
            }
        }
        {
            let mut sim = scene();
            sim.world.set_block(PLANT, BLOCK_SNOW, 0);
            sim.world.write_light(PLANT, 15, 11);
            sim.random_block(PLANT);
            assert_eq!(sim.world.block(PLANT), BLOCK_SNOW);
            sim.world.write_light(PLANT, 0, 12);
            sim.random_block(PLANT);
            assert_eq!(sim.world.block(PLANT), AIR);
            assert!(sim.entities.render_states().any(
            |entity| matches!(entity.kind, EntityKind::Dropped(item) if item == ItemStack::new(AMMO_SNOWBALL, 4))
        ));
        }
    }

    #[test]
    fn random_tick_sampling_paths_farmland_and_wheat() {
        {
            let mut nether = scene_in(WorldType::NetherSkyblock);
            nether.dimension = 1;
            assert!(!has_random_tick(823));
            for id in [821, 827] {
                assert!(has_random_tick(id));
                nether.world.set_block(PLANT, id, 0);
                nether.world.set_block(PLANT.offset(Direction::Up), AIR, 0);
                nether.drop_rng = rolls(&[(10, 0), (6, 1)]);
                nether.random_block(PLANT);
                assert!(matches!(
                    nether.drain_particles().last().unwrap().kind,
                    ParticleKind::Rubyglass {
                        face: Direction::Up
                    }
                ));
                nether
                    .world
                    .set_block(PLANT.offset(Direction::Up), STONE, 0);
                nether.drop_rng = rolls(&[(10, 0), (6, 1)]);
                nether.random_block(PLANT);
                assert!(nether.drain_particles().is_empty());
            }
        }
        // Debug grid rows float at y=0 without a neighbor change. The first
        // draw from this seed samples (0, 0, 0) in the empty chunk.
        let mut sim = scene();
        let origin = BlockPos { x: 0, y: 0, z: 0 };
        sim.world.set_block(SOIL, STONE, 0);
        for id in [1030, 1031, BOULDER_MAGMATIC, BOULDER_SULFURIC] {
            for data in [0, 128] {
                sim.world.set_block(origin, id, data);
                let mut seed = -337_968_074;
                let sampled = sim
                    .world
                    .next_random_tick(origin.chunk(), 4, &mut 0, &mut seed);
                assert_eq!(sampled, Some(origin), "{id}");
                sim.random_block(origin);
                assert_eq!(sim.world.block(origin), AIR);

                sim.world.set_block(PLANT, id, data);
                sim.random_block(PLANT);
                assert_eq!(sim.world.block(PLANT), id);
            }
        }

        // BLOCK-60: BlockLogicIce rolls before checking HOT, even in cool worlds.
        for kind in [
            WorldType::Empty,
            WorldType::OverworldHell,
            WorldType::Nether,
        ] {
            let mut sim = scene();
            sim.world.generator.world_type = kind;
            for (seed, light) in [(0, 0), (76513, 0), (0, 15)] {
                sim.world.set_block(PLANT, ICE, 0);
                sim.world.write_light(PLANT, 0, light);
                let mut expected = JavaRandom::new(seed);
                expected.next_int_bounded(8);
                sim.drop_rng = JavaRandom::new(seed);
                sim.random_block(PLANT);
                let melt = light == 15 || (kind != WorldType::Empty && seed == 76513);
                assert_eq!(
                    sim.world.block(PLANT),
                    if melt { FLUID_WATER_FLOWING } else { ICE }
                );
                assert_eq!(sim.drop_rng.next_int(), expected.next_int());
            }
        }
        {
            let mut sim = scene();
            let chunk = PLANT.chunk();
            for speed in [0, 1, 3, 4, 5, 40] {
                let mut seed = -12345_i32;
                let mut expected = Vec::new();
                for section in 0..16 {
                    for draw in 0..speed {
                        seed = seed.wrapping_mul(3).wrapping_add(1013904223);
                        let v = seed >> 2;
                        let p = BlockPos {
                            x: v & 15,
                            y: (v / 4096) & (15 + 16 * section),
                            z: (v / 256) & 15,
                        };
                        if (draw + section) % 3 == 0 {
                            sim.world.set_block(p, GRASS, 0);
                        }
                        expected.push(p);
                    }
                }
                expected.retain(|&p| random_tick_block(sim.world.block(p)));
                let (mut draw, mut actual_seed) = (0, -12345);
                let actual: Vec<_> = std::iter::from_fn(|| {
                    sim.world
                        .next_random_tick(chunk, speed, &mut draw, &mut actual_seed)
                })
                .collect();
                assert_eq!(actual, expected, "speed {speed}");
                assert_eq!((draw, actual_seed), (16 * speed, seed));
            }
        }
        {
            for (speed, age_sum, lcg) in [(0, 0, -1_683_642_235), (40, 8, -1_817_664_891)] {
                let mut sim = Sim::new(World::new(112, WorldType::Empty)).unwrap();
                sim.player.position = DVec3::new(8.5, 90.0, 8.5);
                sim.world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
                for x in 2..=13 {
                    for z in 2..=13 {
                        let p = BlockPos { x, y: 21, z };
                        sim.world.set_block(
                            p.offset(Direction::Down),
                            if x % 2 == 0 { GRASS } else { FLUID_WATER_STILL },
                            0,
                        );
                        if x % 2 == 0 {
                            sim.world.set_block(p, SUGARCANE, 0);
                        }
                    }
                }
                sim.random_lcg = -2_332_111;
                sim.execute_command(&format!("/gamerule randomTickSpeed {speed}"));
                for _ in 0..10 {
                    sim.grow_random_blocks();
                }
                let age: i32 = (2..=12)
                    .step_by(2)
                    .flat_map(|x| (2..=13).map(move |z| BlockPos { x, y: 21, z }))
                    .map(|p| i32::from(sim.world.meta(p)))
                    .sum();
                assert_eq!(sim.random_lcg, lcg);
                assert_eq!(age, age_sum);
            }
        }
        {
            let mut sim = scene();
            let shovel = ItemStack::new(TOOL_SHOVEL_WOOD, 1);
            sim.inventory.slots[0] = Some(shovel);
            let mut events = Vec::new();
            for block in [GRASS, 201, DIRT, 700] {
                sim.world.set_block(SOIL, block, 0);
                assert!(!sim.farm_use(SOIL, Direction::Down, &mut events));
                sim.world.set_block(PLANT, STONE, 0);
                assert!(!sim.farm_use(SOIL, Direction::East, &mut events));
                sim.world.set_block(PLANT, AIR, 0);
                assert!(sim.farm_use(SOIL, Direction::East, &mut events));
                assert_eq!(sim.world.block(SOIL), 210);
                assert_eq!(
                    events.pop(),
                    Some(SimEvent::BlockPlacementSound {
                        pos: SOIL,
                        id: block
                    })
                );
            }
            assert_eq!(sim.inventory.held().unwrap().meta, 4);
            assert!(events.is_empty());
        }
        {
            let mut sim = scene();
            for (cover, data, expected) in [(STONE, 0, DIRT), (STONE, 1, MUD), (PUMPKIN, 1, 700)] {
                sim.world.set_block(PLANT, AIR, 0);
                sim.world.set_block(SOIL, 700, data);
                sim.world.set_block(PLANT, cover, 0);
                sim.scheduled_blocks();
                assert_eq!(sim.world.block(SOIL), expected);
            }
        }
        {
            let mut sim = scene();
            let mut observed = [false; 2];
            for seed in 0..32 {
                sim.world.set_block(SOIL, 700, 0xb9);
                sim.world.take_changes();
                sim.drop_rng = JavaRandom::new(seed);
                let clear = sim.drop_rng.clone().next_int_bounded(3) == 2;
                sim.harvested_wheat(PLANT);
                assert_eq!(sim.world.meta(SOIL), if clear { 0xa9 } else { 0xb9 });
                assert!(sim.world.take_changes().is_empty());
                observed[usize::from(clear)] = true;
            }
            assert_eq!(observed, [true, true]);
        }
    }

    // FARM-23/24: SaplingGrowth with seed zero, no water, two bone meal.
    // Count the leaves marked by onRemoved when trunks replace foliage.
    #[test]
    fn sapling_growth_and_tree_crowns() {
        {
            for (sapling, soil, log, leaf, expected) in [
                (310, GRASS, 280, 290, (4, 55, 26)),
                (312, GRASS, 281, 292, (12, 239, 77)),
                (315, GRASS, 284, 295, (35, 229, 97)),
                (319, GRASS, 287, 300, (16, 65, 0)),
                (319, SAND, 287, 300, (7, 49, 0)),
            ] {
                let mut sim = scene();
                for x in -1..=1 {
                    for z in -1..=1 {
                        sim.world.ensure_chunk(ChunkPos { x, z }).unwrap();
                    }
                }
                sim.world.set_block(SOIL, soil, 0);
                sim.world.set_block(PLANT, sapling, 0);
                sim.drop_rng = JavaRandom::new(0);
                sim.inventory.slots[0] = Some(ItemStack::with_meta(DYE, 2, 15));
                assert!(sim.farm_use(PLANT, Direction::Up, &mut Vec::new()));
                assert_eq!(sim.inventory.held().unwrap().count, 1);
                assert_eq!(
                    sim.world.block(SOIL),
                    if soil == GRASS { DIRT } else { SAND }
                );
                let mut counts = (0, 0, 0);
                for x in 2..=14 {
                    for z in 2..=14 {
                        for y in 40..59 {
                            let pos = BlockPos { x, y, z };
                            let id = sim.world.block(pos);
                            counts.0 += i32::from(id == log);
                            counts.1 += i32::from(id == leaf);
                            counts.2 += i32::from(id == leaf && sim.world.meta(pos) & 8 != 0);
                        }
                    }
                }
                assert_eq!(counts, expected, "sapling {sapling}, soil {soil}");
            }
        }
        {
            for (obstacle, logs, leaves, next) in [
                (
                    0,
                    12,
                    [0, 4, 44, 20, 4, 44, 20, 4, 44, 20, 4, 20, 5, 1, 5, 0],
                    4491,
                ),
                (
                    9,
                    6,
                    [0, 0, 0, 0, 4, 20, 5, 1, 0, 0, 0, 0, 0, 0, 0, 0],
                    9761,
                ),
                (3, 0, [0; 16], 9761),
            ] {
                let mut sim = scene();
                for x in -1..=1 {
                    for z in -1..=1 {
                        sim.world.ensure_chunk(ChunkPos { x, z }).unwrap();
                    }
                }
                sim.world.set_block(SOIL, GRASS, 0);
                sim.world.set_block(PLANT, 312, 8);
                if obstacle > 0 {
                    sim.world.set_block(
                        BlockPos {
                            y: 40 + obstacle,
                            ..PLANT
                        },
                        STONE,
                        0,
                    );
                }
                let mut rng = JavaRandom::new(0);
                let grew = worldgen::decorator::grow_sapling(&mut sim.world, PLANT, &mut rng);
                assert_eq!(grew, logs > 0);
                assert_eq!(sim.world.meta(PLANT), 0);
                assert_eq!(rng.next_int_bounded(10000), next);
                let mut layers = [0; 16];
                let mut trunk = 0;
                for x in 3..=13 {
                    for z in 3..=13 {
                        for y in 40..56 {
                            match sim.world.block(BlockPos { x, y, z }) {
                                281 => trunk += 1,
                                292 => layers[(y - 40) as usize] += 1,
                                _ => {}
                            }
                        }
                    }
                }
                assert_eq!((trunk, layers), (logs, leaves), "obstacle {obstacle}");
            }
        }
        {
            let mut sim = scene();
            for x in -1..=1 {
                for z in -1..=1 {
                    sim.world.ensure_chunk(ChunkPos { x, z }).unwrap();
                }
            }
            for (seed, initial, expected, meta, logs) in [
                (12697, 0, 312, 0, 0),
                (101576, 0, 312, 8, 0),
                (12265302, 0, 281, 0, 10),
                (0, 8, 281, 0, 9),
                (101576, 8, 281, 0, 11),
                (19401016, 8, 281, 8, 10),
            ] {
                for x in 5..=11 {
                    for z in 5..=11 {
                        for y in 40..=56 {
                            sim.world.set_block(BlockPos { x, y, z }, AIR, 0);
                        }
                    }
                }
                sim.world.set_block(SOIL, GRASS, 0);
                sim.world.set_block(PLANT, 312, initial);
                sim.world.write_light(PLANT.offset(Direction::Up), 15, 15);
                sim.drop_rng = JavaRandom::new(seed);
                sim.random_block(PLANT);
                assert_eq!(
                    (sim.world.block(PLANT), sim.world.meta(PLANT)),
                    (expected, meta),
                    "seed {seed}"
                );
                let trunk = (40..=56)
                    .filter(|&y| sim.world.block(BlockPos { y, ..PLANT }) == 281)
                    .count();
                assert_eq!(trunk, logs, "seed {seed}");
            }
        }
        {
            let mut sim = scene();
            sim.world.set_block(SOIL, SAND, 0);
            for sapling in 310..=319 {
                sim.world.set_block(PLANT, sapling, 0);
                sim.drop_rng = JavaRandom::new(0);
                sim.random_block(PLANT);
                assert_eq!(
                    sim.world.block(PLANT),
                    if sapling == 319 { sapling } else { DEADBUSH }
                );
                // The inherited tick still stages the metadata after the conversion.
                assert_eq!(sim.world.meta(PLANT), 8);
            }
        }
    }

    #[test]
    fn bonemeal_mushrooms_and_fire_spread_rules() {
        // FIRE-03: moss burns off and six motes precede the ash roll.
        for (burnt, bare) in [
            (240, 1),
            (243, 4),
            (11, 10),
            (122, 121),
            (285, LOG_SCORCHED),
        ] {
            assert_eq!(fire_burn_result(burnt), bare);
        }
        for (layer, height, expected) in
            [(AIR, 0, (723, 0)), (723, 2, (723, 3)), (723, 6, (741, 0))]
        {
            let mut sim = scene();
            sim.world.set_block(SOIL, STONE, 0);
            sim.world.set_block(PLANT, layer, height);
            sim.drop_rng = JavaRandom::new(16);
            sim.fire_ash(PLANT);
            assert_eq!(
                sim.drain_particles()
                    .iter()
                    .filter(|p| p.kind == ParticleKind::AshMote)
                    .count(),
                6
            );
            assert_eq!((sim.world.block(PLANT), sim.world.meta(PLANT)), expected);
        }
        {
            let mut sim = scene();
            for (kind, soil, cover, expected, count) in [
                (WorldType::Empty, DIRT, STONE, DIRT, 2),
                (WorldType::Empty, DIRT_SCORCHED, STONE, DIRT_SCORCHED, 2),
                (WorldType::Empty, DIRT, AIR, GRASS, 1),
                (WorldType::Empty, DIRT_SCORCHED, AIR, GRASS_SCORCHED, 1),
                (WorldType::OverworldRetro, DIRT, AIR, 201, 1),
            ] {
                sim.world.generator.world_type = kind;
                sim.world.set_block(SOIL, soil, 0);
                sim.world.set_block(PLANT, cover, 0);
                sim.inventory.slots[0] = Some(ItemStack::with_meta(DYE, 2, 15));
                assert!(sim.farm_use(SOIL, Direction::West, &mut Vec::new()));
                assert_eq!(sim.world.block(SOIL), expected);
                assert_eq!(sim.inventory.held().unwrap().count, count);
            }
        }
        {
            // FlowerStacks, 5x5 floor, x outermost. Grass and flower uses seed
            // Item.itemRand and World.rand respectively.
            let patch = || (6..=10).flat_map(|x| (6..=10).map(move |z| BlockPos { x, y: 40, z }));
            for (soil, flower, grass) in [
                (GRASS, AIR, TALLGRASS),
                (DIRT_SCORCHED_RICH, AIR, SPINIFEX),
                (GRASS, FLOWER_YELLOW, AIR),
                (GRASS, FLOWER_RED, AIR),
            ] {
                let mut sim = scene();
                for p in patch() {
                    sim.world.set_block(p.offset(Direction::Down), soil, 0);
                }
                let target = if flower == AIR { SOIL } else { PLANT };
                let creative = flower == FLOWER_RED;
                if creative {
                    sim.player.gamemode = crate::player::Gamemode::Creative;
                }
                let flags = if creative { 0x80 } else { 0 };
                sim.world.set_block(PLANT, flower, flags);
                sim.inventory.slots[0] = Some(ItemStack::with_meta(DYE, 2, 15));
                sim.drop_rng.set_seed(96317);
                sim.item_rng.set_seed(96317);
                assert!(sim.farm_use(target, Direction::Up, &mut Vec::new()));
                assert_eq!(
                    sim.inventory.held().unwrap().count,
                    if creative { 2 } else { 1 }
                );
                let expected = if flower != AIR {
                    assert_eq!(sim.world.meta(PLANT), flags | 0x60);
                    "..... .fff. ..ff. .f.f. ....."
                } else {
                    "...gg .gogg .gggg gogog ....."
                };
                for (p, cell) in patch().zip(expected.bytes().filter(|b| *b != b' ')) {
                    let id = match cell {
                        b'f' => flower,
                        b'g' => grass,
                        b'o' => FLOWER_ORANGE,
                        _ => AIR,
                    };
                    assert_eq!(
                        sim.world.block(p),
                        id,
                        "{p:?} floor {soil}, flower {flower}"
                    );
                }
            }
        }
        {
            let mut sim = scene();
            let meal = ItemStack::with_meta(DYE, 2, 15);
            sim.world.set_block(SOIL, GRASS, 0);
            sim.world.set_block(PLANT.offset(Direction::Up), STONE, 0);
            for plant in [SUGARCANE, 310] {
                sim.inventory.slots[0] = Some(meal);
                sim.world.set_block(PLANT, plant, 0);
                assert!(sim.farm_use(PLANT, Direction::West, &mut Vec::new()));
                assert_eq!(sim.world.block(PLANT), plant);
                assert_eq!(sim.inventory.held().unwrap().count, 1);
            }
        }
        {
            for (floor, spreads) in [
                (STONE, true),
                (GLASS, false),
                (GLASS_STEEL, false),
                (ICE, false),
                (700, false),
            ] {
                let mut sim = Sim::new(World::new(126, WorldType::Empty)).unwrap();
                let origin = BlockPos { x: 8, y: 40, z: 8 };
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        sim.world.set_block(offset(origin, dx, -1, dz), floor, 0);
                    }
                }
                sim.world
                    .set_block(origin.offset(Direction::Down), STONE, 0);
                sim.world.set_block(origin, MUSHROOM_BROWN, 0);
                let mut grew = false;
                for seed in 0..512 {
                    for dx in -1..=1 {
                        for dz in -1..=1 {
                            sim.world.write_light(offset(origin, dx, 0, dz), 0, 0);
                            sim.world.write_light(offset(origin, dx, 1, dz), 0, 0);
                        }
                    }
                    sim.drop_rng = JavaRandom::new(seed);
                    sim.random_block(origin);
                    grew = (-1..=1).any(|dx| {
                        (-1..=1).any(|dz| {
                            (dx != 0 || dz != 0)
                                && sim.world.block(offset(origin, dx, 0, dz)) == MUSHROOM_BROWN
                        })
                    });
                    if grew {
                        break;
                    }
                }
                assert_eq!(grew, spreads, "substrate ID {floor}");
            }
        }
        {
            let mut sim = fire_scene();
            let east = POSE.offset(Direction::East);
            let west = POSE.offset(Direction::West);
            let north = POSE.offset(Direction::North);
            let down = POSE.offset(Direction::Down);
            sim.world.set_block(down, 803, 0);
            sim.world.set_block(POSE, FIRE, 4);
            sim.world.set_block(east, WOOD, 0);
            sim.world.set_block(west, LOG_OAK, 0);
            sim.world.set_block(north, 290, 0);
            sim.game_rules.insert("doFireBurn".into(), NbtTag::Byte(0));
            sim.game_rules
                .insert("fireSpread".into(), NbtTag::String("none".into()));
            for seed in 0..256 {
                sim.drop_rng = JavaRandom::new(seed);
                sim.fire_tick(POSE);
                assert_eq!(sim.world.block(east), WOOD);
                assert_eq!(sim.world.block(west), LOG_OAK);
                assert_eq!(sim.world.block(north), 290);
                for y in 11..=15 {
                    for x in 6..=10 {
                        for z in 6..=10 {
                            let p = BlockPos { x, y, z };
                            assert!(p == POSE || sim.world.block(p) != FIRE);
                        }
                    }
                }
            }
        }
        {
            let mut sim = fire_scene();
            for x in 6..=10 {
                for z in 6..=10 {
                    sim.world.set_block(BlockPos { x, y: 11, z }, WOOD, 0);
                }
            }
            sim.world.set_block(POSE, FLUID_LAVA_STILL, 0);
            sim.game_rules
                .insert("fireSpread".into(), NbtTag::String("none".into()));
            let count_fires = |s: &Sim| {
                (6..=10)
                    .flat_map(|x| (6..=10).map(move |z| BlockPos { x, y: 12, z }))
                    .filter(|&p| s.world.block(p) == FIRE)
                    .count()
            };
            for seed in 0..32 {
                sim.drop_rng = JavaRandom::new(seed);
                sim.random_block(POSE);
            }
            assert_eq!(count_fires(&sim), 0);
            sim.game_rules
                .insert("fireSpread".into(), NbtTag::String("all".into()));
            for seed in 0..32 {
                sim.drop_rng = JavaRandom::new(seed);
                sim.random_block(POSE);
            }
            assert!(count_fires(&sim) > 0);
        }
    }

    use bta_core::nbt::NbtTag;
    const POSE: BlockPos = BlockPos { x: 8, y: 11, z: 8 };
    const WOOD: u16 = 50;

    fn fire_scene() -> Sim {
        let mut registry = crate::inventory::fallback_registry();
        for (id, flammability, burn_chance) in [(WOOD, 5, 20), (280, 5, 5), (290, 30, 60)] {
            let props = registry.block_properties.entry(id).or_default();
            props.flammability = flammability;
            props.burn_chance = burn_chance;
        }
        let mut sim =
            Sim::with_registry(World::new(845231, WorldType::Empty), Arc::new(registry)).unwrap();
        for x in 6..=10 {
            for z in 6..=10 {
                sim.world.set_block(BlockPos { x, y: 10, z }, STONE, 0);
            }
        }
        sim
    }
}
