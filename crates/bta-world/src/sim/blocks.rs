use super::*;
use bta_core::pos::Aabb;

const LADDER: u16 = 70;
const ROPE: u16 = 111;
const ROPE_ITEM: u16 = 16534;
const SEAT: u16 = 611;
const BRAZIER: u16 = 631;
const BRAZIER_LIT: u16 = 632;
const FLOWER_JAR: u16 = 874;
const JAR_ITEM: u16 = 16519;
const FORCE_ROPE_CONNECTION: u8 = 128;
const PUMICE_DRY: u16 = 232;
const PUMICE_WET: u16 = 233;
const RUBYGLASS_CRYSTAL: u16 = 823;
const RUBYGLASS_WEIGHT_DELAY: u64 = 5;
const EMBER: u16 = 1065;

impl Sim {
    pub(super) fn player_block_contacts(&mut self) {
        if self.player.dead {
            return;
        }
        for pos in contact_blocks(&self.world, self.player.bounds()) {
            match self.world.block(pos) {
                RUBYGLASS_CRYSTAL => self.schedule_rubyglass_weight(pos),
                EMBER => self.trigger_ember(pos),
                _ => {}
            }
        }
    }

    // BlockLogicLayerAsh.onEntityWalkedOn. MobWolf.makeStepSound returns
    // false, so wolves can only trigger the direct collision callback.
    pub(super) fn walk_on_ash(&mut self, layer: BlockPos) {
        let pos = layer.offset(Direction::Down);
        if self.world.block(pos) == EMBER {
            self.trigger_ember(pos);
        }
    }

    fn trigger_ember(&mut self, pos: BlockPos) {
        self.award("trigger_ember");
        self.player
            .hurt(self.world.difficulty, 8, entities::DamageType::Blast, None);
        self.player.fire_ticks = 100;
        self.player.sulfuric_fire = false;
        self.player.fall_distance = 0.;
        self.player.velocity += ember_fling(self.player.velocity);
        self.explode_ember(pos);
    }

    pub(super) fn entity_block_contacts(&mut self) {
        let mut observed = BTreeSet::new();
        let mut cactus_hits = Vec::new();
        for (bounds, fire, boat) in self.entities.block_contacts() {
            for pos in contact_blocks(&self.world, bounds) {
                match self.world.block(pos) {
                    CACTUS => cactus_hits.extend(boat),
                    BOULDER_MAGMATIC | BOULDER_SULFURIC => *fire = 100,
                    RUBYGLASS_CRYSTAL => {
                        observed.insert(pos);
                    }
                    _ => {}
                }
            }
        }
        for id in cactus_hits {
            let lifetime = self.rule_integer("itemDespawnDelay", 600);
            if let Some(exit) = self.entities.hurt_vehicle(
                &self.world,
                id,
                1,
                entities::VehicleHit::Environment,
                lifetime,
                &mut self.drop_rng,
            ) && self.mounted == Some(id)
            {
                self.dismount();
                self.player.position = exit;
            }
        }
        for pos in observed {
            self.schedule_rubyglass_weight(pos);
        }
        let wolves: Vec<_> = self.entities.ember_wolf_contacts().collect();
        for (id, bounds) in wolves {
            for pos in contact_blocks(&self.world, bounds) {
                if self.world.block(pos) == EMBER {
                    self.entities.ignite_wolf_on_ember(id);
                    self.explode_ember(pos);
                }
            }
        }
    }

    fn schedule_rubyglass_weight(&mut self, pos: BlockPos) {
        if self.world.meta(pos) == 0 {
            self.rubyglass_ticks
                .entry(pos)
                .or_insert(self.ticks + RUBYGLASS_WEIGHT_DELAY);
        }
    }

    pub(super) fn update_rubyglass_weight(&mut self, events: &mut Vec<SimEvent>) {
        let mut due = Vec::new();
        self.rubyglass_ticks.retain(|&pos, deadline| {
            if !self.world.has_chunk(pos.chunk()) {
                return true;
            }
            if *deadline <= self.ticks {
                due.push(pos);
                return false;
            }
            true
        });
        for pos in due {
            if self.world.block(pos) != RUBYGLASS_CRYSTAL {
                continue;
            }
            let data = self.world.meta(pos);
            let weight = Aabb {
                min_x: 0.,
                min_y: 1.,
                min_z: 0.,
                max_x: 1.,
                max_y: 1.25,
                max_z: 1.,
            }
            .offset(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
            let standing = weight.intersects(&self.player.bounds())
                || self.entities.supports_rubyglass(&weight);
            if standing && data >= 3 {
                self.world.set_block(pos, AIR, 0);
                self.particle(
                    ParticleKind::BlockBreak {
                        block: RUBYGLASS_CRYSTAL,
                        meta: 0,
                    },
                    effects::center(pos),
                );
                events.push(SimEvent::BlockBroken {
                    pos,
                    id: RUBYGLASS_CRYSTAL,
                });
            } else {
                let next = if standing {
                    data + 1
                } else {
                    data.saturating_sub(1)
                };
                if next != data {
                    self.world.set_block(pos, RUBYGLASS_CRYSTAL, next);
                }
                if next != 0 {
                    self.rubyglass_ticks
                        .insert(pos, self.ticks + RUBYGLASS_WEIGHT_DELAY);
                }
            }
        }
    }

    pub(super) fn flaming_arrow_hit(&mut self, hit: RaycastHit) {
        let p = hit.pos;
        match self.world.block(p) {
            BRAZIER => {
                self.world.set_block(p, BRAZIER_LIT, 0);
            }
            580 => self.ignite_tnt(p, false),
            EMBER => self.explode_ember(p),
            ICE => {
                self.world.set_block(p, FLUID_WATER_STILL, 0);
            }
            id => {
                let adj = p.offset(hit.face);
                if self.world.block(adj) == AIR {
                    let fire = if self.infinite_fire_fuel(id, FIRE_SULFURIC) {
                        FIRE_SULFURIC
                    } else {
                        FIRE
                    };
                    self.world.set_block(adj, fire, 0);
                }
            }
        }
    }
    fn explode_ember(&mut self, pos: BlockPos) {
        self.world.set_block(pos, AIR, 0);
        // BlockLogicEmber: no exploder, flaming.
        self.explode_from(
            DVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z)),
            3.,
            entities::Blast {
                source: entities::BlastSource::World,
                flaming: true,
            },
        );
    }

    pub(super) fn attachment_block(item: u16) -> Option<u16> {
        match item {
            ROPE_ITEM => Some(ROPE),
            JAR_ITEM => Some(FLOWER_JAR),
            16520..=16523 => Some(870 + item - 16520),
            16539..=16542 => Some(920 + item - 16539),
            _ => None,
        }
    }

    pub(super) fn specimen_item(block: u16) -> Option<u16> {
        match block {
            870..=873 => Some(16520 + block - 870),
            920..=923 => Some(16539 + block - 920),
            _ => None,
        }
    }

    pub(super) fn place_climbable(
        &mut self,
        hit: RaycastHit,
        stack: ItemStack,
        id: u16,
        events: &mut Vec<SimEvent>,
    ) -> bool {
        let destination = match id {
            LADDER => self.ladder_placement(hit),
            ROPE if stack.id == ROPE_ITEM => self.rope_placement(hit),
            _ => return false,
        };
        if let Some((pos, meta)) = destination
            && stack.count > 0
            && self.world.set_block(pos, id, meta)
        {
            if !self.player.creative() {
                self.inventory.take_one();
            }
            events.push(SimEvent::BlockPlaced { pos, id });
        }
        true
    }

    pub(super) fn can_place_inside(&self, pos: BlockPos) -> bool {
        self.world.contains(pos)
            && self
                .registry
                .block_props(self.world.block(pos))
                .map_or_else(
                    || {
                        let block = self.world.block(pos);
                        block == 721
                            || !matches!(block, SUGARCANE | ALGAE | 330..=335 | 340..=341)
                                && self.world.blocks.is_replaceable(block)
                    },
                    |props| props.tags.iter().any(|tag| tag == "PLACE_OVERWRITES"),
                )
    }

    fn ladder_placement(&self, hit: RaycastHit) -> Option<(BlockPos, u8)> {
        let mut pos = hit.pos;
        let meta = if self.world.block(pos) == LADDER && !self.player.crouched {
            let facing = self.world.meta(pos);
            if !(2..=5).contains(&facing) {
                return None;
            }
            while self.world.block(pos) == LADDER && self.world.meta(pos) == facing {
                pos = pos.offset(Direction::Down);
            }
            facing
        } else {
            if !self.can_place_inside(pos) {
                pos = pos.offset(hit.face);
            }
            [
                hit.face,
                Direction::North,
                Direction::South,
                Direction::West,
                Direction::East,
            ]
            .into_iter()
            .map(|side| side as u8)
            .find(|&facing| ladder_has_support(&self.world, pos, facing))?
        };
        // The placement query sees the previous occupant's data before the new
        // ladder's facing is written.
        (self.can_place_inside(pos)
            && ladder_has_support(&self.world, pos, meta)
            && !physics::bounds_at(&self.world, pos, LADDER, self.world.meta(pos))
                .intersects(&self.player.bounds()))
        .then_some((pos, meta))
    }

    fn rope_placement(&self, hit: RaycastHit) -> Option<(BlockPos, u8)> {
        let mut pos = hit.pos;
        let extend =
            hit.face != Direction::Up && !self.player.crouched && self.world.block(pos) == ROPE;
        if extend {
            while self.world.block(pos) == ROPE {
                pos = pos.offset(Direction::Down);
            }
        } else if !self.can_place_inside(pos) {
            pos = pos.offset(hit.face);
        }
        self.can_place_inside(pos)
            .then_some((pos, if extend { FORCE_ROPE_CONNECTION } else { 0 }))
    }

    pub(super) fn use_block_attachment(&mut self, pos: BlockPos, id: u16, meta: u8) -> bool {
        let held = self.inventory.held();
        match id {
            ROPE => self.use_rope(pos, meta, held),
            90 | 91 => {
                let facing = ((self.player.yaw * 4.0 / 360.0 + 0.5).floor() as i32 & 3) as u8;
                let data = if meta & 4 != 0 {
                    meta & !4
                } else if meta & 3 == (facing + 2) & 3 {
                    (meta & 0xf0) | facing | 4
                } else {
                    meta | 4
                };
                self.world.set_block(pos, id, data);
                self.door_event(pos);
                true
            }
            BRAZIER
                if held.is_some_and(|item| matches!(item.id, 16387 | 16529))
                    && Direction::HORIZONTAL.into_iter().all(|face| {
                        !self
                            .world
                            .blocks
                            .is_liquid(self.world.block(pos.offset(face)))
                    }) =>
            {
                self.world.set_block(pos, BRAZIER_LIT, 0);
                self.damage_held(1);
                self.sounds.push((pos, "fire.ignite"));
                true
            }
            BRAZIER_LIT if held.is_none() => {
                self.world.set_block(pos, BRAZIER, 0);
                true
            }
            SEAT if !self.seat_is_obstructed(pos) => {
                if self.seat(pos) == Some(false) {
                    self.set_seat(pos, true);
                }
                true
            }
            601 => self.use_gold_mesh(pos, held),
            FLOWER_JAR => self.use_flower_jar(pos, meta, held),
            870..=873 | 920..=923 => {
                self.world.set_block(pos, AIR, meta);
                self.drop_mined_item(pos, ItemStack::new(Self::specimen_item(id).unwrap(), 1));
                self.sounds.push((pos, "item.pickup"));
                true
            }
            _ => false,
        }
    }

    fn use_rope(&mut self, pos: BlockPos, meta: u8, held: Option<ItemStack>) -> bool {
        if let Some(item) = held {
            if !matches!(item.id, 16487 | 16528) {
                return false;
            }
            self.world
                .set_block(pos, ROPE, meta ^ FORCE_ROPE_CONNECTION);
            self.damage_held(1);
            return true;
        }
        let mut bottom = pos;
        while self.world.block(bottom.offset(Direction::Down)) == ROPE {
            bottom = bottom.offset(Direction::Down);
        }
        if self.world.set_block(bottom, AIR, 0) && !self.player.creative() {
            let item = ItemStack::new(ROPE_ITEM, 1);
            if self.inventory.insert(item, &self.registry) > 0 {
                self.drop_stack(item, self.player.position, DVec3::ZERO);
            }
        }
        self.sounds.push((pos, "step.cloth"));
        true
    }

    fn seat_is_obstructed(&self, pos: BlockPos) -> bool {
        let pos = pos.offset(Direction::Up);
        let id = self.world.block(pos);
        match id {
            210 | 700 | 731 | 824 => true,
            190..=192 | 290..=300 | 500 | 501 | 580 | 730 | 823 => false,
            id if block_props::is_slab(id) => self.world.meta(pos) & 3 == 1,
            id if block_props::is_stairs(id) => false,
            _ => self
                .registry
                .blocks
                .iter()
                .find(|b| b.id == id)
                .map_or_else(
                    || self.world.blocks.is_opaque(id),
                    |block| block.is_cube_shaped && self.world.blocks.material_blocks_motion(id),
                ),
        }
    }

    fn plantable_in_jar(&self, block: u16) -> bool {
        self.registry.block_props(block).map_or(
            matches!(block, 310..=319 | 321..=322 | 330..=335 | 340..=341 | 1030..=1031),
            |props| props.tags.iter().any(|tag| tag == "PLANTABLE_IN_JAR"),
        )
    }

    fn use_flower_jar(&mut self, pos: BlockPos, meta: u8, held: Option<ItemStack>) -> bool {
        let Some(item) = held else {
            if meta == 0 {
                self.world.set_block(pos, AIR, 0);
                self.drop_mined_item(pos, ItemStack::new(JAR_ITEM, 1));
                self.sounds.push((pos, "item.pickup"));
            } else if let Some(Container::FlowerJar {
                flower_id,
                flower_meta,
            }) = self.world.container(pos)
                && self.plantable_in_jar(flower_id)
            {
                self.world.set_block(pos, FLOWER_JAR, 0);
                self.world.set_container(
                    pos,
                    Container::FlowerJar {
                        flower_id: 0,
                        flower_meta,
                    },
                );
                let (count, data) = if matches!(flower_id, 330..=335) {
                    (1 + ((flower_meta >> 5) & 3), 0)
                } else {
                    (1, flower_meta)
                };
                for _ in 0..count {
                    let mut out = ItemStack::new(flower_id, 1);
                    out.meta = i16::from(data);
                    self.drop_mined_item(pos, out);
                }
                self.sounds.push((pos, "item.pickup"));
            }
            return true;
        };

        if !self.plantable_in_jar(item.id) {
            return true;
        }
        let Some(Container::FlowerJar {
            flower_id,
            flower_meta,
        }) = self.world.container(pos)
        else {
            return true;
        };
        let next_meta = if meta == 0 {
            self.world.set_block(pos, FLOWER_JAR, 1);
            item.meta as u8
        } else if item.id == flower_id && matches!(flower_id, 330..=335) {
            let layers = (flower_meta >> 5) & 3;
            if layers == 3 {
                return false;
            }
            (flower_meta & !0x60) | 0x80 | ((layers + 1) << 5)
        } else {
            return true;
        };
        self.world.set_container(
            pos,
            Container::FlowerJar {
                flower_id: item.id,
                flower_meta: next_meta,
            },
        );
        if !self.player.creative() {
            self.inventory.take_one();
        }
        self.sounds.push((pos, "step.stone"));
        true
    }

    pub(super) fn jar_has_support(&self, pos: BlockPos) -> bool {
        block_face_support(&self.world, pos.offset(Direction::Down), Direction::Up) & CENTER != 0
    }

    pub(super) fn center_supported(&self, pos: BlockPos, side: Direction) -> bool {
        block_face_support(&self.world, pos.offset(side), side.opposite()) & CENTER != 0
    }

    pub(super) fn full_support_below(&self, pos: BlockPos) -> bool {
        block_face_support(&self.world, pos.offset(Direction::Down), Direction::Up) == FULL
    }

    pub(super) fn edible_has_support(&self, pos: BlockPos) -> bool {
        self.world
            .blocks
            .material_is_solid(self.world.block(pos.offset(Direction::Down)))
    }

    fn specimen_has_support(&self, pos: BlockPos, hanging: bool) -> bool {
        if !hanging {
            return self.jar_has_support(pos);
        }
        let ceiling = pos.offset(Direction::Up);
        let block = self.world.block(ceiling);
        block_face_support(&self.world, ceiling, Direction::Down) & CENTER != 0
            || self.registry.block_props(block).map_or(
                matches!(block, 80 | 81 | 111 | 600 | 601 | 890..=892 | 910),
                |props| props.tags.iter().any(|tag| tag == "CAN_HANG_OFF"),
            )
    }

    pub(super) fn specimen_mount(&self, pos: BlockPos, side: Direction, hit_y: f64) -> Option<u8> {
        let ceiling = self.specimen_has_support(pos, true);
        let floor = self.specimen_has_support(pos, false);
        if ceiling && (side == Direction::Down || side != Direction::Up && hit_y >= 0.5) {
            Some(1)
        } else if floor && (side == Direction::Up || side != Direction::Down && hit_y < 0.5) {
            Some(0)
        } else if ceiling || floor {
            Some(u8::from(ceiling))
        } else {
            None
        }
    }

    pub(super) fn release_specimen(&mut self, pos: BlockPos, block: u16) {
        use crate::entities::{MobSpecies, WorldEntityKind};
        use bta_core::nbt::NbtTag as Tag;

        let (species, color_key, color) = match block {
            870..=873 => (
                MobSpecies::FireflyCluster,
                "colour",
                [0, 2, 1, 3][usize::from(block - 870)],
            ),
            920..=923 => (MobSpecies::Butterfly, "Color", (block - 920) as i8),
            _ => return,
        };
        if self
            .inventory
            .held()
            .is_some_and(|stack| inventory::tool_has_silk_touch(stack.id))
        {
            return;
        }
        let x = pos.x as f32 + 0.5 + (self.drop_rng.next_float() - 0.5) * 0.5;
        let y = pos.y as f32 + self.drop_rng.next_float() * 0.5;
        let z = pos.z as f32 + 0.5 + (self.drop_rng.next_float() - 0.5) * 0.5;
        let id = self.entities.spawn_extended(
            WorldEntityKind::Mob(species),
            DVec3::new(x.into(), y.into(), z.into()),
            DVec3::ZERO,
        );
        if let Some(data) = self.entities.data_mut(id) {
            data.insert(color_key.into(), Tag::Byte(color));
            if species == MobSpecies::FireflyCluster {
                data.insert("ClusterSize".into(), Tag::Int(0));
                data.insert("FireflyCount".into(), Tag::Int(1));
            }
        }
    }

    pub(super) fn torch_has_support(&self, pos: BlockPos, meta: u8) -> bool {
        let supporting = match meta & 7 {
            1 => Direction::West,
            2 => Direction::East,
            3 => Direction::North,
            4 => Direction::South,
            5 => Direction::Down,
            _ => return false,
        };
        block_face_support(&self.world, pos.offset(supporting), supporting.opposite()) & CENTER != 0
    }

    pub(super) fn coal_torch_placement(&self, pos: BlockPos, clicked: Direction) -> Option<u8> {
        let facing = match clicked {
            Direction::East => 1,
            Direction::West => 2,
            Direction::South => 3,
            Direction::North => 4,
            Direction::Up => 5,
            Direction::Down => 0,
        };
        [facing, 5, 1, 2, 3, 4]
            .into_iter()
            .find(|&side| self.torch_has_support(pos, side))
    }

    fn lost_circuit_support(&self, pos: BlockPos, id: u16, meta: u8) -> bool {
        let face = match id {
            510..=512 | 540..=542 => return !self.full_support_below(pos),
            REDSTONE_WIRE => Direction::Down,
            LEVER_COBBLE_STONE | REDSTONE_TORCH_IDLE | REDSTONE_TORCH_ACTIVE => {
                redstone::support(meta)
            }
            id if block_props::is_button(id) => match meta & 7 {
                5 => Direction::Up,
                n => redstone::support(n),
            },
            id if redstone::plate(id) => Direction::ALL
                .get(usize::from((meta >> 1) & 7))
                .copied()
                .unwrap_or(Direction::East),
            _ => return false,
        };
        !self.center_supported(pos, face)
    }

    pub(super) fn check_block_support(&mut self, pos: BlockPos, changed_id: u16) {
        let block = self.world.block(pos);
        self.check_block_support_at(pos, block, |_| changed_id);
    }

    pub(super) fn check_block_support_at(
        &mut self,
        pos: BlockPos,
        block: u16,
        changed_id: impl FnOnce(&World) -> u16,
    ) {
        let meta = || self.world.meta(pos);
        match block {
            LADDER => {
                let meta = meta();
                if !ladder_has_support(&self.world, pos, meta) {
                    self.world.set_block(pos, AIR, 0);
                    let item = block_item(&self.registry, block);
                    self.drop_mined_item(pos, ItemStack::new(item, 1));
                }
            }
            TORCH_COAL => {
                let meta = meta();
                if !self.torch_has_support(pos, meta) {
                    self.world.set_block(pos, AIR, 0);
                    self.drop_mined_item(pos, ItemStack::new(block_item(&self.registry, block), 1));
                }
            }
            id if matches!(
                id,
                510..=512
                    | 540..=542
                    | REDSTONE_WIRE
                    | LEVER_COBBLE_STONE
                    | REDSTONE_TORCH_IDLE
                    | REDSTONE_TORCH_ACTIVE
            ) || block_props::is_button(id)
                || redstone::plate(id) =>
            {
                let meta = meta();
                if self.lost_circuit_support(pos, id, meta) {
                    self.world.set_block(pos, AIR, 0);
                    for stack in
                        inventory::world_break_drops(&self.registry, id, meta, &mut self.drop_rng)
                            .into_iter()
                            .flatten()
                    {
                        self.drop_mined_item(pos, stack);
                    }
                } else if matches!(id, 540..=542) {
                    let shape = if block == 540 { meta } else { meta & 7 };
                    if let 2..=5 = shape {
                        let high = [
                            Direction::East,
                            Direction::West,
                            Direction::North,
                            Direction::South,
                        ][usize::from(shape - 2)];
                        if !self.full_support_below(pos.offset(high).offset(Direction::Up)) {
                            self.world.set_block(pos, block, u8::from(shape <= 3));
                        }
                    }
                    if block != 541 && redstone::signal_source(changed_id(&self.world)) {
                        redstone::switch_junction(&mut self.world, pos);
                    }
                }
            }
            OVERLAY_PEBBLES if !self.full_support_below(pos) => {
                let meta = meta();
                self.drop_mined_item(pos, ItemStack::new(AMMO_PEBBLE, u16::from(meta) + 1));
                self.world.set_block(pos, AIR, 0);
            }
            CAKE | PUMPKIN_PIE if !self.edible_has_support(pos) => {
                self.world.set_block(pos, AIR, 0);
            }
            710 | 711 | 713 | 714 => {
                let meta = meta();
                self.check_sign_support(pos, block, meta);
            }
            610 => {
                let meta = meta();
                if matches!(self.world.bed_mate(pos, meta), Ok(None)) {
                    self.world.set_block(pos, AIR, 0);
                }
            }
            1030 | 1031 | 1060 | 1061
                if !self
                    .world
                    .blocks
                    .is_opaque(self.world.block(pos.offset(Direction::Down))) =>
            {
                let meta = meta();
                let stacks =
                    inventory::world_break_drops(&self.registry, block, meta, &mut self.drop_rng);
                for stack in stacks.into_iter().flatten() {
                    self.drop_mined_item(pos, stack);
                }
                self.world.set_block(pos, AIR, 0);
            }
            870..=873 | 920..=923 => {
                let meta = meta();
                if !self.specimen_has_support(pos, meta & 1 != 0) {
                    self.drop_mined_item(
                        pos,
                        ItemStack::new(Self::specimen_item(block).unwrap(), 1),
                    );
                    self.world.set_block(pos, AIR, 0);
                }
            }
            825 => {
                let meta = meta();
                self.check_rubyglass_support(pos, meta);
            }
            590..=599 => {
                let lower = if block & 1 == 0 {
                    pos
                } else {
                    pos.offset(Direction::Down)
                };
                self.check_door_support(lower, None);
            }
            BRAZIER_LIT if self.world.blocks.is_liquid(changed_id(&self.world)) => {
                self.world.set_block(pos, BRAZIER, 0);
            }
            LAYER_SNOW | 721 | 723
                if !super::layers::has_layer_support(&self.world, pos, block) =>
            {
                self.world.set_block(pos, AIR, 0);
            }
            _ => {}
        }
    }

    pub(super) fn check_door_support(&mut self, lower: BlockPos, before_toggle: Option<u8>) {
        let upper = lower.offset(Direction::Up);
        let bottom_id = self.world.block(lower);
        let has_lower = (590..=599).contains(&bottom_id);
        let has_upper = (590..=599).contains(&self.world.block(upper));
        let meta = self.world.meta(lower);
        let unsupported =
            has_lower && !door_has_support(&self.world, lower, before_toggle.unwrap_or(meta));
        if unsupported {
            let mut item = ItemStack::new(
                [DOOR_OAK, 16458, 16532, 16533, 16537][usize::from((bottom_id - 590) / 2)],
                1,
            );
            if bottom_id & !1 == 594 {
                item.meta = 15 - i16::from(meta >> 4);
            }
            self.drop_mined_item(lower, item);
        }
        // Only neighbor changes also remove supported doors with a missing half.
        if unsupported || (before_toggle.is_none() && (!has_lower || !has_upper)) {
            if has_lower {
                self.world.set_block(lower, AIR, 0);
            }
            if has_upper {
                self.world.set_block(upper, AIR, 0);
            }
        }
    }

    pub(super) fn harvested_ice(&mut self, pos: BlockPos, held: Option<ItemStack>) {
        let props = inventory::MiningProperties::for_block(&self.registry, ICE, held);
        if props.harvestable && !held.is_some_and(|stack| inventory::tool_has_silk_touch(stack.id))
        {
            let floor = self.world.block(pos.offset(Direction::Down));
            if self.world.blocks.is_liquid(floor) || self.world.blocks.material_blocks_motion(floor)
            {
                self.world.set_block(pos, FLUID_WATER_FLOWING, 0);
            }
        }
    }

    pub(super) fn update_mud(&mut self, pos: BlockPos, id: u16) {
        let kind = self.world.generator.world_type;
        let hot = kind.is_nether() || kind == WorldType::OverworldHell;
        let lava = self.mud_near(pos, 1, |id, _| {
            matches!(id, FLUID_LAVA_FLOWING | FLUID_LAVA_STILL)
        });
        if id == MUD_BAKED {
            let water = |id, _| matches!(id, FLUID_WATER_FLOWING | FLUID_WATER_STILL);
            if !hot
                && !lava
                && (self.mud_near(pos, 1, water)
                    || self.mud_near(pos, 3, water)
                        && self
                            .mud_near(pos, 1, |id, data| id == MUD || id == 700 && data & 15 != 0))
            {
                self.world.set_block(pos, MUD, 0);
            }
        } else if hot || lava {
            let pitch = 2.6 + (self.drop_rng.next_float() - self.drop_rng.next_float()) * 0.8;
            self.entities.sounds.push(entities::EntitySound {
                position: effects::center(pos),
                key: "random.fizz",
                volume: 0.5,
                pitch,
            });
            for _ in 0..8 {
                let x = f64::from(pos.x) + self.drop_rng.next_double();
                let z = f64::from(pos.z) + self.drop_rng.next_double();
                self.particle(
                    ParticleKind::LargeSmoke,
                    DVec3::new(x, f64::from(pos.y) + 1.0, z),
                );
            }
            self.world.set_block(pos, MUD_BAKED, 0);
        } else {
            self.try_to_fall_mud(pos);
        }
    }

    pub(super) fn drying_effects(&mut self, pos: BlockPos) {
        // Sponge and pumice use world.rand for pitch but Math.random for smoke.
        // Keep the 24 visual draws out of the simulation's random sequence.
        static SMOKE: std::sync::LazyLock<parking_lot::Mutex<bta_core::rng::JavaRandom>> =
            std::sync::LazyLock::new(|| {
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos() as i64;
                parking_lot::Mutex::new(bta_core::rng::JavaRandom::new(seed))
            });
        let pitch = 2.6 + (self.drop_rng.next_float() - self.drop_rng.next_float()) * 0.8;
        self.entities.sounds.push(entities::EntitySound {
            position: effects::center(pos),
            key: "random.fizz",
            volume: 0.5,
            pitch,
        });
        let mut smoke = SMOKE.lock();
        for _ in 0..8 {
            let offset = DVec3::new(
                smoke.next_double(),
                smoke.next_double(),
                smoke.next_double(),
            );
            self.particle(
                ParticleKind::LargeSmoke,
                effects::center(pos) - DVec3::splat(0.5) + offset,
            );
        }
    }

    pub(super) fn update_placed_pumice(&mut self, pos: BlockPos, id: u16) {
        let next_to = |a, b| {
            Direction::ALL.into_iter().any(|face| {
                let other = self.world.block(pos.offset(face));
                other == a || other == b
            })
        };
        match id {
            PUMICE_WET
                if self.world.generator.world_type == WorldType::OverworldWinter
                    || next_to(FLUID_WATER_FLOWING, FLUID_WATER_STILL) =>
            {
                if self.world.set_block(pos, PUMICE_DRY, 0) {
                    self.update_placed_pumice(pos, PUMICE_DRY);
                }
                self.drying_effects(pos);
            }
            PUMICE_DRY if next_to(FLUID_LAVA_FLOWING, FLUID_LAVA_STILL) => {
                for x in -2..=2 {
                    for y in -2..=2 {
                        for z in -2..=2 {
                            let q = BlockPos {
                                x: pos.x + x,
                                y: pos.y + y,
                                z: pos.z + z,
                            };
                            if matches!(self.world.block(q), FLUID_LAVA_FLOWING | FLUID_LAVA_STILL)
                            {
                                self.world.set_block(q, AIR, 0);
                            }
                        }
                    }
                }
                if self.world.set_block(pos, PUMICE_WET, 0) {
                    self.update_placed_pumice(pos, PUMICE_WET);
                }
            }
            _ => {}
        }
    }

    // ItemRubyglassGrowth extends a bud along its original axis, even on a side click.
    pub(super) fn place_rubyglass(&mut self, pos: BlockPos, face: Direction) -> Option<BlockPos> {
        if !self.can_place_inside(pos) {
            return None;
        }
        let anchor = pos.offset(face.opposite());
        let data = self.world.meta(anchor);
        if self.world.block(anchor) == 825 && data & 24 == 0 {
            let facing = *Direction::ALL.get(usize::from(data & 7))?;
            let tip = anchor.offset(facing);
            if tip != pos && (self.world.block(pos) != AIR || self.world.block(tip) != AIR) {
                return None;
            }
            return self.extend_rubyglass(anchor, facing);
        }
        let facing = std::iter::once(face)
            .chain(Direction::ALL)
            .find(|dir| self.is_rubyglass_anchor(pos.offset(dir.opposite())))?;
        self.world.set_block(pos, 825, facing as u8).then_some(pos)
    }

    fn extend_rubyglass(&mut self, base: BlockPos, facing: Direction) -> Option<BlockPos> {
        let tip = base.offset(facing);
        if !self.world.set_block(tip, 825, 16 | facing as u8) {
            return None;
        }
        self.world.set_block(base, 825, 8 | facing as u8);
        Some(tip)
    }

    pub(super) fn grow_rubyglass(&mut self, pos: BlockPos) {
        if self.drop_rng.next_int_bounded(16) != 0 {
            return;
        }
        let data = self.world.meta(pos);
        let Some(&facing) = Direction::ALL.get(usize::from(data & 7)) else {
            return;
        };
        let tip = pos.offset(facing);
        if data & 24 == 0
            && self.world.block(pos.offset(facing.opposite())) == 826
            && self.world.block(tip) == AIR
        {
            self.extend_rubyglass(pos, facing);
        }
    }

    fn check_rubyglass_support(&mut self, pos: BlockPos, data: u8) {
        let Some(&facing) = Direction::ALL.get(usize::from(data & 7)) else {
            return;
        };
        let shape = data & 24;
        let anchor = pos.offset(facing.opposite());
        let valid = if shape == 16 {
            self.world.block(anchor) == 825 && self.world.meta(anchor) & 24 == 8
        } else {
            self.is_rubyglass_anchor(anchor)
        };
        if !valid {
            self.particle(
                ParticleKind::BlockBreak {
                    block: 825,
                    meta: 0,
                },
                effects::center(pos),
            );
            self.world.set_block(pos, AIR, 0);
            let tip = pos.offset(facing);
            let tip_data = self.world.meta(tip);
            if shape == 8 && self.world.block(tip) == 825 && tip_data & 31 == 16 | facing as u8 {
                self.check_rubyglass_support(tip, tip_data);
            }
        } else if shape == 8 && self.world.meta(pos.offset(facing)) & 24 != 16 {
            self.world.set_block(pos, 825, facing as u8);
        }
    }

    fn is_rubyglass_anchor(&self, pos: BlockPos) -> bool {
        let id = self.world.block(pos);
        let slab = block_props::is_slab(id);
        let whole_slab = slab && self.world.meta(pos) & 3 == 1;
        if let Some(block) = self.registry.blocks.iter().find(|block| block.id == id) {
            let solid_mount = self.world.blocks.material_blocks_motion(id)
                && !matches!(
                    block.material.as_str(),
                    "leaves" | "glass" | "explosive" | "ice" | "top_snow" | "top_ash" | "cactus"
                );
            return solid_mount && (whole_slab || !slab && block.is_cube_shaped);
        }
        whole_slab
            || !slab
                && !matches!(id, 210 | 500 | 501 | 700 | 730 | 731 | 823..=825)
                && self.world.blocks.is_opaque(id)
    }

    pub(super) fn spread_moss(&mut self, pos: BlockPos) {
        if !chunks_loaded_around(&self.world, pos, 16)
            || self.drop_rng.next_int_bounded(20) != 0
            || !Direction::ALL
                .into_iter()
                .any(|face| self.world.block(pos.offset(face)) == AIR)
        {
            return;
        }
        let neighbor = pos.offset(Direction::ALL[self.drop_rng.next_int_bounded(6) as usize]);
        self.try_moss_conversion(neighbor);
    }

    pub(super) fn bonemeal_moss(&mut self, pos: BlockPos) -> bool {
        let mut faces = Direction::ALL;
        if !faces
            .iter()
            .any(|&face| self.world.block(pos.offset(face)) == AIR)
        {
            return false;
        }
        // BlockLogicMoss.onBonemealUsed samples without replacement and
        // stops drawing from World.rand on the first successful conversion.
        for i in 0..faces.len() {
            let j = i + self.drop_rng.next_int_bounded((faces.len() - i) as i32) as usize;
            faces.swap(i, j);
            if self.try_moss_conversion(pos.offset(faces[i])) {
                return true;
            }
        }
        false
    }

    fn try_moss_conversion(&mut self, neighbor: BlockPos) -> bool {
        let darkness = self.sky_darkness(0.0);
        if !self.world.contains(neighbor)
            || Direction::ALL.into_iter().any(|face| {
                let sample = neighbor.offset(face);
                let light = self.world.entity_light(sample);
                !self.world.contains(sample)
                    || self.world.packed_light(sample) >> 4 != 0
                    || light & 15 != 0
                    || light >> 4 > darkness
            })
        {
            return false;
        }
        let moss = match self.world.block(neighbor) {
            1..=4 => 239 + self.world.block(neighbor),
            10 => 11,
            12..=14 => 4 + self.world.block(neighbor),
            121 => 122,
            LOG_OAK => 285,
            _ => return false,
        };
        self.world.set_block(neighbor, moss, 0)
    }

    fn mud_near(&self, pos: BlockPos, range: i32, matches: impl Fn(u16, u8) -> bool) -> bool {
        (-range..=range).any(|x| {
            (-range..=range).any(|y| {
                (-range..=range).any(|z| {
                    let p = BlockPos {
                        x: pos.x + x,
                        y: pos.y + y,
                        z: pos.z + z,
                    };
                    matches(self.world.block(p), self.world.meta(p))
                })
            })
        })
    }

    fn try_to_fall_mud(&mut self, pos: BlockPos) {
        let can_fall_into = |world: &World, p| {
            matches!(
                world.block(p),
                AIR | FIRE
                    | FLUID_WATER_FLOWING
                    | FLUID_WATER_STILL
                    | FLUID_LAVA_FLOWING
                    | FLUID_LAVA_STILL
            )
        };
        let mut below = pos.offset(Direction::Down);
        if !can_fall_into(&self.world, below) {
            return;
        }
        if !chunks_loaded_around(&self.world, pos, 32) {
            self.world.set_block(pos, AIR, 0);
            while below.y >= 0 && can_fall_into(&self.world, below) {
                below = below.offset(Direction::Down);
            }
            if below.y > 0 {
                self.world.set_block(below, MUD, 0);
            }
            return;
        }
        use bta_core::nbt::NbtTag as Tag;
        let handle = self.entities.spawn_extended(
            entities::WorldEntityKind::FallingBlock,
            effects::center(pos),
            DVec3::ZERO,
        );
        self.entities
            .data_mut(handle)
            .unwrap()
            .insert("Tile".into(), Tag::Short(MUD as i16));
    }
}

fn contact_blocks(world: &World, bounds: Aabb) -> impl Iterator<Item = BlockPos> + use<> {
    let min = BlockPos::from_coords([
        bounds.min_x + 0.001,
        bounds.min_y + 0.001,
        bounds.min_z + 0.001,
    ]);
    let max = BlockPos::from_coords([
        bounds.max_x - 0.001,
        bounds.max_y - 0.001,
        bounds.max_z - 0.001,
    ]);
    let loaded = (min.x >> 4..=max.x >> 4)
        .all(|x| (min.z >> 4..=max.z >> 4).all(|z| world.has_chunk(ChunkPos { x, z })));
    (min.x..=max.x).filter(move |_| loaded).flat_map(move |x| {
        (min.y..=max.y).flat_map(move |y| (min.z..=max.z).map(move |z| BlockPos { x, y, z }))
    })
}

pub(crate) fn ember_fling(velocity: DVec3) -> DVec3 {
    let horizontal = DVec3::new(velocity.x, 0., velocity.z);
    let speed = horizontal.length();
    if speed == 0. {
        DVec3::new(0., 0.65, 0.)
    } else {
        horizontal * (speed.clamp(0.1, 1.0) / speed) + DVec3::new(0., 0.65, 0.)
    }
}

pub(super) fn chunks_loaded_around(world: &World, pos: BlockPos, radius: i32) -> bool {
    (((pos.x - radius) >> 4)..=((pos.x + radius) >> 4)).all(|x| {
        (((pos.z - radius) >> 4)..=((pos.z + radius) >> 4))
            .all(|z| world.has_chunk(ChunkPos { x, z }))
    })
}

const UPPER_HALF: u8 = 1;
const LOWER_HALF: u8 = 2;
const LEFT_HALF: u8 = 4;
const RIGHT_HALF: u8 = 8;
const CENTER: u8 = 16;
pub(super) const FULL: u8 = 63;

fn ladder_has_support(world: &World, pos: BlockPos, meta: u8) -> bool {
    Direction::ALL
        .get(usize::from(meta))
        .copied()
        .filter(|face| face.is_horizontal())
        .is_some_and(|face| block_face_support(world, pos.offset(face.opposite()), face) == FULL)
}

fn door_rotation(meta: u8) -> usize {
    usize::from(meta.wrapping_sub(u8::from(meta & 4 == 0)) & 3)
}

fn door_has_support(world: &World, pos: BlockPos, meta: u8) -> bool {
    let rotation = door_rotation(meta);
    let left_hinge = meta & 8 != 0;
    let offset = match meta & 12 {
        0 => 2,
        4 | 8 => 1,
        _ => 0,
    };
    let hinge = [
        Direction::West,
        Direction::North,
        Direction::East,
        Direction::South,
    ][(rotation + offset) & 3];
    let mut required = if left_hinge { LEFT_HALF } else { RIGHT_HALF };
    // The support query is expressed relative to the door's hinge side.
    if matches!(hinge, Direction::South | Direction::East) {
        required ^= LEFT_HALF | RIGHT_HALF;
    }
    if block_face_support(world, pos.offset(hinge), hinge.opposite()) & required != 0 {
        return true;
    }
    let edge = [UPPER_HALF, RIGHT_HALF, LOWER_HALF, LEFT_HALF][rotation];
    let second = [RIGHT_HALF, LOWER_HALF, LEFT_HALF, UPPER_HALF]
        [(rotation + if left_hinge { 0 } else { 2 }) & 3];
    block_face_support(world, pos.offset(Direction::Down), Direction::Up) & (edge | second) != 0
}

/// Center, up, down, left and right support for RenderGlobal's debug overlay.
/// PartialSupport.canSupport mirrors left and right for the opposite side
/// of the bottom, north and west faces.
pub fn debug_face_support(world: &World, pos: BlockPos, face: Direction) -> [bool; 5] {
    let mask = block_face_support(world, pos, face);
    let (left, right) = match face {
        Direction::Down | Direction::North | Direction::West => (RIGHT_HALF, LEFT_HALF),
        _ => (LEFT_HALF, RIGHT_HALF),
    };
    [CENTER, UPPER_HALF, LOWER_HALF, left, right].map(|bit| mask & bit != 0)
}

// Attachment support can differ from collision, opacity, and material solidity.
// These are the face-support masks observed in the pinned 8.0.1 runtime.
pub(super) fn block_face_support(world: &World, pos: BlockPos, face: Direction) -> u8 {
    let id = world.block(pos);
    let meta = world.meta(pos);
    let direction = face as usize;
    match id {
        0
        | 60
        | LADDER
        | 90..=91
        | ROPE
        | 270..=273
        | 310..=324
        | 330..=335
        | 340..=341
        | 450
        | 460..=461
        | 470..=472
        | 480
        | 490..=493
        | 510..=512
        | 540..=542
        | 610..=611
        | 620
        | 630
        | 633..=634
        | 690..=691
        | 710..=714
        | 770
        | 830..=831
        | 840..=841
        | 870..=873
        | 880
        | 920..=923
        | 1010..=1021
        | 1030..=1031
        | 1060..=1063
        | 1075..=1082
        | 1100..=1105
        | 1110..=1129 => 0,
        80..=81 | 750 | 890..=892 => {
            if face.is_horizontal() {
                0
            } else {
                CENTER
            }
        }
        id if block_props::is_slab(id) => [
            [FULL, 0, LOWER_HALF, LOWER_HALF, LOWER_HALF, LOWER_HALF],
            [FULL; 6],
            [0, FULL, UPPER_HALF, UPPER_HALF, UPPER_HALF, UPPER_HALF],
            [0, 0, FULL, FULL, FULL, FULL],
        ][usize::from(meta & 3)][direction],
        id if block_props::is_stairs(id) => {
            let half = if meta & 8 == 0 {
                LOWER_HALF
            } else {
                UPPER_HALF
            };
            let rotation = usize::from(meta & 3);
            let tall_side = [
                Direction::East,
                Direction::West,
                Direction::South,
                Direction::North,
            ][rotation];
            let edge = [RIGHT_HALF, LEFT_HALF, LOWER_HALF, UPPER_HALF][rotation];
            match face {
                face if face == tall_side || face as u8 == (meta >> 3) & 1 => FULL,
                Direction::Up | Direction::Down => edge,
                face if face == tall_side.opposite() => half,
                _ => half | [RIGHT_HALF, LEFT_HALF, LEFT_HALF, RIGHT_HALF][rotation],
            }
        }
        520..=521 | 524 => {
            let extended_bit = if meta & 128 == 0 { 8 } else { 64 };
            if meta & extended_bit == 0 {
                return FULL;
            }
            [
                [0, FULL, 17, 17, 17, 17],
                [FULL, 0, 18, 18, 18, 18],
                [17, 18, 0, FULL, 20, 20],
                [18, 17, FULL, 0, 24, 24],
                [24, 24, 24, 24, 0, FULL],
                [20, 20, 20, 20, FULL, 0],
            ][if meta & 7 < 6 {
                usize::from(meta & 7)
            } else {
                0
            }][direction]
        }
        522 | 525 => {
            let attached_face = Direction::ALL
                .get(usize::from(meta & 7))
                .copied()
                .unwrap_or(Direction::Down);
            if face == attached_face { FULL } else { 0 }
        }
        550 | BRAZIER | BRAZIER_LIT => {
            if face == Direction::Down {
                FULL
            } else {
                0
            }
        }
        570..=574 => {
            let support = if meta & 4 != 0 {
                [
                    Direction::South,
                    Direction::North,
                    Direction::East,
                    Direction::West,
                ][usize::from(meta & 3)]
            } else if meta & 8 != 0 {
                Direction::Up
            } else {
                Direction::Down
            };
            if face == support { FULL } else { 0 }
        }
        590..=599 => {
            if face == Direction::HORIZONTAL[door_rotation(meta)] {
                FULL
            } else {
                0
            }
        }
        700 | 900 => {
            if face == Direction::Up {
                0
            } else {
                FULL
            }
        }
        720..=723 => match face {
            Direction::Down => FULL,
            _ if !face.is_horizontal() || meta & 7 == 0 => 0,
            _ if meta & 7 < 5 => LOWER_HALF,
            _ => LOWER_HALF | CENTER,
        },
        FLOWER_JAR if face == Direction::Down => CENTER,
        FLOWER_JAR => 0,
        _ => FULL,
    }
}

#[cfg(test)]
mod tests;
