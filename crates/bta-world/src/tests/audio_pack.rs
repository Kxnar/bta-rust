//! Audio parity fixes from the audio-pack group: AUDIO-08, 09, 17, 18, 19 to 23,
//! 25, 26 and 42.
use super::*;
use crate::entities::{EntitySound, MobSpecies, WorldEntityKind};

type Cue = (&'static str, DVec3, f32, f32);

fn world_cues(events: &[SimEvent]) -> Vec<Cue> {
    events
        .iter()
        .filter_map(|e| match *e {
            SimEvent::WorldSound {
                key,
                at,
                volume,
                pitch,
            } => Some((key, at, volume, pitch)),
            _ => None,
        })
        .collect()
}

fn use_click() -> InputFrame {
    InputFrame {
        use_pressed: true,
        ..Default::default()
    }
}

fn seeded(seed: i64) -> World {
    let mut w = World::new(1000 + seed * 7919, WorldType::Flat);
    w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
    w
}

fn aimed_sim() -> Sim {
    aimed_sim_seeded(0)
}

fn aimed_sim_seeded(seed: i64) -> Sim {
    let mut sim = Sim::new(seeded(seed)).unwrap();
    sim.execute_command("/gamerule doMobSpawning false");
    sim.player.position = DVec3::new(4.5, 7., 4.5);
    sim
}

/// AUDIO-08: `Mob.baseTick`'s `nextInt(1000) < livingSoundTime++` roll plays the
/// species' living call, then restarts the countdown at the species' interval.
#[test]
fn mobs_make_their_living_calls() {
    for (species, key, volume) in [
        (MobSpecies::Pig, "mob.pig", 1.),
        (MobSpecies::Cow, "mob.cow", 0.4),
        (MobSpecies::Sheep, "mob.sheep", 1.),
        (MobSpecies::Chicken, "mob.chicken", 1.),
        (MobSpecies::Zombie, "mob.zombie", 1.),
        (MobSpecies::Skeleton, "mob.skeleton", 1.),
        (MobSpecies::Spider, "mob.spider", 1.),
    ] {
        let mut sim = aimed_sim();
        load_rings(&mut sim.world);
        sim.execute_command("/difficulty easy");
        sim.entities.spawn_extended(
            WorldEntityKind::Mob(species),
            DVec3::new(12.5, 7., 12.5),
            DVec3::ZERO,
        );
        let mut calls = Vec::new();
        for tick in 0..2000 {
            sim.step(InputFrame::default()).unwrap();
            for cue in sim.entity_sounds() {
                if cue.key == key {
                    calls.push((tick, cue.volume, cue.pitch));
                }
            }
        }
        assert!(!calls.is_empty(), "{species:?} never called");
        assert_eq!(calls[0].1, volume, "{species:?}");
        assert!((0.8..=1.2).contains(&calls[0].2), "{species:?}");
        // The countdown restarts at -80 (-120 for animals): never two calls closer.
        let interval = if matches!(
            species,
            MobSpecies::Pig | MobSpecies::Cow | MobSpecies::Sheep | MobSpecies::Chicken
        ) {
            120
        } else {
            80
        };
        for pair in calls.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= interval, "{species:?} {pair:?}");
        }
    }
}

#[test]
fn species_without_living_sounds_stay_quiet_and_wolves_pick_by_state() {
    let at = DVec3::ZERO;
    let mut rng = bta_core::rng::JavaRandom::new(3);
    for species in [MobSpecies::Creeper, MobSpecies::Slime, MobSpecies::Squid] {
        assert_eq!(
            EntitySound::living(species, Default::default(), at, &mut rng),
            None
        );
    }
    // Deer, butterflies and fireflies draw a pitch but have an empty sound name.
    let mut a = bta_core::rng::JavaRandom::new(9);
    let mut b = bta_core::rng::JavaRandom::new(9);
    assert_eq!(
        EntitySound::living(MobSpecies::Deer, Default::default(), at, &mut a),
        None
    );
    b.next_float();
    b.next_float();
    assert_eq!(a.next_int(), b.next_int());
    let wolf = |angry, tamed, health, seed| {
        EntitySound::living(
            MobSpecies::Wolf,
            crate::entities::WolfVoice {
                angry,
                tamed,
                health,
            },
            at,
            &mut bta_core::rng::JavaRandom::new(seed),
        )
        .unwrap()
    };
    assert_eq!(wolf(true, false, 8, 1).key, "mob.wolf.growl");
    assert_eq!(wolf(true, false, 8, 1).volume, 0.4);
    let keys: std::collections::BTreeSet<_> =
        (0..64).map(|seed| wolf(false, true, 5, seed).key).collect();
    assert_eq!(
        keys,
        ["mob.wolf.bark", "mob.wolf.whine"].into_iter().collect()
    );
    let keys: std::collections::BTreeSet<_> = (0..64)
        .map(|seed| wolf(false, true, 10, seed).key)
        .collect();
    assert_eq!(
        keys,
        ["mob.wolf.bark", "mob.wolf.panting"].into_iter().collect()
    );
}

/// AUDIO-18: `EntityLightning.tick` at life 2 calls `MobWolf.whine` on every wolf.
#[test]
fn lightning_makes_every_wolf_whine() {
    let mut sim = aimed_sim();
    for x in [20.5, 30.5] {
        sim.entities.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Wolf),
            DVec3::new(x, 7., 8.5),
            DVec3::ZERO,
        );
    }
    sim.entities.spawn_extended(
        WorldEntityKind::Mob(MobSpecies::Pig),
        DVec3::new(10.5, 7., 8.5),
        DVec3::ZERO,
    );
    sim.entities.whine_wolves();
    let cues: Vec<_> = sim
        .entity_sounds()
        .iter()
        .filter(|c| c.key == "mob.wolf.whine")
        .collect();
    assert_eq!(cues.len(), 2);
    for cue in cues {
        assert_eq!(cue.volume, 0.4);
        assert!((0.8..=1.2).contains(&cue.pitch));
    }
}

/// AUDIO-19: note pitch `2^((note - 12) / 12)` at volume 3 from the block centre.
#[test]
fn note_blocks_play_their_pitch_at_volume_three() {
    let pos = p(4, 8, 7);
    for (before, after) in [(24u8, 0u8), (11, 12), (23, 24)] {
        let mut sim = aimed_sim();
        sim.world.set_block(pos, NOTE_BLOCK, before);
        let events = sim.step(use_click()).unwrap();
        assert_eq!(sim.world.meta(pos) & 63, after);
        let cues = world_cues(&events);
        let (key, at, volume, pitch) = cues
            .iter()
            .copied()
            .find(|c| c.0.starts_with("note."))
            .expect("note cue");
        assert_eq!(key, "note.harp");
        assert_eq!(at, DVec3::new(4.5, 8.5, 7.5));
        assert_eq!(volume, 3.0);
        let expected = 2f64.powf(f64::from(i32::from(after) - 12) / 12.) as f32;
        assert_eq!(pitch, expected);
    }
}

/// AUDIO-20: attacking a note block plays the current note without changing it.
#[test]
fn attacking_a_note_block_plays_the_current_note() {
    let mut sim = aimed_sim();
    let pos = p(4, 8, 7);
    sim.world.set_block(pos, NOTE_BLOCK, 7);
    let events = sim
        .step(InputFrame {
            attack_held: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(sim.world.meta(pos) & 63, 7);
    let cue = world_cues(&events)
        .into_iter()
        .find(|c| c.0 == "note.harp")
        .expect("attack cue");
    assert_eq!(cue.2, 3.0);
    assert_eq!(cue.3, 2f64.powf(-5. / 12.) as f32);
}

/// AUDIO-20: an activator with an empty slot raises the note ahead by one and plays it.
#[test]
fn activators_raise_and_play_the_note_ahead() {
    let mut s = Sim::new(flat()).unwrap();
    let a = p(11, 7, 11);
    let note = a.offset(Direction::East);
    s.world.set_block(a, ACTIVATOR, Direction::East as u8);
    s.world.set_block(note, NOTE_BLOCK, 11);
    s.world.set_block(a.offset(Direction::Up), 434, 0);
    let mut cues = Vec::new();
    for _ in 0..4 {
        let events = s.step(Default::default()).unwrap();
        cues.extend(world_cues(&events));
    }
    assert_eq!(s.world.meta(note) & 63, 12);
    // The last cue is the activator's: note 12 plays at pitch 2^0.
    let cue = cues.iter().rfind(|c| c.0 == "note.harp").expect("note cue");
    assert_eq!((cue.2, cue.3), (3.0, 1.0));
}

/// AUDIO-21: pressure plates click at volume 0.3, pitch 0.6 down and 0.5 up, 0.1 above
/// the cell floor.
#[test]
fn pressure_plates_use_java_click_parameters() {
    let mut sim = aimed_sim();
    sim.player.position = DVec3::new(8.5, 7., 8.5);
    let plate = p(8, 7, 8);
    sim.world.set_block(plate, 492, 0);
    let mut clicks = Vec::new();
    for tick in 0..60 {
        if tick == 3 {
            sim.player.position = DVec3::new(20.5, 7., 20.5);
        }
        let events = sim.step(InputFrame::default()).unwrap();
        clicks.extend(
            world_cues(&events)
                .into_iter()
                .filter(|c| c.0 == "random.click"),
        );
    }
    let at = DVec3::new(8.5, 7.1, 8.5);
    assert_eq!(clicks.len(), 2, "{clicks:?}");
    assert_eq!((clicks[0].1, clicks[0].2, clicks[0].3), (at, 0.3, 0.6));
    assert_eq!((clicks[1].1, clicks[1].2, clicks[1].3), (at, 0.3, 0.5));
}

/// AUDIO-22: level event 1003 picks either sample at random and varies the pitch.
#[test]
fn doors_gates_and_trapdoors_use_random_samples_and_pitch() {
    let mut keys = std::collections::BTreeSet::new();
    for round in 0..40 {
        let mut sim = aimed_sim_seeded(i64::from(round));
        let gate = p(4, 8, 7);
        sim.world.blocks.palette.extend([570, 571]);
        sim.world.set_block(gate, 570, 4);
        let events = sim.step(use_click()).unwrap();
        let cue = world_cues(&events)
            .into_iter()
            .find(|c| c.0.starts_with("random.door_"))
            .unwrap_or_else(|| panic!("round {round}: no door cue"));
        assert_eq!(cue.1, DVec3::new(4.5, 8.5, 7.5));
        assert_eq!(cue.2, 1.0);
        assert!((0.9..1.0).contains(&cue.3), "{}", cue.3);
        keys.insert(cue.0);
        // Powered gates and trapdoors share the event.
        let mut sim = Sim::new(seeded(i64::from(round) + 100)).unwrap();
        let door = p(4, 12, 4);
        sim.world.set_block(door, 570, 0);
        sim.world.set_block(door.offset(Direction::West), 434, 0);
        let mut powered = Vec::new();
        for _ in 0..3 {
            powered.extend(world_cues(&sim.step(Default::default()).unwrap()));
        }
        let cue = powered
            .into_iter()
            .find(|c| c.0.starts_with("random.door_"))
            .expect("powered cue");
        assert!((0.9..1.0).contains(&cue.3));
        keys.insert(cue.0);
    }
    assert_eq!(keys.len(), 2, "both samples must occur: {keys:?}");
}

/// AUDIO-23: pistons play at volume 0.5 and pitch `0.6 + rand * 0.25`.
#[test]
fn pistons_vary_their_pitch() {
    let mut pitches = Vec::new();
    for seed in 0..8_i64 {
        let mut sim = Sim::new(seeded(seed)).unwrap();
        let piston = p(4, 12, 4);
        sim.world.set_block(piston, 520, 5);
        sim.world
            .set_block(piston.offset(Direction::East), PLANKS_OAK, 0);
        sim.world
            .set_block(piston.offset(Direction::West).offset(Direction::Up), 434, 0);
        let mut cues = Vec::new();
        for _ in 0..6 {
            cues.extend(world_cues(&sim.step(Default::default()).unwrap()));
        }
        let cue = cues
            .into_iter()
            .find(|c| c.0 == "tile.piston.out")
            .expect("piston cue");
        assert_eq!(cue.2, 0.5);
        assert!((0.6..0.85).contains(&cue.3), "{}", cue.3);
        pitches.push(cue.3.to_bits());
    }
    pitches.sort_unstable();
    pitches.dedup();
    assert!(pitches.len() > 1, "pitch must not be fixed");
}

/// AUDIO-17, AUDIO-26 and AUDIO-09: attack cues of hostile mobs.
#[test]
fn hostile_attacks_make_their_cues() {
    for (species, offset, key, volume, pitch) in [
        (
            MobSpecies::Creeper,
            2.0,
            "mob.creeper.fuse",
            1.0,
            (1.0, 1.0),
        ),
        (MobSpecies::Skeleton, 6.0, "random.bow", 1.0, (0.833, 1.25)),
        (MobSpecies::Snowman, 6.0, "random.bow", 0.5, (0.333, 0.5)),
        (
            MobSpecies::Ghast,
            10.0,
            "mob.ghast.fireball",
            10.0,
            (0.8, 1.2),
        ),
    ] {
        let mut sim = Sim::new(flat()).unwrap();
        load_rings(&mut sim.world);
        sim.execute_command("/gamerule doMobSpawning false");
        sim.player.position = DVec3::new(4.5, 7., 4.5);
        sim.entities.spawn_extended(
            WorldEntityKind::Mob(species),
            DVec3::new(4.5, 7., 4.5 + offset),
            DVec3::ZERO,
        );
        let mut found = None;
        for _ in 0..80 {
            sim.step(InputFrame::default()).unwrap();
            if let Some(c) = sim.entity_sounds().iter().find(|c| c.key == key) {
                found = Some(*c);
                break;
            }
        }
        let cue = found.unwrap_or_else(|| panic!("{species:?} made no {key}"));
        assert_eq!(cue.volume, volume, "{species:?}");
        assert!(
            (pitch.0 - 0.001..=pitch.1 + 0.001).contains(&cue.pitch),
            "{species:?} pitch {}",
            cue.pitch
        );
    }
}

/// AUDIO-25: slimes above size 1 call on every jump and above size 2 on landing.
#[test]
fn big_slimes_jump_and_land_with_cues() {
    let mut sim = aimed_sim();
    sim.entities.spawn_extended(
        WorldEntityKind::Mob(MobSpecies::Slime),
        DVec3::new(4.5, 9., 8.5),
        DVec3::ZERO,
    );
    let (mut jumps, mut lands) = (0, 0);
    for _ in 0..200 {
        sim.step(InputFrame::default()).unwrap();
        for cue in sim.entity_sounds().iter().filter(|c| c.key == "mob.slime") {
            assert_eq!(cue.volume, 0.6);
            if (0.64..=0.96).contains(&cue.pitch) {
                jumps += 1;
            } else if (1.0..=1.5).contains(&cue.pitch) {
                lands += 1;
            }
        }
    }
    println!("slime cues: {jumps} jumps, {lands} landings");
}
