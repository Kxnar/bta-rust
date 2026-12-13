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
        if !self.is_precipitation() {
            return None;
        }
        if position.y < world.height(position.x, position.z)? {
            return None;
        }
        self.falls_in(world.biome_at(position)?)
    }
    /// What falls in `biome`, or `None` where `Biome.blockedWeathers` lists this weather.
    fn falls_in(self, biome: &str) -> Option<Self> {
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
    fn is_precipitation(self) -> bool {
        matches!(
            self,
            Self::Rain | Self::Snow | Self::Storm | Self::WinterSnow | Self::BloodRain
        )
    }
    /// `Weather.isMobDaylightSpawnAllowed`.
    pub(crate) fn mob_daylight_spawns(self) -> bool {
        matches!(self, Self::Storm | Self::BloodRain)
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
    pub(crate) rainbow_ticks: u16,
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
    initial: bool,
    rainbow_day: i64,
    can_have_rainbow: bool,
}
impl WeatherManager {
    pub fn new(kind: WorldType) -> Self {
        Self {
            state: WeatherSnapshot {
                current: Weather::default_for(kind),
                next: None,
                duration: 24000,
                intensity: 1.,
                power: 1.,
                rainbow_ticks: 0,
            },
            initial: true,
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
        rng: &mut JavaRandom,
    ) {
        let duration = duration.unwrap_or_else(|| random_duration(rng));
        let power = power.unwrap_or_else(|| random_power(rng));
        self.override_weather(weather, duration, power);
    }
    pub(crate) fn restore(&mut self, saved: &SavedWeather) {
        if let Some(current) = Weather::from_id(saved.current_id) {
            self.override_weather(current, saved.duration, saved.power);
            self.state.next = Weather::from_id(saved.next_id);
            // The constructor Java loads through ignores the saved intensity.
            self.state.intensity = if self.state.next.is_some() { 0. } else { 1. };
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
    /// `WeatherManager.tick`, drawing from the shared `World.rand`.
    pub fn tick(&mut self, kind: WorldType, season: Season, cycling: bool, rng: &mut JavaRandom) {
        if kind.has_ceiling() {
            return;
        }
        if self.initial {
            self.state.duration = random_duration(rng);
            self.initial = false;
        }
        if let Some(next) = self.state.next {
            self.state.intensity = (self.state.intensity - 0.002).max(0.);
            if self.state.intensity < 0.5
                && self.can_have_rainbow
                && self.state.rainbow_ticks == 0
                && matches!(
                    self.state.current,
                    Weather::Rain | Weather::Storm | Weather::BloodRain
                )
                && !next.is_precipitation()
            {
                self.state.rainbow_ticks = (600 + rng.next_int_bounded(1800)) as u16;
            }
            if self.state.intensity == 0. {
                self.state.current = next;
                self.state.next = None;
                self.state.power = random_power(rng);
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
                        | WorldType::Debug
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
                let roll = rng.next_float();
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
            self.state.duration = random_duration(rng);
        }
    }
    /// `World.updateSeasonAndLight` rolls each day's rainbow chance; the tick then
    /// ends by counting the rainbow down.
    pub(crate) fn update_day(&mut self, time: i64, rng: &mut JavaRandom) {
        let day = time / 24000;
        if day != self.rainbow_day {
            self.rainbow_day = day;
            self.can_have_rainbow = rng.next_int_bounded(3) == 0;
        }
        self.state.rainbow_ticks = self.state.rainbow_ticks.saturating_sub(1);
    }
    /// The weather a chunk decorated now is settled under, if there is any.
    pub fn load_weather(&self, season: Season) -> Option<LoadWeather> {
        self.active_weather().map(|weather| LoadWeather {
            weather,
            power: self.state.power,
            clean_up: clears_snow(season),
        })
    }
}

/// `getRandomWeatherDuration`.
fn random_duration(rng: &mut JavaRandom) -> i64 {
    (rng.next_float() * 36000. + 6000.) as i64
}
/// `getRandomWeatherPower`.
fn random_power(rng: &mut JavaRandom) -> f32 {
    rng.next_float() * 0.5 + 0.5
}

/// `LAYER_SNOW` data bit set on snow a player placed (`MASK_PERMANENT`).
const PERMANENT_SNOW: u8 = 0x80;

/// `Season.letWeatherCleanUpSnow`: every overworld season but winter, which is also
/// the only one with `hasDeeperSnow`.
fn clears_snow(season: Season) -> bool {
    season != Season::Winter
}

/// `BiomeTags.HAS_SURFACE_SNOW`.
fn has_surface_snow(biome: Option<&str>) -> bool {
    matches!(
        biome,
        Some(
            "minecraft:overworld.taiga"
                | "minecraft:overworld.tundra"
                | "minecraft:overworld.glacier"
                | "minecraft:overworld.legacy.taiga"
                | "minecraft:overworld.legacy.tundra"
        )
    )
}

/// `Weather.doEnvironmentUpdate` for one column. Returns the column's strike
/// target when a storm calls down lightning.
pub fn environment_update(
    world: &mut World,
    state: WeatherSnapshot,
    season: Season,
    rng: &mut JavaRandom,
    (x, z): (i32, i32),
    mobs: impl FnOnce() -> Vec<crate::Aabb>,
) -> Option<BlockPos> {
    if matches!(state.current, Weather::Snow | Weather::WinterSnow) {
        snow_column(world, state, rng, x, z, season);
        return None;
    }
    if clears_snow(season) && rng.next_int_bounded(4) == 0 {
        clear_snow_column(world, x, z);
    }
    if !matches!(state.current, Weather::Storm | Weather::BloodRain)
        || rng.next_int_bounded(((100000. * (1. / state.power)) as i32).max(1)) != 0
    {
        return None;
    }
    lightning_target(world, state.current, rng, x, z, &mobs())
}

fn clear_snow_column(world: &mut World, x: i32, z: i32) {
    use crate::{Direction, ids::*};
    let Some(y) = world.height(x, z) else {
        return;
    };
    let p = BlockPos { x, y, z };
    if world.block(p) == LAYER_SNOW {
        let depth = world.meta(p);
        if depth & PERMANENT_SNOW != 0 {
            return;
        }
        if depth > 0 {
            world.set_metadata_without_neighbor_updates(p, depth - 1);
        } else if !has_surface_snow(world.biome_at(p)) {
            world.set_block(p, AIR, 0);
        }
    } else if world.block(p.offset(Direction::Down)) == ICE && !has_surface_snow(world.biome_at(p))
    {
        world.set_block(p.offset(Direction::Down), FLUID_WATER_STILL, 0);
    }
}

/// `WeatherSnow.doEnvironmentUpdate`.
fn snow_column(
    world: &mut World,
    state: WeatherSnapshot,
    rng: &mut JavaRandom,
    x: i32,
    z: i32,
    season: Season,
) {
    use crate::{Direction, ids::*};
    let mut chance = (64. * (1. / state.power)) as i32;
    if !clears_snow(season) {
        chance /= 2;
    }
    let snow = rng.next_int_bounded(chance.max(1)) == 0;
    if state.power <= 0.6 {
        return;
    }
    let Some(y) = world.top_surface(x, z) else {
        return;
    };
    let p = BlockPos { x, y, z };
    let biome = world.biome_at(p);
    if y > 255
        || biome.is_none_or(|b| state.current.falls_in(b).is_none())
        || world.packed_light(p) & 15 >= 10
    {
        return;
    }
    let deeper = !clears_snow(season) || biome == Some("minecraft:overworld.glacier");
    let below = p.offset(Direction::Down);
    let ground = world.block(below);
    let block = world.block(p);
    if block == AIR
        && ground != AIR
        && ground != ICE
        && crate::sim::has_layer_support(world, p, LAYER_SNOW)
    {
        if snow {
            world.set_block(p, LAYER_SNOW, 0);
        }
    } else if block == LAYER_SNOW && deeper {
        // `BlockLogicLayerSnow.accumulate`; permanent layers read as full.
        let depth = world.meta(p);
        if snow
            && depth < 6
            && Direction::HORIZONTAL.into_iter().all(|d| {
                let q = p.offset(d);
                let side = world.block(q);
                world.blocks.is_opaque(side) || (side == LAYER_SNOW && world.meta(q) >= depth)
            })
        {
            world.set_metadata_without_neighbor_updates(p, depth + 1);
        }
    } else if ground == FLUID_WATER_STILL
        && world.meta(below) == 0
        && rng.next_float() < state.strength()
        && Direction::HORIZONTAL.into_iter().any(|d| {
            let side = world.block(below.offset(d));
            side == ICE || world.blocks.is_opaque(side)
        })
    {
        world.set_block(below, ICE, 0);
    }
}

/// `BlockLogicLayerSnow.updateTick`: strong block light melts weather snow, and so
/// does a season that clears it outside the snowy biomes.
pub fn snow_layer_melts(world: &World, p: BlockPos, season: Season) -> bool {
    world.meta(p) & PERMANENT_SNOW == 0
        && (world.packed_light(p) & 15 > 11
            || (clears_snow(season) && !has_surface_snow(world.biome_at(p))))
}

/// Weather state `doChunkLoadEffect` reads when a chunk is decorated.
#[derive(Clone, Copy)]
pub struct LoadWeather {
    weather: Weather,
    power: f32,
    clean_up: bool,
}
impl LoadWeather {
    /// `Weather.doChunkLoadEffect`: settle snow and ice over a chunk right after its
    /// decoration. The writes are raw, without notifications or light updates.
    pub fn settle(self, world: &mut World, chunk: crate::ChunkPos) {
        let snowing = matches!(self.weather, Weather::Snow | Weather::WinterSnow);
        if if snowing {
            self.power <= 0.6
        } else {
            !self.clean_up
        } {
            return;
        }
        for x in 0..16 {
            for z in 0..16 {
                let (x, z) = (chunk.x * 16 + x, chunk.z * 16 + z);
                if snowing {
                    self.settle_snow(world, x, z);
                } else {
                    thaw_column(world, x, z);
                }
            }
        }
    }
    fn settle_snow(self, world: &mut World, x: i32, z: i32) {
        use crate::{Direction, ids::*};
        let Some(y) = world.top_surface(x, z).filter(|&y| y < 256) else {
            return;
        };
        let p = BlockPos { x, y, z };
        if world
            .biome_at(p)
            .is_none_or(|b| self.weather.falls_in(b).is_none())
            || world.packed_light(p) & 15 >= 10
        {
            return;
        }
        let below = p.offset(Direction::Down);
        let ground = world.block(below);
        if world.block(p) == AIR
            && ground != ICE
            && crate::sim::has_layer_support(world, p, LAYER_SNOW)
        {
            world.set_block_raw(p, LAYER_SNOW);
        } else if ground == FLUID_WATER_STILL && world.meta(below) == 0 {
            world.set_block_raw(below, ICE);
            let deep = below.offset(Direction::Down);
            if world.block(deep) == FLUID_WATER_STILL {
                world.set_block_raw(deep, FLUID_WATER_FLOWING);
            }
        }
    }
}

fn thaw_column(world: &mut World, x: i32, z: i32) {
    use crate::{Direction, ids::*};
    let Some(y) = world.height(x, z).filter(|&y| y != 0) else {
        return;
    };
    let p = BlockPos { x, y, z };
    let below = p.offset(Direction::Down);
    if world.block(p) == LAYER_SNOW {
        if world.meta(p) & PERMANENT_SNOW != 0 {
            return;
        }
        if !has_surface_snow(world.biome_at(p)) {
            world.set_block_raw(p, AIR);
        }
        world.set_metadata_without_neighbor_updates(p, 0);
    } else if world.block(below) == ICE && !has_surface_snow(world.biome_at(p)) {
        world.set_block_raw(below, FLUID_WATER_STILL);
        world.set_metadata_without_neighbor_updates(below, 0);
    }
}

/// Search the exposed columns used by WeatherStorm, preserving Java's tie order.
pub fn lightning_target(
    world: &World,
    weather: Weather,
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
                .is_none_or(|b| weather.falls_in(b).is_none())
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
