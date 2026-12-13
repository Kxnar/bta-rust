use super::*;
use glam::IVec3;

mod spooner;

enum Crown {
    Thorn,
    SpoonerRound,
    Round,
    TallBirch,
    Branches,
    Eucalyptus,
    Rainforest,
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
    branch_rng: Option<JavaRandom>,
}
fn select(b: i8, r: &mut JavaRandom) -> (u16, u16, i32, Crown) {
    use Crown::*;
    match b {
        LEGACY_FOREST if r.next_int_bounded(5) == 0 => (LOG_BIRCH, LEAVES_BIRCH, 5, Round),
        LEGACY_FOREST | LEGACY_RAINFOREST if r.next_int_bounded(3) == 0 => {
            (LOG_OAK, LEAVES_OAK, 5, Branches)
        }
        LEGACY_FOREST | LEGACY_RAINFOREST => (LOG_OAK, LEAVES_OAK, 4, Round),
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
        TAIGA | LEGACY_TAIGA if r.next_int_bounded(3) == 0 => (LOG_PINE, LEAVES_PINE, 7, TallPine),
        // `Biomes.OVERWORLD_MEADOW` shares `BiomeBorealForest.getTreeFeature` but
        // keeps its own identity in the decorator's tree-density calculation.
        TAIGA | LEGACY_TAIGA | BOREAL_FOREST | MEADOW => (LOG_PINE, LEAVES_PINE, 10, Pine),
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
        CAATINGA | CAATINGA_PLAINS => (LOG_THORN, LEAVES_THORN, 4, Thorn),
        RAINFOREST if r.next_int_bounded(1000) == 0 => (
            LOG_OAK,
            LEAVES_OAK,
            30 + r.next_int_bounded(30),
            SpoonerRound,
        ),
        RAINFOREST if r.next_int_bounded(10) == 0 => (LOG_PALM, LEAVES_PALM, 11, Palm),
        RAINFOREST if r.next_int_bounded(3) == 0 => (
            if r.next_int_bounded(10) == 0 {
                LOG_OAK_MOSSY
            } else {
                LOG_OAK
            },
            LEAVES_OAK,
            5,
            Rainforest,
        ),
        RAINFOREST if r.next_int_bounded(5) == 0 => (LOG_OAK, LEAVES_SHRUB, 1, Shrub),
        RAINFOREST if r.next_int_bounded(10) == 0 => (LOG_OAK_MOSSY, LEAVES_CACAO, 4, Round),
        RAINFOREST => (LOG_OAK, LEAVES_OAK, 6, Round),
        FOREST => (LOG_OAK, LEAVES_OAK, 4, Round),
        _ if r.next_int_bounded(10) == 0 => (LOG_OAK, LEAVES_OAK, 5, Branches),
        _ => (LOG_OAK, LEAVES_OAK, 4, Round),
    }
}
fn species(b: i8, r: &mut JavaRandom) -> Tree {
    use Crown::*;
    let (log, leaf, h, crown) = select(b, r);
    let mut branch_rng =
        matches!(crown, Branches | Eucalyptus | Rainforest).then(|| JavaRandom::new(r.next_long()));
    let height = h + match crown {
        TallPine | TallBirch => r.next_int_bounded(5),
        Palm | Thorn | SpoonerRound => 0,
        Pine => r.next_int_bounded(2) + r.next_int_bounded(4),
        Eucalyptus => branch_rng.as_mut().unwrap().next_int_bounded(4),
        Swamp => r.next_int_bounded(4),
        Branches | Rainforest => 5 - h + branch_rng.as_mut().unwrap().next_int_bounded(12),
        Shrub => 0,
        _ => r.next_int_bounded(3),
    };
    Tree {
        log,
        leaf,
        height,
        crown,
        branch_rng,
    }
}

fn leaves(c: &mut Area, p: IVec3, id: u16) {
    if Area::place_overwrites(get(c, p)) {
        if c.world_type.uses_retro_surface() {
            set(c, p, id);
        } else {
            c.set_notify(p, id);
        }
    }
}
fn line(a: IVec3, b: IVec3, round: bool) -> impl Iterator<Item = IVec3> {
    let delta = b - a;
    let steps = delta.abs().max_element();
    let stride = delta.as_dvec3() / f64::from(steps.max(1));
    (0..=steps).map(move |i| {
        (a.as_dvec3() + stride * f64::from(i) + if round { 0.5 } else { 0. })
            .floor()
            .as_ivec3()
    })
}

fn branching(c: &mut Area, p: IVec3, t: &Tree, r: &mut JavaRandom) {
    let eucalyptus = matches!(t.crown, Crown::Eucalyptus);
    let h = t.height;
    let (trunk_fraction, branch_slope, density, base) = if eucalyptus {
        (0.381, 0.381, 7., 1.381)
    } else {
        (0.6, 0.4, 13., 1.4)
    };
    let trunk = (f64::from(h) * trunk_fraction) as i32;
    let count = (base + (f64::from(h) / density).powi(2)) as usize;
    let layers = if !c.sapling_growth && c.world_type == crate::WorldType::OverworldBeta173 {
        4
    } else {
        5
    };
    let mut nodes = vec![(p + IVec3::Y * (h - layers), trunk)];
    let clear = |q| get(c, q) == AIR || get(c, q) == t.leaf;
    for layer in (0..=h - layers).rev() {
        if f64::from(layer) < f64::from(h) * 0.3 {
            break;
        }
        let spread = f64::from((f64::from(layer * (h - layer)).sqrt() as f32) * 0.5);
        for _ in 0..count {
            let distance = spread * (f64::from(r.next_float()) + 0.328);
            // Eucalyptus uses the literal 3.14159 in the Java generator.
            let pi = if eucalyptus || matches!(t.crown, Crown::Rainforest) {
                314159. / 100000.
            } else {
                std::f64::consts::PI
            };
            let angle = f64::from(r.next_float()) * 2. * pi;
            let dx = (angle.sin() * distance + 0.5).floor() as i32;
            let dz = (angle.cos() * distance + 0.5).floor() as i32;
            let node = p + IVec3::new(dx, layer - 1, dz);
            if !(0..=layers).all(|dy| clear(node + IVec3::Y * dy)) {
                continue;
            }
            let branch_y =
                (f64::from(node.y) - f64::from(dx).hypot(f64::from(dz)) * branch_slope) as i32;
            let from = trunk.min(branch_y - p.y);
            if line(p + IVec3::Y * from, node, false).all(clear) {
                nodes.push((node, from));
            }
        }
    }
    for &(node, _) in &nodes {
        for dy in 0..layers {
            let radius = if dy == 0 || dy == layers - 1 { 2. } else { 3. };
            for dx in -3i32..=3 {
                for dz in -3i32..=3 {
                    let x = f64::from(dx.abs()) + 0.5;
                    let z = f64::from(dz.abs()) + 0.5;
                    let metric = if eucalyptus {
                        x.powi(4) + z.powi(4)
                    } else {
                        x * x + z * z
                    };
                    if metric <= radius * radius {
                        let q = node + IVec3::new(dx, dy, dz);
                        if get(c, q) == AIR || get(c, q) == t.leaf {
                            c.set_notify(q, t.leaf);
                            if matches!(t.crown, Crown::Rainforest) && r.next_int_bounded(10) == 0 {
                                for i in 0..r.next_int_bounded(5) {
                                    leaves(c, q - IVec3::Y * i, t.leaf);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for q in line(p, p + IVec3::Y * trunk, true) {
        c.set_notify(q, t.log);
    }
    for (node, from) in nodes {
        if f64::from(from) >= f64::from(h) * 0.2 {
            for q in line(p + IVec3::Y * from, node, true) {
                c.set_notify(q, t.log);
            }
        }
    }
}
fn grow(c: &mut Area, mut p: IVec3, mut t: Tree, r: &mut JavaRandom, height: i32) {
    use Crown::*;
    // BTA constructs an unseeded Random for hanging leaves and algae.
    // Use an independent position seed so these details replay in native saves.
    let mut swamp_random = if matches!(t.crown, Swamp) {
        let world = c.world_pos(p);
        Some(JavaRandom::new(c.swamp_seeds.pop_front().unwrap_or_else(
            || super::super::chunk_seed(world.x, world.z) ^ i64::from(world.y),
        )))
    } else {
        None
    };
    if matches!(t.crown, Shrub | Swamp) {
        for dy in 0..=t.height + 1 {
            let radius = if matches!(t.crown, Shrub) || dy >= t.height - 1 {
                2
            } else {
                i32::from(dy > 0)
            };
            if (-radius..=radius).any(|dx| {
                (-radius..=radius).any(|dz| {
                    let block = get(c, p + IVec3::new(dx, dy, dz));
                    block != AIR && block != t.leaf
                })
            }) {
                return;
            }
        }
    }
    let mut sink = 0;
    while matches!(t.crown, Swamp) && get(c, p - IVec3::Y) == FLUID_WATER_STILL && sink < 4 {
        p.y -= 1;
        sink += 1;
    }
    let pine_shape = if matches!(t.crown, Pine | TallPine) {
        let tall = matches!(t.crown, TallPine);
        let bare = if tall {
            t.height - r.next_int_bounded(2) - 3
        } else {
            1 + r.next_int_bounded(2)
        };
        let max = if tall {
            1 + r.next_int_bounded(t.height - bare + 1)
        } else {
            2 + r.next_int_bounded(2)
        };
        for dy in 0..=t.height + 1 {
            let radius = if dy < bare { 0 } else { max };
            if (-radius..=radius).any(|dx| {
                (-radius..=radius).any(|dz| {
                    let b = get(c, p + IVec3::new(dx, dy, dz));
                    b != AIR && b != t.leaf
                })
            }) {
                return;
            }
        }
        Some((bare, max))
    } else {
        None
    };
    let ground = get(c, p - IVec3::Y);
    if c.sapling_growth
        && ground == DIRT_SCORCHED_RICH
        && matches!(t.crown, Pine | TallPine | Palm | Eucalyptus)
    {
        // This soil grows flowers but lacks BlockTags.GROWS_TREES.
        return;
    }
    if !(matches!(
        ground,
        GRASS | 201 | DIRT | GRASS_SCORCHED | DIRT_SCORCHED | DIRT_SCORCHED_RICH | MUD | MUD_BAKED
    ) || matches!(t.crown, Palm)
        && ground == SAND
        && (c.sapling_growth
            || (-1..=1).any(|x| (-1..=1).any(|z| is_water(get(c, p + IVec3::new(x, -1, z)))))))
    {
        return;
    }
    if matches!(t.crown, Thorn | SpoonerRound) {
        spooner::grow(c, r, p, &t);
        return;
    }
    // GEN-06: WorldFeatureTreeFancyRainforest.func_519_e calls onTreeGrown before
    // checking the trunk, so a blocked rainforest tree still turns grass into dirt.
    if matches!(t.crown, Rainforest) && matches!(ground, GRASS | 201 | GRASS_SCORCHED) {
        c.set_notify(
            p - IVec3::Y,
            if ground == GRASS_SCORCHED {
                DIRT_SCORCHED
            } else {
                DIRT
            },
        );
    }
    // The other fancy tree features validate the trunk before calling onTreeGrown.
    if matches!(t.crown, Branches | Eucalyptus | Rainforest)
        && let Some(y) = (0..t.height).find(|&dy| {
            let b = get(c, p + IVec3::Y * dy);
            b != AIR && b != t.leaf
        })
    {
        if y < 6 {
            return;
        }
        t.height = y;
    }
    if matches!(t.crown, Palm) {
        t.height += r.next_int_bounded(if t.height == 11 { 7 } else { 3 });
    }
    let h = t.height + sink;
    if p.y < 1
        || p.y + h + 1 >= height
        || (matches!(t.crown, Round | TallBirch)
            && !(0..=h + 1).all(|dy| {
                let radius = if dy >= h - 1 { 2 } else { i32::from(dy > 0) };
                (-radius..=radius).all(|x| {
                    (-radius..=radius).all(|z| {
                        let block = get(c, p + IVec3::new(x, dy, z));
                        block == AIR || block == t.leaf
                    })
                })
            }))
        || (!matches!(t.crown, Branches | Eucalyptus | Rainforest | Palm)
            && !(sink..=h).all(|i| matches!(get(c, p + IVec3::Y * i), AIR | 290..=300)))
    {
        return;
    }
    if !matches!(t.crown, Palm) && matches!(ground, GRASS | 201 | GRASS_SCORCHED) {
        c.set_notify(
            p - IVec3::Y,
            if ground != GRASS_SCORCHED {
                DIRT
            } else {
                DIRT_SCORCHED
            },
        );
    }
    if matches!(t.crown, Swamp) {
        c.set_notify(p - IVec3::Y, DIRT);
    }
    let top = p + IVec3::Y * h;
    let mut trunk = h;
    match t.crown {
        Thorn | SpoonerRound => unreachable!(),
        Branches | Eucalyptus | Rainforest => {
            let mut local = t.branch_rng.take().unwrap();
            branching(c, p, &t, &mut local);
            return;
        }
        Pine | TallPine => {
            let tall = matches!(t.crown, TallPine);
            let (bare, max) = pine_shape.unwrap();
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
            if matches!(ground, GRASS | 201 | GRASS_SCORCHED) {
                set(
                    c,
                    p - IVec3::Y,
                    if ground == GRASS_SCORCHED {
                        DIRT_SCORCHED
                    } else {
                        DIRT
                    },
                );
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
            for dy in (if shrub { -2 } else { -3 })..=0 {
                let radius = if shrub {
                    1 - (dy - 1) / 2
                } else {
                    1 + i32::from(swamp) - dy / 2
                };
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        if shrub && (c.world_pos(top).x + dx).abs() == radius && dz.abs() == radius
                        {
                            r.next_int_bounded(2);
                        }
                        if dx.abs() == radius
                            && dz.abs() == radius
                            && (shrub || r.next_int_bounded(2) == 0 || dy == 0)
                        {
                            continue;
                        }
                        let at = top + IVec3::new(dx, dy, dz);
                        if !Area::place_overwrites(get(c, at)) {
                            continue;
                        }
                        leaves(
                            c,
                            at,
                            if t.leaf == LEAVES_CHERRY && r.next_int_bounded(5) == 0 {
                                297
                            } else {
                                t.leaf
                            },
                        );
                        if let Some(local) = swamp_random.as_mut()
                            && get(c, at) == t.leaf
                            && local.next_int_bounded(5) == 0
                        {
                            for i in 1..local.next_int_bounded(5) {
                                let q = at - IVec3::Y * i;
                                if get(c, q) == AIR {
                                    set(c, q, t.leaf);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for dy in 0..trunk {
        // Only WorldFeatureTreeShrub places its log without notifying neighbors.
        if matches!(t.crown, Shrub) {
            set(c, p + IVec3::Y * dy, t.log);
        } else {
            c.set_notify(p + IVec3::Y * dy, t.log);
        }
    }
    if let Some(mut local) = swamp_random {
        for _ in 0..128 {
            let mut offset = || local.next_int_bounded(8) - local.next_int_bounded(8);
            let q = p + IVec3::new(offset(), sink - 1, offset());
            if get(c, q) == FLUID_WATER_STILL && get(c, q + IVec3::Y) == AIR {
                set(c, q + IVec3::Y, 324);
            }
        }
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
            LEGACY_FOREST | LEGACY_RAINFOREST | LEGACY_TAIGA | FOREST | TAIGA => density + 5,
            SHRUBLAND => density - 2,
            BIRCH_FOREST | CAATINGA | SWAMPLAND => density + 4,
            RAINFOREST => density + 10,
            LEGACY_SEASONAL_FOREST | SEASONAL_FOREST => density + 2,
            BOREAL_FOREST => density + 3,
            DESERT => density - bonus,
            OUTBACK_GRASSY => density,
            LEGACY_DESERT | LEGACY_TUNDRA | LEGACY_PLAINS | TUNDRA => -20,
            _ => 0,
        };
    let count = if c.world_type == crate::WorldType::OverworldWoods {
        50
    } else {
        count
    };
    for _ in 0..count {
        let x = r.next_int_bounded(16) + 8;
        let z = r.next_int_bounded(16) + 8;
        let p = IVec3::new(x, height_value(c, x, z, height), z);
        if c.world_type == crate::WorldType::OverworldBeta173 {
            // B173 initializes one feature, then draws a fresh feature to place.
            select(b, r);
        }
        let t = species(b, r);
        grow(c, p, t, r, height);
    }
}

pub(super) fn preset_trees(c: &mut Area, r: &mut JavaRandom, noise: f64, hell: bool) {
    let density = ((noise / 8. + r.next_double() * 4. + 4.) / 3.) as i32;
    let bonus = i32::from(r.next_int_bounded(10) == 0);
    let n = if hell {
        (density + bonus) / 2
    } else {
        density.max(0) + bonus
    };
    let fancy_retro = !hell && r.next_int_bounded(10) == 0;
    let mut retro_height = None;
    for _ in 0..n {
        let leaf = if !hell {
            291
        } else if r.next_int_bounded(1234) == 0 {
            LEAVES_OAK
        } else {
            AIR
        };
        let x = 8 + r.next_int_bounded(16);
        let z = 8 + r.next_int_bounded(16);
        let p = IVec3::new(x, height_value(c, x, z, 128), z);
        if fancy_retro || (hell && r.next_int_bounded(10) == 0) {
            let mut local = JavaRandom::new(r.next_long());
            let height = if hell {
                5 + local.next_int_bounded(12)
            } else {
                *retro_height.get_or_insert_with(|| 5 + local.next_int_bounded(12))
            };
            grow(
                c,
                p,
                Tree {
                    log: LOG_OAK,
                    leaf,
                    height,
                    crown: Crown::Branches,
                    branch_rng: Some(local),
                },
                r,
                128,
            );
        } else {
            let height = 4 + r.next_int_bounded(3);
            grow(
                c,
                p,
                Tree {
                    log: LOG_OAK,
                    leaf,
                    height,
                    crown: Crown::Round,
                    branch_rng: None,
                },
                r,
                128,
            );
        }
    }
}

pub(super) fn starter_oak(c: &mut Area, p: IVec3) {
    let mut r = JavaRandom::new(0);
    let t = Tree {
        log: LOG_OAK,
        leaf: LEAVES_OAK,
        height: 6 + r.next_int_bounded(3),
        crown: Crown::Round,
        branch_rng: None,
    };
    grow(c, p, t, &mut r, 256);
}

pub(super) fn sapling(area: &mut Area, p: IVec3, id: u16, r: &mut JavaRandom, limit: i32) {
    let (log, leaf, h, crown) = match id {
        310 => (LOG_OAK, LEAVES_OAK, 4, Crown::Round),
        311 => (LOG_OAK, 291, 4, Crown::Round),
        312 => {
            // A planted pine tries the bushy feature, then the tall feature
            // using the same Random if the first clearance check failed.
            for crown in [Crown::Pine, Crown::TallPine] {
                let height = if matches!(crown, Crown::Pine) {
                    10 + r.next_int_bounded(2) + r.next_int_bounded(4)
                } else {
                    7 + r.next_int_bounded(5)
                };
                grow(
                    area,
                    p,
                    Tree {
                        log: LOG_PINE,
                        leaf: LEAVES_PINE,
                        height,
                        crown,
                        branch_rng: None,
                    },
                    r,
                    limit,
                );
                if area.block(p) == LOG_PINE {
                    break;
                }
            }
            return;
        }
        313 => (LOG_BIRCH, LEAVES_BIRCH, 5, Crown::Round),
        314 => (LOG_CHERRY, LEAVES_CHERRY, 4, Crown::Round),
        315 => (LOG_EUCALYPTUS, LEAVES_EUCALYPTUS, 12, Crown::Eucalyptus),
        316 => (LOG_OAK, LEAVES_SHRUB, 1, Crown::Shrub),
        317 => (LOG_OAK_MOSSY, LEAVES_CACAO, 4, Crown::Round),
        318 => (LOG_THORN, LEAVES_THORN, 1, Crown::Thorn),
        319 => {
            // BlockLogicSaplingPalm disables the beach water check.
            let height = if area.block(p - IVec3::Y) == SAND {
                7
            } else {
                11
            };
            (LOG_PALM, LEAVES_PALM, height, Crown::Palm)
        }
        _ => return,
    };
    let mut branch_rng = matches!(crown, Crown::Eucalyptus).then(|| JavaRandom::new(r.next_long()));
    let height = h + match crown {
        Crown::Eucalyptus => branch_rng.as_mut().unwrap().next_int_bounded(4),
        Crown::Round => r.next_int_bounded(3),
        _ => 0,
    };
    grow(
        area,
        p,
        Tree {
            log,
            leaf,
            height,
            crown,
            branch_rng,
        },
        r,
        limit,
    );
}
