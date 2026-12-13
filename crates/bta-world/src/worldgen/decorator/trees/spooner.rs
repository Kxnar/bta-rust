//! Spooner's procedural trees build their crown clusters before their tapered limbs.
use super::*;

fn section(c: &mut Area, p: IVec3, radius: f64, axis: usize, id: u16, leaf: bool) {
    let n = (radius + 0.618).floor() as i32;
    for a in -n..=n {
        for b in -n..=n {
            if (f64::from(a.abs()) + 0.5).hypot(f64::from(b.abs()) + 0.5) > radius {
                continue;
            }
            let mut q = p;
            q[(axis + 1) % 3] += a;
            q[(axis + 2) % 3] += b;
            if !leaf {
                set(c, q, id);
            } else if overwrites(get(c, q)) {
                c.set_notify(q, id);
            }
        }
    }
}
fn limb(c: &mut Area, from: IVec3, to: IVec3, start: f64, end: f64, log: u16) {
    let d = to - from;
    let n = d.abs().max_element();
    if n == 0 {
        return;
    }
    // Java casts absolute world coordinates to int, truncating negative values toward zero.
    let world = c.world_pos(from);
    let a = IVec3::new(world.x, world.y, world.z);
    // GEN-11: `MathHelper.maxAbs` keeps the sign and prefers the later component on ties, so
    // the limb follows the first axis that moves by that signed distance.
    let major = if d.x.abs() > d.y.abs().max(d.z.abs()) {
        d.x
    } else if d.y.abs() > d.z.abs() {
        d.y
    } else {
        d.z
    };
    let axis = (0..3).find(|&i| d[i] == major).unwrap();
    for i in 0..=n {
        let mut q = from;
        for k in 0..3 {
            q[k] += (a[k] as f32 + i as f32 * (d[k] as f32 / n as f32)) as i32 - a[k];
        }
        section(
            c,
            q,
            end + (start - end) * f64::from(n - i) / f64::from(n),
            axis,
            log,
            false,
        );
    }
}

pub(super) fn grow(c: &mut Area, r: &mut JavaRandom, p: IVec3, t: &Tree) {
    if !(1..=256 - t.height).contains(&p.y)
        || (0..=5).any(|y| {
            (-1..=1).any(|x| {
                (-1..=1).any(|z| {
                    let b = get(c, p + IVec3::new(x, y, z));
                    b != AIR && b != t.leaf
                })
            })
        })
    {
        return;
    }
    let thorn = matches!(t.crown, Crown::Thorn);
    let solid = (0..256 - p.y).find(|&i| traits::has(get(c, p + IVec3::Y * i), traits::OPAQUE));
    if solid.is_some_and(|y| y < 6) {
        return;
    }
    let h = if thorn {
        t.height + r.next_int_bounded(3)
    } else {
        solid.unwrap_or(t.height)
    };
    let height = f64::from(h);
    let mut centers = Vec::new();
    let shape: &[f64] = if thorn {
        let axis = if r.next_int_bounded(2) == 1 {
            IVec3::X
        } else {
            IVec3::Z
        };
        let a = p + IVec3::Y * (h + r.next_int_bounded(4));
        let b = p + IVec3::Y * (h + r.next_int_bounded(4));
        centers.push(a + axis * (2 + r.next_int_bounded(2)));
        centers.push(b - axis * (2 + r.next_int_bounded(2)));
        &[4.5, 3.5, 2.]
    } else {
        let layers = (1.5 + (height / 19.).powi(2)) as usize;
        for y in (1..=h).rev() {
            for _ in 0..layers {
                let radius =
                    if r.next_double() < 100. / height.powi(2) && f64::from(y) < 0.618 * height {
                        height * 0.12
                    } else if f64::from(y) < height * (0.282 + 0.1 * r.next_double().sqrt()) {
                        continue;
                    } else {
                        f64::from(y * (h - y)).sqrt() * 0.618
                    };
                let distance = (r.next_double().sqrt() + 0.328) * radius;
                let theta = r.next_double() * std::f64::consts::TAU;
                centers.push(
                    p + IVec3::new(
                        (distance * theta.sin()) as i32,
                        y,
                        (distance * theta.cos()) as i32,
                    ),
                );
            }
        }
        &[2., 3., 3., 2.5, 1.6]
    };
    for &node in &centers {
        for (dy, &radius) in shape.iter().enumerate() {
            section(c, node + IVec3::Y * dy as i32, radius, 1, t.leaf, true);
        }
    }
    for &node in &centers {
        set(c, node, t.log);
    }
    let trunk_height = if thorn { height } else { height * 0.7 };
    let base = if thorn {
        1.
    } else {
        height.sqrt().max(1.) * 0.8
    };
    let tip = (base * (1. - trunk_height / height)).max(1.);
    let middle = (base * 0.8).max(tip);
    let fork = p + IVec3::Y * (trunk_height * 0.382) as i32;
    let top = p + IVec3::Y * (trunk_height + 0.5) as i32;
    limb(c, p, fork, base, middle, t.log);
    limb(c, fork, top, middle, tip, t.log);
    // Java calls Math.random for the independent angular offset in round trees.
    let wp = c.world_pos(p);
    let mut angles = JavaRandom::new(super::super::super::chunk_seed(wp.x, wp.z) ^ i64::from(p.y));
    for node in centers {
        let distance = f64::from(node.x - p.x).hypot(f64::from(node.z - p.z));
        let slope = (if thorn { 1. } else { 0.382 }) + (0.5 - r.next_double()) * 0.16;
        let start_y =
            (f64::from(node.y) - distance * slope).min(f64::from(top.y + i32::from(thorn)));
        let mut start = p;
        start.y = if thorn {
            start_y.max(f64::from(p.y)) as i32
        } else {
            start_y as i32
        };
        let radius = if thorn {
            1.
        } else {
            let radius = tip + (base - tip) * (f64::from(top.y) - start_y) / trunk_height;
            let thickness =
                radius * (1. + r.next_double()) * 0.618 * (distance / height).powf(0.618);
            let offset = r.next_double().sqrt() * radius * 0.618;
            let theta = angles.next_double() * std::f64::consts::TAU;
            start.x += (offset * theta.sin() + 0.5) as i32;
            start.z += (offset * theta.cos() + 0.5) as i32;
            thickness.max(1.)
        };
        limb(c, start, node, radius, 1., t.log);
    }
}
