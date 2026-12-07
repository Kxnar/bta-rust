//! `bta_world::Sim::extended_entities` → `RenderExtraState::entities`.
//!
//! `FrameDetails` already carries the passive mobs (pig, sheep, cow, chicken), the
//! classic hostiles (zombie, skeleton, creeper) and dropped items. Everything else the
//! authoritative simulation spawns -- the BTA mob roster (slimes, spiders, squid,
//! ghasts, zombie pigmen, armored zombies, scorpions, snowmen, deer, wolves, firefly
//! clusters), vehicles (boats, minecarts), projectiles (arrows, fireballs, snowballs,
//! eggs, pebbles, cannonballs), primed TNT, falling blocks and paintings -- is mapped
//! here to a `bta_render::ExtraEntity` with its native NBT-driven appearance.

use bta_core::nbt::{Compound, NbtTag as Tag};
use bta_render::ExtraEntity;
use bta_world::{
    Sim,
    entities::{EntityRenderState, MobSpecies, WorldEntity, WorldEntityKind},
};
use glam::DVec3;

/// Item ids drawn for item-billboard projectiles.
pub const SNOWBALL: u16 = 16460;
pub const EGG: u16 = 16472;
pub const PEBBLE: u16 = 16514;
pub const FIREBALL: u16 = 16500;
pub const CANNONBALL: u16 = 16505;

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
pub fn motive_key(motive: &str) -> String {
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

/// Painting size in blocks (`EnumArt` sizeX/sizeY / 16).
pub fn painting_size(key: &str) -> (u8, u8) {
    match key {
        "allegory" | "courbet" | "creebet" | "pool" | "sea" | "sunset" => (2, 1),
        "graham" | "monologue" | "wanderer" => (1, 2),
        "bust" | "match" | "skull_and_roses" | "stage" | "void" => (2, 2),
        "fighters" | "the_bull" => (4, 2),
        "dod_fagel" | "dresses" | "the_blanket" => (3, 3),
        "the_box" | "the_golden_apple" => (3, 4),
        "death_and_the_maiden" | "donkey_kong" | "skeleton" => (4, 3),
        "burning_skull" | "pigscene" | "pointer" => (4, 4),
        _ => (1, 1),
    }
}

/// `MobWolf.getTailRotation`.
fn wolf_tail(d: &Compound, health: i32) -> f32 {
    use std::f32::consts::PI;
    if flag(d, "Angry") {
        1.539_380_4
    } else if flag(d, "BtaRustTamed") || d.get("Owner").is_some() {
        (0.55 - (20 - health) as f32 * 0.02) * PI
    } else {
        PI / 5.0
    }
}

/// The renderer appearance of one simulated entity, or `None` when `FrameDetails`
/// already draws it (or BTA draws nothing for it).
pub fn appearance(e: &WorldEntity, time: f32, owner_eye: DVec3) -> Option<ExtraEntity> {
    let d = &e.data;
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
                // MobSlime squish: a bounce while airborne.
                let squish = if e.velocity.y.abs() > 0.05 {
                    (e.velocity.y as f32 * 2.0).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                ExtraEntity::Slime { size, squish }
            }
            MobSpecies::Spider => ExtraEntity::Spider,
            MobSpecies::Squid => {
                // MobSquid: tentacles sweep with a per-entity phase.
                let phase = (time * 0.1 + id).sin();
                ExtraEntity::Squid {
                    tentacle_angle: phase.abs() * std::f32::consts::PI * 0.25,
                    body_pitch: 0.0,
                }
            }
            MobSpecies::Ghast => ExtraEntity::Ghast {
                attacking: int(d, "AttackCounter").is_some_and(|c| c > 10),
                age_ticks: time + id * 7.0,
            },
            MobSpecies::ZombiePigman => ExtraEntity::ZombiePigman,
            MobSpecies::ArmoredZombie | MobSpecies::Giant => ExtraEntity::ArmoredZombie,
            MobSpecies::Scorpion => ExtraEntity::Scorpion,
            MobSpecies::Snowman => ExtraEntity::Snowman,
            MobSpecies::Deer => ExtraEntity::Deer,
            MobSpecies::Wolf => ExtraEntity::Wolf {
                tamed: flag(d, "BtaRustTamed") || d.get("Owner").is_some(),
                angry: flag(d, "Angry"),
                sitting: flag(d, "Sitting"),
                tail_angle: wolf_tail(d, e.health.unwrap_or(8)),
            },
            MobSpecies::FireflyCluster => ExtraEntity::FireflyCluster {
                count: int(d, "ClusterSize").map_or(5, |n| n.clamp(1, 16)) as u8,
                color: match int(d, "Color").unwrap_or(0) {
                    1 => [0.3, 0.7, 1.0],
                    2 => [1.0, 0.6, 0.2],
                    3 => [1.0, 0.25, 0.2],
                    _ => [0.6, 1.0, 0.3],
                },
            },
            // MobButterfly: wings flap ~1.3 times a second with a per-entity phase.
            MobSpecies::Butterfly => ExtraEntity::Butterfly {
                color: match int(d, "Variant").or_else(|| int(d, "Color")).unwrap_or(0) {
                    1 => [0.35, 0.55, 1.0],
                    2 => [1.0, 0.85, 0.25],
                    3 => [1.0, 0.45, 0.75],
                    4 => [0.95, 0.95, 0.95],
                    _ => [1.0, 0.55, 0.15],
                },
                wing_phase: time * 0.4 + id,
            },
        },
        WorldEntityKind::Dropped(_) => return None,
        WorldEntityKind::FishingBobber => ExtraEntity::FishingBobber { owner_eye },
        WorldEntityKind::PrimedTnt => ExtraEntity::PrimedTnt {
            fuse: f32::from(e.fuse.unwrap_or(80).max(0)),
        },
        WorldEntityKind::Boat => ExtraEntity::Boat,
        WorldEntityKind::Minecart => ExtraEntity::Minecart,
        WorldEntityKind::Painting => {
            let key = motive_key(match d.get("Motive") {
                Some(Tag::String(m)) => m,
                _ => "Kebab",
            });
            let (width, height) = painting_size(&key);
            ExtraEntity::Painting {
                motive: key,
                width,
                height,
            }
        }
        WorldEntityKind::FallingBlock => ExtraEntity::FallingBlock {
            block: int(d, "Tile").map_or(12, |t| (t as u16) & 0x3fff),
            meta: int(d, "TileData").map_or(0, |m| m as u8),
        },
        WorldEntityKind::Arrow
        | WorldEntityKind::FlamingArrow
        | WorldEntityKind::GoldenArrow
        | WorldEntityKind::PurpleArrow => {
            let v = e.velocity;
            let horiz = (v.x * v.x + v.z * v.z).sqrt();
            ExtraEntity::Arrow {
                pitch: if v.length_squared() > 1e-6 {
                    v.y.atan2(horiz).to_degrees() as f32
                } else {
                    0.0
                },
                shake: int(d, "shake").unwrap_or(0) as f32,
            }
        }
        WorldEntityKind::Fireball => ExtraEntity::Projectile {
            item: FIREBALL,
            scale: 2.0,
        },
        WorldEntityKind::Snowball => ExtraEntity::Projectile {
            item: SNOWBALL,
            scale: 1.0,
        },
        WorldEntityKind::Egg => ExtraEntity::Projectile {
            item: EGG,
            scale: 1.0,
        },
        WorldEntityKind::Pebble => ExtraEntity::Projectile {
            item: PEBBLE,
            scale: 1.0,
        },
        WorldEntityKind::Cannonball => ExtraEntity::Cannonball {
            bouncy: d.get("BtaRustBounceFuse").is_some(),
        },
    })
}

/// Every simulated entity `FrameDetails` does not draw, interpolated to `partial`.
pub fn render_states(sim: &Sim, partial: f32) -> Vec<EntityRenderState<ExtraEntity>> {
    let t = f64::from(partial.clamp(0.0, 1.0));
    let time = sim.ticks as f32 + partial;
    sim.extended_entities()
        .filter_map(|e| {
            let kind = appearance(&e, time, sim.player.eye())?;
            let p = &e.pose;
            // `lastTickPos + (pos - lastTickPos) * partial` with lastTickPos ≈ pos - motion.
            let position = match kind {
                ExtraEntity::Painting { .. } => p.position,
                _ => p.position - e.velocity * (1.0 - t),
            };
            Some(EntityRenderState {
                id: p.id,
                kind,
                position,
                yaw: p.yaw,
                limb_swing: p.limb_swing,
                limb_swing_amount: p.limb_swing_amount,
                body_yaw: p.body_yaw,
                head_yaw: p.head_yaw,
                head_pitch: p.head_pitch,
                hurt_ticks: p.hurt_ticks,
            })
        })
        .collect()
}

/// Eye correction while riding. `Sim` puts the player's feet at the vehicle seat
/// (cart/boat origin, pig back + 0.675) and the camera adds the standing eye height.
/// BTA places a rider at `vehicle.y + getMountedYOffset() + (yOffset - 0.5)`: carts
/// and boats mount at -0.3, so the eye sits 0.82 above the vehicle (0.8 lower than
/// standing); on a pig the 0.5 riding crouch lowers it by 0.5.
pub fn mounted_eye_offset(sim: &Sim) -> DVec3 {
    match sim.mounted_entity().and_then(|id| {
        sim.extended_entities()
            .find(|e| e.pose.id == id)
            .map(|e| e.pose.kind)
    }) {
        Some(WorldEntityKind::Minecart | WorldEntityKind::Boat) => DVec3::new(0.0, -0.8, 0.0),
        Some(WorldEntityKind::Mob(_)) => DVec3::new(0.0, -0.5, 0.0),
        _ => DVec3::ZERO,
    }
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
    fn every_extended_kind_maps_to_a_renderable() {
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
            WorldEntityKind::PrimedTnt,
            WorldEntityKind::Painting,
        ];
        for k in spawn {
            s.entities.spawn_extended(k, at, DVec3::ZERO);
        }
        // Passive mobs are drawn through FrameDetails, never twice.
        s.entities
            .spawn_extended(WorldEntityKind::Mob(MobSpecies::Pig), at, DVec3::ZERO);
        let states = render_states(&s, 0.5);
        assert_eq!(states.len(), spawn.len(), "{states:#?}");
        let has = |f: fn(&ExtraEntity) -> bool| states.iter().any(|e| f(&e.kind));
        assert!(has(|k| matches!(k, ExtraEntity::Slime { .. })));
        assert!(has(|k| matches!(k, ExtraEntity::Wolf { .. })));
        assert!(has(|k| matches!(k, ExtraEntity::PrimedTnt { .. })));
        assert!(has(|k| matches!(k, ExtraEntity::Painting { .. })));
        assert!(has(|k| matches!(
            k,
            ExtraEntity::Projectile { item: FIREBALL, .. }
        )));
        assert!(has(|k| matches!(k, ExtraEntity::Boat)));
    }

    #[test]
    fn painting_motives_and_sizes() {
        assert_eq!(motive_key("SkullAndRoses"), "skull_and_roses");
        assert_eq!(motive_key("minecraft:donkey_kong"), "donkey_kong");
        assert_eq!(painting_size("skull_and_roses"), (2, 2));
        assert_eq!(painting_size("pointer"), (4, 4));
        assert_eq!(painting_size("kebab"), (1, 1));
    }
}
