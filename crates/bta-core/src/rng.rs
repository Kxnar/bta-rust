//! The 48-bit java.util.Random generator.
#[derive(Clone, Debug)]
pub struct JavaRandom {
    seed: u64,
    gaussian: Option<f64>,
}
impl JavaRandom {
    const MULT: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;
    pub fn new(seed: i64) -> Self {
        let mut r = Self {
            seed: 0,
            gaussian: None,
        };
        r.set_seed(seed);
        r
    }
    pub fn set_seed(&mut self, seed: i64) {
        self.seed = (seed as u64 ^ Self::MULT) & Self::MASK;
        self.gaussian = None
    }
    pub(crate) fn next(&mut self, bits: u32) -> i32 {
        assert!((1..=32).contains(&bits));
        self.seed = self.seed.wrapping_mul(Self::MULT).wrapping_add(11) & Self::MASK;
        (self.seed >> (48 - bits)) as i32
    }
    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0);
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let v = bits % bound;
            if (bits - v).wrapping_add(bound - 1) >= 0 {
                return v;
            }
        }
    }
    pub fn next_long(&mut self) -> i64 {
        (i64::from(self.next(32)) << 32).wrapping_add(i64::from(self.next(32)))
    }
    pub fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }
    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1u32 << 24) as f32
    }
    pub fn next_double(&mut self) -> f64 {
        (((self.next(26) as u64) << 27) + self.next(27) as u64) as f64 / (1u64 << 53) as f64
    }
    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(g) = self.gaussian.take() {
            return g;
        }
        loop {
            let x = 2. * self.next_double() - 1.;
            let y = 2. * self.next_double() - 1.;
            let s = x * x + y * y;
            if s > 0. && s < 1. {
                let scale = (-2. * strict_log(s) / s).sqrt();
                self.gaussian = Some(y * scale);
                return x * scale;
            }
        }
    }
}
// StrictMath.log reduction and polynomial for the positive normal inputs
// produced by the polar sampler. Splitting ln(2) avoids platform libm drift.
fn strict_log(x: f64) -> f64 {
    let bits = x.to_bits();
    let frac = bits & ((1u64 << 52) - 1);
    let high = (frac >> 32) as i32;
    let adjust = (high + 0x95f64) & 0x100000;
    let k = (bits >> 52) as i32 - 1023 + (adjust >> 20);
    let f = f64::from_bits(frac | (((0x3ff00000 ^ adjust) as u64) << 32)) - 1.;
    let dk = f64::from(k);
    let hi = 0.6931471803691238;
    let lo = 1.9082149292705877e-10;
    if (0xfffff & (2 + high)) < 3 {
        if f == 0. {
            return dk * hi + dk * lo;
        }
        let r = f * f * (0.5 - (1. / 3.) * f);
        return if k == 0 {
            f - r
        } else {
            dk * hi - ((r - dk * lo) - f)
        };
    }
    let s = f / (2. + f);
    let z = s * s;
    let w = z * z;
    let even = w * (0.3999999999940942 + w * (0.22222198432149784 + w * 0.15313837699209373));
    let odd = z
        * (0.6666666666666735
            + w * (0.2857142874366239 + w * (0.1818357216161805 + w * 0.14798198605116586)));
    let r = even + odd;
    if ((high - 0x6147a) | (0x6b851 - high)) > 0 {
        let h = 0.5 * f * f;
        if k == 0 {
            f - (h - s * (h + r))
        } else {
            dk * hi - ((h - (s * (h + r) + dk * lo)) - f)
        }
    } else if k == 0 {
        f - s * (f - r)
    } else {
        dk * hi - ((s * (f - r) - dk * lo) - f)
    }
}
