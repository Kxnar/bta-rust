//! Weather parity fixtures. `tests/parity.rs` compares the column rules with Java.
use super::*;
use crate::entities::{MobSpecies, WorldEntityKind};
use crate::seasons::Season;
use bta_core::nbt::NbtTag as Tag;

fn world() -> World {
    let mut world = World::new(12345, WorldType::Flat);
    world
        .ensure_chunks((-1..=1).flat_map(|x| (-1..=1).map(move |z| ChunkPos { x, z })))
        .unwrap();
    world
}
fn sim() -> Sim {
    let mut sim = Sim::new(world()).unwrap();
    sim.player.position = DVec3::new(8.5, 4., 8.5);
    sim.game_rules.insert("randomTickSpeed".into(), Tag::Int(0));
    sim.game_rules.insert("doMobSpawning".into(), Tag::Byte(0));
    sim
}
fn ground(sim: &Sim, x: i32, z: i32) -> BlockPos {
    let y = sim.world.height(x, z).unwrap();
    BlockPos { x, y, z }
}

/// WEATHER-01: each chunk's weather column is the random-tick generator's next sample.
#[test]
fn weather_columns_snow_and_transitions() {
    {
        let mut s = sim();
        for x in -16..32 {
            for z in -16..32 {
                let p = ground(&s, x, z);
                s.world.set_block(p, LAYER_SNOW, 7);
            }
        }
        s.weather_manager
            .override_weather(Weather::Clear, 10000, 1.);
        let mut thawed = 0;
        for _ in 0..40 {
            let mut lcg = s.random_lcg;
            let mut sampled = BTreeSet::new();
            let mut chunks: Vec<_> = s.world.loaded_chunks().collect();
            chunks.sort_unstable();
            for c in chunks {
                for _ in 0..2 {
                    lcg = lcg.wrapping_mul(3).wrapping_add(1013904223);
                }
                let v = lcg >> 2;
                sampled.insert((c.x * 16 + (v & 15), c.z * 16 + ((v / 256) & 15)));
            }
            let depths = |s: &Sim| -> Vec<((i32, i32), u8)> {
                let cells = (-16..32).flat_map(|x| (-16..32).map(move |z| (x, z)));
                cells
                    .map(|(x, z)| ((x, z), s.world.meta(ground(s, x, z))))
                    .collect()
            };
            let before = depths(&s);
            s.grow_random_blocks();
            assert_eq!(s.random_lcg, lcg);
            for (old, new) in before.into_iter().zip(depths(&s)) {
                if old != new {
                    assert!(sampled.contains(&old.0), "{old:?} -> {new:?}");
                    assert_eq!(old.1 - 1, new.1);
                    thawed += 1;
                }
            }
        }
        assert!(thawed > 20, "{thawed}");
    }
    {
        let covered = |weather, power| {
            let mut s = sim();
            s.weather_manager.override_weather(weather, 10000, power);
            s.step(InputFrame::default()).unwrap();
            s.world.ensure_chunk(ChunkPos { x: 4, z: 4 }).unwrap();
            let p = BlockPos {
                x: 70,
                y: s.world.top_surface(70, 70).unwrap(),
                z: 70,
            };
            s.world.block(p) == LAYER_SNOW
        };
        // The flat preset is plains, where only winter snow falls everywhere.
        assert!(covered(Weather::WinterSnow, 0.9));
        assert!(!covered(Weather::WinterSnow, 0.6));
        assert!(!covered(Weather::Rain, 0.9));
    }
    {
        let mut s = sim();
        s.game_rules.insert("randomTickSpeed".into(), Tag::Int(400));
        let (loose, placed) = (ground(&s, 3, 3), ground(&s, 5, 5));
        s.world.set_block(loose, LAYER_SNOW, 3);
        s.world.set_block(placed, LAYER_SNOW, 0x83);
        for _ in 0..200 {
            s.grow_random_blocks();
        }
        assert_eq!(s.world.block(loose), AIR);
        assert_eq!(
            (s.world.block(placed), s.world.meta(placed)),
            (LAYER_SNOW, 0x83)
        );
        assert_eq!(s.entities.loaded_count(), 0);
    }
    {
        let mut weather = WeatherManager::new(WorldType::OverworldDefault);
        let mut saved = weather.saved();
        saved.current_id = Weather::Rain as i32;
        saved.next_id = Weather::Clear as i32;
        saved.intensity = 0.6;
        saved.power = 0.8;
        weather.restore(&saved);
        assert_eq!(weather.snapshot().intensity, 0.);
        saved.next_id = -1;
        weather.restore(&saved);
        assert_eq!(weather.snapshot().intensity, 1.);
    }
    {
        let roll = |drawn: bool| {
            let mut s = sim();
            if drawn {
                s.drop_rng.next_int();
            }
            s.override_weather(Weather::Rain, None, None);
            (s.weather().duration, s.weather().power)
        };
        assert_ne!(roll(false), roll(true));
        let mut rng = bta_core::rng::JavaRandom::new(3);
        let mut weather = WeatherManager::new(WorldType::OverworldDefault);
        weather.tick(WorldType::OverworldDefault, Season::Spring, true, &mut rng);
        let expected = bta_core::rng::JavaRandom::new(3).next_float() * 36000. + 6000.;
        assert_eq!(weather.snapshot().duration, expected as i64 - 1);
    }
}

/// WEATHER-05: a strike burns, charges and transforms what stands near it.
#[test]
fn lightning_strikes_entities_and_fire() {
    {
        let mut s = sim();
        let at = ground(&s, 8, 8);
        let feet = DVec3::new(8.5, f64::from(at.y), 8.5);
        s.player.position = feet;
        let mut add = |kind| s.entities.spawn_extended(kind, feet, DVec3::ZERO);
        let pig = add(WorldEntityKind::Mob(MobSpecies::Pig));
        let creeper = add(WorldEntityKind::Mob(MobSpecies::Creeper));
        let cow = add(WorldEntityKind::Mob(MobSpecies::Cow));
        add(WorldEntityKind::Mob(MobSpecies::Wolf));
        add(WorldEntityKind::Dropped(ItemStack::new(STONE, 1)));
        add(WorldEntityKind::Boat);
        s.mounted = Some(pig);
        let health = s.player.health;
        s.lightning.strike(at);
        assert_eq!(s.lightning_strikes(), []);
        s.tick_lightning();

        assert_eq!(s.lightning_strikes(), [at]);
        assert_eq!(s.lightning.flicker, 2);
        assert_eq!(s.lightning_bolts().count(), 1);
        assert_eq!(s.player.health, health - 5);
        let burned = |s: &mut Sim, id| match s.entities.data_mut(id).unwrap().get("Health") {
            Some(Tag::Short(health)) => *health,
            _ => 0,
        };
        assert_eq!(burned(&mut s, cow), 5);
        assert_eq!(
            s.entities.data_mut(creeper).unwrap().get("powered"),
            Some(&Tag::Byte(1))
        );
        let near = s.entities.within(&Aabb {
            min_x: 0.,
            min_y: 0.,
            min_z: 0.,
            max_x: 16.,
            max_y: 16.,
            max_z: 16.,
        });
        assert!(near.iter().all(|&(id, _)| id != pig));
        let pigman = near
            .iter()
            .find(|e| e.1 == WorldEntityKind::Mob(MobSpecies::ZombiePigman));
        assert_eq!(
            s.mounted,
            Some(pigman.unwrap().0),
            "the rider changes mounts"
        );
        assert!(near.iter().all(|e| e.1 != WorldEntityKind::Boat));
        assert!(
            !near
                .iter()
                .any(|e| matches!(e.1, WorldEntityKind::Dropped(stack) if stack.id == STONE))
        );
        assert!(s.entities.sounds.iter().any(|e| e.key == "mob.wolf.whine"));
    }
    {
        for burn in [true, false] {
            let mut s = sim();
            s.game_rules
                .insert("doLightningBurn".into(), Tag::Byte(i8::from(burn)));
            let at = ground(&s, 8, 8);
            s.lightning.strike(at);
            s.tick_lightning();
            assert_eq!(s.world.block(at), AIR, "the first flash starts no fire");
            for _ in 0..200 {
                s.tick_lightning();
            }
            assert_eq!(s.world.block(at) == FIRE, burn);
            assert!(s.lightning.bolts_done());
        }
    }
}
