use super::*;

pub(super) fn populate(c: &mut Area, world_seed: i64, tree_noise: f64) {
    let seed = feature_seed(world_seed, c.x_pos, c.z_pos);
    if c.world_type == crate::WorldType::OverworldHell {
        hell(c, seed, tree_noise);
    } else {
        retro(c, seed, tree_noise);
    }
}
fn rooms(c: &mut Area, r: &mut JavaRandom, hell: bool) {
    for _ in 0..8 {
        let p = IVec3::new(
            8 + r.next_int_bounded(16),
            r.next_int_bounded(128),
            8 + r.next_int_bounded(16),
        );
        let (wall, floor) = if hell && r.next_int_bounded(2) == 0 {
            (120, 120)
        } else {
            (10, 11)
        };
        dungeon::place(c, r, p, wall, floor);
    }
}
fn hell(c: &mut Area, seed: i64, noise: f64) {
    let stream = |key| keyed_random(seed, "minecraft:decoration/overworld/hell/", key);
    for (key, chance, shallow) in [("lava_lake_1", 32, false), ("lava_lake_2", 16, true)] {
        let mut r = stream(key);
        if r.next_int_bounded(chance) != 0 {
            continue;
        }
        let x = r.next_int_bounded(16);
        let y = if shallow {
            8 + r.next_int_bounded(112)
        } else {
            r.next_int_bounded(128)
        };
        let z = r.next_int_bounded(16);
        if shallow && y >= 64 && r.next_int_bounded(10) != 0 {
            continue;
        }
        let fluid = if shallow && r.next_int_bounded(4) == 0 {
            OBSIDIAN
        } else {
            FLUID_LAVA_STILL
        };
        lake::place(c, &mut r, fluid, IVec3::new(x, y, z));
    }
    rooms(c, &mut stream("dungeon"), true);
    labyrinth::attempt(c, &mut stream("labyrinth"), true);
    // GEN-22: Java adds the owner's world X to both horizontal offsets.
    let origin = c.world_pos(IVec3::ZERO);
    let mut r = stream("clay");
    for _ in 0..20 {
        let x = r.next_int_bounded(16);
        let y = r.next_int_bounded(128);
        let z = origin.x - origin.z + r.next_int_bounded(16);
        let p = IVec3::new(x, y, z);
        if is_water(get(c, p)) {
            vein(c, &mut r, p.as_dvec3(), 32, BLOCK_CLAY);
        }
    }
    for ((ore, count, size, divisor), key) in VEINS.into_iter().zip([
        "dirt_ore",
        "gravel_ore",
        "coal_ore",
        "iron_ore",
        "gold_ore",
        "redstone_ore",
        "diamond_ore",
        "",
        "lapis_ore",
    ]) {
        if !key.is_empty() {
            place_ore(c, &mut stream(key), 128, ore, count, size, divisor);
        }
    }
    trees::preset_trees(c, &mut stream("oak_tree"), noise, true);
    let mut r = stream("dead_bush");
    for _ in 0..10 {
        plants::scatter(c, &mut r, 128, &[DEADBUSH], 4);
    }
}
fn retro(c: &mut Area, seed: i64, noise: f64) {
    let mut r = JavaRandom::new(seed);
    rooms(c, &mut r, false);
    place_ore(c, &mut r, 128, BLOCK_CLAY, 10, 32, 1);
    for (ore, count, size, divisor) in VEINS.into_iter().take(7) {
        place_ore(c, &mut r, 128, ore, count, size, divisor);
    }
    trees::preset_trees(c, &mut r, noise, false);
    for _ in 0..2 {
        plants::scatter(c, &mut r, 128, &[FLOWER_YELLOW], 64);
    }
    for (block, chance) in [(FLOWER_RED, 2), (MUSHROOM_BROWN, 4), (MUSHROOM_RED, 8)] {
        if r.next_int_bounded(chance) == 0 {
            plants::scatter(c, &mut r, 128, &[block], 64);
        }
    }
    for _ in 0..10 {
        plants::scatter(c, &mut r, 128, &[SUGARCANE], 20);
    }
    plants::scatter(c, &mut r, 128, &[CACTUS], 10);
}

pub(super) fn beta(c: &mut Area, r: &mut JavaRandom, noise: f64) {
    let b = c.biome(0, 0);
    for (fluid, chance) in [(FLUID_WATER_STILL, 4), (FLUID_LAVA_STILL, 8)] {
        if r.next_int_bounded(chance) == 0 {
            let p = IVec3::new(
                r.next_int_bounded(16),
                r.next_int_bounded(128),
                r.next_int_bounded(16),
            );
            if fluid == FLUID_WATER_STILL || p.y < 64 || r.next_int_bounded(10) == 0 {
                lake::place(c, r, fluid, p);
            }
        }
    }
    rooms(c, r, false);
    place_ore(c, r, 128, BLOCK_CLAY, 10, 32, 1);
    for (ore, count, size, divisor) in VEINS {
        if ore != MOSS_STONE {
            place_ore(
                c,
                r,
                128,
                ore,
                count,
                size,
                if ore == ORE_DIAMOND_STONE || ore == ORE_LAPIS_STONE {
                    16
                } else {
                    divisor
                },
            );
        }
    }
    trees::place(c, r, noise, b);
    let flowers = match b {
        LEGACY_FOREST | LEGACY_TAIGA => 2,
        LEGACY_SEASONAL_FOREST => 4,
        LEGACY_PLAINS => 3,
        _ => 0,
    };
    for _ in 0..flowers {
        plants::scatter(c, r, 128, &[FLOWER_YELLOW], 64);
    }
    let grass = match b {
        LEGACY_FOREST | LEGACY_SEASONAL_FOREST => 2,
        LEGACY_RAINFOREST | LEGACY_PLAINS => 10,
        LEGACY_TAIGA => 1,
        _ => 0,
    };
    for _ in 0..grass {
        let id = if b == LEGACY_RAINFOREST && r.next_int_bounded(3) != 0 {
            TALLGRASS_FERN
        } else {
            TALLGRASS
        };
        plants::scatter(c, r, 128, &[id], 128);
    }
    if b == LEGACY_DESERT {
        for _ in 0..2 {
            plants::scatter(c, r, 128, &[DEADBUSH], 4);
        }
    }
    for (id, chance) in [(FLOWER_RED, 2), (MUSHROOM_BROWN, 4), (MUSHROOM_RED, 8)] {
        if r.next_int_bounded(chance) == 0 {
            plants::scatter(c, r, 128, &[id], 64);
        }
    }
    for _ in 0..10 {
        plants::scatter(c, r, 128, &[SUGARCANE], 20);
    }
    if r.next_int_bounded(32) == 0 {
        plants::scatter(c, r, 128, &[PUMPKIN], 64);
    }
    if b == LEGACY_DESERT {
        for _ in 0..10 {
            plants::scatter(c, r, 128, &[CACTUS], 10);
        }
    }
}
