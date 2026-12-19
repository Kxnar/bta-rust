//! NBT-driven appearances for extended world entities and the mounted camera offset.

use bta_core::nbt::{Compound, NbtTag as Tag};
use bta_render::{ArmorMaterial, EntityAppearance};
use bta_world::{
    Sim,
    entities::{EntityRenderState, MobSpecies, VehiclePose, WorldEntityKind, WorldEntityRef},
};
use glam::DVec3;

/// Item ids drawn for item-billboard projectiles.
pub(crate) const SNOWBALL: u16 = 16460;
pub(crate) const EGG: u16 = 16472;
pub(crate) const PEBBLE: u16 = 16514;
pub(crate) const FIREBALL: u16 = 16500;

fn byte(d: &Compound, k: &str) -> Option<i8> {
    match d.get(k)? {
        Tag::Byte(v) => Some(*v),
        Tag::Short(v) => Some(*v as i8),
        Tag::Int(v) => Some(*v as i8),
        _ => None,
    }
}

fn int(d: &Compound, k: &str) -> Option<i32> {
    match d.get(k)? {
        Tag::Byte(v) => Some(i32::from(*v)),
        Tag::Short(v) => Some(i32::from(*v)),
        Tag::Int(v) => Some(*v),
        _ => None,
    }
}

fn flag(d: &Compound, k: &str) -> bool {
    byte(d, k).is_some_and(|v| v != 0)
}

/// `art/<motive>.png` key for a painting's `Motive` (`"SkullAndRoses"` → `skull_and_roses`).
pub(crate) fn motive_key(motive: &str) -> String {
    let m = motive.strip_prefix("minecraft:").unwrap_or(motive);
    let mut out = String::with_capacity(m.len() + 4);
    for (i, c) in m.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Painting size in blocks (`ArtType` sizeX/sizeY / 16) for a texture suffix or key.
pub(crate) fn painting_size(key: &str) -> (u8, u8) {
    bta_world::art::by_key(key).blocks()
}

/// `MobWolf.isWolfTamed` as the renderer sees saved data (MODEL-15): the Java
/// `OwnerUUID` pair, the Rust-private flag or a legacy `Owner` name.
fn wolf_tamed(d: &Compound) -> bool {
    flag(d, "BtaRustTamed")
        || d.get("Owner").is_some()
        || (d.contains_key("OwnerUUID_msb") && d.contains_key("OwnerUUID_lsb"))
}

/// `MobRendererWolf` layer 1 material from saved `Armor`.
///
/// Matches `MobWolf.readAdditionalSaveData`: a current body-armor stack, a
/// legacy player chestplate, or a legacy `minecraft:<material>` string.
/// Item namespaces are the same ones [`super::effects::armor_material`] maps.
fn wolf_armor(d: &Compound) -> Option<ArmorMaterial> {
    match d.get("Armor")? {
        Tag::String(name) => Some(match name.to_ascii_lowercase().as_str() {
            "minecraft:cloth" => ArmorMaterial::Leather,
            "minecraft:chain" => ArmorMaterial::Chain,
            "minecraft:iron" => ArmorMaterial::Iron,
            "minecraft:gold" => ArmorMaterial::Gold,
            "minecraft:diamond" => ArmorMaterial::Diamond,
            "minecraft:steel" => ArmorMaterial::Steel,
            _ => return None,
        }),
        tag @ Tag::Compound(_) => {
            if tag.get_byte("Count").is_none_or(|count| count <= 0) {
                return None;
            }
            Some(match tag.get_short("id")? as u16 {
                16556 | 16427 => ArmorMaterial::Leather,
                16557 | 16431 => ArmorMaterial::Chain,
                16558 | 16435 => ArmorMaterial::Iron,
                16560 | 16443 => ArmorMaterial::Gold,
                16559 | 16439 => ArmorMaterial::Diamond,
                16561 | 16490 => ArmorMaterial::Steel,
                _ => return None,
            })
        }
        _ => None,
    }
}

/// `MobWolf.getTailRotation`.
fn wolf_tail(d: &Compound, health: i32) -> f32 {
    use std::f32::consts::PI;
    if flag(d, "Angry") {
        // MobWolf.getLimbPitch: 88 degrees.
        88_f32.to_radians()
    } else if wolf_tamed(d) {
        (0.55 - (20 - health) as f32 * 0.02) * PI
    } else {
        PI / 5.0
    }
}

/// MODEL-05: the block `EntityRendererMinecart` puts in a chest or furnace cart.
fn cart_cargo(d: &Compound) -> Option<(u16, u8)> {
    use bta_world::ids::{CHEST_PLANKS_OAK, FURNACE_STONE_ACTIVE, FURNACE_STONE_IDLE};
    const CHEST_PLANKS_OAK_PAINTED: u16 = 683;
    match int(d, "Type")? {
        1 => {
            let meta = int(d, "TypeMeta").unwrap_or(0) as u8;
            let painted = meta & 1 != 0;
            Some((
                if painted {
                    CHEST_PLANKS_OAK_PAINTED
                } else {
                    CHEST_PLANKS_OAK
                },
                meta,
            ))
        }
        2 if int(d, "Fuel").is_some_and(|fuel| fuel > 0) => Some((FURNACE_STONE_ACTIVE, 0)),
        2 => Some((FURNACE_STONE_IDLE, 0)),
        _ => None,
    }
}

/// The renderer appearance of one simulated entity, or `None` when `FrameWorld`
/// already draws it (or BTA draws nothing for it).
pub(crate) fn appearance(
    e: &WorldEntityRef<'_>,
    vehicle: Option<VehiclePose>,
    time: f32,
    owner_eye: DVec3,
) -> Option<EntityAppearance> {
    let d = e.data;
    let id = e.pose.id as f32;
    Some(match e.pose.kind {
        WorldEntityKind::Mob(species) => match species {
            MobSpecies::Pig
            | MobSpecies::Sheep
            | MobSpecies::Cow
            | MobSpecies::Chicken
            | MobSpecies::Zombie
            | MobSpecies::Skeleton
            | MobSpecies::Creeper => return None,
            MobSpecies::Slime => {
                let size = int(d, "Size").map_or(1, |s| (s + 1).clamp(1, 4)) as u8;
                EntityAppearance::Slime {
                    size,
                    squish: e.slime_squish,
                }
            }
            MobSpecies::Spider => EntityAppearance::Spider,
            MobSpecies::Squid => EntityAppearance::Squid {
                tentacle_angle: e.pose.limb_swing_amount,
                body_pitch: e.pose.head_pitch,
            },
            MobSpecies::Ghast => EntityAppearance::Ghast {
                attacking: int(d, "AttackCounter").is_some_and(|c| c > 10),
                age_ticks: time + id * 7.0,
            },
            MobSpecies::ZombiePigman => EntityAppearance::ZombiePigman,
            MobSpecies::ArmoredZombie => EntityAppearance::ArmoredZombie,
            MobSpecies::Giant => EntityAppearance::Giant,
            MobSpecies::Scorpion => EntityAppearance::Scorpion,
            MobSpecies::Snowman => EntityAppearance::Snowman,
            MobSpecies::Deer => EntityAppearance::Deer,
            MobSpecies::Wolf => EntityAppearance::Wolf {
                tamed: wolf_tamed(d),
                angry: flag(d, "Angry"),
                sitting: flag(d, "Sitting"),
                shake: e.wolf_shake,
                tail_angle: wolf_tail(d, e.health.unwrap_or(8)),
                armor: wolf_armor(d),
            },
            MobSpecies::FireflyCluster => EntityAppearance::FireflyCluster {
                count: int(d, "FireflyCount")
                    .or_else(|| int(d, "ClusterSize"))
                    .map_or(5, |n| n.clamp(1, 16)) as u8,
                color: match int(d, "colour") {
                    Some(1) => [1.0, 0.9, 0.58],
                    Some(2) => [0.67, 1.0, 0.99],
                    Some(3) => [1.0, 0.25, 0.25],
                    Some(_) => [0.7, 0.95, 0.35],
                    None => match int(d, "Color").unwrap_or(0) {
                        1 => [0.3, 0.7, 1.0],
                        2 => [1.0, 0.6, 0.2],
                        3 => [1.0, 0.25, 0.2],
                        _ => [0.6, 1.0, 0.3],
                    },
                },
            },
            MobSpecies::Butterfly => {
                let variant = int(d, "SkinVariant").unwrap_or(0);
                let mut rng = bta_core::rng::JavaRandom::new(i64::from(variant) << 16);
                EntityAppearance::Butterfly {
                    color: u8::try_from(int(d, "Color").unwrap_or(0))
                        .ok()
                        .filter(|&v| v < 4)
                        .unwrap_or(0),
                    variant: (variant & 1) as u8,
                    scale: 0.5 * (0.45 + rng.next_float() * 0.35),
                    wing_phase: time + id,
                }
            }
        },
        WorldEntityKind::Dropped(_) => return None,
        WorldEntityKind::FishingBobber => EntityAppearance::FishingBobber { owner_eye },
        WorldEntityKind::PrimedTnt => EntityAppearance::PrimedTnt {
            fuse: f32::from(e.fuse.unwrap_or(80).max(0)),
        },
        WorldEntityKind::Boat => EntityAppearance::Boat { pose: vehicle? },
        WorldEntityKind::Minecart => EntityAppearance::Minecart {
            pose: vehicle?,
            cargo: cart_cargo(d),
        },
        WorldEntityKind::Painting => {
            let key = motive_key(match d.get("Motive") {
                Some(Tag::String(m)) => m,
                _ => "Kebab",
            });
            let (width, height) = painting_size(&key);
            EntityAppearance::Painting {
                motive: key,
                border: bta_world::sim::painting_border_texture(d),
                width,
                height,
            }
        }
        WorldEntityKind::FallingBlock => EntityAppearance::FallingBlock {
            block: int(d, "Tile").map_or(12, |t| (t as u16) & 0x3fff),
            meta: int(d, "TileData").map_or(0, |m| m as u8),
        },
        WorldEntityKind::Arrow
        | WorldEntityKind::FlamingArrow
        | WorldEntityKind::GoldenArrow
        | WorldEntityKind::PurpleArrow => EntityAppearance::Arrow {
            pitch: e.pose.head_pitch,
            shake: int(d, "shake").unwrap_or(0) as f32,
        },
        WorldEntityKind::Fireball => EntityAppearance::Projectile {
            item: FIREBALL,
            scale: 2.0,
        },
        WorldEntityKind::Snowball => EntityAppearance::Projectile {
            item: SNOWBALL,
            scale: 1.0,
        },
        WorldEntityKind::Egg => EntityAppearance::Projectile {
            item: EGG,
            scale: 1.0,
        },
        WorldEntityKind::Pebble => EntityAppearance::Projectile {
            item: PEBBLE,
            scale: 1.0,
        },
        WorldEntityKind::Cannonball => EntityAppearance::Cannonball {
            bouncy: d.get("BtaRustBounceFuse").is_some(),
        },
    })
}

/// Every simulated entity `FrameWorld` does not draw, interpolated to `partial`.
pub(crate) fn render_states(sim: &Sim, partial: f32) -> Vec<EntityRenderState<EntityAppearance>> {
    let time = sim.ticks as f32 + partial;
    let eye = sim.player.eye();
    sim.entities
        .interpolated_extras_ref(&sim.world, partial)
        .filter_map(|(e, vehicle)| {
            let kind = appearance(&e, vehicle, time, eye)?;
            Some(e.pose.map_kind(|_| kind))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{World, WorldType};

    fn sim() -> Sim {
        let mut s = Sim::new(World::new(5, WorldType::Flat)).unwrap();
        s.world
            .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
            .unwrap();
        s
    }

    #[test]
    fn present_entities_motives_fireflies_and_wolves() {
        {
            let mut s = sim();
            let at = DVec3::new(4.5, 12.0, 4.5);
            let spawn = [
                WorldEntityKind::Mob(MobSpecies::Slime),
                WorldEntityKind::Mob(MobSpecies::Spider),
                WorldEntityKind::Mob(MobSpecies::Squid),
                WorldEntityKind::Mob(MobSpecies::Ghast),
                WorldEntityKind::Mob(MobSpecies::ZombiePigman),
                WorldEntityKind::Mob(MobSpecies::ArmoredZombie),
                WorldEntityKind::Mob(MobSpecies::Scorpion),
                WorldEntityKind::Mob(MobSpecies::Snowman),
                WorldEntityKind::Mob(MobSpecies::Deer),
                WorldEntityKind::Mob(MobSpecies::Wolf),
                WorldEntityKind::Mob(MobSpecies::FireflyCluster),
                WorldEntityKind::Boat,
                WorldEntityKind::Minecart,
                WorldEntityKind::Arrow,
                WorldEntityKind::Fireball,
                WorldEntityKind::Snowball,
                WorldEntityKind::Egg,
                WorldEntityKind::Pebble,
                WorldEntityKind::Cannonball,
                WorldEntityKind::PrimedTnt,
                WorldEntityKind::Painting,
            ];
            for k in spawn {
                s.entities.spawn_extended(k, at, DVec3::ZERO);
            }
            // Passive mobs are drawn through FrameWorld, never twice.
            s.entities
                .spawn_extended(WorldEntityKind::Mob(MobSpecies::Pig), at, DVec3::ZERO);
            let states = render_states(&s, 0.5);
            assert_eq!(states.len(), spawn.len(), "{states:#?}");
            let has = |f: fn(&EntityAppearance) -> bool| states.iter().any(|e| f(&e.kind));
            assert!(has(|k| matches!(k, EntityAppearance::Slime { .. })));
            assert!(has(|k| matches!(k, EntityAppearance::Wolf { .. })));
            assert!(has(|k| matches!(k, EntityAppearance::PrimedTnt { .. })));
            assert!(has(|k| matches!(k, EntityAppearance::Painting { .. })));
            assert!(has(|k| matches!(
                k,
                EntityAppearance::Projectile { item: FIREBALL, .. }
            )));
            assert!(has(|k| matches!(
                k,
                EntityAppearance::Cannonball { bouncy: false }
            )));
            assert!(has(|k| matches!(k, EntityAppearance::Boat { .. })));
        }
        {
            assert_eq!(motive_key("SkullAndRoses"), "skull_and_roses");
            assert_eq!(motive_key("minecraft:donkey_kong"), "donkey_kong");
            assert_eq!(painting_size("skull_and_roses"), (2, 2));
            assert_eq!(painting_size("pointer"), (4, 4));
            assert_eq!(painting_size("kebab"), (1, 1));
        }
        {
            let mut s = sim();
            let kind = WorldEntityKind::Mob(MobSpecies::FireflyCluster);
            s.entities
                .spawn_extended(kind, DVec3::new(4.5, 12.0, 4.5), DVec3::ZERO);
            let mut entity = s.extended_entities().find(|e| e.pose.kind == kind).unwrap();
            entity.data.insert("FireflyCount".into(), Tag::Int(1));
            entity.data.insert("ClusterSize".into(), Tag::Int(0));
            for (id, rgb) in [
                (0, [0.7, 0.95, 0.35]),
                (1, [1.0, 0.9, 0.58]),
                (2, [0.67, 1.0, 0.99]),
                (3, [1.0, 0.25, 0.25]),
            ] {
                entity.data.insert("colour".into(), Tag::Byte(id));
                let entity_ref = WorldEntityRef {
                    wolf_shake: entity.wolf_shake,
                    slime_squish: 0.,
                    pose: entity.pose.clone(),
                    velocity: entity.velocity,
                    health: entity.health,
                    fuse: entity.fuse,
                    data: &entity.data,
                };
                let Some(EntityAppearance::FireflyCluster { count, color }) =
                    appearance(&entity_ref, None, 0., DVec3::ZERO)
                else {
                    panic!("firefly cluster has no render appearance");
                };
                assert_eq!(count, 1);
                assert_eq!(color, rgb);
            }
        }
        {
            let mut d = Compound::new();
            assert!(!wolf_tamed(&d));
            let wild_tail = wolf_tail(&d, 20);
            d.insert("OwnerUUID_msb".into(), Tag::Long(1));
            assert!(!wolf_tamed(&d), "both halves are needed");
            d.insert("OwnerUUID_lsb".into(), Tag::Long(2));
            assert!(wolf_tamed(&d));
            assert_ne!(wolf_tail(&d, 20), wild_tail);
            assert!(wolf_tamed(&Compound::from_iter([(
                "BtaRustTamed".to_string(),
                Tag::Byte(1)
            )])));
        }
        {
            let stack = |id: i16| {
                Tag::Compound(Compound::from_iter([
                    ("id".into(), Tag::Short(id)),
                    ("Count".into(), Tag::Byte(1)),
                    ("Damage".into(), Tag::Short(0)),
                ]))
            };
            for (id, material, legacy) in [
                (16556, ArmorMaterial::Leather, "minecraft:cloth"),
                (16557, ArmorMaterial::Chain, "minecraft:chain"),
                (16558, ArmorMaterial::Iron, "minecraft:iron"),
                (16559, ArmorMaterial::Diamond, "minecraft:diamond"),
                (16560, ArmorMaterial::Gold, "minecraft:gold"),
                (16561, ArmorMaterial::Steel, "minecraft:steel"),
                (16427, ArmorMaterial::Leather, "minecraft:cloth"),
                (16435, ArmorMaterial::Iron, "minecraft:iron"),
            ] {
                let mut d = Compound::from_iter([
                    ("BtaRustTamed".into(), Tag::Byte(1)),
                    ("Armor".into(), stack(id)),
                ]);
                assert_eq!(wolf_armor(&d), Some(material), "armor id {id}");
                d.insert("Armor".into(), Tag::String(legacy.into()));
                assert_eq!(wolf_armor(&d), Some(material), "legacy {legacy}");
            }
            assert_eq!(
                wolf_armor(&Compound::from_iter([(
                    "Armor".into(),
                    Tag::String("minecraft:cloth".into())
                )])),
                Some(ArmorMaterial::Leather)
            );
            assert_eq!(
                wolf_armor(&Compound::from_iter([(
                    "Armor".into(),
                    Tag::String(String::new())
                )])),
                None
            );
            assert_eq!(wolf_armor(&Compound::new()), None);

            let mut s = sim();
            let kind = WorldEntityKind::Mob(MobSpecies::Wolf);
            s.entities
                .spawn_extended(kind, DVec3::new(4.5, 12.0, 4.5), DVec3::ZERO);
            let mut entity = s.extended_entities().find(|e| e.pose.kind == kind).unwrap();
            entity.data.insert("BtaRustTamed".into(), Tag::Byte(1));
            entity.data.insert("Armor".into(), stack(16558));
            let entity_ref = WorldEntityRef {
                wolf_shake: entity.wolf_shake,
                slime_squish: 0.,
                pose: entity.pose.clone(),
                velocity: entity.velocity,
                health: entity.health,
                fuse: entity.fuse,
                data: &entity.data,
            };
            assert!(matches!(
                appearance(&entity_ref, None, 0., DVec3::ZERO),
                Some(EntityAppearance::Wolf {
                    tamed: true,
                    armor: Some(ArmorMaterial::Iron),
                    ..
                })
            ));
        }
    }
}
