//! BTA 8.0.1 procedural `DynamicTexture*` simulations and `.mcmeta` frame
//! animations, stepped once per 20 Hz game tick like `TextureManager`.
//!
//! The pinned client defines frame timing and pixel behavior. Fluid and fire
//! use seeded noise so headless screenshots are deterministic.
use bta_assets::atlas::{BlockTextureArray, TextureAnimation};
use std::sync::Arc;

const W: usize = 16;
const AREA: usize = W * W;
/// Ticks simulated before the first frame so fluids start in a settled state.
const WARMUP_TICKS: u32 = 80;
/// Upper bound on catch-up work after a long pause or a large time jump.
const MAX_STEPS_PER_UPDATE: u64 = 40;
type Tile = [u8; AREA * 4];

enum StockTexture {
    Firefly(Box<Tile>),
    Trommel {
        images: Arc<(Tile, Tile)>,
        angle: f64,
        clockwise: bool,
    },
}

impl StockTexture {
    fn update(&mut self, tick: u64, steps: u64, reset: bool) -> Tile {
        match self {
            Self::Firefly(source) => firefly_frame(source, tick),
            Self::Trommel {
                images,
                angle,
                clockwise,
            } => {
                if reset {
                    *angle = 0.;
                }
                let increment = if *clockwise { 0.12 } else { -0.12 };
                for _ in 0..steps {
                    *angle += increment;
                    if *angle < 0. {
                        *angle += std::f64::consts::TAU;
                    } else if *angle > std::f64::consts::TAU {
                        *angle -= std::f64::consts::TAU;
                    }
                }
                let mut out = images.0;
                rotate_dial(&mut out, W, W, &images.1, W, *angle);
                out
            }
        }
    }
}

fn firefly_frame(source: &Tile, tick: u64) -> Tile {
    let mut out = *source;
    let light = ((f64::from(tick as f32 / 10.).sin() as f32 + 1.) * 0.5).clamp(0., 1.);
    for y in 6..W {
        for x in 6..10 {
            let i = (y * W + x) * 4;
            for (c, floor) in [96., 54., 0.].into_iter().enumerate() {
                let value = f32::from(source[i + c]) / 255.;
                let low = floor / 255.;
                let dimmed = low + (value - low) * 0.85;
                let bright = (value + 0.1).min(1.);
                let result = if light < 0.5 {
                    dimmed + (value - dimmed) * (light * 2.)
                } else {
                    value + (bright - value) * ((light - 0.5) * 2.)
                };
                out[i + c] = (result * 255.) as u8;
            }
        }
    }
    out
}

/// DynamicTextureRotating replaces only the magenta mask, retaining its shading.
fn rotate_dial(out: &mut [u8], width: usize, height: usize, dial: &[u8], side: usize, angle: f64) {
    let (sin, cos) = angle.sin_cos();
    for (i, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let [red, green, blue, _] = *pixel;
        if red == 0 || red != blue || green != 0 {
            continue;
        }
        let x = 0.5 - (i % width) as f64 / (width - 1) as f64;
        let y = (i / width) as f64 / (height - 1) as f64 - 0.5;
        let sample = |axis| (((axis + 0.5) * side as f64) as usize).min(side - 1);
        let col = sample(x * cos + y * sin);
        let row = sample(y * cos - x * sin);
        let texel = &dial[(row * side + col) * 4..][..4];
        for c in 0..3 {
            pixel[c] = ((u16::from(texel[c]) * u16::from(red)) >> 8) as u8;
        }
        pixel[3] = texel[3];
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Instrument {
    Clock,
    Calendar,
    Compass,
}

impl Instrument {
    pub(crate) fn texture(self) -> &'static str {
        match self {
            Self::Clock => "item/tool_clock",
            Self::Calendar => "item/tool_calendar",
            Self::Compass => "item/tool_compass",
        }
    }
}

// DynamicTextureCompass draws a foreshortened crossbar and two-tone needle.
fn compass_needle(out: &mut [u8], width: usize, height: usize, angle: f64) {
    let (sin, cos) = angle.sin_cos();
    let scale = width as f64 / 16.;
    let mut draw = |x: f64, y: f64, red: bool| {
        let x = (width as f64 * 0.5 + 0.5 + x * 0.3) as usize;
        let y = (height as f64 * 0.5 - 0.5 + y * 0.15) as usize;
        if x < width && y < height {
            let i = 4 * (x + y * width);
            out[i..i + 4].copy_from_slice(if red {
                &[255, 20, 20, 255]
            } else {
                &[100, 100, 100, 255]
            });
        }
    };
    let radius = (4. * scale) as i32;
    for i in -radius..=radius {
        draw(cos * i as f64, -sin * i as f64, false);
    }
    for i in (-8. * scale) as i32..=(16. * scale) as i32 {
        draw(sin * i as f64, cos * i as f64, i >= 0);
    }
}

pub(crate) struct InstrumentTexture {
    kind: Instrument,
    pub(crate) layer: u16,
    face: bta_assets::RgbaImage,
    dial: Option<bta_assets::RgbaImage>,
    pixels: Vec<u8>,
    angle: f64,
    delta: f64,
    tick: Option<u64>,
    random: bta_core::rng::JavaRandom,
}

impl InstrumentTexture {
    pub(crate) fn load(
        assets: &bta_assets::PreparedAssets,
        layer: u16,
        kind: Instrument,
    ) -> anyhow::Result<Self> {
        let face = assets.load_texture(&format!("{}.png", kind.texture()))?;
        let dial = match kind {
            Instrument::Clock => Some(assets.load_texture("misc/dial.png")?),
            Instrument::Calendar => Some(assets.load_texture("misc/dialseason.png")?),
            Instrument::Compass => None,
        };
        if let Some(dial) = &dial {
            anyhow::ensure!(dial.width == dial.height, "instrument dial must be square");
        }
        Ok(Self {
            kind,
            layer,
            pixels: face.rgba.clone(),
            face,
            dial,
            angle: 0.,
            delta: 0.,
            tick: None,
            random: bta_core::rng::JavaRandom::new(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos() as i64,
            ),
        })
    }

    fn step(&mut self, target: f64) {
        // Java wraps using float constants, but integrates the motion in doubles.
        let pi = if self.kind == Instrument::Compass {
            std::f64::consts::PI
        } else {
            f64::from(std::f32::consts::PI)
        };
        let mut error = target - self.angle;
        while error < -pi {
            error += 2. * pi;
        }
        while error >= pi {
            error -= 2. * pi;
        }
        self.delta = (self.delta + error.clamp(-1., 1.) * 0.1) * 0.8;
        self.angle += self.delta;
    }

    pub(crate) fn update(&mut self, tick: u64, world: &crate::FrameWorld<'_>) -> Option<&[u8]> {
        let steps = match self.tick.replace(tick) {
            Some(last) if last == tick => return None,
            Some(last) if last < tick && tick - last <= MAX_STEPS_PER_UPDATE => tick - last,
            _ => 1,
        };
        for back in (0..steps).rev() {
            let target = world.source.map_or(0., |source| {
                let kind = source.generator.world_type;
                if kind.is_nether()
                    || (self.kind == Instrument::Calendar && world.season.fixed.is_some())
                {
                    return self.random.next_double() * std::f64::consts::TAU;
                }
                let mut season = world.season;
                season.time = season.time.wrapping_sub(back as i64);
                match self.kind {
                    Instrument::Clock => {
                        -f64::from(kind.celestial_angle(&season, 1.)) * std::f64::consts::TAU
                    }
                    Instrument::Calendar => {
                        let year = 4 * bta_world::seasons::SEASON_TICKS;
                        let progress = (season.time % year) as f32 / year as f32;
                        f64::from(progress - 0.25) * std::f64::consts::TAU
                    }
                    Instrument::Compass => world.compass_angle,
                }
            });
            self.step(target);
        }
        Some(self.render())
    }

    fn render(&mut self) -> &[u8] {
        self.pixels.copy_from_slice(&self.face.rgba);
        let Some(dial) = &self.dial else {
            compass_needle(
                &mut self.pixels,
                self.face.width as usize,
                self.face.height as usize,
                self.angle,
            );
            return &self.pixels;
        };
        rotate_dial(
            &mut self.pixels,
            self.face.width as usize,
            self.face.height as usize,
            &dial.rgba,
            dial.width as usize,
            self.angle,
        );
        &self.pixels
    }
}

/// Deterministic stand-in for `java.lang.Math.random()`.
#[derive(Clone)]
struct Random(u64);
impl Random {
    fn next(&mut self) -> f64 {
        // xorshift64*; the top 53 bits form a uniform double in [0, 1).
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FireKind {
    Normal,
    Cold,
    Sulfuric,
}

#[derive(Clone)]
enum Sim {
    /// `DynamicTextureWaterStill`: horizontal three-tap wave sum / 3.3.
    WaterStill {
        cur: Vec<f32>,
        next: Vec<f32>,
        heat: Vec<f32>,
        heata: Vec<f32>,
    },
    /// `DynamicTextureWaterFlow`: vertical three-tap sum / 3.2, scrolled one row per tick.
    WaterFlow {
        cur: Vec<f32>,
        next: Vec<f32>,
        heat: Vec<f32>,
        heata: Vec<f32>,
        ticks: u32,
    },
    /// `DynamicTextureLavaStill` / `DynamicTextureLavaFlowing` (scrolls every 3 ticks).
    Lava {
        arr1: Vec<f32>,
        arr2: Vec<f32>,
        arr3: Vec<f32>,
        arr4: Vec<f32>,
        flowing: bool,
        ticks: u32,
    },
    /// `DynamicTextureFire`: a 16x20 heat field whose top 16 rows are shown.
    Fire {
        arr1: Vec<f32>,
        arr2: Vec<f32>,
        kind: FireKind,
    },
    /// `DynamicTexturePortal`: 32 precomputed swirl frames.
    Portal {
        frames: Vec<[u8; AREA * 4]>,
        tick: u32,
    },
}

#[cfg(test)]
fn zeroed() -> Vec<f32> {
    vec![0.; AREA]
}

/// Water colour from `DynamicTextureWaterStill/Flow.update`.
fn water_rgba(v: f32, style: WaterStyle, out: &mut [u8]) {
    let v = v.clamp(0., 1.);
    let s = v * v;
    let (mut r, mut g, mut b) = ((32. + s * 32.) as i32, (50. + s * 64.) as i32, 255);
    let a = if style.nether {
        // Nether water without BIOME_WATER is a dark red.
        if !style.biome_water {
            (r, g, b) = (
                76,
                ((50. + s * 64.) * 0.3) as i32,
                ((32. + s * 32.) * 0.3) as i32,
            );
        }
        (225. + s * 50.) as i32
    } else {
        (146. + s * 50.) as i32
    };
    let [r, g, b] = [r, g, b].map(|c| c.clamp(0, 255));
    // BIOME_WATER desaturates so `colormap/water` can tint it in the terrain shader.
    let rgb = if style.biome_water {
        [(r + g + b) / 3; 3]
    } else {
        [r, g, b]
    };
    out[..3].copy_from_slice(&rgb.map(|c| c as u8));
    out[3] = a.clamp(0, 255) as u8;
}

const DEFAULT_WATER: WaterStyle = WaterStyle {
    nether: false,
    biome_water: true,
};

/// World and option state the water textures depend on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct WaterStyle {
    pub nether: bool,
    pub biome_water: bool,
}

fn water_heat(
    side: usize,
    heat: &mut [f32],
    heata: &mut [f32],
    rng: &mut Random,
    decay: f32,
    chance: f64,
) {
    // Both Java water textures consume Math.random() down columns.
    for x in 0..side {
        for y in 0..side {
            let i = x + y * side;
            heat[i] = (heat[i] + heata[i] * 0.05).max(0.);
            heata[i] -= decay;
            if rng.next() < chance {
                heata[i] = 0.5;
            }
        }
    }
}

impl Sim {
    fn step(&mut self, rng: &mut Random, water: WaterStyle, out: &mut [u8]) {
        let area = out.len() / 4;
        let side = area.isqrt();
        match self {
            Sim::WaterStill {
                cur,
                next,
                heat,
                heata,
            } => {
                for i in 0..side {
                    for j in 0..side {
                        let mut f = 0.;
                        for k in i as i32 - 1..=i as i32 + 1 {
                            f += cur[k.rem_euclid(side as i32) as usize + j * side];
                        }
                        next[i + j * side] = f / 3.3 + heat[i + j * side] * 0.8;
                    }
                }
                water_heat(side, heat, heata, rng, 0.1, 0.05);
                std::mem::swap(cur, next);
                for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    water_rgba(cur[i], water, px);
                }
            }
            Sim::WaterFlow {
                cur,
                next,
                heat,
                heata,
                ticks,
            } => {
                *ticks = ticks.wrapping_add(1);
                for i in 0..side {
                    for j in 0..side {
                        let mut f = 0.;
                        for k in j as i32 - 2..=j as i32 {
                            f += cur[i + k.rem_euclid(side as i32) as usize * side];
                        }
                        next[i + j * side] = f / 3.2 + heat[i + j * side] * 0.8;
                    }
                }
                water_heat(side, heat, heata, rng, 0.3, 0.2);
                std::mem::swap(cur, next);
                let shift = (*ticks as usize % side) * side;
                for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let src = (i + area - shift) % area;
                    water_rgba(cur[src], water, px);
                }
            }
            Sim::Lava {
                arr1,
                arr2,
                arr3,
                arr4,
                flowing,
                ticks,
            } => {
                *ticks = ticks.wrapping_add(1);
                let w = side as i32;
                for i in 0..w {
                    for j in 0..w {
                        let k = ((j as f32 * std::f32::consts::PI * 2. / side as f32).sin() * 1.2)
                            as i32;
                        let l = ((i as f32 * std::f32::consts::PI * 2. / side as f32).sin() * 1.2)
                            as i32;
                        let mut f = 0.;
                        for x in i - 1..=i + 1 {
                            for y in j - 1..=j + 1 {
                                f += arr1
                                    [((x + k).rem_euclid(w) + (y + l).rem_euclid(w) * w) as usize];
                            }
                        }
                        let at =
                            |x: i32, y: i32| arr3[(x.rem_euclid(w) + y.rem_euclid(w) * w) as usize];
                        let idx = (i + j * w) as usize;
                        arr2[idx] = f / 10.
                            + (at(i, j) + at(i + 1, j) + at(i + 1, j + 1) + at(i, j + 1)) / 4.
                                * 0.8;
                        arr3[idx] += arr4[idx] * 0.01;
                        if arr3[idx] < 0. {
                            arr3[idx] = 0.;
                        }
                        arr4[idx] -= 0.06;
                        if rng.next() < 0.005 {
                            arr4[idx] = 1.5;
                        }
                    }
                }
                std::mem::swap(arr1, arr2);
                let shift = if *flowing {
                    (*ticks as usize / 3 % side) * side
                } else {
                    0
                };
                for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let f = (arr1[(i + area - shift) % area] * 2.).clamp(0., 1.);
                    px[0] = (f * 100. + 155.) as u8;
                    px[1] = (f * f * 255.) as u8;
                    px[2] = (f * f * f * f * 128.) as u8;
                    px[3] = 255;
                }
            }
            Sim::Fire { arr1, arr2, kind } => {
                const H: usize = 20;
                for i in 0..W {
                    for j in 0..H {
                        let mut k = 15;
                        let mut f = arr1[i + (j + 1) % H * W] * k as f32;
                        for x in i as i32 - 1..=i as i32 + 1 {
                            for y in j..=j + 1 {
                                if x >= 0 && (x as usize) < W && y < H {
                                    f += arr1[x as usize + y * W];
                                }
                                k += 1;
                            }
                        }
                        arr2[i + j * W] = f / (k as f32 * (1. + 0.06));
                        if j >= 17 {
                            arr2[i + j * W] = (rng.next() * rng.next() * rng.next() * 4.
                                + rng.next() * 0.1
                                + 0.2) as f32;
                        }
                    }
                }
                std::mem::swap(arr1, arr2);
                for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let f = (arr1[i] * 1.8).clamp(0., 1.);
                    let f10 = f.powi(10);
                    let (r, g, b) = match kind {
                        FireKind::Cold => {
                            let c = (f * 155. + 100.) as u8;
                            (c, c, c)
                        }
                        FireKind::Sulfuric => (
                            (f * 200. + 55.) as u8,
                            (f * 155. + 100.) as u8,
                            (f10 * 255.) as u8,
                        ),
                        FireKind::Normal => (
                            (f * 155. + 100.) as u8,
                            (f * f * 255.) as u8,
                            (f10 * 255.) as u8,
                        ),
                    };
                    px.copy_from_slice(&[r, g, b, if f < 0.5 { 0 } else { 255 }]);
                }
            }
            Sim::Portal { frames, tick } => {
                *tick = tick.wrapping_add(1);
                out.copy_from_slice(&frames[*tick as usize & 31]);
            }
        }
    }
}

/// `DynamicTexturePortal.postInit` with `java.util.Random(100)` jitter.
fn portal_frames() -> Vec<[u8; AREA * 4]> {
    let mut rng = bta_core::rng::JavaRandom::new(100);
    (0..32)
        .map(|frame| {
            let mut data = [0u8; AREA * 4];
            for x in 0..W {
                for y in 0..W {
                    let mut f = 0.;
                    for k in 0..2 {
                        // BTA computes `width * (k / 2)`, which is zero for both swirls.
                        let mut fx = x as f32 / W as f32 * 2.;
                        let mut fy = y as f32 / W as f32 * 2.;
                        if fx < -1. {
                            fx += 2.;
                        }
                        if fx >= 1. {
                            fx -= 2.;
                        }
                        if fy < -1. {
                            fy += 2.;
                        }
                        if fy >= 1. {
                            fy -= 2.;
                        }
                        let d = fx * fx + fy * fy;
                        let mut a = (fy as f64).atan2(fx as f64) as f32
                            + (frame as f32 / 32. * std::f32::consts::PI * 2. - d * 10.
                                + (k * 2) as f32)
                                * (k * 2 - 1) as f32;
                        a = (a.sin() + 1.) / 2.;
                        a /= d + 1.;
                        f += a * 0.5;
                    }
                    f += rng.next_float() * 0.1;
                    let i = (y * W + x) * 4;
                    data[i] = (f * f * 200. + 55.) as i32 as u8;
                    data[i + 1] = (f * f * f * f * 255.) as i32 as u8;
                    data[i + 2] = (f * 100. + 155.) as i32 as u8;
                    data[i + 3] = (f * 100. + 155.) as i32 as u8;
                }
            }
            data
        })
        .collect()
}

#[derive(Clone)]
struct Procedural {
    layer: u16,
    sim: Sim,
    pixels: Vec<u8>,
    repeat: bool,
}

impl Procedural {
    fn frame(&self) -> Vec<u8> {
        if !self.repeat {
            return self.pixels.clone();
        }
        // DynamicTextureWaterFlow and LavaFlowing address the half-size field modulo each axis.
        let row = (self.pixels.len() / 4).isqrt() * 4;
        let mut frame = Vec::with_capacity(self.pixels.len() * 4);
        for line in self.pixels.chunks_exact(row) {
            frame.extend_from_slice(line);
            frame.extend_from_slice(line);
        }
        frame.extend_from_within(..);
        frame
    }
}

struct FrameAnimation {
    anim: TextureAnimation,
    /// Exclusive end tick of each slot when the delays vary.
    frame_ends: Vec<u64>,
    last: Option<FrameSample>,
    random: Option<Box<RandomFrames>>,
}

// DynamicTextureCustom.progressFrame reads the delay before picking a new
// slot. Repeats are possible, and the first draw has no previous frame.
struct RandomFrames {
    rng: bta_core::rng::JavaRandom,
    slot: usize,
    from: Option<u16>,
    to: Option<u16>,
    remaining: u32,
    duration: u32,
}

impl RandomFrames {
    fn advance(&mut self, anim: &TextureAnimation, steps: u64) -> FrameSample {
        let slots = if anim.frame_order.is_empty() {
            usize::from(anim.frame_count)
        } else {
            anim.frame_order.len()
        };
        for _ in 0..steps {
            self.remaining = self.remaining.saturating_sub(1);
            if self.remaining == 0 {
                self.duration = anim
                    .frame_times
                    .get(self.slot)
                    .copied()
                    .unwrap_or(anim.frame_time)
                    .max(1);
                self.remaining = self.duration;
                self.slot = self.rng.next_int_bounded(slots as i32) as usize;
                self.from = self.to;
                self.to = Some(
                    anim.frame_order
                        .get(self.slot)
                        .copied()
                        .unwrap_or(self.slot as u16),
                );
            }
        }
        let to = self.to.expect("animation advances at least one tick");
        FrameSample::sample(
            anim.interpolate,
            self.from,
            to,
            self.remaining,
            self.duration,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameSample {
    Frame(u16),
    Blend {
        from: u16,
        to: u16,
        remaining: u32,
        duration: u32,
    },
}

impl FrameSample {
    fn sample(
        interpolate: bool,
        from: Option<u16>,
        to: u16,
        remaining: u32,
        duration: u32,
    ) -> Self {
        let Some(from) = from.filter(|_| interpolate) else {
            return Self::Frame(to);
        };
        if remaining == duration || from == to {
            return Self::Frame(from);
        }
        Self::Blend {
            from,
            to,
            remaining,
            duration,
        }
    }
}

impl FrameAnimation {
    fn new(anim: &TextureAnimation, seed: i64) -> Self {
        let mut end = 0;
        let frame_ends = anim
            .frame_times
            .iter()
            .map(|&duration| {
                end += u64::from(duration.max(1));
                end
            })
            .collect();
        Self {
            anim: anim.clone(),
            frame_ends,
            last: None,
            random: anim.random.then(|| {
                Box::new(RandomFrames {
                    rng: bta_core::rng::JavaRandom::new(seed),
                    slot: 0,
                    from: None,
                    to: None,
                    remaining: 0,
                    duration: 0,
                })
            }),
        }
    }

    fn frame_at(&self, tick: u64) -> FrameSample {
        let a = &self.anim;
        let order_len = if a.frame_order.is_empty() {
            usize::from(a.frame_count)
        } else {
            a.frame_order.len()
        };
        let time = u64::from(a.frame_time.max(1));
        let (slot, remaining, duration) = if let Some(&period) = self.frame_ends.last() {
            let phase = tick % period;
            let slot = self.frame_ends.partition_point(|&end| end <= phase);
            (
                slot,
                (self.frame_ends[slot] - phase) as u32,
                a.frame_times[slot].max(1),
            )
        } else {
            (
                ((tick / time) % order_len as u64) as usize,
                (time - tick % time) as u32,
                time as u32,
            )
        };
        let pick = |index: usize| a.frame_order.get(index).copied().unwrap_or(index as u16);
        // Java reads the delay for the current slot, then advances the index.
        let to = pick((slot + 1) % order_len);
        let from = (slot != 0 || tick >= u64::from(duration)).then(|| pick(slot));
        FrameSample::sample(a.interpolate, from, to, remaining, duration)
    }
    fn render(&self, sample: FrameSample, out: &mut [u8]) -> bool {
        let get = |f: u16| {
            let size = self.anim.frames_rgba.len() / usize::from(self.anim.frame_count);
            let start = usize::from(f) * size;
            self.anim.frames_rgba.get(start..start + size)
        };
        let (from, to, remaining, duration) = match sample {
            FrameSample::Frame(index) => (index, index, 1, 1),
            FrameSample::Blend {
                from,
                to,
                remaining,
                duration,
            } => (from, to, remaining, duration),
        };
        let Some(from_pixels) = get(from) else {
            return false;
        };
        if let Some(to_pixels) = get(to).filter(|_| from != to) {
            let blend = 1. - remaining as f32 / duration as f32;
            for ((o, &x), &y) in out.iter_mut().zip(from_pixels).zip(to_pixels) {
                *o = (f32::from(x) * (1. - blend) + f32::from(y) * blend) as u8;
            }
        } else {
            out.copy_from_slice(from_pixels);
        }
        true
    }
}

/// CPU state for every animated layer of the block texture array.
pub(crate) struct DynamicTextures {
    procedural: Vec<Procedural>,
    /// Warmed-up state restored whenever time jumps, so pixels never depend on
    /// how far a previous session ran.
    warm: (Vec<Procedural>, Random),
    frames: Vec<FrameAnimation>,
    stock: Vec<(u16, StockTexture)>,
    stock_tick: u64,
    rng: Random,
    tick: Option<u64>,
    water: WaterStyle,
    /// Layers whose pixels changed since the last [`Self::take_dirty`].
    dirty: Vec<(u16, Vec<u8>)>,
    masks: [Vec<FrameAnimation>; 2],
    pub(crate) dirty_masks: Vec<(usize, u16, Vec<u8>)>,
}

impl DynamicTextures {
    pub(crate) fn new(
        atlas: &BlockTextureArray,
        items: &[TextureAnimation],
        enabled: bool,
        custom: bool,
    ) -> Self {
        let find = |name: &str| Some(atlas.layer(name)).filter(|&l| l != 0);
        let portal = |layer: u16| {
            atlas
                .layer_names
                .get(usize::from(layer))
                .is_some_and(|name| {
                    [
                        "minecraft:block/portal_nether/",
                        "minecraft:block/portal_drift/",
                    ]
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
                })
        };
        let animate =
            |a: &&TextureAnimation| enabled && a.frame_count > 1 && (custom || portal(a.layer));
        let animated: rustc_hash::FxHashSet<u16> = atlas
            .animations
            .iter()
            .filter(|a| u32::from(a.layer) < atlas.layers)
            .filter(animate)
            .map(|a| a.layer)
            .collect();
        let mut procedural = Vec::new();
        let mut add = |name: &str, sim: Sim| {
            if let Some(layer) = find(name).filter(|l| enabled && !animated.contains(l)) {
                let repeat = matches!(sim, Sim::WaterFlow { .. } | Sim::Lava { flowing: true, .. });
                let mut sim = sim;
                let area = match &mut sim {
                    Sim::WaterStill {
                        cur,
                        next,
                        heat,
                        heata,
                    }
                    | Sim::WaterFlow {
                        cur,
                        next,
                        heat,
                        heata,
                        ..
                    }
                    | Sim::Lava {
                        arr1: cur,
                        arr2: next,
                        arr3: heat,
                        arr4: heata,
                        ..
                    } => {
                        let sprite = atlas.sprites[layer as usize];
                        let side = sprite.width as usize / if repeat { 2 } else { 1 };
                        if side == 0
                            || sprite.width != sprite.height
                            || (repeat && !sprite.width.is_multiple_of(2))
                        {
                            return;
                        }
                        for field in [cur, next, heat, heata] {
                            field.resize(side * side, 0.);
                        }
                        side * side
                    }
                    _ => AREA,
                };
                procedural.push(Procedural {
                    layer,
                    sim,
                    pixels: vec![0; area * 4],
                    repeat,
                });
            }
        };
        add(
            "minecraft:block/fluid/water/still",
            Sim::WaterStill {
                cur: Vec::new(),
                next: Vec::new(),
                heat: Vec::new(),
                heata: Vec::new(),
            },
        );
        add(
            "minecraft:block/fluid/water/flowing",
            Sim::WaterFlow {
                cur: Vec::new(),
                next: Vec::new(),
                heat: Vec::new(),
                heata: Vec::new(),
                ticks: 0,
            },
        );
        for (name, flowing) in [
            ("minecraft:block/fluid/lava/still", false),
            ("minecraft:block/fluid/lava/flowing", true),
        ] {
            add(
                name,
                Sim::Lava {
                    arr1: Vec::new(),
                    arr2: Vec::new(),
                    arr3: Vec::new(),
                    arr4: Vec::new(),
                    flowing,
                    ticks: 0,
                },
            );
        }
        for (name, kind) in [
            ("minecraft:block/fire", FireKind::Normal),
            ("minecraft:block/fire_cold", FireKind::Cold),
            ("minecraft:block/fire_sulfuric", FireKind::Sulfuric),
        ] {
            add(
                name,
                Sim::Fire {
                    arr1: vec![0.; W * 20],
                    arr2: vec![0.; W * 20],
                    kind,
                },
            );
        }
        add(
            "minecraft:block/portal_nether",
            Sim::Portal {
                frames: portal_frames(),
                tick: 0,
            },
        );
        let mut stock = Vec::new();
        if enabled {
            let tile = |name: &str| {
                let layer = find(name)?;
                let source: Tile = atlas.layer_rgba(layer).try_into().ok()?;
                Some(source)
            };
            for color in ["blue", "orange", "green", "red"] {
                let name = format!("minecraft:block/lantern_firefly/{color}");
                if let Some(layer) = find(&name).filter(|l| !animated.contains(l))
                    && let Some(source) = tile(&name)
                {
                    stock.push((layer, StockTexture::Firefly(Box::new(source))));
                }
            }
            if let (Some(background), Some(dial)) = (
                tile("minecraft:block/trommel/active_front_background"),
                tile("minecraft:block/trommel/active_front_foreground"),
            ) {
                let images = Arc::new((background, dial));
                for (name, clockwise) in [
                    ("minecraft:block/trommel/active_front", false),
                    ("minecraft:block/trommel/active_back", true),
                ] {
                    if let Some(layer) = find(name).filter(|l| !animated.contains(l)) {
                        stock.push((
                            layer,
                            StockTexture::Trommel {
                                images: images.clone(),
                                angle: 0.,
                                clockwise,
                            },
                        ));
                    }
                }
            }
        }
        // A texture and its masks consume the same random frame sequence.
        let seeds = std::hash::RandomState::new();
        let animation = |a: &TextureAnimation| {
            use std::hash::BuildHasher;
            FrameAnimation::new(a, seeds.hash_one(a.layer) as i64)
        };
        let frames = atlas
            .animations
            .iter()
            .filter(|a| u32::from(a.layer) < atlas.layers)
            .chain(items)
            .filter(animate)
            .map(animation)
            .collect();
        let mut this = Self {
            procedural,
            warm: (Vec::new(), Random(0)),
            frames,
            stock,
            stock_tick: 0,
            rng: Random(0x9e37_79b9_7f4a_7c15),
            tick: None,
            water: DEFAULT_WATER,
            dirty: Vec::new(),
            masks: atlas
                .mask_animations
                .each_ref()
                .map(|list| list.iter().filter(animate).map(animation).collect()),
            dirty_masks: Vec::new(),
        };
        for _ in 0..WARMUP_TICKS {
            this.step_procedural();
        }
        this.warm = (this.procedural.clone(), this.rng.clone());
        this
    }
    pub(crate) fn set_water_style(&mut self, nether: bool, biome_water: bool) {
        let water = WaterStyle {
            nether,
            biome_water,
        };
        if self.water != water {
            self.water = water;
            self.tick = None;
        }
    }
    fn step_procedural(&mut self) {
        for p in &mut self.procedural {
            p.sim.step(&mut self.rng, self.water, &mut p.pixels);
        }
    }
    /// Advance to an absolute game tick. The first call, and any jump backwards
    /// or further than [`MAX_STEPS_PER_UPDATE`], restores the warmed-up state, so
    /// the pixels only depend on the ticks stepped since then.
    pub(crate) fn advance_to(&mut self, tick: u64) {
        if self.tick == Some(tick) {
            return;
        }
        let steps = match self.tick {
            Some(prev) if tick >= prev && tick - prev <= MAX_STEPS_PER_UPDATE => tick - prev,
            _ => {
                self.procedural.clone_from(&self.warm.0);
                self.rng = self.warm.1.clone();
                // Publish the warmed-up procedural pixels.
                for p in &self.procedural {
                    self.dirty.push((p.layer, p.frame()));
                }
                0
            }
        };
        self.tick = Some(tick);
        for s in 0..steps {
            self.step_procedural();
            if s + 1 == steps {
                for p in &self.procedural {
                    self.dirty.push((p.layer, p.frame()));
                }
            }
        }
        let reset = steps == 0;
        if reset {
            self.stock_tick = 0;
        }
        let steps = steps.max(1);
        self.stock_tick += steps;
        for (layer, animation) in &mut self.stock {
            self.dirty.push((
                *layer,
                animation.update(self.stock_tick, steps, reset).to_vec(),
            ));
        }
        let update = |f: &mut FrameAnimation| {
            let frame = match &mut f.random {
                Some(random) => random.advance(&f.anim, steps),
                None => f.frame_at(tick),
            };
            if f.last == Some(frame) {
                return None;
            }
            let mut pixels = vec![0; f.anim.frames_rgba.len() / usize::from(f.anim.frame_count)];
            f.last = Some(frame);
            f.render(frame, &mut pixels)
                .then_some((f.anim.layer, pixels))
        };
        self.dirty.extend(self.frames.iter_mut().filter_map(update));
        for (plane, animations) in self.masks.iter_mut().enumerate() {
            for (layer, rgba) in animations.iter_mut().filter_map(update) {
                self.dirty_masks
                    .push((plane, layer, bta_assets::atlas::mask_plane(&rgba)));
            }
        }
    }
    pub(crate) fn take_dirty(&mut self) -> std::vec::Drain<'_, (u16, Vec<u8>)> {
        self.dirty.drain(..)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checksum(p: &[u8]) -> u64 {
        p.iter()
            .fold(0u64, |h, &b| h.wrapping_mul(31).wrapping_add(u64::from(b)))
    }

    #[test]
    fn wiki_compass_points_to_world_spawn_and_calendar_tracks_year() {
        let mut sim = bta_world::Sim::new(bta_world::World::new(
            12345,
            bta_world::WorldType::OverworldDefault,
        ))
        .unwrap();
        sim.player.position = glam::DVec3::new(0., 80., 0.);
        sim.player.yaw = 0.;
        for (x, z, tip) in [
            (0, 10, (8, 5)),
            (-10, 0, (13, 7)),
            (10, 0, (3, 7)),
            (0, -10, (8, 9)),
        ] {
            sim.set_world_spawn_position(bta_world::BlockPos { x, y: 80, z });
            let frame = crate::FrameWorld::from_sim(&sim, 2, 0.);
            let mut pixels = [0; 16 * 16 * 4];
            compass_needle(&mut pixels, 16, 16, frame.compass_angle);
            let start = (tip.1 * 16 + tip.0) * 4;
            assert_eq!(&pixels[start..start + 4], &[255, 20, 20, 255], "{x}, {z}");
        }
        let Some(cache) = bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
        else {
            return;
        };
        let assets = bta_assets::PreparedAssets::load(&cache).unwrap();
        let mut calendar = InstrumentTexture::load(&assets, 1, Instrument::Calendar).unwrap();
        let mut frame = crate::FrameWorld::from_sim(&sim, 2, 0.);
        let mut faces = std::collections::BTreeSet::new();
        for quarter in 0..4 {
            frame.season =
                bta_world::seasons::SeasonState::new(quarter * bta_world::seasons::SEASON_TICKS);
            for step in 0..100 {
                calendar
                    .update(quarter as u64 * 100 + step, &frame)
                    .unwrap();
            }
            let target = (quarter as f64 - 1.) * std::f64::consts::FRAC_PI_2;
            assert!((calendar.angle - target).abs() < 0.001);
            faces.insert(checksum(&calendar.pixels));
        }
        assert_eq!(faces.len(), 4);
    }

    #[test]
    fn stock_and_procedural_animations() {
        // Exercise the clock mask even without a prepared asset cache.
        let dial = [
            10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160,
        ];
        for (angle, expected) in [
            (0., [25, 30, 35, 80]),
            (std::f64::consts::PI, [45, 50, 55, 120]),
        ] {
            let mut face = [128, 0, 128, 255, 1, 2, 3, 255, 0, 0, 0, 0, 0, 0, 0, 0];
            rotate_dial(&mut face, 2, 2, &dial, 2, angle);
            assert_eq!(face[..4], expected);
            assert_eq!(face[4..8], [1, 2, 3, 255]);
        }
        {
            let mut out = [0u8; AREA * 4];
            let mut run = |mut sim: Sim| {
                let mut rng = Random(7);
                let mut sums = vec![];
                for _ in 0..WARMUP_TICKS + 3 {
                    sim.step(&mut rng, DEFAULT_WATER, &mut out);
                    sums.push(checksum(&out));
                }
                sums
            };
            let water = || Sim::WaterStill {
                cur: zeroed(),
                next: zeroed(),
                heat: zeroed(),
                heata: zeroed(),
            };
            let a = run(water());
            assert_eq!(a, run(water()));
            assert_ne!(a[a.len() - 1], a[a.len() - 2], "water must move each tick");
            let fire = run(Sim::Fire {
                arr1: vec![0.; W * 20],
                arr2: vec![0.; W * 20],
                kind: FireKind::Normal,
            });
            assert_ne!(fire[fire.len() - 1], fire[fire.len() - 2]);
        }
        {
            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let assets = bta_assets::PreparedAssets::load(&cache).unwrap();
            // Pinned DynamicTextureCustom, ember, java.util.Random seed 0.
            let ember = assets.atlas.layer("minecraft:block/ember");
            let anim = assets
                .atlas
                .animations
                .iter()
                .find(|a| a.layer == ember)
                .unwrap();
            let mut frames = FrameAnimation::new(anim, 0);
            let mut pixels = vec![0; anim.frames_rgba.len() / usize::from(anim.frame_count)];
            for hash in [
                102132451,
                102132451,
                102132451,
                102132451,
                1099807709,
                43570695,
                -1669346108,
                -1051424322,
                1632237671,
                1986772965,
            ] {
                let sample = frames.random.as_mut().unwrap().advance(anim, 1);
                assert!(frames.render(sample, &mut pixels));
                assert_eq!(
                    pixels.iter().fold(1i32, |h, &b| h
                        .wrapping_mul(31)
                        .wrapping_add(i32::from(b as i8))),
                    hash
                );
            }
            // Arrays.hashCode of pinned DynamicTextureClock.update() RGBA after
            // 6 and 100 updates at each successive Overworld time (seed 12345).
            let mut clock = InstrumentTexture::load(&assets, 1, Instrument::Clock).unwrap();
            let source = bta_world::World::new(12345, bta_world::WorldType::OverworldDefault);
            let mut world = crate::FrameWorld {
                source: Some(&source),
                ..Default::default()
            };
            let mut tick = 0;
            for (time, moving, settled) in [
                (6000, -1456737334, -1456737334),
                (12300, 821353019, 518546094),
                (18000, 587841224, 903779128),
                (24000, -1697729643, -695196038),
                (30000, 1732692463, -1456737334),
            ] {
                world.season.time = time;
                for step in 1..=100 {
                    tick += 1;
                    let pixels = clock.update(tick, &world).unwrap();
                    if step == 6 || step == 100 {
                        let hash = pixels.iter().fold(1i32, |h, &b| {
                            h.wrapping_mul(31).wrapping_add(i32::from(b as i8))
                        });
                        assert_eq!(hash, if step == 6 { moving } else { settled });
                        assert!(clock.update(tick, &world).is_none());
                    }
                }
            }
            let atlas = &assets.atlas;
            let mut fluids = DynamicTextures::new(atlas, &[], true, true);
            fluids.advance_to(0);
            let updates: std::collections::BTreeMap<_, _> = fluids.take_dirty().collect();
            // Pinned DynamicTexture updates with the same noise stream for 80 ticks.
            for (fluid, still, flowing) in [
                ("water", 0x53fb2dc0babdf3f3, 0x701d36c7cb10c694),
                ("lava", 0x44d4798feca6e091, 0xc7962d29740af0cc),
            ] {
                let still_layer = atlas.layer(&format!("block/fluid/{fluid}/still"));
                assert_eq!(checksum(&updates[&still_layer]), still);
                let layer = atlas.layer(&format!("block/fluid/{fluid}/flowing"));
                let frame = &updates[&layer];
                assert_eq!(checksum(frame), flowing);
                assert_eq!(frame.len(), 32 * 32 * 4);
                assert_eq!(frame[..2048], frame[2048..]);
                for row in frame.as_chunks::<128>().0 {
                    assert_eq!(row[..64], row[64..]);
                }
            }
            let ruby_image = assets.load_texture("item/rubyglass_crystal.png").unwrap();
            let ruby_metadata = std::fs::read(
                cache
                    .join(bta_assets::paths::ASSETS_DIR)
                    .join("textures/item/rubyglass_crystal.png.mcmeta"),
            )
            .unwrap();
            let mut ruby =
                bta_assets::atlas::decode_item_animation(&ruby_image, &ruby_metadata).unwrap();
            ruby.layer = u16::try_from(atlas.layers).unwrap();
            assert_eq!(
                (ruby.frame_count, ruby.frame_time, ruby.interpolate),
                (8, 4, true)
            );
            let items = [ruby];

            // FNV-1a accumulates all RGBA bytes over 128 consecutive pinned-client updates.
            let mut expected = [
                ("block/lantern_firefly/blue", 0x18defb99df199e59),
                ("block/lantern_firefly/orange", 0x0c4f0844744ee87b),
                ("block/lantern_firefly/green", 0x36390537aa3b2655),
                ("block/lantern_firefly/red", 0x08c00bbfcfc4d0ad),
                ("block/trommel/active_front", 0x23c717c382232165),
                ("block/trommel/active_back", 0xf811e4d263cf332a),
                ("block/portal_nether/purple", 0x181b91be4bc35ee5),
                ("block/portal_drift/blue", 0xdb3864352291c91d),
                ("item/rubyglass_crystal", 0xd4c8efa4aeb67cce),
            ]
            .map(|(name, hash)| {
                let layer = if name.starts_with("item/") {
                    items[0].layer
                } else {
                    atlas.layer(&format!("minecraft:{name}"))
                };
                assert_ne!(layer, 0, "{name}");
                (name, layer, hash)
            });
            expected.sort_by_key(|(_, layer, _)| *layer);
            for (enabled, custom) in [(false, true), (true, false), (true, true)] {
                let mut textures = DynamicTextures::new(atlas, &items, enabled, custom);
                let mut hashes = [0xcbf29ce484222325u64; 9];
                let mut latest = [const { None }; 9];
                for tick in 0..128 {
                    textures.advance_to(tick);
                    for (layer, pixels) in textures.take_dirty() {
                        if let Ok(index) = expected.binary_search_by_key(&layer, |entry| entry.1) {
                            latest[index] = Some(pixels);
                        }
                    }
                    for (hash, pixels) in hashes.iter_mut().zip(&latest) {
                        if let Some(pixels) = pixels {
                            for &byte in pixels {
                                *hash = (*hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                            }
                        }
                    }
                }
                for ((name, layer, expected), actual) in expected.into_iter().zip(hashes) {
                    let animated = enabled && (custom || layer != items[0].layer);
                    assert_eq!(
                        actual,
                        if animated {
                            expected
                        } else {
                            0xcbf29ce484222325
                        },
                        "{name}, enabled={enabled}, custom={custom}"
                    );
                }
            }
        }
        {
            let style = |nether, biome_water| WaterStyle {
                nether,
                biome_water,
            };
            let mut px = [0u8; 4];
            water_rgba(1., style(false, true), &mut px);
            // r=64 g=114 b=255 -> gray 144, alpha 146 + 50.
            assert_eq!(px, [144, 144, 144, 196]);
            water_rgba(0., style(true, true), &mut px);
            assert_eq!(px[3], 225);
            // Without BIOME_WATER the texture keeps its own colour.
            water_rgba(1., style(false, false), &mut px);
            assert_eq!(px, [64, 114, 255, 196]);
            water_rgba(1., style(true, false), &mut px);
            // Alpha 225 + 50 clamps to 255.
            assert_eq!(px, [76, 34, 19, 255]);
        }
        {
            let mut sim = Sim::Lava {
                arr1: vec![0.5; AREA],
                arr2: zeroed(),
                arr3: zeroed(),
                arr4: vec![-10.; AREA],
                flowing: false,
                ticks: 0,
            };
            let mut out = [0u8; AREA * 4];
            sim.step(&mut Random(1), DEFAULT_WATER, &mut out);
            // f = 9 * 0.5 / 10 * 2 = 0.9.
            assert_eq!(&out[..4], &[245, 206, 83, 255]);
        }
        {
            let frames = portal_frames();
            assert_eq!(frames.len(), 32);
            assert_ne!(frames[0], frames[8]);
        }
    }

    #[test]
    fn custom_animation_settings_and_interpolation() {
        {
            let mut atlas = BlockTextureArray::default();
            atlas.layers = 2;
            let mut frames = vec![0; 2 * 64 * 64 * 4];
            let end = frames.len();
            frames[end - 4..].copy_from_slice(&[183, 117, 23, 255]);
            let mut anim = TextureAnimation {
                layer: 1,
                frame_count: 2,
                frame_time: 3,
                frames_rgba: frames,
                ..Default::default()
            };
            atlas.animations.push(anim.clone());
            anim.frame_time = 1;
            atlas.mask_animations[1].push(anim);
            let mut textures = DynamicTextures::new(&atlas, &[], true, true);
            textures.advance_to(0);
            let (_, pixels) = textures.take_dirty().next().unwrap();
            assert_eq!(&pixels[64 * 64 * 4 - 4..], &[183, 117, 23, 255]);
            assert_eq!(textures.dirty_masks.pop().unwrap().2[4095], 183);
            textures.advance_to(1);
            assert_eq!(textures.take_dirty().count(), 0);
            assert_eq!(textures.dirty_masks.pop().unwrap().2[4095], 0);
        }
        {
            let mut atlas = BlockTextureArray::default();
            atlas.layers = 2;
            atlas.animations.push(TextureAnimation {
                layer: 1,
                frame_count: 2,
                frame_time: 1,
                frames_rgba: [vec![17; AREA * 4], vec![29; AREA * 4]].concat(),
                ..Default::default()
            });
            for (enabled, custom) in [(false, true), (true, false), (true, true)] {
                let mut textures = DynamicTextures::new(&atlas, &[], enabled, custom);
                for (tick, value) in [(0, 29), (1, 17)] {
                    textures.advance_to(tick);
                    let updates: Vec<_> = textures.take_dirty().collect();
                    if enabled && custom {
                        assert_eq!(updates, [(1, vec![value; AREA * 4])]);
                    } else {
                        assert!(updates.is_empty());
                    }
                }
            }
        }
        {
            let mut atlas = BlockTextureArray::default();
            atlas.layers = 2;
            atlas.animations.push(TextureAnimation {
                layer: 1,
                frame_count: 3,
                frame_time: 3,
                frame_order: vec![2, 0, 1],
                frame_times: vec![2, 20, 3],
                frames_rgba: [vec![20; AREA * 4], vec![61; AREA * 4], vec![88; AREA * 4]].concat(),
                ..Default::default()
            });
            for (interpolate, expected) in [
                (false, [20, 20, 61, 61, 88, 88, 20, 61]),
                (true, [20, 20, 20, 22, 61, 70, 88, 20]),
            ] {
                atlas.animations[0].interpolate = interpolate;
                let mut textures = DynamicTextures::new(&atlas, &[], true, true);
                let mut pixels = vec![0; AREA * 4];
                for (tick, value) in [0, 1, 2, 3, 22, 23, 25, 2].into_iter().zip(expected) {
                    textures.advance_to(tick);
                    for (layer, rgba) in textures.take_dirty() {
                        assert_eq!(layer, 1);
                        pixels = rgba;
                    }
                    assert_eq!(
                        pixels,
                        [value; AREA * 4],
                        "tick {tick}, interpolate {interpolate}"
                    );
                }
            }
        }
    }
}
