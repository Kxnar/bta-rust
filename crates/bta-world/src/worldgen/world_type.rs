use crate::seasons::{Season, SeasonConfig};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldType {
    Flat,
    OverworldDefault,
    OverworldExtended,
    Nether,
    NetherBeta173,
    OverworldRetro,
    OverworldWinter,
    OverworldHell,
    OverworldWoods,
    OverworldFloating,
    OverworldParadise,
    OverworldInland,
    OverworldAmplified,
    Empty,
}

impl WorldType {
    pub const ALL: [Self; 14] = [
        Self::Flat,
        Self::OverworldDefault,
        Self::OverworldExtended,
        Self::Nether,
        Self::NetherBeta173,
        Self::OverworldRetro,
        Self::OverworldWinter,
        Self::OverworldHell,
        Self::OverworldWoods,
        Self::OverworldFloating,
        Self::OverworldParadise,
        Self::OverworldInland,
        Self::OverworldAmplified,
        Self::Empty,
    ];
    pub const fn key(self) -> &'static str {
        match self {
            Self::Flat => "minecraft:flat",
            Self::OverworldDefault => "minecraft:overworld.default",
            Self::OverworldExtended => "minecraft:overworld.extended",
            Self::Nether => "minecraft:nether.default",
            Self::NetherBeta173 => "minecraft:nether.beta_173",
            Self::OverworldRetro => "minecraft:overworld.retro",
            Self::OverworldWinter => "minecraft:overworld.winter",
            Self::OverworldHell => "minecraft:overworld.hell",
            Self::OverworldWoods => "minecraft:overworld.woods",
            Self::OverworldFloating => "minecraft:overworld.floating",
            Self::OverworldParadise => "minecraft:overworld.paradise",
            Self::OverworldInland => "minecraft:overworld.inland",
            Self::OverworldAmplified => "minecraft:overworld.amplified",
            Self::Empty => "minecraft:empty",
        }
    }
    pub const fn height(self) -> usize {
        match self {
            Self::Flat => 32,
            Self::NetherBeta173
            | Self::OverworldDefault
            | Self::OverworldRetro
            | Self::OverworldWinter
            | Self::OverworldHell
            | Self::OverworldParadise => 128,
            _ => 256,
        }
    }
    pub const fn ocean_y(self) -> usize {
        match self {
            Self::Flat | Self::OverworldFloating | Self::OverworldInland | Self::Empty => 0,
            Self::Nether => 96,
            Self::NetherBeta173 => 32,
            Self::OverworldExtended | Self::OverworldWoods => 128,
            _ => 64,
        }
    }
    pub fn celestial_angle(self, seasons: &crate::SeasonState, partial: f32) -> f32 {
        match self {
            Self::Nether | Self::NetherBeta173 | Self::OverworldHell => 0.5,
            Self::OverworldParadise => 0.,
            _ => seasons.celestial_angle(partial),
        }
    }
    pub fn cloud_height(self) -> f32 {
        match self {
            Self::Flat => 236.,
            Self::OverworldFloating => 32.,
            Self::OverworldAmplified | Self::Empty => 108.,
            _ => self.height() as f32 - 20.,
        }
    }
    pub const fn has_sky(self) -> bool {
        !self.is_nether()
    }
    pub const fn has_clouds(self) -> bool {
        self.has_sky()
    }
    pub const fn is_nether(self) -> bool {
        matches!(self, Self::Nether | Self::NetherBeta173)
    }
    pub const fn dimension(self) -> i32 {
        if self.is_nether() { 1 } else { 0 }
    }
    pub const fn season_config(self) -> SeasonConfig {
        match self {
            Self::Flat => SeasonConfig::Fixed(Season::Summer),
            Self::OverworldWinter => SeasonConfig::Fixed(Season::Winter),
            Self::OverworldParadise => SeasonConfig::Fixed(Season::Spring),
            Self::OverworldHell => SeasonConfig::Hell,
            Self::Nether | Self::NetherBeta173 | Self::Empty | Self::OverworldRetro => {
                SeasonConfig::None
            }
            _ => SeasonConfig::Cycle,
        }
    }
}
impl std::str::FromStr for WorldType {
    type Err = std::io::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|v| v.key() == s || v.key().strip_prefix("minecraft:") == Some(s))
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unsupported world type {s}"),
                )
            })
    }
}
