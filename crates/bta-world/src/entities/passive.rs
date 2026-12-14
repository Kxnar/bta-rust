//! Shared MobPathfinder steering and MobAnimal food tracking.
use super::*;
use crate::{BlockPos, pathfinding};

// MobPathfinder resets xRot before Mob.lookAt limits the vertical turn.
pub(super) fn look_pitch(species: MobSpecies, to_eye: DVec3, limit: f32) -> f32 {
    let dy = to_eye.y - f64::from(species.properties().height * 0.85);
    let horizontal = (to_eye.x * to_eye.x + to_eye.z * to_eye.z).sqrt() as f32;
    -(dy.atan2(f64::from(horizontal)).to_degrees() as f32).clamp(-limit, limit)
}

impl<K> Entity<K> {
    pub(super) fn set_path(&mut self, world: &World, to: DVec3, range: u16, species: MobSpecies) {
        self.ground_path =
            crate::pathfinding::ground_path(world, self.state.position, to, range, species).into();
    }

    pub(super) fn roam(&mut self, world: &World, sky_darkness: u8, species: MobSpecies) {
        let origin = BlockPos::from_coords(self.state.position.to_array());
        let mut best = origin;
        let mut best_weight = f32::NEG_INFINITY;
        for _ in 0..10 {
            let candidate = BlockPos {
                x: origin.x + self.rng.next_int_bounded(13) - 6,
                y: origin.y + self.rng.next_int_bounded(7) - 3,
                z: origin.z + self.rng.next_int_bounded(13) - 6,
            };
            let weight = if !world.contains(candidate) {
                0.
            } else if world.block(candidate.offset(crate::Direction::Down)) == crate::ids::GRASS {
                10.
            } else {
                let light = world.packed_light(candidate);
                let level = (light >> 4).saturating_sub(sky_darkness).max(light & 15);
                crate::lighting::ramp(level) - 0.5
            };
            if weight > best_weight {
                best = candidate;
                best_weight = weight;
            }
        }
        self.set_path(
            world,
            DVec3::new(
                best.x as f64 + 0.5,
                best.y as f64 + 0.5,
                best.z as f64 + 0.5,
            ),
            10,
            species,
        );
    }

    pub(super) fn follow_path(
        &mut self,
        world: &World,
        species: MobSpecies,
        speed: f32,
        look_at: Option<DVec3>,
        stop: bool,
    ) {
        let pos = self.state.position;
        while let Some(&node) = self.ground_path.front() {
            let goal = pathfinding::waypoint(node, species);
            if pathfinding::reached(pos, goal, species) {
                self.ground_path.pop_front();
                continue;
            }
            pathfinding::turn_towards(&mut self.state.yaw, goal - pos);
            self.forward = speed;
            if self.grounded && goal.y > (pos.y + 0.5).floor() {
                self.velocity.y = if species == MobSpecies::Deer {
                    0.5
                } else {
                    0.42
                };
            }
            break;
        }
        self.state.head_pitch = if let Some(eye) = look_at {
            pathfinding::turn_towards(&mut self.state.yaw, eye - pos);
            look_pitch(species, eye - pos, 30.)
        } else {
            0.
        };
        if self.horizontal_collision && self.ground_path.is_empty() && self.grounded {
            self.velocity.y = if species == MobSpecies::Deer {
                0.5
            } else {
                0.42
            };
        }
        if stop {
            self.forward = 0.;
        }
        if self.forward > 0. {
            let speed = mob_acceleration(world, pos, self.grounded, 0.1) as f32;
            self.velocity += forward_motion(self.state.yaw, self.forward, speed);
            self.forward *= 0.98;
        }
    }

    pub(super) fn idle_look(&mut self, species: MobSpecies, player: &crate::Player) {
        self.forward = 0.;
        self.state.head_pitch = 0.;
        let delta = player.position - self.state.position;
        if self.rng.next_float() < 0.02 {
            if !player.dead && delta.length_squared() < 64. {
                self.wander = 11 + self.rng.next_int_bounded(20) as u32;
            } else {
                self.idle_turn = (self.rng.next_float() - 0.5) * 20.;
            }
        }
        if player.dead {
            self.wander = 0;
        }
        if self.wander > 0 {
            self.state.head_pitch = look_pitch(species, player.eye() - self.state.position, 40.);
            pathfinding::turn_by(&mut self.state.yaw, delta, 10.);
            self.wander -= 1;
            if delta.length_squared() > 64. {
                self.wander = 0;
            }
        } else {
            if self.rng.next_float() < 0.05 {
                self.idle_turn = (self.rng.next_float() - 0.5) * 20.;
            }
            self.state.yaw += self.idle_turn;
        }
    }
}

fn forward_motion(yaw: f32, input: f32, speed: f32) -> DVec3 {
    let forward = input * 0.98;
    let acceleration = forward * (speed / (forward * forward).sqrt().max(1.));
    let angle = yaw * std::f32::consts::PI / 180.;
    DVec3::new(
        f64::from(-acceleration * crate::math::trig(angle, false)),
        0.,
        f64::from(acceleration * crate::math::trig(angle, true)),
    )
}

// ItemTags and BlockTags favourite items from the pinned registry.
fn favourite(kind: MobKind, item: u16) -> bool {
    match kind {
        MobKind::Cow => item == 16424,
        MobKind::Chicken => matches!(item, 16423 | 16530),
        MobKind::Pig => matches!(item, 340 | 341),
        MobKind::Sheep => matches!(item, 320 | 321 | 330..=335),
    }
}

impl Entity {
    pub(super) fn passive_ai(
        &mut self,
        world: &World,
        kind: MobKind,
        actor: &crate::Player,
        held: Option<u16>,
        sky_darkness: u8,
    ) {
        self.path_controlled = true;
        let species = kind.into();
        if self.sheep_eating != 0 {
            self.forward = 0.;
            return;
        }
        let player = actor.position;
        if actor.dead || !player.is_finite() {
            self.target = None;
        }
        let chasing = self.target == Some(0);
        if chasing && (self.ground_path.is_empty() || self.rng.next_int_bounded(20) == 0) {
            self.set_path(world, player, 16, species);
        } else if (self.ground_path.is_empty() && self.rng.next_int_bounded(80) == 0)
            || self.rng.next_int_bounded(80) == 0
        {
            self.roam(world, sky_darkness, species);
        }
        let idle = self.ground_path.is_empty() || self.rng.next_int_bounded(100) == 0;
        if idle {
            self.idle_look(species, actor);
            self.ground_path.clear();
        }
        // MobAnimal checks food after MobPathfinder chooses the route.
        let distance = self.state.position.distance_squared(player);
        self.target = (!actor.dead
            && (chasing || distance < 100.)
            && held.is_some_and(|id| favourite(kind, id)))
        .then_some(0);
        if !idle {
            let stop = self.target.is_some() && distance < 9.;
            self.follow_path(world, species, 0.7, chasing.then(|| actor.eye()), stop);
            self.rng.next_float();
        }
        self.idle_turn *= 0.9;
    }
}
#[test]
fn passive_mob_pathing_and_food_roaming() {
    {
        // MobPathfinder.updateAI and Entity.moveRelative on a straight eastward route.
        for (mut yaw, expected, x, z) in [
            (0., -30., 0.009999445639550686, 0.017319869250059128),
            (-80., -78.69006, 0.019611580297350883, 0.003920610528439283),
            (170., 200., 0.006838801316916943, -0.018794434145092964),
            (-270., -300., -0.017320826649665833, 0.009999445639550686),
            (90., 60., -0.017319869250059128, 0.0100011071190238),
        ] {
            crate::pathfinding::turn_towards(&mut yaw, DVec3::new(2.5, 0., 0.5));
            let acceleration = forward_motion(yaw, 1.1, 0.02);
            assert_eq!(yaw, expected);
            assert_eq!(acceleration, DVec3::new(x, 0., z));
        }
    }
    {
        let mut world = World::new(112, crate::WorldType::Empty);
        for x in -1..=1 {
            for z in -1..=1 {
                world.ensure_chunk(ChunkPos { x, z }).unwrap();
            }
        }
        for x in 0..16 {
            for z in 0..16 {
                world.set_block(BlockPos { x, y: 20, z }, crate::ids::GRASS, 0);
            }
        }
        for (distance, food, step, seed, x, z) in [
            (2., None, false, 482, 9.238285818869983, 9.185324490256834),
            (
                8.,
                Some(16424),
                false,
                0,
                9.824227384638519,
                8.507208932619736,
            ),
            (
                8.,
                Some(16424),
                true,
                0,
                6.550000011920929,
                8.505064125388994,
            ),
        ] {
            let mut player = crate::Player::new(DVec3::new(4.5 + distance, 21., 8.5));
            for z in 7..=9 {
                world.set_block(BlockPos { x: 7, y: 21, z }, u16::from(step), 0);
            }
            let mut mobs = Entities::default();
            mobs.spawn_extended(
                WorldEntityKind::Mob(MobSpecies::Cow),
                DVec3::new(4.5, 21., 8.5),
                DVec3::ZERO,
            );
            mobs.list[0].rng = JavaRandom::new(seed);
            for _ in 0..64 {
                // Mob.baseTick rolls the living sound before any AI.
                mobs.list[0].living_call(MobSpecies::Cow, &mut Vec::new());
                mobs.tick_actors_with_player(&world, &mut player, false, food, 0);
                assert_eq!(mobs.list[0].target.is_some(), food.is_some());
            }
            assert!(mobs.list[0].state.position.distance(DVec3::new(x, 21., z)) < 1e-6);
            mobs.tick_actors_with_player(&world, &mut player, false, None, 0);
            assert_eq!(mobs.list[0].target, None);
        }
    }
}
