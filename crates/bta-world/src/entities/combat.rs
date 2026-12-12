use super::*;
use crate::{BlockPos, Player, pathfinding, physics};

fn grow_bounds(bounds: Aabb, radius: f64) -> Aabb {
    Aabb {
        min_x: bounds.min_x - radius,
        min_y: bounds.min_y - radius,
        min_z: bounds.min_z - radius,
        max_x: bounds.max_x + radius,
        max_y: bounds.max_y + radius,
        max_z: bounds.max_z + radius,
    }
}

fn render_offset<K>(entity: &Entity<K>, partial: f32) -> DVec3 {
    entity.previous.as_ref().map_or(DVec3::ZERO, |previous| {
        (previous.position - entity.state.position) * f64::from(1. - partial.clamp(0., 1.))
    })
}

impl Entities {
    pub(crate) fn target_entity(
        &self,
        eye: DVec3,
        look: DVec3,
        reach: f64,
        held: Option<u16>,
        mount: Option<u64>,
        partial: f32,
    ) -> Option<(u64, WorldEntityKind, Aabb)> {
        use WorldEntityKind::*;

        let passive = self.list.iter().filter_map(|e| {
            if let EntityKind::Passive(k) = e.state.kind {
                if Some(e.state.id) == mount && k == MobKind::Pig {
                    let hp = match e.original.get("Health") {
                        Some(Tag::Short(hp)) => i32::from(*hp),
                        _ => MobSpecies::Pig.properties().max_health,
                    };
                    let feeds = matches!(
                        held,
                        Some(crate::ids::MUSHROOM_BROWN | crate::ids::MUSHROOM_RED)
                    );
                    if !feeds || hp >= MobSpecies::Pig.properties().max_health {
                        return None;
                    }
                }
                Some((
                    e.state.id,
                    Mob(k.into()),
                    e.bounds(),
                    render_offset(e, partial),
                ))
            } else {
                None
            }
        });
        let hostiles = self.hostiles.iter().map(|e| {
            (
                e.state.id,
                Mob(e.state.kind.into()),
                e.bounds(),
                render_offset(e, partial),
            )
        });
        let extra = self.extra.iter().filter_map(|e| {
            let kind = e.state.kind;
            let bounds = match kind {
                Mob(MobSpecies::Butterfly) if !matches!(held, Some(16518 | 16519 | 16553)) => {
                    return None;
                }
                Mob(MobSpecies::FireflyCluster) if !matches!(held, Some(16519 | 16553)) => {
                    return None;
                }
                Mob(_) | PrimedTnt | Boat | Minecart | Painting => e.ext_bounds(),
                Fireball => {
                    let p = e.state.position;
                    Aabb {
                        min_x: p.x - 0.5,
                        min_y: p.y,
                        min_z: p.z - 0.5,
                        max_x: p.x + 0.5,
                        max_y: p.y + 1.,
                        max_z: p.z + 0.5,
                    }
                }
                FallingBlock => {
                    let p = e.state.position;
                    Aabb {
                        min_x: p.x - 0.5,
                        min_y: p.y - 0.5,
                        min_z: p.z - 0.5,
                        max_x: p.x + 0.5,
                        max_y: p.y + 0.5,
                        max_z: p.z + 0.5,
                    }
                }
                _ => return None,
            };
            Some((e.state.id, kind, bounds, render_offset(e, partial)))
        });
        let mut closest = None;
        let mut distance = f64::INFINITY;
        for (id, kind, bounds, offset) in passive.chain(hostiles).chain(extra) {
            let radius = if mount == Some(id) {
                0.
            } else if kind == Fireball {
                1.
            } else {
                f64::from(0.1f32)
            };
            let pick = grow_bounds(bounds, radius);
            let contains_eye = (pick.min_x..=pick.max_x).contains(&eye.x)
                && (pick.min_y..=pick.max_y).contains(&eye.y)
                && (pick.min_z..=pick.max_z).contains(&eye.z);
            let hit = if contains_eye {
                Some(0.)
            } else {
                physics::ray_box(eye, look, pick, reach).map(|h| h.0)
            };
            if let Some(hit) = hit
                && (contains_eye || hit < distance)
            {
                distance = hit;
                closest = Some((id, kind, bounds.offset(offset.x, offset.y, offset.z)));
            }
        }
        closest
    }
    pub(crate) fn is_pig(&self, id: u64) -> bool {
        self.list
            .iter()
            .any(|e| e.state.id == id && e.state.kind == EntityKind::Passive(MobKind::Pig))
    }
    /// Remove an entity and return its save record (`World.setEntityDead`
    /// before `Minecraft.usePortal` carries a mount to the other dimension).
    pub(crate) fn take_record(&mut self, id: u64) -> Option<Tag> {
        if let Some(i) = self.list.iter().position(|e| e.state.id == id) {
            return Some(self.list.remove(i).save());
        }
        if let Some(i) = self.hostiles.iter().position(|e| e.state.id == id) {
            return Some(self.hostiles.remove(i).save());
        }
        let i = self.extra.iter().position(|e| e.state.id == id)?;
        Some(self.extra.remove(i).save_extra())
    }
    /// Load one saved record at `position` (`Entity.moveTo` then
    /// `World.entityJoinedWorld`) and return its new runtime id.
    pub(crate) fn load_at(&mut self, t: &Tag, position: DVec3) -> Option<u64> {
        if !self.load(t) {
            return None;
        }
        let id = self.next;
        if let Some(e) = self.list.iter_mut().find(|e| e.state.id == id) {
            e.state.position = position;
            e.previous = None;
        } else if let Some(e) = self.hostiles.iter_mut().find(|e| e.state.id == id) {
            e.state.position = position;
            e.previous = None;
        } else if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) {
            e.state.position = position;
            e.previous = None;
        }
        Some(id)
    }
    pub(crate) fn data_mut(&mut self, id: u64) -> Option<&mut Compound> {
        if let Some(e) = self.list.iter_mut().find(|e| e.state.id == id) {
            Some(&mut e.original)
        } else if let Some(e) = self.hostiles.iter_mut().find(|e| e.state.id == id) {
            Some(&mut e.original)
        } else {
            self.extra
                .iter_mut()
                .find(|e| e.state.id == id)
                .map(|e| &mut e.original)
        }
    }
    pub(crate) fn hurt_actor(
        &mut self,
        id: u64,
        mob: MobSpecies,
        damage: i32,
        push: DVec3,
    ) -> bool {
        self.hurt_actor_result(id, mob, damage, push)
            .unwrap_or(false)
    }

    /// Returns death status for a landed hit, or `None` when damage was rejected.
    pub(crate) fn hurt_actor_result(
        &mut self,
        id: u64,
        mob: MobSpecies,
        damage: i32,
        push: DVec3,
    ) -> Option<bool> {
        fn hit<K>(
            e: &mut Entity<K>,
            mob: MobSpecies,
            damage: i32,
            push: DVec3,
            sounds: &mut Vec<EntitySound>,
        ) -> Option<bool> {
            if e.state.hurt_ticks > 0 || e.dying() {
                return None;
            }
            let hp = e
                .original
                .entry("Health".into())
                .or_insert(Tag::Short(mob.properties().max_health as i16));
            let Tag::Short(h) = hp else { return None };
            *h = h.saturating_sub(damage.min(i32::from(i16::MAX)) as i16);
            let dead = *h <= 0;
            e.state.hurt_ticks = 10;
            e.velocity += push;
            // Mob.hurt: playDeathSound, or playHurtSound when damage > 0.
            if (dead || damage > 0)
                && let Some(sound) = EntitySound::hurt(mob, dead, e.state.position, &mut e.rng)
            {
                sounds.push(sound);
            }
            Some(dead)
        }
        if mob == MobSpecies::FireflyCluster {
            return None;
        }
        let mut outcome = None;
        let mut death = None;
        macro_rules! hit_group {
            ($group:expr) => {
                if let Some(e) = $group.iter_mut().find(|e| e.state.id == id)
                    && let Some(dead) = hit(e, mob, damage, push, &mut self.sounds)
                {
                    outcome = Some(dead);
                    if dead {
                        death = Some((e.state.position, e.original.clone(), e.rng.next_long()));
                    }
                }
            };
        }
        hit_group!(self.list);
        hit_group!(self.hostiles);
        hit_group!(self.extra);
        if let Some((position, data, seed)) = death {
            let mut r = JavaRandom::new(seed);
            let size = match data.get("Size") {
                Some(Tag::Int(n)) => n.saturating_add(1).clamp(1, 4),
                _ => 1,
            };
            if mob != MobSpecies::Slime || size == 1 {
                use MobSpecies::*;
                let drops: &[(u16, i32, i32)] = match mob {
                    Zombie | ArmoredZombie | Giant | ZombiePigman => &[(16504, 0, 2)],
                    Creeper => &[(16417, 0, 2)],
                    Skeleton => &[(16390, 0, 2), (16480, 0, 2)],
                    Spider | Scorpion => &[(16415, 0, 2)],
                    Slime => &[(16469, 0, 2)],
                    Ghast => &[(16417, 3, 8)],
                    Snowman => &[(16460, 0, 2)],
                    Pig => &[(16447, 1, 2)],
                    Cow => &[(16462, 1, 5)],
                    Chicken => &[(16416, 0, 2)],
                    Squid => &[(16479, 1, 3)],
                    Deer => &[(16550, 1, 2)],
                    Sheep if data.get("Sheared") != Some(&Tag::Byte(1)) => &[(110, 1, 1)],
                    _ => &[],
                };
                for &(id, min, max) in drops {
                    for _ in 0..min + r.next_int_bounded(max - min + 1) {
                        let meta = if id == 110
                            && let Some(Tag::Byte(color)) = data.get("Color")
                        {
                            i16::from(*color & 15)
                        } else {
                            0
                        };
                        self.spawn(
                            EntityKind::Dropped(ItemStack::with_meta(id, 1, meta)),
                            position,
                            DVec3::Y * 0.2,
                        );
                    }
                }
                if mob == Pig && data.get("Saddle") == Some(&Tag::Byte(1)) {
                    self.spawn(
                        EntityKind::Dropped(ItemStack::new(16457, 1)),
                        position,
                        DVec3::Y * 0.2,
                    );
                }
            }
        }
        outcome
    }
    pub(super) fn split_slime(&mut self, position: DVec3, size: i32, r: &mut JavaRandom) {
        for j in 0..1 + r.next_int_bounded(4) {
            let offset = DVec3::new(
                (f64::from(j % 2) - 0.5) * f64::from(size) / 4.,
                0.5,
                (f64::from(j / 2) - 0.5) * f64::from(size) / 4.,
            );
            let id = self.spawn_extended(
                WorldEntityKind::Mob(MobSpecies::Slime),
                position + offset,
                DVec3::ZERO,
            );
            let d = self.data_mut(id).unwrap();
            d.insert("Size".into(), Tag::Int(size / 2 - 1));
            d.insert("Health".into(), Tag::Short((size / 2 * size / 2) as i16));
        }
    }
    pub(crate) fn deflect(&mut self, id: u64, dir: DVec3) -> Option<(DVec3, [f32; 2])> {
        let e = self
            .extra
            .iter_mut()
            .find(|e| e.state.id == id && e.state.kind == WorldEntityKind::Fireball)?;
        e.velocity = dir * 2.;
        e.original.insert("BtaRustOwner".into(), Tag::Long(0));
        e.age = 0;
        let pitches = std::array::from_fn(|_| 1.3 + e.rng.next_float() * 0.4);
        Some((e.state.position, pitches))
    }
    pub(crate) fn update_hostiles(
        &mut self,
        w: &World,
        player: &mut Player,
        ticks: u64,
    ) -> Vec<(DVec3, f32)> {
        let peaceful = w.difficulty == 0;
        let mut blasts = Vec::new();
        let mut shots = Vec::new();
        let mut attackers = Vec::new();
        let mut ai = |player: &mut Player,
                      id: u64,
                      motion: &mut DVec3,
                      yaw: &mut f32,
                      pose_pos: DVec3,
                      data: &mut Compound,
                      species: MobSpecies,
                      grounded: bool| {
            let delta = player.position - pose_pos;
            let range = delta.length();
            if peaceful || range > 128. {
                return false;
            }
            let key = "AttackTime";
            let cooldown = match data.get(key) {
                Some(Tag::Short(n)) => n.saturating_sub(1).max(0),
                _ => 0,
            };
            data.insert(key.into(), Tag::Short(cooldown));
            if range
                > if species == MobSpecies::Ghast {
                    64.
                } else {
                    16.
                }
                || player.creative()
                || player.dead
            {
                return true;
            }
            let previous_yaw = *yaw;
            let a = species.properties();
            let head = pose_pos + DVec3::Y * f64::from(a.height * 0.85);
            let to = player.eye() - head;
            let visible = physics::raycast_block(w, head, to, to.length()).is_none();
            let bp = |v: DVec3| BlockPos::from_coords(v.to_array());
            if species != MobSpecies::Ghast && range > 1. {
                if ticks.is_multiple_of(5)
                    && let Some(q) =
                        pathfinding::ground_path(w, bp(pose_pos), bp(player.position), 18).first()
                {
                    data.insert("BtaRustGoalX".into(), Tag::Double(q.x as f64 + 0.5));
                    data.insert("BtaRustGoalY".into(), Tag::Int(q.y));
                    data.insert("BtaRustGoalZ".into(), Tag::Double(q.z as f64 + 0.5));
                }
                let (gx, gy, gz) = match (
                    data.get("BtaRustGoalX"),
                    data.get("BtaRustGoalY"),
                    data.get("BtaRustGoalZ"),
                ) {
                    (Some(Tag::Double(x)), Some(Tag::Int(y)), Some(Tag::Double(z))) => (*x, *y, *z),
                    _ => (player.position.x, bp(player.position).y, player.position.z),
                };
                let dir = (DVec3::new(gx, 0., gz) - pose_pos * DVec3::new(1., 0., 1.))
                    .normalize_or_zero();
                if dir.length_squared() > 0.01 {
                    let accel = mob_acceleration(w, pose_pos, grounded, 0.08);
                    motion.x += dir.x * accel;
                    motion.z += dir.z * accel;
                    *yaw = (-dir.x).atan2(dir.z).to_degrees() as f32;
                    if grounded && gy > bp(pose_pos).y && motion.y <= 0. {
                        motion.y = 0.42;
                    }
                }
            }
            if species == MobSpecies::Creeper {
                let elapsed = match data.get("Swell") {
                    Some(Tag::Byte(n)) => *n,
                    _ => 0,
                };
                let fuse = if visible && range < if elapsed > 0 { 7. } else { 3. } {
                    elapsed.saturating_add(1)
                } else {
                    elapsed.saturating_sub(1).max(0)
                };
                data.insert("Swell".into(), Tag::Byte(fuse));
                if fuse >= 30 {
                    blasts.push((
                        pose_pos + DVec3::Y * 0.8,
                        if data.get("powered") == Some(&Tag::Byte(1)) {
                            6.
                        } else {
                            3.
                        },
                    ));
                    return false;
                }
            } else if species == MobSpecies::Skeleton && range < 10. && visible {
                if cooldown == 0 {
                    // MobSkeleton.attackEntity, using Projectile's right-hand spawn offset.
                    let (sin, cos) = previous_yaw.to_radians().sin_cos();
                    let origin =
                        head - DVec3::new(f64::from(cos) * 0.16, 0.1, f64::from(sin) * 0.16);
                    let lift = f64::from(delta.x.hypot(delta.z) as f32 * 0.2);
                    let vertical = player.eye().y - 0.2 - origin.y + lift;
                    let aim = DVec3::new(delta.x, vertical, delta.z);
                    shots.push((id, WorldEntityKind::Arrow, origin, aim));
                    data.insert(key.into(), Tag::Short(30));
                }
                *yaw = (-delta.x).atan2(delta.z).to_degrees() as f32;
            } else if visible && cooldown == 0 {
                let projectile = match species {
                    MobSpecies::Snowman if (4.0..8.0).contains(&range) => {
                        Some((WorldEntityKind::Snowball, 30))
                    }
                    MobSpecies::Ghast => Some((WorldEntityKind::Fireball, 60)),
                    _ => None,
                };
                if let Some((kind, delay)) = projectile {
                    let aim = (to + DVec3::Y * (to.x.hypot(to.z) * 0.2)).normalize_or_zero();
                    shots.push((id, kind, head + aim * 0.6, aim * 0.6));
                    data.insert(key.into(), Tag::Short(delay));
                } else if range < 2.
                    && pose_pos.y + f64::from(a.height) > player.position.y
                    && pose_pos.y < player.bounds().max_y
                {
                    let before = player.health;
                    player.damage(a.attack_strength);
                    if player.health < before {
                        attackers.push((id, species));
                    }
                    data.insert(key.into(), Tag::Short(20));
                }
            }
            true
        };
        self.hostiles.retain_mut(|e| {
            if e.dying() || e.no_ai() {
                return true;
            }
            let retained = ai(
                player,
                e.state.id,
                &mut e.velocity,
                &mut e.state.yaw,
                e.state.position,
                &mut e.original,
                e.state.kind.into(),
                e.grounded,
            );
            if retained
                && (player.position.distance_squared(e.state.position) > 16. * 16.
                    || player.creative()
                    || player.dead)
            {
                e.wander_step(w);
            }
            retained
        });
        self.extra.retain_mut(|e| {
            if e.dying() || e.no_ai() {
                return true;
            }
            if let WorldEntityKind::Mob(k) = e.state.kind {
                if k == MobSpecies::ZombiePigman
                    && !matches!(e.original.get("Anger"),Some(Tag::Short(n)) if *n>0)
                {
                    return !peaceful;
                }
                if k == MobSpecies::Spider
                    && w.packed_light(BlockPos {
                        x: e.state.position.x as i32,
                        y: e.state.position.y as i32,
                        z: e.state.position.z as i32,
                    }) >> 4
                        > 7
                    && e.state.hurt_ticks == 0
                {
                    return !peaceful;
                }
                if matches!(
                    k,
                    MobSpecies::ArmoredZombie
                        | MobSpecies::ZombiePigman
                        | MobSpecies::Spider
                        | MobSpecies::Scorpion
                        | MobSpecies::Ghast
                        | MobSpecies::Snowman
                        | MobSpecies::Giant
                ) {
                    return ai(
                        player,
                        e.state.id,
                        &mut e.velocity,
                        &mut e.state.yaw,
                        e.state.position,
                        &mut e.original,
                        k,
                        e.grounded,
                    );
                }
                if k == MobSpecies::Slime && peaceful {
                    return false;
                }
            }
            true
        });
        for (id, species) in attackers {
            self.alert_wolves(w, player.position, id, species, false);
        }
        for (owner, kind, pos, v) in shots {
            let id = self.spawn_extended(kind, pos, v);
            let shot = self.extra.last_mut().filter(|e| e.state.id == id).unwrap();
            if kind == WorldEntityKind::Arrow {
                let spread = DVec3::new(
                    shot.rng.next_gaussian(),
                    shot.rng.next_gaussian(),
                    shot.rng.next_gaussian(),
                );
                shot.velocity =
                    (v.normalize_or_zero() + spread * (0.0075 * 12.)) * f64::from(0.6f32);
                shot.init_arrow_rotation();
            }
            shot.original
                .insert("BtaRustOwner".into(), Tag::Long(owner as i64));
        }
        blasts
    }
}

/// One `RenderGlobal.drawDebugEntityOutlines` entry (`SHOW_COLLISION_BOXES`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebugOutline {
    /// Collision box moved to the partial-tick position.
    pub bounds: Aabb,
    /// Interpolated feet position (`e.y` for the head and feet planes).
    pub feet: DVec3,
    /// `getHeadHeight()` above the feet: `bbHeight * 0.85` for mobs, `0` otherwise.
    pub head_height: f64,
    /// Look angles in degrees for `getViewVector`.
    pub yaw: f32,
    pub pitch: f32,
}

impl Entities {
    /// Every loaded entity's [`DebugOutline`] at `partial`.
    pub fn debug_outlines(&self, partial: f32) -> Vec<DebugOutline> {
        fn outline<K: Clone>(
            bounds: Aabb,
            now: DVec3,
            pose: EntityRenderState<K>,
            mob: bool,
        ) -> DebugOutline {
            let d = pose.position - now;
            DebugOutline {
                bounds: bounds.offset(d.x, d.y, d.z),
                feet: pose.position,
                head_height: if mob {
                    (bounds.max_y - bounds.min_y) * 0.85
                } else {
                    0.0
                },
                yaw: pose.head_yaw,
                pitch: pose.head_pitch,
            }
        }
        let list = self.list.iter().map(|e| {
            let mob = matches!(e.state.kind, EntityKind::Passive(_));
            outline(e.bounds(), e.state.position, e.interpolated(partial), mob)
        });
        let hostiles = self
            .hostiles
            .iter()
            .map(|e| outline(e.bounds(), e.state.position, e.interpolated(partial), true));
        let extra = self.extra.iter().map(|e| {
            let mob = matches!(e.state.kind, WorldEntityKind::Mob(_));
            outline(
                e.ext_bounds(),
                e.state.position,
                e.interpolated(partial),
                mob,
            )
        });
        list.chain(hostiles).chain(extra).collect()
    }
}

impl Entities {
    pub(crate) fn trigger_bounds(&self, all: bool) -> impl Iterator<Item = Aabb> + '_ {
        self.list
            .iter()
            .filter(move |e| all || matches!(e.state.kind, EntityKind::Passive(_)))
            .map(|e| e.bounds())
            .chain(self.hostiles.iter().map(|e| e.bounds()))
            .chain(
                self.extra
                    .iter()
                    .filter(move |e| all || matches!(e.state.kind, WorldEntityKind::Mob(_)))
                    .map(|e| e.ext_bounds()),
            )
    }
    /// Bounding box of a loaded actor (the player's vehicle, for example).
    pub(crate) fn actor_bounds(&self, id: u64) -> Option<Aabb> {
        self.list
            .iter()
            .find(|e| e.state.id == id)
            .map(|e| e.bounds())
            .or_else(|| {
                self.hostiles
                    .iter()
                    .find(|e| e.state.id == id)
                    .map(|e| e.bounds())
            })
            .or_else(|| {
                self.extra
                    .iter()
                    .find(|e| e.state.id == id)
                    .map(|e| e.ext_bounds())
            })
    }
    pub(crate) fn cart_in(&self, area: Aabb) -> bool {
        self.extra
            .iter()
            .any(|e| e.state.kind == WorldEntityKind::Minecart && e.ext_bounds().intersects(&area))
    }
}

impl Entities {
    pub(crate) fn animals(&mut self, w: &mut World, mob_griefing: bool) {
        let mut drops = Vec::new();
        for e in &mut self.list {
            let pos = e.state.position;
            if e.dying() || e.no_ai() || !w.has_chunk(crate::sim::column(pos)) {
                continue;
            }
            match e.state.kind {
                EntityKind::Passive(MobKind::Chicken) => {
                    if !e.grounded && e.velocity.y < 0. {
                        e.velocity.y *= 0.6;
                    }
                    for (key, period, id) in
                        [("EggTimer", 6000, 16472), ("FeatherTimer", 3000, 16416)]
                    {
                        let timer = e
                            .original
                            .entry(key.into())
                            .or_insert_with(|| Tag::Int(period + e.rng.next_int_bounded(period)));
                        if let Tag::Int(t) = timer {
                            *t = t.saturating_sub(1);
                            if *t <= 0 {
                                *t = period + e.rng.next_int_bounded(period);
                                drops.push((id, pos));
                            }
                        }
                    }
                }
                EntityKind::Passive(MobKind::Sheep)
                    if e.original.get("Sheared") == Some(&Tag::Byte(1)) =>
                {
                    let tile = BlockPos::from_coords(pos.to_array()).offset(crate::Direction::Down);
                    let grazing = e
                        .original
                        .entry("GrowthTimer".into())
                        .or_insert(Tag::Short(0));
                    if let Tag::Short(n) = grazing {
                        *n = n.saturating_add(1);
                        if *n > 400 && !matches!(w.block(tile), crate::ids::GRASS | 201) {
                            *n = 0;
                        } else if *n >= 437 {
                            *n = 0;
                            e.original.insert("Sheared".into(), Tag::Byte(0));
                            if mob_griefing {
                                w.set_block(tile, crate::ids::DIRT, 0);
                            }
                        } else if *n > 400 {
                            e.velocity.x = 0.;
                            e.velocity.z = 0.;
                        }
                    }
                }
                _ => {}
            }
        }
        for (id, pos) in drops {
            self.spawn(EntityKind::Dropped(ItemStack::new(id, 1)), pos, DVec3::ZERO);
        }
    }
    pub(crate) fn mob_kinds(&self) -> impl Iterator<Item = MobSpecies> + '_ {
        self.list
            .iter()
            .filter_map(|e| {
                if let EntityKind::Passive(k) = e.state.kind {
                    Some(k.into())
                } else {
                    None
                }
            })
            .chain(self.hostiles.iter().map(|e| e.state.kind.into()))
            .chain(self.extra.iter().filter_map(|e| {
                if let WorldEntityKind::Mob(k) = e.state.kind {
                    Some(k)
                } else {
                    None
                }
            }))
    }
    pub(crate) fn ember_wolf_contacts(&self) -> impl Iterator<Item = (u64, Aabb)> + '_ {
        self.extra
            .iter()
            .filter(|entity| {
                entity.state.kind == WorldEntityKind::Mob(MobSpecies::Wolf) && !entity.dying()
            })
            .map(|entity| (entity.state.id, entity.ext_bounds()))
    }

    pub(crate) fn ignite_wolf_on_ember(&mut self, id: u64) {
        self.hurt_actor(id, MobSpecies::Wolf, 8, DVec3::ZERO);
        if let Some(wolf) = self.extra.iter_mut().find(|e| e.state.id == id) {
            wolf.original.insert("Fire".into(), Tag::Short(100));
            wolf.original.insert("FallDistance".into(), Tag::Float(0.));
            wolf.velocity += crate::sim::ember_fling(wolf.velocity);
        }
    }

    pub(crate) fn blast_mobs(&mut self, w: &World, pos: DVec3, size: f32) {
        let mut hits = Vec::new();
        for e in &self.list {
            if let EntityKind::Passive(k) = e.state.kind
                && let Some((d, v)) =
                    crate::explosion::impact(w, pos, size, e.state.position, e.bounds())
            {
                hits.push((e.state.id, k.into(), d, v));
            }
        }
        for e in &self.hostiles {
            if let Some((d, v)) =
                crate::explosion::impact(w, pos, size, e.state.position, e.bounds())
            {
                hits.push((e.state.id, e.state.kind.into(), d, v));
            }
        }
        for e in &self.extra {
            if let WorldEntityKind::Mob(k) = e.state.kind
                && let Some((d, v)) =
                    crate::explosion::impact(w, pos, size, e.state.position, e.ext_bounds())
            {
                hits.push((e.state.id, k, d, v));
            }
        }
        for (id, k, d, v) in hits {
            self.hurt_actor(id, k, d, v);
        }
    }
}

/// A sound an entity made (`World.playSoundAtEntity`), heard from its feet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntitySound {
    pub key: &'static str,
    pub position: DVec3,
    pub volume: f32,
    pub pitch: f32,
}

impl EntitySound {
    /// `Mob.playHurtSound` / `playDeathSound`: the species' `getHurtSound` or
    /// `getDeathSound` at `getSoundVolume`, pitch `(r - r) * 0.2 + 1` from the
    /// mob's own random. Squid, deer, butterflies and fireflies are silent but
    /// still draw the pitch.
    pub(crate) fn hurt(
        mob: MobSpecies,
        dead: bool,
        position: DVec3,
        rng: &mut JavaRandom,
    ) -> Option<Self> {
        use MobSpecies::*;
        let pitch = (rng.next_float() - rng.next_float()) * 0.2 + 1.;
        let (hurt, death, volume) = match mob {
            Zombie | ArmoredZombie | Giant | Snowman => ("mob.zombiehurt", "mob.zombiedeath", 1.),
            ZombiePigman => ("mob.zombiepig.zpighurt", "mob.zombiepig.zpigdeath", 1.),
            Creeper => ("mob.creeper", "mob.creeperdeath", 1.),
            Skeleton => ("mob.skeletonhurt", "mob.skeletondeath", 1.),
            Spider | Scorpion => ("mob.spider", "mob.spiderdeath", 1.),
            Slime => ("mob.slime", "mob.slime", 0.6),
            Ghast => ("mob.ghast.scream", "mob.ghast.death", 10.),
            Pig => ("mob.pig", "mob.pigdeath", 1.),
            Sheep => ("mob.sheep", "mob.sheep", 1.),
            Cow => ("mob.cowhurt", "mob.cowhurt", 0.4),
            Chicken => ("mob.chickenhurt", "mob.chickenhurt", 1.),
            Wolf => ("mob.wolf.hurt", "mob.wolf.death", 0.4),
            Squid | Deer | Butterfly | FireflyCluster => return None,
        };
        Some(Self {
            key: if dead { death } else { hurt },
            position,
            volume,
            pitch,
        })
    }
}
