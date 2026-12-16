//! Footstep cadence, mob hurt/death sounds and melee feedback (BTA 8.0.1
//! `Entity.move`, `Mob.hurt`, `Player.attackTargetEntityWithCurrentItem`).
use super::*;
use crate::entities::{Entities, EntitySound, MobKind, MobSpecies, WorldEntityKind};

fn settled_sim() -> Sim {
    let mut sim = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
    sim.execute_command("/gamerule doMobSpawning false");
    sim.player.position = DVec3::new(3.5, 7., 3.5);
    for _ in 0..5 {
        sim.step(InputFrame::default()).unwrap();
    }
    assert!(sim.player.grounded);
    sim
}

fn footsteps(events: &[SimEvent]) -> Vec<(BlockPos, u16, DVec3)> {
    events
        .iter()
        .filter_map(|e| match *e {
            SimEvent::Footstep { pos, id, at } => Some((pos, id, at)),
            _ => None,
        })
        .collect()
}

#[test]
fn footstep_and_sneak_audio_feedback() {
    {
        let mut sim = settled_sim();
        sim.player.flying = true;
        sim.player.position.y = 6.9;
        let start = sim.player.position;
        for _ in 0..20 {
            let events = sim
                .step(InputFrame {
                    forward: 1.,
                    ..Default::default()
                })
                .unwrap();
            assert!(footsteps(&events).is_empty());
        }
        assert!(sim.player.position.distance(start) > 4.);
        assert_eq!(sim.player.walk_dist, 0.);
    }
    {
        let mut sim = settled_sim();
        let walk = InputFrame {
            forward: 1.,
            ..Default::default()
        };
        let mut steps = Vec::new();
        for _ in 0..80 {
            let before = sim.player.walk_dist;
            let events = sim.step(walk.clone()).unwrap();
            for (pos, id, at) in footsteps(&events) {
                // Heard from the feet, for the grass block underfoot.
                assert_eq!(at, sim.player.position);
                assert_eq!(
                    pos,
                    BlockPos::from_coords((at - DVec3::Y * 0.01).to_array())
                );
                assert_eq!(id, sim.world.block(pos));
                steps.push((before, sim.player.walk_dist));
            }
        }
        let walked = sim.player.walk_dist;
        assert!(walked > 8., "walked {walked}");
        // nextStep starts at 1, so the first step sounds once walkDist reaches 2,
        // then one per whole unit (1 / 0.6 blocks), never every block.
        assert_eq!(steps.len() as i32, walked as i32 - 1);
        for (i, &(before, after)) in steps.iter().enumerate() {
            let mark = (i + 2) as f32;
            assert!(
                before < mark && after >= mark,
                "step {i}: {before}..{after}"
            );
        }
    }
    {
        let mut sim = settled_sim();
        let start = sim.player.position;
        let sneak = InputFrame {
            forward: 1.,
            sneak: true,
            ..Default::default()
        };
        for _ in 0..80 {
            let events = sim.step(sneak.clone()).unwrap();
            assert!(footsteps(&events).is_empty());
        }
        assert!(sim.player.position.distance(start) > 2.);
        assert_eq!(sim.player.walk_dist, 0.);
        // Standing back up resumes the count from the frozen walkDist.
        let walk = InputFrame {
            forward: 1.,
            ..Default::default()
        };
        let mut first = None;
        for _ in 0..40 {
            let events = sim.step(walk.clone()).unwrap();
            if first.is_none() && !footsteps(&events).is_empty() {
                first = Some(sim.player.walk_dist);
            }
        }
        let first = first.expect("steps resume after sneaking");
        assert!((2.0..2.2).contains(&first), "{first}");
    }
    {
        let mut w = flat();
        let grass = w.block(p(3, 6, 3));
        assert_ne!(grass, AIR);
        let crops = |id| id == 691;
        assert_eq!(
            physics::block_walked_on(&w, crops, 3.5, 7., 3.5),
            Some((p(3, 6, 3), grass))
        );
        w.set_block(p(3, 7, 3), 691, 0);
        assert_eq!(
            physics::block_walked_on(&w, crops, 3.5, 7., 3.5),
            Some((p(3, 7, 3), 691))
        );
        // A neighbouring block is found when the feet overhang an edge.
        w.set_block(p(3, 7, 3), AIR, 0);
        w.set_block(p(3, 6, 3), AIR, 0);
        assert_eq!(
            physics::block_walked_on(&w, crops, 3.995, 7., 3.5),
            Some((p(4, 6, 3), w.block(p(4, 6, 3))))
        );
        assert_eq!(physics::block_walked_on(&w, crops, 3.5, 9., 3.5), None);
    }
    {
        let mut sim = settled_sim();
        load_rings(&mut sim.world);
        let at = DVec3::new(3.5, 7., 3.5);
        let pig = sim
            .entities
            .spawn(EntityKind::Passive(MobKind::Pig), at, DVec3::X * 1.4);
        let mut distance = 0.;
        let mut previous = at;
        let mut heard = 0;
        for _ in 0..7 {
            // Weather melts ice outside snowy biomes, so lay it again every tick.
            for x in 0..16 {
                for z in 0..16 {
                    sim.world.set_block(p(x, 6, z), ICE, 0);
                }
            }
            let events = sim.step(InputFrame::default()).unwrap();
            let pose = sim.entities.render_states().find(|e| e.id == pig).unwrap();
            let delta = pose.position - previous;
            let before = distance;
            distance += delta.x.hypot(delta.z) * 0.6;
            for (_, id, at) in footsteps(&events) {
                if at == pose.position {
                    let mark = (heard + 2) as f64;
                    assert!(
                        before < mark && mark <= distance,
                        "{before} {mark} {distance} {pose:?}"
                    );
                    assert_eq!(id, ICE);
                    heard += 1;
                }
            }
            previous = pose.position;
        }
        assert!(heard >= 1);
    }
}

#[test]
fn combat_death_and_item_audio_feedback() {
    {
        let mut mobs = Entities::default();
        let at = DVec3::new(1.5, 7., 1.5);
        let cow = mobs.spawn(EntityKind::Passive(MobKind::Cow), at, DVec3::ZERO);
        assert!(!mobs.hurt_actor(cow, MobSpecies::Cow, 1, DVec3::ZERO));
        let [hurt] = mobs.sounds.as_slice() else {
            panic!("{:?}", mobs.sounds)
        };
        assert_eq!(
            (hurt.key, hurt.position, hurt.volume),
            ("mob.cowhurt", at, 0.4)
        );
        assert!((0.8..=1.2).contains(&hurt.pitch));
        // Still flashing: no damage, no sound.
        assert!(!mobs.hurt_actor(cow, MobSpecies::Cow, 1, DVec3::ZERO));
        assert_eq!(mobs.sounds.len(), 1);
        mobs.begin_tick();
        assert!(mobs.sounds.is_empty());

        let pig = mobs.spawn(EntityKind::Passive(MobKind::Pig), at, DVec3::ZERO);
        assert!(mobs.hurt_actor(pig, MobSpecies::Pig, 100, DVec3::ZERO));
        assert_eq!(
            mobs.sounds.iter().map(|s| s.key).collect::<Vec<_>>(),
            ["mob.pigdeath"]
        );

        for (species, hurt, death, volume) in [
            (
                MobSpecies::Ghast,
                "mob.ghast.scream",
                "mob.ghast.death",
                10.,
            ),
            (
                MobSpecies::ZombiePigman,
                "mob.zombiepig.zpighurt",
                "mob.zombiepig.zpigdeath",
                1.,
            ),
            (MobSpecies::Wolf, "mob.wolf.hurt", "mob.wolf.death", 0.4),
            (MobSpecies::Slime, "mob.slime", "mob.slime", 0.6),
        ] {
            let mut rng = bta_core::rng::JavaRandom::new(7);
            let s = EntitySound::hurt(species, false, at, &mut rng).unwrap();
            assert_eq!((s.key, s.volume), (hurt, volume));
            assert_eq!(
                EntitySound::hurt(species, true, at, &mut rng).unwrap().key,
                death
            );
        }
        // Silent mobs still draw the pitch from their random.
        let mut rng = bta_core::rng::JavaRandom::new(7);
        assert_eq!(
            EntitySound::hurt(MobSpecies::Squid, false, at, &mut rng),
            None
        );
        let mut fresh = bta_core::rng::JavaRandom::new(7);
        fresh.next_float();
        fresh.next_float();
        assert_eq!(rng.next_int(), fresh.next_int());
    }
    {
        // Offsets from (8.5, 8.5, 8.5) after ticks 6, 7 and 11 of a live pinned
        // client's dead mobs: only `updateAI` and jumping stop.
        let land = [1.4404359189558171, 1.6107967240267271, 1.9219211597997408];
        let fly = [1.9205812252744217, 2.147728965368973, 2.869472925815675];
        for (species, motion) in [
            (MobSpecies::Slime, DVec3::X * 0.3),
            (MobSpecies::Pig, DVec3::X * 0.3),
            (MobSpecies::Zombie, DVec3::X * 0.3),
            (MobSpecies::Spider, DVec3::X * 0.3),
            (MobSpecies::Ghast, DVec3::Z * 0.4),
        ] {
            let mut sim = settled_sim();
            load_rings(&mut sim.world);
            sim.execute_command("/difficulty hard");
            sim.player.position = DVec3::new(1.5, 7., 1.5);
            let start = DVec3::splat(8.5);
            let kind = WorldEntityKind::Mob(species);
            let id = sim.entities.spawn_extended(kind, start, motion);
            let data = sim.entities.data_mut(id).unwrap();
            data.insert("Health".into(), bta_core::nbt::NbtTag::Short(0));
            if species == MobSpecies::Slime {
                data.insert("Size".into(), bta_core::nbt::NbtTag::Int(0));
            }
            let mut offsets = Vec::new();
            for _ in 0..20 {
                sim.step(InputFrame::default()).unwrap();
                let mob = sim.extended_entities().find(|e| e.pose.id == id).unwrap();
                offsets.push(mob.pose.position - start);
            }
            sim.step(InputFrame::default()).unwrap();
            assert!(
                sim.extended_entities().all(|e| e.pose.id != id),
                "{species:?}"
            );
            for (i, tick) in [5, 6, 10].into_iter().enumerate() {
                let want = if species == MobSpecies::Ghast {
                    DVec3::Z * fly[i]
                } else {
                    let y = if tick == 5 {
                        7.354893350656 - 8.5
                    } else {
                        -1.5
                    };
                    DVec3::new(land[i], y, 0.)
                };
                let off = (offsets[tick] - want).abs().max_element();
                assert!(off < 1e-6, "{species:?} {tick}: {} {want}", offsets[tick]);
            }
        }
    }
    {
        let mut sim = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
        sim.player.position = DVec3::new(3.5, 12., 3.5);
        sim.player.velocity = DVec3::new(0., -0.5, 0.);
        let id = sim.entities.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Zombie),
            DVec3::new(3.5, 12.6, 4.6),
            DVec3::ZERO,
        );
        sim.drain_particles();
        sim.step(InputFrame {
            attack_held: true,
            ..Default::default()
        })
        .unwrap();
        assert!(
            sim.entity_sounds()
                .iter()
                .any(|s| s.key == "mob.zombiehurt"),
            "{:?}",
            sim.entity_sounds()
        );
        // Zombies have 20 health; 1 + 1 for falling.
        let health = match sim.entities.data_mut(id).unwrap().get("Health") {
            Some(bta_core::nbt::NbtTag::Short(h)) => *h,
            h => panic!("{h:?}"),
        };
        assert_eq!(health, 18);
        assert!(
            !sim.drain_particles()
                .iter()
                .any(|e| e.kind == sim::ParticleKind::Crit)
        );
    }
    {
        let world = flat();
        let reg = registry();
        let mut mobs = Entities::default();
        let at = DVec3::new(3.5, 7., 3.5);
        let pig = mobs.spawn(EntityKind::Passive(MobKind::Pig), at, DVec3::ZERO);
        assert!(mobs.hurt_actor(pig, MobSpecies::Pig, 100, DVec3::ZERO));
        let drops = mobs
            .render_states()
            .filter(|e| matches!(e.kind, EntityKind::Dropped(_)))
            .count();
        assert!(drops > 0);
        for _ in 0..8 {
            mobs.begin_tick();
            assert!(mobs.mob_feedback(&world, &reg, &mut Vec::new()).is_empty());
        }
        let saved = mobs.records(None);
        assert!(
            saved
                .values()
                .flatten()
                .any(|r| r.get_short("DeathTime") == Some(8))
        );
        let mut resumed = Entities::default();
        for record in saved.values().flatten() {
            assert!(resumed.load(record));
        }
        let pig = resumed
            .render_states()
            .find(|e| matches!(e.kind, EntityKind::Passive(_)))
            .unwrap()
            .id;
        for _ in 8..20 {
            resumed.begin_tick();
            assert!(!resumed.hurt_actor(pig, MobSpecies::Pig, 100, DVec3::ZERO));
            assert!(
                resumed
                    .mob_feedback(&world, &reg, &mut Vec::new())
                    .is_empty()
            );
        }
        let pose = resumed
            .interpolated_states(0.5)
            .find(|e| e.id == pig)
            .unwrap();
        assert_eq!(pose.death_time, 19.5);
        let puffs = resumed.mob_feedback(&world, &reg, &mut Vec::new());
        assert_eq!(puffs.len(), 20);
        assert!(puffs.iter().all(
        |p| matches!(p.kind, crate::sim::ParticleKind::DeathPuff {velocity} if velocity.is_finite())
    ));
        assert_eq!(resumed.render_states().count(), drops);
        assert!(
            resumed
                .mob_feedback(&world, &reg, &mut Vec::new())
                .is_empty()
        );
    }
    {
        let use_item = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        for id in [
            FOOD_APPLE,
            FOOD_BREAD,
            FOOD_STEW_MUSHROOM,
            FOOD_COOKIE,
            FOOD_FISH_RAW,
            FOOD_APPLE_GOLD,
        ] {
            for health in [10, 20] {
                let mut sim = audio_fixture();
                sim.player.health = health;
                sim.inventory.slots[0] = Some(ItemStack::new(id, 1));
                sim.step(use_item.clone()).unwrap();
                let cue = sim
                    .entity_sounds()
                    .iter()
                    .find(|x| x.key.starts_with("random.bite"));
                let name = if crate::inventory::ticks_per_heal(id) >= 10 {
                    "random.bite_extended"
                } else {
                    "random.bite"
                };
                assert_eq!(cue.map(|x| x.key), (health < 20).then_some(name));
                print_entity_cue(&format!("food.{id}.{health}"), cue);
            }
        }
        for (label, contents) in [
            ("milk", crate::bucket::BucketContent::Milk),
            ("icecream", crate::bucket::BucketContent::IceCream),
        ] {
            for health in [10, 20] {
                let mut sim = audio_fixture();
                sim.player.health = health;
                let mut stack = ItemStack::new(BUCKET_IRON, 1);
                stack.bucket_fill(contents, 1);
                sim.inventory.slots[0] = Some(stack);
                sim.step(use_item.clone()).unwrap();
                let cue = sim
                    .entity_sounds()
                    .iter()
                    .find(|x| x.key.starts_with("random.bite"));
                assert_eq!(
                    cue.map(|x| x.key),
                    (health < 20 || label == "milk").then_some("random.bite")
                );
                print_entity_cue(&format!("{label}.{health}"), cue);
            }
        }
        for (fluid, label) in [
            (FLUID_WATER_STILL, "water"),
            (FLUID_LAVA_STILL, "lava"),
            (FLUID_ACID_STILL, "acid"),
        ] {
            let mut sim = audio_fixture();
            sim.inventory.slots[0] = Some(ItemStack::new(BUCKET_IRON, 1));
            sim.world.set_block(p(8, 11, 10), fluid, 0);
            let events = sim.step(use_item.clone()).unwrap();
            let cue = SimEvent::WorldSound {
                key: "item.pickup",
                at: DVec3::new(8.5, 11.5, 10.5),
                volume: 2.2,
                pitch: 0.5,
            };
            assert!(events.contains(&cue), "{label}: {events:?}");
            println!(
                "cue bucket.{label} world item.pickup {} {} 8.500000 11.500000 10.500000",
                2.2f32.to_bits(),
                0.5f32.to_bits()
            );
        }
        let mut sim = audio_fixture();
        for (label, helmet, boots) in [
            ("empty", None, None),
            ("first", Some((16426, 0)), Some((16429, 0))),
            ("wear", Some((16426, 3)), Some((16429, 0))),
            ("swap", Some((16430, 0)), Some((16429, 0))),
            ("remove", None, None),
            ("quiet", None, None),
        ] {
            let stack = |(id, meta)| ItemStack::with_meta(id, 1, meta);
            sim.player.armor[0] = helmet.map(stack);
            sim.player.armor[3] = boots.map(stack);
            sim.step(InputFrame::default()).unwrap();
            let cue = sim.entity_sounds().iter().find(|x| x.key == "random.equip");
            assert_eq!(cue.is_some(), matches!(label, "first" | "swap" | "remove"));
            print_entity_cue(&format!("equip.{label}"), cue);
        }
        let mut sim = audio_fixture();
        sim.inventory.slots[0] = Some(ItemStack::new(16426, 1));
        sim.step(use_item).unwrap();
        let cue = sim.entity_sounds().iter().find(|x| x.key == "random.equip");
        assert!(cue.is_some());
        print_entity_cue("equip.use", cue);
        sim.step(InputFrame::default()).unwrap();
        assert!(
            sim.entity_sounds()
                .iter()
                .all(|cue| cue.key != "random.equip")
        );
    }
    {
        for space in [0, 2, 7] {
            let mut sim = audio_fixture();
            sim.inventory.slots = [Some(ItemStack::new(STONE, 64)); 36];
            sim.inventory.slots[0] = Some(ItemStack::new(COBBLE_STONE, 64 - space));
            sim.entities.spawn(
                EntityKind::Dropped(ItemStack::new(COBBLE_STONE, 7)),
                DVec3::new(8.5, 10.125, 8.5),
                DVec3::ZERO,
            );
            for _ in 0..10 {
                sim.step(InputFrame::default()).unwrap();
            }
            // The tenth item tick clears the delay after the player's pickup pass.
            assert!(sim.entity_sounds().iter().all(|x| x.key != "item.pickup"));
            sim.step(InputFrame::default()).unwrap();
            let cue = sim.entity_sounds().iter().find(|x| x.key == "item.pickup");
            assert_eq!(cue.is_some(), space == 7);
            print_entity_cue(&format!("pickup.{space}"), cue);
        }
    }
    {
        for dwarf in [false, true] {
            let mut sim = audio_fixture();
            if dwarf {
                sim.execute_command("/gamerule dwarfMode true");
            }
            sim.player.position.y += 0.05;
            sim.player.velocity.y = -0.2;
            sim.player.fall_distance = 7.;
            let events = sim.step(InputFrame::default()).unwrap();
            let at = sim.player.position;
            assert!(events.contains(&SimEvent::LandingSound { id: STONE, at }));
            let impact = events
                .iter()
                .find_map(|event| match *event {
                    SimEvent::PlayerHurtSound { at, pitch, fatal } => Some((at, pitch, fatal)),
                    _ => None,
                })
                .unwrap();
            assert_eq!(impact.0, at);
            assert!(!impact.2);
            let base = if dwarf { 2. } else { 1. };
            assert!((impact.1 - base).abs() < 0.2);
            println!("impact {dwarf} {} {}", impact.1.to_bits(), STONE);
            sim.player.damage(5);
            assert!(
                !sim.step(InputFrame::default())
                    .unwrap()
                    .iter()
                    .any(|e| matches!(e, SimEvent::PlayerHurtSound { .. }))
            );
        }
    }
}

fn audio_fixture() -> Sim {
    let mut sim = Sim::new(World::new(887, WorldType::Empty)).unwrap();
    sim.execute_command("/gamerule doMobSpawning false");
    sim.player.position = DVec3::new(8.5, 10., 8.5);
    load_rings(&mut sim.world);
    sim.world.set_block(p(8, 9, 8), STONE, 0);
    sim
}

fn print_entity_cue(label: &str, cue: Option<&EntitySound>) {
    if let Some(cue) = cue {
        println!(
            "cue {label} entity {} {} {} {:.6} {:.6} {:.6}",
            cue.key,
            cue.volume.to_bits(),
            cue.pitch.to_bits(),
            cue.position.x,
            cue.position.y,
            cue.position.z
        );
    } else {
        println!("cue {label} silent");
    }
}
