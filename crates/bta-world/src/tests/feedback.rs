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
fn footsteps_follow_walk_dist_marks() {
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

#[test]
fn sneaking_is_silent_and_freezes_walk_dist() {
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

#[test]
fn override_stepsound_block_above_takes_the_step() {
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

#[test]
fn mobs_make_their_hurt_and_death_sounds() {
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

#[test]
fn falling_melee_adds_damage_without_crit_particles() {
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

#[test]
fn mob_death_countdown_survives_native_reload_without_respending_loot() {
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
    let saved = mobs.records();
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

#[test]
fn walking_mob_footsteps_use_ice_at_native_distance_marks() {
    let mut sim = settled_sim();
    for x in 0..16 {
        for z in 0..16 {
            sim.world.set_block(p(x, 6, z), ICE, 0);
        }
    }
    let at = DVec3::new(3.5, 7., 3.5);
    let pig = sim
        .entities
        .spawn(EntityKind::Passive(MobKind::Pig), at, DVec3::X * 1.4);
    let mut distance = 0.;
    let mut previous = at;
    let mut heard = 0;
    for _ in 0..7 {
        let events = sim.step(InputFrame::default()).unwrap();
        let pose = sim.entities.render_states().find(|e| e.id == pig).unwrap();
        let delta = pose.position - previous;
        let before = distance;
        distance += delta.x.hypot(delta.z) * 0.6;
        for (_, id, at) in footsteps(&events) {
            if at == pose.position {
                let mark = (heard + 2) as f64;
                assert!(before < mark && mark <= distance);
                assert_eq!(id, ICE);
                heard += 1;
            }
        }
        previous = pose.position;
    }
    assert!(heard >= 1);
}
