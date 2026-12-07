use super::*;

fn descend(c: &Area, mut p: IVec3, limit: i32) -> IVec3 {
    let bottom = (p.y - limit).max(0);
    while p.y > bottom && get(c, p) == AIR {
        p.y -= 1;
    }
    p
}
fn terrace(c: &mut Area, r: &mut JavaRandom, fluid: u16, wall: u16, minimum: i32, variation: i32) {
    let x = 8 + r.next_int_bounded(16);
    let z = 8 + r.next_int_bounded(16);
    let radius = minimum + r.next_int_bounded(variation);
    let x = x + r.next_int_bounded(8);
    let z = z + r.next_int_bounded(8);
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            let d = dx * dx + dz * dz;
            if d > radius * radius {
                continue;
            }
            for y in (101..256).rev() {
                let p = IVec3::new(x + dx, y, z + dz);
                if !nether_surface(get(c, p)) || get(c, p + IVec3::Y) != AIR {
                    continue;
                }
                c.set_notify(p, wall);
                if d <= (radius - 1) * (radius - 1)
                    && neighbors(p).chain([p - IVec3::Y]).all(|q| get(c, q) != AIR)
                {
                    c.set_notify(p, fluid);
                }
            }
        }
    }
}

fn magma_boulder(c: &mut Area, r: &mut JavaRandom, p: IVec3) {
    let p = descend(c, p, 512);
    let round_base = r.next_int_bounded(2) == 0;
    for dx in -2..2 {
        for dz in -2..2 {
            for dy in -2..2 {
                let b = get(c, p + IVec3::new(dx, dy, dz));
                if b != AIR && !nether_surface(b) {
                    return;
                }
            }
        }
    }
    for dy in 0..3 {
        for dx in -1i32..=1 {
            for dz in -1i32..=1 {
                if dx.abs() + dz.abs() < 2 || dy == 1 || (dy == 0 && round_base) {
                    set(c, p + IVec3::new(dx, dy, dz), 801);
                }
            }
        }
    }
    for dx in -2..2 {
        for dz in -2..2 {
            for dy in -4..4 {
                let q = p + IVec3::new(dx, dy, dz);
                if get(c, q) != AIR && r.next_int_bounded(8) == 0 {
                    set(c, q, 420);
                }
            }
        }
    }
    set(c, p + IVec3::Y, 436);
}
fn floor_vent(c: &mut Area, r: &mut JavaRandom, p: IVec3) {
    let p = descend(
        c,
        p + IVec3::new(r.next_int_bounded(8), 0, r.next_int_bounded(8)),
        512,
    );
    let above = p + IVec3::Y;
    if !nether_surface(get(c, p))
        || get(c, above) != AIR
        || neighbors(above).any(|q| get(c, q) != AIR)
    {
        return;
    }
    let radius = 1 + r.next_int_bounded(2);
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            if dx * dx + dz * dz > radius * radius {
                continue;
            }
            for dy in (0..4).map(|i| -i) {
                let q = p + IVec3::new(dx, dy, dz);
                if !nether_surface(get(c, q)) {
                    continue;
                }
                let block = if p == q {
                    1025
                } else if r.next_int_bounded(4) != 0 {
                    BASALT
                } else {
                    if r.next_int_bounded(20) != 0 {
                        continue;
                    }
                    if dy == 0 && get(c, q + IVec3::Y) == AIR {
                        1025
                    } else {
                        BASALT
                    }
                };
                c.set_notify(q, block);
            }
        }
    }
}
fn spire(c: &mut Area, r: &mut JavaRandom, mut p: IVec3, block: u16, floor: bool) {
    if floor {
        if get(c, p) != AIR {
            return;
        }
        p = descend(c, p, 64);
        if !nether_surface(get(c, p)) {
            return;
        }
        for dx in 0..2 {
            for dz in 0..2 {
                for dy in 1..5 {
                    if get(c, p + IVec3::new(dx, dy, dz)) != AIR {
                        return;
                    }
                }
            }
        }
    } else {
        while p.y < 245 && get(c, p) == AIR {
            p.y += 1;
        }
        for dx in -3..3 {
            for dz in -3..3 {
                for dy in -8..=-3 {
                    let b = get(c, p + IVec3::new(dx, dy, dz));
                    if b != AIR && !nether_surface(b) {
                        return;
                    }
                }
            }
        }
    }
    let sign = if floor { 1 } else { -1 };
    let mut tallest = IVec3::ZERO;
    let pick = |r: &mut JavaRandom| {
        if block == 800 && r.next_int_bounded(2) == 0 {
            803
        } else {
            block
        }
    };
    for dx in 0..2 {
        for dz in 0..2 {
            let length = 4 + r.next_int_bounded(6);
            if length > tallest.y {
                tallest = IVec3::new(dx, length, dz);
            }
            for dy in 0..length {
                let q = p + IVec3::new(dx, sign * dy, dz);
                if !floor && get(c, q) == BEDROCK {
                    continue;
                }
                let id = if floor && dy < length / 3 && r.next_int_bounded(2) == 0 {
                    421
                } else {
                    pick(r)
                };
                set(c, q, id);
            }
        }
    }
    for dy in 0..2 {
        let tip = p + IVec3::new(tallest.x, sign * (tallest.y + dy), tallest.z);
        set(c, tip, if floor { 1025 } else { pick(r) });
    }
}
pub(super) fn populate(c: &mut Area, seed: i64, biome: i8) {
    if biome == VOLCANIC {
        // Two separate terrace registrations share a key with the magma boulder.
        for name in ["lava_pool_terrace", "boulder_magma"] {
            let mut r = stream(seed, name);
            if r.next_int_bounded(3) == 0 {
                terrace(c, &mut r, FLUID_LAVA_STILL, 1086, 4, 4);
            }
        }
        let mut r = stream(seed, "boulder_magma");
        for _ in 0..2 {
            let p = position(&mut r, 100, 248);
            magma_boulder(c, &mut r, p);
        }
    }
    if biome == SULFUR_POOLS {
        let mut r = stream(seed, "sulfur_pool_terrace");
        for _ in 0..3 {
            terrace(c, &mut r, 1062, 1085, 6, 6);
        }
    }
    if matches!(biome, VOLCANIC | SULFUR_POOLS) {
        let mut r = stream(seed, "floor_vent");
        for _ in 0..12 {
            let p = position(&mut r, 100, 248);
            floor_vent(c, &mut r, p);
        }
    }
    if biome == VOLCANIC {
        let mut r = stream(seed, "volcanic_islands_spire");
        for _ in 0..8 {
            let p = position(&mut r, 100, 248);
            spire(c, &mut r, p, BASALT, true);
        }
    }
    let (name, block) = match biome {
        VOLCANIC => ("volcano_roof_spire", 1086),
        CRAG | SHELF => ("nether_roof_spire", 800),
        SULFUR_POOLS => ("sulfur_roof_spire", 1098),
        OLD_WORLD => ("oldworld_roof_spire", 6),
        _ => return,
    };
    let mut r = stream(seed, name);
    for _ in 0..2 {
        let p = position(&mut r, 100, 248);
        spire(c, &mut r, p, block, false);
    }
}
pub(super) fn scatter(c: &mut Area, seed: i64, biome: i8) {
    for (key, enabled, count, block) in [
        ("scatter_bone_pile", true, 8, 1030),
        (
            "scatter_boulder_magmatic",
            matches!(biome, VOLCANIC | CRAG | SHELF),
            8,
            1060,
        ),
        (
            "scatter_boulder_magmatic_sparce",
            matches!(biome, CRYSTAL_FOREST | CRYSTAL_PLAINS),
            4,
            1060,
        ),
        ("scatter_boulder_sulfuric", biome == SULFUR_POOLS, 24, 1061),
    ] {
        if !enabled {
            continue;
        }
        let mut r = stream(seed, key);
        for _ in 0..count {
            let p = descend(c, position(&mut r, 100, 248), 96);
            let soil = get(c, p);
            if p.y <= 0
                || !inside(p)
                || matches!(soil, AIR | 821 | 825 | 826 | 270..=273)
                || get(c, p + IVec3::Y) != AIR
            {
                continue;
            }
            if block == 1030
                && (soil == OBSIDIAN || (matches!(soil, 723 | 741) && r.next_int_bounded(8) != 0))
            {
                continue;
            }
            set(c, p + IVec3::Y, block);
        }
    }
    let mut r = stream(seed, "patch_soul_catcher");
    for _ in 0..8 {
        let p = descend(c, position(&mut r, 100, 248), 512);
        if p.y <= 0 {
            continue;
        }
        for _ in 0..if get(c, p) == 810 { 28 } else { 6 } {
            let mut offset = |n| r.next_int_bounded(n) - r.next_int_bounded(n);
            let q = p + IVec3::new(offset(3), 1 + offset(2), offset(3));
            if get(c, q) != AIR {
                continue;
            }
            let soil = get(c, q - IVec3::Y);
            if soil == OBSIDIAN || (soil != 810 && r.next_int_bounded(5) != 0) {
                continue;
            }
            if nether_surface(soil) || soil == 810 {
                set(c, q, 1031);
            }
        }
    }
}
