use super::*;
use crate::{BlockPos, physics};
mod deer;
pub(super) use deer::DeerBrain;
mod fishing;
mod mobs;
mod nbt;
mod projectiles;
mod species;
mod wolf_shake;
mod wolves;
pub use species::{MobProperties, MobSpecies, WorldEntityKind};
pub(super) use wolf_shake::WolfShake;
pub use wolf_shake::WolfShakePose;
pub(in crate::entities) use wolves::wolf_armor_damage;
pub(crate) use wolves::{local_owner, owned_wolf, tamed_wolf, wolf_armor_material};
#[derive(Default)]
struct TickEffects {
    shot_index: usize,
    hit_fireball: bool,
    triple_hit: bool,
    pickups: Vec<crate::ItemStack>,
    ignitions: Vec<physics::RaycastHit>,
    particles: Vec<crate::sim::ParticleEvent>,
    blasts: Vec<(DVec3, f32, Blast)>,
    hits: Vec<HitEffect>,
    sounds: Vec<EntitySound>,
    attackers: Vec<(u64, MobSpecies)>,
    hatch: Vec<DVec3>,
    drops: Vec<(crate::ItemStack, DVec3)>,
}

struct HitEffect {
    golden: Option<usize>,
    flaming: bool,
    id: u64,
    species: MobSpecies,
    hurt: Hurt,
    sound: Option<EntitySound>,
}

pub(crate) struct ExtraTickOutcome {
    pub hit_fireball: bool,
    pub triple_hit: bool,
    pub pickups: Vec<crate::ItemStack>,
    pub ignitions: Vec<physics::RaycastHit>,
    pub particles: Vec<crate::sim::ParticleEvent>,
    pub blasts: Vec<(DVec3, f32, Blast)>,
    pub player_kills: Vec<MobSpecies>,
}

#[derive(Clone, Debug)]
pub struct WorldEntity {
    pub wolf_shake: Option<WolfShakePose>,
    pub pose: EntityRenderState<WorldEntityKind>,
    pub velocity: DVec3,
    pub health: Option<i32>,
    /// Current combat target, if the mob has selected a loaded actor.
    pub target: Option<u64>,
    pub fuse: Option<i16>,
    /// Native mob, vehicle, or projectile-specific fields (wool color, cart type, etc.).
    pub data: Compound,
}

#[derive(Clone, Debug)]
pub struct WorldEntityRef<'a> {
    pub wolf_shake: Option<WolfShakePose>,
    /// `MobSlime.oSquish` to `squish` at the sampled partial tick.
    pub slime_squish: f32,
    pub pose: EntityRenderState<WorldEntityKind>,
    pub velocity: DVec3,
    pub health: Option<i32>,
    pub fuse: Option<i16>,
    pub data: &'a Compound,
}
fn pose<K>(s: &EntityRenderState<K>, kind: WorldEntityKind) -> EntityRenderState<WorldEntityKind> {
    EntityRenderState {
        id: s.id,
        kind,
        position: s.position,
        light_sample: s.light_sample,
        yaw: s.yaw,
        age_ticks: s.age_ticks,
        limb_swing: s.limb_swing,
        limb_swing_amount: s.limb_swing_amount,
        body_yaw: s.body_yaw,
        head_yaw: s.head_yaw,
        head_pitch: s.head_pitch,
        hurt_ticks: s.hurt_ticks,
        fire_size: s.fire_size,
        death_time: s.death_time,
        render_radius: s.render_radius,
        skin_variant: s.skin_variant,
        chicken_flap: s.chicken_flap,
        fade_alpha: s.fade_alpha,
        swelling: s.swelling,
        charged: s.charged,
        nocked: s.nocked,
    }
}
impl<K> Entity<K> {
    fn inspect(&self, kind: WorldEntityKind, partial: f32) -> WorldEntity {
        WorldEntity {
            pose: EntityRenderState {
                age_ticks: self.age as f32,
                ..pose(&self.state, kind)
            },
            wolf_shake: self.wolf_pose(partial),
            velocity: self.velocity,
            target: self.target,
            health: match kind {
                WorldEntityKind::Mob(k) => Some(i32::from(
                    if let Some(Tag::Short(h)) = self.original.get("Health") {
                        *h
                    } else {
                        k.properties().max_health as i16
                    },
                )),
                _ => None,
            },
            fuse: match self
                .original
                .get("Fuse")
                .or_else(|| self.original.get("Swell"))
            {
                Some(Tag::Byte(n)) => Some(i16::from(*n)),
                _ => None,
            },
            data: self.original.clone(),
        }
    }
}
impl Entities {
    /// Saved name, chat color, feet and label anchor used by MobRenderer.
    pub fn named_mobs(&self, partial: f32) -> impl Iterator<Item = (&str, u8, DVec3, f32)> + '_ {
        fn label<K: Clone>(
            e: &Entity<K>,
            mob: MobSpecies,
            height: f32,
            t: f32,
        ) -> Option<(&str, u8, DVec3, f32)> {
            let Tag::String(name) = e.original.get("Nickname")? else {
                return None;
            };
            if name.trim().is_empty() {
                return None;
            }
            let color = match e.original.get("ChatColor") {
                Some(Tag::Byte(c)) if (0..16).contains(c) => *c as u8,
                _ => 0,
            };
            let head = height * if mob == MobSpecies::Wolf { 0.8 } else { 0.85 };
            Some((name, color, e.interpolated(t).position, head + 0.8))
        }
        self.list
            .iter()
            .filter_map(move |e| {
                let EntityKind::Passive(kind) = e.state.kind else {
                    return None;
                };
                let mob = MobSpecies::from(kind);
                label(e, mob, mob.properties().height, partial)
            })
            .chain(self.hostiles.iter().filter_map(move |e| {
                let mob = MobSpecies::from(e.state.kind);
                label(e, mob, mob.properties().height, partial)
            }))
            .chain(self.extra.iter().filter_map(move |e| {
                let WorldEntityKind::Mob(mob) = e.state.kind else {
                    return None;
                };
                let b = e.ext_bounds();
                label(e, mob, (b.max_y - b.min_y) as f32, partial)
            }))
    }
    pub(crate) fn extended_entities(&self) -> impl Iterator<Item = WorldEntity> + '_ {
        self.list
            .iter()
            .map(|e| {
                let kind = match e.state.kind {
                    EntityKind::Passive(k) => WorldEntityKind::Mob(k.into()),
                    EntityKind::Dropped(s) => WorldEntityKind::Dropped(s),
                };
                e.inspect(kind, 1.)
            })
            .chain(
                self.hostiles
                    .iter()
                    .map(|e| e.inspect(WorldEntityKind::Mob(e.state.kind.into()), 1.)),
            )
            .chain(self.extra.iter().map(|e| e.inspect(e.state.kind, 1.)))
    }
    pub fn interpolated_extras(&self, partial: f32) -> impl Iterator<Item = WorldEntity> + '_ {
        self.extra.iter().map(move |e| {
            let mut actor = e.inspect(e.state.kind, partial);
            use WorldEntityKind::*;
            let view_scale = match e.state.kind {
                FishingBobber | Arrow | FlamingArrow | GoldenArrow | PurpleArrow | Snowball
                | Egg | Pebble | Cannonball | Fireball => 4.,
                _ => 1.,
            };
            actor.pose = e.sample_extended(partial, view_scale);
            if e.state.kind == Painting {
                actor.pose.render_radius = 16.;
            }
            actor
        })
    }
    /// Borrowed variant of [`Self::interpolated_extras`] that avoids cloning each
    /// entity's NBT compound on every rendered frame.
    pub fn interpolated_extras_ref<'a>(
        &'a self,
        world: &'a World,
        partial: f32,
    ) -> impl Iterator<Item = (WorldEntityRef<'a>, Option<VehiclePose>)> + 'a {
        self.extra.iter().map(move |e| {
            use WorldEntityKind::*;
            let view_scale = match e.state.kind {
                FishingBobber | Arrow | FlamingArrow | GoldenArrow | PurpleArrow | Snowball
                | Egg | Pebble | Cannonball | Fireball => 4.,
                _ => 1.,
            };
            let mut pose = e.sample_extended(partial, view_scale);
            if e.state.kind == Painting {
                pose.render_radius = 16.;
            }
            let health = match e.state.kind {
                Mob(k) => Some(i32::from(
                    if let Some(Tag::Short(h)) = e.original.get("Health") {
                        *h
                    } else {
                        k.properties().max_health as i16
                    },
                )),
                _ => None,
            };
            let fuse = match e.original.get("Fuse").or_else(|| e.original.get("Swell")) {
                Some(Tag::Byte(n)) => Some(i16::from(*n)),
                _ => None,
            };
            (
                WorldEntityRef {
                    pose,
                    wolf_shake: e.wolf_pose(partial),
                    slime_squish: e.slime_squish[0]
                        + (e.slime_squish[1] - e.slime_squish[0]) * partial,
                    velocity: e.velocity,
                    health,
                    fuse,
                    data: &e.original,
                },
                e.vehicle_pose(world, partial),
            )
        })
    }
    pub(crate) fn spawn_tnt(&mut self, pos: DVec3, fuse: i8, rng: &mut JavaRandom) {
        let a = (rng.next_double() * std::f64::consts::TAU) as f32 * std::f32::consts::PI / 180.;
        self.spawn_extended(
            WorldEntityKind::PrimedTnt,
            pos,
            DVec3::new(f64::from(-a.sin() * 0.02), 0.2, f64::from(-a.cos() * 0.02)),
        );
        self.extra
            .last_mut()
            .unwrap()
            .original
            .insert("Fuse".into(), Tag::Byte(fuse));
    }
    #[cfg(test)]
    pub(crate) fn tick_extra(
        &mut self,
        world: &mut World,
        player: &mut crate::Player,
        env: &MobEnv,
        fishing: bool,
    ) -> ExtraTickOutcome {
        let mut rng = JavaRandom::new(world.generator.seed);
        self.tick_extra_with_rng(world, player, env, fishing, &mut rng, None)
    }
    pub(crate) fn tick_extra_with_rng(
        &mut self,
        world: &mut World,
        player: &mut crate::Player,
        env: &MobEnv,
        fishing: bool,
        world_rng: &mut JavaRandom,
        mut pickup: Option<(&mut Inventory, &RegistryBundle)>,
    ) -> ExtraTickOutcome {
        let sky_darkness = env.sky_darkness;
        let fishing = fishing.then_some(env);
        let mut effects = TickEffects::default();
        let owner_uuid = local_owner(world);
        let targets: Vec<_> =
            self.list
                .iter()
                .filter(|e| !e.dying())
                .filter_map(|e| match e.state.kind {
                    EntityKind::Passive(k) => Some((e.state.id, MobSpecies::from(k), e.bounds())),
                    _ => None,
                })
                .chain(
                    self.hostiles
                        .iter()
                        .filter(|e| !e.dying())
                        .map(|e| (e.state.id, MobSpecies::from(e.state.kind), e.bounds())),
                )
                .chain(self.extra.iter().filter(|e| !e.dying()).filter_map(
                    |e| match e.state.kind {
                        WorldEntityKind::Mob(k) => Some((e.state.id, k, e.ext_bounds())),
                        _ => None,
                    },
                ))
                .collect();
        self.deer
            .retain(|id, _| targets.iter().any(|(actor, _, _)| actor == id));
        let mut pushes = PushPass::new(self);
        let mut hooks = Vec::new();
        let mut paintings = self.painting_boxes();
        let mut painting_drops = Vec::new();
        let reach = player.bounds().expand(-1., -0.5, -1.).expand(1., 0.5, 1.);
        let mut tick = |e: &mut Entity<WorldEntityKind>, index: usize| {
            use WorldEntityKind::*;
            let p = e.state.position;
            if e.asleep || !world.has_chunk(crate::sim::column(p)) {
                return true;
            }
            let kind = e.state.kind;
            if matches!(kind, Mob(_)) {
                pushes.receive(e);
            }
            match kind {
                Painting => {
                    e.age += 1;
                    if e.age == 101 {
                        e.age = 0;
                        let bounds = e.ext_bounds();
                        if !crate::sim::painting_has_wall(
                            world,
                            p,
                            e.painting_dir(),
                            e.painting_art(),
                        ) || paintings
                            .iter()
                            .any(|(id, other)| *id != e.state.id && other.intersects(&bounds))
                        {
                            paintings.retain(|(id, _)| *id != e.state.id);
                            e.drop_painting(&mut painting_drops);
                            return false;
                        }
                    }
                }
                Mob(k) if e.no_ai() => {
                    if k == MobSpecies::Wolf {
                        wolf_shake::tick(e, world, env, &mut effects);
                    }
                    if k == MobSpecies::Slime {
                        e.tick_squish(None);
                    }
                    return true;
                }
                // Mob.isMovementBlocked: the dead skip updateAI and still move. These
                // species' own ticks do the same.
                Mob(k)
                    if e.dying()
                        && !matches!(
                            k,
                            MobSpecies::Slime
                                | MobSpecies::Squid
                                | MobSpecies::Ghast
                                | MobSpecies::Butterfly
                                | MobSpecies::FireflyCluster
                        ) =>
                {
                    e.advance(world, e.ext_bounds(), true, false);
                }
                PrimedTnt => {
                    // EntityPrimedTNT.tick calls checkOnWater twice at the same pose.
                    let (wet, current) =
                        crate::player::liquid::water_contact(world, e.ext_bounds(), true);
                    if wet {
                        e.fall_distance = 0.;
                        e.fire = 0;
                        e.velocity += current;
                        e.velocity += current;
                    }
                    e.velocity.y -= 0.04;
                    let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.);
                    e.state.position += m.delta;
                    e.grounded = m.grounded;
                    e.velocity *= 0.98;
                    if e.grounded {
                        e.velocity *= DVec3::new(0.7, -0.5, 0.7);
                    }
                    let fuse = e.original.entry("Fuse".into()).or_insert(Tag::Byte(80));
                    if let Tag::Byte(n) = fuse {
                        if *n <= 0 {
                            effects.blasts.push((
                                e.state.position + DVec3::Y * 0.5,
                                4.,
                                Blast {
                                    source: BlastSource::World,
                                    flaming: false,
                                },
                            ));
                            return false;
                        }
                        *n -= 1;
                    }
                }
                Arrow | FlamingArrow | GoldenArrow | PurpleArrow | Snowball | Egg | Pebble
                | Cannonball | Fireball => {
                    if !player.dead
                        && let Some((inv, reg)) = &mut pickup
                        && e.recover_arrow(reach, inv, reg, &mut effects)
                    {
                        return false;
                    }
                    effects.shot_index = index;
                    return projectiles::tick_projectile(e, world, player, &targets, &mut effects);
                }
                FallingBlock => {
                    if !tick_falling_block(e, world, &mut effects) {
                        return false;
                    }
                }
                FishingBobber => {
                    if !fishing::tick(
                        e,
                        world,
                        player,
                        fishing,
                        &targets,
                        &mut hooks,
                        &mut effects,
                    ) {
                        return false;
                    }
                }
                Mob(MobSpecies::Squid) => mobs::tick_squid(e, world),
                Mob(MobSpecies::Ghast | MobSpecies::FireflyCluster | MobSpecies::Butterfly) => {
                    mobs::tick_flying_mob(e, world, player.position)
                }
                Mob(MobSpecies::Slime) => {
                    mobs::tick_slime(e, world, player, &mut effects, world_rng)
                }
                Mob(MobSpecies::Wolf) => wolves::tick_wolf(
                    e,
                    world,
                    player,
                    &targets,
                    &mut effects,
                    owner_uuid,
                    sky_darkness,
                    &mut self.list,
                    world_rng,
                ),
                Mob(MobSpecies::Deer) => {
                    deer::tick(e, world, player, &targets, &mut self.deer, sky_darkness);
                }
                Mob(species) => {
                    if (e.target.is_none() && player.position.distance_squared(p) > 16. * 16.)
                        || player.creative()
                        || player.dead
                    {
                        e.wander_step(world, species);
                    }
                    let bounds = e.ext_bounds();
                    e.advance(world, bounds, true, false);
                }
                _ => {}
            }
            if let Mob(k) = kind
                && !matches!(k, MobSpecies::FireflyCluster | MobSpecies::Butterfly)
            {
                if k == MobSpecies::Wolf {
                    let held = pickup
                        .as_ref()
                        .and_then(|(inv, _)| inv.held())
                        .map(|s| s.id);
                    if !e.dying() {
                        e.update_interest(held);
                    }
                    wolf_shake::tick(e, world, env, &mut effects);
                }
                let b = e.ext_bounds();
                pushes.moved(e, b);
                if k != MobSpecies::Wolf
                    || !wolves::owned_wolf(&e.original, owner_uuid)
                    || e.original.get("Sitting") == Some(&Tag::Byte(1))
                {
                    e.push_player(player, b);
                }
            }
            // `entity_move_effects` covers the mobs that move through `advance`.
            if matches!(kind, Mob(MobSpecies::Squid | MobSpecies::Ghast)) {
                e.block_effects(world, e.ext_bounds(), e.was_in_water == Some(true));
            }
            matches!(kind, Mob(_)) || e.state.position.y >= -64.
        };
        // Use the post-retain index for accepted golden hits, without a second search.
        let mut retained = 0;
        self.extra.retain_mut(|e| {
            let keep = tick(e, retained);
            retained += usize::from(keep);
            keep
        });
        pushes.finish(self);
        self.apply_hooks(hooks, player.position);
        self.spawn_painting_drops(painting_drops);
        self.sounds.extend(effects.sounds);
        for (id, species) in effects.attackers {
            self.alert_wolves(world, player.position, id, species, false);
        }
        let mut player_kills = Vec::new();
        for hit in effects.hits {
            let by_player = hit.hurt.attacker == Attacker::Player;
            if let Some(killed) =
                self.projectile_outcome(hit.id, hit.species, hit.hurt, hit.flaming)
            {
                if let Some(index) = hit.golden {
                    let arrow = &mut self.extra[index];
                    arrow.projectile_hits = arrow.projectile_hits.saturating_add(1);
                    effects.triple_hit |= arrow.projectile_hits >= 3;
                }
                self.sounds.extend(hit.sound);
                if killed && by_player {
                    player_kills.push(hit.species);
                }
            }
        }
        for p in effects.hatch {
            self.spawn(EntityKind::Passive(MobKind::Chicken), p, DVec3::ZERO);
        }
        for (stack, p) in effects.drops {
            self.spawn(EntityKind::Dropped(stack), p, DVec3::ZERO);
            if stack.id == crate::ids::AMMO_PEBBLE {
                let drop = self.list.last_mut().unwrap();
                let mut spread = || f64::from((drop.rng.next_double() * 0.2 - 0.1) as f32);
                drop.velocity = DVec3::new(spread(), 0.2, spread());
                drop.pickup_delay = 0;
            }
        }
        ExtraTickOutcome {
            pickups: effects.pickups,
            ignitions: effects.ignitions,
            hit_fireball: effects.hit_fireball,
            triple_hit: effects.triple_hit,
            particles: effects.particles,
            blasts: effects.blasts,
            player_kills,
        }
    }

    pub(crate) fn break_painting(&mut self, id: u64, drops: bool) {
        let Some(index) = self.extra.iter().position(|entity| {
            entity.state.id == id && entity.state.kind == WorldEntityKind::Painting
        }) else {
            return;
        };
        let mut painting = self.extra.swap_remove(index);
        self.sounds.push(EntitySound {
            position: painting.state.position,
            key: "step.wood",
            volume: 1.0,
            pitch: 0.8,
        });
        if drops {
            let mut items = Vec::new();
            painting.drop_painting(&mut items);
            self.spawn_painting_drops(items);
        }
    }

    fn spawn_painting_drops(&mut self, drops: Vec<(ItemStack, DVec3, DVec3)>) {
        for (stack, position, velocity) in drops {
            self.spawn(EntityKind::Dropped(stack), position, velocity);
            self.list.last_mut().unwrap().pickup_delay = 0;
        }
    }
}
impl Entity<WorldEntityKind> {
    fn painting_art(&self) -> &'static crate::art::ArtType {
        crate::art::by_key(match self.original.get("Motive") {
            Some(Tag::String(motive)) => motive,
            _ => "Kebab",
        })
    }

    fn painting_dir(&self) -> u8 {
        match self.original.get("Dir") {
            Some(Tag::Byte(dir @ 0..=3)) => *dir as u8,
            _ => (self.state.yaw / 90.0).round().rem_euclid(4.0) as u8,
        }
    }

    fn drop_painting(&mut self, out: &mut Vec<(ItemStack, DVec3, DVec3)>) {
        let position = self.state.position + crate::sim::painting_normal(self.painting_dir()) / 4.0;
        for stack in [
            Some(ItemStack::new(crate::art::PAINTING_ITEM, 1)),
            crate::sim::painting_border(&self.original),
        ]
        .into_iter()
        .flatten()
        {
            let velocity = DVec3::new(
                (self.rng.next_double() * 0.2 - 0.1) as f32 as f64,
                0.2,
                (self.rng.next_double() * 0.2 - 0.1) as f32 as f64,
            );
            out.push((stack, position, velocity));
        }
    }

    fn sample_extended(&self, partial: f32, view_scale: f32) -> EntityRenderState<WorldEntityKind> {
        let mob = match self.state.kind {
            WorldEntityKind::Mob(k) => Some(k),
            _ => None,
        };
        self.sample_with_radius(partial, self.ext_bounds(), view_scale, mob)
    }

    pub(super) fn ext_bounds(&self) -> Aabb {
        if self.state.kind == WorldEntityKind::Painting {
            return crate::sim::painting_box(
                self.state.position,
                self.painting_dir(),
                self.painting_art(),
            );
        }
        let (w, h) = match self.state.kind {
            WorldEntityKind::Mob(MobSpecies::Slime) if self.original.contains_key("Size") => {
                let size = match self.original.get("Size") {
                    Some(Tag::Int(n)) => n.saturating_add(1).clamp(1, 4),
                    _ => 1,
                } as f32
                    * 0.5;
                (size, size)
            }
            WorldEntityKind::Mob(MobSpecies::FireflyCluster) => {
                let n = match self.original.get("ClusterSize") {
                    Some(Tag::Int(n)) => (*n).clamp(0, 6),
                    _ => 2,
                } as f32;
                (0.1 + n, 0.1 + n * 0.6)
            }
            WorldEntityKind::Mob(k) => {
                let a = k.properties();
                (a.width, a.height)
            }
            WorldEntityKind::PrimedTnt | WorldEntityKind::FallingBlock => (0.98, 0.98),
            WorldEntityKind::Fireball => (1., 1.),
            WorldEntityKind::Boat => (1.5, 0.6),
            WorldEntityKind::Minecart => (0.98, 0.7),
            _ => (0.25, 0.25),
        };
        let p = self.state.position;
        let r = f64::from(w) / 2.;
        let y = if matches!(
            self.state.kind,
            WorldEntityKind::PrimedTnt
                | WorldEntityKind::FallingBlock
                | WorldEntityKind::Boat
                | WorldEntityKind::Minecart
        ) {
            p.y - f64::from(h) / 2.
        } else {
            p.y
        };
        Aabb {
            min_x: p.x - r,
            max_x: p.x + r,
            min_y: y,
            max_y: y + f64::from(h),
            min_z: p.z - r,
            max_z: p.z + r,
        }
    }
}

/// `EntityFallingBlock.tick`. Returns false once the entity is removed.
fn tick_falling_block(
    e: &mut Entity<WorldEntityKind>,
    world: &mut World,
    effects: &mut TickEffects,
) -> bool {
    use crate::ids::AIR;
    let id = match e.original.get("Tile") {
        Some(Tag::Short(id)) => *id as u16 & 0x3fff,
        _ => 0,
    };
    if id == 0 {
        return false;
    }
    let meta = match e.original.get("TileData") {
        Some(Tag::Short(m)) => *m as u8,
        _ => 0,
    };
    let mut fall_time = match e.original.get("BtaRustFallTime") {
        Some(Tag::Int(n)) => *n,
        _ => 0,
    };
    if e.velocity.y <= 0. {
        fall_time += 1;
    }
    e.velocity.y -= 0.04;
    let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.);
    e.state.position += m.delta;
    e.grounded = m.grounded;
    if m.delta.x != e.velocity.x {
        e.velocity.x = 0.;
    }
    if m.delta.y != e.velocity.y {
        e.velocity.y = 0.;
    }
    if m.delta.z != e.velocity.z {
        e.velocity.z = 0.;
    }
    e.velocity *= 0.98;
    let p = e.state.position;
    // tilePosApprox: MathHelper.round(x - 0.5), floor(y), round(z - 0.5).
    let round = |v: f64| {
        let t = v as i32;
        if v <= f64::from(t) + 0.5 { t } else { t + 1 }
    };
    let pos = BlockPos {
        x: round(p.x - 0.5),
        y: p.y.floor() as i32,
        z: round(p.z - 0.5),
    };
    let mut removed = e.original.get("hasRemovedBlock") != Some(&Tag::Byte(0));
    if world.block(pos) == id && !removed {
        world.set_block(pos, AIR, 0);
        removed = true;
        e.original.insert("hasRemovedBlock".into(), Tag::Byte(1));
    }
    if e.grounded {
        let below = world.block(pos.offset(crate::Direction::Down));
        let own = f64::from(world.blocks.friction(id));
        let friction = if below != AIR {
            own * f64::from(world.blocks.friction(below)) * 0.91
        } else {
            own * 0.98
        };
        e.velocity.x *= friction;
        e.velocity.z *= friction;
        e.velocity.y *= -0.5;
    }
    e.original
        .insert("BtaRustFallTime".into(), Tag::Int(fall_time));
    let in_wall = (0..8).any(|i| {
        let w = 0.98 * 0.45;
        let dx = if i & 1 == 0 { -w } else { w };
        let dy = if i & 2 == 0 { -0.05 } else { 0.05 };
        let dz = if i & 4 == 0 { -w } else { w };
        let q = BlockPos::from_coords([p.x + dx, p.y + dy, p.z + dz]);
        world.blocks.is_opaque(world.block(q))
    });
    if !in_wall {
        if e.velocity.x.hypot(e.velocity.z) >= 0.0625 {
            return true;
        }
        if !e.grounded {
            if fall_time > 600 {
                if removed {
                    effects.drops.push((falling_drop(id), p));
                }
                return false;
            }
            return true;
        }
    }
    if removed {
        let below = world.block(pos.offset(crate::Direction::Down));
        let place = (0..256).contains(&pos.y)
            && world.blocks.is_replaceable(world.block(pos))
            && !world.blocks.is_replaceable(below)
            && world.set_block(pos, id, meta);
        if !place {
            effects.drops.push((falling_drop(id), p));
        } else if let Some(tile) = e.original.get("TileEntity") {
            world.restore_tile(pos, tile.clone());
        }
    }
    false
}

/// `getBreakResult(SILK_TOUCH)` for the carried falling blocks.
fn falling_drop(id: u16) -> crate::ItemStack {
    crate::ItemStack::new(id, 1)
}
