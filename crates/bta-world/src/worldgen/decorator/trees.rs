use super::*;
use glam::IVec3;

enum Crown {
    Round,
    TallBirch,
    Branches,
    Eucalyptus,
    Pine,
    TallPine,
    Swamp,
    Shrub,
    Palm,
}
struct Tree {
    log: u16,
    leaf: u16,
    height: i32,
    crown: Crown,
}
fn species(b: i8, r: &mut JavaRandom) -> Tree {
    use Crown::*;
    let (log, leaf, h, crown) = match b {
        BIRCH_FOREST if r.next_int_bounded(10) == 0 => (LOG_BIRCH, LEAVES_BIRCH, 10, TallBirch),
        BIRCH_FOREST => (LOG_BIRCH, LEAVES_BIRCH, 8, Round),
        FOREST if r.next_int_bounded(5) == 0 => (LOG_BIRCH, LEAVES_BIRCH, 5, Round),
        FOREST if r.next_int_bounded(3) == 0 => (LOG_OAK, LEAVES_OAK, 5, Branches),
        FOREST if r.next_int_bounded(25) == 0 => (LOG_OAK_MOSSY, LEAVES_OAK, 4, Round),
        SEASONAL_FOREST if r.next_int_bounded(3) == 0 => (
            LOG_OAK,
            LEAVES_OAK,
            4,
            if r.next_boolean() { Round } else { Branches },
        ),
        SEASONAL_FOREST => (
            LOG_CHERRY,
            LEAVES_CHERRY,
            4,
            if r.next_int_bounded(3) == 0 {
                Branches
            } else {
                Round
            },
        ),
        TAIGA if r.next_int_bounded(3) == 0 => (LOG_PINE, LEAVES_PINE, 7, TallPine),
        TAIGA | BOREAL_FOREST => (LOG_PINE, LEAVES_PINE, 10, Pine),
        OUTBACK | OUTBACK_GRASSY | PLAINS => (LOG_EUCALYPTUS, LEAVES_EUCALYPTUS, 12, Eucalyptus),
        SWAMPLAND | SWAMPLAND_MUDDY => (LOG_OAK_MOSSY, LEAVES_OAK, 6, Swamp),
        SHRUBLAND => (LOG_OAK, LEAVES_SHRUB, 1, Shrub),
        DESERT => (
            LOG_PALM,
            LEAVES_PALM,
            if r.next_int_bounded(10) == 0 { 11 } else { 7 },
            Palm,
        ),
        CAATINGA | CAATINGA_PLAINS if r.next_int_bounded(3) != 0 => {
            (LOG_OAK, LEAVES_THORN, 1, Shrub)
        }
        CAATINGA | CAATINGA_PLAINS => (LOG_THORN, LEAVES_THORN, 4, Branches),
        RAINFOREST if r.next_int_bounded(1000) == 0 => {
            (LOG_OAK, LEAVES_OAK, 30 + r.next_int_bounded(30), Branches)
        }
        RAINFOREST if r.next_int_bounded(10) == 0 => (LOG_PALM, LEAVES_PALM, 11, Palm),
        RAINFOREST if r.next_int_bounded(3) == 0 => (
            if r.next_int_bounded(10) == 0 {
                LOG_OAK_MOSSY
            } else {
                LOG_OAK
            },
            LEAVES_OAK,
            10,
            Branches,
        ),
        RAINFOREST if r.next_int_bounded(5) == 0 => (LOG_OAK, LEAVES_SHRUB, 1, Shrub),
        RAINFOREST if r.next_int_bounded(10) == 0 => (LOG_OAK_MOSSY, LEAVES_CACAO, 4, Round),
        RAINFOREST => (LOG_OAK, LEAVES_OAK, 6, Round),
        FOREST => (LOG_OAK, LEAVES_OAK, 4, Round),
        _ if r.next_int_bounded(10) == 0 => (LOG_OAK, LEAVES_OAK, 5, Branches),
        _ => (LOG_OAK, LEAVES_OAK, 4, Round),
    };
    let height = h + match crown {
        TallPine | TallBirch => r.next_int_bounded(5),
        Palm if h >= 11 => r.next_int_bounded(7),
        Pine => r.next_int_bounded(2) + r.next_int_bounded(4),
        Eucalyptus | Swamp => r.next_int_bounded(4),
        Branches => r.next_int_bounded(12),
        Shrub => 0,
        _ => r.next_int_bounded(3),
    };
    Tree {
        log,
        leaf,
        height,
        crown,
    }
}

fn leaves(c: &mut Area, p: IVec3, id: u16) {
    if get(c, p) == AIR {
        set(c, p, id);
    }
}
fn branch(c: &mut Area, a: IVec3, b: IVec3, id: u16) {
    let n = (b - a).abs().max_element().max(1);
    for i in 0..=n {
        let p = (a.as_dvec3() + (b - a).as_dvec3() * (f64::from(i) / f64::from(n)) + 0.5)
            .floor()
            .as_ivec3();
        if matches!(get(c, p), AIR | 290..=300) {
            set(c, p, id);
        }
    }
}
fn branching(c: &mut Area, p: IVec3, t: &Tree, r: &mut JavaRandom) {
    let eucalyptus = matches!(t.crown, Crown::Eucalyptus);
    let h = t.height;
    let trunk = (f64::from(h) * if eucalyptus { 0.381 } else { 0.6 }) as i32;
    let density = if eucalyptus { 7. } else { 13. };
    let clusters = (1.4 + (f64::from(h) / density).powi(2)) as usize;
    let mut nodes = vec![(p + IVec3::Y * (h - 5), trunk)];
    for y in ((h * 3 / 10)..=h - 5).rev() {
        let spread = (f64::from(y * (h - y))).sqrt() * 0.5;
        for _ in 0..clusters {
            let distance = spread * (f64::from(r.next_float()) + 0.328);
            let angle = f64::from(r.next_float()) * std::f64::consts::TAU;
            let (dx, dz) = angle.sin_cos();
            let node = p + IVec3::new(
                (distance * dx).round() as i32,
                y - 1,
                (distance * dz).round() as i32,
            );
            if (0..5).all(|i| matches!(get(c, node + IVec3::Y * i), AIR | 290..=300)) {
                nodes.push((node, trunk.min((f64::from(y - 1) - distance * 0.4) as i32)));
            }
        }
    }
    for (node, from) in nodes {
        for dy in 0..5 {
            let radius = if dy == 0 || dy == 4 { 2. } else { 3. };
            for dx in -3i32..=3 {
                for dz in -3i32..=3 {
                    if (f64::from(dx.abs()) + 0.5).hypot(f64::from(dz.abs()) + 0.5) <= radius {
                        leaves(c, node + IVec3::new(dx, dy, dz), t.leaf);
                    }
                }
            }
        }
        if from >= h / 5 {
            branch(c, p + IVec3::Y * from, node, t.log);
        }
    }
    branch(c, p, p + IVec3::Y * trunk, t.log);
}
fn grow(c: &mut Area, mut p: IVec3, t: Tree, r: &mut JavaRandom, height: i32) {
    use Crown::*;
    let mut sink = 0;
    while matches!(t.crown, Swamp) && get(c, p - IVec3::Y) == FLUID_WATER_STILL && sink < 4 {
        p.y -= 1;
        sink += 1;
    }
    let ground = get(c, p - IVec3::Y);
    if !(matches!(
        ground,
        GRASS | DIRT | GRASS_SCORCHED | DIRT_SCORCHED | DIRT_SCORCHED_RICH | MUD | MUD_BAKED
    ) || matches!(t.crown, Palm)
        && ground == SAND
        && neighbors(p - IVec3::Y).any(|q| is_water(get(c, q))))
    {
        return;
    }
    let h = t.height + sink;
    if p.y < 1
        || p.y + h + 1 >= height
        || !(sink..=h).all(|i| matches!(get(c, p + IVec3::Y * i), AIR | 290..=300))
    {
        return;
    }
    if matches!(ground, GRASS | GRASS_SCORCHED) {
        set(
            c,
            p - IVec3::Y,
            if ground == GRASS { DIRT } else { DIRT_SCORCHED },
        );
    }
    let top = p + IVec3::Y * h;
    let mut trunk = h;
    match t.crown {
        Branches | Eucalyptus => {
            branching(c, p, &t, r);
            return;
        }
        Pine | TallPine => {
            let tall = matches!(t.crown, TallPine);
            let bare = if tall {
                h - r.next_int_bounded(2) - 3
            } else {
                1 + r.next_int_bounded(2)
            };
            let max = if tall {
                1 + r.next_int_bounded(h - bare + 1)
            } else {
                2 + r.next_int_bounded(2)
            };
            let mut radius = if tall { 0 } else { r.next_int_bounded(2) };
            let (mut cap, mut reset) = (1, 0);
            for dy in (bare..=h).rev() {
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        if radius == 0 || dx.abs() != radius || dz.abs() != radius {
                            leaves(c, p + IVec3::new(dx, dy, dz), t.leaf);
                        }
                    }
                }
                if tall {
                    if radius >= 1 && dy == bare + 1 {
                        radius -= 1;
                    } else {
                        radius = (radius + 1).min(max);
                    }
                } else if radius >= cap {
                    radius = reset;
                    reset = 1;
                    cap = (cap + 1).min(max);
                } else {
                    radius += 1;
                }
            }
            trunk -= if tall { 1 } else { r.next_int_bounded(3) };
        }
        Palm => {
            let exponent = r.next_float() * 0.5 + 1.5;
            let bend = r.next_float() * if h >= 11 { 5. } else { 3. } + 2.;
            let dir =
                [IVec3::NEG_Z, IVec3::X, IVec3::Z, IVec3::NEG_X][r.next_int_bounded(4) as usize];
            let clear = |q| matches!(get(c,q),AIR|280..=300|310..=335);
            let mut logs: Vec<_> = (0..h)
                .map(|i| {
                    p + IVec3::Y * i
                        + dir
                            * (f64::from(i as f32 / h as f32).powf(exponent.into())
                                * f64::from(bend))
                            .floor() as i32
                })
                .take_while(|&q| clear(q))
                .collect();
            while logs.last().is_some_and(|&q| {
                (-2..=2)
                    .any(|x| (-2..=2).any(|y| (-2..=2).any(|z| !clear(q + IVec3::new(x, y, z)))))
            }) {
                logs.pop();
            }
            if logs.len() as i32 <= 6.min(h - 2) {
                return;
            }
            let top = *logs.last().unwrap();
            let length = if logs.len() >= 10 { 5 } else { 4 };
            for q in logs {
                set(c, q, t.log);
            }
            let phase = r.next_float() * 60.;
            for upper in [false, true] {
                for i in 0..6 {
                    let theta = f64::from(phase + 60. * i as f32 + if upper { 30. } else { 0. })
                        .to_radians();
                    let mut line = Vec::new();
                    for j in 0..2 * length {
                        let scale = j as f32 / (2 * length) as f32;
                        let dx =
                            ((theta.sin() * f64::from(length)) as f32 * scale + 0.5).floor() as i32;
                        let dz = ((-theta.cos() * f64::from(length)) as f32 * scale + 0.5).floor()
                            as i32;
                        let q = IVec3::new(dx, 0, dz);
                        if line.last() != Some(&q) {
                            line.push(q);
                        }
                    }
                    for (j, q) in line.iter().enumerate() {
                        let last = j + 1 == line.len();
                        let dy = if upper {
                            1 + i32::from(j > 1 && !last)
                        } else {
                            i32::from(j == 0) - i32::from(last)
                        };
                        leaves(c, top + *q + IVec3::Y * dy, t.leaf);
                    }
                }
            }
            return;
        }
        Round | TallBirch | Shrub | Swamp => {
            let shrub = matches!(t.crown, Shrub);
            let swamp = matches!(t.crown, Swamp);
            for dy in (if shrub { -1 } else { -3 })..=0 {
                let radius = 1 + i32::from(swamp) - dy / 2 + i32::from(shrub && dy < 0);
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        if dx.abs() == radius
                            && dz.abs() == radius
                            && (shrub || r.next_int_bounded(2) == 0 || dy == 0)
                        {
                            continue;
                        }
                        let at = top + IVec3::new(dx, dy, dz);
                        leaves(
                            c,
                            at,
                            if t.leaf == LEAVES_CHERRY && r.next_int_bounded(5) == 0 {
                                297
                            } else {
                                t.leaf
                            },
                        );
                        if swamp && r.next_int_bounded(5) == 0 {
                            for i in 1..r.next_int_bounded(5) {
                                leaves(c, at - IVec3::Y * i, t.leaf);
                            }
                        }
                    }
                }
            }
        }
    }
    for dy in 0..trunk {
        set(c, p + IVec3::Y * dy, t.log);
    }
    if matches!(t.crown, TallBirch) {
        for i in 0..1 + r.next_int_bounded(2) {
            let dy = r.next_int_bounded(h / (i + 1)).clamp(3, h - 5);
            let x_axis = r.next_int_bounded(2) == 0;
            let sign = r.next_int_bounded(2) * 2 - 1;
            let q = p
                + IVec3::Y * dy
                + if x_axis {
                    IVec3::X * sign
                } else {
                    IVec3::Z * sign
                };
            c.put(q, t.log, if x_axis { 2 } else { 1 });
            if r.next_int_bounded(10) == 0 && get(c, q + IVec3::Y) == AIR {
                set(c, q + IVec3::Y, MUSHROOM_BROWN);
            }
        }
    }
}

pub(super) fn place(c: &mut Area, r: &mut JavaRandom, height: i32, noise: f64, b: i8) {
    let density = ((noise / 8. + r.next_double() * 4. + 4.) / 3.) as i32;
    let bonus = i32::from(r.next_int_bounded(10) == 0);
    let count = bonus
        + match b {
            FOREST | TAIGA => density + 5,
            SHRUBLAND => density - 2,
            BIRCH_FOREST | CAATINGA | SWAMPLAND => density + 4,
            RAINFOREST => density + 10,
            SEASONAL_FOREST => density + 2,
            BOREAL_FOREST => density + 3,
            DESERT => density - bonus,
            OUTBACK_GRASSY => density,
            TUNDRA => -20,
            _ => 0,
        };
    for _ in 0..count {
        let x = r.next_int_bounded(16) + 8;
        let z = r.next_int_bounded(16) + 8;
        let p = IVec3::new(x, surface_y(c, x, z, height), z);
        let t = species(b, r);
        grow(c, p, t, r, height);
    }
}
