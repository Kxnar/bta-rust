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
            Self::Hell => SeasonState::fixed(time, Season::Spring),
            Self::None => SeasonState {
                default_colormap: true,
                ..SeasonState::fixed(time, Season::Spring)
            },
        }
    }
}
const SEASONS: [Season; 4] = [Season::Spring, Season::Summer, Season::Fall, Season::Winter];
const DAYS: [f32; 4] = [0.5, 0.6, 0.5, 0.3];
pub(crate) const SEASON_TICKS: i64 = 14 * 24000;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeasonState {
    pub time: i64,
    /// Single-season override (e.g. `WorldType::Flat` uses `Some(Season::Summer)`).
    pub fixed: Option<Season>,
    /// Seasons.NULL selects the base colorizer rather than a seasonal map.
    pub default_colormap: bool,
}
fn cos_bta(x: f32) -> f32 {
    crate::math::trig(x, true)
}
impl SeasonState {
    pub const fn new(time: i64) -> Self {
        Self {
            time,
            fixed: None,
            default_colormap: false,
        }
    }
    pub(crate) const fn fixed(time: i64, season: Season) -> Self {
        Self {
            time,
            fixed: Some(season),
            default_colormap: false,
        }
    }
    /// `SeasonManagerCycle`'s `(int)(worldTime % yearLengthTicks)`: Java's
    /// signed remainder, so a negative clock stays negative (TIME-02).
    fn year_time(&self) -> i64 {
        self.time % (SEASON_TICKS * 4)
    }
    /// `SeasonManagerCycle.getCurrentSeason`: the first season whose end lies
    /// past the year time, which is Spring for any negative time.
    pub fn season(&self) -> Season {
        self.fixed
            .unwrap_or_else(|| SEASONS[(self.year_time().max(0) / SEASON_TICKS) as usize])
    }
    /// `SeasonManagerCycle.getSeasonProgress`, negative before year zero.
    pub fn progress(&self) -> f32 {
        if self.fixed.is_some() {
            return 0.5;
        }
        let year = self.year_time();
        let season_time = if year < 0 { year } else { year % SEASON_TICKS };
        season_time as f32 / SEASON_TICKS as f32
    }
    pub fn modifier(&self) -> f32 {
        (cos_bta((self.progress() * 2. - 1.) * std::f32::consts::PI) + 1.) / 2.
    }
    /// Daylight interpolates between adjacent seasonal lengths using a cosine curve.
    pub(crate) fn blend(&self) -> (Season, Season, f32) {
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
    pub(crate) fn day_length(&self) -> f32 {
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
    pub(crate) const fn crop_growth_factor(self) -> f32 {
        match self {
            Self::Spring => 1.5,
            Self::Winter => 0.25,
            _ => 1.,
        }
    }
}
