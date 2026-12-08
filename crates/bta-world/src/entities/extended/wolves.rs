//! Wolf taming, sitting, following, and combat assist behaviors.

use super::*;

fn wolf_alert_range(pos: DVec3) -> Aabb {
    Aabb {
        min_x: pos.x - 16.,
        max_x: pos.x + 17.,
        min_y: pos.y - 4.,
        max_y: pos.y + 5.,
        min_z: pos.z - 16.,
        max_z: pos.z + 17.,
    }
}

pub(crate) fn local_owner(world: &World) -> Option<u128> {
    let id = world.storage.as_ref()?.level.last_player_uuid.as_ref()?;
    u128::from_str_radix(&id.replace('-', ""), 16).ok()
}
pub(crate) fn tamed_wolf(data: &Compound) -> bool {
    data.contains_key("OwnerUUID_msb") && data.contains_key("OwnerUUID_lsb")
        || data.get("BtaRustTamed") == Some(&Tag::Byte(1))
}
pub(crate) fn owned_wolf(data: &Compound, owner: Option<u128>) -> bool {
    match (data.get("OwnerUUID_msb"), data.get("OwnerUUID_lsb")) {
        (Some(Tag::Long(high)), Some(Tag::Long(low))) => {
            owner == Some((u128::from(*high as u64) << 64) | u128::from(*low as u64))
        }
        _ => data.get("BtaRustTamed") == Some(&Tag::Byte(1)),
    }
}
impl Entities {
    pub(crate) fn anger_wolves(&mut self, struck: u64) {
        let Some(wolf) = self.extra.iter_mut().find(|e| e.state.id == struck) else {
            return;
        };
        wolf.original.insert("Sitting".into(), Tag::Byte(0));
        if tamed_wolf(&wolf.original) || wolf.original.get("Angry") == Some(&Tag::Byte(1)) {
            return;
        }
        let nearby = wolf_alert_range(wolf.state.position);
        for wolf in &mut self.extra {
            if wolf.state.kind == WorldEntityKind::Mob(MobSpecies::Wolf)
                && !tamed_wolf(&wolf.original)
                && wolf.target.is_none()
                && wolf.ext_bounds().intersects(&nearby)
            {
                wolf.original.insert("Angry".into(), Tag::Byte(1));
            }
        }
    }
    pub(crate) fn alert_wolves(
        &mut self,
        world: &World,
        pos: DVec3,
        target: u64,
        species: MobSpecies,
        attacking: bool,
    ) {
        if matches!(species, MobSpecies::Creeper | MobSpecies::Ghast) {
            return;
        }
        let owner = local_owner(world);
        if species == MobSpecies::Wolf
            && self
                .extra
                .iter()
                .any(|e| e.state.id == target && owned_wolf(&e.original, owner))
        {
            return;
        }
        let range = wolf_alert_range(pos);
        for wolf in &mut self.extra {
            if wolf.state.kind == WorldEntityKind::Mob(MobSpecies::Wolf)
                && wolf.target.is_none()
                && owned_wolf(&wolf.original, owner)
                && wolf.ext_bounds().intersects(&range)
                && !(attacking && wolf.original.get("Sitting") == Some(&Tag::Byte(1)))
            {
                wolf.target = Some(target);
            }
        }
    }
}
impl Entity<WorldEntityKind> {
    fn approach(&mut self, world: &World, dest: DVec3, following: bool) {
        let from = BlockPos::from_coords(self.state.position.to_array());
        let to = BlockPos::from_coords(dest.to_array());
        let distance = self.state.position.distance_squared(dest);
        if distance <= 16. * 16.
            && let Some(next) = crate::pathfinding::ground_path(world, from, to, 16).first()
        {
            let delta = DVec3::new(f64::from(next.x) + 0.5, 0., f64::from(next.z) + 0.5)
                - self.state.position * DVec3::new(1., 0., 1.);
            let dir = delta.normalize_or_zero() * 0.1;
            self.velocity.x = dir.x;
            self.velocity.z = dir.z;
            if next.y > from.y {
                self.velocity.y = 0.42;
            }
        } else if following && distance > 12. * 12. {
            // BTA checks the outside ring of a 5x5 square around the owner's feet.
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    let p = BlockPos {
                        x: to.x + dx,
                        y: to.y,
                        z: to.z + dz,
                    };
                    if (dx.abs() == 2 || dz.abs() == 2)
                        && world.contains(p)
                        && world
                            .blocks
                            .is_opaque(world.block(p.offset(crate::Direction::Down)))
                        && !world.blocks.is_collidable(world.block(p))
                        && !world
                            .blocks
                            .is_collidable(world.block(p.offset(crate::Direction::Up)))
                    {
                        self.state.position =
                            DVec3::new(p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5);
                        return;
                    }
                }
            }
        }
    }
}
pub(super) fn tick_wolf(
    e: &mut Entity<WorldEntityKind>,
    world: &World,
    player: &mut crate::Player,
    targets: &[(u64, MobSpecies, Aabb)],
    effects: &mut TickEffects,
    owner_uuid: Option<u128>,
) {
    let p = e.state.position;
    let sitting = e.original.get("Sitting") == Some(&Tag::Byte(1));
    if sitting {
        e.target = None;
    }
    let target = e
        .target
        .and_then(|id| targets.iter().find(|(i, _, _)| *i == id));
    if target.is_none() {
        e.target = None;
    }
    let angry = e.original.get("Angry") == Some(&Tag::Byte(1));
    let dest = target
        .map(|(_, _, bounds)| {
            DVec3::new(
                (bounds.min_x + bounds.max_x) * 0.5,
                bounds.min_y,
                (bounds.min_z + bounds.max_z) * 0.5,
            )
        })
        .unwrap_or(player.position);
    let delta = dest - p;
    let following = target.is_none() && !angry && owned_wolf(&e.original, owner_uuid);
    if !sitting
        && e.grounded
        && (target.is_some() || angry || following)
        && delta.length_squared() > if following { 25. } else { 1. }
    {
        e.approach(world, dest, following);
    }
    e.wander = e.wander.saturating_sub(1);
    if delta.length_squared() < 1.5 * 1.5 && e.wander == 0 {
        if let Some(&(id, species, _)) = target {
            effects
                .hits
                .push((id, species, 4, delta.normalize_or_zero() * 0.2, false));
            e.wander = 20;
        } else if angry {
            let before = player.health;
            player.damage(2);
            if player.health < before {
                effects.attackers.push((e.state.id, MobSpecies::Wolf));
            }
            e.wander = 20;
        }
    }
    e.advance(world, player.position, e.ext_bounds(), true);
}
