use super::*;
use crate::entities::{MobSpecies as M, WorldEntityKind};
use bta_core::rng::JavaRandom;

#[derive(Clone, Copy, PartialEq)]
enum Category {
    Monster,
    Creature,
    Water,
    Ambient,
}
impl Category {
    fn of(k: M) -> Self {
        match k {
            M::Squid => Self::Water,
            M::FireflyCluster | M::Butterfly => Self::Ambient,
            k if (k as u8) < 30 => Self::Monster,
            _ => Self::Creature,
        }
    }
    fn cap(self) -> usize {
        match self {
            Self::Monster => 70,
            Self::Creature => 15,
            Self::Water => 5,
            Self::Ambient => 2,
        }
    }
}
fn species(b: &str, c: Category, r: &mut JavaRandom) -> Option<M> {
    use M::*;
    let nether = b.starts_with("minecraft:nether.");
    let retro = b == "minecraft:overworld.retro";
    let outback = b.contains(".outback");
    let choices: &[(M, i32)] = match c {
        Category::Monster if nether => &[(Ghast, 10), (ZombiePigman, 10)],
        Category::Monster if outback => &[(Spider, 20)],
        Category::Monster if retro => &[
            (Spider, 10),
            (Zombie, 10),
            (Skeleton, 10),
            (Creeper, 10),
            (Slime, 10),
        ],
        Category::Monster => &[
            (Spider, 10),
            (Zombie, 10),
            (ArmoredZombie, 2),
            (Skeleton, 10),
            (Creeper, 10),
            (Slime, 10),
            (Snowman, 2),
        ],
        _ if nether => return None,
        Category::Creature if outback => return None,
        Category::Creature => {
            let wolf = if b.ends_with(".legacy.forest") {
                2
            } else if [
                "overworld.forest",
                "overworld.taiga",
                "overworld.meadow",
                "overworld.boreal_forest",
                "overworld.birch_forest",
                "overworld.seasonal_forest",
            ]
            .iter()
            .any(|n| b.strip_prefix("minecraft:") == Some(*n))
            {
                25
            } else {
                0
            };
            let roll = r.next_int_bounded(if retro { 408 } else { 418 + wolf });
            return Some(match roll {
                0..=101 => Sheep,
                102..=203 => Pig,
                204..=305 => Chicken,
                306..=407 => Cow,
                408..=417 => Deer,
                _ => Wolf,
            });
        }
        Category::Water if retro || outback => return None,
        Category::Water => &[(Squid, 10)],
        Category::Ambient if retro => return None,
        Category::Ambient => &[(FireflyCluster, 10), (Butterfly, 65)],
    };
    let mut n = r.next_int_bounded(choices.iter().map(|(_, v)| v).sum());
    choices.iter().find_map(|&(kind, weight)| {
        n -= weight;
        (n < 0).then_some(kind)
    })
}
/// `MobMonster.canSpawnHere`, which firefly clusters repeat: no block light, a roll
/// against the sky light, then at most light 4. Storms halve that light (WEATHER-09).
fn dark_enough(light: u8, brightness: u8, daylight_spawns: bool, rng: &mut JavaRandom) -> bool {
    light & 15 == 0
        && i32::from(light >> 4) <= rng.next_int_bounded(32)
        && brightness >> u8::from(daylight_spawns) <= 4
}
impl Sim {
    pub(super) fn natural_spawning(&mut self) {
        if !self.rule_or("doMobSpawning", true) {
            return;
        }
        let center = column(self.player.position);
        let mut chunks: Vec<_> = self
            .world
            .loaded_chunks()
            .filter(|c| c.x.abs_diff(center.x) <= 8 && c.z.abs_diff(center.z) <= 8)
            .collect();
        chunks.sort_unstable();
        let mobs: Vec<_> = self.entities.mob_kinds().collect();
        let height = self.world.generator.world_type.height() as i32;
        for cat in [
            Category::Monster,
            Category::Creature,
            Category::Water,
            Category::Ambient,
        ] {
            let hostile = cat == Category::Monster;
            if (hostile && self.world.difficulty == 0)
                || self.world.storage.as_ref().is_some_and(|s| {
                    s.level
                        .spawn_config
                        .get(if hostile { "hostile" } else { "passive" })
                        == Some(&bta_core::nbt::NbtTag::Byte(0))
                })
            {
                continue;
            }
            if mobs.iter().filter(|&&k| Category::of(k) == cat).count()
                > cat.cap() * chunks.len() / 256
            {
                continue;
            }
            for &c in &chunks {
                let p = BlockPos {
                    x: c.x * 16,
                    y: height - 1,
                    z: c.z * 16,
                };
                let Some(biome) = self.world.biome_at(p) else {
                    continue;
                };
                let Some(k) = species(biome, cat, &mut self.spawn_rng) else {
                    continue;
                };
                let start = BlockPos {
                    x: p.x + self.spawn_rng.next_int_bounded(16),
                    y: self.spawn_rng.next_int_bounded(height),
                    z: p.z + self.spawn_rng.next_int_bounded(16),
                };
                if !self.space_for(start, cat) {
                    continue;
                }
                let mut count = 0;
                for _ in 0..3 {
                    let mut q = start;
                    for _ in 0..4 {
                        q.x +=
                            self.spawn_rng.next_int_bounded(6) - self.spawn_rng.next_int_bounded(6);
                        q.y +=
                            self.spawn_rng.next_int_bounded(2) - self.spawn_rng.next_int_bounded(2);
                        q.z +=
                            self.spawn_rng.next_int_bounded(6) - self.spawn_rng.next_int_bounded(6);
                        let pos = DVec3::new(q.x as f64 + 0.5, q.y as f64, q.z as f64 + 0.5);
                        if count >= 4
                            || !self.space_for(q, cat)
                            || !(576.0..=16384.)
                                .contains(&pos.distance_squared(self.player.position))
                            || pos.distance_squared(self.spawn_position) < 576.
                        {
                            continue;
                        }
                        if cat != Category::Water
                            && !self
                                .world
                                .blocks
                                .is_solid(self.world.block(q.offset(Direction::Down)))
                        {
                            continue;
                        }
                        let light = self.world.packed_light(q);
                        let sky = light >> 4;
                        let brightness = sky.saturating_sub(self.sky_darkness(0.)).max(light & 15);
                        let daylight_spawns = self
                            .weather_manager
                            .active_weather()
                            .is_some_and(Weather::mob_daylight_spawns);
                        if (hostile && !self.world.generator.world_type.is_nether()
                            || k == M::FireflyCluster)
                            && !dark_enough(light, brightness, daylight_spawns, &mut self.spawn_rng)
                        {
                            continue;
                        }
                        if k == M::Snowman
                            && self.seasons.season() != seasons::Season::Winter
                            && self.world.biome_at(q) != Some("minecraft:overworld.glacier")
                        {
                            continue;
                        }
                        if k == M::Slime && q.y > 32 {
                            continue;
                        }
                        if cat == Category::Creature
                            && (!matches!(self.world.block(q.offset(Direction::Down)), GRASS | 201)
                                || brightness <= 8)
                        {
                            continue;
                        }
                        if k == M::Butterfly && brightness <= 8 {
                            continue;
                        }
                        let id =
                            self.entities
                                .spawn_extended(WorldEntityKind::Mob(k), pos, DVec3::ZERO);
                        self.entities.spawn_init(&self.world, id);
                        count += 1;
                    }
                }
            }
        }
    }
    fn space_for(&self, p: BlockPos, cat: Category) -> bool {
        self.world.contains(p)
            && if cat == Category::Water {
                matches!(self.world.block(p), FLUID_WATER_STILL | FLUID_WATER_FLOWING)
                    && self.world.meta(p) == 0
            } else {
                self.world.block(p) == AIR
                    && !self
                        .world
                        .blocks
                        .is_collidable(self.world.block(p.offset(Direction::Up)))
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WEATHER-09: the Java rule over every sky light and darkness, with its one roll.
    #[test]
    fn storms_halve_the_light_monsters_accept() {
        for storm in [false, true] {
            for brightness in 0..16 {
                let mut rng = JavaRandom::new(7);
                let limit = if storm { 9 } else { 4 };
                assert_eq!(
                    dark_enough(0, brightness, storm, &mut rng),
                    brightness <= limit,
                    "storm {storm}, light {brightness}"
                );
                assert!(!dark_enough(1, 0, storm, &mut rng), "block light");
            }
        }
        let mut rolls = JavaRandom::new(11);
        let mut rng = JavaRandom::new(11);
        for _ in 0..200 {
            let roll = rolls.next_int_bounded(32);
            assert_eq!(dark_enough(12 << 4, 4, false, &mut rng), 12 <= roll);
        }
    }
}
