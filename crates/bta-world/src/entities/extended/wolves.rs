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

/// `MobWolf.ARMOR_MATERIALS`: wolf body armor IDs and their player armor material.
pub(crate) fn wolf_armor_material(id: u16) -> Option<crate::inventory::ArmorPiece> {
    // Leather, chainmail, iron, diamond, gold, steel: the chestplate of each material.
    let chest = match id {
        16556 => 16427,
        16557 => 16431,
        16558 => 16435,
        16559 => 16439,
        16560 => 16443,
        16561 => 16490,
        _ => return None,
    };
    let mut piece = crate::inventory::armor_properties(chest)?;
    // WolfArmorShape.BODY: protection value 10 and durability modifier 1.
    piece.weight = 10. / 20.;
    let material_durability = match id {
        16556 => 180,
        16557 => 240,
        16558 => 200,
        16559 => 800,
        16560 => 120,
        _ => 1200,
    };
    piece.durability = material_durability;
    Some(piece)
}

/// `MobWolf.readAdditionalSaveData`: armor saved as a material name, or as a
/// player chestplate, becomes the new body armor of that material (SAVE-43).
pub(super) fn migrate_armor(data: &mut Compound) {
    let armor = match data.get("Armor") {
        Some(Tag::String(name)) => {
            let material = ["cloth", "chain", "iron", "diamond", "gold", "steel"]
                .iter()
                .position(|m| format!("minecraft:{m}").eq_ignore_ascii_case(name));
            // Java fails on an unknown name; the wolf loads without armor here.
            material.map(|i| ItemStack::new(16556 + i as u16, 1))
        }
        Some(tag @ Tag::Compound(_)) => match save_state::stack(tag).map(|s| s.id) {
            Some(chest) => match [16427, 16431, 16435, 16439, 16443, 16490]
                .iter()
                .position(|&id| id == chest)
            {
                Some(i) => Some(ItemStack::new(16556 + i as u16, 1)),
                None => return,
            },
            None => return,
        },
        _ => return,
    };
    match armor {
        Some(stack) => {
            let tag = Tag::Compound(save_state::write_stack(stack));
            data.insert("Armor".into(), tag);
        }
        None => {
            data.remove("Armor");
        }
    }
}

/// `MobWolf.damageEntity`: body armor reduction, the rounding roll and armor wear.
pub(in crate::entities) fn wolf_armor_damage<K>(
    e: &mut Entity<K>,
    damage: i32,
    kind: Option<crate::entities::DamageType>,
) -> i32 {
    let armor = e.original.get("Armor").and_then(save_state::stack);
    let piece = armor.and_then(|s| wolf_armor_material(s.id));
    let mut protection = 1.0f32;
    if let Some(i) = kind.and_then(DamageType::resist_index)
        && let Some(piece) = &piece
    {
        protection -= piece.resist[i] * piece.weight;
    }
    let protection = protection.max(0.01);
    let d = f64::from(damage as f32 * protection);
    let reduced = if f64::from(e.rng.next_float()) > 0.5 {
        d.floor()
    } else {
        d.ceil()
    } as i32;
    let prevented = damage - reduced;
    if kind.is_some_and(|k| k.damages_armor())
        && let (Some(mut stack), Some(piece)) = (armor, piece.as_ref())
    {
        stack.meta = stack
            .meta
            .saturating_add(((f64::from(prevented) / 4.).ceil()) as i16);
        if stack.meta > piece.durability {
            e.original.remove("Armor");
        } else {
            let tag = save_state::write_stack(stack);
            e.original.insert("Armor".into(), Tag::Compound(tag));
        }
    }
    reduced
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
    /// `EntityLightning.tick` at life 2 calls `MobWolf.whine` on every wolf:
    /// the ambient countdown restarts and the whine plays at the wolf's feet.
    pub(crate) fn whine_wolves(&mut self) {
        for wolf in &mut self.extra {
            if wolf.state.kind != WorldEntityKind::Mob(MobSpecies::Wolf) {
                continue;
            }
            wolf.living_sound_time =
                -super::super::combat::ambient_sound_interval(MobSpecies::Wolf);
            let pitch = (wolf.rng.next_float() - wolf.rng.next_float()) * 0.2 + 1.;
            self.sounds.push(EntitySound {
                key: "mob.wolf.whine",
                position: wolf.state.position,
                volume: 0.4,
                pitch,
            });
        }
    }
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
    fn set_wolf_path(&mut self, world: &World, to: BlockPos, range: u16) {
        let from = BlockPos::from_coords(self.state.position.to_array());
        self.wolf_path = crate::pathfinding::ground_path(world, from, to, range).into();
    }

    fn roam(&mut self, world: &World, sky_darkness: u8) {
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
        self.set_wolf_path(world, best, 10);
    }

    fn step_wolf_path(&mut self) {
        let width = f64::from(MobSpecies::Wolf.properties().width);
        while let Some(next) = self.wolf_path.front() {
            let delta = DVec3::new(
                f64::from(next.x) + 0.5 - self.state.position.x,
                0.,
                f64::from(next.z) + 0.5 - self.state.position.z,
            );
            if delta.length_squared() < (width * 2.).powi(2) {
                self.wolf_path.pop_front();
                continue;
            }
            let direction = delta.normalize_or_zero() * 0.1;
            self.velocity.x = direction.x;
            self.velocity.z = direction.z;
            if self.grounded && f64::from(next.y) > (self.state.position.y + 0.5).floor() {
                self.velocity.y = 0.42;
            }
            break;
        }
    }

    fn follow_owner(&mut self, world: &World, position: DVec3, distance: f32) {
        let to = BlockPos::from_coords(position.to_array());
        if distance < 17. {
            self.set_wolf_path(world, to, 16);
        }
        if !self.wolf_path.is_empty() || distance <= 12. {
            return;
        }
        let normal_cube =
            |p| world.blocks.is_opaque(world.block(p)) && world.blocks.is_solid(world.block(p));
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
                    && normal_cube(p.offset(crate::Direction::Down))
                    && !normal_cube(p)
                    && !normal_cube(p.offset(crate::Direction::Up))
                {
                    self.state.position =
                        DVec3::new(f64::from(p.x) + 0.5, f64::from(p.y), f64::from(p.z) + 0.5);
                    return;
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
    sky_darkness: u8,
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
    let pursuing = target.is_some() || (angry && !player.dead && delta.length_squared() < 256.);
    let is_owner = owned_wolf(&e.original, owner_uuid);
    if !sitting {
        if pursuing && (e.wolf_path.is_empty() || e.rng.next_int_bounded(20) == 0) {
            e.set_wolf_path(world, BlockPos::from_coords(dest.to_array()), 16);
        } else if (e.wolf_path.is_empty() && e.rng.next_int_bounded(80) == 0)
            || e.rng.next_int_bounded(80) == 0
        {
            // MobPathfinder gets a second roll if the first fails with no active path.
            e.roam(world, sky_darkness);
        }
        if !e.wolf_path.is_empty() && e.rng.next_int_bounded(100) == 0 {
            e.wolf_path.clear();
        }
        e.step_wolf_path();
        let distance = p.distance(player.position) as f32;
        if e.wolf_path.is_empty() && is_owner && distance > 5. {
            e.follow_owner(world, player.position, distance);
        }
    }
    e.wander = e.wander.saturating_sub(1);
    if !sitting && delta.length_squared() < 1.5 * 1.5 && e.wander == 0 {
        if let Some(&(id, species, _)) = target {
            effects.hits.push(HitEffect {
                id,
                species,
                hurt: Hurt {
                    damage: 4,
                    kind: Some(DamageType::Combat),
                    attacker: Attacker::Mob(MobSpecies::Wolf),
                    push: delta.normalize_or_zero() * 0.2,
                },
                sound: None,
            });
            e.wander = 20;
        } else if pursuing && !is_owner {
            let before = player.health;
            player.damage_from(2, Some(MobSpecies::Wolf.key()));
            if player.health < before {
                effects.attackers.push((e.state.id, MobSpecies::Wolf));
            }
            e.wander = 20;
        }
    }
    let feet = BlockPos::from_coords(e.state.position.to_array());
    if matches!(
        world.block(feet),
        crate::ids::FLUID_WATER_STILL | crate::ids::FLUID_WATER_FLOWING
    ) {
        e.original.insert("Sitting".into(), Tag::Byte(0));
    }
    e.advance(world, player.position, e.ext_bounds(), true, false);
}
