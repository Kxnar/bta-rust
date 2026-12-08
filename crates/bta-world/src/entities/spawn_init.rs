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

impl Entities {
    /// `entity.spawnInit()` for a mob that was just spawned with `spawn_extended`.
    pub(crate) fn spawn_init(&mut self, world: &World, id: u64) {
        let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) else {
            return;
        };
        let WorldEntityKind::Mob(mob) = e.state.kind else {
            return;
        };
        match mob {
            MobSpecies::Wolf => {
                // MobWolf.spawnInit: one wolf in 25 carries the dog disc.
                if e.rng.next_int_bounded(25) == 0 {
                    let disc = save_state::write_stack(ItemStack::new(18395, 1), None);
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
            MobSpecies::Spider | MobSpecies::Scorpion => {
                // MobSpider/MobScorpion.spawnInit roll for a skeleton rider. Mobs can't
                // ride mobs here yet, so only the roll is kept for the random's order.
                if world.difficulty > 0 {
                    let _rider = e.rng.next_int_bounded(100 / world.difficulty) == 0;
                }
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

    /// SIM-37: one wolf in 25 spawns carrying the dog disc, rolled from its random.
    #[test]
    fn some_wild_wolves_carry_the_dog_disc() {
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

    /// SIM-35: firefly clusters take their colour from the biome, saved as `colour`.
    #[test]
    fn firefly_clusters_take_the_biome_colour() {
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

    /// SIM-30: armored zombies roll a sword, a break order and breakpoints, and
    /// crossing a breakpoint can shed chainlinks.
    #[test]
    fn armored_zombies_roll_equipment_and_shed_chainlinks() {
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
