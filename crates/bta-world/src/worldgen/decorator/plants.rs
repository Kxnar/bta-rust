use super::*;

fn offset(r: &mut JavaRandom, bound: i32) -> i32 {
    r.next_int_bounded(bound) - r.next_int_bounded(bound)
}

/// `BlockLogicSugarcane.canStay` with the pinned `GROWS_SUGAR_CANE` and `IS_WATER` tags.
pub(super) fn cane_can_stay(c: &Area, p: IVec3) -> bool {
    let soil = p - IVec3::Y;
    let id = get(c, soil);
    id == SUGARCANE
        || (matches!(id, 200..=202 | 220..=222 | 225..=226 | 240..=243 | SAND)
            && neighbors(soil).any(|q| is_water(get(c, q))))
}

/// `BlockLogicCactus.canStay`.
pub(super) fn cactus_can_stay(c: &Area, p: IVec3) -> bool {
    neighbors(p).all(|q| !traits::has(get(c, q), traits::SOLID))
        && matches!(
            get(c, p - IVec3::Y),
            SAND | GRASS_SCORCHED | DIRT_SCORCHED | DIRT_SCORCHED_RICH | MUD_BAKED | MUD | CACTUS
        )
}

/// `canStay` of `BlockLogicFlower` and its subclasses. GEN-23: dead bushes accept sand
/// as soil, but still need the flower's light.
pub(super) fn can_stay(c: &Area, p: IVec3, id: u16) -> bool {
    let soil = get(c, p - IVec3::Y);
    match id {
        // `mayPlaceOn` is `Block.solid` here, so leaves cannot support a mushroom.
        MUSHROOM_BROWN | MUSHROOM_RED | 1030..=1031 | 1060..=1061 => {
            traits::has(soil, traits::OPAQUE)
        }
        _ => {
            (traits::has(soil, traits::GROWS_FLOWERS) || (id == DEADBUSH && soil == SAND))
                && c.flower_light(p)
        }
    }
}

pub(super) fn scatter(c: &mut Area, r: &mut JavaRandom, height: i32, ids: &[u16], count: i32) {
    scatter_patch(c, r, height, height, ids, count, false);
}
/// GEN-02: ChunkDecoratorNetherB173 draws mushroom origins from `nextInt(128)`, but
/// WorldFeatureFlowers itself only stops at the 256-block world ceiling, not
/// at the 128-block generation height.
pub(super) fn scatter_unbounded(
    c: &mut Area,
    r: &mut JavaRandom,
    height: i32,
    ids: &[u16],
    count: i32,
) {
    scatter_patch(c, r, height, 256, ids, count, false);
}
fn scatter_patch(
    c: &mut Area,
    r: &mut JavaRandom,
    height: i32,
    limit: i32,
    ids: &[u16],
    count: i32,
    tall_cane: bool,
) {
    let id = ids[0];
    let x = r.next_int_bounded(16) + 8;
    let surface = matches!(id, SUGARCANE | PUMPKIN)
        && !c.world_type.uses_retro_surface()
        && c.world_type != crate::WorldType::OverworldBeta173;
    let mut y = if surface {
        0
    } else {
        if id == OVERLAY_PEBBLES && c.world_type.is_nether() {
            64 + r.next_int_bounded(128)
        } else {
            r.next_int_bounded(if ids.len() > 1 || ids == [FLOWER_PURPLE] {
                256
            } else {
                height
            })
        }
    };
    let z = r.next_int_bounded(16) + 8;
    if surface {
        y = if id == SUGARCANE {
            height_value(c, x, z)
        } else {
            height_value(c, x, z)
        };
    }
    if matches!(id, TALLGRASS | TALLGRASS_FERN | DEADBUSH | SPINIFEX) || (ids.len() > 1) {
        while y > 0 && matches!(get(c, IVec3::new(x, y, z)), AIR | 290..=300) {
            y -= 1;
        }
    }
    let spread = if matches!(id, SPINIFEX | SUGARCANE) {
        4
    } else {
        8
    };
    for _ in 0..count {
        let px = x + offset(r, spread);
        let py = y + match id {
            SUGARCANE => 0,
            SPINIFEX => offset(r, 2),
            _ => offset(r, 4),
        };
        let p = IVec3::new(px, py, z + offset(r, spread));
        let id = if ids.len() > 1 {
            ids[r.next_int_bounded(ids.len() as i32) as usize]
        } else {
            id
        };
        if id == CACTUS {
            if get(c, p) != AIR {
                continue;
            }
            let bound = r.next_int_bounded(3) + 1;
            let layers = 1 + r.next_int_bounded(bound);
            for dy in 0..layers {
                let q = p + IVec3::Y * dy;
                if c.in_view(q) && cactus_can_stay(c, q) {
                    set(c, q, CACTUS);
                }
            }
            continue;
        }
        if !c.in_view(p) || p.y <= 0 || p.y >= limit || get(c, p) != AIR {
            continue;
        }
        let ground = p - IVec3::Y;
        let soil = get(c, ground);
        if id == SUGARCANE {
            // WorldFeatureSugarCane checks air + adjacent water, then draws height
            // BEFORE checking whether the soil can sustain sugarcane.
            if !neighbors(ground).any(|q| is_water(get(c, q))) {
                continue;
            }
            let bound = r.next_int_bounded(if tall_cane { 10 } else { 3 }) + 1;
            let min = if tall_cane { 5 } else { 2 };
            let layers = min + r.next_int_bounded(bound);
            for dy in 0..layers {
                let q = p + IVec3::Y * dy;
                if cane_can_stay(c, q) {
                    set(c, q, SUGARCANE);
                }
            }
            continue;
        }
        let valid = match id {
            OVERLAY_PEBBLES => matches!(
                soil,
                GRASS
                    | SAND
                    | DIRT
                    | SANDSTONE
                    | DIRT_SCORCHED
                    | DIRT_SCORCHED_RICH
                    | GRASS_SCORCHED
            ),
            PUMPKIN => soil == GRASS,
            _ => can_stay(c, p, id),
        };
        if !valid {
            continue;
        }
        let (block, meta) = match id {
            // GEN-13 to GEN-15: only `ChunkDecoratorOverworld` asks for varied stacks.
            330..=335 if c.world_type.modern_overworld() => (
                id,
                32 * match r.next_int_bounded(15) {
                    0..8 => 0,
                    8..12 => 1,
                    12..14 => 2,
                    _ => 3,
                },
            ),
            OVERLAY_PEBBLES => (
                id,
                match r.next_int_bounded(18) {
                    0..8 => 0,
                    8..14 => 1,
                    _ => 2,
                },
            ),
            PUMPKIN if r.next_int_bounded(50) == 0 => (791, r.next_int_bounded(4) as u8),
            _ => (id, 0),
        };
        c.put(p, block, meta);
        if block == PUMPKIN {
            c.notify_neighbors(p);
        }
    }
}

fn sponge(c: &mut Area, r: &mut JavaRandom) {
    let x = 8 + r.next_int_bounded(16);
    let z = 8 + r.next_int_bounded(16);
    let mut y = height_value(c, x, z);
    if get(c, IVec3::new(x, y - 1, z)) != FLUID_WATER_STILL {
        return;
    }
    for _ in 0..16 {
        let px = x + offset(r, 8);
        let pz = z + offset(r, 8);
        while get(c, IVec3::new(px, y - 1, pz)) == FLUID_WATER_STILL {
            y -= 1;
        }
        let p = IVec3::new(px, y, pz);
        if matches!(get(c, p - IVec3::Y), SAND | DIRT) && get(c, p + IVec3::Y) != AIR {
            c.set_notify(p, SPONGE_WET);
        }
    }
}

fn spring_attempts(r: &mut JavaRandom, height: i32) {
    // WorldFeatureLiquid requires the same upper neighbor to be both stone
    // and cobbled netherrack. Selecting the position still advances the RNG.
    for attempt in 0..70 {
        r.next_int_bounded(16);
        let mut bound = if attempt < 50 {
            r.next_int_bounded(height - height / 16) + height / 16
        } else {
            r.next_int_bounded(height - height / 8) + height / 16
        };
        if attempt >= 50 {
            bound = r.next_int_bounded(bound) + height / 16;
        }
        r.next_int_bounded(bound);
        r.next_int_bounded(16);
    }
}

pub(super) fn populate(c: &mut Area, r: &mut JavaRandom, h: i32, b: i8) {
    let (grass, blue, orange, yellow, meadow, heather) = match b {
        FOREST => (2, 2, 0, 2, 0, 0),
        SWAMPLAND => (4, 3, 0, 2, 0, 0),
        RAINFOREST => (10, 4, 0, 0, 0, 0),
        BIRCH_FOREST => (2, 0, 0, 0, 3, 0),
        SEASONAL_FOREST => (2, 0, 0, 0, 1, 0),
        TAIGA => (1, 0, 0, 2, 0, 1),
        BOREAL_FOREST => (5, 0, 0, 0, 0, 2),
        MEADOW => (2, 0, 0, 0, 0, 3),
        SHRUBLAND => (0, 0, 0, 0, 0, 1),
        GRASSLANDS => (8, 0, 1, 0, 0, 0),
        PLAINS => (0, 0, 5, 3, 0, 0),
        OUTBACK | OUTBACK_GRASSY => (0, 0, 3, 2, 0, 0),
        CAATINGA | CAATINGA_PLAINS => (if b == CAATINGA { 2 } else { 0 }, 3, 5, 5, 0, 0),
        _ => (0, 0, 0, 0, 0, 0),
    };
    if b == RAINFOREST {
        scatter_patch(c, r, h, h, &[SUGARCANE], 20, true);
    }
    for _ in 0..meadow {
        scatter(c, r, h, &[FLOWER_YELLOW, FLOWER_PINK, FLOWER_RED], 128);
    }
    for _ in 0..heather {
        let mut flower = if r.next_int_bounded(12) == 0 {
            FLOWER_RED
        } else {
            FLOWER_PURPLE
        };
        if r.next_int_bounded(6) == 0 {
            flower = FLOWER_YELLOW;
        }
        scatter(c, r, 256, &[flower], 128);
    }
    for (id, patches) in [
        (FLOWER_LIGHT_BLUE, blue),
        (FLOWER_ORANGE, orange),
        (FLOWER_YELLOW, yellow),
    ] {
        for _ in 0..patches {
            scatter(c, r, h, &[id], 64);
        }
    }
    for _ in 0..grass {
        let fern = matches!(b, RAINFOREST | SWAMPLAND | BOREAL_FOREST | TAIGA)
            && r.next_int_bounded(3) != 0;
        scatter(
            c,
            r,
            h,
            &[if fern { TALLGRASS_FERN } else { TALLGRASS }],
            128,
        );
    }
    if matches!(b, OUTBACK | OUTBACK_GRASSY) {
        for _ in 0..2 {
            scatter(c, r, h, &[SPINIFEX], 64);
        }
    }
    let arid = matches!(b, DESERT | CAATINGA | CAATINGA_PLAINS);
    if arid {
        for _ in 0..if b == DESERT { 2 } else { 1 } {
            scatter(c, r, h, &[DEADBUSH], 4);
        }
    }
    if r.next_int_bounded(2) == 0 {
        scatter(c, r, h, &[FLOWER_RED], 64);
    }
    if r.next_int_bounded(4) == 0 {
        scatter(c, r, h, &[MUSHROOM_BROWN], 64);
    }
    if r.next_int_bounded(8) == 0 {
        scatter(c, r, h, &[MUSHROOM_RED], 64);
    }
    if r.next_int_bounded(5) == 0 {
        scatter(c, r, h, &[SUGARCANE], 20);
    }
    if r.next_int_bounded(128) == 0 {
        scatter(c, r, h, &[PUMPKIN], 64);
    }
    if r.next_int_bounded(64) == 0 {
        sponge(c, r);
    }
    if arid {
        for _ in 0..10 {
            scatter(c, r, h, &[CACTUS], 10);
        }
    }
    spring_attempts(r, h);
    let pebbles = match b {
        FOREST | SWAMPLAND | GRASSLANDS | OUTBACK | OUTBACK_GRASSY => 2,
        PLAINS | SHRUBLAND => 3,
        DESERT | CAATINGA | CAATINGA_PLAINS => 5,
        _ => 0,
    };
    for _ in 0..pebbles {
        scatter(c, r, h, &[OVERLAY_PEBBLES], 16);
    }
}
