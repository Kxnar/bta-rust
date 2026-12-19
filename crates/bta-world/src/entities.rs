mod combat;
mod drops;
mod mesh;
#[cfg(test)]
pub(crate) use combat::WolfVoice;
pub use combat::{DebugOutline, EntitySound};
pub use mesh::{siphon_face, siphon_velocity};
mod extended;
mod interact;
mod lifecycle;
mod living;
mod passive;
mod pushing;
use pushing::PushPass;
mod spawn_init;
pub(crate) use extended::{local_owner, owned_wolf, tamed_wolf, wolf_armor_material};
pub(crate) use living::{Attacker, Blast, BlastSource, DamageType, Hurt, MobEnv};
mod swimming;
mod vehicles;
use crate::{
    Aabb, World,
    inventory::{Inventory, ItemStack},
    physics::move_body,
};
use crate::{ChunkPos, player::Assailant, save_state};
use bta_core::nbt::{Compound, NbtTag as Tag};
use bta_core::{registry::RegistryBundle, rng::JavaRandom};
pub use extended::{
    MobProperties, MobSpecies, WolfShakePose, WorldEntity, WorldEntityKind, WorldEntityRef,
};
use glam::DVec3;
use std::collections::BTreeMap;
pub(crate) use vehicles::VehicleHit;
pub use vehicles::VehiclePose;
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
    /// Non-interpolated sample at 66% of the entity's current bounds height.
    pub light_sample: DVec3,
    pub yaw: f32,
    pub age_ticks: f32,
    pub limb_swing: f32,
    pub limb_swing_amount: f32,
    /// Absolute rotations in degrees.
    pub body_yaw: f32,
    pub head_yaw: f32,
    pub head_pitch: f32,
    pub hurt_ticks: u8,
    /// Current bounding width and height for EntityRenderer.renderFire.
    pub fire_size: Option<[f32; 2]>,
    /// Native DeathTime, sampled at the frame fraction for the fall pose.
    pub death_time: f32,
    /// Native entity visibility radius at 100% render distance.
    pub render_radius: f32,
    /// `Mob.getSkinVariant`: the unsigned saved `SkinVariant` byte. Renderers pick
    /// `entity/<id>/<variant % skins>.png` from the texture's `variants.json`.
    pub skin_variant: u8,
    /// Chicken wing phase (radians) and amplitude, interpolated independently.
    pub chicken_flap: [f32; 2],
    /// `EntityItem.getDespawnFadeAlpha` (MODEL-06); 1 for everything else.
    pub fade_alpha: f32,
    /// `MobCreeper.getSwelling` (MODEL-01); 0 for everything else.
    pub swelling: f32,
    /// `MobCreeper.getPowered` (MODEL-02).
    pub charged: bool,
    /// A skeleton's bow shows an arrow: `attackTime < 5` (MODEL-14).
    pub nocked: bool,
}
fn mob_movement_scale(world: &World, position: DVec3, grounded: bool) -> f32 {
    if grounded {
        let feet = crate::BlockPos::from_coords(position.to_array());
        let above = world.block(feet);
        let ground = if above == crate::ids::OVERLAY_PEBBLES {
            above
        } else {
            world.block(feet.offset(crate::Direction::Down))
        };
        0.91 * world.blocks.friction(ground)
    } else {
        0.91
    }
}

// MobPathfinder sets moveForward from moveSpeed. Mob.onLivingUpdate damps
// that input before moveEntityWithHeading applies ground or air acceleration.
fn hostile_acceleration(
    world: &World,
    position: DVec3,
    grounded: bool,
    species: MobSpecies,
    had_target: bool,
) -> f64 {
    use MobSpecies::*;
    let input = match species {
        ZombiePigman if had_target => 0.95,
        Zombie | ArmoredZombie | Giant | Snowman | ZombiePigman => 0.5,
        Spider | Scorpion => 0.8,
        _ => 0.7,
    };
    let speed = mob_acceleration(world, position, grounded, 0.1) as f32;
    f64::from((input * 0.98_f32) * speed)
}

fn mob_acceleration(world: &World, position: DVec3, grounded: bool, speed: f32) -> f64 {
    if grounded
        && !world
            .blocks
            .is_liquid(world.block(crate::BlockPos::from_coords(position.to_array())))
    {
        let friction = mob_movement_scale(world, position, true);
        f64::from(speed * (0.1627714 / (friction * friction * friction)))
    } else {
        0.02
    }
}

impl<K> EntityRenderState<K> {
    /// Attach a render appearance while preserving every component of the sampled pose.
    pub fn map_kind<T>(self, map: impl FnOnce(K) -> T) -> EntityRenderState<T> {
        EntityRenderState {
            id: self.id,
            kind: map(self.kind),
            position: self.position,
            light_sample: self.light_sample,
            yaw: self.yaw,
            age_ticks: self.age_ticks,
            limb_swing: self.limb_swing,
            limb_swing_amount: self.limb_swing_amount,
            body_yaw: self.body_yaw,
            head_yaw: self.head_yaw,
            head_pitch: self.head_pitch,
            hurt_ticks: self.hurt_ticks,
            fire_size: self.fire_size,
            death_time: self.death_time,
            render_radius: self.render_radius,
            skin_variant: self.skin_variant,
            chicken_flap: self.chicken_flap,
            fade_alpha: self.fade_alpha,
            swelling: self.swelling,
            charged: self.charged,
            nocked: self.nocked,
        }
    }
}
/// Entity.fling combines repeated pushes in the same tick by square root.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Push {
    count: u32,
    time: f32,
}

impl Push {
    pub(crate) fn begin_tick(&mut self) {
        self.count = 0;
        self.time *= 0.98;
        if self.time < 0.001 {
            self.time = 0.;
        }
    }

    pub(crate) fn fling(&mut self, velocity: &mut DVec3, impulse: DVec3) {
        self.time = 1.;
        self.impulse(velocity, impulse);
    }

    fn impulse(&mut self, velocity: &mut DVec3, impulse: DVec3) {
        self.count += 1;
        *velocity += impulse * (f64::from(self.count).sqrt() - f64::from(self.count - 1).sqrt());
    }

    pub(crate) fn drag(self, scale: f32, grounded: bool) -> f32 {
        if grounded {
            scale
        } else {
            scale + (1. - scale) * self.time
        }
    }
}

struct Entity<K = EntityKind> {
    original: Compound,
    /// `EntityItem.lifetime`; negative never despawns (SAVE-17).
    lifetime: i32,
    basket_pickup_delay: u16,
    pickup_delay: u16,
    state: EntityRenderState<K>,
    previous: Option<EntityRenderState<K>>,
    velocity: DVec3,
    push: Push,
    age: u32,
    projectile_hits: u8,
    grounded: bool,
    horizontal_collision: bool,
    path_controlled: bool,
    cart_flipped: bool,
    vehicle_damage: i32,
    /// `timeSinceHit` and whether `hurtDirection` is negative (MODEL-05).
    vehicle_hit: u8,
    vehicle_rock: bool,
    walk_dist: f32,
    next_step: i32,
    wolf_shake: extended::WolfShake,
    wolf_interest: [f32; 2],
    wolf_attack: u8,
    /// `MobSlime.oSquish` and `MobSlime.squish`, never saved.
    slime_squish: [f32; 2],
    was_in_water: Option<bool>,
    water_entry: Option<crate::sim::ParticleEvent>,
    acid_burst: bool,
    chicken_flapping: f32,
    wander: u32,
    idle_turn: f32,
    forward: f32,
    strafe: f32,
    sheep_eating: u8,
    // MobGhast's AI fields are transient and never written to NBT.
    flight_waypoint: DVec3,
    ghast_charge: i32,
    /// A live entity handle, valid only until the target unloads or dies.
    target: Option<u64>,
    jockey: Option<spawn_init::Jockey>,
    ground_path: std::collections::VecDeque<crate::BlockPos>,
    rng: JavaRandom,
    /// `Entity.remainingFireTicks`, saved as `Fire`.
    fire: i32,
    drop_health: u8,
    exposure: ExposureClock,
    /// `Entity.airSupply`, saved as `Air`.
    air: i32,
    /// `Entity.fallDistance`, saved as `FallDistance`.
    fall_distance: f32,
    /// `Mob.heartsFlashTime` and `Mob.lastDamage` for the hurt-immunity window.
    hearts_flash: u8,
    last_damage: i32,
    /// Damage from a fall and block contacts, applied by `mob_feedback`.
    pending_fall: i32,
    contacts: crate::physics::MobContacts,
    stuck_in_spikes: bool,
    stuck_in_cobweb: bool,
    /// `random.fizz` from a burning mob that `Entity.move` put out this tick.
    pending_fizz: Option<f32>,
    /// `EntityItemHoming.homingTicks` for a drop flying to the player.
    homing: Option<u16>,
    /// `Mob.entityAge`, the ticks since a hurt or a nearby player kept the mob.
    idle: u32,
    /// `World.updateEntityWithOptionalForce` skips this tick: a chunk within 32
    /// blocks is not loaded.
    asleep: bool,
    /// `MobFireflyCluster.slowUpdateCooldown`, drawn on the first tick after a load.
    slow_update: Option<i32>,
    /// Chainlinks an armored zombie's hurt dropped: position and velocity.
    shed: Vec<(DVec3, DVec3)>,
    /// `Mob.livingSoundTime`.
    living_sound_time: i32,
}
struct MobFeedback<'a> {
    world: &'a World,
    registry: &'a RegistryBundle,
    events: &'a mut Vec<crate::SimEvent>,
    particles: &'a mut Vec<crate::sim::ParticleEvent>,
    splits: &'a mut Vec<(DVec3, i32, JavaRandom)>,
    sounds: &'a mut Vec<EntitySound>,
    deaths: &'a mut Vec<(MobSpecies, living::DeathDrops)>,
    shed: &'a mut Vec<(DVec3, DVec3)>,
}

impl MobFeedback<'_> {
    fn tick<K>(&mut self, e: &mut Entity<K>, species: MobSpecies, bounds: Aabb) -> bool {
        if e.asleep || !self.world.has_chunk(crate::sim::column(e.state.position)) {
            return true;
        }
        if e.apply_move_damage(species, self.sounds) {
            self.deaths.push((species, e.death_drops(species)));
        }
        self.shed.append(&mut e.shed);
        if e.dying() {
            e.state.death_time += 1.;
            e.original
                .insert("DeathTime".into(), Tag::Short(e.state.death_time as i16));
            if e.state.death_time > 20. {
                let width = bounds.max_x - bounds.min_x;
                let height = bounds.max_y - bounds.min_y;
                if species == MobSpecies::Slime
                    && let Some(Tag::Int(n)) = e.original.get("Size")
                    && *n > 0
                {
                    self.splits
                        .push((e.state.position, n.saturating_add(1).min(4), e.rng.clone()));
                }
                for _ in 0..20 {
                    let velocity = DVec3::new(
                        e.rng.next_gaussian(),
                        e.rng.next_gaussian(),
                        e.rng.next_gaussian(),
                    ) * 0.02;
                    let position = e.state.position
                        + DVec3::new(
                            (f64::from(e.rng.next_float()) * 2. - 1.) * width,
                            f64::from(e.rng.next_float()) * height,
                            (f64::from(e.rng.next_float()) * 2. - 1.) * width,
                        );
                    self.particles.push(crate::sim::ParticleEvent {
                        position,
                        kind: crate::sim::ParticleKind::DeathPuff { velocity },
                    });
                }
                false
            } else {
                true
            }
        } else {
            if !matches!(
                species,
                MobSpecies::Wolf
                    | MobSpecies::FireflyCluster
                    | MobSpecies::Butterfly
                    | MobSpecies::Spider
                    | MobSpecies::Scorpion
                    | MobSpecies::Squid
            ) && let Some(prev) = &e.previous
                && prev.position != e.state.position
            {
                let delta = e.state.position - prev.position;
                if let Some((pos, id)) = crate::physics::advance_steps(
                    &mut e.walk_dist,
                    &mut e.next_step,
                    self.world,
                    |id| {
                        self.registry
                            .block_props(id)
                            .is_some_and(|b| b.tags.iter().any(|t| t == "OVERRIDE_STEPSOUND"))
                    },
                    e.state.position,
                    delta,
                    true,
                ) {
                    self.events.push(crate::SimEvent::Footstep {
                        pos,
                        id,
                        at: e.state.position,
                    });
                }
            }
            true
        }
    }
}
#[derive(Default)]
pub struct Entities {
    /// Loaded minecart IDs and their non-player passengers.
    cart_passengers: std::collections::BTreeMap<u64, u64>,
    /// Boat indices rebuilt once per vehicle pass, reusing the backing storage.
    boat_indices: Vec<usize>,
    /// An equal-distance mesh cannot take a drop from its current owner.
    collected: Vec<EntityRenderState<ItemStack>>,
    mesh_owners: rustc_hash::FxHashMap<u64, crate::BlockPos>,
    next: u64,
    list: Vec<Entity>,
    hostiles: Vec<Entity<HostileKind>>,
    extra: Vec<Entity<WorldEntityKind>>,
    deer: BTreeMap<u64, extended::DeerBrain>,
    /// Hurt and death sounds made since `begin_tick`.
    pub(crate) sounds: Vec<EntitySound>,
    /// Furnace-cart `largesmoke` positions from this tick's motion iterations.
    pub(crate) cart_smoke: Vec<DVec3>,
}
impl Entities {
    #[cfg(test)]
    pub(crate) fn item_lifetimes(&self) -> Vec<i32> {
        self.list.iter().map(|e| e.lifetime).collect()
    }
    pub fn loaded_count(&self) -> usize {
        self.list.len() + self.hostiles.len() + self.extra.len()
    }

    pub(crate) fn trommel_item(
        &mut self,
        stack: ItemStack,
        pos: DVec3,
        direction: DVec3,
        lifetime: i32,
    ) {
        self.spawn_item(stack, pos, DVec3::ZERO, lifetime, false);
        let item = self.list.last_mut().unwrap();
        item.velocity = item_throw_velocity(&mut item.rng);
        item.push.fling(&mut item.velocity, direction * 0.3125);
    }

    pub(crate) fn trommel_slime(
        &mut self,
        pos: DVec3,
        velocity: DVec3,
        direction: DVec3,
        yaw: f32,
    ) {
        self.spawn_extended(WorldEntityKind::Mob(MobSpecies::Slime), pos, velocity);
        let slime = self.extra.last_mut().unwrap();
        slime.original.insert("Size".into(), Tag::Int(0));
        slime.original.insert("Health".into(), Tag::Short(1));
        slime.state.yaw = yaw;
        if direction != DVec3::ZERO {
            slime.push.fling(&mut slime.velocity, direction * 0.75);
        }
    }
    pub(crate) fn spawn_item(
        &mut self,
        stack: ItemStack,
        position: DVec3,
        velocity: DVec3,
        lifetime_seconds: i32,
        player_drop: bool,
    ) {
        self.spawn(EntityKind::Dropped(stack), position, velocity);
        let entity = self.list.last_mut().expect("spawned item");
        entity.lifetime = lifetime_seconds.wrapping_mul(20);
        if player_drop {
            entity.pickup_delay = 40;
        }
    }
    pub fn spawn(&mut self, kind: EntityKind, position: DVec3, velocity: DVec3) -> u64 {
        self.next += 1;
        let id = self.next;
        let mut e = Entity::new(id, kind, position, velocity);
        if let EntityKind::Passive(k) = kind {
            e.roll_skin_variant();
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
    /// Visit each dropped item stack with its collision box, then remove the
    /// stacks the visitor emptied (`EntityItem.remove`).
    pub(crate) fn visit_dropped(&mut self, mut f: impl FnMut(Aabb, &mut ItemStack)) {
        let mut emptied = false;
        for e in &mut self.list {
            let bounds = e.bounds();
            if let EntityKind::Dropped(item) = &mut e.state.kind {
                f(bounds, item);
                emptied |= item.count == 0;
            }
        }
        if emptied {
            self.list
                .retain(|e| !matches!(e.state.kind, EntityKind::Dropped(item) if item.count == 0));
        }
    }
    pub(crate) fn begin_tick(&mut self) {
        self.sounds.clear();
        self.cart_smoke.clear();
        self.collected.clear();
        for e in &mut self.list {
            e.push.begin_tick();
            e.previous = Some(e.state.clone());
        }
        for e in &mut self.hostiles {
            if e.jockey.is_some() {
                e.velocity = DVec3::ZERO;
            }
            e.push.begin_tick();
            e.previous = Some(e.state.clone());
        }
        for e in &mut self.extra {
            e.push.begin_tick();
            e.previous = Some(e.state.clone());
        }
    }
    /// Finish living entity movement and the Mob.baseTick death countdown.
    pub(crate) fn mob_feedback(
        &mut self,
        world: &World,
        registry: &RegistryBundle,
        events: &mut Vec<crate::SimEvent>,
    ) -> Vec<crate::sim::ParticleEvent> {
        let mut particles = Vec::new();
        let mut splits = Vec::new();
        let mut deaths = Vec::new();
        let mut shed = Vec::new();
        let mut feedback = MobFeedback {
            world,
            registry,
            events,
            particles: &mut particles,
            splits: &mut splits,
            sounds: &mut self.sounds,
            deaths: &mut deaths,
            shed: &mut shed,
        };
        self.list.retain_mut(|e| match e.state.kind {
            EntityKind::Passive(k) => feedback.tick(e, MobSpecies::from(k), e.bounds()),
            _ => true,
        });
        self.hostiles
            .retain_mut(|e| feedback.tick(e, MobSpecies::from(e.state.kind), e.bounds()));
        self.extra.retain_mut(|e| match e.state.kind {
            WorldEntityKind::Mob(k) => feedback.tick(e, k, e.ext_bounds()),
            _ => true,
        });
        for (position, size, mut rng) in splits {
            self.split_slime(position, size, &mut rng);
        }
        for (mob, d) in deaths {
            self.drop_loot(mob, d, living::Attacker::None);
        }
        self.spawn_shed(shed);
        particles
    }
    pub fn interpolated_states(
        &self,
        partial: f32,
    ) -> impl Iterator<Item = EntityRenderState> + '_ {
        self.interpolated_states_with_data(partial)
            .map(|(pose, _)| pose)
    }

    pub fn interpolated_states_with_data(
        &self,
        partial: f32,
    ) -> impl Iterator<Item = (EntityRenderState, &Compound)> + '_ {
        self.list.iter().map(move |e| {
            let mob = match e.state.kind {
                EntityKind::Passive(k) => Some(k.into()),
                EntityKind::Dropped(_) => None,
            };
            let mut pose = e.sample_with_radius(partial, e.bounds(), 1., mob);
            if matches!(e.state.kind, EntityKind::Dropped(_)) {
                pose.fade_alpha = despawn_fade_alpha(e.age, e.lifetime, partial.clamp(0., 1.));
            }
            (pose, &e.original)
        })
    }
    pub fn interpolated_hostiles(
        &self,
        partial: f32,
    ) -> impl Iterator<Item = EntityRenderState<HostileKind>> + '_ {
        self.hostiles
            .iter()
            .map(move |e| e.sample_with_radius(partial, e.bounds(), 1., Some(e.state.kind.into())))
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
    /// Boxes of every mob, whichever list holds it.
    pub(crate) fn living_bounds(&self) -> impl Iterator<Item = Aabb> + '_ {
        self.mob_bounds().chain(
            self.extra
                .iter()
                .filter(|e| matches!(e.state.kind, WorldEntityKind::Mob(_)))
                .map(Entity::ext_bounds),
        )
    }
    pub(crate) fn piston_move(&mut self, world: &World, swept: Aabb, delta: DVec3) {
        let move_actor = |bounds: Aabb, pos: &mut DVec3, grounded| {
            if swept.intersects(&bounds) {
                *pos += move_body(world, bounds, delta, grounded, 0.).delta;
            }
        };
        for e in &mut self.list {
            move_actor(e.bounds(), &mut e.state.position, e.grounded);
        }
        for e in &mut self.hostiles {
            move_actor(e.bounds(), &mut e.state.position, e.grounded);
        }
        for e in &mut self.extra {
            move_actor(e.ext_bounds(), &mut e.state.position, e.grounded);
        }
    }

    pub(crate) fn fling_in(&mut self, area: Aabb, impulse: DVec3) {
        fn fling<K>(e: &mut Entity<K>, impulse: DVec3) {
            e.fall_distance = 0.;
            e.push.fling(&mut e.velocity, impulse);
        }
        for e in &mut self.list {
            if area.intersects(&e.bounds()) {
                fling(e, impulse);
            }
        }
        for e in &mut self.hostiles {
            if area.intersects(&e.bounds()) {
                fling(e, impulse);
            }
        }
        for e in &mut self.extra {
            if area.intersects(&e.ext_bounds()) {
                fling(e, impulse);
            }
        }
    }

    pub(crate) fn block_contacts(&mut self) -> impl Iterator<Item = (Aabb, &mut i32, Option<u64>)> {
        self.list
            .iter_mut()
            .map(|e| (e.bounds(), &mut e.fire, None))
            .chain(
                self.hostiles
                    .iter_mut()
                    .map(|e| (e.bounds(), &mut e.fire, None)),
            )
            .chain(self.extra.iter_mut().map(|e| {
                let boat =
                    (!e.asleep && e.state.kind == WorldEntityKind::Boat).then_some(e.state.id);
                (e.ext_bounds(), &mut e.fire, boat)
            }))
    }
    pub(crate) fn supports_rubyglass(&self, bounds: &Aabb) -> bool {
        self.mob_bounds().any(|other| bounds.intersects(&other))
            || self.extra.iter().any(|entity| {
                matches!(entity.state.kind, WorldEntityKind::Mob(_))
                    && bounds.intersects(&entity.ext_bounds())
            })
    }
    pub(crate) fn blocks_placement(&self, bounds: &Aabb) -> bool {
        self.mob_bounds().any(|other| bounds.intersects(&other))
            || self.extra.iter().any(|entity| {
                matches!(
                    entity.state.kind,
                    WorldEntityKind::Mob(_) | WorldEntityKind::Boat | WorldEntityKind::FallingBlock
                ) && entity.state.kind != WorldEntityKind::Mob(MobSpecies::FireflyCluster)
                    && bounds.intersects(&entity.ext_bounds())
            })
    }
    pub fn positions(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.render_states()
            .map(|e| e.position)
            .chain(self.hostile_render_states().map(|e| e.position))
            .chain(self.extra.iter().map(|e| e.state.position))
    }
    #[cfg(test)]
    pub(crate) fn tick(
        &mut self,
        world: &World,
        player: DVec3,
        inv: &mut Inventory,
        reg: &RegistryBundle,
    ) -> Vec<(ItemStack, bool)> {
        let pickups = self.pickup_drops(crate::Player::new(player).bounds(), inv, reg);
        self.tick_actors(world, player, true);
        pickups
    }

    #[cfg(test)]
    pub(crate) fn tick_actors(&mut self, world: &World, player: DVec3, item_clumping: bool) {
        self.tick_actors_with_player(
            world,
            &mut crate::Player::new(player),
            item_clumping,
            None,
            0,
        );
    }
    pub(crate) fn tick_actors_with_player(
        &mut self,
        world: &World,
        actor: &mut crate::Player,
        item_clumping: bool,
        held: Option<u16>,
        sky_darkness: u8,
    ) {
        let player = if actor.dead {
            DVec3::splat(f64::INFINITY)
        } else {
            actor.position
        };
        let mut pushes = PushPass::new(self);
        let mut nearby = None;
        for i in 0..self.list.len() {
            let e = &mut self.list[i];
            if e.asleep {
                continue;
            }
            if matches!(e.state.kind, EntityKind::Dropped(item) if item.count == 0) {
                continue;
            }
            e.basket_pickup_delay = e.basket_pickup_delay.saturating_sub(1);
            e.pickup_delay = e.pickup_delay.saturating_sub(1);
            let drop = match e.state.kind {
                EntityKind::Dropped(stack) => Some(stack),
                _ => None,
            };
            let mob = drop.is_none();
            if mob {
                e.age = e.age.saturating_add(1);
            }
            let p = e.state.position;
            if !world.contains(crate::BlockPos::from_coords([
                p.x,
                p.y.clamp(0., 255.),
                p.z,
            ])) {
                continue;
            }
            let mut body = e.bounds();
            let chicken = e.state.kind == EntityKind::Passive(MobKind::Chicken);
            // Older Rust saves and some emitters put an item's center at its feet.
            // Resolve the half-height overlap before sweeping against the floor.
            if let Some(stack) = drop {
                let floor = crate::BlockPos::from_coords([p.x, body.min_y, p.z]);
                if crate::physics::drop_collides(world, floor, world.block(floor), stack) {
                    let mut dy: f64 = 0.;
                    crate::physics::visit_collision_boxes(world, floor, |a| {
                        if a.intersects(&body) && a.max_y <= p.y + 1e-8 {
                            dy = dy.max(a.max_y - body.min_y);
                        }
                    });
                    e.state.position.y += dy;
                    body = body.offset(0., dy, 0.);
                }
            }
            if mob {
                if e.no_ai() {
                    continue;
                }
                pushes.receive(e);
                // Mob.isMovementBlocked: the dead skip updateAI and still move.
                if let EntityKind::Passive(k) = e.state.kind
                    && !e.dying()
                {
                    e.passive_ai(world, k, actor, held, sky_darkness);
                }
            }
            if let Some(stack) = drop
                && !e.tick_drop(world, body, stack)
            {
                e.remove_drop();
                continue;
            }
            e.advance(world, body, drop, chicken);
            if mob {
                let b = e.bounds();
                pushes.moved(e, b);
                e.push_player(actor, b);
            }
            if !mob && !e.drop_contact(world) {
                e.remove_drop();
                continue;
            }
            if e.homing.is_some() {
                e.home_toward(player);
            }
            if !mob {
                let crossed = p.floor() != e.state.position.floor();
                if item_clumping && (crossed || e.age.is_multiple_of(25)) {
                    let grid = nearby.get_or_insert_with(|| drops::DropGrid::new(&self.list));
                    grid.clump(&mut self.list, i, p);
                }
                let e = &mut self.list[i];
                e.age = e.age.saturating_add(1);
                if item_expired(e.age, e.lifetime) || e.state.position.y < -64. {
                    e.remove_drop();
                }
            }
        }
        // Mob.outOfWorld hurts instead (WORLD-23); see `base_tick`.
        self.list
            .retain(|e| !matches!(e.state.kind, EntityKind::Dropped(stack) if stack.count == 0));
        self.hostiles.retain_mut(|e| {
            if e.asleep {
                return true;
            }
            e.age = e.age.saturating_add(1);
            if e.no_ai() {
                return true;
            }
            let p = e.state.position;
            if !world.contains(crate::BlockPos::from_coords([
                p.x,
                p.y.clamp(0., 255.),
                p.z,
            ])) {
                return true;
            }
            let body = e.bounds();
            pushes.receive(e);
            e.advance(world, body, None, false);
            if e.jockey.is_some() {
                e.position_jockey(&self.extra);
            }
            let b = e.bounds();
            pushes.moved(e, b);
            e.push_player(actor, b);
            true
        });
        pushes.finish(self);
    }
}

impl<K: Clone> Entity<K> {
    fn sample_with_radius(
        &self,
        partial: f32,
        bounds: Aabb,
        view_scale: f32,
        mob: Option<MobSpecies>,
    ) -> EntityRenderState<K> {
        let mut pose = self.interpolated(partial);
        if mob.is_some_and(|species| self.burning(species)) {
            pose.fire_size = Some([
                (bounds.max_x - bounds.min_x) as f32,
                (bounds.max_y - bounds.min_y) as f32,
            ]);
        }
        let span =
            bounds.max_x - bounds.min_x + bounds.max_y - bounds.min_y + bounds.max_z - bounds.min_z;
        pose.render_radius = (span / 3.) as f32 * 64. * view_scale;
        pose.light_sample = self.state.position;
        pose.light_sample.y = bounds.min_y + (bounds.max_y - bounds.min_y) * 0.66;
        pose
    }
    fn interpolated(&self, partial: f32) -> EntityRenderState<K> {
        let mut p = self.state.clone();
        if p.death_time > 0. {
            p.death_time += partial.clamp(0., 1.) - 1.;
        }
        p.age_ticks = self.age as f32 + partial.clamp(0., 1.);
        if let Some(prev) = &self.previous {
            let t = partial.clamp(0., 1.);
            let angle = |a: f32, b: f32| a + ((b - a + 180.).rem_euclid(360.) - 180.) * t;
            p.position = prev.position.lerp(p.position, f64::from(t));
            p.body_yaw = angle(prev.body_yaw, p.body_yaw);
            p.head_yaw = angle(prev.head_yaw, p.head_yaw);
            p.yaw = angle(prev.yaw, p.yaw);
            p.head_pitch = prev.head_pitch + (p.head_pitch - prev.head_pitch) * t;
            p.swelling = prev.swelling + (p.swelling - prev.swelling) * t;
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
/// `EntityItem.getDespawnFadeTicks`.
fn despawn_fade_ticks(lifetime: i32) -> i32 {
    if lifetime <= 0 {
        0
    } else {
        (lifetime.wrapping_mul(2400) / 12000).max(1)
    }
}

/// `EntityItem.getDespawnFadeAlpha` (MODEL-06): opacity pulses over the last fifth of
/// the lifetime.
pub(crate) fn despawn_fade_alpha(age: u32, lifetime: i32, partial: f32) -> f32 {
    if lifetime < 0 {
        return 1.;
    }
    let adjusted = age as f32 + partial;
    let window = despawn_fade_ticks(lifetime);
    let start = (lifetime - window) as f32;
    if adjusted <= start {
        return 1.;
    }
    let elapsed = adjusted - start;
    let to_death = 1. - elapsed / window as f32;
    let period = 6.8 + 1.2 * f64::from(to_death);
    (0.5 + 0.5 * (f64::from(elapsed) * std::f64::consts::PI / period).cos()) as f32
}

/// The end of `EntityItem.tick`: an item goes once its fade has blinked out, or 20
/// ticks after its lifetime at the latest.
pub(crate) fn item_expired(age: u32, lifetime: i32) -> bool {
    if lifetime < 0 || i64::from(age) < i64::from(lifetime) {
        return false;
    }
    if i64::from(age) >= i64::from(lifetime) + 20 {
        return true;
    }
    despawn_fade_alpha(age, lifetime, 0.) <= 0.01
}
// Entity.tickCount restarts on load, unlike EntityItem.age.
#[derive(Default, Clone, Copy)]
struct ExposureClock {
    phase: u8,
    delay: u8,
}

impl ExposureClock {
    fn tick(&mut self, exposed: bool) -> bool {
        self.phase = (self.phase + 1) % 20;
        let damage = (exposed || self.delay > 0) && self.phase == 0;
        self.delay = if exposed {
            2
        } else {
            self.delay.saturating_sub(1)
        };
        damage
    }
}

impl<K> Entity<K> {
    fn trapped_motion(&mut self) -> DVec3 {
        // Entity.move applies both contacts to displacement before collision.
        let mut delta = self.velocity;
        if std::mem::take(&mut self.stuck_in_cobweb) {
            delta *= DVec3::new(0.25, 0.05, 0.25);
            self.velocity = DVec3::ZERO;
        }
        if std::mem::take(&mut self.stuck_in_spikes) {
            delta *= DVec3::new(0.25, 1., 0.25);
            self.velocity = DVec3::ZERO;
        }
        delta
    }

    fn new(id: u64, kind: K, position: DVec3, velocity: DVec3) -> Self {
        Self {
            original: Compound::new(),
            lifetime: 12000,
            basket_pickup_delay: 0,
            pickup_delay: 10,
            state: EntityRenderState {
                id,
                kind,
                position,
                light_sample: position,
                yaw: 0.,
                age_ticks: 0.,
                limb_swing: 0.,
                limb_swing_amount: 0.,
                body_yaw: 0.,
                head_yaw: 0.,
                head_pitch: 0.,
                hurt_ticks: 0,
                fire_size: None,
                death_time: 0.,
                render_radius: 64.,
                skin_variant: 0,
                chicken_flap: [0.; 2],
                fade_alpha: 1.,
                swelling: 0.,
                charged: false,
                nocked: true,
            },
            previous: None,
            velocity,
            push: Push::default(),
            age: 0,
            projectile_hits: 0,
            grounded: false,
            horizontal_collision: false,
            path_controlled: false,
            cart_flipped: false,
            vehicle_damage: 0,
            vehicle_hit: 0,
            vehicle_rock: false,
            walk_dist: 0.,
            next_step: 1,
            wolf_shake: Default::default(),
            wolf_interest: [0.; 2],
            wolf_attack: 0,
            slime_squish: [0.; 2],
            was_in_water: None,
            water_entry: None,
            acid_burst: false,
            chicken_flapping: 1.,
            wander: 0,
            idle_turn: 0.,
            forward: 0.,
            strafe: 0.,
            sheep_eating: 0,
            flight_waypoint: DVec3::ZERO,
            ghast_charge: 0,
            target: None,
            jockey: None,
            ground_path: Default::default(),
            rng: JavaRandom::new(id as i64),
            fire: 0,
            drop_health: 8,
            exposure: ExposureClock::default(),
            air: 300,
            fall_distance: 0.,
            hearts_flash: 0,
            last_damage: 0,
            pending_fall: 0,
            contacts: Default::default(),
            stuck_in_spikes: false,
            stuck_in_cobweb: false,
            pending_fizz: None,
            homing: None,
            idle: 0,
            asleep: false,
            slow_update: None,
            shed: Vec::new(),
            living_sound_time: 0,
        }
    }
    /// `Mob(World)`: every new mob rolls `random.nextInt(255)` as its skin variant.
    fn roll_skin_variant(&mut self) {
        let variant = self.rng.next_int_bounded(255) as i8;
        self.set_skin_variant(variant);
    }
    fn set_skin_variant(&mut self, variant: i8) {
        self.original
            .insert("SkinVariant".into(), Tag::Byte(variant));
        self.state.skin_variant = variant as u8;
    }
    fn dying(&self) -> bool {
        matches!(self.original.get("Health"), Some(Tag::Short(h)) if *h <= 0)
    }
    fn no_ai(&self) -> bool {
        self.original.get("noAI") == Some(&Tag::Byte(1))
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
    fn wander_step(&mut self, world: &World, species: MobSpecies) {
        self.update_wander();
        self.apply_wander(hostile_acceleration(
            world,
            self.state.position,
            self.grounded,
            species,
            false,
        ));
    }
    fn apply_wander(&mut self, accel: f64) {
        if self.original.get("BtaRustMoving") == Some(&Tag::Byte(1)) {
            let (s, c) = f64::from(self.state.yaw).to_radians().sin_cos();
            self.velocity.x += -s * accel;
            self.velocity.z += c * accel;
        }
    }
    fn advance(&mut self, world: &World, body: Aabb, drop: Option<ItemStack>, chicken: bool) {
        let mob = drop.is_none();
        let p = self.state.position;
        let fluid_pos = crate::BlockPos::from_coords([p.x, p.y + 0.1, p.z]);
        let fluid = world.block(fluid_pos);
        let water = mob.then(|| swimming::water_contact(world, body)).flatten();
        let lava = mob
            && matches!(
                fluid,
                crate::ids::FLUID_LAVA_STILL | crate::ids::FLUID_LAVA_FLOWING
            );
        let wet = water.is_some() || lava;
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
        }
        if mob {
            self.was_in_water = Some(water.is_some());
        }
        // Mob.isMovementBlocked clears isJumping for the dead.
        let dying = self.dying();
        // MobSlime.updateAI replaces the one that swims.
        let slime = self.original.get("id") == Some(&Tag::String("minecraft:slime".into()));
        if wet && !dying && !slime {
            // Java `Mob.onLivingUpdate`: land mobs swim upward in water instead of sinking.
            if self.rng.next_float() < 0.8 {
                self.velocity.y += 0.04;
            }
        }
        let movement_scale = if mob && !wet {
            mob_movement_scale(world, p, self.grounded)
        } else {
            1.
        };
        // Mob.canClimb: a climbable block at the feet (Mob.moveEntityWithHeading).
        // MobSpider.canClimb reads the previous move before the sweep, then
        // the current collision when deciding whether to climb upward.
        let spider = matches!(self.original.get("id"), Some(Tag::String(id)) if id == "minecraft:spider" || id == "Spider");
        let climbing = mob
            && !wet
            && if spider {
                self.horizontal_collision
            } else {
                crate::physics::is_on_ladder(world, p)
            };
        if climbing {
            let limit = f64::from(0.15f32);
            self.velocity.x = self.velocity.x.clamp(-limit, limit);
            self.velocity.z = self.velocity.z.clamp(-limit, limit);
            self.fall_distance = 0.;
            self.velocity.y = self.velocity.y.max(-0.25);
        }
        let old_y = self.state.position.y;
        if self.homing.is_some_and(|t| t > 10) {
            // Entity.move with noPhysics.
            self.state.position += self.velocity;
            return;
        }
        let pre_vel = self.trapped_motion();
        let m = if let Some(stack) = drop {
            crate::physics::move_dropped_item(world, body, pre_vel, self.grounded, stack)
        } else {
            move_body(world, body, pre_vel, self.grounded && !wet, 0.5)
        };
        let horiz_collided = m.delta.x != pre_vel.x || m.delta.z != pre_vel.z;
        self.horizontal_collision = horiz_collided;
        let was_grounded = self.grounded;
        self.grounded = m.grounded;
        self.state.position += m.delta;
        if mob {
            self.entity_move_effects(
                world,
                body.offset(m.delta.x, m.delta.y, m.delta.z),
                m.delta.y,
            );
        }
        if mob {
            let state = &mut self.state;
            let distance = m.delta.x.hypot(m.delta.z) as f32;
            let speed = (distance * 4.).min(1.);
            state.limb_swing_amount += (speed - state.limb_swing_amount) * 0.4;
            state.limb_swing += state.limb_swing_amount;
            let wrap = |angle: f32| (angle + 180.).rem_euclid(360.) - 180.;

            // Mob.tick uses the yaw chosen by updateAI for both movement and gaze.
            state.head_yaw = state.yaw;
            if distance > 0.05 {
                let direction =
                    m.delta.z.atan2(m.delta.x) as f32 * 180. / std::f32::consts::PI - 90.;
                state.body_yaw += wrap(direction - state.body_yaw) * 0.3;
            }
            let twist = wrap(state.head_yaw - state.body_yaw).clamp(-75., 75.);
            state.body_yaw = state.head_yaw - twist;
            if twist * twist > 2500. {
                state.body_yaw += twist * 0.2;
            }
        }
        if m.delta.x != pre_vel.x {
            self.velocity.x = 0.;
        }
        if m.delta.z != pre_vel.z {
            self.velocity.z = 0.;
        }
        if m.delta.y != pre_vel.y {
            self.velocity.y = 0.;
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
                if horiz_collided
                    && (spider || crate::physics::is_on_ladder(world, self.state.position))
                {
                    self.velocity.y = 0.25;
                }
                self.velocity.y = (self.velocity.y - 0.08) * 0.98;
                // Jump over 1-block obstacles when actively moving horizontally.
                if !self.path_controlled
                    && !dying
                    && (was_grounded || self.grounded)
                    && horiz_collided
                    && pre_vel.x.hypot(pre_vel.z) > 0.02
                    && self.velocity.y <= 0.
                {
                    self.velocity.y = 0.42;
                }
                let movement_scale = self.push.drag(movement_scale, self.grounded);
                self.velocity.x *= f64::from(movement_scale);
                self.velocity.z *= f64::from(movement_scale);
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
        self.original = t.as_compound().unwrap().clone();
        // Java's projectile codecs drop the shooter, and entity handles do not
        // outlive a load (SAVE-44).
        self.original.remove("BtaRustOwner");
        self.state.body_yaw = if self.no_ai() { 0. } else { self.state.yaw };
        self.state.head_yaw = self.state.yaw;
        self.state.hurt_ticks = t.get_short("HurtTime").unwrap_or_default().clamp(0, 255) as u8;
        self.state.death_time = t.get_short("DeathTime").unwrap_or(0).clamp(0, 20) as f32;
        self.state.skin_variant = t.get_byte("SkinVariant").unwrap_or_default() as u8;
        // Entity.readAdditionalSaveData: absent shorts read as zero.
        self.fire = i32::from(t.get_short("Fire").unwrap_or(0));
        self.air = i32::from(t.get_short("Air").unwrap_or(0));
        self.fall_distance = t.get_float("FallDistance").unwrap_or(0.);
    }
    /// `Entity.addAdditionalSaveData`'s living fields.
    fn write_living(&self, t: &mut Compound) {
        t.insert("Fire".into(), Tag::Short(self.fire as i16));
        t.insert("Air".into(), Tag::Short(self.air as i16));
        t.insert("FallDistance".into(), Tag::Float(self.fall_distance));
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
        self.write_living(&mut fields);
        Tag::Compound(fields)
    }
}
impl Entity {
    fn bounds(&self) -> Aabb {
        let p = self.state.position;
        let (radius, height) = match self.state.kind {
            EntityKind::Dropped(_) => (0.125, 0.25),
            EntityKind::Passive(k) => {
                let props = MobSpecies::from(k).properties();
                (f64::from(props.width) * 0.5, f64::from(props.height))
            }
        };
        let bottom = if matches!(self.state.kind, EntityKind::Dropped(_)) {
            p.y - 0.125
        } else {
            p.y
        };
        Aabb {
            min_x: p.x - radius,
            max_x: p.x + radius,
            min_y: bottom,
            max_y: bottom + height,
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
                let item = save_state::write_stack(s);
                t.insert("Item".into(), Tag::Compound(item));
                t.insert("Health".into(), Tag::Short(i16::from(self.drop_health)));
                t.insert("Fire".into(), Tag::Short(self.fire as i16));
                t.insert("Age".into(), Tag::Short(self.age.min(32767) as i16));
                t.insert("Lifetime".into(), Tag::Int(self.lifetime));
                "item"
            }
        };
        t.insert("id".into(), Tag::String(format!("minecraft:{key}")));
        t.entry("Health".into()).or_insert(Tag::Short(10));
        t.insert("HurtTime".into(), Tag::Short(i16::from(state.hurt_ticks)));
        if matches!(state.kind, EntityKind::Passive(_)) {
            self.write_living(&mut t);
        } else {
            t.entry("Air".into()).or_insert(Tag::Short(300));
        }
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
        if !save_state::in_world(pos) {
            return false;
        }
        let velocity = save_state::motion(t);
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
            e.state.charged = kind == HostileKind::Creeper && t.get_byte("powered") == Some(1);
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
        if matches!(kind, EntityKind::Dropped(_)) {
            // EntityItem restores the low byte and restarts the base tick clock.
            e.drop_health = t.get_short("Health").unwrap_or(0) as u8;
        }
        e.pickup_delay = 0;
        e.lifetime = t.get_int("Lifetime").unwrap_or(12000);
        e.restore(t);
        true
    }
    /// Every save record by chunk, leaving out one passive mob.
    pub(crate) fn records(&self, skip: Option<u64>) -> BTreeMap<ChunkPos, Vec<Tag>> {
        let mut map = BTreeMap::<_, Vec<_>>::new();
        for e in self.list.iter().filter(|e| Some(e.state.id) != skip) {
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

pub(crate) fn block_drop_motion(center: DVec3, rng: &mut JavaRandom) -> (DVec3, DVec3) {
    // World.dropItem(TilePosc, ItemStack) and EntityItem's initial throw.
    let pos = center
        + DVec3::new(
            (rng.next_double() - 0.5) * 0.7,
            rng.next_double() * 0.175,
            (rng.next_double() - 0.5) * 0.7,
        );
    (pos, item_throw_velocity(rng))
}

pub(crate) fn item_throw_velocity(rng: &mut JavaRandom) -> DVec3 {
    let mut scatter = || f64::from((rng.next_double() * 0.2 - 0.1) as f32);
    DVec3::new(scatter(), 0.2, scatter())
}

pub(crate) fn generated_drop(stack: ItemStack, center: DVec3, rng: &mut JavaRandom) -> Tag {
    let (pos, velocity) = block_drop_motion(center, rng);
    Entity::new(0, EntityKind::Dropped(stack), pos, velocity).save()
}

/// Record passive residents as part of the population transaction. Preparing a
/// chunk off-thread and reloading it later both take the same entity NBT path.
pub(crate) fn populate_animals(c: &mut crate::ChunkData, seed: i64) {
    let spawned = populate_animals_from(
        c.x_pos,
        c.z_pos,
        |x, z| c.height_at(x, z),
        |x, y, z| c.get_block(x, y, z),
        |x, y, z| {
            c.sections[y / 16]
                .as_ref()
                .map_or(15, |s| s.get_sky_light(x, y % 16, z))
        },
        seed,
    );
    c.entities.extend(spawned);
}

pub(crate) fn populate_animals_loaded(
    c: &crate::world::Loaded,
    seed: i64,
) -> Vec<bta_core::nbt::NbtTag> {
    populate_animals_from(
        c.x_pos(),
        c.z_pos(),
        |x, z| c.height_at(x, z),
        |x, y, z| c.get_block(x, y, z),
        |x, y, z| {
            c.section(y / 16)
                .map_or(15, |s| s.get_sky_light(x, y % 16, z))
        },
        seed,
    )
}

fn populate_animals_from(
    x_pos: i32,
    z_pos: i32,
    height_at: impl Fn(usize, usize) -> i16,
    get_block: impl Fn(usize, usize, usize) -> u16,
    sky_light: impl Fn(usize, usize, usize) -> u8,
    seed: i64,
) -> Vec<bta_core::nbt::NbtTag> {
    use crate::ids::*;
    let mut rng = JavaRandom::new(seed);
    if rng.next_int_bounded(10) != 0 {
        return Vec::new();
    }
    let kind = [MobKind::Pig, MobKind::Sheep, MobKind::Cow, MobKind::Chicken]
        [rng.next_int_bounded(4) as usize];
    let mut herd = Entities::default();
    let x0 = rng.next_int_bounded(16);
    let z0 = rng.next_int_bounded(16);
    for _ in 0..4 {
        let x = (x0 + rng.next_int_bounded(5) - rng.next_int_bounded(5)).clamp(0, 15) as usize;
        let z = (z0 + rng.next_int_bounded(5) - rng.next_int_bounded(5)).clamp(0, 15) as usize;
        let y = height_at(x, z).max(0) as usize;
        if !(1..255).contains(&y)
            || !matches!(get_block(x, y - 1, z), GRASS | 201 | GRASS_SCORCHED)
            || sky_light(x, y, z) < 9
            || !matches!(
                get_block(x, y, z),
                AIR | TALLGRASS | TALLGRASS_FERN | 330..=335
            )
            || get_block(x, y + 1, z) != AIR
        {
            continue;
        }
        let p = DVec3::new(
            f64::from(x_pos) * 16. + x as f64 + 0.5,
            y as f64,
            f64::from(z_pos) * 16. + z as f64 + 0.5,
        );
        if herd.render_states().all(|e| e.position != p) {
            herd.spawn(EntityKind::Passive(kind), p, DVec3::ZERO);
        }
    }
    herd.list.iter().map(|e| e.save()).collect()
}

impl Entities {
    pub(crate) fn mob_tag(&self, id: u64) -> Option<Tag> {
        if let Some(e) = self
            .list
            .iter()
            .find(|e| e.state.id == id && matches!(e.state.kind, EntityKind::Passive(_)))
        {
            return Some(e.save());
        }
        if let Some(e) = self.hostiles.iter().find(|e| e.state.id == id) {
            return Some(e.save());
        }
        self.extra
            .iter()
            .find(|e| e.state.id == id && matches!(e.state.kind, WorldEntityKind::Mob(_)))
            .map(Entity::save_extra)
    }

    // Keep the live handle, mount relationships and AI state.
    pub(crate) fn edit_mob(&mut self, id: u64, t: &Tag) -> bool {
        let Some(pos) = save_state::vector(t, "Pos").filter(|p| save_state::in_world(*p)) else {
            return false;
        };
        let motion = save_state::motion(t);
        if save_state::vector(t, "Motion") != Some(motion)
            || !matches!(t.get_list("Rotation"),Some([Tag::Float(y),Tag::Float(p)]) if y.is_finite() && p.is_finite())
        {
            return false;
        }
        fn update<K: Copy>(e: &mut Entity<K>, t: &Tag, pos: DVec3, motion: DVec3) {
            e.state.position = pos;
            e.velocity = motion;
            e.restore(t);
        }
        if let Some(e) = self.list.iter_mut().find(|e| e.state.id == id) {
            update(e, t, pos, motion);
        } else if let Some(e) = self.hostiles.iter_mut().find(|e| e.state.id == id) {
            update(e, t, pos, motion);
            e.state.charged =
                e.state.kind == HostileKind::Creeper && t.get_byte("powered") == Some(1);
        } else if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) {
            update(e, t, pos, motion);
        } else {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod motion_tests {
    use super::*;
    #[test]
    fn mob_pose_heading_and_step_motion() {
        {
            let mut mobs = Entities::default();
            let p = DVec3::new(5.5, 7., 5.5);
            let mut saved = Entity::new(1, EntityKind::Passive(MobKind::Sheep), p, DVec3::ZERO);
            saved.state.yaw = 180.;
            saved.original.insert("noAI".into(), Tag::Byte(1));
            assert!(mobs.load(&saved.save()));
            let mut world = World::new(12345, crate::WorldType::Flat);
            world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
            mobs.tick(
                &world,
                p - DVec3::Y,
                &mut Inventory::default(),
                &RegistryBundle::default(),
            );
            let sheep = mobs.render_states().next().unwrap();
            assert_eq!(sheep.position, p);
            assert_eq!(sheep.body_yaw, 0.);
            assert_eq!(sheep.head_yaw, 180.);
        }
        {
            let mut world = World::new(12345, crate::WorldType::Flat);
            world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
            let node = crate::BlockPos { x: 8, y: 7, z: 14 };
            let start = crate::pathfinding::waypoint(node, MobSpecies::Sheep) - DVec3::Z * 9.;
            let mut sheep = Entity::new(1, EntityKind::Passive(MobKind::Sheep), start, DVec3::ZERO);
            sheep.grounded = true;
            sheep.rng = JavaRandom::new(1);
            sheep.ground_path.push_back(node);
            let player_behind = crate::Player::new(start - DVec3::Z * 2.);
            // A nearby player is not a look target while following a normal path.
            for _ in 0..16 {
                sheep.passive_ai(&world, MobKind::Sheep, &player_behind, None, 0);
                sheep.advance(&world, sheep.bounds(), None, false);
                assert_eq!(sheep.state.head_yaw, sheep.state.yaw);
                assert!(
                    sheep.state.yaw.abs() < 1.,
                    "{:?} {:?}",
                    sheep.state,
                    sheep.ground_path
                );
            }
            assert!(sheep.state.position.z > start.z + 2.);
            assert!(sheep.state.body_yaw.abs() < 1.);
            assert!(sheep.state.head_yaw.abs() < 1.);
            sheep.wander = 2;
            sheep.ground_path.clear();
            sheep.passive_ai(&world, MobKind::Sheep, &player_behind, None, 0);
            sheep.advance(&world, sheep.bounds(), None, false);
            assert_eq!(sheep.state.head_yaw.abs(), 10.);
            assert!(sheep.state.head_pitch < 0.);
        }
        {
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
                entities.list[0].set_path(&world, DVec3::new(5.5, 8., 12.5), 16, species.into());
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
    }

    #[test]
    fn mob_ice_and_water_entry_physics() {
        {
            let mut world = World::new(12345, crate::WorldType::Flat);
            world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
            let pos = DVec3::new(5.5, 7., 5.5);
            let ground = crate::BlockPos::from_coords([5.5, 6., 5.5]);
            world.set_block(ground, crate::ids::STONE, 0);
            world.difficulty = 2;
            // Pinned Mob.moveEntityWithHeading, from horizontal rest on stone.
            // Integer X aligns the pursuit path with +Z for all 20 ticks.
            use MobSpecies::*;
            for (species, first, distance) in [
                (Zombie, 0.049000009894, 2.028790993141),
                (Skeleton, 0.068600013852, 2.840307390397),
                (Creeper, 0.068600013852, 2.840307390397),
            ] {
                let pos = DVec3::new(6., 7., 5.);
                let mut mobs = Entities::default();
                mobs.spawn_extended(WorldEntityKind::Mob(species), pos, -DVec3::Y * 0.0784);
                mobs.hostiles[0].grounded = true;
                mobs.hostiles[0].state.yaw = 0.;
                let mut player = crate::Player::new(pos + DVec3::Z * 9.);
                for tick in 1..=20 {
                    mobs.update_hostiles(&world, &mut player, tick, 0);
                    let e = &mut mobs.hostiles[0];
                    e.advance(&world, e.bounds(), None, false);
                    if tick == 1 || tick == 20 {
                        let expected = if tick == 1 { first } else { distance };
                        assert!(
                            (e.state.position.z - pos.z - expected).abs() < 1e-9,
                            "{species:?}"
                        );
                    }
                }
            }
            for (species, target, ground_step, air_step) in [
                (ArmoredZombie, false, 0.049000009894, 0.009800000116),
                (Giant, false, 0.049000009894, 0.009800000116),
                (Snowman, false, 0.049000009894, 0.009800000116),
                (ZombiePigman, false, 0.049000009894, 0.009800000116),
                (ZombiePigman, true, 0.093100011349, 0.018619999290),
                (Spider, true, 0.078400015831, 0.015680000186),
                (Scorpion, true, 0.078400015831, 0.015680000186),
            ] {
                for (grounded, step) in [(true, ground_step), (false, air_step)] {
                    let a = hostile_acceleration(&world, pos, grounded, species, target);
                    assert!((a - step).abs() < 1e-9, "{species:?} grounded={grounded}");
                }
            }
            let stone = mob_acceleration(&world, pos, true, 0.065);
            let stone_drag = mob_movement_scale(&world, pos, true);
            world.set_block(ground, crate::ids::ICE, 0);
            let ice = mob_acceleration(&world, pos, true, 0.065);
            let ice_drag = mob_movement_scale(&world, pos, true);
            assert!((ice / stone - (0.6_f64 / 0.98).powi(3)).abs() < 1e-6);
            assert!(ice_drag > stone_drag);
            assert!(ice / f64::from(1. - ice_drag) < stone / f64::from(1. - stone_drag));
        }
        {
            use crate::{BlockPos, Sim, ids::FLUID_WATER_STILL, sim::ParticleKind};
            let mut world = World::new(12345, crate::WorldType::Flat);
            for x in -2..=2 {
                for z in -2..=2 {
                    world.ensure_chunk(ChunkPos { x, z }).unwrap();
                }
            }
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
}
