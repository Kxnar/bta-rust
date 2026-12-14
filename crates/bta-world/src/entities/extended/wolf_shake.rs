//! MobWolf.onLivingUpdate starts a shake after movement. MobWolf.tick can
//! immediately cancel it if the wolf is still swimming or exposed to rain.
use super::*;
use crate::{
    math::trig,
    sim::{ParticleEvent, ParticleKind},
};
use std::f32::consts::PI;

#[derive(Clone, Copy, Default)]
pub(in crate::entities) enum WolfShake {
    #[default]
    Dry,
    Wet,
    Shaking {
        previous: f32,
        time: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WolfShakePose {
    pub shading: f32,
    /// Head, upper body, body and tail rotations in radians.
    pub roll: [f32; 4],
}

impl<K> Entity<K> {
    // MobRendererWolf adds interest to shake roll only on the head.
    pub(super) fn wolf_pose(&self, partial: f32) -> Option<WolfShakePose> {
        let mut pose = self.wolf_shake.sample(partial);
        let [prev, now] = self.wolf_interest;
        if prev != 0. || now != 0. {
            pose.get_or_insert(WolfShakePose {
                shading: 1.,
                roll: [0.; 4],
            })
            .roll[0] += (prev + (now - prev) * partial) * 0.15 * PI;
        }
        pose
    }
}

impl WolfShake {
    pub(super) fn sample(self, partial: f32) -> Option<WolfShakePose> {
        let time = match self {
            Self::Dry => return None,
            Self::Wet => 0.,
            Self::Shaking { previous, time } => previous + (time - previous) * partial,
        };
        Some(WolfShakePose {
            shading: 0.75 + time / 8.,
            roll: [0., -0.08, -0.16, -0.2].map(|offset| {
                let phase = ((time + offset) / 1.8).clamp(0., 1.) * PI;
                trig(phase, false) * trig(phase * 11., false) * 0.15 * PI
            }),
        })
    }
}

pub(super) fn tick(
    e: &mut Entity<WorldEntityKind>,
    world: &World,
    env: &MobEnv,
    effects: &mut TickEffects,
) {
    let position = e.state.position;
    if e.was_in_water == Some(true)
        || env.rained_on(world, BlockPos::from_coords(position.to_array()))
    {
        e.wolf_shake = WolfShake::Wet;
        return;
    }
    let previous = match e.wolf_shake {
        WolfShake::Dry => return,
        WolfShake::Wet if !e.grounded || !e.ground_path.is_empty() || e.no_ai() => return,
        WolfShake::Wet => {
            effects.sounds.push(EntitySound {
                key: "mob.wolf.shake",
                position,
                volume: 0.4,
                pitch: (e.rng.next_float() - e.rng.next_float()) * 0.2 + 1.,
            });
            0.
        }
        WolfShake::Shaking { time, .. } => time,
    };
    if previous >= 2. {
        e.wolf_shake = WolfShake::Dry;
        return;
    }
    let time = previous + 0.05;
    e.wolf_shake = WolfShake::Shaking { previous, time };
    if time > 0.4 {
        let count = (trig((time - 0.4) * PI, false) * 7.) as i32;
        let y = f64::from(e.ext_bounds().min_y as f32 + 0.8);
        let mut offset = || {
            f64::from((e.rng.next_float() * 2. - 1.) * MobSpecies::Wolf.properties().width * 0.5)
        };
        for _ in 0..count {
            effects.particles.push(ParticleEvent {
                kind: ParticleKind::FishingSplash {
                    velocity: e.velocity,
                },
                position: DVec3::new(position.x + offset(), y, position.z + offset()),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wet_wolf_waits_for_ground_and_no_path_then_shakes_dry() {
        let mut world = World::new(112, crate::WorldType::Flat);
        world.ensure_chunk(crate::ChunkPos { x: 0, z: 0 }).unwrap();
        let p = DVec3::new(4.5, 7., 8.5);
        let mut wolf = Entity::new(1, WorldEntityKind::Mob(MobSpecies::Wolf), p, DVec3::X);
        // HEAL-08: only an idle wolf looking at the player tracks food.
        for item in [16447, 16448, 16550, 16551] {
            let mut observer =
                Entity::new(2, WorldEntityKind::Mob(MobSpecies::Wolf), p, DVec3::ZERO);
            observer
                .original
                .insert("BtaRustTamed".into(), Tag::Byte(1));
            observer.update_interest(Some(item));
            assert!(observer.wolf_pose(1.).is_none());
            observer.wander = 2;
            observer.update_interest(Some(item));
            assert_eq!(
                observer.wolf_pose(0.5).unwrap().roll,
                [0.2 * 0.15 * PI, 0., 0., 0.]
            );
            observer.update_interest(Some(16480));
            assert!(observer.wolf_pose(1.).unwrap().roll[0] < 0.4 * 0.15 * PI);
        }
        let mut effects = TickEffects::default();
        let clear = MobEnv::default();
        let rain = MobEnv {
            weather: crate::Weather::Rain,
            ..clear
        };
        tick(&mut wolf, &world, &rain, &mut effects);
        assert_eq!(wolf.wolf_shake.sample(0.).unwrap().shading, 0.75);
        wolf.grounded = false;
        tick(&mut wolf, &world, &clear, &mut effects);
        wolf.grounded = true;
        wolf.ground_path
            .push_back(BlockPos::from_coords(p.to_array()));
        tick(&mut wolf, &world, &clear, &mut effects);
        assert!(effects.sounds.is_empty());
        wolf.ground_path.clear();
        tick(&mut wolf, &world, &clear, &mut effects);
        assert_eq!(effects.sounds.len(), 1);
        wolf.was_in_water = Some(true);
        tick(&mut wolf, &world, &clear, &mut effects);
        assert!(matches!(wolf.wolf_shake, WolfShake::Wet));
        wolf.was_in_water = Some(false);
        effects.sounds.clear();
        // Pinned MobWolf.tick after entity event 8, sampled at partialTick = 0.5.
        let splashes = [1, 2, 3, 4, 4, 5, 6, 6, 6, 7, 6, 6, 6, 5, 4, 4, 3, 2, 1];
        for i in 1..=42 {
            effects.particles.clear();
            tick(&mut wolf, &world, &clear, &mut effects);
            assert_eq!(
                effects.particles.len(),
                if (9..=27).contains(&i) {
                    splashes[i - 9]
                } else {
                    0
                },
                "tick {i}"
            );
            for event in &effects.particles {
                assert_eq!(
                    event.kind,
                    ParticleKind::FishingSplash {
                        velocity: wolf.velocity
                    }
                );
                assert_eq!(event.position.y, f64::from(7.8_f32));
                assert!(
                    (event.position.x - p.x).abs() <= 0.4 && (event.position.z - p.z).abs() <= 0.4
                );
            }
            let pose = wolf.wolf_shake.sample(0.5);
            assert_eq!(pose.is_some(), i < 42);
            if i == 18 {
                let pose = pose.unwrap();
                assert_eq!(pose.shading, 0.859375);
                assert_eq!(pose.roll, [-0.41757843, 0.19950931, 0.40982068, 0.16660811]);
            }
        }
        assert_eq!(effects.sounds.len(), 1);
        assert_eq!(effects.sounds[0].key, "mob.wolf.shake");
        assert_eq!(effects.sounds[0].volume, 0.4);
    }
}
