//! Dimension-local weather state and BTA's two-stage transition clock.
use crate::{BlockPos, World, WorldType, seasons::Season};
use bta_core::{level::Weather as SavedWeather, rng::JavaRandom};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Weather {
    Clear,
    Rain,
    Snow,
    Storm,
    Fog,
    HellClear,
    WoodsClear,
    WinterSnow,
    BloodRain,
    Nether,
}
impl Weather {
    fn from_id(id: i32) -> Option<Self> {
        [
            Self::Clear,
            Self::Rain,
            Self::Snow,
            Self::Storm,
            Self::Fog,
            Self::HellClear,
            Self::WoodsClear,
            Self::WinterSnow,
            Self::BloodRain,
        ]
        .get(usize::try_from(id).ok()?)
        .copied()
    }
    pub fn default_for(kind: WorldType) -> Self {
        match kind {
            WorldType::Nether | WorldType::NetherBeta173 | WorldType::NetherSkyblock => {
                Self::Nether
            }
            WorldType::OverworldHell => Self::HellClear,
            WorldType::OverworldWoods => Self::WoodsClear,
            _ => Self::Clear,
        }
    }
    pub fn precipitation(self, biome: &str) -> Option<Self> {
        match (
            self,
            biome.strip_prefix("minecraft:overworld.").unwrap_or(biome),
        ) {
            (Self::Rain | Self::Snow | Self::Storm, "desert")
            | (
                Self::Snow,
                "grasslands" | "outback" | "outback.grassy" | "caatinga" | "caatinga.plains"
                | "rainforest",
            ) => None,
            (Self::Rain | Self::Storm, _) => Some(Self::Rain),
            (Self::Snow | Self::WinterSnow, _) => Some(Self::Snow),
            (Self::BloodRain, _) => Some(Self::BloodRain),
            _ => None,
        }
    }
    pub(crate) fn precipitation_at(self, world: &World, position: BlockPos) -> Option<Self> {
        if !matches!(
            self,
            Self::Rain | Self::Snow | Self::Storm | Self::WinterSnow | Self::BloodRain
        ) {
            return None;
        }
        if position.y < world.height(position.x, position.z)? {
            return None;
        }
        let biome = world.biome_at(position)?;
        let blocks_ordinary = biome.starts_with("minecraft:nether.")
            || matches!(
                biome,
                "minecraft:drift.drift" | "minecraft:overworld.legacy.desert"
            );
        let blocks_snow = matches!(
            biome,
            "minecraft:overworld.legacy.rainforest" | "minecraft:overworld.legacy.savanna"
        );
        if (matches!(self, Self::Rain | Self::Snow | Self::Storm) && blocks_ordinary)
            || (self == Self::Snow && blocks_snow)
        {
            return None;
        }
        self.precipitation(biome)
    }
    pub(crate) fn modify_sky_color(self, sky: [f32; 3], strength: f32) -> [f32; 3] {
        let [r, g, b] = sky;
        let gray = match self {
            Self::Fog => (r * 0.5 + g * 0.5 + b * 0.5) * 0.6,
            Self::Rain | Self::Snow | Self::Storm | Self::WinterSnow | Self::BloodRain => {
                (r * 0.3 + g * 0.59 + b * 0.11) * 0.6
            }
            _ => return sky,
        };
        let color_weight = 1. - strength * 0.75;
        sky.map(|channel| channel * color_weight + gray * (1. - color_weight))
    }
    pub const fn light_subtracted(self) -> u8 {
        match self {
            Self::Rain => 3,
            Self::Snow => 1,
            Self::Storm | Self::BloodRain => 5,
            Self::WoodsClear => 2,
            Self::HellClear => 7,
            _ => 0,
        }
    }
    pub fn fog_distance_multiplier(self) -> f32 {
        match self {
            Self::Rain | Self::Snow => 0.5,
            Self::Storm | Self::BloodRain => 0.4,
            Self::Fog => 0.125,
            _ => 1.,
        }
    }
    pub(crate) fn modify_fog_color(self, [r, g, b]: [f32; 3], strength: f32) -> [f32; 3] {
        let rg = 1. - 0.5 * strength;
        match self {
            Self::Rain => [r * rg, g * rg, b * (1. - 0.4 * strength)],
            Self::Storm | Self::BloodRain => {
                [r * rg * rg, g * rg * rg, b * (1. - 0.4 * strength) * rg]
            }
            _ => [r, g, b],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherSnapshot {
    pub current: Weather,
    pub next: Option<Weather>,
    pub duration: i64,
    pub intensity: f32,
    pub power: f32,
    pub(crate) lightning_flash: u8,
    pub(crate) rainbow_ticks: u16,
    /// Strike location for the tick on which a bolt is spawned.
    pub lightning_strike: Option<BlockPos>,
}
impl WeatherSnapshot {
    pub fn strength(self) -> f32 {
        self.intensity * self.power
    }
    pub(crate) fn fog_distance(self) -> f32 {
        1. - (1. - self.current.fog_distance_multiplier()) * self.strength()
    }
}
pub struct WeatherManager {
    state: WeatherSnapshot,
    rng: JavaRandom,
    initial: bool,
    environment_lcg: i32,
    rainbow_day: i64,
    can_have_rainbow: bool,
}
impl WeatherManager {
    pub fn new(seed: i64, kind: WorldType) -> Self {
        Self {
            state: WeatherSnapshot {
                current: Weather::default_for(kind),
                next: None,
                duration: 24000,
                intensity: 1.,
                power: 1.,
                lightning_flash: 0,
                rainbow_ticks: 0,
                lightning_strike: None,
            },
            rng: JavaRandom::new(seed),
            initial: true,
            environment_lcg: JavaRandom::new(seed).next_int(),
            rainbow_day: 0,
            can_have_rainbow: true,
        }
    }
    pub fn active_weather(&self) -> Option<Weather> {
        (!self.initial && self.state.current != Weather::Nether).then_some(self.state.current)
    }

    pub fn snapshot(&self) -> WeatherSnapshot {
        self.state
    }
    pub fn override_weather(&mut self, weather: Weather, duration: i64, power: f32) {
        self.state.current = weather;
        self.state.duration = duration;
        self.state.intensity = 1.;
        self.state.next = None;
        self.state.power = power.clamp(0., 1.);
        self.initial = false;
    }
    pub fn override_from_command(
        &mut self,
        weather: Weather,
        duration: Option<i64>,
        power: Option<f32>,
    ) {
        let duration = duration.unwrap_or_else(|| self.duration());
        let power = power.unwrap_or_else(|| self.rng.next_float() * 0.5 + 0.5);
        self.override_weather(weather, duration, power);
    }
    pub(crate) fn restore(&mut self, saved: &SavedWeather) {
        if let Some(current) = Weather::from_id(saved.current_id) {
            self.override_weather(current, saved.duration, saved.power);
            self.state.next = Weather::from_id(saved.next_id);
            self.state.intensity = saved.intensity.clamp(0., 1.);
        }
    }
    pub(crate) fn saved(&self) -> SavedWeather {
        SavedWeather {
            current_id: if self.initial || self.state.current == Weather::Nether {
                -1
            } else {
                self.state.current as i32
            },
            next_id: self.state.next.map_or(-1, |w| w as i32),
            duration: self.state.duration,
            intensity: self.state.intensity,
            power: self.state.power,
        }
    }
    fn duration(&mut self) -> i64 {
        (self.rng.next_float() * 36000. + 6000.) as i64
    }
    pub fn tick(&mut self, kind: WorldType, season: Season, cycling: bool) {
        self.state.rainbow_ticks = self.state.rainbow_ticks.saturating_sub(1);
        if kind.is_nether() {
            return;
        }
        if self.initial {
            self.state.duration = self.duration();
            self.initial = false;
        }
        if let Some(next) = self.state.next {
            self.state.intensity = (self.state.intensity - 0.002).max(0.);
            if self.state.intensity < 0.5
                && self.can_have_rainbow
                && self.state.rainbow_ticks == 0
                && matches!(self.state.current, Weather::Rain | Weather::Storm)
                && matches!(next, Weather::Clear | Weather::Fog | Weather::WoodsClear)
            {
                self.state.rainbow_ticks = (600 + self.rng.next_int_bounded(1800)) as u16;
            }
            if self.state.intensity == 0. {
                self.state.current = next;
                self.state.next = None;
                self.state.power = self.rng.next_float() * 0.5 + 0.5;
            }
        } else {
            self.state.intensity = (self.state.intensity + 0.002).min(1.);
        }
        if cycling {
            self.state.duration -= 1;
        }
        if self.state.duration <= 0 {
            let default = Weather::default_for(kind);
            let next = if self.state.current != default {
                default
            } else {
                use Weather::*;
                let choices: &[(Weather, f32)] = match (kind, season) {
                    (WorldType::OverworldWinter, _) => &[(WinterSnow, 1.)],
                    (
                        WorldType::OverworldHell
                        | WorldType::Empty
                        | WorldType::OverworldRetro
                        | WorldType::OverworldClassic
                        | WorldType::OverworldIndev,
                        _,
                    ) => &[],
                    (_, Season::Spring) => &[(Rain, 0.3), (Fog, 0.3)],
                    (_, Season::Summer) => &[(Rain, 0.1), (Storm, 0.1)],
                    (_, Season::Fall) => &[(Rain, 0.2), (Storm, 0.05), (Fog, 0.5)],
                    (_, Season::Winter) => &[(Snow, 0.5), (Fog, 0.25)],
                };
                let roll = self.rng.next_float();
                let mut cumulative = 0.;
                choices
                    .iter()
                    .find(|(_, weight)| {
                        cumulative += weight;
                        roll < cumulative
                    })
                    .map_or(default, |entry| entry.0)
            };
            self.state.next = Some(next);
            self.state.duration = self.duration();
        }
    }
    pub(crate) fn update_day(&mut self, time: i64) {
        let day = time / 24000;
        if day != self.rainbow_day {
            self.rainbow_day = day;
            self.can_have_rainbow = self.rng.next_int_bounded(3) == 0;
        }
    }
    pub(crate) fn environmental_tick(
        &mut self,
        world: &mut crate::World,
        season: Season,
        entities: &crate::entities::Entities,
        player: crate::Aabb,
    ) {
        self.state.lightning_flash = self.state.lightning_flash.saturating_sub(1);
        self.state.lightning_strike = None;
        if world.generator.world_type.is_nether() {
            return;
        }
        let mut loaded: Vec<_> = world.loaded_chunks().collect();
        loaded.sort_unstable();
        for pos in loaded {
            self.environment_lcg = self
                .environment_lcg
                .wrapping_mul(3)
                .wrapping_add(1013904223);
            let column = self.environment_lcg >> 2;
            let x = pos.x.wrapping_mul(16).wrapping_add(column & 15);
            let z = pos.z.wrapping_mul(16).wrapping_add((column / 256) & 15);
            if matches!(self.state.current, Weather::Snow | Weather::WinterSnow) {
                snow_column(
                    world,
                    self.state,
                    &mut self.rng,
                    x,
                    z,
                    season == Season::Winter,
                );
                continue;
            }
            if season != Season::Winter && self.rng.next_int_bounded(4) == 0 {
                clear_snow_column(world, x, z);
            }
            if self.state.current != Weather::Storm {
                continue;
            }
            let chance = (100000. * (1. / self.state.power)) as i32;
            if self.rng.next_int_bounded(chance.max(1)) != 0 {
                continue;
            }
            let mobs: Vec<_> = entities.mob_bounds().chain([player]).collect();
            if let Some(target) = lightning_target(world, &mut self.rng, x, z, &mobs) {
                self.state.lightning_strike = Some(target);
                self.state.lightning_flash = 2;
            }
        }
    }
}

/// BiomeTags.HAS_SURFACE_SNOW, including the legacy biome registrations.
pub(crate) fn has_surface_snow(world: &World, p: BlockPos) -> bool {
    matches!(
        world.biome_at(p),
        Some(
            "minecraft:overworld.taiga"
                | "minecraft:overworld.tundra"
                | "minecraft:overworld.glacier"
                | "minecraft:overworld.legacy.taiga"
                | "minecraft:overworld.legacy.tundra"
        )
    )
}

fn clear_snow_column(world: &mut crate::World, x: i32, z: i32) {
    use crate::{Direction, ids::*};
    let Some(y) = world.height(x, z) else {
        return;
    };
    let p = BlockPos { x, y, z };
    let snowy = has_surface_snow(world, p);
    if world.block(p) == LAYER_SNOW {
        let depth = world.meta(p);
        if depth & 128 != 0 {
            return;
        }
        if depth > 0 {
            world.set_block(p, LAYER_SNOW, depth - 1);
        } else if !snowy {
            world.set_block(p, AIR, 0);
        }
    } else if !snowy && world.block(p.offset(Direction::Down)) == ICE {
        world.set_block(p.offset(Direction::Down), FLUID_WATER_STILL, 0);
    }
}

fn snow_column(
    world: &mut crate::World,
    state: WeatherSnapshot,
    rng: &mut JavaRandom,
    x: i32,
    z: i32,
    deep: bool,
) {
    use crate::{Direction, ids::*};
    let chance = (64. * (1. / state.power)) as i32;
    let accumulate = rng.next_int_bounded(if deep { chance / 2 } else { chance }) == 0;
    if state.power <= 0.6 {
        return;
    }
    let Some(mut y) = world.height(x, z) else {
        return;
    };
    // findTopSolidBlock includes water and glass, and skips plants and snow layers.
    while y < 256 {
        let b = world.block(BlockPos { x, y, z });
        if b == LAYER_SNOW || (!world.blocks.is_solid(b) && !world.blocks.is_liquid(b)) {
            break;
        }
        y += 1;
    }
    let p = BlockPos { x, y, z };
    if world
        .biome_at(p)
        .is_none_or(|b| state.current.precipitation(b).is_none())
        || y <= 0
        || y >= 256
        || world.packed_light(p) & 15 >= 10
    {
        return;
    }
    let below = p.offset(Direction::Down);
    let ground = world.block(below);
    let block = world.block(p);
    if block == AIR && world.blocks.is_solid(ground) && ground != ICE {
        if accumulate {
            world.set_block(p, LAYER_SNOW, 0);
        }
    } else if block == LAYER_SNOW
        && (deep || world.biome_at(p) == Some("minecraft:overworld.glacier"))
    {
        let depth = world.meta(p);
        if accumulate
            && depth < 6
            && Direction::HORIZONTAL.into_iter().all(|d| {
                let q = p.offset(d);
                world.blocks.is_opaque(world.block(q))
                    || (world.block(q) == LAYER_SNOW && world.meta(q) >= depth)
            })
        {
            world.set_block(p, LAYER_SNOW, depth + 1);
        }
    } else if ground == FLUID_WATER_STILL
        && world.meta(below) == 0
        && rng.next_float() < state.strength()
        && Direction::HORIZONTAL.into_iter().any(|d| {
            let b = world.block(below.offset(d));
            b == ICE || world.blocks.is_opaque(b)
        })
    {
        world.set_block(below, ICE, 0);
    }
}

/// Search the exposed columns used by WeatherStorm, preserving Java's tie order.
pub fn lightning_target(
    world: &crate::World,
    rng: &mut JavaRandom,
    x: i32,
    z: i32,
    mobs: &[crate::Aabb],
) -> Option<BlockPos> {
    let mut best = i32::MIN;
    let mut target = None;
    for dx in -32..=32 {
        for dz in -32..32 {
            let x = x.wrapping_add(dx);
            let z = z.wrapping_add(dz);
            let Some(y) = world.height(x, z) else {
                continue;
            };
            let p = BlockPos { x, y, z };
            if world
                .biome_at(p)
                .is_none_or(|b| Weather::Storm.precipitation(b).is_none())
            {
                continue;
            }
            let surface = world.block(BlockPos { x, y: y - 1, z });
            let bounds = crate::Aabb {
                min_x: f64::from(x),
                min_y: f64::from(y),
                min_z: f64::from(z),
                max_x: f64::from(x) + 1.,
                max_y: f64::from(y) + 1.,
                max_z: f64::from(z) + 1.,
            };
            let mob_bonus = if mobs.iter().any(|b| b.intersects(&bounds)) {
                4
            } else {
                0
            };
            let distance = (f64::from(dx * dx + dz * dz).sqrt() / 4.).floor() as i32;
            let weight =
                rng.next_int_bounded(10) + y + conductivity(surface) + mob_bonus - distance;
            if weight > best {
                best = weight;
                target = Some(p);
            }
        }
    }
    target
}

// Material conductivity of blocks in the pinned BTA registry.
fn conductivity(id: u16) -> i32 {
    match id {
        190..=192 | 500..=501 | 572 | 596..=597 | 870..=874 | 920..=923 => -20,
        1..=7
        | 10..=18
        | 20..=21
        | 30
        | 40..=46
        | 120..=123
        | 125..=132
        | 135..=137
        | 141..=153
        | 155..=159
        | 161..=170
        | 172..=177
        | 180
        | 232..=233
        | 260..=261
        | 350..=354
        | 360..=364
        | 370..=374
        | 380..=384
        | 390..=394
        | 400..=404
        | 410..=414
        | 420..=422
        | 430
        | 433..=436
        | 438..=440
        | 490
        | 492
        | 560..=561
        | 640..=641
        | 660..=661
        | 670..=671
        | 722
        | 800..=809
        | 811
        | 820..=822
        | 824
        | 826..=827
        | 850..=853
        | 860..=867
        | 998..=1003
        | 1007..=1021
        | 1025
        | 1032..=1041
        | 1048..=1049
        | 1053..=1055
        | 1065
        | 1070..=1071
        | 1075..=1082
        | 1086..=1092
        | 1100..=1105
        | 1110..=1119 => -5,
        270..=271 | 1062..=1063 => 5,
        124
        | 133..=134
        | 226
        | 431..=432
        | 437
        | 550
        | 571
        | 574
        | 592..=593
        | 598..=601
        | 631..=632
        | 662..=663
        | 890
        | 892
        | 1004..=1006
        | 1050..=1052 => 20,
        _ => 0,
    }
}
