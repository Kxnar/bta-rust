//! `Mob.spawnInit`: what natural spawning, spawners and `/summon` add to a new mob.

use super::*;

/// `MobFireflyCluster.FireflyColor`: the first colour whose biomes contain `biome`.
pub(crate) fn firefly_colour(biome: Option<&str>) -> i8 {
    match biome.unwrap_or("") {
        "minecraft:overworld.rainforest"
        | "minecraft:overworld.swampland"
        | "minecraft:overworld.forest"
        | "minecraft:overworld.seasonal_forest" => 0,
        "minecraft:overworld.desert"
        | "minecraft:overworld.outback"
        | "minecraft:overworld.outback.grassy"
        | "minecraft:overworld.caatinga"
        | "minecraft:overworld.caatinga.plains" => 1,
        "minecraft:overworld.taiga"
        | "minecraft:overworld.tundra"
        | "minecraft:overworld.boreal_forest"
        | "minecraft:overworld.glacier"
        | "minecraft:drift.drift" => 2,
        "minecraft:nether.crag"
        | "minecraft:nether.shelf"
        | "minecraft:nether.sulfur_pools"
        | "minecraft:nether.volcanic_islands"
        | "minecraft:nether.crystal_forest"
        | "minecraft:nether.crystal_plains"
        | "minecraft:nether.old_world"
        | "minecraft:nether.old_world.desert" => 3,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Jockey {
    pub(super) mount: u64,
    yaw_delta: f64,
}

impl Entity<HostileKind> {
    pub(super) fn position_jockey(&mut self, extra: &[Entity<WorldEntityKind>]) {
        let Some(ride) = self.jockey.as_mut() else {
            return;
        };
        let Some(mount) = extra.iter().find(|e| e.state.id == ride.mount) else {
            self.jockey = None;
            return;
        };
        let WorldEntityKind::Mob(species) = mount.state.kind else {
            return;
        };
        self.state.position = mount.state.position;
        if mount.dying() {
            self.jockey = None;
            return;
        }
        self.state.position.y += f64::from(species.properties().height) * 0.75 - 0.5;
        // Entity.rideTick carries unused mount rotation into the next tick.
        if let Some(previous) = &mount.previous {
            let yaw = f64::from(mount.state.yaw) - f64::from(previous.yaw);
            ride.yaw_delta = (ride.yaw_delta + yaw + 180.).rem_euclid(360.) - 180.;
            let turn = (ride.yaw_delta * 0.5).clamp(-10., 10.);
            ride.yaw_delta -= turn;
            self.state.yaw = (f64::from(self.state.yaw) + turn) as f32;
        }
    }
}

impl Entities {
    pub(crate) fn set_spawn_yaw(&mut self, id: u64, yaw: f32) {
        macro_rules! rotate {
            ($group:expr) => {
                if let Some(e) = $group.last_mut().filter(|e| e.state.id == id) {
                    e.state.yaw = yaw;
                    e.state.body_yaw = yaw;
                    e.state.head_yaw = yaw;
                    return;
                }
            };
        }
        rotate!(self.list);
        rotate!(self.hostiles);
        self.set_extra_yaw(id, yaw);
    }
    /// `entity.spawnInit()` for a mob that was just spawned with `spawn_extended`.
    pub(crate) fn spawn_init(&mut self, world: &World, id: u64) {
        let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) else {
            return;
        };
        let WorldEntityKind::Mob(mob) = e.state.kind else {
            return;
        };
        match mob {
            MobSpecies::Spider | MobSpecies::Scorpion => {
                if world.difficulty > 0 && e.rng.next_int_bounded(100 / world.difficulty) == 0 {
                    let (pos, yaw) = (e.state.position, e.state.yaw);
                    let rider = self.spawn_extended(
                        WorldEntityKind::Mob(MobSpecies::Skeleton),
                        pos,
                        DVec3::ZERO,
                    );
                    self.set_spawn_yaw(rider, yaw);
                    self.hostiles.last_mut().unwrap().jockey = Some(Jockey {
                        mount: id,
                        yaw_delta: 0.,
                    });
                }
            }
            MobSpecies::Wolf => {
                // MobWolf.spawnInit: one wolf in 25 carries the dog disc.
                if e.rng.next_int_bounded(25) == 0 {
                    let disc = save_state::write_stack(ItemStack::new(18395, 1));
                    e.original.insert("HeldItem".into(), Tag::Compound(disc));
                }
            }
            MobSpecies::FireflyCluster => {
                let p = e.state.position;
                let at = crate::BlockPos {
                    x: p.x as i32,
                    y: p.y as i32,
                    z: p.z as i32,
                };
                let colour = firefly_colour(world.biome_at(at));
                e.original.insert("colour".into(), Tag::Byte(colour));
            }
            MobSpecies::ArmoredZombie => {
                // MobZombieArmored.spawnInit uses a fresh unseeded Random; this one is
                // seeded from the entity id to keep replays repeatable.
                let mut rand = JavaRandom::new(id as i64 ^ 0x5DEECE66D);
                let sword = rand.next_int_bounded(5) == 0;
                let mut pieces = vec![0, 1, 2, 3];
                let mut order = 0i16;
                for i in 0..4 {
                    let piece = pieces.remove(rand.next_int_bounded(pieces.len() as i32) as usize);
                    order |= (piece as i16) << (2 * i);
                }
                let mut points = 0i32;
                for i in 0..4 {
                    points |= (30 - 10 * i + rand.next_int_bounded(10)) << (6 * i);
                }
                e.original.insert("breakpoints".into(), Tag::Int(points));
                e.original.insert("breakorder".into(), Tag::Short(order));
                e.original
                    .insert("hasSword".into(), Tag::Byte(i8::from(sword)));
            }
            _ => {}
        }
    }
}

impl<K> Entity<K> {
    /// The end of `MobZombieArmored.hurt`: each armor breakpoint crossed by this hit
    /// sheds up to one chainlink, scattered from the zombie's random.
    pub(super) fn shed_chainlinks(&mut self, before: i32, after: i32) {
        let points = match self.original.get("breakpoints") {
            Some(Tag::Int(v)) => *v,
            _ => 0,
        };
        for j in 0..4 {
            let point = (points >> (6 * j)) & 0x3F;
            if after > point || before <= point {
                continue;
            }
            for _ in 0..self.rng.next_int_bounded(2) {
                let y = f64::from(self.rng.next_float() * 0.05);
                let x = f64::from((self.rng.next_float() - self.rng.next_float()) * 0.1);
                let z = f64::from((self.rng.next_float() - self.rng.next_float()) * 0.1);
                self.shed
                    .push((self.state.position + DVec3::Y, DVec3::new(x, 0.2 + y, z)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkPos, WorldType};

    fn flat() -> World {
        let mut w = World::new(12345, WorldType::Flat);
        w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
        w
    }
    fn spawn(mobs: &mut Entities, world: &World, mob: MobSpecies) -> u64 {
        let id = mobs.spawn_extended(
            WorldEntityKind::Mob(mob),
            DVec3::new(3.5, 7., 3.5),
            DVec3::ZERO,
        );
        mobs.spawn_init(world, id);
        id
    }

    #[test]
    fn mob_spawn_equipment_riders_and_biome_init() {
        {
            let mut world = flat();
            for (kind, height) in [
                (MobSpecies::Spider, 25.174999982118607),
                (MobSpecies::Scorpion, 24.650000002235174),
            ] {
                for (difficulty, seeds, expected) in [
                    (0, 64, &[][..]),
                    (1, 64, &[18, 61]),
                    (2, 64, &[18, 61]),
                    (
                        3,
                        512,
                        &[
                            0, 38, 49, 104, 169, 207, 222, 268, 287, 359, 374, 420, 439, 469, 494,
                        ],
                    ),
                ] {
                    world.difficulty = difficulty;
                    for seed in 0..seeds {
                        let mut mobs = Entities::default();
                        let pos = DVec3::new(8.5, 25., 8.5);
                        let id = mobs.spawn_extended(WorldEntityKind::Mob(kind), pos, DVec3::ZERO);
                        mobs.extra[0].rng = JavaRandom::new(seed);
                        mobs.spawn_init(&world, id);
                        assert_eq!(
                            !mobs.hostiles.is_empty(),
                            expected.contains(&seed),
                            "{kind:?} {difficulty} {seed}"
                        );
                        if !mobs.hostiles.is_empty() {
                            mobs.begin_tick();
                            mobs.extra[0].state.position.x += 1.;
                            mobs.extra[0].state.yaw = 50.;
                            let rider = &mut mobs.hostiles[0];
                            assert_eq!(rider.state.kind, HostileKind::Skeleton);
                            rider.position_jockey(&mobs.extra);
                            assert_eq!(rider.state.position, DVec3::new(9.5, height, 8.5));
                            assert_eq!(rider.state.yaw, 10.);
                            rider.position_jockey(&[]);
                            assert!(rider.jockey.is_none());
                        }
                    }
                }
            }
        }
        {
            let world = flat();
            let mut mobs = Entities::default();
            let mut carrying = 0;
            for _ in 0..500 {
                let id = mobs.spawn_extended(
                    WorldEntityKind::Mob(MobSpecies::Wolf),
                    DVec3::new(3.5, 7., 3.5),
                    DVec3::ZERO,
                );
                let mut rng = mobs.extra.last().unwrap().rng.clone();
                let expect = rng.next_int_bounded(25) == 0;
                mobs.spawn_init(&world, id);
                let held = mobs.extra.last().unwrap().original.get("HeldItem");
                assert_eq!(
                    held.and_then(save_state::stack),
                    expect.then(|| ItemStack::new(18395, 1))
                );
                carrying += usize::from(expect);
            }
            assert!((5..40).contains(&carrying), "{carrying}");
        }
        {
            assert_eq!(firefly_colour(Some("minecraft:overworld.taiga")), 2);
            assert_eq!(firefly_colour(Some("minecraft:overworld.desert")), 1);
            assert_eq!(firefly_colour(Some("minecraft:nether.crag")), 3);
            assert_eq!(firefly_colour(Some("minecraft:overworld.swampland")), 0);
            assert_eq!(firefly_colour(Some("minecraft:overworld.plains")), 0);
            let world = flat();
            let mut mobs = Entities::default();
            spawn(&mut mobs, &world, MobSpecies::FireflyCluster);
            let biome = world.biome_at(crate::BlockPos { x: 3, y: 7, z: 3 });
            assert_eq!(
                mobs.extra[0].original.get("colour"),
                Some(&Tag::Byte(firefly_colour(biome)))
            );
        }
        {
            let world = flat();
            let mut mobs = Entities::default();
            let mut swords = 0;
            for _ in 0..200 {
                spawn(&mut mobs, &world, MobSpecies::ArmoredZombie);
                let d = &mobs.extra.last().unwrap().original;
                let Some(Tag::Int(points)) = d.get("breakpoints") else {
                    panic!("no breakpoints")
                };
                for i in 0..4 {
                    let point = (points >> (6 * i)) & 0x3F;
                    assert!((30 - 10 * i..40 - 10 * i).contains(&point));
                }
                let Some(Tag::Short(order)) = d.get("breakorder") else {
                    panic!("no break order")
                };
                let mut seen: Vec<_> = (0..4).map(|i| (order >> (2 * i)) & 3).collect();
                seen.sort();
                assert_eq!(seen, [0, 1, 2, 3]);
                swords += usize::from(d.get("hasSword") == Some(&Tag::Byte(1)));
            }
            assert!((15..70).contains(&swords), "{swords}");

            // Bring one from 40 health to 1: every breakpoint is crossed.
            let id = mobs.extra[0].state.id;
            let mut links = 0;
            for _ in 0..20 {
                mobs.extra[0]
                    .original
                    .insert("Health".into(), Tag::Short(40));
                mobs.extra[0].hearts_flash = 0;
                let before = mobs.list.len();
                mobs.hurt_actor_with(
                    id,
                    MobSpecies::ArmoredZombie,
                    Hurt::environment(39, Some(DamageType::Drown)),
                );
                let dropped = &mobs.list[before..];
                assert!(dropped.len() <= 4);
                assert!(
                    dropped
                        .iter()
                        .all(|e| e.state.kind == EntityKind::Dropped(ItemStack::new(16503, 1)))
                );
                links += dropped.len();
            }
            assert!(links > 0);
        }
    }
}
