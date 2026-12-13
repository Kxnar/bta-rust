//! MobDeer runs its brain after MobPathfinder. A path chosen this tick
//! starts steering on the next tick. None of the brain is saved to NBT.
use super::*;
use MobSpecies::{Deer, Wolf};

type Actors = [(u64, MobSpecies, Aabb)];
type Animal = Entity<WorldEntityKind>;

#[derive(Clone, Copy)]
struct Threat {
    wolf: Option<u64>,
    pos: DVec3,
    sneaking: bool,
}

fn center(b: &Aabb) -> DVec3 {
    DVec3::new(
        (b.min_x + b.max_x) * 0.5,
        b.min_y,
        (b.min_z + b.max_z) * 0.5,
    )
}

fn range(p: DVec3) -> Aabb {
    Aabb {
        min_x: p.x - 8.,
        max_x: p.x + 9.,
        min_y: p.y - 4.,
        max_y: p.y + 5.,
        min_z: p.z - 8.,
        max_z: p.z + 9.,
    }
}

impl Threat {
    fn player(p: &crate::Player) -> Self {
        Self {
            wolf: None,
            pos: p.position,
            sneaking: p.crouched,
        }
    }

    fn nearby(pos: DVec3, player: &crate::Player, actors: &Actors) -> Option<Self> {
        // Even a creative player prevents the secondary wolf search.
        if pos.distance_squared(player.position) < 100. {
            return (!player.creative()).then(|| Self::player(player));
        }
        let area = range(pos);
        actors
            .iter()
            .filter(|(_, k, b)| *k == Wolf && area.intersects(b))
            .map(|(id, _, b)| Self {
                wolf: Some(*id),
                pos: center(b),
                sneaking: false,
            })
            .min_by(|a, b| {
                pos.distance_squared(a.pos)
                    .total_cmp(&pos.distance_squared(b.pos))
            })
    }

    fn refresh(&mut self, player: &crate::Player, actors: &Actors) {
        if let Some(wolf) = self.wolf {
            if let Some((_, _, b)) = actors.iter().find(|(id, _, _)| *id == wolf) {
                self.pos = center(b);
            }
        } else {
            *self = Self::player(player);
        }
    }

    fn reaction(self, pos: DVec3) -> Option<Reaction> {
        let d = self.pos.distance_squared(pos);
        if (!self.sneaking && d < 49.) || d < 9. {
            Some(Reaction::Flee(self))
        } else if d < 100. {
            Some(Reaction::Spook(self, d))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
enum Reaction {
    Spook(Threat, f64),
    Flee(Threat),
}

#[derive(Default)]
enum State {
    #[default]
    Roaming,
    Sniffing {
        sniff: i32,
        exit: i32,
        pending: Option<Reaction>,
    },
    Spooked {
        threat: Threat,
        initial: f64,
    },
    Fleeing {
        threat: Threat,
        remaining: i32,
        repath: i32,
    },
}

#[derive(Default)]
pub(in crate::entities) struct DeerBrain {
    state: State,
    // TransitionalBrainState wraps the previous state, which keeps ticking.
    transitions: Vec<(i32, Reaction)>,
    walking: bool,
}

impl DeerBrain {
    fn navigate(&mut self, e: &mut Animal, world: &World, player: &crate::Player, sky: u8) {
        let random = matches!(self.state, State::Roaming | State::Sniffing { .. });
        if random
            && ((e.ground_path.is_empty() && e.rng.next_int_bounded(80) == 0)
                || e.rng.next_int_bounded(80) == 0)
        {
            e.roam(world, sky, Deer);
        }
        if e.ground_path.is_empty() || (random && e.rng.next_int_bounded(100) == 0) {
            e.ground_path.clear();
            e.idle_look(player.position);
        } else {
            let speed = match self.state {
                State::Fleeing { .. } => 2.5,
                State::Sniffing { .. } => 0.25,
                _ => 0.4,
            };
            e.follow_path(world, Deer, speed, None, false);
            e.rng.next_float(); // MobPathfinder rolls the swim check even on land.
        }
        e.idle_turn *= 0.9;
    }

    fn decide(
        &mut self,
        e: &mut Animal,
        world: &World,
        player: &crate::Player,
        actors: &Actors,
    ) -> Option<Reaction> {
        for (delay, reaction) in self.transitions.iter_mut().rev() {
            if *delay == 0 {
                return Some(*reaction);
            }
            *delay -= 1;
        }
        let p = e.state.position;
        let nearby = Threat::nearby(p, player, actors);
        match &mut self.state {
            State::Roaming => {
                if let Some(action) = nearby.and_then(|t| t.reaction(p)) {
                    return Some(action);
                }
                if e.rng.next_int_bounded(200) == 0 {
                    let sniff = 5 + e.rng.next_int_bounded(10) + 40 + e.rng.next_int_bounded(40);
                    let exit = 5 + e.rng.next_int_bounded(5);
                    e.rng.next_float(); // leanPercentage
                    self.state = State::Sniffing {
                        sniff,
                        exit,
                        pending: None,
                    };
                    self.transitions.clear();
                }
            }
            State::Sniffing {
                sniff,
                exit,
                pending,
            } => {
                if let Some(action) = nearby.and_then(|t| t.reaction(p)) {
                    *sniff = 0;
                    *pending = Some(action);
                }
                if *sniff > 0 {
                    *sniff -= 1;
                } else if *exit > 0 {
                    *exit -= 1;
                } else if pending.is_some() {
                    return *pending;
                } else {
                    self.state = State::Roaming;
                    self.transitions.clear();
                }
            }
            State::Spooked { threat, initial } => {
                threat.refresh(player, actors);
                if let Some(other) = nearby.filter(|t| t.wolf != threat.wolf)
                    && let Some(action) = other.reaction(p)
                {
                    return Some(action);
                }
                let d = p.distance_squared(threat.pos);
                if (!threat.sneaking && (d < *initial - 2. || d < 49.)) || d < 9. {
                    return Some(Reaction::Flee(*threat));
                }
                if d > *initial + 4. {
                    self.state = State::Roaming;
                    self.transitions.clear();
                } else {
                    crate::pathfinding::turn_towards(&mut e.state.yaw, threat.pos - p);
                }
            }
            State::Fleeing {
                threat,
                remaining,
                repath,
            } => {
                threat.refresh(player, actors);
                if let Some(other) =
                    nearby.filter(|t| p.distance_squared(t.pos) < p.distance_squared(threat.pos))
                {
                    *threat = other;
                }
                if p.distance_squared(threat.pos) > 100. {
                    *remaining -= 1;
                    if *remaining == 0 {
                        self.state = State::Roaming;
                        self.transitions.clear();
                        return None;
                    }
                } else {
                    *remaining = 200;
                }
                if *repath == 0 {
                    *repath = 30;
                    let dx = p.x + f64::from(e.rng.next_int_bounded(8)) - 4. - threat.pos.x;
                    let dz = p.z + f64::from(e.rng.next_int_bounded(8)) - 4. - threat.pos.z;
                    // JOML normalizes a zero vector to NaN, which TilePos floors to (0,0,0).
                    let goal = if dx == 0. && dz == 0. {
                        DVec3::ZERO
                    } else {
                        p + DVec3::new(dx, 0., dz).normalize() * 10.
                    };
                    e.set_path(world, goal.floor() + 0.5, 16, Deer);
                } else {
                    *repath -= 1;
                }
                if e.grounded && self.walking && e.velocity.y <= 0. {
                    e.velocity.y = 0.35;
                    let f = e.state.yaw * 0.01745329;
                    e.velocity.x -= f64::from(crate::math::trig(f, false) * 0.25);
                    e.velocity.z += f64::from(crate::math::trig(f, true) * 0.25);
                }
            }
        }
        None
    }
}

pub(super) fn tick(
    e: &mut Animal,
    world: &World,
    player: &crate::Player,
    actors: &Actors,
    herd: &mut BTreeMap<u64, DeerBrain>,
    sky: u8,
) {
    let id = e.state.id;
    let p = e.state.position;
    let brain = herd.entry(id).or_default();
    brain.navigate(e, world, player, sky);
    if let Some(action) = brain.decide(e, world, player, actors) {
        brain.transitions.clear();
        brain.state = match action {
            Reaction::Flee(threat) => State::Fleeing {
                threat,
                remaining: 200,
                repath: 30,
            },
            Reaction::Spook(threat, initial) => {
                e.ground_path.clear();
                State::Spooked { threat, initial }
            }
        };
        let area = range(p);
        for &(other, k, b) in actors {
            if other == id || k != Deer || !area.intersects(&b) {
                continue;
            }
            let neighbor = herd.entry(other).or_default();
            if neighbor.transitions.is_empty()
                && matches!(
                    (&neighbor.state, action),
                    (State::Fleeing { .. }, Reaction::Flee(_))
                        | (State::Spooked { .. }, Reaction::Spook(..))
                )
            {
                continue;
            }
            let (bound, next) = match action {
                Reaction::Flee(_) => (5, action),
                Reaction::Spook(t, _) => {
                    (10, Reaction::Spook(t, t.pos.distance_squared(center(&b))))
                }
            };
            neighbor
                .transitions
                .push((e.rng.next_int_bounded(bound), next));
        }
    }
    // Mob.tick uses the AI's yRot directly. Suppress advance's generic
    // nearby-player gaze, which would turn a fleeing deer back to the player.
    e.state.head_yaw = e.state.yaw;
    e.advance(
        world,
        DVec3::splat(f64::INFINITY),
        e.ext_bounds(),
        true,
        false,
    );
    herd.get_mut(&id).unwrap().walking = p.x != e.state.position.x || p.z != e.state.position.z;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mob.baseTick rolls the living sound before the deer's AI.
    fn step(entities: &mut Entities, world: &mut World, player: &mut crate::Player) {
        entities.extra[0].living_call(Deer, &mut Vec::new());
        entities.tick_extra(world, player, &Default::default(), false);
    }

    #[test]
    fn deer_threat_detection_and_flee_paths() {
        {
            let p = DVec3::ZERO;
            let wolf = |id, x| {
                let e = Entity::new(id, WorldEntityKind::Mob(Wolf), DVec3::X * x, DVec3::ZERO);
                (id, Wolf, e.ext_bounds())
            };
            let actors = [wolf(1, 5.), wolf(2, 3.)];
            let mut player = crate::Player::new(DVec3::X * 10.);
            assert_eq!(Threat::nearby(p, &player, &actors).unwrap().wolf, Some(2));
            player.position.x = 7.;
            assert!(matches!(
                Threat::nearby(p, &player, &actors).unwrap().reaction(p),
                Some(Reaction::Spook(Threat { wolf: None, .. }, _))
            ));
            player.set_creative(true);
            assert!(Threat::nearby(p, &player, &actors).is_none());
            player.set_creative(false);
            player.crouched = true;
            player.position.x = 3.;
            assert!(matches!(
                Threat::player(&player).reaction(p),
                Some(Reaction::Spook(..))
            ));
            player.position.x = 2.99;
            assert!(matches!(
                Threat::player(&player).reaction(p),
                Some(Reaction::Flee(_))
            ));
        }
        {
            let mut world = World::new(112, crate::WorldType::Flat);
            world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
            let p = DVec3::new(4.5, 7., 8.5);
            let mut entities = Entities::default();
            let mut deer = Entity::new(1, WorldEntityKind::Mob(Deer), p, DVec3::ZERO);
            deer.rng = JavaRandom::new(0);
            entities.extra.push(deer);
            let mut player = crate::Player::new(p + DVec3::X * 8.);
            for yaw in [0., -30.] {
                step(&mut entities, &mut world, &mut player);
                assert!(matches!(entities.deer[&1].state, State::Spooked { .. }));
                assert_eq!(entities.extra[0].state.head_yaw, yaw);
            }
            player.position.x -= 0.25;
            step(&mut entities, &mut world, &mut player);
            assert!(matches!(entities.deer[&1].state, State::Fleeing { .. }));
        }
        {
            // MobDeer.tick, seed 0, player or wolf two blocks east on a flat grass plane.
            let mut world = World::new(112, crate::WorldType::Flat);
            for x in -1..=0 {
                for z in 0..=1 {
                    world.ensure_chunk(ChunkPos { x, z }).unwrap();
                }
            }
            let p = DVec3::new(4.5, 7., 8.5);
            for wolf in [false, true] {
                let mut entities = Entities::default();
                let mut deer = Entity::new(1, WorldEntityKind::Mob(Deer), p, DVec3::ZERO);
                deer.rng = JavaRandom::new(0);
                entities.extra.push(deer);
                let mut player = crate::Player::new(p + DVec3::X * 2.);
                if wolf {
                    let mut stationary =
                        Entity::new(2, WorldEntityKind::Mob(Wolf), player.position, DVec3::ZERO);
                    stationary.original.insert("noAI".into(), Tag::Byte(1));
                    entities.extra.push(stationary);
                    player.position.x += 20.;
                }
                for tick in 1..=34 {
                    step(&mut entities, &mut world, &mut player);
                    let deer = &entities.extra[0];
                    assert!(matches!(entities.deer[&1].state, State::Fleeing { .. }));
                    assert_eq!(deer.ground_path.is_empty(), tick < 32);
                    if tick == 33 {
                        assert_eq!(deer.state.head_yaw, if wolf { 78.69006 } else { -60. });
                    }
                    let expected = match tick {
                        33 if wolf => DVec3::new(4.401942081749439, 7., 8.519612459465861),
                        34 if wolf => DVec3::new(4.005199779267095, 7.35, 8.598964461463996),
                        33 => DVec3::new(4.5865993574261665, 7., 8.549997240304947),
                        34 => DVec3::new(4.8088729307885, 7.35, 8.88039345414621),
                        _ => p,
                    };
                    assert!(
                        deer.state.position.distance(expected) < 1e-6,
                        "wolf={wolf} tick {tick}: {:?}",
                        deer.state.position
                    );
                }
            }
        }
    }
}
