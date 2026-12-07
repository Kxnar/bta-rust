use glam::Vec3;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Season {
    Spring,
    Summer,
    Fall,
    Winter,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeasonConfig {
    Cycle,
    Fixed(Season),
    Hell,
    None,
}
impl SeasonConfig {
    pub fn state(self, time: i64) -> SeasonState {
        match self {
            Self::Cycle => SeasonState::new(time),
            Self::Fixed(season) => SeasonState::fixed(time, season),
            Self::Hell | Self::None => SeasonState::fixed(time, Season::Spring),
        }
    }
}
const SEASONS: [Season; 4] = [Season::Spring, Season::Summer, Season::Fall, Season::Winter];
const DAYS: [f32; 4] = [0.5, 0.6, 0.5, 0.3];
pub const SEASON_TICKS: i64 = 14 * 24000;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeasonState {
    pub time: i64,
    /// Single-season override (e.g. `WorldType::Flat` uses `Some(Season::Summer)`).
    pub fixed: Option<Season>,
}
fn cos_bta(x: f32) -> f32 {
    crate::math::trig(x, true)
}
impl SeasonState {
    pub const fn new(time: i64) -> Self {
        Self { time, fixed: None }
    }
    pub const fn fixed(time: i64, season: Season) -> Self {
        Self {
            time,
            fixed: Some(season),
        }
    }
    pub fn season(&self) -> Season {
        self.fixed
            .unwrap_or_else(|| SEASONS[self.time.div_euclid(SEASON_TICKS).rem_euclid(4) as usize])
    }
    pub fn progress(&self) -> f32 {
        if self.fixed.is_some() {
            return 0.5;
        }
        self.time.rem_euclid(SEASON_TICKS) as f32 / SEASON_TICKS as f32
    }
    pub fn modifier(&self) -> f32 {
        (cos_bta((self.progress() * 2. - 1.) * std::f32::consts::PI) + 1.) / 2.
    }
    /// Daylight interpolates between adjacent seasonal lengths using a cosine curve.
    pub fn blend(&self) -> (Season, Season, f32) {
        if let Some(s) = self.fixed {
            return (s, s, 0.5);
        }
        let i = self.season() as usize;
        let p = self.progress();
        let weight = self.modifier() / 2. + 0.5;
        if p < 0.5 {
            (SEASONS[(i + 3) % 4], SEASONS[i], weight)
        } else {
            (SEASONS[i], SEASONS[(i + 1) % 4], 1. - weight)
        }
    }
    pub fn day_length(&self) -> f32 {
        let (a, b, t) = self.blend();
        DAYS[a as usize] * (1. - t) + DAYS[b as usize] * t
    }
    pub fn celestial_angle(&self, partial: f32) -> f32 {
        angle_with_length(self.time, partial, self.day_length())
    }
    fn sun(&self, partial: f32) -> f32 {
        cos_bta(self.celestial_angle(partial) * std::f32::consts::TAU) * 2.
    }
    pub fn sky_darkness(&self, partial: f32) -> u8 {
        ((0.5 - self.sun(partial)).clamp(0., 1.) * 11.) as u8
    }
    pub fn ambient_brightness(&self, partial: f32) -> f32 {
        (self.sun(partial) + 0.2).clamp(0., 1.) * 0.8 + 0.2
    }
    pub fn fog_rgb(&self, partial: f32) -> [f32; 3] {
        let s = (self.sun(partial) + 0.5).clamp(0., 1.);
        [
            0.7529412 * (s * 0.94 + 0.06),
            0.8470588 * (s * 0.94 + 0.06),
            s * 0.91 + 0.09,
        ]
    }
    pub fn sky_rgb(&self, biome_sky: [f32; 3], partial: f32) -> [f32; 3] {
        (Vec3::from(biome_sky) * (self.sun(partial) + 0.5).clamp(0., 1.)).to_array()
    }
    /// Sample four prepared grass or foliage RGB maps in Spring, Summer, Fall, Winter order.
    pub fn tint(&self, maps: [&[u32]; 4], temperature: f64, humidity: f64) -> Option<[u8; 3]> {
        let temp = temperature.clamp(0., 1.);
        let x = ((1. - temp) * 255.) as usize;
        let y = ((1. - humidity.clamp(0., 1.) * temp) * 255.) as usize;
        // Colorizers advance their blend at day boundaries, with a linear fade.
        let (a, b, t) = if let Some(s) = self.fixed {
            (s, s, 0.0)
        } else {
            let i = self.season() as usize;
            let day = (self.progress() * SEASON_TICKS as f32) as i32 / 24000;
            let progress = day as f32 / 14.;
            if progress < 0.5 {
                (SEASONS[(i + 3) % 4], SEASONS[i], 0.5 + progress)
            } else {
                (SEASONS[i], SEASONS[(i + 1) % 4], progress - 0.5)
            }
        };
        let a = *maps[a as usize].get(x + y * 256)?;
        let b = *maps[b as usize].get(x + y * 256)?;
        Some([16, 8, 0].map(|s| {
            (((a >> s) & 255u32) as f32 * (1. - t) + ((b >> s) & 255u32) as f32 * t) as u8
        }))
    }
}

/// Celestial angle in revolutions at the specified season's day length.
pub fn celestial_angle(time_of_day: i64, season: Season) -> f32 {
    angle_with_length(time_of_day, 0., DAYS[season as usize])
}

fn angle_with_length(time: i64, partial: f32, day_length: f32) -> f32 {
    let day = (day_length * 24000.) as i32 as f32;
    let night = 24000. - day;
    let t = (time.wrapping_add(18000) % 24000) as f32 + partial;
    let day = day * 0.5;
    let night = night * 0.5;
    let angle = if t < day {
        t / day * 0.25
    } else if t < day + night {
        0.25 + (t - day) / night * 0.25
    } else if t < day + night + night {
        0.5 + (t - day - night) / night * 0.25
    } else {
        0.75 + (t - day - night - night) / day * 0.25
    };
    angle.rem_euclid(1.)
}

impl Season {
    pub const fn crop_growth_factor(self) -> f32 {
        match self {
            Self::Spring => 1.5,
            Self::Winter => 0.25,
            _ => 1.,
        }
    }
    pub const fn sapling_drop_factor(self) -> f32 {
        match self {
            Self::Spring => 2.,
            Self::Fall => 0.5,
            Self::Winter => 0.1,
            Self::Summer => 1.,
        }
    }
}
