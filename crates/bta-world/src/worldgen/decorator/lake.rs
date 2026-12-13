use super::*;

/// Intersecting ellipsoids occupy the inner 14 x 6 x 14 cells. Validate their
/// entire shell before cutting the upper cavity or filling the lower half.
pub(super) fn place(c: &mut Area, r: &mut JavaRandom, fluid: u16, start: IVec3) {
    let mut origin = start;

    while origin.y > 0 && get(c, origin) == AIR {
        origin.y -= 1;
    }
    origin.y -= 4;

    let mut cavity = [false; 2048];
    let index = |p: IVec3| ((p.x * 16 + p.z) * 8 + p.y) as usize;
    let ellipsoids = 4 + r.next_int_bounded(4);
    for _ in 0..ellipsoids {
        let size = glam::DVec3::new(
            r.next_double() * 6. + 3.,
            r.next_double() * 4. + 2.,
            r.next_double() * 6. + 3.,
        );
        let center = glam::DVec3::new(
            r.next_double() * (14. - size.x) + 1.,
            r.next_double() * (4. - size.y) + 2.,
            r.next_double() * (14. - size.z) + 1.,
        ) + size * 0.5;
        for x in 1..15 {
            for z in 1..15 {
                for y in 1..7 {
                    let p = IVec3::new(x, y, z);
                    if ((p.as_dvec3() - center) / (size * 0.5)).length_squared() < 1. {
                        cavity[index(p)] = true;
                    }
                }
            }
        }
    }
    let points = || {
        (0..16).flat_map(|x| (0..16).flat_map(move |z| (0..8).map(move |y| IVec3::new(x, y, z))))
    };
    let edge = |p| {
        !cavity[index(p)]
            && neighbors(p).chain([p + IVec3::Y, p - IVec3::Y]).any(|q| {
                (0..16).contains(&q.x)
                    && (0..16).contains(&q.z)
                    && (0..8).contains(&q.y)
                    && cavity[index(q)]
            })
    };
    if points().filter(|&p| edge(p)).any(|p| {
        let block = get(c, origin + p);
        block == ICE
            || (p.y >= 4 && traits::is_fluid(block))
            || (p.y < 4 && block != fluid && !traits::has(block, traits::SOLID))
    }) {
        return;
    }
    for p in points() {
        let q = origin + p;
        if get(c, q) == BEDROCK {
            continue;
        }
        if cavity[index(p)] {
            c.set_notify(q, if p.y < 4 { fluid } else { AIR });
        }
    }
    // WorldFeatureLake checks skylight after the whole cavity has been cut.
    // Its immediately updated sky column can expose dirt below the original surface.
    if c.world_type.has_sky() {
        for p in points().filter(|&p| p.y >= 4 && cavity[index(p)]) {
            let q = origin + p;
            let below = q - IVec3::Y;
            if get(c, below) == DIRT && c.saved_sky(q) > 0 {
                set(c, below, GRASS);
            }
        }
    }
    if fluid == FLUID_LAVA_STILL {
        for p in points().filter(|&p| edge(p)) {
            let q = origin + p;
            if (p.y < 4 || r.next_boolean())
                && get(c, q) != BEDROCK
                && traits::has(get(c, q), traits::SOLID)
            {
                set(c, q, if c.world_type.is_nether() { 800 } else { STONE });
            }
        }
    }
}
pub(super) fn populate(c: &mut Area, r: &mut JavaRandom, b: i8, height: i32) {
    if matches!(b, SWAMPLAND | SWAMPLAND_MUDDY) {
        // ChunkDecoratorOverworld swamp_water: World.getHeightValue picks the
        // column, then neighbors must be solid or water and the floor solid.
        let solid = |id| traits::has(id, traits::SOLID);
        let mut swamp_rng = r.clone();
        for x in 0..16 {
            for z in 0..16 {
                let p = IVec3::new(x, height_value(c, x, z) - 1, z);
                if get(c, p) == GRASS
                    && swamp_rng.next_float() < 0.5
                    && neighbors(p).all(|q| solid(get(c, q)) || is_water(get(c, q)))
                    && solid(get(c, p - IVec3::Y))
                {
                    set(c, p, FLUID_WATER_STILL);
                    set(c, p + IVec3::Y, AIR);
                }
            }
        }
    }
    if b != DESERT && r.next_int_bounded(if b == SWAMPLAND { 2 } else { 4 }) == 0 {
        let x = r.next_int_bounded(16);
        let y = r.next_int_bounded(height);
        let z = r.next_int_bounded(16);
        place(
            c,
            r,
            if matches!(b, TUNDRA | TAIGA) {
                ICE
            } else {
                FLUID_WATER_STILL
            },
            IVec3::new(x, y, z),
        );
    }
    if r.next_int_bounded(8) == 0 {
        let x = r.next_int_bounded(16);
        let bound = r.next_int_bounded(height - height / 16) + height / 16;
        let y = r.next_int_bounded(bound);
        let z = r.next_int_bounded(16);
        if y < height / 2 || r.next_int_bounded(10) == 0 {
            place(c, r, FLUID_LAVA_STILL, IVec3::new(x, y, z));
        }
    }
}
