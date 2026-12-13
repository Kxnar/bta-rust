mod crystal;
mod pillars;
mod structures;
use super::super::nether::{
    CRAG, CRYSTAL_FOREST, CRYSTAL_PLAINS, OLD_DESERT, OLD_WORLD, SHELF, SULFUR_POOLS, VOLCANIC,
};
use super::*;

fn stream(seed: i64, key: &str) -> JavaRandom {
    keyed_random(seed, "minecraft:decoration/nether/default/", key)
}
fn position(r: &mut JavaRandom, floor: i32, range: i32) -> IVec3 {
    let x = 8 + r.next_int_bounded(16);
    let z = 8 + r.next_int_bounded(16);
    IVec3::new(x, floor + r.next_int_bounded(range), z)
}
fn nether_surface(id: u16) -> bool {
    matches!(
        id,
        12 | 800 | 803 | 823 | 1032 | 1065 | 1085 | 1086 | 1089 | 1098
    )
}
pub(super) fn infinite_burn(ground: u16, fire: u16) -> bool {
    match fire {
        FIRE => matches!(ground, 800 | 802 | 803 | 806),
        634 => matches!(ground, 820 | 1085..=1092 | 1098),
        _ => false,
    }
}
fn glowstone(c: &mut Area, r: &mut JavaRandom, p: IVec3) {
    if get(c, p) != AIR || !traits::has(get(c, p + IVec3::Y), traits::OPAQUE) {
        return;
    }
    c.set_notify(p, 820);
    for _ in 0..1500 {
        let q = p + IVec3::new(
            r.next_int_bounded(8) - r.next_int_bounded(8),
            -r.next_int_bounded(12),
            r.next_int_bounded(8) - r.next_int_bounded(8),
        );
        if get(c, q) == AIR
            && neighbors(q)
                .chain([q + IVec3::Y, q - IVec3::Y])
                .filter(|&n| get(c, n) == 820)
                .count()
                == 1
        {
            c.set_notify(q, 820);
        }
    }
}
fn spring(c: &mut Area, r: &mut JavaRandom, p: IVec3, fluid: u16) {
    if nether_surface(get(c, p + IVec3::Y)) || nether_surface(get(c, p)) {
        return;
    }
    let mut solid = 0;
    let mut air = 0;
    for n in neighbors(p).chain([p - IVec3::Y]) {
        let block = get(c, n);
        solid += i32::from(nether_surface(block));
        air += i32::from(block == AIR);
    }
    if solid == 4 && air == 1 {
        if fluid == 1062 {
            if r.next_int_bounded(50) == 0 && get(c, p + IVec3::Y) == AIR {
                c.set_notify(p, 820);
                c.set_notify(p + IVec3::Y, 634);
            }
        } else {
            c.set_notify(p, fluid);
            c.spring_tick(p, fluid);
        }
    }
}
fn springs(c: &mut Area, seed: i64, key: &str, fluid: u16, top_biased: bool) {
    let mut r = stream(seed, key);
    for _ in 0..16 {
        let x = 8 + r.next_int_bounded(16);
        let z = 8 + r.next_int_bounded(16);
        let bound = if top_biased {
            16 + r.next_int_bounded(240)
        } else {
            256
        };
        let p = IVec3::new(x, r.next_int_bounded(bound), z);
        spring(c, &mut r, p, fluid);
    }
}
fn beta_position(r: &mut JavaRandom, floor: i32, range: i32) -> IVec3 {
    IVec3::new(
        8 + r.next_int_bounded(16),
        floor + r.next_int_bounded(range),
        8 + r.next_int_bounded(16),
    )
}
fn beta(c: &mut Area, seed: i64) {
    let mut r = JavaRandom::new(seed);
    for _ in 0..8 {
        let p = beta_position(&mut r, 4, 120);
        if get(c, p + IVec3::Y) != 800 || !matches!(get(c, p), AIR | 800) {
            continue;
        }
        let mut rock = 0;
        let mut air = 0;
        for q in neighbors(p).chain([p - IVec3::Y]) {
            let b = get(c, q);
            rock += i32::from(b == 800);
            air += i32::from(b == AIR);
        }
        if rock == 4 && air == 1 {
            // GEN-02: setBlockTypeNotify runs the immediate flowing update before
            // the neighbor notifications. The explicit updateTick that follows only
            // matters where a neighboring chunk was still missing.
            c.set_notify(p, FLUID_LAVA_FLOWING);
            c.flow(p, FLUID_LAVA_FLOWING);
        }
    }
    let n = 1 + r.next_int_bounded(10);
    let fires = 1 + r.next_int_bounded(n);
    for _ in 0..fires {
        let p = beta_position(&mut r, 4, 120);
        for _ in 0..64 {
            let mut offset = |n| r.next_int_bounded(n) - r.next_int_bounded(n);
            let q = p + IVec3::new(offset(8), offset(4), offset(8));
            if get(c, q) == AIR && get(c, q - IVec3::Y) == 800 {
                // GEN-02: WorldFeatureFireB173 uses setBlockTypeRaw, so no
                // immediate fire tick rolls an age.
                c.immediate_updates = false;
                set(c, q, FIRE);
                c.immediate_updates = true;
            }
        }
    }
    let n = 1 + r.next_int_bounded(10);
    let clusters = r.next_int_bounded(n);
    for i in 0..clusters + 10 {
        let p = if i < clusters {
            beta_position(&mut r, 4, 120)
        } else {
            beta_position(&mut r, 0, 128)
        };
        if get(c, p + IVec3::Y) == 800 {
            glowstone(c, &mut r, p);
        }
    }
    for block in [MUSHROOM_BROWN, MUSHROOM_RED] {
        plants::scatter_unbounded(c, &mut r, 128, &[block], 64);
    }
}
pub(super) fn populate(c: &mut Area, world_seed: i64, noise: &Density) {
    c.immediate_updates = true;
    let seed = feature_seed(world_seed, c.x_pos, c.z_pos);
    if c.world_type == crate::WorldType::NetherBeta173 {
        beta(c, seed);
        return;
    }
    let biome = c.biome_at(IVec3::new(0, 127, 0));
    crystal::populate(c, world_seed, seed, biome, noise);
    let warm = matches!(biome, CRAG | SHELF | VOLCANIC);
    let crystal = matches!(biome, CRYSTAL_FOREST | CRYSTAL_PLAINS);
    for (key, enabled, count, size, block) in [
        ("sulfur_pocket", biome == SULFUR_POOLS, 40, 24, 1098),
        (
            "soulsand_pocket",
            matches!(biome, OLD_WORLD | OLD_DESERT),
            40,
            32,
            810,
        ),
    ] {
        if enabled {
            let mut r = stream(seed, key);
            for _ in 0..count {
                let p = position(&mut r, 0, 256);
                vein(c, &mut r, p.as_dvec3(), size, block);
            }
        }
    }
    for (key, enabled, fluid) in [
        ("water_spring", crystal, FLUID_WATER_FLOWING),
        ("lava_spring", warm, FLUID_LAVA_FLOWING),
        ("lava_spring_2", biome == VOLCANIC, FLUID_LAVA_FLOWING),
    ] {
        if enabled {
            springs(c, seed, key, fluid, crystal);
        }
    }
    if crystal || warm || biome == SULFUR_POOLS {
        let mut r = stream(seed, "lava_lake");
        if r.next_int_bounded(4) == 0 {
            let p = position(&mut r, 132, 248) - IVec3::new(8, 0, 8);
            lake::place(c, &mut r, FLUID_LAVA_STILL, p);
        }
    }
    if biome == VOLCANIC {
        structures::lava_terraces(c, seed);
    }
    if biome == SULFUR_POOLS {
        springs(c, seed, "acid_spring", 1062, false);
    }
    pillars::populate(c, world_seed, seed, biome);
    structures::populate(c, seed, biome);
    for (key, enabled, count, size) in [
        ("nether_coal_ore", true, 10, 12),
        ("nether_coal_ore_2", biome == VOLCANIC, 20, 12),
        ("nether_coal_ore_3", matches!(biome, CRAG | SHELF), 10, 16),
    ] {
        if !enabled {
            continue;
        }
        let mut r = stream(seed, key);
        for _ in 0..count {
            let p = position(&mut r, 0, 256);
            vein(c, &mut r, p.as_dvec3(), size, 420);
        }
    }
    if crystal || warm || biome == SULFUR_POOLS {
        for (key, count) in [
            ("glowstone_1", 0),
            ("glowstone_2", 10),
            ("glowstone_sulfur", 20),
        ] {
            if count == 20 && biome != SULFUR_POOLS {
                continue;
            }
            let mut r = stream(seed, key);
            let tries = if count == 0 {
                let n = r.next_int_bounded(10) + 1;
                r.next_int_bounded(n)
            } else {
                count
            };
            for _ in 0..tries {
                let p = position(&mut r, 100, 248);
                glowstone(c, &mut r, p);
            }
        }
    }
    let patch = match biome {
        VOLCANIC => Some(("patch_fire_volcanic", 24)),
        CRAG | SHELF => Some(("patch_fire", 16)),
        SULFUR_POOLS => Some(("patch_fire_sulfuric", 32)),
        _ => None,
    };
    if let Some((key, count)) = patch {
        let mut r = stream(seed, key);
        for _ in 0..count {
            let p = position(&mut r, 100, 248);
            for _ in 0..32 {
                let q = p + IVec3::new(
                    r.next_int_bounded(8) - r.next_int_bounded(8),
                    r.next_int_bounded(4) - r.next_int_bounded(4),
                    r.next_int_bounded(8) - r.next_int_bounded(8),
                );
                let below = q - IVec3::Y;
                let ground = get(c, below);
                if get(c, q) != AIR {
                    continue;
                }
                if biome == VOLCANIC {
                    if nether_surface(ground) {
                        c.set_notify(q, FIRE);
                        c.set_notify(below, 803);
                    }
                } else if infinite_burn(ground, 634) {
                    c.set_notify(q, 634);
                } else if infinite_burn(ground, FIRE) {
                    c.set_notify(q, FIRE);
                }
            }
        }
    }
    structures::scatter(c, seed, biome);
    let mut r = stream(seed, "pebbles");
    for _ in 0..16 {
        plants::scatter(c, &mut r, 256, &[OVERLAY_PEBBLES], 16);
    }
    structures::surface_ash(c);
}
