use super::*;
use crate::entities::{MobEnv, MobSpecies as M, WorldEntityKind};
use crate::weather::Weather;
use crate::world::BlockCursor;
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
/// What `Biome.getSpawnableList` depends on.
#[derive(Clone, Copy)]
pub(crate) struct SpawnBiome {
    nether: bool,
    drift: bool,
    retro: bool,
    outback: bool,
    /// The wolf's weight.
    wolf: i32,
}
impl SpawnBiome {
    pub(crate) fn of(b: &str) -> Self {
        const WOLVES: [&str; 6] = [
            "minecraft:overworld.forest",
            "minecraft:overworld.taiga",
            "minecraft:overworld.meadow",
            "minecraft:overworld.boreal_forest",
            "minecraft:overworld.birch_forest",
            "minecraft:overworld.seasonal_forest",
        ];
        Self {
            nether: b.starts_with("minecraft:nether."),
            drift: b == "minecraft:drift.drift",
            retro: b == "minecraft:overworld.retro",
            outback: b.contains(".outback"),
            wolf: if b.ends_with(".legacy.forest") {
                2
            } else if WOLVES.contains(&b) {
                25
            } else {
                0
            },
        }
    }
}
fn species(biome: SpawnBiome, c: Category, r: &mut JavaRandom) -> Option<M> {
    use M::*;
    let SpawnBiome {
        nether,
        drift,
        retro,
        outback,
        wolf,
    } = biome;
    let choices: &[(M, i32)] = match c {
        _ if drift => {
            return match c {
                // BiomeDrift lists one chicken entry and keeps the default ambient list.
                Category::Creature => {
                    r.next_int_bounded(10);
                    Some(Chicken)
                }
                Category::Ambient => Some(if r.next_int_bounded(75) < 10 {
                    FireflyCluster
                } else {
                    Butterfly
                }),
                _ => None,
            };
        }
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
/// `BlockLogic.suffocatesEntities`: a solid blocking material on a cube-shaped
/// block, or a class that always answers true (path, farmland, perma-ice, conduit).
pub(super) fn suffocates(world: &World, p: BlockPos) -> bool {
    suffocating(world.block(p), || world.meta(p))
}
fn suffocating(id: u16, meta: impl FnOnce() -> u8) -> bool {
    match id {
        140..=159 => meta() & 3 == 1,
        1..=7
        | 10..=18
        | 20..=21
        | 30
        | 40..=46
        | 50..=51
        | 100
        | 110
        | 120..=137
        | 180
        | 200..=202
        | 210
        | 220..=222
        | 225..=226
        | 230..=233
        | 240..=243
        | 250..=251
        | 260..=261
        | 280..=287
        | 350..=354
        | 360..=364
        | 370..=374
        | 380..=384
        | 390..=394
        | 400..=404
        | 410..=414
        | 420..=422
        | 430..=440
        | 530
        | 560..=561
        | 650
        | 660..=663
        | 670..=671
        | 680..=683
        | 700
        | 731
        | 740..=741
        | 760
        | 771..=772
        | 780
        | 790..=793
        | 800..=807
        | 810..=811
        | 820..=822
        | 824
        | 826..=827
        | 850..=853
        | 860..=867
        | 910
        | 998..=1009
        | 1025
        | 1032..=1037
        | 1040..=1041
        | 1065
        | 1070..=1072
        | 1085..=1087
        | 1089..=1090
        | 1092
        | 1098 => true,
        _ => false,
    }
}
/// `BlockTags.PASSIVE_MOBS_SPAWN`.
fn passive_floor(id: u16) -> bool {
    matches!(id, 200..=202)
}
/// `BlockTags.NETHER_MOBS_SPAWN`.
fn nether_floor(id: u16) -> bool {
    matches!(
        id,
        261 | 420
            ..=422 | 800 | 803 | 810 | 811 | 823 | 1032 | 1065 | 1070 | 1085 | 1086 | 1089 | 1098
    )
}
/// `BlockTags.FIREFLIES_CAN_SPAWN`.
fn firefly_floor(id: u16) -> bool {
    matches!(id, 200..=202 | 250 | 740)
}
/// `BlockTags.PREVENT_MOB_SPAWNS`.
fn prevents_spawns(id: u16) -> bool {
    matches!(
        id,
        111 | 260
            | 450
            | 460..=461
            | 470..=472
            | 480
            | 490..=493
            | 510..=512
            | 540..=542
            | 560..=561
            | 824
            | 1040..=1041
            | 1100..=1105
            | 1110..=1129
    )
}

/// `Chunk.getChunkRandom(987234911L).nextInt(10) == 0`, including Java's
/// int-width coordinate squares: the chunks slimes spawn in.
fn slime_chunk(seed: i64, c: ChunkPos) -> bool {
    let mix = seed
        .wrapping_add(i64::from(c.x.wrapping_mul(c.x)) * 4_987_142)
        .wrapping_add(i64::from(c.x) * 5_947_611)
        .wrapping_add(i64::from(c.z.wrapping_mul(c.z)) * 4_392_871)
        .wrapping_add(i64::from(c.z) * 389_711);
    JavaRandom::new(mix ^ 987_234_911).next_int_bounded(10) == 0
}

/// The seasons that `getMaxSpawnedInChunk` and `MobSnowman` compare with.
/// `Seasons.NULL` and the Hell season match none of them.
#[derive(Clone, Copy, PartialEq)]
enum SpawnSeason {
    Spring,
    Winter,
    EndlessWinter,
    Other,
}

/// `Mob.getMaxSpawnedInChunk`.
fn group_limit(k: M, season: SpawnSeason) -> usize {
    use SpawnSeason::*;
    match k {
        M::Ghast | M::FireflyCluster => 1,
        M::Squid | M::Butterfly | M::Slime => 4,
        M::Deer => match season {
            Winter | EndlessWinter => 4,
            _ => 0,
        },
        M::Pig | M::Sheep | M::Cow | M::Chicken | M::Wolf => match season {
            Spring => 8,
            Winter => 0,
            EndlessWinter => 1,
            Other => 4,
        },
        // MobMonster.
        _ => match season {
            Spring => 2,
            Winter => 8,
            _ => 4,
        },
    }
}

/// `SpawnerMobs.canCreatureTypeSpawnAtLocation`.
fn space_for(world: &World, blocks: &mut BlockCursor, p: BlockPos, cat: Category) -> bool {
    let mut suffocates = |p| suffocating(blocks.block(p), || world.meta(p));
    if cat == Category::Water {
        world.blocks.is_liquid(world.block(p))
            && !suffocates(p.offset(Direction::Up))
            && world.meta(p) == 0
    } else {
        // The floor first: most attempts are in open air.
        suffocates(p.offset(Direction::Down))
            && !suffocates(p)
            && !world.blocks.is_liquid(world.block(p))
    }
}

/// The candidate's `bb` after `moveTo`. Slimes get their size later, in `spawnInit`.
fn body(k: M, feet: DVec3, cluster: i32) -> Aabb {
    let size = k.properties();
    let (w, h) = if k == M::FireflyCluster {
        (0.1 + cluster as f32, 0.1 + cluster as f32 * 0.6)
    } else {
        (size.width, size.height)
    };
    let r = f64::from(w) / 2.;
    Aabb {
        min_x: feet.x - r,
        min_y: feet.y,
        min_z: feet.z - r,
        max_x: feet.x + r,
        max_y: feet.y + f64::from(h),
        max_z: feet.z + r,
    }
}

/// What `canSpawnHere` reads besides the mob.
struct Spot<'a> {
    world: &'a World,
    entities: &'a Entities,
    player: Aabb,
    env: MobEnv,
    season: SpawnSeason,
}
impl Spot<'_> {
    /// `!World.checkIfAABBIsClear`, which also sees the player.
    fn occupied(&self, b: &Aabb) -> bool {
        self.player.intersects(b) || self.entities.blocks_building(b)
    }
    /// `World.areBlocksLoaded` for the body grown by one block.
    fn loaded(&self, b: &Aabb) -> bool {
        let chunk = |v: f64| (v.floor() as i32) >> 4;
        (chunk(b.min_x - 1.)..=chunk(b.max_x + 1.)).all(|x| {
            (chunk(b.min_z - 1.)..=chunk(b.max_z + 1.))
                .all(|z| self.world.has_chunk(ChunkPos { x, z }))
        })
    }
    /// The shared end of `Mob.canSpawnHere` and `MobZombiePig.canSpawnHere`.
    fn clear(&self, b: &Aabb) -> bool {
        self.loaded(b)
            && !self.occupied(b)
            && crate::physics::obstacles(self.world, *b).is_empty()
            && !crate::physics::is_any_liquid(self.world, *b)
    }
    /// `Mob.canSpawnHere`.
    fn mob(&self, p: BlockPos, b: &Aabb) -> bool {
        !prevents_spawns(self.world.block(p)) && self.clear(b)
    }
    /// The light part of `MobMonster` and `MobFireflyCluster.canSpawnHere`.
    fn dark(&self, p: BlockPos, rng: &mut JavaRandom) -> bool {
        let saved = self.world.packed_light(p);
        if saved & 15 > 0 || i32::from(saved >> 4) > rng.next_int_bounded(32) {
            return false;
        }
        let light = self.world.entity_light(p);
        let mut light = (light >> 4)
            .saturating_sub(self.env.sky_darkness)
            .max(light & 15);
        // Weather.isMobDaylightSpawnAllowed.
        if self.env.weather.mob_daylight_spawns() {
            light /= 2;
        }
        light <= 4
    }
    /// `MobMonster.canSpawnHere`, down to `MobPathfinder`'s path weight.
    fn monster(&self, k: M, p: BlockPos, b: &Aabb, rng: &mut JavaRandom) -> bool {
        if !self.dark(p, rng) || !self.mob(p, b) {
            return false;
        }
        let light = self.env.brightness(self.world, p);
        if k == M::Giant {
            light >= 0.5
        } else {
            light <= 0.5
        }
    }
    /// `Mob.canSpawnHere` and its overrides. `rng` is the mob's own random.
    fn allows(&self, k: M, feet: DVec3, b: &Aabb, rng: &mut JavaRandom) -> bool {
        let world = self.world;
        let p = BlockPos::from_coords(feet.to_array());
        let floor = world.block(p.offset(Direction::Down));
        let full_light = || {
            // World.getFullBlockLightValue: saved light without sky darkening.
            let light = world.packed_light(BlockPos {
                y: p.y.min(255),
                ..p
            });
            (light >> 4).max(light & 15)
        };
        let hostile = world.difficulty > 0;
        match k {
            M::Squid => !self.occupied(b),
            M::FireflyCluster => {
                if world.generator.world_type.has_sky() && self.env.daytime() {
                    return false;
                }
                let core = Aabb {
                    min_x: b.min_x + 2.,
                    max_x: b.max_x - 2.,
                    min_z: b.min_z + 2.,
                    max_z: b.max_z - 2.,
                    ..*b
                };
                self.dark(p, rng) && firefly_floor(floor) && !self.occupied(&core)
            }
            M::Butterfly => {
                self.env.daytime() && passive_floor(floor) && full_light() > 8 && self.mob(p, b)
            }
            M::Pig | M::Sheep | M::Cow | M::Chicken | M::Wolf | M::Deer => {
                passive_floor(floor)
                    && full_light() > 8
                    && self.mob(p, b)
                    // MobAnimal.getBlockPathWeight must not be negative.
                    && (floor == GRASS || self.env.brightness(world, p) >= 0.5)
            }
            M::Ghast => {
                hostile && rng.next_int_bounded(30) == 0 && nether_floor(floor) && self.mob(p, b)
            }
            M::ZombiePigman => {
                world.block(p) == AIR
                    && nether_floor(floor)
                    && world.packed_light(p) & 15 <= 7
                    && hostile
                    && self.clear(b)
            }
            M::Slime => {
                feet.y <= 32.
                    && slime_chunk(world.generator.seed, p.chunk())
                    && hostile
                    && self.mob(p, b)
            }
            M::Snowman => {
                // The cast truncates toward zero, unlike the floors above.
                let cell = BlockPos {
                    x: feet.x as i32,
                    y: feet.y as i32,
                    z: feet.z as i32,
                };
                self.monster(k, p, b, rng)
                    && world.height(cell.x, cell.z).is_some_and(|h| h <= cell.y)
                    && (world.biome_at(cell) == Some("minecraft:overworld.glacier")
                        || matches!(
                            self.season,
                            SpawnSeason::Winter | SpawnSeason::EndlessWinter
                        ) && matches!(self.env.weather, Weather::Snow | Weather::WinterSnow))
            }
            _ => self.monster(k, p, b, rng),
        }
    }
}

impl Sim {
    fn spawn_season(&self) -> SpawnSeason {
        use seasons::{Season, SeasonConfig};
        match self.world.generator.world_type.season_config() {
            SeasonConfig::Fixed(Season::Winter) => SpawnSeason::EndlessWinter,
            SeasonConfig::Fixed(Season::Spring) => SpawnSeason::Spring,
            SeasonConfig::Cycle => match self.seasons.season() {
                Season::Spring => SpawnSeason::Spring,
                Season::Winter => SpawnSeason::Winter,
                _ => SpawnSeason::Other,
            },
            _ => SpawnSeason::Other,
        }
    }
    /// `SpawnerConfig.canMobSpawn`, `allowPassive` or `allowHostile`.
    fn spawn_flag(&self, key: &str) -> bool {
        self.world.storage.as_ref().is_none_or(|s| {
            let config = &s.level.spawn_config;
            let flags = match key {
                "passive" | "hostile" => config,
                _ => match config.get("overrides") {
                    Some(bta_core::nbt::NbtTag::Compound(c)) => c,
                    _ => return true,
                },
            };
            match flags.get(key) {
                Some(bta_core::nbt::NbtTag::Byte(v)) => *v != 0,
                _ => !matches!(key, "passive" | "hostile"),
            }
        })
    }
    /// Whether sleeping can still be interrupted: hostile spawning is allowed.
    pub(super) fn hostile_spawning(&self) -> bool {
        self.world.difficulty > 0 && self.spawn_flag("hostile")
    }
    /// `Mob.canSpawnHere` for spawner blocks and nightmares. The rolls come from the
    /// candidate's own unseeded `Random` in Java, so they never touch `World.rand`.
    pub(super) fn can_spawn_mob(&self, k: M, feet: DVec3) -> bool {
        if !self.world.contains(BlockPos::from_coords(feet.to_array())) {
            return false;
        }
        let place =
            feet.x.to_bits() ^ feet.y.to_bits().rotate_left(21) ^ feet.z.to_bits().rotate_left(42);
        let mut rng = JavaRandom::new((self.ticks ^ place) as i64 ^ self.world.generator.seed);
        let cluster = if k == M::FireflyCluster {
            rng.next_int_bounded(6)
        } else {
            0
        };
        let spot = Spot {
            world: &self.world,
            entities: &self.entities,
            player: self.player.bounds(),
            env: self.mob_env(),
            season: self.spawn_season(),
        };
        spot.allows(k, feet, &body(k, feet, cluster), &mut rng)
    }
    /// `SpawnerMobs.performSpawning`.
    pub(super) fn natural_spawning(&mut self) {
        if !self.rule_or("doMobSpawning", true) {
            return;
        }
        let hostile = self.world.difficulty > 0 && self.spawn_flag("hostile");
        let passive = self.spawn_flag("passive");
        if !hostile && !passive {
            return;
        }
        let center = column(self.player.position);
        let chunks: Vec<_> = (-8..=8)
            .flat_map(|x| {
                (-8..=8).map(move |z| ChunkPos {
                    x: center.x + x,
                    z: center.z + z,
                })
            })
            .filter_map(|c| self.world.spawn_biome(c).map(|biome| (c, biome)))
            .collect();
        let overrides = self.world.storage.as_ref().is_some_and(|s| {
            matches!(
                s.level.spawn_config.get("overrides"),
                Some(bta_core::nbt::NbtTag::Compound(c)) if !c.is_empty()
            )
        });
        let mut blocks = self.world.cursor();
        let mut counts = [0usize; 4];
        for k in self.entities.capped_mobs() {
            counts[Category::of(k) as usize] += 1;
        }
        let env = self.mob_env();
        let season = self.spawn_season();
        let spawn = self.world_spawn_position();
        let spawn_chunk = spawn.chunk();
        // Every mob has its own `new Random()`. One stream per tick stands in for
        // the rolls that candidates make before they join the world.
        let mut mob_rng = JavaRandom::new(
            (self.ticks as i64 ^ self.world.generator.seed)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15u64 as i64),
        );
        for cat in [
            Category::Monster,
            Category::Creature,
            Category::Water,
            Category::Ambient,
        ] {
            let allowed = if cat == Category::Monster {
                hostile
            } else {
                passive
            };
            if !allowed || counts[cat as usize] > cat.cap() * chunks.len() / 256 {
                continue;
            }
            'chunks: for &(c, biome) in &chunks {
                let near_spawn =
                    c.x.abs_diff(spawn_chunk.x) <= 1 && c.z.abs_diff(spawn_chunk.z) <= 1;
                let Some(biome) = biome else {
                    continue;
                };
                let Some(k) = species(biome, cat, &mut self.spawn_rng) else {
                    continue;
                };
                // The species draw precedes SpawnerConfig.canMobSpawn. A disabled
                // entry skips the chunk without drawing any positions.
                if overrides && !self.spawn_flag(k.key()) {
                    continue;
                }
                let start = BlockPos {
                    x: c.x * 16 + self.spawn_rng.next_int_bounded(16),
                    y: self.spawn_rng.next_int_bounded(256),
                    z: c.z * 16 + self.spawn_rng.next_int_bounded(16),
                };
                // Materials.AIR and Materials.WATER; neither suffocates.
                let id = blocks.block(start);
                if !(if cat == Category::Water {
                    matches!(id, FLUID_WATER_STILL | FLUID_WATER_FLOWING)
                } else {
                    id == AIR
                }) {
                    continue;
                }
                let mut count = 0;
                for _ in 0..3 {
                    let mut q = start;
                    for _ in 0..4 {
                        let mut step = |n| {
                            self.spawn_rng.next_int_bounded(n) - self.spawn_rng.next_int_bounded(n)
                        };
                        q.x += step(6);
                        q.y += step(2);
                        q.z += step(6);
                        if !space_for(&self.world, &mut blocks, q, cat) || !self.world.contains(q) {
                            continue;
                        }
                        let feet = DVec3::new(q.x as f64 + 0.5, q.y as f64, q.z as f64 + 0.5);
                        let distance = feet.distance_squared(self.player.position);
                        if !(576.0..16384.).contains(&distance)
                            || near_spawn
                                && feet.distance_squared(DVec3::new(
                                    spawn.x as f64,
                                    spawn.y as f64,
                                    spawn.z as f64,
                                )) < 576.
                        {
                            continue;
                        }
                        let cluster = (k == M::FireflyCluster).then(|| {
                            // MobFireflyCluster's constructor.
                            let size = mob_rng.next_int_bounded(6);
                            (size, self.spawn_rng.next_int_bounded(500))
                        });
                        let yaw = self.spawn_rng.next_float() * 360.;
                        let bounds = body(k, feet, cluster.map_or(0, |c| c.0));
                        let spot = Spot {
                            world: &self.world,
                            entities: &self.entities,
                            player: self.player.bounds(),
                            env,
                            season,
                        };
                        if !spot.allows(k, feet, &bounds, &mut mob_rng) {
                            continue;
                        }
                        if count >= group_limit(k, season)
                            // MobGhast.getMaxPerPlayer.
                            || k == M::Ghast
                                && self.entities.count_near(k, self.player.position, 128.) >= 3
                        {
                            continue 'chunks;
                        }
                        count += 1;
                        let id = self.entities.spawn_extended(
                            WorldEntityKind::Mob(k),
                            feet,
                            DVec3::ZERO,
                        );
                        self.entities.place_natural(id, yaw, cluster);
                        self.entities.spawn_init(&self.world, id);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: BlockPos = BlockPos { x: 8, y: 25, z: 8 };

    /// One fixture of the Java comparison: the mob stands at (8.5, y, 8.5) in a
    /// cleared part of chunk (0, 0) of seed 775113.
    struct Case<'a> {
        world: WorldType,
        mob: M,
        shape: &'a str,
        y: i32,
        support: u16,
        noon: bool,
        weather: Weather,
        light: (u8, u8),
        seed: i64,
    }
    fn fixture(kind: WorldType) -> World {
        let mut w = World::new(775113, kind);
        for x in -1..=1 {
            for z in -1..=1 {
                w.ensure_chunk(ChunkPos { x, z }).unwrap();
            }
        }
        // The column above is open unless a case puts a roof there.
        for y in 12..256 {
            for x in 3..=13 {
                for z in 3..=13 {
                    w.set_block(BlockPos { x, y, z }, 0, 0);
                }
            }
        }
        w
    }
    fn run(w: &mut World, c: &Case) -> bool {
        let p = BlockPos { y: c.y, ..AT };
        w.set_block(p.offset(Direction::Down), c.support, 0);
        let above = |n| BlockPos { y: p.y + n, ..p };
        match c.shape {
            "shallow" => w.set_block(p, 270, 2),
            "water" => {
                w.set_block(p, 271, 0);
                w.set_block(above(1), 271, 0)
            }
            "torch" => w.set_block(p, 630, 0),
            "lava" => w.set_block(p, 273, 0),
            "roof" => w.set_block(above(6), 1, 0),
            "overhead" => w.set_block(above(2), 1, 0),
            "side" => w.set_block(p.offset(Direction::East), 1, 0),
            _ => false,
        };
        w.write_light(p, c.light.0, c.light.1);
        let nether = c.world.is_nether();
        let season = if c.world == WorldType::OverworldWinter {
            SpawnSeason::EndlessWinter
        } else {
            SpawnSeason::Spring
        };
        let sky_darkness = match (nether, c.noon, c.weather) {
            (true, ..) | (false, true, Weather::Clear) => 0,
            (false, true, _) => 5,
            _ => 11,
        };
        let spot = Spot {
            world: w,
            entities: &Entities::default(),
            player: Player::new(DVec3::ZERO).bounds(),
            env: MobEnv {
                sky_darkness,
                weather: c.weather,
                weather_power: 1.,
                has_sky: !nether,
                nether,
            },
            season,
        };
        let feet = DVec3::new(8.5, f64::from(c.y), 8.5);
        let mut rng = JavaRandom::new(c.seed);
        let allowed = space_for(spot.world, &mut spot.world.cursor(), p, Category::of(c.mob))
            && spot.allows(c.mob, feet, &body(c.mob, feet, 2), &mut rng);
        for y in [-1, 0, 1, 2, 6] {
            w.set_block(above(y), 0, 0);
        }
        w.set_block(p.offset(Direction::East), 0, 0);
        allowed
    }

    /// WORLD-31, WORLD-33 to WORLD-38, WORLD-41, SPAWN-07 and SPAWN-09: candidates
    /// that the pinned client accepted or refused in the same fixture.
    #[test]
    fn natural_spawn_eligibility_seasons_and_slimes() {
        {
            let mut world = World::new(0, WorldType::Flat);
            let c = ChunkPos::default();
            assert!(world.spawn_biome(c).is_none());
            for (key, wolf) in [
                ("minecraft:overworld.forest", 25),
                ("minecraft:overworld.plains", 0),
            ] {
                assert!(world.set_command_chunk_biome(c, key));
                for _ in 0..2 {
                    assert_eq!(world.spawn_biome(c).flatten().unwrap().wolf, wolf);
                }
            }
        }
        {
            let case = |mob, shape, support| Case {
                world: if matches!(mob, M::Ghast | M::ZombiePigman) {
                    WorldType::Nether
                } else {
                    WorldType::OverworldDefault
                },
                mob,
                shape,
                y: 25,
                support,
                noon: false,
                weather: Weather::Clear,
                light: (0, 0),
                seed: 0,
            };
            let mut over = fixture(WorldType::OverworldDefault);
            let mut nether = fixture(WorldType::Nether);
            let mut winter = fixture(WorldType::OverworldWinter);
            let lit = |mut c: Case<'static>, sky, block| {
                c.light = (sky, block);
                c
            };
            let noon = |mut c: Case<'static>| {
                c.noon = true;
                c
            };
            for (expected, c) in [
                // Animals read undarkened light, so grass under open sky works at night.
                (true, lit(case(M::Cow, "open", 200), 15, 0)),
                // Scorched and retro grass are eligible, but not GRASS, so need light.
                (true, noon(lit(case(M::Pig, "open", 202), 15, 0))),
                (false, lit(case(M::Pig, "open", 202), 15, 0)),
                (false, lit(case(M::Cow, "open", 200), 8, 0)),
                (false, lit(case(M::Cow, "open", 1), 15, 0)),
                (true, lit(case(M::Cow, "side", 200), 15, 0)),
                // A spider is wider than its cell.
                (false, case(M::Spider, "side", 1)),
                (true, case(M::Spider, "open", 1)),
                (true, case(M::Zombie, "open", 1)),
                (false, lit(case(M::Zombie, "open", 1), 0, 1)),
                (true, noon(lit(case(M::Butterfly, "open", 200), 15, 0))),
                (false, lit(case(M::Butterfly, "open", 200), 15, 0)),
                (false, noon(lit(case(M::Butterfly, "open", 1), 15, 0))),
                (true, case(M::FireflyCluster, "open", 200)),
                (false, case(M::FireflyCluster, "open", 1)),
                (false, noon(case(M::FireflyCluster, "open", 200))),
                (true, lit(case(M::Squid, "lava", 1), 15, 0)),
                (true, lit(case(M::Squid, "water", 1), 15, 0)),
                (false, lit(case(M::Squid, "shallow", 1), 15, 0)),
            ] {
                assert_eq!(
                    run(&mut over, &c),
                    expected,
                    "{:?} {} {}",
                    c.mob,
                    c.shape,
                    c.support
                );
            }
            // Pigmen need tagged ground and block light of at most seven.
            for (support, block, expected) in [(800, 7, true), (800, 8, false), (1, 0, false)] {
                let c = lit(case(M::ZombiePigman, "open", support), 0, block);
                assert_eq!(run(&mut nether, &c), expected, "{support} {block}");
            }
            // Ghasts also roll one in thirty.
            let mut passed = 0;
            for seed in 0..128 {
                let mut c = case(M::Ghast, "open", 800);
                c.seed = seed;
                let roll = JavaRandom::new(seed).next_int_bounded(30) == 0;
                assert_eq!(run(&mut nether, &c), roll);
                passed += u32::from(roll);
                c.support = 1;
                assert!(!run(&mut nether, &c));
            }
            assert!(passed > 0);
            // Snowmen need open sky and falling snow.
            for (shape, weather, expected) in [
                ("open", Weather::Snow, true),
                ("open", Weather::Clear, false),
                ("roof", Weather::Snow, false),
            ] {
                let mut c = case(M::Snowman, shape, 1);
                c.world = WorldType::OverworldWinter;
                c.y = 70;
                c.weather = weather;
                assert_eq!(run(&mut winter, &c), expected, "{shape} {weather:?}");
            }
        }
        {
            let world = fixture(WorldType::OverworldExtended);
            let entities = Entities::default();
            for (weather, limit) in [
                (Weather::Clear, 4),
                (Weather::Rain, 4),
                (Weather::Storm, 9),
                (Weather::BloodRain, 9),
            ] {
                for sky_darkness in 0..=15 {
                    let spot = Spot {
                        world: &world,
                        entities: &entities,
                        player: Player::new(DVec3::ZERO).bounds(),
                        env: MobEnv {
                            sky_darkness,
                            weather,
                            weather_power: 1.,
                            has_sky: true,
                            nether: false,
                        },
                        season: SpawnSeason::Other,
                    };
                    assert_eq!(world.packed_light(AT), 15 << 4);
                    let roll = JavaRandom::new(11).next_int_bounded(32);
                    assert!(roll >= 15, "seed must pass the sky roll");
                    assert_eq!(
                        spot.dark(AT, &mut JavaRandom::new(11)),
                        15 - sky_darkness <= limit,
                        "{weather:?} {sky_darkness}"
                    );
                }
            }
        }
        {
            use SpawnSeason::*;
            let limits = |k| [Spring, Winter, EndlessWinter, Other].map(|s| group_limit(k, s));
            assert_eq!(limits(M::Sheep), [8, 0, 1, 4]);
            assert_eq!(limits(M::Deer), [0, 4, 4, 0]);
            assert_eq!(limits(M::Zombie), [2, 8, 4, 4]);
            assert_eq!(limits(M::Ghast), [1; 4]);
            assert_eq!(limits(M::FireflyCluster), [1; 4]);
            assert_eq!(limits(M::Slime), [4; 4]);
        }
        {
            let feet = DVec3::new(8.5, 25., 8.5);
            let sheep = body(M::Sheep, feet, 0);
            for (kind, blocked) in [
                (WorldEntityKind::Mob(M::Cow), true),
                (WorldEntityKind::PrimedTnt, true),
                (WorldEntityKind::Minecart, true),
                (WorldEntityKind::Mob(M::FireflyCluster), false),
                (WorldEntityKind::Arrow, false),
            ] {
                let mut entities = Entities::default();
                entities.spawn_extended(kind, feet + DVec3::X * 0.7, DVec3::ZERO);
                assert_eq!(entities.blocks_building(&sheep), blocked, "{kind:?}");
            }
        }
        {
            for (x, expected) in [
                (-100000, &[-3, 6][..]),
                (-46341, &[-16, 0, 2, 4, 20]),
                (-6, &[-18, -15, -7, -2, 14]),
                (-1, &[-6, -2, 9, 18, 20]),
                (0, &[-19, -18, -11, -8, -7, 8, 20]),
                (1, &[-18, -16, -10, -6, 0, 3, 16]),
                (6, &[-20, -14, -1, 16, 17]),
                (46341, &[-20, -14, -11, -6, 2, 10, 12]),
                (100000, &[-15, -11, -3, -1, 7, 12]),
            ] {
                let actual: Vec<_> = (-20..=20)
                    .filter(|&z| slime_chunk(112, ChunkPos { x, z }))
                    .collect();
                assert_eq!(actual, expected, "chunk x {x}");
            }
        }
        {
            let (mut sim, p) = spawner_fixture();
            let pos = DVec3::new(8.5, 40., 8.5);
            for (floor, light, expected) in [
                (1, 0, false),
                (261, 7, true),
                (261, 8, false),
                (1098, 0, true),
            ] {
                sim.world.set_block(p.offset(Direction::Down), floor, 0);
                sim.world.write_light(p, 0, light);
                assert_eq!(sim.can_spawn_mob(M::ZombiePigman, pos), expected);
            }
            sim.world.set_block(p.offset(Direction::Down), 202, 0);
            sim.world.write_light(p, 8, 0);
            assert!(!sim.can_spawn_mob(M::Cow, pos));
            sim.world.write_light(p, 9, 0);
            assert!(!sim.can_spawn_mob(M::Cow, pos));
            sim.world.set_block(p.offset(Direction::Down), GRASS, 0);
            sim.world.write_light(p, 9, 0);
            assert!(sim.can_spawn_mob(M::Cow, pos));
            sim.world.set_block(p.offset(Direction::Up), 1, 0);
            assert!(!sim.can_spawn_mob(M::Cow, pos));
            sim.world.set_block(p.offset(Direction::Up), 0, 0);
            sim.world.write_light(p, 0, 1);
            assert!(!sim.can_spawn_mob(M::Zombie, pos));
            sim.world.write_light(p, 0, 0);
            assert!(sim.can_spawn_mob(M::Zombie, pos));
        }
    }

    /// The full comparison behind `candidates_match_java`. `BTA_SPAWN_ORACLE` names
    /// a file with one line per fixture that the pinned client answered: world, mob,
    /// shape, y, support, time, weather, sky, block, seed, allowed and group limit.
    #[test]
    #[ignore = "needs a Java spawn-eligibility dump"]
    fn every_java_fixture_matches() {
        let path = std::env::var("BTA_SPAWN_ORACLE").expect("BTA_SPAWN_ORACLE");
        let mut worlds = [
            WorldType::OverworldDefault,
            WorldType::Nether,
            WorldType::OverworldWinter,
        ]
        .map(|k| (k, fixture(k)));
        let (mut rows, mut wrong) = (0, 0);
        for line in std::fs::read_to_string(path).unwrap().lines() {
            let f: Vec<_> = line.split(' ').collect();
            let n = |i: usize| f[i].parse::<i64>().unwrap();
            let (kind, world) = &mut worlds[n(0) as usize];
            let c = Case {
                world: *kind,
                mob: M::ALL.into_iter().find(|m| m.key() == f[1]).unwrap(),
                shape: f[2],
                y: n(3) as i32,
                support: n(4) as u16,
                noon: n(5) == 6000,
                weather: match f[6] {
                    "storm" => Weather::Storm,
                    "snow" => Weather::Snow,
                    _ => Weather::Clear,
                },
                light: (n(7) as u8, n(8) as u8),
                seed: n(9),
            };
            rows += 1;
            let season = [
                SpawnSeason::Spring,
                SpawnSeason::Other,
                SpawnSeason::EndlessWinter,
            ][n(0) as usize];
            if run(world, &c) != (n(10) == 1) || group_limit(c.mob, season) != n(11) as usize {
                wrong += 1;
                if wrong < 40 {
                    eprintln!("{line}");
                }
            }
        }
        assert_eq!((rows > 28_000, wrong), (true, 0), "{rows} rows");
    }

    /// WORLD-17 and WORLD-26: the saved category and per-mob flags decide what
    /// spawns. WORLD-27: the 24-block world-spawn check covers its nine chunks.
    #[test]
    fn saved_spawn_settings_apply() -> io::Result<()> {
        use bta_core::nbt::{Compound, NbtTag as Tag};
        let dir = std::env::temp_dir().join(format!("bta-spawn-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        World::create_new(&dir, "Spawns", 12345, WorldType::Flat)?;
        let mut sim = Sim::new(World::open_save_dir(&dir)?)?;
        let config = |sim: &Sim| {
            sim.world
                .storage
                .as_ref()
                .unwrap()
                .level
                .spawn_config
                .clone()
        };
        assert_eq!(
            config(&sim),
            Compound::from([
                ("passive".into(), Tag::Byte(1)),
                ("hostile".into(), Tag::Byte(1)),
                ("overrides".into(), Tag::Compound(Compound::default())),
            ])
        );
        for x in -8..=8 {
            for z in -8..=8 {
                sim.world.ensure_chunk(ChunkPos { x, z })?;
            }
        }
        let mut run = |passive: i8, blocked: &[&str]| {
            let overrides = blocked.iter().map(|k| ((*k).into(), Tag::Byte(0)));
            let level = &mut sim.world.storage.as_mut().unwrap().level;
            level.spawn_config = Compound::from([
                ("passive".into(), Tag::Byte(passive)),
                // A missing hostile flag reads as false.
                ("overrides".into(), Tag::Compound(overrides.collect())),
            ]);
            sim.entities = Entities::default();
            for _ in 0..400 {
                sim.natural_spawning();
            }
            sim.entities
                .extended_entities()
                .map(|e| (e.pose.kind, e.pose.position))
                .collect::<Vec<_>>()
        };
        assert!(run(0, &[]).is_empty());
        let mobs = run(1, &[]);
        for k in [M::Sheep, M::Cow] {
            assert!(
                mobs.iter().any(|(e, _)| *e == WorldEntityKind::Mob(k)),
                "{k:?}"
            );
        }
        assert!(mobs.iter().all(
            |(e, _)| !matches!(e, WorldEntityKind::Mob(k) if Category::of(*k) == Category::Monster)
        ));
        let cows = run(
            1,
            &[
                "minecraft:sheep",
                "minecraft:pig",
                "minecraft:chicken",
                "minecraft:butterfly",
            ],
        );
        assert!(!cows.is_empty());
        assert!(cows.iter().all(|(e, _)| *e == WorldEntityKind::Mob(M::Cow)));
        let spawn = sim.world_spawn_position();
        let spawn = DVec3::new(spawn.x as f64, spawn.y as f64, spawn.z as f64);
        for (_, p) in mobs.iter().chain(&cows) {
            assert!(p.distance_squared(spawn) >= 576.);
            assert!(p.distance_squared(sim.player.position) >= 576.);
        }
        drop(sim);
        std::fs::remove_dir_all(&dir)
    }

    fn spawner_fixture() -> (Sim, BlockPos) {
        let mut sim = Sim::new(World::new(0, WorldType::Empty)).unwrap();
        let p = BlockPos { x: 8, y: 40, z: 8 };
        crate::tests::load_rings(&mut sim.world);
        sim.player.position = DVec3::new(8.5, 43., 8.5);
        sim.world.difficulty = 2;
        (sim, p)
    }

    fn pig_spawner() -> (Sim, BlockPos) {
        let (mut sim, p) = spawner_fixture();
        for x in 0..16 {
            for z in 0..16 {
                for y in [38, 40] {
                    sim.world.set_block(BlockPos { x, y, z }, GRASS, 0);
                }
                sim.world.write_light(BlockPos { x, y: 39, z }, 0, 0);
                sim.world.write_light(BlockPos { x, y: 41, z }, 15, 0);
            }
        }
        sim.world.set_block(p, MOB_SPAWNER, 0);
        sim.world.set_container(
            p,
            Container::MobSpawner {
                entity_id: "minecraft:pig".into(),
                delay: 0,
            },
        );
        (sim, p)
    }

    #[test]
    fn mob_spawner_tick_order_and_peaceful_freeze() {
        {
            let (mut sim, _) = pig_spawner();
            sim.step(InputFrame::default()).unwrap();
            let joined: Vec<_> = sim
                .extended_entities()
                .filter(|e| e.pose.kind == WorldEntityKind::Mob(M::Pig))
                .collect();
            assert!(!joined.is_empty());
            assert!(
                joined
                    .iter()
                    .all(|e| e.pose.age_ticks == 0. && e.velocity == DVec3::ZERO)
            );
        }
        {
            let (mut sim, p) = pig_spawner();
            sim.world.difficulty = 0;
            let mut delay = 14;
            sim.spawner_tick(p, "minecraft:pig", &mut delay);
            assert_eq!(delay, 14);
            sim.world.difficulty = 2;
            // The Java oracle seeds World.rand immediately before the tile pass.
            sim.drop_rng = JavaRandom::new(0);
            sim.tick_spawners(vec![p]);
            let pigs = |s: &Sim| {
                s.extended_entities()
                    .filter(|e| e.pose.kind == WorldEntityKind::Mob(M::Pig))
                    .collect::<Vec<_>>()
            };
            let joined = pigs(&sim);
            assert_eq!(
                joined.len(),
                1,
                "{:?}",
                joined.iter().map(|e| e.pose.position).collect::<Vec<_>>()
            );
            assert_eq!(joined[0].pose.age_ticks, 0.);
            assert_eq!(joined[0].velocity, DVec3::ZERO);
            assert!(
                joined[0]
                    .pose
                    .position
                    .distance(DVec3::new(8.4226, 41., 7.4522))
                    < 0.0001,
                "{:?}",
                joined[0].pose.position
            );
            sim.step(InputFrame::default()).unwrap();
            let next = pigs(&sim);
            assert_eq!(next[0].pose.age_ticks, 1.);
            assert!((next[0].velocity.y + 0.0784).abs() < 1e-6);
        }
    }
}
