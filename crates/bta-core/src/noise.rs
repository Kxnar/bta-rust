//! BTA's point samplers and its distinct, offset-based bulk samplers.
use crate::rng::JavaRandom;
fn permutation(r: &mut JavaRandom) -> ([usize; 512], [f64; 3]) {
    let offsets = std::array::from_fn(|_| r.next_double() * 256.);
    let mut p = std::array::from_fn(|i| i & 255);
    for i in 0..256 {
        let j = i + r.next_int_bounded((256 - i) as i32) as usize;
        p.swap(i, j);
        p[i + 256] = p[i]
    }
    (p, offsets)
}
fn octaves<T>(seed: i64, count: usize, skip: usize, new: fn(&mut JavaRandom) -> T) -> Vec<T> {
    let mut rng = JavaRandom::new(seed);
    for _ in 0..skip {
        new(&mut rng);
    }
    (0..count).map(|_| new(&mut rng)).collect()
}
pub trait Noise2D {
    fn range_2d(&self) -> [f64; 2];
    fn get_value_2d(&self, x: f64, y: f64) -> f64;
    fn add_region_2d(
        &self,
        out: &mut [f64],
        origin: [f64; 2],
        size: [usize; 2],
        scale: [f64; 2],
        amplitude: f64,
    );
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum LegacyNoiseType {
    #[default]
    Default,
    Alpha,
    Beta,
}
#[derive(Clone, Debug)]
pub struct ImprovedPerlinNoise {
    p: [usize; 512],
    pub(crate) xo: f64,
    pub(crate) yo: f64,
    pub(crate) zo: f64,
    pub legacy_noise_type: LegacyNoiseType,
}
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6. - 15.) + 10.)
}
fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}
fn grad(h: usize, x: f64, y: f64, z: f64) -> f64 {
    let h = h & 15;
    let u = if h < 8 { x } else { y };
    let v = match h {
        0..4 => y,
        12 | 14 => x,
        _ => z,
    };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}
fn lattice(v: f64) -> (usize, f64) {
    let i = v as i32;
    let i = if v < f64::from(i) {
        i.wrapping_sub(1)
    } else {
        i
    };
    ((i & 255) as usize, v - f64::from(i))
}
impl ImprovedPerlinNoise {
    pub fn new(r: &mut JavaRandom) -> Self {
        let (p, [xo, yo, zo]) = permutation(r);
        Self {
            p,
            xo,
            yo,
            zo,
            legacy_noise_type: LegacyNoiseType::Default,
        }
    }
    pub fn gen_octaves(seed: i64, count: usize, skip: usize) -> Vec<Self> {
        octaves(seed, count, skip, Self::new)
    }
    fn edges(
        &self,
        (ix, x): (usize, f64),
        (iy, y): (usize, f64),
        (iz, z): (usize, f64),
    ) -> [f64; 4] {
        let p = &self.p;
        let u = fade(x);
        std::array::from_fn(|i| {
            let dy = i & 1;
            let dz = i >> 1;
            let hash = |dx| p[p[p[ix + dx] + iy + dy] + iz + dz];
            let y = y - dy as f64;
            let z = z - dz as f64;
            lerp(
                u,
                grad(hash(0usize), x, y, z),
                grad(hash(1usize), x - 1., y, z),
            )
        })
    }
    pub fn get_value_3d(&self, x: f64, y: f64, z: f64) -> f64 {
        let y = lattice(y);
        let z = lattice(z);
        let [a, b, c, d] = self.edges(lattice(x), y, z);
        lerp(fade(z.1), lerp(fade(y.1), a, b), lerp(fade(y.1), c, d))
    }
    pub fn get_value_2d(&self, x: f64, y: f64) -> f64 {
        self.get_value_3d(x, y, 0.)
    }
    pub fn add_region_3d(
        &self,
        out: &mut [f64],
        origin: [f64; 3],
        size: [usize; 3],
        scale: [f64; 3],
        amp: f64,
    ) {
        let [nx, ny, nz] = size;
        assert_eq!(out.len(), nx * ny * nz);
        let single_y = ny == 1 && self.legacy_noise_type != LegacyNoiseType::Alpha;
        let single_z = nz == 1 && self.legacy_noise_type == LegacyNoiseType::Default;
        let mut idx = 0;
        for ix in 0..nx {
            let x = lattice((origin[0] + ix as f64) * scale[0] + self.xo);
            for iz in 0..nz {
                let z = lattice((origin[2] + iz as f64) * scale[2] + self.zo);
                let mut prev = None;
                let mut edges = [0.; 4];
                for iy in 0..ny {
                    let y_coord = (origin[1] + iy as f64) * scale[1];
                    let value = if single_y || single_z {
                        let z = if single_y {
                            z
                        } else {
                            lattice(y_coord + self.zo)
                        };
                        let [a, _, c, _] = self.edges(x, (0, 0.), z);
                        lerp(fade(z.1), a, c)
                    } else {
                        let y = lattice(y_coord + self.yo);
                        // BTA reuses gradients for consecutive samples in the same Y cell.
                        if prev != Some(y.0) {
                            edges = self.edges(x, y, z);
                            prev = Some(y.0)
                        }
                        let [a, b, c, d] = edges;
                        lerp(fade(z.1), lerp(fade(y.1), a, b), lerp(fade(y.1), c, d))
                    };
                    out[idx] += value * amp;
                    idx += 1;
                }
            }
        }
    }
}
impl Noise2D for ImprovedPerlinNoise {
    fn range_2d(&self) -> [f64; 2] {
        let limit = 0.75_f64.sqrt();
        [-limit, limit]
    }
    fn get_value_2d(&self, x: f64, y: f64) -> f64 {
        self.get_value_2d(x, y)
    }
    fn add_region_2d(&self, out: &mut [f64], o: [f64; 2], s: [usize; 2], k: [f64; 2], a: f64) {
        self.add_region_3d(out, [o[0], o[1], 0.], [s[0], s[1], 1], [k[0], k[1], 1.], a)
    }
}
#[derive(Clone, Debug)]
pub struct SimplexNoise {
    p: [usize; 512],
    pub(crate) xo: f64,
    pub(crate) yo: f64,
    pub(crate) zo: f64,
}
const GRAD: [[f64; 3]; 12] = [
    [1., 1., 0.],
    [-1., 1., 0.],
    [1., -1., 0.],
    [-1., -1., 0.],
    [1., 0., 1.],
    [-1., 0., 1.],
    [1., 0., -1.],
    [-1., 0., -1.],
    [0., 1., 1.],
    [0., -1., 1.],
    [0., 1., -1.],
    [0., -1., -1.],
];
fn simplex_floor(v: f64) -> i32 {
    if v > 0. {
        v as i32
    } else {
        (v as i32).wrapping_sub(1)
    }
}
impl SimplexNoise {
    pub(crate) fn new(r: &mut JavaRandom) -> Self {
        let (p, [xo, yo, zo]) = permutation(r);
        Self { p, xo, yo, zo }
    }
    pub fn gen_octaves(seed: i64, count: usize, skip: usize) -> Vec<Self> {
        octaves(seed, count, skip, Self::new)
    }
    pub fn get_value_2d(&self, x: f64, y: f64) -> f64 {
        let f = 0.5 * (3f64.sqrt() - 1.);
        let g = (3. - 3f64.sqrt()) / 6.;
        let skew = (x + y) * f;
        let i = simplex_floor(x + skew);
        let j = simplex_floor(y + skew);
        let t = f64::from(i.wrapping_add(j)) * g;
        let x = x - (f64::from(i) - t);
        let y = y - (f64::from(j) - t);
        let corner = |di: usize, dj: usize, x: f64, y: f64| {
            let s = 0.5 - x * x - y * y;
            if s < 0. {
                return 0.;
            }
            let h = self.p[(i as usize & 255) + di + self.p[(j as usize & 255) + dj]] % 12;
            let u = s * s;
            u * u * (GRAD[h][0] * x + GRAD[h][1] * y)
        };
        let a = usize::from(x > y);
        let b = 1 - a;
        70. * (corner(0, 0, x, y)
            + corner(a, b, x - a as f64 + g, y - b as f64 + g)
            + corner(1, 1, x - 1. + 2. * g, y - 1. + 2. * g))
    }
    pub fn get_value_3d(&self, x: f64, y: f64, z: f64) -> f64 {
        let skew = (x + y + z) * (1. / 3.);
        let ijk = [x, y, z].map(|v| simplex_floor(v + skew));
        let [i, j, k] = ijk;
        let t = f64::from(i.wrapping_add(j).wrapping_add(k)) * (1. / 6.);
        let [x, y, z] = [
            x - (f64::from(i) - t),
            y - (f64::from(j) - t),
            z - (f64::from(k) - t),
        ];
        let rank = [
            usize::from(x >= y) + usize::from(x >= z),
            usize::from(y > x) + usize::from(y >= z),
            usize::from(z > x) + usize::from(z > y),
        ];
        let corner = |d: [usize; 3], g: f64| {
            let [dx, dy, dz] = d;
            let x = x - dx as f64 + g;
            let y = y - dy as f64 + g;
            let z = z - dz as f64 + g;
            let s = 0.6 - x * x - y * y - z * z;
            if s < 0. {
                return 0.;
            }
            let h = self.p[(i as usize & 255)
                + dx
                + self.p[(j as usize & 255) + dy + self.p[(k as usize & 255) + dz]]]
                % 12;
            let u = s * s;
            u * u * (GRAD[h][0] * x + GRAD[h][1] * y + GRAD[h][2] * z)
        };
        32. * (corner([0; 3], 0.)
            + corner(rank.map(|r| usize::from(r == 2)), 1. / 6.)
            + corner(rank.map(|r| usize::from(r >= 1)), 1. / 3.)
            + corner([1; 3], 0.5))
    }
    pub fn add_region_3d(
        &self,
        out: &mut [f64],
        o: [f64; 3],
        s: [usize; 3],
        k: [f64; 3],
        amp: f64,
    ) {
        assert_eq!(out.len(), s.iter().product::<usize>());
        let k = k.map(|v| v / 1.5);
        let amp = amp * 0.55;
        let mut i = 0;
        for x in 0..s[0] {
            for z in 0..s[2] {
                for y in 0..s[1] {
                    out[i] = self.get_value_3d(
                        (o[0] + x as f64) * k[0] + self.xo,
                        (o[1] + y as f64) * k[1] + self.yo,
                        (o[2] + z as f64) * k[2] + self.zo,
                    ) * amp;
                    i += 1
                }
            }
        }
    }
}
impl Noise2D for SimplexNoise {
    fn range_2d(&self) -> [f64; 2] {
        let limit = 1.;
        [-limit, limit]
    }
    fn get_value_2d(&self, x: f64, y: f64) -> f64 {
        self.get_value_2d(x, y)
    }
    fn add_region_2d(&self, out: &mut [f64], o: [f64; 2], s: [usize; 2], k: [f64; 2], amp: f64) {
        assert_eq!(out.len(), s[0] * s[1]);
        let k = k.map(|v| v / 1.5);
        let amp = amp * 0.55;
        for x in 0..s[0] {
            for y in 0..s[1] {
                out[x * s[1] + y] += self.get_value_2d(
                    (o[0] + x as f64) * k[0] + self.xo,
                    (o[1] + y as f64) * k[1] + self.yo,
                ) * amp
            }
        }
    }
}
#[derive(Clone, Debug)]
pub struct FractalNoise2D<T> {
    pub(crate) octaves: Vec<T>,
    pub lacunarity: f64,
    pub(crate) persistence: f64,
}
impl<T: Noise2D> FractalNoise2D<T> {
    pub fn range_2d(&self) -> [f64; 2] {
        let [lo, hi] = self.octaves[0].range_2d();
        let mut total = [0.; 2];
        let mut amp = 1.;
        for _ in &self.octaves {
            total[0] += lo * amp;
            total[1] += hi * amp;
            amp *= self.persistence;
        }
        total
    }
    pub fn new(octaves: Vec<T>) -> Self {
        assert!(!octaves.is_empty());
        Self {
            octaves,
            lacunarity: 0.5,
            persistence: 2.,
        }
    }
    pub fn get_value_2d(&self, x: f64, y: f64) -> f64 {
        let (mut sum, mut freq, mut amp) = (0., 1., 1.);
        for n in &self.octaves {
            sum += n.get_value_2d(x * freq, y * freq) * amp;
            freq *= self.lacunarity;
            amp *= self.persistence
        }
        sum
    }
    pub fn add_region_2d(
        &self,
        out: &mut [f64],
        o: [f64; 2],
        s: [usize; 2],
        k: [f64; 2],
        mut amp: f64,
    ) {
        let mut freq = 1.;
        for n in &self.octaves {
            n.add_region_2d(out, o, s, k.map(|v| v * freq), amp);
            freq *= self.lacunarity;
            amp *= self.persistence
        }
    }
}
