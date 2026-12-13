//! Worley cell centers anchor pillars that several neighboring population origins can select.
use super::*;

fn center(seed: i64, cell_x: i32, cell_z: i32) -> (i32, i32) {
    let mut r = JavaRandom::new(seed);
    for _ in 0..3 {
        r.next_double();
    }
    let mut perm: [i32; 256] = std::array::from_fn(|i| i as i32);
    for i in 0..256 {
        let j = i + r.next_int_bounded((256 - i) as i32) as usize;
        perm.swap(i, j);
    }
    let jitter: [[f64; 3]; 256] = std::array::from_fn(|_| std::array::from_fn(|_| r.next_double()));
    let mut best = f64::INFINITY;
    let mut result = (0, 0);
    for dx in -1..=1 {
        for dz in -1..=1 {
            let x = cell_x + dx;
            let z = cell_z + dz;
            let hash = perm[((x + perm[(z & 255) as usize]) & 255) as usize] as usize;
            let [jx, jz, _] = jitter[hash];
            let d = (f64::from(dx) + jx).powi(2) + (f64::from(dz) + jz).powi(2);
            if d < best {
                best = d;
                result = (
                    ((f64::from(x) + jx) * 32.) as i32,
                    ((f64::from(z) + jz) * 32.) as i32,
                );
            }
        }
    }
    result
}
fn circle(radius: f32) -> [[bool; 17]; 17] {
    let mut out = [[false; 17]; 17];
    if radius <= 0.5 {
        return out;
    }
    let (mut x, mut z) = (0, (radius * 6.) as i32);
    let mut error = 1 - z;
    loop {
        let a = x / 6;
        let b = z / 6;
        for (width, row) in [(a, -b), (a, b), (b, -a), (b, a)] {
            for col in -width..=width {
                let index = (9 + col) * 17 + 9 + row;
                // BTA indexes a flat 17*17 array. Coordinates may cross a row.
                if (0..289).contains(&index) {
                    out[index as usize / 17][index as usize % 17] = true;
                }
            }
        }
        if x >= z {
            break;
        }
        x += 1;
        if error < 0 {
            error += 2 * x + 1;
        } else {
            z -= 1;
            error += 2 * (x - z) + 1;
        }
    }
    out
}

fn place(c: &mut Area, r: &mut JavaRandom, p: IVec3, block: u16, lava: bool) {
    let mut low = p + IVec3::new(r.next_int_bounded(16) - 8, 0, r.next_int_bounded(16) - 8);
    let mut high = p + IVec3::new(r.next_int_bounded(2) - 2, 0, r.next_int_bounded(2) - 2);
    let empty = |q: IVec3| (0..256).contains(&q.y) && !structures::solid_surface(get(c, q));
    while empty(low) {
        low.y -= 1;
    }
    while empty(high) {
        high.y += 1;
    }
    low.y -= 5;
    high.y += 5;
    let d = high - low;
    if !(6..128).contains(&d.y) {
        return;
    }
    let length = f64::from(d.length_squared()).sqrt() as f32;
    let slope_x = d.x as f32 / length;
    let slope_z = d.z as f32 / length;
    let mut top = (8. - (r.next_float() * 4. + 1.)) as i32;
    let mut bottom = top;
    let mut min = (r.next_float() * bottom as f32 * 0.9) as i32;
    for (q, radius) in [(high + IVec3::Y, top), (low - IVec3::Y, bottom)] {
        if (-radius..radius).any(|x| {
            (-radius..radius).any(|z| !structures::solid_surface(get(c, q + IVec3::new(x, 0, z))))
        }) {
            return;
        }
    }
    let shape = r.next_int_bounded(8);
    match shape {
        0 => {
            top = 0;
            min = 0
        }
        1 => {
            bottom = 0;
            min = 0
        }
        _ => {}
    }
    let mut previous = bottom as f32;
    let mut slice = circle(previous);
    for y in 0..=d.y {
        let t = y as f32 / d.y as f32;
        if (shape == 0 && t > 0.5) || (shape == 1 && t < 0.5) {
            continue;
        }
        let linear = bottom as f32 + (top - bottom) as f32 * t;
        let wave = (crate::math::trig(2. * t * std::f32::consts::PI, true) / 2. + 0.5) * 0.75 + 0.5;
        let radius = ((linear * wave * 6.) as i32 as f32 / 6.).max(min as f32);
        if radius != previous {
            slice = circle(radius);
            previous = radius;
        }
        for x in -8..8 {
            for z in -8..8 {
                if slice[(x + 8) as usize][(z + 8) as usize] {
                    let dx = (x as f32 + slope_x * y as f32).floor() as i32;
                    let dz = (slope_z * y as f32 + z as f32).floor() as i32;
                    let id = if block == 800 && r.next_int_bounded(2) == 0 {
                        803
                    } else {
                        block
                    };
                    c.set_notify(low + IVec3::new(dx, y, dz), id);
                }
            }
        }
    }
    if lava {
        let width = top.max(bottom);
        for _ in 0..8 + r.next_int_bounded(20) {
            let x = p.x - width + r.next_int_bounded(2 * width + 1);
            let z = p.z - width + r.next_int_bounded(2 * width + 1);
            let q = IVec3::new(x, low.y + r.next_int_bounded(d.y), z);
            if get(c, q) == 800 {
                c.set_notify(q, FLUID_LAVA_FLOWING);
                c.spring_tick(q, FLUID_LAVA_FLOWING);
            }
        }
    }
}
pub(super) fn populate(c: &mut Area, world_seed: i64, seed: i64, biome: i8) {
    let crystal = matches!(biome, CRYSTAL_FOREST | CRYSTAL_PLAINS);
    for (name, enable, chance, id, lava) in [
        ("pillar_netherrack", crystal, 8, 821, false),
        (
            "pillar_netherrack_2",
            crystal || matches!(biome, CRAG | SHELF),
            4,
            800,
            false,
        ),
        (
            "pillar_cobble_basalt",
            matches!(biome, VOLCANIC | SULFUR_POOLS),
            4,
            1086,
            true,
        ),
        ("pillar_slate", biome == OLD_WORLD, 4, 6, true),
    ] {
        if !enable {
            continue;
        }
        let mut r = stream(seed, name);
        let tries = if lava {
            4
        } else {
            i32::from(r.next_int_bounded(chance) == 0)
        };
        for _ in 0..tries {
            let ox = c.x_pos.wrapping_mul(16);
            let oz = c.z_pos.wrapping_mul(16);
            let (x, z) = center(
                world_seed,
                ox.wrapping_add(r.next_int_bounded(16)) >> 5,
                oz.wrapping_add(r.next_int_bounded(16)) >> 5,
            );
            // The cell center can lie two chunks away, and the pillar leans 16 blocks from it.
            let p = IVec3::new(x.wrapping_sub(ox), 200, z.wrapping_sub(oz));
            c.include_margin(p, 17);
            place(c, &mut r, p, id, lava);
        }
    }
}
