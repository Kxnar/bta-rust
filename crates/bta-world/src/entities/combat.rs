use super::*;
use crate::{BlockPos, Player, pathfinding, physics};

impl Entities {
    pub(crate) fn target_entity(
        &self,
        eye: DVec3,
        look: DVec3,
        reach: f64,
    ) -> Option<(u64, WorldEntityKind)> {
        self.list
            .iter()
            .filter_map(|e| {
                if let EntityKind::Passive(k) = e.state.kind {
                    Some((e.state.id, WorldEntityKind::Mob(k.into()), e.bounds()))
                } else {
                    None
                }
            })
            .chain(self.hostiles.iter().map(|e| {
                (
                    e.state.id,
                    WorldEntityKind::Mob(e.state.kind.into()),
                    e.bounds(),
                )
            }))
            .chain(
                self.extra
                    .iter()
                    .map(|e| (e.state.id, e.state.kind, e.ext_bounds())),
            )
            .filter_map(|(id, k, b)| Some((physics::ray_box(eye, look, b, reach)?.0, id, k)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id, k)| (id, k))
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
        fn hit<K>(e: &mut Entity<K>, mob: MobSpecies, damage: i32, push: DVec3) -> bool {
            if e.state.hurt_ticks > 0 {
                return false;
            }
            let hp = e
                .original
                .entry("Health".into())
                .or_insert(Tag::Short(mob.properties().max_health as i16));
            let Tag::Short(h) = hp else { return false };
            *h = h.saturating_sub(damage.min(i32::from(i16::MAX)) as i16);
            e.state.hurt_ticks = 10;
            e.velocity += push;
            *h <= 0
        }
        if mob == MobSpecies::FireflyCluster {
            return false;
        }
        let mut death = None;
        let mut dead = false;
        self.list.retain_mut(|e| {
            if e.state.id == id {
                dead = hit(e, mob, damage, push);
                if dead {
                    death = Some((e.state.position, e.original.clone(), e.rng.next_long()));
                }
                !dead
            } else {
                true
            }
        });
        self.hostiles.retain_mut(|e| {
            if e.state.id == id {
                dead = hit(e, mob, damage, push);
                if dead {
                    death = Some((e.state.position, e.original.clone(), e.rng.next_long()));
                }
                !dead
            } else {
                true
            }
        });
        self.extra.retain_mut(|e| {
            if e.state.id == id {
                dead = hit(e, mob, damage, push);
                if dead {
                    death = Some((e.state.position, e.original.clone(), e.rng.next_long()));
                }
                !dead
            } else {
                true
            }
        });
        if let Some((position, data, seed)) = death {
            let mut r = JavaRandom::new(seed);
            let size = match data.get("Size") {
                Some(Tag::Int(n)) => n.saturating_add(1).clamp(1, 4),
                _ => 1,
            };
            if mob == MobSpecies::Slime && size > 1 {
                for j in 0..1 + r.next_int_bounded(4) {
                    let offset = DVec3::new(
                        (f64::from(j % 2) - 0.5) * f64::from(size) / 4.,
                        0.5,
                        (f64::from(j / 2) - 0.5) * f64::from(size) / 4.,
                    );
                    let id = self.spawn_extended(
                        WorldEntityKind::Mob(mob),
                        position + offset,
                        DVec3::ZERO,
                    );
                    let d = self.data_mut(id).unwrap();
                    d.insert("Size".into(), Tag::Int(size / 2 - 1));
                    d.insert("Health".into(), Tag::Short((size / 2 * size / 2) as i16));
                }
            } else {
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
                            EntityKind::Dropped(ItemStack { id, meta, count: 1 }),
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
        dead
    }
    pub(crate) fn deflect(&mut self, id: u64, dir: DVec3) {
        if let Some(e) = self
            .extra
            .iter_mut()
            .find(|e| e.state.id == id && e.state.kind == WorldEntityKind::Fireball)
        {
            e.velocity = dir * 2.;
            e.original.insert("BtaRustOwner".into(), Tag::Long(0));
            e.age = 0;
        }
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
                || player.creative
                || player.dead
            {
                return true;
            }
            let a = species.properties();
            let head = pose_pos + DVec3::Y * f64::from(a.height * 0.85);
            let to = player.eye() - head;
            let visible = physics::raycast_block(w, head, to, to.length()).is_none();
            let bp = |v: DVec3| BlockPos {
                x: v.x.floor() as i32,
                y: v.y.floor() as i32,
                z: v.z.floor() as i32,
            };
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
                    let accel = if grounded { 0.08 } else { 0.02 };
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
            } else if visible && cooldown == 0 {
                let projectile = match species {
                    MobSpecies::Skeleton if range < 10. => Some((WorldEntityKind::Arrow, 30)),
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
                    || player.creative
                    || player.dead)
            {
                e.wander_step();
            }
            retained
        });
        self.extra.retain_mut(|e| {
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
            self.data_mut(id)
                .unwrap()
                .insert("BtaRustOwner".into(), Tag::Long(owner as i64));
        }
        blasts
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
            if !w.has_chunk(crate::sim::column(pos)) {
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
