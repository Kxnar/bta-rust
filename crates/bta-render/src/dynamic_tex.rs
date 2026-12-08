//! BTA 8.0.1 procedural `DynamicTexture*` simulations and `.mcmeta` frame
//! animations, stepped once per 20 Hz game tick like `TextureManager`.
//!
//! Every simulation is a direct port of the client classes in
//! `net.minecraft.client.render.dynamictexture`. `Math.random()` is replaced by a
//! seeded generator so headless screenshots are deterministic.
use bta_assets::atlas::{BlockTextureArray, TextureAnimation};

const W: usize = 16;
const AREA: usize = W * W;
/// Ticks simulated before the first frame so fluids start in a settled state.
const WARMUP_TICKS: u32 = 80;
/// Upper bound on catch-up work after a long pause or a large time jump.
const MAX_STEPS_PER_UPDATE: u64 = 40;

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
        cur: Box<[f32; AREA]>,
        next: Box<[f32; AREA]>,
        heat: Box<[f32; AREA]>,
        heata: Box<[f32; AREA]>,
    },
    /// `DynamicTextureWaterFlow`: vertical three-tap sum / 3.2, scrolled one row per tick.
    WaterFlow {
        cur: Box<[f32; AREA]>,
        next: Box<[f32; AREA]>,
        heat: Box<[f32; AREA]>,
        heata: Box<[f32; AREA]>,
        ticks: u32,
    },
    /// `DynamicTextureLavaStill` / `DynamicTextureLavaFlowing` (scrolls every 3 ticks).
    Lava {
        arr1: Box<[f32; AREA]>,
        arr2: Box<[f32; AREA]>,
        arr3: Box<[f32; AREA]>,
        arr4: Box<[f32; AREA]>,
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

fn zeroed() -> Box<[f32; AREA]> {
    Box::new([0.; AREA])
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

impl Sim {
    fn step(&mut self, rng: &mut Random, water: WaterStyle, out: &mut [u8; AREA * 4]) {
        match self {
            Sim::WaterStill {
                cur,
                next,
                heat,
                heata,
            } => {
                for i in 0..W {
                    for j in 0..W {
                        let mut f = 0.;
                        for k in i as i32 - 1..=i as i32 + 1 {
                            f += cur[k.rem_euclid(W as i32) as usize + j * W];
                        }
                        next[i + j * W] = f / 3.3 + heat[i + j * W] * 0.8;
                    }
                }
                for i in 0..AREA {
                    heat[i] += heata[i] * 0.05;
                    if heat[i] < 0. {
                        heat[i] = 0.;
                    }
                    heata[i] -= 0.1;
                    if rng.next() < 0.05 {
                        heata[i] = 0.5;
                    }
                }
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
                for i in 0..W {
                    for j in 0..W {
                        let mut f = 0.;
                        for k in j as i32 - 2..=j as i32 {
                            f += cur[i + k.rem_euclid(W as i32) as usize * W];
                        }
                        next[i + j * W] = f / 3.2 + heat[i + j * W] * 0.8;
                    }
                }
                for i in 0..AREA {
                    heat[i] += heata[i] * 0.05;
                    if heat[i] < 0. {
                        heat[i] = 0.;
                    }
                    heata[i] -= 0.3;
                    if rng.next() < 0.2 {
                        heata[i] = 0.5;
                    }
                }
                std::mem::swap(cur, next);
                let shift = (*ticks as usize % W) * W;
                for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let src = (i + AREA - shift) % AREA;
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
                let w = W as i32;
                for i in 0..w {
                    for j in 0..w {
                        let k = ((j as f32 * std::f32::consts::PI * 2. / 16.).sin() * 1.2) as i32;
                        let l = ((i as f32 * std::f32::consts::PI * 2. / 16.).sin() * 1.2) as i32;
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
                    (*ticks as usize / 3 % W) * W
                } else {
                    0
                };
                for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let f = (arr1[(i + AREA - shift) % AREA] * 2.).clamp(0., 1.);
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
    pixels: [u8; AREA * 4],
}

struct FrameAnimation {
    anim: TextureAnimation,
    last: Option<(u16, u16, u16)>,
}
impl FrameAnimation {
    /// Frame pair and interpolation step for the given tick.
    fn frame_at(&self, tick: u64) -> (u16, u16, u16) {
        let a = &self.anim;
        let time = u64::from(a.frame_time.max(1));
        let order_len = if a.frame_order.is_empty() {
            u64::from(a.frame_count.max(1))
        } else {
            a.frame_order.len() as u64
        };
        let slot = (tick / time) % order_len;
        let pick = |s: u64| {
            if a.frame_order.is_empty() {
                s as u16
            } else {
                a.frame_order[s as usize]
            }
        };
        let step = if a.interpolate {
            (tick % time) as u16
        } else {
            0
        };
        (pick(slot), pick((slot + 1) % order_len), step)
    }
    fn render(&self, frame: (u16, u16, u16), out: &mut [u8; AREA * 4]) -> bool {
        let a = &self.anim;
        let get = |f: u16| {
            let start = usize::from(f) * AREA * 4;
            a.frames_rgba.get(start..start + AREA * 4)
        };
        let Some(cur) = get(frame.0) else {
            return false;
        };
        if frame.2 == 0 {
            out.copy_from_slice(cur);
            return true;
        }
        let Some(next) = get(frame.1) else {
            out.copy_from_slice(cur);
            return true;
        };
        let t = f32::from(frame.2) / f32::from(a.frame_time.max(1));
        for ((o, &x), &y) in out.iter_mut().zip(cur).zip(next) {
            *o = (f32::from(x) * (1. - t) + f32::from(y) * t).round() as u8;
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
    rng: Random,
    tick: Option<u64>,
    water: WaterStyle,
    /// Layers whose pixels changed since the last [`Self::take_dirty`].
    dirty: Vec<(u16, [u8; AREA * 4])>,
}

impl DynamicTextures {
    pub(crate) fn new(atlas: &BlockTextureArray, enabled: bool, custom: bool) -> Self {
        let find = |name: &str| Some(atlas.layer(name)).filter(|&l| l != 0);
        let animated: rustc_hash::FxHashSet<u16> = atlas
            .animations
            .iter()
            .filter(|a| enabled && custom && a.frame_count > 1 && u32::from(a.layer) < atlas.layers)
            .map(|a| a.layer)
            .collect();
        let mut procedural = Vec::new();
        let mut add = |name: &str, sim: Sim| {
            if let Some(layer) = find(name).filter(|l| enabled && !animated.contains(l)) {
                procedural.push(Procedural {
                    layer,
                    sim,
                    pixels: [0; AREA * 4],
                });
            }
        };
        add(
            "minecraft:block/fluid/water/still",
            Sim::WaterStill {
                cur: zeroed(),
                next: zeroed(),
                heat: zeroed(),
                heata: zeroed(),
            },
        );
        add(
            "minecraft:block/fluid/water/flowing",
            Sim::WaterFlow {
                cur: zeroed(),
                next: zeroed(),
                heat: zeroed(),
                heata: zeroed(),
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
                    arr1: zeroed(),
                    arr2: zeroed(),
                    arr3: zeroed(),
                    arr4: zeroed(),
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
        let frames = atlas
            .animations
            .iter()
            .filter(|a| {
                enabled
                    && custom
                    && a.frame_count > 1
                    && usize::from(a.layer) < atlas.layers as usize
            })
            .map(|a| FrameAnimation {
                anim: a.clone(),
                last: None,
            })
            .collect();
        let mut this = Self {
            procedural,
            warm: (Vec::new(), Random(0)),
            frames,
            rng: Random(0x9e37_79b9_7f4a_7c15),
            tick: None,
            water: DEFAULT_WATER,
            dirty: Vec::new(),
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
        let steps = match self.tick {
            Some(prev) if tick >= prev && tick - prev <= MAX_STEPS_PER_UPDATE => tick - prev,
            _ => {
                self.procedural.clone_from(&self.warm.0);
                self.rng = self.warm.1.clone();
                // Publish the warmed-up procedural pixels.
                for p in &self.procedural {
                    self.dirty.push((p.layer, p.pixels));
                }
                0
            }
        };
        self.tick = Some(tick);
        for s in 0..steps {
            self.step_procedural();
            if s + 1 == steps {
                for p in &self.procedural {
                    self.dirty.push((p.layer, p.pixels));
                }
            }
        }
        for f in &mut self.frames {
            let frame = f.frame_at(tick);
            if f.last != Some(frame) {
                let mut px = [0u8; AREA * 4];
                if f.render(frame, &mut px) {
                    self.dirty.push((f.anim.layer, px));
                }
                f.last = Some(frame);
            }
        }
    }
    pub(crate) fn take_dirty(&mut self) -> std::vec::Drain<'_, (u16, [u8; AREA * 4])> {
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
    fn simulations_are_deterministic_and_animate() {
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

    #[test]
    fn custom_animation_settings_control_atlas_updates() {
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
            let mut textures = DynamicTextures::new(&atlas, enabled, custom);
            for (tick, value) in [(0, 17), (1, 29)] {
                textures.advance_to(tick);
                let updates: Vec<_> = textures.take_dirty().collect();
                if enabled && custom {
                    assert_eq!(updates, [(1, [value; AREA * 4])]);
                } else {
                    assert!(updates.is_empty());
                }
            }
        }
    }

    #[test]
    fn water_matches_bta_alpha_and_grayscale() {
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

    #[test]
    fn lava_colors_follow_the_bta_ramp() {
        let mut sim = Sim::Lava {
            arr1: Box::new([0.5; AREA]),
            arr2: zeroed(),
            arr3: zeroed(),
            arr4: Box::new([-10.; AREA]),
            flowing: false,
            ticks: 0,
        };
        let mut out = [0u8; AREA * 4];
        sim.step(&mut Random(1), DEFAULT_WATER, &mut out);
        // f = 9 * 0.5 / 10 * 2 = 0.9.
        assert_eq!(&out[..4], &[245, 206, 83, 255]);
    }

    #[test]
    fn portal_frames_cycle_every_32_ticks() {
        let frames = portal_frames();
        assert_eq!(frames.len(), 32);
        assert_ne!(frames[0], frames[8]);
    }
}
