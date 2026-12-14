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
    pub(super) fn update_interest(&mut self, held: Option<u16>) {
        let interested = self.wander > 0
            && self.ground_path.is_empty()
            && self.original.get("Angry") != Some(&Tag::Byte(1))
            && if tamed_wolf(&self.original) {
                matches!(held, Some(16447 | 16448 | 16550 | 16551))
            } else {
                held == Some(16480)
            };
        let old = self.wolf_interest[1];
        self.wolf_interest = [old, old + (f32::from(interested) - old) * 0.4];
        if interested {
            // idle_look decrements before testing expiry (Java post-decrements).
            self.wander = 11;
        }
    }
    fn follow_owner(&mut self, world: &World, position: DVec3, distance: f32) {
        let to = BlockPos::from_coords(position.to_array());
        if distance < 17. {
            self.set_path(world, position, 16, MobSpecies::Wolf);
        }
        if !self.ground_path.is_empty() || distance <= 12. {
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

#[allow(clippy::too_many_arguments)]
pub(super) fn tick_wolf(
    e: &mut Entity<WorldEntityKind>,
    world: &World,
    player: &mut crate::Player,
    targets: &[(u64, MobSpecies, Aabb)],
    effects: &mut TickEffects,
    owner_uuid: Option<u128>,
    sky_darkness: u8,
    drops: &mut [Entity],
    world_rng: &mut JavaRandom,
) {
    let p = e.state.position;
    let sitting = e.original.get("Sitting") == Some(&Tag::Byte(1));
    if sitting {
        e.target = None;
    }
    let target = e
        .target
        .and_then(|id| targets.iter().find(|(i, _, _)| *i == id));
    let item = e.target.and_then(|id| {
        drops
            .iter()
            .find(|d| d.state.id == id && retrievable(world, d))
    });
    if target.is_none() && item.is_none() {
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
        .or_else(|| item.map(|d| d.state.position.with_y(d.bounds().min_y)))
        .unwrap_or(player.position);
    let delta = dest - p;
    let pursuing = item.is_some()
        || target.is_some()
        || (angry && !player.dead && delta.length_squared() < 256.);
    let is_owner = owned_wolf(&e.original, owner_uuid);
    if !sitting {
        if pursuing && (e.ground_path.is_empty() || e.rng.next_int_bounded(20) == 0) {
            e.set_path(world, dest, 16, MobSpecies::Wolf);
        } else if (e.ground_path.is_empty() && e.rng.next_int_bounded(80) == 0)
            || e.rng.next_int_bounded(80) == 0
        {
            // MobPathfinder gets a second roll if the first fails with no active path.
            e.roam(world, sky_darkness, MobSpecies::Wolf);
        }
        if !e.ground_path.is_empty() && e.rng.next_int_bounded(100) == 0 {
            e.ground_path.clear();
        }
        if e.ground_path.is_empty() {
            e.idle_look(MobSpecies::Wolf, player);
        } else {
            e.follow_path(
                world,
                MobSpecies::Wolf,
                1.1,
                pursuing.then(|| {
                    if let Some((_, _, bounds)) = target {
                        dest.with_y(bounds.min_y + (bounds.max_y - bounds.min_y) * 0.85)
                    } else if let Some(drop) = item {
                        let bounds = drop.bounds();
                        dest.with_y((bounds.min_y + bounds.max_y) * 0.5)
                    } else {
                        player.eye()
                    }
                }),
                false,
            );
        }
        let distance = p.distance(player.position) as f32;
        if e.ground_path.is_empty() && is_owner && distance > 5. {
            e.follow_owner(world, player.position, distance);
        }
    } else {
        e.idle_look(MobSpecies::Wolf, player);
    }
    if !pursuing {
        choose_target(e, world, targets, drops, world_rng);
    }
    e.wolf_attack = e.wolf_attack.saturating_sub(1);
    if !sitting && item.is_none() && delta.length_squared() < 1.5 * 1.5 && e.wolf_attack == 0 {
        if let Some(&(id, species, _)) = target {
            effects.hits.push(HitEffect {
                golden: None,
                flaming: false,
                id,
                species,
                hurt: Hurt {
                    damage: if tamed_wolf(&e.original) { 4 } else { 2 },
                    kind: Some(DamageType::Combat),
                    attacker: Attacker::Mob(MobSpecies::Wolf),
                    push: delta.normalize_or_zero() * 0.2,
                },
                sound: None,
            });
            e.wolf_attack = 20;
        } else if pursuing && !is_owner {
            let before = player.health;
            let by = Assailant::mob(MobSpecies::Wolf, e.state.position);
            player.hurt(world.difficulty, 2, DamageType::Combat, Some(by));
            if player.health < before {
                effects.attackers.push((e.state.id, MobSpecies::Wolf));
            }
            e.wolf_attack = 20;
        }
    }
    let feet = BlockPos::from_coords(e.state.position.to_array());
    if matches!(
        world.block(feet),
        crate::ids::FLUID_WATER_STILL | crate::ids::FLUID_WATER_FLOWING
    ) {
        e.original.insert("Sitting".into(), Tag::Byte(0));
    }
    e.advance(world, e.ext_bounds(), true, false);
    collect_stack(e, drops);
}

fn retrievable(world: &World, drop: &Entity) -> bool {
    use crate::player::liquid;
    if !matches!(drop.state.kind,EntityKind::Dropped(stack) if stack.count>0) || !drop.grounded {
        return false;
    }
    let b = drop.bounds();
    !liquid::water_contact(world, b, false).0
        && !liquid::damaging_liquids(world, b).0
        && !crate::player::head_in_wall(world, drop.state.position, 0.25)
}

fn choose_target(
    wolf: &mut Entity<WorldEntityKind>,
    world: &World,
    actors: &[(u64, MobSpecies, Aabb)],
    drops: &[Entity],
    rng: &mut JavaRandom,
) {
    let area = wolf_alert_range(wolf.state.position);
    if wolf.ground_path.is_empty() && !tamed_wolf(&wolf.original) && rng.next_int_bounded(50) == 0 {
        let prey: Vec<_> = actors
            .iter()
            .filter(|(_, kind, b)| {
                matches!(kind, MobSpecies::Sheep | MobSpecies::Deer) && area.intersects(b)
            })
            .collect();
        if !prey.is_empty() {
            wolf.target = Some(prey[rng.next_int_bounded(prey.len() as i32) as usize].0);
            return;
        }
    }
    if wolf
        .original
        .get("HeldItem")
        .and_then(save_state::stack)
        .is_some_and(|s| s.id > 0)
    {
        return;
    }
    let nearby: Vec<_> = drops
        .iter()
        .filter(|d| {
            matches!(d.state.kind,EntityKind::Dropped(s) if s.count>0)
                && area.intersects(&d.bounds())
        })
        .collect();
    let mut tried = vec![false; nearby.len()];
    let mut left = nearby.len();
    while left > 0 {
        let i = rng.next_int_bounded(nearby.len() as i32) as usize;
        if tried[i] {
            continue;
        }
        let drop = nearby[i];
        if retrievable(world, drop) {
            wolf.target = Some(drop.state.id);
            return;
        }
        tried[i] = true;
        left -= 1;
    }
}

fn collect_stack(wolf: &mut Entity<WorldEntityKind>, drops: &mut [Entity]) {
    if wolf
        .original
        .get("HeldItem")
        .and_then(save_state::stack)
        .is_some()
    {
        return;
    }
    let body = wolf.ext_bounds();
    for drop in drops {
        if let EntityKind::Dropped(stack) = drop.state.kind
            && stack.count > 0
            && drop.pickup_delay == 0
            && body.intersects(&drop.bounds())
        {
            wolf.original.insert(
                "HeldItem".into(),
                Tag::Compound(save_state::write_stack(stack)),
            );
            drop.remove_drop();
            break;
        }
    }
}

#[test]
fn hunting_and_stack_retrieval_match_wolf_tick() {
    let mut world = World::new(112, crate::WorldType::Empty);
    world.ensure_chunk(crate::ChunkPos { x: 0, z: 0 }).unwrap();
    let p = DVec3::new(5.5, 21., 8.5);
    for kind in [MobSpecies::Sheep, MobSpecies::Deer, MobSpecies::Cow] {
        let mut wolf = Entity::new(1, WorldEntityKind::Mob(MobSpecies::Wolf), p, DVec3::ZERO);
        let actor = Entity::new(
            2,
            WorldEntityKind::Mob(kind),
            DVec3::new(10., 21., 8.5),
            DVec3::ZERO,
        );
        choose_target(
            &mut wolf,
            &world,
            &[(2, kind, actor.ext_bounds())],
            &[],
            &mut JavaRandom::new(18),
        );
        assert_eq!(wolf.target, (kind != MobSpecies::Cow).then_some(2));
    }
    for (near, grounded, delay, occupied, expected) in [
        (false, true, 0, false, 0),
        (false, false, 0, false, 0),
        (true, true, 0, false, 13),
        (true, true, 2, false, 0),
        (true, true, 0, true, 2),
    ] {
        let mut wolf = Entity::new(1, WorldEntityKind::Mob(MobSpecies::Wolf), p, DVec3::ZERO);
        if occupied {
            wolf.original.insert(
                "HeldItem".into(),
                Tag::Compound(save_state::write_stack(ItemStack::new(1, 2))),
            );
        }
        let mut drops = [Entity::new(
            2,
            EntityKind::Dropped(ItemStack::new(1, 13)),
            DVec3::new(if near { 5.5 } else { 10. }, 21.25, 8.5),
            DVec3::ZERO,
        )];
        drops[0].grounded = grounded;
        drops[0].pickup_delay = delay;
        choose_target(&mut wolf, &world, &[], &drops, &mut JavaRandom::new(18));
        assert_eq!(wolf.target, (grounded && !occupied).then_some(2));
        collect_stack(&mut wolf, &mut drops);
        assert_eq!(
            wolf.original
                .get("HeldItem")
                .and_then(save_state::stack)
                .map_or(0, |s| s.count),
            expected
        );
        assert!(
            matches!(drops[0].state.kind,EntityKind::Dropped(stack) if stack.count==if expected==13{0}else{13})
        );
    }
}
