//! Which entities tick, when mobs despawn, and the life of firefly clusters.

use super::*;
use crate::{BlockPos, ChunkPos};

/// `World.updateEntityWithOptionalForce` needs every column within 32 blocks.
const TICK_MARGIN: i32 = 32;
/// `MobFireflyCluster.maxLifetime`.
const FIREFLY_LIFETIME: i32 = 12000;
const FIREFLY_SLOW_UPDATE: i32 = 500;

impl<K> Entity<K> {
    /// `Mob.nickname` is not empty.
    pub(super) fn named(&self) -> bool {
        matches!(self.original.get("Nickname"), Some(Tag::String(n)) if !n.is_empty())
    }
    /// `Mob.canDespawn` and the pig and wolf overrides.
    fn can_despawn(&self, mob: MobSpecies) -> bool {
        !self.named()
            && match mob {
                MobSpecies::Pig => self.original.get("Saddle") != Some(&Tag::Byte(1)),
                MobSpecies::Wolf => !tamed_wolf(&self.original),
                _ => true,
            }
    }
    /// `Mob.tryToDespawn`: whether the mob stays.
    fn stays(&mut self, mob: MobSpecies, player: DVec3) -> bool {
        if !self.can_despawn(mob) {
            return true;
        }
        let d = self.state.position.distance_squared(player);
        if d > 16384. {
            return false;
        }
        if self.idle > 600 && self.rng.next_int_bounded(800) == 0 {
            if d >= 1024. {
                return false;
            }
            self.idle = 0;
        }
        true
    }
    /// The despawn part of each species' `updateAI`: whether the mob stays.
    fn age_mob(&mut self, world: &World, env: &MobEnv, mob: MobSpecies, player: DVec3) -> bool {
        use MobSpecies::*;
        let monster = matches!(
            mob,
            Zombie
                | ArmoredZombie
                | ZombiePigman
                | Creeper
                | Skeleton
                | Spider
                | Giant
                | Snowman
                | Scorpion
        );
        if monster
            && env.brightness(world, BlockPos::from_coords(self.state.position.to_array())) > 0.5
        {
            // MobMonster.onLivingUpdate.
            self.idle = self.idle.saturating_add(2);
        }
        if self.dying() || self.no_ai() {
            return true;
        }
        match mob {
            // MobFireflyCluster.updateAI is empty.
            FireflyCluster => return true,
            // These call tryToDespawn without counting their age.
            Squid | Ghast | Slime => {}
            _ => {
                // MobPathfinder.updateAI leaves Mob.updateAI out while it follows a path.
                if mob != Butterfly && self.original.get("BtaRustMoving") == Some(&Tag::Byte(1)) {
                    return true;
                }
                self.idle = self.idle.saturating_add(1);
            }
        }
        self.stays(mob, player)
    }
}

impl Entities {
    /// Decides which entities tick this time, and despawns mobs as
    /// `World.updateEntityWithOptionalForce` and `Mob.updateAI` do.
    pub(crate) fn tick_residency(
        &mut self,
        world: &World,
        env: &MobEnv,
        player: DVec3,
        mounted: Option<u64>,
    ) {
        // Entities cluster in few chunks, and the corner cells decide the span.
        let mut spans = rustc_hash::FxHashMap::<(i32, i32, i32, i32), bool>::default();
        let mut outside = |p: DVec3| {
            let span = |v: f64| {
                let v = v.floor() as i32;
                ((v - TICK_MARGIN) >> 4, (v + TICK_MARGIN) >> 4)
            };
            let ((x0, x1), (z0, z1)) = (span(p.x), span(p.z));
            *spans.entry((x0, x1, z0, z1)).or_insert_with(|| {
                (x0..=x1).any(|x| (z0..=z1).any(|z| !world.has_chunk(ChunkPos { x, z })))
            })
        };
        macro_rules! group {
            ($group:expr, $species:expr) => {
                $group.retain_mut(|e| {
                    e.asleep = mounted != Some(e.state.id) && outside(e.state.position);
                    let Some(mob) = $species(&e.state.kind) else {
                        return true;
                    };
                    if mounted == Some(e.state.id) {
                        return true;
                    }
                    if e.asleep {
                        e.stays(mob, player)
                    } else {
                        e.age_mob(world, env, mob, player)
                    }
                })
            };
        }
        group!(self.list, |k: &EntityKind| match k {
            EntityKind::Passive(k) => Some(MobSpecies::from(*k)),
            _ => None,
        });
        group!(self.hostiles, |k: &HostileKind| Some(MobSpecies::from(*k)));
        group!(self.extra, |k: &WorldEntityKind| match k {
            WorldEntityKind::Mob(k) => Some(*k),
            _ => None,
        });
    }
    /// `!World.checkIfAABBIsClear`: an entity with `blocksBuilding` that is not a
    /// firefly cluster overlaps `bounds`.
    pub(crate) fn blocks_building(&self, bounds: &Aabb) -> bool {
        self.mob_bounds().any(|other| bounds.intersects(&other))
            || self.extra.iter().any(|e| {
                matches!(
                    e.state.kind,
                    WorldEntityKind::Mob(_)
                        | WorldEntityKind::PrimedTnt
                        | WorldEntityKind::Boat
                        | WorldEntityKind::Minecart
                        | WorldEntityKind::FallingBlock
                ) && e.state.kind != WorldEntityKind::Mob(MobSpecies::FireflyCluster)
                    && bounds.intersects(&e.ext_bounds())
            })
    }
    /// `World.getEntitiesWithinRadius(...).size()` for an extended species.
    pub(crate) fn count_near(&self, mob: MobSpecies, center: DVec3, radius: f64) -> usize {
        self.extra
            .iter()
            .filter(|e| {
                e.state.kind == WorldEntityKind::Mob(mob)
                    && e.state.position.distance_squared(center) <= radius * radius
            })
            .count()
    }
    /// Gives a naturally spawned mob what its spawner already rolled: the yaw, and
    /// a firefly cluster's size and slow-update cooldown.
    pub(crate) fn place_natural(&mut self, id: u64, yaw: f32, cluster: Option<(i32, i32)>) {
        if let Some(e) = self.list.iter_mut().find(|e| e.state.id == id) {
            e.state.yaw = yaw;
        } else if let Some(e) = self.hostiles.iter_mut().find(|e| e.state.id == id) {
            e.state.yaw = yaw;
        } else if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) {
            e.state.yaw = yaw;
            if let Some((size, cooldown)) = cluster {
                e.original.insert("ClusterSize".into(), Tag::Int(size));
                e.slow_update = Some(cooldown);
            }
        }
    }
    /// `MobFireflyCluster.tick` after the shared mob tick: age, merging, growth,
    /// the biome's colour, and removal by day, when empty or past 12,000 ticks.
    pub(crate) fn tick_fireflies(&mut self, world: &World, env: &MobEnv, rng: &mut JavaRandom) {
        let firefly = WorldEntityKind::Mob(MobSpecies::FireflyCluster);
        let mut gone = Vec::new();
        for i in 0..self.extra.len() {
            let e = &mut self.extra[i];
            if e.state.kind != firefly || e.asleep || gone.contains(&i) {
                continue;
            }
            let age = int(&e.original, "FireflyAge").saturating_add(1);
            e.original.insert("FireflyAge".into(), Tag::Int(age));
            let cooldown = e
                .slow_update
                .unwrap_or_else(|| rng.next_int_bounded(FIREFLY_SLOW_UPDATE))
                - 1;
            e.slow_update = Some(cooldown);
            if cooldown <= 0 {
                e.slow_update = Some(FIREFLY_SLOW_UPDATE);
                self.merge_fireflies(i, rng, &mut gone);
                if !gone.contains(&i) {
                    self.extra[i].expand_cluster(world);
                }
                let e = &mut self.extra[i];
                let at = BlockPos::from_coords(e.state.position.to_array());
                let colour = spawn_init::firefly_colour(world.biome_at(at));
                e.original.insert("colour".into(), Tag::Byte(colour));
            }
            let e = &self.extra[i];
            if firefly_count(&e.original) <= 0
                || !world.generator.world_type.has_ceiling() && env.daytime()
                || age > FIREFLY_LIFETIME
            {
                gone.push(i);
            }
        }
        if !gone.is_empty() {
            let mut i = 0;
            self.extra.retain(|_| {
                i += 1;
                !gone.contains(&(i - 1))
            });
        }
    }
    /// `MobFireflyCluster.merge` for the cluster at `index`.
    fn merge_fireflies(&mut self, index: usize, rng: &mut JavaRandom, gone: &mut Vec<usize>) {
        let b = self.extra[index].ext_bounds();
        let reach = Aabb {
            min_x: b.min_x - 2.,
            min_y: b.min_y - 2.,
            min_z: b.min_z - 2.,
            max_x: b.max_x + 2.,
            max_y: b.max_y + 2.,
            max_z: b.max_z + 2.,
        };
        for other in 0..self.extra.len() {
            let (me, e) = (&self.extra[index], &self.extra[other]);
            if other == index
                || e.state.kind != me.state.kind
                || gone.contains(&other)
                || e.original.get("colour") != me.original.get("colour")
                || !reach.intersects(&e.ext_bounds())
            {
                continue;
            }
            let (mine, theirs) = (firefly_count(&me.original), firefly_count(&e.original));
            let into_other = theirs > mine || theirs == mine && rng.next_int_bounded(2) == 1;
            if mine + theirs >= 64 {
                continue;
            }
            let (from, to) = if into_other {
                (index, other)
            } else {
                (other, index)
            };
            self.extra[to]
                .original
                .insert("FireflyCount".into(), Tag::Int(mine + theirs));
            gone.push(from);
            if into_other {
                return;
            }
        }
    }
}

impl Entity<WorldEntityKind> {
    /// `MobFireflyCluster.expandIfPossible`.
    fn expand_cluster(&mut self, world: &World) {
        let size = int(&self.original, "ClusterSize") & 0xFF;
        if size >= 6 {
            return;
        }
        self.original
            .insert("ClusterSize".into(), Tag::Int(size + 1));
        if !crate::physics::obstacles(world, self.ext_bounds()).is_empty() {
            self.original.insert("ClusterSize".into(), Tag::Int(size));
        }
    }
}

fn int(data: &Compound, key: &str) -> i32 {
    match data.get(key) {
        Some(Tag::Int(n)) => *n,
        _ => 0,
    }
}
/// `getFireflyCount`, which reads the synched byte back unsigned.
fn firefly_count(data: &Compound) -> i32 {
    int(data, "FireflyCount") & 0xFF
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Weather, WorldType};

    fn world(radius: i32) -> World {
        let mut w = World::new(12345, WorldType::Flat);
        for x in -radius..=radius {
            for z in -radius..=radius {
                w.ensure_chunk(ChunkPos { x, z }).unwrap();
            }
        }
        w
    }
    fn env(sky_darkness: u8) -> MobEnv {
        MobEnv {
            sky_darkness,
            weather: Weather::Clear,
            weather_power: 0.,
            has_sky: true,
            nether: false,
        }
    }
    fn spawn(e: &mut Entities, mob: MobSpecies, at: DVec3) -> u64 {
        e.spawn_extended(WorldEntityKind::Mob(mob), at, DVec3::ZERO)
    }
    fn set(e: &mut Entities, id: u64, key: &str, value: Tag) {
        let data = e.list.iter_mut().map(|e| (e.state.id, &mut e.original));
        let data = data.chain(e.extra.iter_mut().map(|e| (e.state.id, &mut e.original)));
        data.into_iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1
            .insert(key.into(), value);
    }
    fn alive(e: &Entities) -> usize {
        e.list.len() + e.hostiles.len() + e.extra.len()
    }

    /// WORLD-25: past 128 blocks unnamed mobs go at once, also passive ones, while
    /// named mobs, saddled pigs and tamed wolves stay.
    #[test]
    fn far_mobs_despawn_unless_kept() {
        let w = world(2);
        let at = DVec3::new(0.5, 4., 0.5);
        let mut e = Entities::default();
        let cow = spawn(&mut e, MobSpecies::Cow, at);
        let pig = spawn(&mut e, MobSpecies::Pig, at);
        spawn(&mut e, MobSpecies::Zombie, at);
        let wolf = spawn(&mut e, MobSpecies::Wolf, at);
        spawn(&mut e, MobSpecies::Squid, at);
        e.tick_residency(&w, &env(11), at + DVec3::X * 127., None);
        assert_eq!(alive(&e), 5);
        set(&mut e, cow, "Nickname", Tag::String("Bess".into()));
        set(&mut e, pig, "Saddle", Tag::Byte(1));
        set(&mut e, wolf, "BtaRustTamed", Tag::Byte(1));
        e.tick_residency(&w, &env(11), at + DVec3::X * 129., None);
        assert_eq!(alive(&e), 3);
        assert!(e.hostiles.is_empty());
    }

    /// WORLD-25: after 600 idle ticks a mob outside 32 blocks rolls one in 800, and
    /// one inside 32 blocks starts over. A hurt also starts the count again.
    #[test]
    fn idle_mobs_roll_to_despawn() {
        let w = world(2);
        let at = DVec3::new(0.5, 4., 0.5);
        let run = |distance: f64| {
            let mut e = Entities::default();
            for _ in 0..200 {
                spawn(&mut e, MobSpecies::Butterfly, at);
            }
            for _ in 0..600 {
                e.tick_residency(&w, &env(11), at + DVec3::X * distance, None);
            }
            assert_eq!(e.extra.len(), 200);
            for _ in 0..400 {
                e.tick_residency(&w, &env(11), at + DVec3::X * distance, None);
            }
            e
        };
        // 200 * (1 - (799/800)^400) is about 79.
        let far = run(40.).extra.len();
        assert!((90..155).contains(&far), "{far}");
        let near = run(20.);
        assert_eq!(near.extra.len(), 200);
        assert!(near.extra.iter().any(|e| e.idle < 400));

        let mut e = Entities::default();
        let id = spawn(&mut e, MobSpecies::Cow, at);
        e.list[0].idle = 500;
        e.hurt_actor_with(id, MobSpecies::Cow, Hurt::environment(1, None));
        assert_eq!(e.list[0].idle, 0);
    }

    /// WORLD-24: without every chunk within 32 blocks, nothing ticks, but mobs
    /// still despawn.
    #[test]
    fn entities_near_unloaded_chunks_wait() {
        let w = world(2);
        let reg = crate::inventory::fallback_registry();
        // Chunks -2..=2 cover columns -32..=47, so 15.5 + 32 fits and 16.5 + 32 does not.
        for (x, asleep) in [(0.5, false), (15.5, false), (16.5, true), (-0.5, true)] {
            let at = DVec3::new(x, 60., 8.5);
            let mut e = Entities::default();
            spawn(&mut e, MobSpecies::Cow, at);
            spawn(&mut e, MobSpecies::Zombie, at);
            e.spawn(EntityKind::Dropped(ItemStack::new(1, 1)), at, DVec3::ZERO);
            e.tick_residency(&w, &env(11), at, None);
            for _ in 0..2 {
                e.living_tick(&w, &env(11));
                e.tick(&w, DVec3::splat(1e6), &mut Inventory::default(), &reg);
            }
            for y in e
                .list
                .iter()
                .map(|e| e.state.position.y)
                .chain(e.hostiles.iter().map(|e| e.state.position.y))
            {
                assert_eq!(y == 60., asleep, "{x}");
            }
            assert_eq!(e.list[1].age, if asleep { 0 } else { 2 });
            e.tick_residency(&w, &env(11), at + DVec3::X * 200., None);
            // Walking mobs may put it off, as Mob.updateAI does not run on a path.
            assert!(!asleep || alive(&e) == 1, "only the item stays");
        }
    }

    /// WORLD-23: below y -64 a mob takes four damage through the hurt window, while
    /// other entities are removed at once.
    #[test]
    fn the_void_hurts_mobs_over_time() {
        let w = world(2);
        let at = DVec3::new(8.5, -65., 8.5);
        let mut e = Entities::default();
        let id = spawn(&mut e, MobSpecies::Cow, at);
        let health = |e: &Entities| e.list[0].original.get("Health").cloned();
        let mut seen = Vec::new();
        for _ in 0..21 {
            e.living_tick(&w, &env(11));
            seen.push(health(&e).unwrap());
        }
        // 10 hearts-points: 4 at once, then 4 each time the window half closes.
        assert_eq!(seen[0], Tag::Short(6));
        assert_eq!(seen[9], Tag::Short(6));
        assert_eq!(seen[10], Tag::Short(2));
        assert_eq!(seen[20], Tag::Short(-2));
        assert!(e.list[0].state.id == id && e.list[0].dying());
    }

    /// SPAWN-08: clusters leave by day, when empty and past 12,000 ticks.
    #[test]
    fn firefly_clusters_expire() {
        let w = world(2);
        let at = DVec3::new(8.5, 20., 8.5);
        let mut rng = JavaRandom::new(1);
        let left = |darkness, key: &str, value| {
            let mut e = Entities::default();
            let id = spawn(&mut e, MobSpecies::FireflyCluster, at);
            if !key.is_empty() {
                set(&mut e, id, key, Tag::Int(value));
            }
            e.tick_fireflies(&w, &env(darkness), &mut rng);
            e.extra.len()
        };
        let mut left = left;
        assert_eq!(left(11, "", 0), 1);
        assert_eq!(left(4, "", 0), 1);
        assert_eq!(left(3, "", 0), 0);
        assert_eq!(left(11, "FireflyCount", 0), 0);
        assert_eq!(left(11, "FireflyAge", 11999), 1);
        assert_eq!(left(11, "FireflyAge", 12000), 0);
    }

    /// SPAWN-08: the slow update merges same-coloured neighbours whose sum stays
    /// under 64, grows the cluster and takes the biome's colour.
    #[test]
    fn firefly_clusters_merge_and_grow() {
        let w = world(2);
        let at = DVec3::new(8.5, 20., 8.5);
        let mut rng = JavaRandom::new(1);
        let mut run = |counts: [i32; 2], colours: [i8; 2], gap: f64| {
            let mut e = Entities::default();
            for i in 0..2 {
                let p = at + DVec3::X * (gap * i as f64);
                let id = spawn(&mut e, MobSpecies::FireflyCluster, p);
                set(&mut e, id, "FireflyCount", Tag::Int(counts[i]));
                set(&mut e, id, "ClusterSize", Tag::Int(0));
                set(&mut e, id, "colour", Tag::Byte(colours[i]));
                e.extra[i].slow_update = Some(if i == 0 { 1 } else { 400 });
            }
            e.tick_fireflies(&w, &env(11), &mut rng);
            e
        };
        let data = |e: &Entities, i: usize, k| int(&e.extra[i].original, k);
        // The larger cluster wins, whichever one runs the update.
        let e = run([10, 5], [0, 0], 1.5);
        assert_eq!((e.extra.len(), data(&e, 0, "FireflyCount")), (1, 15));
        assert_eq!(data(&e, 0, "ClusterSize"), 1);
        assert_eq!(e.extra[0].slow_update, Some(500));
        let e = run([5, 10], [0, 0], 1.5);
        assert_eq!((e.extra.len(), data(&e, 0, "FireflyCount")), (1, 15));
        assert_eq!(e.extra[0].slow_update, Some(399));
        assert_eq!(run([32, 32], [0, 0], 1.5).extra.len(), 2);
        assert_eq!(run([5, 10], [0, 1], 1.5).extra.len(), 2);
        assert_eq!(run([5, 10], [0, 0], 3.).extra.len(), 2);
        // Flat worlds have no firefly biome, so clusters turn green.
        let e = run([5, 10], [2, 1], 1.5);
        assert_eq!(e.extra[0].original.get("colour"), Some(&Tag::Byte(0)));
    }
}
