mod combat;
mod extended;
pub(crate) use extended::{local_owner, owned_wolf, tamed_wolf};
mod swimming;
mod vehicles;
use crate::{
    Aabb, World,
    inventory::{Inventory, ItemStack},
    physics::move_body,
};
use crate::{ChunkPos, save_state};
use bta_core::nbt::{Compound, NbtTag as Tag};
use bta_core::{registry::RegistryBundle, rng::JavaRandom};
pub use extended::{MobProperties, MobSpecies, WorldEntity, WorldEntityKind};
use glam::DVec3;
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobKind {
    Pig,
    Sheep,
    Cow,
    Chicken,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Dropped(ItemStack),
    Passive(MobKind),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostileKind {
    Zombie,
    Skeleton,
    Creeper,
}

#[derive(Clone, Debug)]
pub struct EntityRenderState<K = EntityKind> {
    pub id: u64,
    pub kind: K,
    pub position: DVec3,
    pub yaw: f32,
    pub limb_swing: f32,
    pub limb_swing_amount: f32,
    /// Absolute rotations in degrees.
    pub body_yaw: f32,
    pub head_yaw: f32,
    pub head_pitch: f32,
    pub hurt_ticks: u8,
    /// Chicken wing phase (radians) and amplitude, interpolated independently.
    pub chicken_flap: [f32; 2],
}
impl<K> EntityRenderState<K> {
    /// Attach a render appearance while preserving every component of the sampled pose.
    pub fn map_kind<T>(self, map: impl FnOnce(K) -> T) -> EntityRenderState<T> {
        EntityRenderState {
            id: self.id,
            kind: map(self.kind),
            position: self.position,
            yaw: self.yaw,
            limb_swing: self.limb_swing,
            limb_swing_amount: self.limb_swing_amount,
            body_yaw: self.body_yaw,
            head_yaw: self.head_yaw,
            head_pitch: self.head_pitch,
            hurt_ticks: self.hurt_ticks,
            chicken_flap: self.chicken_flap,
        }
    }
}
struct Entity<K = EntityKind> {
    original: Compound,
    lifetime: u32,
    basket_pickup_delay: u16,
    state: EntityRenderState<K>,
    previous: Option<EntityRenderState<K>>,
    velocity: DVec3,
    age: u32,
    grounded: bool,
    was_in_water: Option<bool>,
    water_entry: Option<crate::sim::ParticleEvent>,
    chicken_flapping: f32,
    wander: u32,
    /// A live entity handle, valid only until the target unloads or dies.
    target: Option<u64>,
    wolf_path: std::collections::VecDeque<crate::BlockPos>,
    rng: JavaRandom,
}
#[derive(Default)]
pub struct Entities {
    next: u64,
    list: Vec<Entity>,
    hostiles: Vec<Entity<HostileKind>>,
    extra: Vec<Entity<WorldEntityKind>>,
}
impl Entities {
    pub fn spawn(&mut self, kind: EntityKind, position: DVec3, velocity: DVec3) -> u64 {
        self.next += 1;
        let id = self.next;
        let mut e = Entity::new(id, kind, position, velocity);
        if let EntityKind::Passive(k) = kind {
            e.original.insert(
                "Health".into(),
                Tag::Short(MobSpecies::from(k).properties().max_health as i16),
            );
            if k == MobKind::Sheep {
                let color = match e.rng.next_int_bounded(100) {
                    0..5 => 15,
                    5..10 => 7,
                    10..15 => 8,
                    15..18 => 12,
                    _ if e.rng.next_int_bounded(500) == 0 => 6,
                    _ => 0,
                };
                e.original.insert("Color".into(), Tag::Byte(color));
            }
        }
        self.list.push(e);
        id
    }
    pub(crate) fn clump_drops(&mut self, reg: &RegistryBundle) {
        let mut nearby = rustc_hash::FxHashMap::<(i32, i32, i32), Vec<usize>>::default();
        for i in 0..self.list.len() {
            let (previous, tail) = self.list.split_at_mut(i);
            let e = &mut tail[0];
            let EntityKind::Dropped(stack) = &mut e.state.kind else {
                continue;
            };
            let limit = if stack.bucket_contents().is_some() {
                1
            } else {
                crate::inventory::maximum(reg, stack.id)
            };
            if limit <= 1 {
                continue;
            }
            let cell = (e.state.position / 1.5).floor().as_ivec3();
            for x in cell.x - 1..=cell.x + 1 {
                for y in cell.y - 1..=cell.y + 1 {
                    for z in cell.z - 1..=cell.z + 1 {
                        if let Some(group) = nearby.get(&(x, y, z)) {
                            for &j in group {
                                let other = &mut previous[j];
                                let EntityKind::Dropped(target) = &mut other.state.kind else {
                                    continue;
                                };
                                if target.id == stack.id
                                    && target.meta == stack.meta
                                    && target.count < limit
                                    && e.state.position.distance_squared(other.state.position)
                                        <= 2.25
                                    && e.original.get("Item").and_then(|t| t.get("Data"))
                                        == other.original.get("Item").and_then(|t| t.get("Data"))
                                {
                                    let n = stack.count.min(limit - target.count);
                                    target.count += n;
                                    stack.count -= n;
                                    other.age = other.age.min(e.age);
                                    if stack.count == 0 {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if stack.count > 0 && stack.count < limit {
                nearby.entry((cell.x, cell.y, cell.z)).or_default().push(i);
            }
        }
        self.list.retain(|e| {
            !matches!(
                e.state.kind,
                EntityKind::Dropped(ItemStack { count: 0, .. })
            )
        });
    }

    pub(crate) fn begin_tick(&mut self) {
        for e in &mut self.list {
            e.previous = Some(e.state.clone());
        }
        for e in &mut self.hostiles {
            e.previous = Some(e.state.clone());
        }
        for e in &mut self.extra {
            e.previous = Some(e.state.clone());
        }
    }
    pub fn interpolated_states(
        &self,
        partial: f32,
    ) -> impl Iterator<Item = EntityRenderState> + '_ {
        self.list.iter().map(move |e| e.interpolated(partial))
    }
    pub fn interpolated_hostiles(
        &self,
        partial: f32,
    ) -> impl Iterator<Item = EntityRenderState<HostileKind>> + '_ {
        self.hostiles.iter().map(move |e| e.interpolated(partial))
    }
    pub fn render_states(&self) -> impl Iterator<Item = &EntityRenderState> {
        self.list.iter().map(|e| &e.state)
    }
    /// Loaded native hostile records, with the same pose fields as passive mobs.
    pub(crate) fn hostile_render_states(
        &self,
    ) -> impl Iterator<Item = &EntityRenderState<HostileKind>> {
        self.hostiles.iter().map(|e| &e.state)
    }
    pub(crate) fn mob_bounds(&self) -> impl Iterator<Item = Aabb> + '_ {
        self.list
            .iter()
            .filter(|e| matches!(e.state.kind, EntityKind::Passive(_)))
            .map(|e| e.bounds())
            .chain(self.hostiles.iter().map(|e| e.bounds()))
    }
    pub(crate) fn positions(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.render_states()
            .map(|e| e.position)
            .chain(self.hostile_render_states().map(|e| e.position))
            .chain(self.extra.iter().map(|e| e.state.position))
    }
    pub(crate) fn tick(
        &mut self,
        world: &World,
        player: DVec3,
        inv: &mut Inventory,
        reg: &RegistryBundle,
    ) -> Vec<ItemStack> {
        let mut pickups = Vec::new();
        self.list.retain_mut(|e| {
            e.basket_pickup_delay = e.basket_pickup_delay.saturating_sub(1);
            e.age = e.age.saturating_add(1);
            let p = e.state.position;
            if !world.contains(crate::BlockPos::from_coords([
                p.x,
                p.y.clamp(0., 255.),
                p.z,
            ])) {
                return true;
            }
            let body = e.bounds();
            let mob = matches!(e.state.kind, EntityKind::Passive(_));
            let chicken = e.state.kind == EntityKind::Passive(MobKind::Chicken);
            if mob && !chicken {
                e.wander_step();
            }
            e.advance(world, player, body, mob, chicken);
            if let EntityKind::Dropped(item) = &mut e.state.kind {
                let d = e.state.position - player;
                if e.age >= 10 && d.x * d.x + d.z * d.z < 1.5 * 1.5 && (-0.5..2.).contains(&d.y) {
                    let old = item.count;
                    item.count = inv.insert(*item, reg);
                    if old != item.count {
                        pickups.push(ItemStack {
                            count: old - item.count,
                            ..*item
                        });
                    }
                }
                if item.count == 0 || e.age >= e.lifetime {
                    return false;
                }
            }
            e.state.position.y >= -64.
        });
        self.hostiles.retain_mut(|e| {
            let p = e.state.position;
            if !world.contains(crate::BlockPos::from_coords([
                p.x,
                p.y.clamp(0., 255.),
                p.z,
            ])) {
                return true;
            }
            let body = e.bounds();
            e.advance(world, player, body, true, false);
            e.state.position.y >= -64.
        });
        pickups
    }
}

impl<K: Clone> Entity<K> {
    fn interpolated(&self, partial: f32) -> EntityRenderState<K> {
        let mut p = self.state.clone();
        if let Some(prev) = &self.previous {
            let t = partial.clamp(0., 1.);
            let angle = |a: f32, b: f32| a + ((b - a + 180.).rem_euclid(360.) - 180.) * t;
            p.position = prev.position.lerp(p.position, f64::from(t));
            p.body_yaw = angle(prev.body_yaw, p.body_yaw);
            p.head_yaw = angle(prev.head_yaw, p.head_yaw);
            p.yaw = angle(prev.yaw, p.yaw);
            p.head_pitch = prev.head_pitch + (p.head_pitch - prev.head_pitch) * t;
            p.limb_swing = prev.limb_swing + (p.limb_swing - prev.limb_swing) * t;
            p.limb_swing_amount =
                prev.limb_swing_amount + (p.limb_swing_amount - prev.limb_swing_amount) * t;
            for (current, previous) in p.chicken_flap.iter_mut().zip(prev.chicken_flap) {
                *current = previous + (*current - previous) * t;
            }
        }
        p
    }
}
impl<K> Entity<K> {
    fn new(id: u64, kind: K, position: DVec3, velocity: DVec3) -> Self {
        Self {
            original: Compound::new(),
            lifetime: 12000,
            basket_pickup_delay: 0,
            state: EntityRenderState {
                id,
                kind,
                position,
                yaw: 0.,
                limb_swing: 0.,
                limb_swing_amount: 0.,
                body_yaw: 0.,
                head_yaw: 0.,
                head_pitch: 0.,
                hurt_ticks: 0,
                chicken_flap: [0.; 2],
            },
            previous: None,
            velocity,
            age: 0,
            grounded: false,
            was_in_water: None,
            water_entry: None,
            chicken_flapping: 1.,
            wander: 0,
            target: None,
            wolf_path: Default::default(),
            rng: JavaRandom::new(id as i64),
        }
    }
    fn update_wander(&mut self) {
        if self.wander == 0 {
            let moving = self.rng.next_float() < 0.6;
            self.wander = 25 + self.rng.next_int_bounded(75) as u32;
            if moving {
                let delta = (self.rng.next_float() - 0.5) * 180.;
                self.state.yaw = (self.state.yaw + delta).rem_euclid(360.);
            }
            self.original
                .insert("BtaRustMoving".into(), Tag::Byte(i8::from(moving)));
        }
        self.wander = self.wander.saturating_sub(1);
    }
    pub(crate) fn wander_step(&mut self) {
        self.update_wander();
        self.apply_wander(if self.grounded { 0.065 } else { 0.02 });
    }
    fn apply_wander(&mut self, accel: f64) {
        if self.original.get("BtaRustMoving") == Some(&Tag::Byte(1)) {
            let (s, c) = f64::from(self.state.yaw).to_radians().sin_cos();
            self.velocity.x += -s * accel;
            self.velocity.z += c * accel;
        }
    }
    fn advance(&mut self, world: &World, player: DVec3, body: Aabb, mob: bool, chicken: bool) {
        let p = self.state.position;
        let foot = crate::BlockPos::from_coords(p.to_array());
        let fluid_pos = crate::BlockPos::from_coords([p.x, p.y + 0.1, p.z]);
        let fluid = world.block(fluid_pos);
        let water = mob.then(|| swimming::water_contact(world, body)).flatten();
        let lava = mob
            && matches!(
                fluid,
                crate::ids::FLUID_LAVA_STILL | crate::ids::FLUID_LAVA_FLOWING
            );
        let wet = water.is_some() || lava;
        if chicken {
            self.update_wander();
            let speed = if self.grounded && !wet {
                let below = crate::BlockPos::from_coords([p.x, p.y - 0.01, p.z]);
                let friction = 0.91 * f64::from(world.blocks.friction(world.block(below)));
                0.1 * (0.1627714 / friction.powi(3))
            } else {
                0.02
            };
            // MobPathfinder's forward input and Mob.onLivingUpdate's damping.
            self.apply_wander(0.7 * 0.98 * speed);
        }
        if let Some((surface, current)) = water {
            self.velocity += current;
            if self.was_in_water == Some(false) {
                self.water_entry = Some(crate::sim::ParticleEvent {
                    position: p.with_y(surface),
                    kind: crate::sim::ParticleKind::WaterEntry {
                        width: (body.max_x - body.min_x) as f32,
                        impact: (self.velocity.x * self.velocity.x * 0.2
                            + self.velocity.y * self.velocity.y
                            + self.velocity.z * self.velocity.z * 0.2)
                            .sqrt() as f32
                            * 0.2,
                    },
                });
            }
        } else if !mob {
            self.velocity += world.water_current(foot);
        }
        self.was_in_water = Some(water.is_some());
        if wet {
            // Java `Mob.onLivingUpdate`: land mobs swim upward in water instead of sinking.
            if self.rng.next_float() < 0.8 {
                self.velocity.y += 0.04;
            }
        } else if !mob {
            self.velocity.y -= 0.04;
        }
        let pre_vel = self.velocity;
        let old_y = self.state.position.y;
        let m = move_body(
            world,
            body,
            self.velocity,
            self.grounded && !wet,
            if mob { 0.5 } else { 0. },
        );
        let horiz_collided = m.delta.x != pre_vel.x || m.delta.z != pre_vel.z;
        let was_grounded = self.grounded;
        self.grounded = m.grounded;
        self.state.position += m.delta;
        if mob {
            let state = &mut self.state;
            let speed = (m.delta.x.hypot(m.delta.z) as f32 * 4.).min(1.);
            state.limb_swing_amount += (speed - state.limb_swing_amount) * 0.4;
            state.limb_swing += state.limb_swing_amount;
            let wrap = |angle: f32| (angle + 180.).rem_euclid(360.) - 180.;

            let to_player = player - p;
            let (head, pitch) = if to_player.length_squared() < 36. {
                (
                    (-to_player.x).atan2(to_player.z).to_degrees() as f32,
                    (-to_player.y)
                        .atan2(to_player.x.hypot(to_player.z))
                        .to_degrees() as f32,
                )
            } else {
                (state.yaw, 0.)
            };
            state.head_yaw += wrap(head - state.head_yaw).clamp(-10., 10.);
            state.head_pitch += (pitch - state.head_pitch).clamp(-10., 10.);
            if m.delta.x.hypot(m.delta.z) > 0.02 {
                let direction = m.delta.z.atan2(m.delta.x).to_degrees() as f32 - 90.;
                state.body_yaw += wrap(direction - state.body_yaw) * 0.3;
            }
            let twist = wrap(state.head_yaw - state.body_yaw).clamp(-75., 75.);
            state.body_yaw = state.head_yaw - twist;
            if twist * twist > 2500. {
                state.body_yaw += twist * 0.2;
            }
            state.hurt_ticks = state.hurt_ticks.saturating_sub(1);
        }
        if m.delta.x != pre_vel.x {
            self.velocity.x = 0.;
        }
        if m.delta.z != pre_vel.z {
            self.velocity.z = 0.;
        }
        if m.delta.y != pre_vel.y {
            self.velocity.y = if mob { 0. } else { -pre_vel.y * 0.5 };
        }
        if mob {
            if wet {
                let drag = if lava { 0.5 } else { 0.8 };
                self.velocity *= drag;
                self.velocity.y -= 0.02;
                let moved_body = body.offset(m.delta.x, m.delta.y, m.delta.z);
                if horiz_collided
                    && crate::physics::is_free(
                        world,
                        moved_body.offset(
                            self.velocity.x,
                            self.velocity.y + 0.6 - self.state.position.y + old_y,
                            self.velocity.z,
                        ),
                    )
                {
                    self.velocity.y = 0.3;
                }
            } else {
                self.velocity.y = (self.velocity.y - 0.08) * 0.98;
                // Jump over 1-block obstacles when actively moving horizontally.
                if (was_grounded || self.grounded)
                    && horiz_collided
                    && pre_vel.x.hypot(pre_vel.z) > 0.02
                    && self.velocity.y <= 0.
                {
                    self.velocity.y = 0.42;
                }
                let h_drag = if self.grounded {
                    0.91 * f64::from(world.blocks.friction(world.block(
                        crate::BlockPos::from_coords([p.x, self.state.position.y - 0.01, p.z]),
                    )))
                } else {
                    0.91
                };
                self.velocity.x *= h_drag;
                self.velocity.z *= h_drag;
            }
        } else {
            self.velocity *= 0.98;
            if self.grounded {
                self.velocity.x *= 0.6;
                self.velocity.z *= 0.6;
            }
        }
        if chicken {
            self.flap_wings();
        }
    }
    fn flap_wings(&mut self) {
        // MobChicken.onLivingUpdate runs this after movement and collision.
        let [phase, strength] = &mut self.state.chicken_flap;
        let delta = if self.grounded { -0.3 } else { 1.2 };
        *strength = (*strength + delta).clamp(0., 1.);
        if !self.grounded {
            self.chicken_flapping = 1.;
            if self.velocity.y < 0. {
                self.velocity.y *= 0.6;
            }
        }
        self.chicken_flapping *= 0.9;
        *phase += self.chicken_flapping * 2.;
    }
    fn restore(&mut self, t: &Tag) {
        self.grounded = t.get_byte("OnGround") == Some(1);
        [self.state.yaw, self.state.head_pitch] = save_state::rotation(t);
        self.state.body_yaw = self.state.yaw;
        self.state.head_yaw = self.state.yaw;
        self.state.hurt_ticks = t.get_short("HurtTime").unwrap_or_default().clamp(0, 255) as u8;
        self.original = t.as_compound().unwrap().clone();
    }
}
impl Entity<HostileKind> {
    fn bounds(&self) -> Aabb {
        let h = f64::from(MobSpecies::from(self.state.kind).properties().height);
        Aabb {
            min_x: -0.3,
            min_y: 0.,
            min_z: -0.3,
            max_x: 0.3,
            max_y: h,
            max_z: 0.3,
        }
        .offset(
            self.state.position.x,
            self.state.position.y,
            self.state.position.z,
        )
    }
    fn save(&self) -> Tag {
        let mut fields = self.original.clone();
        save_state::write_motion(
            &mut fields,
            self.state.position,
            self.velocity,
            [self.state.yaw, self.state.head_pitch],
            self.grounded,
            self.bounds(),
        );
        fields.insert("HurtTime".into(), Tag::Short(self.state.hurt_ticks.into()));
        Tag::Compound(fields)
    }
}
impl Entity {
    fn bounds(&self) -> Aabb {
        let p = self.state.position;
        let (radius, height) = match self.state.kind {
            EntityKind::Dropped(_) => (0.125, 0.25),
            EntityKind::Passive(MobKind::Chicken) => (0.2, 0.8),
            EntityKind::Passive(MobKind::Pig) => (0.45, 0.9),
            _ => (0.45, 1.3),
        };
        Aabb {
            min_x: p.x - radius,
            max_x: p.x + radius,
            min_y: p.y,
            max_y: p.y + height,
            min_z: p.z - radius,
            max_z: p.z + radius,
        }
    }
    fn save(&self) -> Tag {
        let mut t = self.original.clone();
        let state = &self.state;
        let key = match state.kind {
            EntityKind::Passive(k) => match k {
                MobKind::Pig => "pig",
                MobKind::Sheep => "sheep",
                MobKind::Cow => "cow",
                MobKind::Chicken => "chicken",
            },
            EntityKind::Dropped(s) => {
                let item = save_state::write_stack(s, t.get("Item"));
                t.insert("Item".into(), Tag::Compound(item));
                t.insert("Age".into(), Tag::Short(self.age.min(32767) as i16));
                t.insert("Lifetime".into(), Tag::Int(self.lifetime as i32));
                "item"
            }
        };
        t.insert("id".into(), Tag::String(format!("minecraft:{key}")));
        t.entry("Health".into()).or_insert(Tag::Short(10));
        t.insert("HurtTime".into(), Tag::Short(i16::from(state.hurt_ticks)));
        t.entry("Air".into()).or_insert(Tag::Short(300));
        save_state::write_motion(
            &mut t,
            state.position,
            self.velocity,
            [state.yaw, state.head_pitch],
            self.grounded,
            self.bounds(),
        );
        Tag::Compound(t)
    }
}
impl Entities {
    pub(crate) fn load(&mut self, t: &Tag) -> bool {
        let Some(name) = t.get_string("id") else {
            return false;
        };
        let Some(pos) = save_state::vector(t, "Pos") else {
            return false;
        };
        if pos.abs().max_element() >= 30_000_000. {
            return false;
        }
        let velocity = save_state::vector(t, "Motion")
            .unwrap_or_default()
            .clamp(DVec3::splat(-10.), DVec3::splat(10.));
        let hostile = match name {
            "minecraft:zombie" | "Zombie" => Some(HostileKind::Zombie),
            "minecraft:skeleton" | "Skeleton" => Some(HostileKind::Skeleton),
            "minecraft:creeper" | "Creeper" => Some(HostileKind::Creeper),
            _ => None,
        };
        if let Some(kind) = hostile {
            self.next += 1;
            let mut e = Entity::new(self.next, kind, pos, velocity);
            e.restore(t);
            self.hostiles.push(e);
            return true;
        }
        let kind = match name {
            "minecraft:pig" | "Pig" => EntityKind::Passive(MobKind::Pig),
            "minecraft:cow" | "Cow" => EntityKind::Passive(MobKind::Cow),
            "minecraft:sheep" | "Sheep" => EntityKind::Passive(MobKind::Sheep),
            "minecraft:chicken" | "Chicken" => EntityKind::Passive(MobKind::Chicken),
            "minecraft:item" | "Item" => {
                let Some(item) = t.get("Item").and_then(save_state::stack) else {
                    return false;
                };
                EntityKind::Dropped(item)
            }
            _ => return self.load_extra(name, pos, velocity, t),
        };
        self.spawn(kind, pos, velocity);
        let e = self.list.last_mut().unwrap();
        e.age = t.get_short("Age").unwrap_or_default().max(0) as u32;
        e.lifetime = t.get_int("Lifetime").unwrap_or(12000).max(0) as u32;
        e.restore(t);
        true
    }
    pub(crate) fn records(&self) -> BTreeMap<ChunkPos, Vec<Tag>> {
        let mut map = BTreeMap::<_, Vec<_>>::new();
        for e in &self.list {
            let chunk = crate::sim::column(e.state.position);
            map.entry(chunk).or_default().push(e.save());
        }
        for e in &self.hostiles {
            map.entry(crate::sim::column(e.state.position))
                .or_default()
                .push(e.save());
        }
        for e in &self.extra {
            map.entry(crate::sim::column(e.state.position))
                .or_default()
                .push(e.save_extra());
        }
        map
    }
    pub(crate) fn retain_chunks(&mut self, mut keep: impl FnMut(ChunkPos) -> bool) {
        self.extra
            .retain(|e| keep(crate::sim::column(e.state.position)));
        self.hostiles
            .retain(|e| keep(crate::sim::column(e.state.position)));
        self.list
            .retain(|e| keep(crate::sim::column(e.state.position)));
    }
}

/// Record passive residents as part of the population transaction. Preparing a
/// chunk off-thread and reloading it later both take the same entity NBT path.
pub(crate) fn populate_animals(c: &mut crate::ChunkData, seed: i64) {
    use crate::ids::*;
    let mut rng = JavaRandom::new(seed);
    if rng.next_int_bounded(10) != 0 {
        return;
    }
    let kind = [MobKind::Pig, MobKind::Sheep, MobKind::Cow, MobKind::Chicken]
        [rng.next_int_bounded(4) as usize];
    let mut herd = Entities::default();
    let x0 = rng.next_int_bounded(16);
    let z0 = rng.next_int_bounded(16);
    for _ in 0..4 {
        let x = (x0 + rng.next_int_bounded(5) - rng.next_int_bounded(5)).clamp(0, 15) as usize;
        let z = (z0 + rng.next_int_bounded(5) - rng.next_int_bounded(5)).clamp(0, 15) as usize;
        let y = c.height_at(x, z).max(0) as usize;
        if !(1..255).contains(&y)
            || !matches!(c.get_block(x, y - 1, z), GRASS | 201 | GRASS_SCORCHED)
            || c.sections[y / 16]
                .as_ref()
                .is_some_and(|s| s.get_sky_light(x, y % 16, z) < 9)
            || !matches!(
                c.get_block(x, y, z),
                AIR | TALLGRASS | TALLGRASS_FERN | 330..=335
            )
            || c.get_block(x, y + 1, z) != AIR
        {
            continue;
        }
        let p = DVec3::new(
            f64::from(c.x_pos) * 16. + x as f64 + 0.5,
            y as f64,
            f64::from(c.z_pos) * 16. + z as f64 + 0.5,
        );
        if herd.render_states().all(|e| e.position != p) {
            herd.spawn(EntityKind::Passive(kind), p, DVec3::ZERO);
        }
    }
    c.entities.extend(herd.list.iter().map(|e| e.save()));
}

#[cfg(test)]
mod motion_tests {
    use super::*;
    #[test]
    fn walking_mobs_clear_a_block_and_render_between_ticks() {
        let mut world = World::new(12345, crate::WorldType::Flat);
        world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
        for z in 5..15 {
            world.set_block(crate::BlockPos { x: 5, y: 7, z }, crate::ids::STONE, 0);
        }
        for species in [MobKind::Pig, MobKind::Sheep, MobKind::Cow, MobKind::Chicken] {
            let mut entities = Entities::default();
            entities.spawn(
                EntityKind::Passive(species),
                DVec3::new(5.5, 7., 4.),
                DVec3::ZERO,
            );
            let mut inv = Inventory::default();
            let reg = RegistryBundle::default();
            entities.list[0].wander = 100;
            entities.list[0]
                .original
                .insert("BtaRustMoving".into(), Tag::Byte(1));
            for _ in 0..45 {
                let old = entities.list[0].state.position;
                entities.begin_tick();
                entities.tick(&world, DVec3::ZERO, &mut inv, &reg);
                let new = entities.list[0].state.position;
                assert_eq!(
                    entities.interpolated_states(0.5).next().unwrap().position,
                    old.lerp(new, 0.5)
                );
                if new.y == 8. && new.z > 5.5 {
                    break;
                }
            }
            let pos = entities.list[0].state.position;
            assert!(pos.y == 8. && pos.z > 5.5, "{species:?} at {pos}");
        }
    }

    #[test]
    fn sheep_and_chickens_bob_and_emit_water_entry_effects() {
        use crate::{BlockPos, Sim, ids::FLUID_WATER_STILL, sim::ParticleKind};
        let mut world = World::new(12345, crate::WorldType::Flat);
        world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
        for x in 5..=11 {
            for z in 5..=11 {
                for y in 7..=9 {
                    world.set_block(BlockPos { x, y, z }, FLUID_WATER_STILL, 0);
                }
            }
        }
        let mut sim = Sim::new(world).unwrap();
        sim.player.position = DVec3::new(2.5, 7., 2.5);
        for (kind, x) in [(MobKind::Sheep, 7.5), (MobKind::Chicken, 9.5)] {
            sim.entities.spawn(
                EntityKind::Passive(kind),
                DVec3::new(x, 11., 8.5),
                DVec3::ZERO,
            );
        }
        // Keep the animals over the same still-water surface for the full trace.
        for e in &mut sim.entities.list {
            e.wander = 100;
        }
        let mut entries = [0; 2];
        let mut previous_y = [11.; 2];
        let mut went_down_near_surface = [false; 2];
        let mut rose_near_surface = [false; 2];
        let mut chicken_flapped_in_water = false;
        let mut peak_sheep_descent = 0.0_f64;
        let mut peak_chicken_descent = 0.0_f64;
        for _ in 0..90 {
            sim.step(Default::default()).unwrap();
            for event in sim.drain_particles() {
                if let ParticleKind::WaterEntry { width, .. } = event.kind {
                    let index = usize::from(width < 0.5);
                    entries[index] += 1;
                    assert!((9.5..10.).contains(&event.position.y), "{event:?}");
                }
            }
            for e in sim.extended_entities() {
                let index = match e.pose.kind {
                    WorldEntityKind::Mob(MobSpecies::Sheep) => 0,
                    WorldEntityKind::Mob(MobSpecies::Chicken) => 1,
                    _ => continue,
                };
                if e.pose.position.y > 10. {
                    if index == 0 {
                        peak_sheep_descent = peak_sheep_descent.max(-e.velocity.y);
                    } else {
                        peak_chicken_descent = peak_chicken_descent.max(-e.velocity.y);
                    }
                }
                if (9.3..10.1).contains(&e.pose.position.y) && entries[index] > 0 {
                    let dy = e.pose.position.y - previous_y[index];
                    went_down_near_surface[index] |= dy < -0.005;
                    rose_near_surface[index] |= dy > 0.005;
                    chicken_flapped_in_water |= index == 1 && e.pose.chicken_flap[1] > 0.9;
                }
                previous_y[index] = e.pose.position.y;
            }
        }
        assert!(entries.into_iter().all(|count| count >= 2), "{entries:?}");
        assert!(went_down_near_surface.into_iter().all(|v| v));
        assert!(rose_near_surface.into_iter().all(|v| v));
        assert!(chicken_flapped_in_water);
        assert!(peak_chicken_descent < peak_sheep_descent);
    }
}
