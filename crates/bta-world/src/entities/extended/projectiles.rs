//! Arrow, snowball, egg, fireball, pebble, and cannonball projectile physics.

use super::*;

impl Entities {
    pub fn spawn_bouncy_cannonball(&mut self, pos: DVec3, velocity: DVec3) -> u64 {
        let id = self.spawn_extended(WorldEntityKind::Cannonball, pos, velocity);
        self.data_mut(id)
            .unwrap()
            .insert("BtaRustBounceFuse".into(), Tag::Byte(50));
        id
    }
    pub(crate) fn reel_bobber(&mut self, player: DVec3) -> bool {
        let Some(i) = self.extra.iter().position(|e| {
            e.state.kind == WorldEntityKind::FishingBobber
                && e.original.get("BtaRustOwner") == Some(&Tag::Long(0))
        }) else {
            return false;
        };
        let e = self.extra.remove(i);
        if matches!(e.original.get("Catchable"),Some(Tag::Short(n)) if *n>0) {
            let d = player - e.state.position;
            self.spawn(
                EntityKind::Dropped(ItemStack::new(crate::ids::FOOD_FISH_RAW, 1)),
                e.state.position,
                d * 0.1 + DVec3::Y * d.length().sqrt() * 0.08,
            );
        }
        true
    }
}
pub(super) fn tick_projectile(
    e: &mut Entity<WorldEntityKind>,
    world: &World,
    player: &mut crate::Player,
    targets: &[(u64, MobSpecies, Aabb)],
    effects: &mut TickEffects,
) -> bool {
    use WorldEntityKind::*;
    let kind = e.state.kind;
    let p = e.state.position;
    let arrow = matches!(kind, Arrow | FlamingArrow | GoldenArrow | PurpleArrow);
    if arrow && e.original.get("inGround") == Some(&Tag::Byte(1)) {
        return true;
    }
    let bouncy = kind == Cannonball && e.original.contains_key("BtaRustBounceFuse");
    if bouncy && let Some(Tag::Byte(fuse)) = e.original.get_mut("BtaRustBounceFuse") {
        if *fuse <= 0 {
            effects.blasts.push((p + DVec3::Y * 0.25, 1.5, false));
            return false;
        }
        *fuse -= 1;
    }
    let speed = e.velocity.length();
    let block = physics::raycast_block(world, p, e.velocity, speed);
    let reach = block.as_ref().map_or(speed, |h| h.distance);
    let dir = e.velocity.normalize_or_zero();
    let owner = match e.original.get("BtaRustOwner") {
        Some(Tag::Long(id)) => Some(*id as u64),
        _ => None,
    };
    let actor = targets
        .iter()
        .filter(|(id, _, _)| Some(*id) != owner || e.age >= 5)
        .filter_map(|(id, k, b)| Some((physics::ray_box(p, dir, *b, reach)?.0, *id, *k)))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let player_hit = (!player.creative && !player.dead && (owner != Some(0) || e.age >= 5))
        .then(|| physics::ray_box(p, dir, player.bounds(), reach))
        .flatten();
    e.age = e.age.saturating_add(1);
    let damage = match kind {
        Arrow => 5,
        FlamingArrow => 6,
        GoldenArrow | PurpleArrow => 2,
        Pebble => 1,
        _ => 0,
    };
    let struck = if player_hit.is_some_and(|(d, _)| actor.is_none_or(|(a, _, _)| d <= a)) {
        let before = player.health;
        player.damage(damage);
        if player.health < before
            && let Some(id) = owner
            && let Some((_, species, _)) = targets.iter().find(|(i, _, _)| *i == id)
        {
            effects.attackers.push((id, *species));
        }
        true
    } else if let Some((_, id, k)) = actor {
        effects
            .hits
            .push((id, k, damage, dir * 0.4, owner == Some(0)));
        true
    } else {
        false
    };
    if bouncy
        && !struck
        && let Some(hit) = block
    {
        let (x, y, z) = hit.face.normal();
        let normal = DVec3::new(x.into(), y.into(), z.into());
        let incident = e.velocity.dot(normal);
        e.state.position += dir * hit.distance + normal * 0.001;
        e.velocity = (e.velocity - normal * incident) * 0.6 - normal * incident * 0.4;
        if hit.face == crate::Direction::Up && incident.abs() < 0.25 {
            e.velocity = DVec3::ZERO;
        }
        return true;
    }
    if struck || block.is_some() {
        e.state.position += dir
            * actor
                .map(|a| a.0)
                .or_else(|| player_hit.map(|a| a.0))
                .unwrap_or(reach);
        if kind == Egg && e.rng.next_int_bounded(8) == 0 {
            let count = if e.rng.next_int_bounded(32) == 0 {
                4
            } else {
                1
            };
            effects
                .hatch
                .extend(std::iter::repeat_n(e.state.position, count));
        }
        if kind == Fireball || kind == Cannonball && (block.is_some() || bouncy) {
            effects.blasts.push((
                e.state.position + DVec3::Y * 0.5,
                1.5,
                kind == Fireball && owner != Some(0),
            ));
        }
        if !arrow || struck {
            return false;
        }
        e.original.insert("inGround".into(), Tag::Byte(1));
        e.velocity = DVec3::ZERO;
    } else {
        e.state.position += e.velocity;
        let pos = BlockPos::from_coords(e.state.position.to_array());
        let id = world.block(pos);
        let drag = if matches!(
            id,
            crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_WATER_STILL
        ) {
            0.8f32
        } else if matches!(kind, GoldenArrow | Fireball) {
            1.
        } else {
            0.99
        };
        e.velocity *= f64::from(drag);
        e.velocity.y -= f64::from(match kind {
            GoldenArrow => 0.02f32,
            Cannonball if bouncy => 0.06,
            Cannonball => 0.09,
            Fireball => 0.,
            _ => 0.03,
        });
    }
    e.state.position.y >= -64.
}
