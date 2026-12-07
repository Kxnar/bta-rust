use super::*;
use glam::{Mat3, Vec3};

const COLUMN: u16 = 821;
const CRYSTALLINE: u16 = 802;
const NODE: u16 = 826;
const GROWTH: u16 = 825;
const FACES: [[usize; 3]; 9] = [
    [0, 1, 3],
    [0, 1, 5],
    [1, 3, 7],
    [3, 2, 6],
    [2, 0, 4],
    [4, 5, 8],
    [5, 7, 8],
    [7, 6, 8],
    [6, 4, 8],
];
const SIDES: [IVec3; 6] = [
    IVec3::NEG_Y,
    IVec3::Y,
    IVec3::NEG_Z,
    IVec3::Z,
    IVec3::NEG_X,
    IVec3::X,
];

/// Intersect each block center with the planes of the rotated crystal.
fn voxelize(c: &mut Area, r: &mut JavaRandom, origin: IVec3, height: i32, half: f32, v: [Vec3; 9]) {
    let centroid = FACES.iter().flatten().map(|&i| v[i]).sum::<Vec3>() / 27.;
    let planes = FACES.map(|[i, j, k]| {
        let mut normal = (v[j] - v[i]).cross(v[k] - v[i]).normalize();
        if normal.dot(centroid - v[i]) > 0. {
            normal = -normal;
        }
        (normal, normal.dot(v[i]))
    });
    let lo = v
        .iter()
        .copied()
        .reduce(Vec3::min)
        .unwrap()
        .floor()
        .as_ivec3();
    let hi = v
        .iter()
        .copied()
        .reduce(Vec3::max)
        .unwrap()
        .floor()
        .as_ivec3();
    for x in lo.x..=hi.x {
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                let local = IVec3::new(x, y, z);
                let center = local.as_vec3() + 0.5;
                let distances = planes.map(|(normal, offset)| offset - normal.dot(center));
                if distances.iter().any(|&d| d < 0.) {
                    continue;
                }
                let p = origin + local;
                if get(c, p) == BEDROCK {
                    continue;
                }
                let node = r.next_int_bounded(100) == 0;
                let depth = distances[0] / height as f32;
                let base = depth < 0.5 && f64::from(depth / 0.5) < f64::from(r.next_float()) * 0.75;
                let edge = distances[1..5].iter().copied().fold(10., f32::min);
                let block = if half - edge > 0.5 {
                    if base {
                        CRYSTALLINE
                    } else if node {
                        NODE
                    } else {
                        COLUMN
                    }
                } else {
                    let stripe =
                        (f64::from(edge / half) * std::f64::consts::PI * 3.).sin() as f32 * 0.5;
                    if r.next_float() + stripe > 0.5 {
                        NODE
                    } else {
                        COLUMN
                    }
                };
                c.set_notify(p, block);
            }
        }
    }
}
fn spire(c: &mut Area, r: &mut JavaRandom, mut p: IVec3, ceiling: bool, min: i32, variance: i32) {
    p.x += r.next_int_bounded(2) - r.next_int_bounded(2);
    p.z += r.next_int_bounded(2) - r.next_int_bounded(2);
    let dir = if ceiling { 1 } else { -1 };
    let mut first = None;
    let mut depth = 0;
    for _ in 0..=64 {
        p.y += dir;
        if !(0..256).contains(&p.y) {
            return;
        }
        if get(c, p) == 800 {
            if first.is_none() {
                first = Some(p.y);
            } else {
                depth += 1;
                if depth == 6 {
                    break;
                }
            }
        } else if first.is_some() {
            return;
        }
    }
    let Some(y) = first.filter(|_| depth == 6) else {
        return;
    };
    let h = min + (f64::from(r.next_float()).powi(4) * f64::from(variance)) as i32;
    let width = h / 4;
    p.y = y + dir * (1 + width / 2);
    if (0..width).any(|dy| {
        (-width..width)
            .any(|dx| (-width..width).any(|dz| get(c, p + IVec3::new(dx, dy, dz)) == COLUMN))
    }) {
        return;
    }
    let half = width as f32 * 0.5;
    let ext_x = half + r.next_float() * (h / 16) as f32;
    let ext_z = half + r.next_float() * (h / 16) as f32;
    let tip = h as f32 + half * 4. * (r.next_float() * 0.5 + 0.5);
    let tilt = if ceiling { std::f32::consts::PI } else { 0. }
        + ((r.next_double() - 0.5) * std::f64::consts::FRAC_PI_2) as f32 * 0.8;
    let yaw = (r.next_double() * std::f64::consts::TAU) as f32;
    let rotation = Mat3::from_rotation_y(yaw) * Mat3::from_rotation_x(tilt);
    let vertices = std::array::from_fn(|i| {
        rotation
            * if i == 8 {
                Vec3::Y * tip
            } else {
                Vec3::new(
                    if i & 1 == 0 { -ext_x } else { ext_x },
                    if i & 4 == 0 { 0. } else { h as f32 },
                    if i & 2 == 0 { -ext_z } else { ext_z },
                )
            }
    });
    voxelize(c, r, p, h, half, vertices);
}
fn supports(c: &Area, p: IVec3) -> bool {
    match get(c, p) {
        COLUMN | NODE | CRYSTALLINE => true,
        800 => (-1..=1).any(|x| {
            (-1..=1).any(|y| (-1..=1).any(|z| get(c, p + IVec3::new(x, y, z)) == CRYSTALLINE))
        }),
        _ => false,
    }
}
fn patch(c: &mut Area, r: &mut JavaRandom, p: IVec3, chance: f32) {
    for _ in 0..20 {
        let mut offset = || r.next_int_bounded(4) - r.next_int_bounded(4);
        let q = p + IVec3::new(offset(), offset(), offset());
        if get(c, q) != AIR {
            continue;
        }
        for (meta, d) in SIDES.into_iter().enumerate() {
            if !supports(c, q - d) {
                continue;
            }
            let tall = chance > 0. && get(c, q + d) == AIR && r.next_float() < chance;
            c.put(q, GROWTH, meta as u8 | if tall { 8 } else { 0 });
            if tall {
                c.put(q + d, GROWTH, meta as u8 | 16);
            }
            break;
        }
    }
}
fn clump(c: &mut Area, r: &mut JavaRandom, count: i32, host: u16, block: u16) {
    for _ in 0..count {
        let p = position(r, 0, 256);
        if get(c, p) == host && SIDES.iter().any(|&d| get(c, p + d) == AIR) {
            set(c, p, block);
        }
    }
}
pub(super) fn populate(c: &mut Area, world_seed: i64, seed: i64, biome: i8, noise: &Density) {
    if biome == SULFUR_POOLS {
        clump(c, &mut stream(seed, "clump_brimthaw"), 1000, 1086, 1092);
    }
    if !matches!(biome, CRYSTAL_FOREST | CRYSTAL_PLAINS) {
        return;
    }
    if biome == CRYSTAL_FOREST {
        let count = ((noise.get_value_2d(f64::from(c.x_pos) * 8., f64::from(c.z_pos) * 8.) - 6.
            + 30.)
            / 6.) as i32
            + 4;
        for (key, ceiling, min_y, variance) in [
            ("rubyglass_crystal_ceiling", true, 132, 15),
            ("rubyglass_crystal_floor", false, 100, 30),
        ] {
            let mut r = stream(seed, key);
            for _ in 0..count {
                let p = position(&mut r, min_y, 248);
                spire(c, &mut r, p, ceiling, 20, variance);
            }
        }
    }
    let mut r = stream(seed, "rubyglass_crystal_floor_2");
    for _ in 0..4 {
        let p = position(&mut r, 100, 248);
        spire(c, &mut r, p, false, 15, 25);
    }
    let mut r = stream(seed, "rubyglass_node");
    for _ in 0..10 {
        let p = position(&mut r, 0, 256);
        vein(c, &mut r, p.as_dvec3(), 5, NODE);
    }
    for (key, chance) in [("rubyglass_bud_patch", 0.), ("rubyglass_growth_patch", 0.6)] {
        let mut r = stream(seed, key);
        for _ in 0..100 {
            let p = position(&mut r, 100, 248);
            patch(c, &mut r, p, chance);
        }
    }
    let noise = ImprovedPerlinNoise::new(&mut JavaRandom::new(
        world_seed.wrapping_add(i64::from(CRYSTALLINE)),
    ));
    let mut r = stream(seed, "scatter_crystalline");
    // The MinY selector gives each sample its own origin within the neighbor area.
    {
        let x = 8 + r.next_int_bounded(16);
        let z = 8 + r.next_int_bounded(16);
        let start = IVec3::new(x, 0, z);
        let p = c.world_pos(start);
        let mut values = vec![0.; 16 * 255 * 16];
        noise.add_region_3d(
            &mut values,
            [f64::from(p.x), 0., f64::from(p.z)],
            [16, 255, 16],
            [0.06; 3],
            1.,
        );
        for (i, v) in values.into_iter().enumerate() {
            if v.abs() > 0.045 {
                continue;
            }
            let q = start
                + IVec3::new(
                    (i / (255 * 16)) as i32,
                    (i % 255) as i32,
                    (i / 255 % 16) as i32,
                );
            if get(c, q) == 800 {
                set(c, q, CRYSTALLINE);
            }
        }
    }
    clump(
        c,
        &mut stream(seed, "clump_crystalline"),
        500,
        800,
        CRYSTALLINE,
    );
}
