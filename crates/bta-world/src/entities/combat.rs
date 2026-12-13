use super::living::DeathDrops;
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
    /// The handle of the entity loaded or spawned last.
    pub(crate) fn last_id(&self) -> u64 {
        self.next
    }
    /// A passive mob's save record.
    pub(crate) fn record(&self, id: u64) -> Option<Tag> {
        Some(self.list.iter().find(|e| e.state.id == id)?.save())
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
    /// A player's melee strike (`DamageType.COMBAT`, attacker = player).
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
    /// Returns death status for a landed player strike, or `None` when the actor
    /// refused the damage.
    pub(crate) fn hurt_actor_result(
        &mut self,
        id: u64,
        mob: MobSpecies,
        damage: i32,
        push: DVec3,
    ) -> Option<bool> {
        self.hurt_actor_outcome(id, mob, Hurt::player(damage, push))
    }
    /// Returns whether this hit killed the actor.
    pub(crate) fn hurt_actor_with(&mut self, id: u64, mob: MobSpecies, h: Hurt) -> bool {
        self.hurt_actor_outcome(id, mob, h).unwrap_or(false)
    }
    /// `Mob.hurt` with the species overrides: `None` when the damage was refused,
    /// else whether it killed the actor. Death drops are spawned here.
    pub(crate) fn hurt_actor_outcome(&mut self, id: u64, mob: MobSpecies, h: Hurt) -> Option<bool> {
        if mob == MobSpecies::FireflyCluster {
            return None;
        }
        let mut outcome = None;
        if mob == MobSpecies::ZombiePigman
            && h.attacker == Attacker::Player
            && h.kind != Some(super::DamageType::Fire)
        {
            self.anger_pigmen(id);
        }
        let mut death = None;
        macro_rules! hit_group {
            ($group:expr) => {
                if let Some(e) = $group.iter_mut().find(|e| e.state.id == id)
                    && let Some(dead) = e.hit(mob, h, &mut self.sounds)
                {
                    outcome = Some(dead);
                    if dead {
                        death = Some(e.death_drops(mob));
                    }
                }
            };
        }
        hit_group!(self.list);
        hit_group!(self.hostiles);
        hit_group!(self.extra);
        if let Some(d) = death {
            self.drop_loot(mob, d, h.attacker);
        }
        let mut shed = Vec::new();
        if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) {
            shed = std::mem::take(&mut e.shed);
        }
        self.spawn_shed(shed);
        outcome
    }
    /// `MobZombiePig.hurt` by a player: every pigman in the victim's box grown by
    /// 32, in entity order, then the victim, rolls `becomeAngryAt` from its own random.
    fn anger_pigmen(&mut self, victim: u64) {
        let Some(bounds) = self.extra.iter().find(|e| e.state.id == victim).map(|e| {
            let b = e.ext_bounds();
            Aabb {
                min_x: b.min_x - 32.,
                min_y: b.min_y - 32.,
                min_z: b.min_z - 32.,
                max_x: b.max_x + 32.,
                max_y: b.max_y + 32.,
                max_z: b.max_z + 32.,
            }
        }) else {
            return;
        };
        let pigman = WorldEntityKind::Mob(MobSpecies::ZombiePigman);
        for e in &mut self.extra {
            if e.state.kind == pigman && e.state.id != victim && e.ext_bounds().intersects(&bounds)
            {
                e.become_angry();
            }
        }
        if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == victim) {
            e.become_angry();
        }
    }
    pub(super) fn drop_loot(&mut self, mob: MobSpecies, d: DeathDrops, killer: Attacker) {
        use MobSpecies::*;
        let DeathDrops {
            position,
            data,
            seed,
            mut rng,
            burning,
        } = d;
        let drop = |entities: &mut Self, stack: ItemStack| {
            entities.spawn(EntityKind::Dropped(stack), position, DVec3::Y * 0.2);
        };
        // MobPig and MobWolf drop their saddle, carried item and armor first.
        if mob == Pig && data.get("Saddle") == Some(&Tag::Byte(1)) {
            drop(self, ItemStack::new(16457, 1));
        }
        if mob == Wolf {
            for key in ["HeldItem", "Armor"] {
                if let Some(stack) = data
                    .get(key)
                    .and_then(save_state::stack)
                    .filter(|s| s.count > 0)
                {
                    drop(self, stack);
                }
            }
        }
        if mob == Ghast {
            // MobGhast.onDeath rolls the yield from its own random; a player's kill
            // sends each gunpowder homing toward them.
            let count = rng.next_int_bounded(6) + 3;
            if killer == Attacker::Player {
                for _ in 0..count {
                    let velocity = DVec3::new(
                        f64::from((rng.next_float() - 0.5) * 0.8),
                        f64::from(rng.next_float() * 0.8),
                        f64::from((rng.next_float() - 0.5) * 0.8),
                    );
                    self.spawn_homing(ItemStack::new(16417, 1), position, velocity);
                }
            } else {
                drop(self, ItemStack::new(16417, count as u16));
            }
            return;
        }
        // Java rolls yields from each loot object's unseeded random; this seed keeps
        // replays deterministic.
        let mut r = JavaRandom::new(seed);
        let size = match data.get("Size") {
            Some(Tag::Int(n)) => n.saturating_add(1).clamp(1, 4),
            _ => 1,
        };
        if mob == Slime && size != 1 {
            return;
        }
        let pigman: Option<[(u16, i32, i32); 1]>;
        let drops: &[(u16, i32, i32)] = match mob {
            ZombiePigman => {
                // MobZombiePig.getMobDrops: Java rolls `world.rand`.
                let roll = r.next_float();
                pigman = (roll >= 0.5).then(|| {
                    let id = match roll {
                        _ if roll < 0.95 && burning => 16448,
                        _ if roll < 0.95 => 16447,
                        _ if roll < 0.99 => 16510,
                        _ => 16411,
                    };
                    [(id, 0, 1)]
                });
                pigman.as_ref().map_or(&[], |d| d.as_slice())
            }
            Zombie | ArmoredZombie | Giant => &[(16504, 0, 2)],
            Creeper => &[(16417, 0, 2)],
            Skeleton => &[(16390, 0, 2), (16480, 0, 2)],
            Spider | Scorpion => &[(16415, 0, 2)],
            Slime => &[(16469, 0, 2)],
            Snowman => &[(16460, 0, 2)],
            // MobPig and MobDeer switch to cooked meat while burning.
            Pig if burning => &[(16448, 1, 2)],
            Pig => &[(16447, 1, 2)],
            Cow => &[(16462, 1, 5)],
            Chicken => &[(16416, 0, 2)],
            Squid => &[(16479, 1, 3)],
            Deer if burning => &[(16551, 1, 2)],
            Deer => &[(16550, 1, 2)],
            Sheep if data.get("Sheared") != Some(&Tag::Byte(1)) => &[(110, 1, 1)],
            _ => &[],
        };
        for &(id, min, max) in drops {
            for _ in 0..min + r.next_int_bounded(max - min + 1) {
                let meta = if id == 110
                    && let Some(Tag::Byte(color)) = data.get("Color")
                {
                    i16::from(color & 15)
                } else {
                    0
                };
                drop(self, ItemStack::with_meta(id, 1, meta));
            }
        }
        // MobCreeper.onDeath: a skeleton's kill adds one of the eleven discs.
        if mob == Creeper && killer == Attacker::Mob(Skeleton) {
            let disc = 18384 + rng.next_int_bounded(11) as u16;
            drop(self, ItemStack::new(disc, 1));
        }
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
        let mut cues: Vec<EntitySound> = Vec::new();
        let mut ai = |player: &mut Player,
                      id: u64,
                      motion: &mut DVec3,
                      yaw: &mut f32,
                      pose_pos: DVec3,
                      data: &mut Compound,
                      species: MobSpecies,
                      grounded: bool,
                      rng: &mut JavaRandom| {
            let delta = player.position - pose_pos;
            let range = delta.length();
            if peaceful {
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
                    if elapsed == 0 {
                        // AUDIO-17: `MobCreeper.attackEntity` plays the fuse cue when
                        // the swell starts.
                        cues.push(EntitySound {
                            key: "mob.creeper.fuse",
                            position: pose_pos,
                            volume: 1.,
                            pitch: 1.,
                        });
                    }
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
                    // AUDIO-26: `MobSkeleton.attackEntity`'s bow cue, drawn from the mob's
                    // own random before the arrow's spread.
                    cues.push(EntitySound {
                        key: "random.bow",
                        position: pose_pos,
                        volume: 1.,
                        pitch: 1. / (rng.next_float() * 0.4 + 0.8),
                    });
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
                    // AUDIO-26 (`MobSnowman.attackEntity`: half volume, 0.4 numerator)
                    // and AUDIO-09 (`MobGhast.updateAI` on release).
                    match species {
                        MobSpecies::Snowman => cues.push(EntitySound {
                            key: "random.bow",
                            position: pose_pos,
                            volume: 0.5,
                            pitch: 0.4 / (rng.next_float() * 0.4 + 0.8),
                        }),
                        MobSpecies::Ghast => cues.push(EntitySound {
                            key: "mob.ghast.fireball",
                            position: pose_pos,
                            volume: 10.,
                            pitch: (rng.next_float() - rng.next_float()) * 0.2 + 1.,
                        }),
                        _ => {}
                    }
                    let aim = (to + DVec3::Y * (to.x.hypot(to.z) * 0.2)).normalize_or_zero();
                    shots.push((id, kind, head + aim * 0.6, aim * 0.6));
                    data.insert(key.into(), Tag::Short(delay));
                } else if range < 2.
                    && pose_pos.y + f64::from(a.height) > player.position.y
                    && pose_pos.y < player.bounds().max_y
                {
                    let before = player.health;
                    // MobZombieArmored.setHoldingSword raises the attack to 7.
                    let strength = if species == MobSpecies::ArmoredZombie
                        && data.get("hasSword") == Some(&Tag::Byte(1))
                    {
                        7
                    } else {
                        a.attack_strength
                    };
                    player.damage_from(strength, Some(species.key()));
                    if player.health < before {
                        attackers.push((id, species));
                    }
                    data.insert(key.into(), Tag::Short(20));
                }
            }
            true
        };
        self.hostiles.retain_mut(|e| {
            if e.asleep || e.dying() || e.no_ai() {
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
                &mut e.rng,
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
        // STAT-15: MobZombiePig.tick counts the pigmen targeting the player.
        let mut targeting = 0u32;
        let mut most_wanted_due = false;
        self.extra.retain_mut(|e| {
            if e.state.kind == WorldEntityKind::Mob(MobSpecies::ZombiePigman)
                && matches!(e.original.get("Anger"), Some(Tag::Short(n)) if *n > 0)
            {
                targeting += 1;
                most_wanted_due |= !e.asleep && e.age.is_multiple_of(200);
            }
            if e.asleep || e.dying() || e.no_ai() {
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
                        &mut e.rng,
                    );
                }
                if k == MobSpecies::Slime && peaceful {
                    return false;
                }
            }
            true
        });
        // agroNumber starts at one and counts every targeting pigman, itself included.
        if most_wanted_due && targeting + 1 >= 20 && !peaceful && !player.creative() && !player.dead
        {
            player.stat_events.most_wanted = true;
        }
        self.sounds.append(&mut cues);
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
            if e.asleep || e.dying() || e.no_ai() || !w.has_chunk(crate::sim::column(pos)) {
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
    /// The mobs `World.countEntities` counts: `isSpawnCapExempt` leaves out named
    /// mobs, and wolves only when they have an owner.
    pub(crate) fn capped_mobs(&self) -> impl Iterator<Item = MobSpecies> + '_ {
        self.list
            .iter()
            .filter(|e| !e.named())
            .filter_map(|e| {
                if let EntityKind::Passive(k) = e.state.kind {
                    Some(k.into())
                } else {
                    None
                }
            })
            .chain(
                self.hostiles
                    .iter()
                    .filter(|e| !e.named())
                    .map(|e| e.state.kind.into()),
            )
            .chain(self.extra.iter().filter_map(|e| match e.state.kind {
                WorldEntityKind::Mob(MobSpecies::Wolf) => {
                    (!tamed_wolf(&e.original)).then_some(MobSpecies::Wolf)
                }
                WorldEntityKind::Mob(k) => (!e.named()).then_some(k),
                _ => None,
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

    /// Every entity whose box meets `area`.
    pub(crate) fn within(&self, area: &Aabb) -> Vec<(u64, WorldEntityKind)> {
        let list = self.list.iter().filter(|e| e.bounds().intersects(area));
        let hostiles = self.hostiles.iter().filter(|e| e.bounds().intersects(area));
        let extra = self
            .extra
            .iter()
            .filter(|e| e.ext_bounds().intersects(area));
        list.map(|e| {
            let kind = match e.state.kind {
                EntityKind::Dropped(stack) => WorldEntityKind::Dropped(stack),
                EntityKind::Passive(k) => WorldEntityKind::Mob(k.into()),
            };
            (e.state.id, kind)
        })
        .chain(hostiles.map(|e| (e.state.id, WorldEntityKind::Mob(e.state.kind.into()))))
        .chain(extra.map(|e| (e.state.id, e.state.kind)))
        .collect()
    }

    /// `MobPig.thunderHit`: a zombie pigman takes the pig's place and pose.
    pub(crate) fn strike_pig(&mut self, id: u64) -> Option<u64> {
        let index = self.list.iter().position(|e| e.state.id == id)?;
        let pig = self.list.remove(index).state;
        let pigman = WorldEntityKind::Mob(MobSpecies::ZombiePigman);
        let id = self.spawn_extended(pigman, pig.position, DVec3::ZERO);
        if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) {
            e.state.yaw = pig.yaw;
            e.state.head_pitch = pig.head_pitch;
        }
        Some(id)
    }

    /// The fire half of `Entity.thunderHit`.
    pub(crate) fn thunder_burn(&mut self, id: u64) {
        let fire = if let Some(e) = self.list.iter_mut().find(|e| e.state.id == id) {
            &mut e.fire
        } else if let Some(e) = self.hostiles.iter_mut().find(|e| e.state.id == id) {
            &mut e.fire
        } else if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) {
            &mut e.fire
        } else {
            return;
        };
        *fire += 1;
        if *fire == 0 {
            *fire = 300;
        }
    }

    pub(crate) fn discard_item(&mut self, id: u64) {
        self.list.retain(|e| e.state.id != id);
    }

    pub(crate) fn ignite_wolf_on_ember(&mut self, id: u64) {
        // BlockLogicEmber.ignite: no attacker, `DamageType.BLAST`.
        self.hurt_actor_with(
            id,
            MobSpecies::Wolf,
            Hurt::environment(8, Some(DamageType::Blast)),
        );
        if let Some(wolf) = self.extra.iter_mut().find(|e| e.state.id == id) {
            wolf.fire = 100;
            wolf.fall_distance = 0.;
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
            self.hurt_actor_with(
                id,
                k,
                Hurt {
                    damage: d,
                    kind: Some(DamageType::Blast),
                    attacker: Attacker::Other,
                    push: v,
                },
            );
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

/// `Mob.getAmbientSoundInterval`: 80 ticks, or 120 for `MobAnimal` and `MobWaterAnimal`.
pub(crate) fn ambient_sound_interval(mob: MobSpecies) -> i32 {
    use MobSpecies::*;
    match mob {
        Pig | Sheep | Cow | Chicken | Wolf | Deer | Squid => 120,
        _ => 80,
    }
}

/// The parts of a wolf that `MobWolf.getLivingSound` reads.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WolfVoice {
    pub angry: bool,
    pub tamed: bool,
    pub health: i32,
}

impl EntitySound {
    /// `Mob.playLivingSound`: the species' `getLivingSound` at `getSoundVolume`.
    /// Creepers, slimes and squid have no living sound and draw nothing. Deer,
    /// butterflies and fireflies return an empty name: silent, but the pitch is
    /// still drawn. `getLivingSound` runs before the pitch (the wolf rolls its
    /// own bark choice first).
    pub(crate) fn living(
        mob: MobSpecies,
        wolf: WolfVoice,
        position: DVec3,
        rng: &mut JavaRandom,
    ) -> Option<Self> {
        use MobSpecies::*;
        let (key, volume): (&'static str, f32) = match mob {
            Zombie | ArmoredZombie | Giant | Snowman => ("mob.zombie", 1.),
            ZombiePigman => ("mob.zombiepig.zpig", 1.),
            Skeleton => ("mob.skeleton", 1.),
            Spider | Scorpion => ("mob.spider", 1.),
            Ghast => ("mob.ghast.moan", 10.),
            Pig => ("mob.pig", 1.),
            Sheep => ("mob.sheep", 1.),
            Cow => ("mob.cow", 0.4),
            Chicken => ("mob.chicken", 1.),
            Wolf => (
                if wolf.angry {
                    "mob.wolf.growl"
                } else if rng.next_int_bounded(3) == 0 {
                    if wolf.tamed && wolf.health < 20 / 2 {
                        "mob.wolf.whine"
                    } else {
                        "mob.wolf.panting"
                    }
                } else {
                    "mob.wolf.bark"
                },
                0.4,
            ),
            Deer | Butterfly | FireflyCluster => ("", if mob == Deer { 0.4 } else { 1. }),
            Creeper | Slime | Squid => return None,
        };
        let pitch = (rng.next_float() - rng.next_float()) * 0.2 + 1.;
        (!key.is_empty()).then_some(Self {
            key,
            position,
            volume,
            pitch,
        })
    }
}

impl Entities {
    /// `new EntityItemHoming(world, x, y, z, stack, killer)`: pickup delay 20.
    pub(super) fn spawn_homing(&mut self, stack: ItemStack, position: DVec3, velocity: DVec3) {
        self.spawn(EntityKind::Dropped(stack), position, velocity);
        let e = self.list.last_mut().expect("spawned item");
        e.pickup_delay = 20;
        e.homing = Some(0);
    }
}
impl Entity {
    /// The end of `EntityItemHoming.tick`: steer toward the player's body centre.
    /// `player` is at the feet; Java's `Player.y` is 1.62 higher, plus half its height.
    pub(super) fn home_toward(&mut self, player: DVec3) {
        let Some(ticks) = self.homing.as_mut() else {
            return;
        };
        *ticks = ticks.saturating_add(1);
        let t = f64::from(*ticks);
        let d = player + DVec3::Y * (1.62 + 0.9) - self.state.position;
        let distance = f64::from((d.length_squared() as f32).sqrt());
        if !(distance < 64. && distance > 0.1) {
            return;
        }
        let acceleration = (0.02 + t * 0.01).min(0.5);
        let noise = DVec3::new(
            (f64::from(self.rng.next_float()) - 0.5) * 0.2,
            (f64::from(self.rng.next_float()) - 0.5) * 0.2,
            (f64::from(self.rng.next_float()) - 0.5) * 0.2,
        );
        self.velocity += (d / distance + noise) * acceleration;
        self.velocity.y += (t * 0.002).min(0.02);
        let speed = f64::from((self.velocity.length_squared() as f32).sqrt());
        let max = (0.2 + t * 0.05).min(1.2);
        if speed > max {
            self.velocity = self.velocity / speed * max;
        }
    }
}
