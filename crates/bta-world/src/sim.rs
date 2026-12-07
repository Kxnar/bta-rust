//! One call to step advances one authoritative 50 ms tick.
use crate::{
    containers::Container,
    entities::{Entities, EntityKind, MobKind},
    ids::*,
    inventory::{block_item, placed_block},
    physics::{self, RaycastHit},
    *,
};
use bta_core::registry::RegistryBundle;
use glam::DVec3;
use std::{collections::BTreeSet, io, sync::Arc};
pub const TICKS_PER_SECOND: u32 = 20;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SimEvent {
    BlockBroken { pos: BlockPos, id: u16 },
    BlockPlaced { pos: BlockPos, id: u16 },
    Footstep { pos: BlockPos, id: u16 },
    Pickup(ItemStack),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Inventory,
    Workbench(BlockPos),
    Chest(BlockPos),
    Furnace(BlockPos),
}
#[derive(Clone, Copy, Debug)]
pub struct Mining {
    pub pos: BlockPos,
    pub block: u16,
    pub progress: f32,
}
pub struct Sim {
    pub world: World,
    pub player: Player,
    pub inventory: Inventory,
    pub seasons: SeasonState,
    pub entities: Entities,
    pub registry: Arc<RegistryBundle>,
    pub mining: Option<Mining>,
    pub screen: Option<Screen>,
    pub ticks: u64,
    pending: BTreeSet<BlockPos>,
    walked: f64,
    original_player: bta_core::nbt::NbtTag,
}
pub(crate) fn column(p: DVec3) -> ChunkPos {
    ChunkPos {
        x: (p.x.floor() as i32) >> 4,
        z: (p.z.floor() as i32) >> 4,
    }
}
impl Sim {
    pub fn new(world: World) -> io::Result<Self> {
        Self::with_registry(world, Arc::new(crate::inventory::fallback_registry()))
    }
    pub fn with_registry(mut world: World, registry: Arc<RegistryBundle>) -> io::Result<Self> {
        world.set_block_table(BlockTable::from_registry(&registry));
        let (x, y, z, time) = world.storage.as_ref().map_or((0, 0, 0, 75000), |s| {
            (
                s.level.spawn_x,
                s.level.spawn_y,
                s.level.spawn_z,
                s.level.time,
            )
        });
        let mut p = DVec3::new(x as f64 + 0.5, y as f64, z as f64 + 0.5);
        world.ensure_chunk(column(p))?;
        if y <= 0 {
            p.y = world.height(x, z).unwrap_or(1) as f64;
        }
        let mut player = Player::new(p);
        let mut inventory = Inventory::default();
        let original_player = world
            .storage
            .as_ref()
            .map(|s| s.read_player())
            .transpose()?
            .flatten()
            .unwrap_or_else(|| bta_core::nbt::NbtTag::Compound(Default::default()));
        crate::save_state::read_player(&original_player, &mut player, &mut inventory);
        world.ensure_chunk(column(player.position))?;
        let mut entities = Entities::default();
        world.load_entities(&mut entities);
        Ok(Self {
            world,
            player,
            inventory,
            original_player,
            seasons: SeasonState { time },
            entities,
            registry,
            mining: None,
            screen: None,
            ticks: 0,
            pending: Default::default(),
            walked: 0.,
        })
    }
    /// Checkpoint terrain, moving entities and the active player to their native NBT records.
    pub fn save_dirty_chunks(&mut self) -> io::Result<()> {
        let destinations = self.entities.render_states().map(|e| column(e.position));
        self.world.ensure_chunks(destinations)?;
        self.world.load_entities(&mut self.entities);
        self.world.store_entities(self.entities.records());
        let tag =
            crate::save_state::write_player(&self.original_player, &self.player, &self.inventory);
        let storage = self.world.storage.as_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "world has no save directory")
        })?;
        storage.level.time = self.seasons.time;
        storage.save_player(tag.clone())?;
        self.original_player = tag;
        self.world.save_dirty_chunks()
    }
    /// Evict chunks outside the player-centered square of the given radius.
    /// Entities are removed from the simulation only after their records are saved.
    pub fn unload_chunks_outside_radius(&mut self, radius: i32) -> io::Result<Vec<SectionPos>> {
        let center = column(self.player.position);
        let radius = radius.max(0) as u32;
        let keep = |p: ChunkPos| p.x.abs_diff(center.x).max(p.z.abs_diff(center.z)) <= radius;
        if self.world.loaded_chunks().all(keep)
            && self
                .entities
                .render_states()
                .all(|e| keep(column(e.position)))
        {
            return Ok(Vec::new());
        }
        let entities = self.entities.records();
        self.world.ensure_chunks(entities.keys().copied())?;
        let unloaded = self.world.unload(keep, Some(entities))?;
        self.entities.retain_chunks(keep);
        Ok(unloaded)
    }
    pub fn target(&self) -> Option<RaycastHit> {
        physics::raycast_block(
            &self.world,
            self.player.eye(),
            self.player.look(),
            self.player.reach(),
        )
    }
    pub fn select_creative(&mut self, id: u16) -> bool {
        if !self.player.creative
            || !self.world.blocks.palette.contains(&id)
            || self.inventory.selected >= 9
        {
            return false;
        }
        self.inventory.slots[self.inventory.selected as usize] =
            Some(ItemStack::new(block_item(&self.registry, id), 64));
        true
    }
    fn drop_stack(&mut self, stack: ItemStack, pos: DVec3, velocity: DVec3) {
        self.entities
            .spawn(EntityKind::Dropped(stack), pos, velocity);
    }
    fn container_transfer(&mut self, slot: u8, player_slot: Option<u8>) {
        let pos = match self.screen {
            Some(Screen::Chest(p) | Screen::Furnace(p)) => p,
            _ => return,
        };
        let Some(mut container) = self.world.container(pos) else {
            return;
        };
        let target = match &mut container {
            Container::Chest(slots) => slots.get_mut(slot as usize),
            Container::Furnace(f) => match slot {
                0 => Some(&mut f.input),
                1 => Some(&mut f.fuel),
                2 if player_slot.is_none() => Some(&mut f.output),
                _ => None,
            },
        };
        let Some(target) = target else { return };
        let changed = if let Some(i) = player_slot {
            self.inventory
                .slots
                .get_mut(i as usize)
                .is_some_and(|s| crate::inventory::transfer(s, target, &self.registry))
        } else if let Some(mut item) = *target {
            let n = self.inventory.insert(item, &self.registry);
            let changed = n != item.count;
            item.count = n;
            *target = (n > 0).then_some(item);
            changed
        } else {
            false
        };
        if changed {
            self.world.set_container(pos, container);
        }
    }
    fn command(&mut self, cmd: InputCommand) {
        match cmd {
            InputCommand::PickCreative(id) => {
                self.select_creative(id);
            }
            InputCommand::StoreItem {
                player_slot,
                container_slot,
            } => self.container_transfer(container_slot, Some(player_slot)),
            InputCommand::TakeItem { container_slot } => {
                self.container_transfer(container_slot, None)
            }
            InputCommand::SelectHotbar(i) => self.inventory.select(i),
            InputCommand::ToggleGamemode => {
                self.player.creative = !self.player.creative;
                if !self.player.creative {
                    self.player.flying = false;
                }
            }
            InputCommand::ToggleFly => {
                if self.player.creative {
                    self.player.flying = !self.player.flying;
                    self.player.velocity.y = 0.;
                }
            }
            InputCommand::Craft(name) => {
                self.inventory.craft(&name, &self.registry);
            }
            InputCommand::DropItem => {
                if let Some(s) = self.inventory.take_one() {
                    self.drop_stack(s, self.player.eye(), self.player.look() * 0.3);
                }
            }
            InputCommand::OpenInventory => {
                self.screen = if self.screen.is_some() {
                    None
                } else {
                    Some(Screen::Inventory)
                }
            }
            InputCommand::SetTime(time) => self.seasons.time = time,
            InputCommand::Teleport(p) => {
                let pos = DVec3::from(p);
                if pos.is_finite() && pos.abs().max_element() < 30_000_000. {
                    self.player.position = pos;
                    self.player.velocity = DVec3::ZERO;
                    self.player.grounded = false;
                }
            }
        }
    }
    fn mine(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) {
        let p = hit.pos;
        let id = self.world.block(p);
        let h = self.world.blocks.hardness(id);
        if h < 0. && !self.player.creative {
            self.mining = None;
            return;
        }
        let progress = if self.player.creative || h == 0. {
            1.
        } else {
            self.mining
                .filter(|s| s.pos == p && s.block == id)
                .map_or(0., |s| s.progress)
                + 1. / (30. * h)
        };
        if progress < 1. {
            self.mining = Some(Mining {
                pos: p,
                block: id,
                progress,
            });
            return;
        }
        self.mining = None;
        let center = DVec3::new(p.x as f64 + 0.5, p.y as f64 + 0.25, p.z as f64 + 0.5);
        if let Some(container) = self.world.container(p) {
            let items = match container {
                Container::Chest(s) => s.to_vec(),
                Container::Furnace(f) => vec![f.input, f.fuel, f.output],
            };
            for s in items.into_iter().flatten() {
                self.drop_stack(s, center, DVec3::Y * 0.1);
            }
        }
        if matches!(id, DOOR_PLANKS_OAK_TOP | DOOR_PLANKS_OAK_BOTTOM) {
            let other = if id == DOOR_PLANKS_OAK_BOTTOM {
                Direction::Up
            } else {
                Direction::Down
            };
            let q = p.offset(other);
            if matches!(
                self.world.block(q),
                DOOR_PLANKS_OAK_TOP | DOOR_PLANKS_OAK_BOTTOM
            ) {
                self.world.set_block(q, AIR, 0);
            }
        }
        if self.world.set_block(p, AIR, 0) {
            events.push(SimEvent::BlockBroken { pos: p, id });
            if !self.player.creative {
                let drop = match id {
                    STONE => COBBLE_STONE,
                    GRASS => DIRT,
                    DOOR_PLANKS_OAK_TOP => DOOR_PLANKS_OAK_BOTTOM,
                    _ => id,
                };
                self.drop_stack(
                    ItemStack::new(block_item(&self.registry, drop), 1),
                    center,
                    DVec3::Y * 0.12,
                );
            }
        }
    }
    fn use_block(&mut self, hit: RaycastHit, events: &mut Vec<SimEvent>) {
        let p = hit.pos;
        let id = self.world.block(p);
        let meta = self.world.meta(p);
        if !self.player.crouched {
            match id {
                WORKBENCH => {
                    self.screen = Some(Screen::Workbench(p));
                    return;
                }
                CHEST_PLANKS_OAK => {
                    self.screen = Some(Screen::Chest(p));
                    return;
                }
                FURNACE_STONE_IDLE | FURNACE_STONE_ACTIVE => {
                    self.screen = Some(Screen::Furnace(p));
                    return;
                }
                LEVER_COBBLE_STONE => {
                    self.world.set_block(p, id, meta ^ 16);
                    return;
                }
                DOOR_PLANKS_OAK_BOTTOM | DOOR_PLANKS_OAK_TOP => {
                    let other = p.offset(if id == DOOR_PLANKS_OAK_BOTTOM {
                        Direction::Up
                    } else {
                        Direction::Down
                    });
                    self.world.set_block(p, id, meta ^ 4);
                    let oid = self.world.block(other);
                    if matches!(oid, DOOR_PLANKS_OAK_TOP | DOOR_PLANKS_OAK_BOTTOM) {
                        self.world.set_block(other, oid, meta ^ 4);
                    }
                    return;
                }
                _ => {}
            }
        }
        let Some(stack) = self.inventory.held() else {
            return;
        };
        let Some(mut id) = placed_block(&self.registry, stack.id) else {
            return;
        };
        if id == AIR || !self.world.blocks.palette.contains(&id) {
            return;
        }
        if id == DOOR_PLANKS_OAK_TOP {
            id = DOOR_PLANKS_OAK_BOTTOM;
        }
        let q = if self.world.blocks.is_replaceable(self.world.block(p)) {
            p
        } else {
            p.offset(hit.face)
        };
        if !self.world.contains(q) || !self.world.blocks.is_replaceable(self.world.block(q)) {
            return;
        }
        let rotation = ((self.player.yaw / 90.).round() as i32).rem_euclid(4) as u8;
        let meta = match id {
            TORCH_COAL | LEVER_COBBLE_STONE => {
                if !self.world.blocks.is_solid(self.world.block(p)) {
                    return;
                }
                match hit.face {
                    Direction::East => 1,
                    Direction::West => 2,
                    Direction::South => 3,
                    Direction::North => 4,
                    Direction::Up => 5,
                    Direction::Down if id == LEVER_COBBLE_STONE => 7,
                    _ => return,
                }
            }
            DOOR_PLANKS_OAK_BOTTOM => rotation,
            CHEST_PLANKS_OAK | FURNACE_STONE_IDLE => [2, 5, 3, 4][rotation as usize],
            _ => stack.meta as u8,
        };
        let collides = |p, id| {
            self.world.blocks.is_collidable(id)
                && physics::bounds_at(&self.world, p, id, meta).intersects(&self.player.bounds())
        };
        if collides(q, id) {
            return;
        }
        if id == DOOR_PLANKS_OAK_BOTTOM {
            let up = q.offset(Direction::Up);
            if !self.world.contains(up)
                || !self.world.blocks.is_replaceable(self.world.block(up))
                || !self
                    .world
                    .blocks
                    .is_solid(self.world.block(q.offset(Direction::Down)))
                || collides(up, DOOR_PLANKS_OAK_TOP)
            {
                return;
            }
            self.world.set_block(up, DOOR_PLANKS_OAK_TOP, meta);
        }
        if self.world.set_block(q, id, meta) {
            if !self.player.creative {
                self.inventory.take_one();
            }
            events.push(SimEvent::BlockPlaced { pos: q, id });
        }
    }
    fn scheduled_blocks(&mut self) {
        for p in self.world.take_changes() {
            self.pending.insert(p);
            self.pending.extend(Direction::ALL.map(|d| p.offset(d)));
        }
        if !self.ticks.is_multiple_of(4) {
            return;
        }
        for p in std::mem::take(&mut self.pending) {
            let id = self.world.block(p);
            let down = p.offset(Direction::Down);
            match id {
                SAND | GRAVEL
                    if self.world.contains(down)
                        && self.world.blocks.is_replaceable(self.world.block(down)) =>
                {
                    let m = self.world.meta(p);
                    self.world.set_block(p, AIR, 0);
                    self.world.set_block(down, id, m);
                }
                FLUID_WATER_STILL | FLUID_WATER_FLOWING => self.water(p, id),
                TORCH_COAL => {
                    let dir = match self.world.meta(p) & 7 {
                        1 => Direction::West,
                        2 => Direction::East,
                        3 => Direction::North,
                        4 => Direction::South,
                        _ => Direction::Down,
                    };
                    if !self.world.blocks.is_solid(self.world.block(p.offset(dir))) {
                        self.world.set_block(p, AIR, 0);
                        self.drop_stack(
                            ItemStack::new(block_item(&self.registry, TORCH_COAL), 1),
                            DVec3::new(p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5),
                            DVec3::ZERO,
                        );
                    }
                }
                _ => {}
            }
        }
    }
    fn water(&mut self, p: BlockPos, id: u16) {
        let level = |w: &World, p| match w.block(p) {
            FLUID_WATER_STILL => 0,
            FLUID_WATER_FLOWING => w.meta(p) & 15,
            _ => 16,
        };
        let mut depth = level(&self.world, p);
        if id == FLUID_WATER_FLOWING {
            let above = level(&self.world, p.offset(Direction::Up));
            let feed = if above < 16 {
                8
            } else {
                Direction::HORIZONTAL
                    .into_iter()
                    .map(|d| {
                        let n = level(&self.world, p.offset(d));
                        if n == 8 { 0 } else { n }
                    })
                    .min()
                    .unwrap()
                    + 1
            };
            if feed > 7 && above >= 16 {
                self.world.set_block(p, AIR, 0);
                return;
            }
            if feed != depth {
                self.world.set_block(p, id, feed);
                depth = feed;
            }
        }
        let down = p.offset(Direction::Down);
        if self.world.contains(down) && self.world.block(down) == AIR {
            self.world.set_block(down, FLUID_WATER_FLOWING, 8);
            return;
        }
        if level(&self.world, down) == 8 {
            return;
        }
        let depth = if depth >= 8 { 1 } else { depth + 1 };
        if depth > 7 {
            return;
        }
        for d in Direction::HORIZONTAL {
            let q = p.offset(d);
            if self.world.contains(q) && self.world.block(q) == AIR {
                self.world.set_block(q, FLUID_WATER_FLOWING, depth);
            }
        }
    }
    pub fn step(&mut self, input: InputFrame) -> io::Result<Vec<SimEvent>> {
        // Load all chunks needed by this input before mutating player or clock state.
        let mut dest = self.player.position;
        for cmd in &input.commands {
            if let InputCommand::Teleport(p) = cmd {
                let v = DVec3::from(*p);
                if v.is_finite() && v.abs().max_element() < 30_000_000. {
                    dest = v;
                }
            }
        }
        let center = column(dest);
        self.world.ensure_chunks((-1..=1).flat_map(|z| {
            (-1..=1).map(move |x| ChunkPos {
                x: center.x + x,
                z: center.z + z,
            })
        }))?;
        self.world.load_entities(&mut self.entities);
        for cmd in input.commands.iter().cloned() {
            self.command(cmd)
        }
        let old = self.player.position;
        self.player.tick(&self.world, &input);
        let mut events = Vec::new();
        let hit = self.target();
        if self.screen.is_none()
            && input.attack_held
            && let Some(hit) = hit
        {
            self.mine(hit, &mut events)
        } else {
            self.mining = None;
        }
        if self.screen.is_none()
            && input.use_pressed
            && let Some(hit) = self.target()
        {
            self.use_block(hit, &mut events);
        }
        if self.player.grounded {
            let d = self.player.position - old;
            self.walked += d.x.hypot(d.z);
            if self.walked >= 1. {
                self.walked %= 1.;
                let p = self.player.position - DVec3::Y * 0.01;
                let p = BlockPos {
                    x: p.x.floor() as i32,
                    y: p.y.floor() as i32,
                    z: p.z.floor() as i32,
                };
                events.push(SimEvent::Footstep {
                    pos: p,
                    id: self.world.block(p),
                });
            }
        }
        self.ticks += 1;
        self.seasons.time = self.seasons.time.wrapping_add(1);
        if let Some(s) = &mut self.world.storage {
            s.level.time = self.seasons.time;
            s.level.total_time = s.level.total_time.wrapping_add(1);
        }
        self.scheduled_blocks();
        for p in self.world.furnaces() {
            if let Some(Container::Furnace(mut f)) = self.world.container(p) {
                let old = f.clone();
                f.tick(&self.registry);
                if f != old {
                    let id = if f.burn_ticks > 0 {
                        FURNACE_STONE_ACTIVE
                    } else {
                        FURNACE_STONE_IDLE
                    };
                    self.world.set_block(p, id, self.world.meta(p));
                    self.world.set_container(p, Container::Furnace(f));
                }
            }
        }
        if self.ticks.is_multiple_of(200)
            && self
                .entities
                .render_states()
                .filter(|e| matches!(e.kind, EntityKind::Passive(_)))
                .count()
                < 8
        {
            let mut r =
                bta_core::rng::JavaRandom::new(self.world.generator.seed ^ (self.ticks as i64));
            let x = center.x * 16 + r.next_int_bounded(32) - 8;
            let z = center.z * 16 + r.next_int_bounded(32) - 8;
            if let Some(y) = self.world.height(x, z)
                && self.world.block(BlockPos { x, y: y - 1, z }) == GRASS
            {
                let kind = [MobKind::Pig, MobKind::Sheep, MobKind::Cow, MobKind::Chicken]
                    [r.next_int_bounded(4) as usize];
                self.entities.spawn(
                    EntityKind::Passive(kind),
                    DVec3::new(x as f64 + 0.5, y as f64, z as f64 + 0.5),
                    DVec3::ZERO,
                );
            }
        }
        for stack in self.entities.tick(
            &self.world,
            self.player.position,
            &mut self.inventory,
            &self.registry,
        ) {
            events.push(SimEvent::Pickup(stack));
        }
        Ok(events)
    }
}
