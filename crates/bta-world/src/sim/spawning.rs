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
fn mob_enabled(config: &bta_core::nbt::Compound, species: M) -> bool {
    use bta_core::nbt::NbtTag;
    config
        .get("overrides")
        .and_then(NbtTag::as_compound)
        .and_then(|overrides| overrides.get(species.key()))
        != Some(&NbtTag::Byte(0))
}

impl Sim {
    pub(super) fn category_enabled(&self, hostile: bool) -> bool {
        (!hostile || self.world.difficulty != 0)
            && self.world.storage.as_ref().is_none_or(|s| {
                s.level
                    .spawn_config
                    .get(if hostile { "hostile" } else { "passive" })
                    != Some(&bta_core::nbt::NbtTag::Byte(0))
            })
    }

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
            if !self.category_enabled(hostile) {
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
                // The species draw precedes SpawnerConfig.canMobSpawn. A disabled
                // entry skips the chunk without drawing any positions.
                if self
                    .world
                    .storage
                    .as_ref()
                    .is_some_and(|s| !mob_enabled(&s.level.spawn_config, k))
                {
                    continue;
                }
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
                        if !self.can_spawn_mob(k, pos) {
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

// Chunk.getChunkRandom squares each coordinate as a Java int before widening.
fn slime_chunk(seed: i64, chunk: ChunkPos) -> bool {
    let ChunkPos { x, z } = chunk;
    let seed = seed
        .wrapping_add(i64::from(x.wrapping_mul(x)) * 4_987_142)
        .wrapping_add(i64::from(x) * 5_947_611)
        .wrapping_add(i64::from(z.wrapping_mul(z)) * 4_392_871)
        .wrapping_add(i64::from(z) * 389_711);
    JavaRandom::new(seed ^ 987_234_911).next_int_bounded(10) == 0
}

// BlockTags.NETHER_MOBS_SPAWN in the pinned client.
fn nether_surface(id: u16) -> bool {
    matches!(
        id,
        261 | 420
            ..=422 | 800 | 803 | 810 | 811 | 823 | 1032 | 1065 | 1070 | 1085 | 1086 | 1089 | 1098
    )
}

impl Sim {
    // Shared Mob.canSpawnHere checks. Natural spawning additionally filters
    // candidate sites by category before constructing the mob.
    pub(super) fn can_spawn_mob(&mut self, k: M, pos: DVec3) -> bool {
        let q = BlockPos::from_coords(pos.to_array());
        if !self.world.contains(q) {
            return false;
        }
        let props = k.properties();
        let r = f64::from(props.width) * 0.5;
        let bounds = Aabb {
            min_x: pos.x - r,
            max_x: pos.x + r,
            min_y: pos.y,
            max_y: pos.y + f64::from(props.height),
            min_z: pos.z - r,
            max_z: pos.z + r,
        };
        let clear =
            |b: &Aabb| !self.player.bounds().intersects(b) && !self.entities.blocks_placement(b);
        if k == M::Squid {
            return clear(&bounds);
        }
        let floor = self.world.block(q.offset(Direction::Down));
        let feet = self.world.block(q);
        let packed = self.world.packed_light(q);
        let (sky, block) = (packed >> 4, packed & 15);
        let dark = self.sky_darkness(0.);
        let level = sky.saturating_sub(dark).max(block);
        let path_light = crate::lighting::ramp(level);
        match k {
            M::Slime => {
                if pos.y > 32.
                    || self.world.difficulty == 0
                    || !slime_chunk(self.world.generator.seed, q.chunk())
                {
                    return false;
                }
            }
            M::ZombiePigman => {
                if feet != AIR || !nether_surface(floor) || block > 7 || self.world.difficulty == 0
                {
                    return false;
                }
            }
            M::Ghast => {
                if self.world.difficulty == 0
                    || self.spawn_rng.next_int_bounded(30) != 0
                    || !nether_surface(floor)
                {
                    return false;
                }
            }
            M::Pig | M::Chicken | M::Cow | M::Sheep | M::Wolf | M::Deer | M::Butterfly => {
                // MobAnimal strongly favors grass. Other tagged surfaces
                // also need nonnegative MobPathfinder path weight.
                if k != M::Butterfly && floor != GRASS && path_light < 0.5
                    || k == M::Butterfly && dark >= 4
                    || !matches!(floor, 200..=202)
                    || sky.max(block) <= 8
                {
                    return false;
                }
            }
            _ => {
                let weather = self.weather().current;
                if k == M::Giant && path_light < 0.5 {
                    return false;
                }
                let mut brightness = level;
                if matches!(weather, Weather::Storm | Weather::BloodRain) {
                    brightness /= 2;
                }
                if block > 0 || sky > self.spawn_rng.next_int_bounded(32) as u8 || brightness > 4 {
                    return false;
                }
                if k == M::FireflyCluster {
                    if (!self.world.generator.world_type.has_ceiling() && dark < 4)
                        || !matches!(floor, 200..=202 | 250 | 740)
                    {
                        return false;
                    }
                    return clear(&Aabb {
                        min_x: bounds.min_x + 2.,
                        max_x: bounds.max_x - 2.,
                        min_z: bounds.min_z + 2.,
                        max_z: bounds.max_z - 2.,
                        ..bounds
                    });
                }
                if k == M::Snowman {
                    let at = BlockPos {
                        x: pos.x as i32,
                        y: pos.y as i32,
                        z: pos.z as i32,
                    };
                    let winter = self.seasons.season() == seasons::Season::Winter
                        && matches!(weather, Weather::Snow | Weather::WinterSnow);
                    if !self.world.contains(at)
                        || self.world.direct_sky(at) == 0
                        || (!winter
                            && self.world.biome_at(at) != Some("minecraft:overworld.glacier"))
                    {
                        return false;
                    }
                }
            }
        }
        // PREVENT_MOB_SPAWNS includes rails, switches and pressure plates.
        if matches!(feet,111|260|450|460|461|470..=472|480|490..=493|510..=512|540..=542|560|561|824|1040|1041|1100..=1105|1110..=1129)
        {
            return false;
        }
        for x in [bounds.min_x - 1., bounds.max_x + 1.] {
            for z in [bounds.min_z - 1., bounds.max_z + 1.] {
                if !self.world.contains(BlockPos::from_coords([x, pos.y, z])) {
                    return false;
                }
            }
        }
        clear(&bounds) && physics::is_free(&self.world, bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spawn_overrides_are_namespaced_and_default_to_allowed() {
        use bta_core::nbt::NbtTag;
        let config = [(
            "overrides".into(),
            NbtTag::compound([
                ("minecraft:zombie", NbtTag::Byte(0)),
                ("minecraft:zombie_armored", NbtTag::Byte(1)),
            ]),
        )]
        .into();
        assert!(!mob_enabled(&config, M::Zombie));
        assert!(mob_enabled(&config, M::ArmoredZombie));
        assert!(mob_enabled(&config, M::Pig));
        assert!(mob_enabled(&Default::default(), M::Zombie));
    }

    #[test]
    fn slime_chunk_rolls_match_java_including_int_overflow() {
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

    fn fixture() -> (Sim, BlockPos) {
        let mut sim = Sim::new(World::new(0, WorldType::Empty)).unwrap();
        let p = BlockPos { x: 8, y: 40, z: 8 };
        sim.world.ensure_chunk(p.chunk()).unwrap();
        sim.player.position = DVec3::new(8.5, 43., 8.5);
        sim.world.difficulty = 2;
        (sim, p)
    }

    fn pig_spawner() -> (Sim, BlockPos) {
        let (mut sim, p) = fixture();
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
    fn spawner_runs_after_the_entity_pass() {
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

    #[test]
    fn spawner_defers_first_living_tick_and_freezes_on_peaceful() {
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

    #[test]
    fn spawn_light_floor_and_volume_checks() {
        let (mut sim, p) = fixture();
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
