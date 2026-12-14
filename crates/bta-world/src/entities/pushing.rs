//! Mob.onLivingUpdate pushes neighbours after movement. A later mob in
//! the same pass must see that impulse before it moves.
use super::*;
use rustc_hash::FxHashMap;

struct Body {
    id: u64,
    mount: Option<u64>,
    bounds: Aabb,
    position: DVec3,
}

#[derive(Default)]
pub(super) struct PushPass {
    bodies: Vec<Body>,
    pending: FxHashMap<u64, DVec3>,
}

pub(super) fn impulse(a: Aabb, b: Aabb, delta: DVec3) -> DVec3 {
    if a.min_y >= b.max_y - 0.25
        || b.min_y >= a.max_y - 0.25
        || a.min_x - 0.2 >= b.max_x
        || a.max_x + 0.2 <= b.min_x
        || a.min_z - 0.2 >= b.max_z
        || a.max_z + 0.2 <= b.min_z
    {
        return DVec3::ZERO;
    }
    let horizontal = delta.with_y(0.);
    let squared = horizontal.length_squared();
    if squared < 1e-4 {
        return DVec3::ZERO;
    }
    // MathHelper.sqrt rounds to float before Entity.push normalizes.
    let distance = f64::from(squared.sqrt() as f32);
    horizontal / distance * (1. / distance).min(1.) * 0.05
}

impl<K> Entity<K> {
    pub(super) fn push_player(&mut self, player: &mut crate::Player, bounds: Aabb) {
        if !player.dead && player.gamemode.can_interact() {
            let push = impulse(
                bounds,
                player.bounds(),
                player.position - self.state.position,
            );
            self.velocity -= push;
            player.velocity += push;
        }
    }
}

impl PushPass {
    pub(super) fn new(mobs: &Entities) -> Self {
        let mut pass = Self::default();
        let mut add = |id, position, bounds, mount| {
            pass.bodies.push(Body {
                id,
                position,
                mount,
                bounds,
            })
        };
        for e in &mobs.list {
            if matches!(e.state.kind, EntityKind::Passive(_)) && !e.dying() {
                add(
                    e.state.id,
                    e.state.position,
                    e.bounds(),
                    e.jockey.map(|r| r.mount),
                );
            }
        }
        for e in &mobs.hostiles {
            if !e.dying() {
                add(
                    e.state.id,
                    e.state.position,
                    e.bounds(),
                    e.jockey.map(|r| r.mount),
                );
            }
        }
        for e in &mobs.extra {
            if let WorldEntityKind::Mob(k) = e.state.kind
                && !matches!(k, MobSpecies::Butterfly | MobSpecies::FireflyCluster)
                && !e.dying()
            {
                add(e.state.id, e.state.position, e.ext_bounds(), None);
            }
        }
        pass
    }

    pub(super) fn receive<K>(&mut self, e: &mut Entity<K>) {
        if let Some(push) = self.pending.remove(&e.state.id) {
            e.velocity += push;
        }
    }

    pub(super) fn moved<K>(&mut self, e: &mut Entity<K>, bounds: Aabb) {
        for other in &mut self.bodies {
            if other.id == e.state.id {
                other.bounds = bounds;
                other.position = e.state.position;
                continue;
            }
            if other.mount == Some(e.state.id) || e.jockey.is_some_and(|r| r.mount == other.id) {
                continue;
            }
            let push = impulse(bounds, other.bounds, other.position - e.state.position);
            if push != DVec3::ZERO {
                e.velocity -= push;
                *self.pending.entry(other.id).or_default() += push;
            }
        }
    }

    pub(super) fn finish(mut self, mobs: &mut Entities) {
        if self.pending.is_empty() {
            return;
        }
        for e in &mut mobs.list {
            self.receive(e);
        }
        for e in &mut mobs.hostiles {
            self.receive(e);
        }
        for e in &mut mobs.extra {
            self.receive(e);
        }
    }
}

#[test]
fn cow_push_precedes_second_cows_movement() {
    let mut mobs = Entities::default();
    for x in [8.5, 9.] {
        mobs.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Cow),
            DVec3::new(x, 40., 8.5),
            DVec3::ZERO,
        );
    }
    let mut pass = PushPass::new(&mobs);
    let [a, b] = mobs.list.as_mut_slice() else {
        unreachable!()
    };
    let body = a.bounds();
    pass.moved(a, body);
    pass.receive(b);
    assert_eq!(a.velocity, DVec3::NEG_X * 0.05);
    assert_eq!(b.velocity, DVec3::X * 0.05);
    b.state.position.x += b.velocity.x;
    let body = b.bounds();
    pass.moved(b, body);
    pass.finish(&mut mobs);
    assert!(mobs.list[0].velocity.x < -0.09);
    assert_eq!(mobs.list[0].velocity, -mobs.list[1].velocity);
}
