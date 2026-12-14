//! BTA explosion sampling. The ray directions start with single-precision
//! coordinates before normalization in double precision, as in the game.
use crate::{BlockPos, World};
use bta_core::{registry::RegistryBundle, rng::JavaRandom};
use glam::DVec3;
use std::collections::BTreeSet;

/// Includes affected air positions, as does the JVM's destroyedBlockPositions.
pub fn affected_blocks(
    world: &World,
    registry: &RegistryBundle,
    center: DVec3,
    size: f32,
    rng: &mut JavaRandom,
) -> BTreeSet<BlockPos> {
    let mut affected = BTreeSet::new();
    if !size.is_finite() || size <= 0. || !center.is_finite() {
        return affected;
    }
    for x in 0..16 {
        for y in 0..16 {
            for z in 0..16 {
                if [x, y, z].iter().all(|&n| n != 0 && n != 15) {
                    continue;
                }
                let components = [x, y, z].map(|n| f64::from(n as f32 / 15. * 2. - 1.));
                let step = DVec3::from(components).normalize() * f64::from(0.3f32);
                let mut pos = center;
                let mut energy = size * (0.7 + rng.next_float() * 0.6);
                while energy > 0. {
                    let p = BlockPos::from_coords(pos.to_array());
                    let id = world.block(p);
                    if id != 0 {
                        let raw = registry
                            .block_props(id)
                            .map(|b| b.blast_resistance)
                            .or_else(|| {
                                registry
                                    .blocks
                                    .iter()
                                    .find(|b| b.id == id)
                                    .map(|b| b.blast_resistance)
                            })
                            .unwrap_or_else(|| match id {
                                crate::ids::OBSIDIAN => 6000.,
                                crate::ids::BEDROCK => 18000000.,
                                crate::ids::STONE | crate::ids::COBBLE_STONE => 30.,
                                _ => world.blocks.hardness(id).max(0.) * 5.,
                            });
                        energy -= (raw / 5. + 0.3) * 0.3;
                    }
                    if energy > 0. {
                        affected.insert(p);
                    }
                    pos += step;
                    energy -= 0.3 * 0.75;
                }
            }
        }
    }
    affected
}

pub(crate) fn impact(
    world: &World,
    center: DVec3,
    size: f32,
    position: DVec3,
    body: crate::Aabb,
    cannon: bool,
) -> Option<(i32, DVec3)> {
    let delta = position - center;
    let radius = f64::from(size) * if cannon { 3. } else { 2. };
    let distance = delta.length() / radius;
    if distance > 1. {
        return None;
    }
    let min = DVec3::new(body.min_x, body.min_y, body.min_z);
    let span = DVec3::new(body.max_x, body.max_y, body.max_z) - min;
    let steps = (span * 2. + DVec3::ONE).recip();
    let samples = |step: f64| {
        std::iter::successors(Some(0f32), move |&n| Some((f64::from(n) + step) as f32))
            .take_while(|&n| n <= 1.)
    };
    let mut seen = 0;
    let mut total = 0;
    for x in samples(steps.x) {
        for y in samples(steps.y) {
            for z in samples(steps.z) {
                let ray = min + span * DVec3::new(x.into(), y.into(), z.into()) - center;
                if crate::physics::raycast_block(world, center, ray, ray.length()).is_none() {
                    seen += 1;
                }
                total += 1;
            }
        }
    }
    let strength = (1. - distance) * f64::from(seen as f32 / total as f32);
    let damage = ((strength * strength + strength) * 0.5 * 8. * f64::from(size) * 2. + 1.) as i32;
    // ExplosionCannonball normalizes only the vertical component, measured
    // from mid-body. Explosion uses the feet for all three components.
    let mut direction = delta;
    if cannon {
        direction.y += span.y / 2.;
    }
    let length = f64::from(direction.length() as f32);
    let unit = if length > 0. {
        direction / length
    } else {
        DVec3::ZERO
    };
    let push = if cannon {
        DVec3::new(delta.x * 2.5, unit.y + 0.5, delta.z * 2.5) * strength
    } else {
        unit * (strength * 2.)
    };
    Some((damage, push))
}
