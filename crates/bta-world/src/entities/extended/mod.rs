use super::*;
use crate::{BlockPos, physics};
mod mobs;
mod nbt;
mod projectiles;
mod species;
mod wolves;
pub use species::{MobProperties, MobSpecies, WorldEntityKind};
pub(crate) use wolves::{local_owner, owned_wolf, tamed_wolf};
#[derive(Default)]
struct TickEffects {
    blasts: Vec<(DVec3, f32, bool)>,
    hits: Vec<(u64, MobSpecies, i32, DVec3, bool)>,
    attackers: Vec<(u64, MobSpecies)>,
    hatch: Vec<DVec3>,
    drops: Vec<(crate::ItemStack, DVec3)>,
}
#[derive(Clone, Debug)]
pub struct WorldEntity {
    pub pose: EntityRenderState<WorldEntityKind>,
    pub velocity: DVec3,
    pub health: Option<i32>,
    /// Current combat target, if the mob has selected a loaded actor.
    pub target: Option<u64>,
    pub fuse: Option<i16>,
    /// Native mob, vehicle, or projectile-specific fields (wool color, cart type, etc.).
    pub data: Compound,
}
fn pose<K>(s: &EntityRenderState<K>, kind: WorldEntityKind) -> EntityRenderState<WorldEntityKind> {
    EntityRenderState {
        id: s.id,
        kind,
        position: s.position,
        yaw: s.yaw,
        age_ticks: s.age_ticks,
        limb_swing: s.limb_swing,
        limb_swing_amount: s.limb_swing_amount,
        body_yaw: s.body_yaw,
        head_yaw: s.head_yaw,
        head_pitch: s.head_pitch,
        hurt_ticks: s.hurt_ticks,
        death_time: s.death_time,
        render_radius: s.render_radius,
        skin_variant: s.skin_variant,
        chicken_flap: s.chicken_flap,
    }
}
impl<K> Entity<K> {
    fn inspect(&self, kind: WorldEntityKind) -> WorldEntity {
        WorldEntity {
            pose: pose(&self.state, kind),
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
                e.inspect(match e.state.kind {
                    EntityKind::Passive(k) => WorldEntityKind::Mob(k.into()),
                    EntityKind::Dropped(s) => WorldEntityKind::Dropped(s),
                })
            })
            .chain(
                self.hostiles
                    .iter()
                    .map(|e| e.inspect(WorldEntityKind::Mob(e.state.kind.into()))),
            )
            .chain(self.extra.iter().map(|e| e.inspect(e.state.kind)))
    }
    pub fn interpolated_extras(&self, partial: f32) -> impl Iterator<Item = WorldEntity> + '_ {
        self.extra.iter().map(move |e| {
            let mut actor = e.inspect(e.state.kind);
            use WorldEntityKind::*;
            let view_scale = match e.state.kind {
                FishingBobber | Arrow | FlamingArrow | GoldenArrow | PurpleArrow | Snowball
                | Egg | Pebble | Cannonball | Fireball => 4.,
                _ => 1.,
            };
            actor.pose = e.sample_with_radius(partial, e.ext_bounds(), view_scale);
            if e.state.kind == Painting {
                actor.pose.render_radius = 16.;
            }
            actor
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
    pub(crate) fn tick_extra(
        &mut self,
        world: &mut World,
        player: &mut crate::Player,
        sky_darkness: u8,
    ) -> Vec<(DVec3, f32, bool)> {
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
        self.extra.retain_mut(|e| {
            use WorldEntityKind::*;
            let p = e.state.position;
            if !world.has_chunk(crate::sim::column(p)) {
                return true;
            }
            let kind = e.state.kind;
            match kind {
                Mob(_) if e.dying() || e.no_ai() => return true,
                PrimedTnt => {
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
                            effects
                                .blasts
                                .push((e.state.position + DVec3::Y * 0.5, 4., false));
                            return false;
                        }
                        *n -= 1;
                    }
                }
                Arrow | FlamingArrow | GoldenArrow | PurpleArrow | Snowball | Egg | Pebble
                | Cannonball | Fireball => {
                    return projectiles::tick_projectile(e, world, player, &targets, &mut effects);
                }
                FallingBlock => {
                    if !tick_falling_block(e, world, &mut effects) {
                        return false;
                    }
                }
                FishingBobber => {
                    let q = BlockPos::from_coords(p.to_array());
                    if e.original.get("BtaRustOwner") == Some(&Tag::Long(0))
                        && (player.dead || player.position.distance_squared(p) > 1024.)
                    {
                        return false;
                    }
                    let wet = matches!(
                        world.block(q),
                        crate::ids::FLUID_WATER_STILL | crate::ids::FLUID_WATER_FLOWING
                    );
                    let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.);
                    e.state.position += m.delta;
                    e.grounded = m.grounded;
                    let catch = e
                        .original
                        .entry("Catchable".into())
                        .or_insert(Tag::Short(0));
                    if let Tag::Short(n) = catch
                        && wet
                    {
                        if *n > 0 {
                            *n -= 1;
                        } else if e.rng.next_int_bounded(
                            if world.block(q.offset(crate::Direction::Up)) == 324 {
                                400
                            } else {
                                500
                            },
                        ) == 0
                        {
                            *n = 10 + e.rng.next_int_bounded(30) as i16;
                            e.velocity.y -= 0.2;
                        }
                        if *n > 0 {
                            e.velocity.y -= f64::from(
                                e.rng.next_float() * e.rng.next_float() * e.rng.next_float(),
                            ) * 0.2;
                        }
                    }
                    e.velocity.y += if wet { 0.04 } else { -0.04 };
                    if wet {
                        e.velocity.y *= 0.8;
                    }
                    e.velocity *= if wet {
                        0.92 * 0.9
                    } else if e.grounded {
                        0.5
                    } else {
                        0.92
                    };
                }
                Mob(MobSpecies::Squid) => mobs::tick_squid(e, world),
                Mob(MobSpecies::Ghast | MobSpecies::FireflyCluster | MobSpecies::Butterfly) => {
                    mobs::tick_flying_mob(e, world)
                }
                Mob(MobSpecies::Slime) => mobs::tick_slime(e, world, player, &mut effects),
                Mob(MobSpecies::Wolf) => wolves::tick_wolf(
                    e,
                    world,
                    player,
                    &targets,
                    &mut effects,
                    owner_uuid,
                    sky_darkness,
                ),
                Mob(species) => {
                    if matches!(species, MobSpecies::Deer)
                        || player.position.distance_squared(p) > 16. * 16.
                        || player.creative
                        || player.dead
                    {
                        e.wander_step(world);
                    }
                    let bounds = e.ext_bounds();
                    e.advance(world, player.position, bounds, true, false);
                }
                _ => {}
            }
            e.state.position.y >= -64.
        });
        for (id, species) in effects.attackers {
            self.alert_wolves(world, player.position, id, species, false);
        }
        for (id, k, damage, push, from_player) in effects.hits {
            if self.hurt_actor(id, k, damage, push) && from_player {
                player.score = player.score.saturating_add(k.kill_score());
            }
        }
        for p in effects.hatch {
            self.spawn(EntityKind::Passive(MobKind::Chicken), p, DVec3::ZERO);
        }
        for (stack, p) in effects.drops {
            self.spawn(EntityKind::Dropped(stack), p, DVec3::ZERO);
        }
        effects.blasts
    }
}
impl Entity<WorldEntityKind> {
    pub(super) fn ext_bounds(&self) -> Aabb {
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
