use crate::seasons::{Season, SeasonConfig};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldType {
    Flat,
    OverworldDefault,
    OverworldExtended,
    Nether,
    NetherBeta173,
    NetherSkyblock,
    OverworldSkyblock,
    OverworldRetro,
    OverworldWinter,
    OverworldHell,
    OverworldWoods,
    OverworldFloating,
    OverworldParadise,
    OverworldInland,
    OverworldIslands,
    OverworldClassic,
    OverworldBeta173,
    OverworldIndev,
    OverworldAmplified,
    Empty,
    Debug,
}

impl WorldType {
    // World types offered in the creation menu.
    pub const ALL: [Self; 20] = [
        Self::Flat,
        Self::OverworldDefault,
        Self::OverworldExtended,
        Self::Nether,
        Self::NetherBeta173,
        Self::NetherSkyblock,
        Self::OverworldSkyblock,
        Self::OverworldRetro,
        Self::OverworldWinter,
        Self::OverworldHell,
        Self::OverworldWoods,
        Self::OverworldFloating,
        Self::OverworldParadise,
        Self::OverworldInland,
        Self::OverworldIslands,
        Self::OverworldClassic,
        Self::OverworldBeta173,
        Self::OverworldIndev,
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
            Self::NetherSkyblock => "minecraft:nether.skyblock",
            Self::OverworldSkyblock => "minecraft:overworld.skyblock",
            Self::OverworldRetro => "minecraft:overworld.retro",
            Self::OverworldWinter => "minecraft:overworld.winter",
            Self::OverworldHell => "minecraft:overworld.hell",
            Self::OverworldWoods => "minecraft:overworld.woods",
            Self::OverworldFloating => "minecraft:overworld.floating",
            Self::OverworldParadise => "minecraft:overworld.paradise",
            Self::OverworldInland => "minecraft:overworld.inland",
            Self::OverworldIslands => "minecraft:overworld.islands",
            Self::OverworldBeta173 => "minecraft:overworld.beta_173",
            Self::OverworldClassic => "minecraft:overworld.classic",
            Self::OverworldIndev => "minecraft:overworld.indev",
            Self::OverworldAmplified => "minecraft:overworld.amplified",
            Self::Empty => "minecraft:empty",
            Self::Debug => "minecraft:debug",
        }
    }
    /// World types whose chunks are decorated in the loaded world, once all
    /// eight neighbors have arrived (`ChunkProviderThreaded`). The others have
    /// a decorator which only writes its own chunk.
    pub(crate) const fn streamed_population(self) -> bool {
        !matches!(self, Self::Flat | Self::Empty | Self::Debug)
    }
    /// Presets which use `ChunkDecoratorOverworld`.
    pub(crate) const fn modern_overworld(self) -> bool {
        matches!(
            self,
            Self::OverworldDefault
                | Self::OverworldExtended
                | Self::OverworldWoods
                | Self::OverworldWinter
                | Self::OverworldParadise
                | Self::OverworldIslands
                | Self::OverworldFloating
                | Self::OverworldAmplified
                | Self::OverworldInland
        )
    }
    pub const fn height(self) -> usize {
        match self {
            Self::Flat => 32,
            Self::NetherBeta173
            | Self::NetherSkyblock
            | Self::OverworldSkyblock
            | Self::OverworldBeta173
            | Self::OverworldClassic
            | Self::OverworldIndev
            | Self::OverworldDefault
            | Self::OverworldRetro
            | Self::OverworldWinter
            | Self::OverworldHell
            | Self::OverworldParadise => 128,
            _ => 256,
        }
    }
    /// `WorldType.getMinPortalY`/`getMaxPortalY`: `portalBounds` when registered,
    /// otherwise the `bounds` min/max Y (default 0..255).
    pub const fn portal_y_bounds(self) -> (i32, i32) {
        match self {
            Self::Nether => (63, 255),
            Self::NetherBeta173 | Self::NetherSkyblock | Self::OverworldBeta173 => (0, 127),
            _ => (0, 255),
        }
    }
    pub const fn ocean_y(self) -> usize {
        match self {
            Self::Flat
            | Self::OverworldSkyblock
            | Self::NetherSkyblock
            | Self::OverworldFloating
            | Self::OverworldInland
            | Self::Debug
            | Self::Empty => 0,
            Self::OverworldIslands => 160,
            Self::Nether => 96,
            Self::NetherBeta173 => 32,
            Self::OverworldExtended | Self::OverworldWoods => 128,
            _ => 64,
        }
    }
    pub fn celestial_angle(self, seasons: &crate::SeasonState, partial: f32) -> f32 {
        match self {
            Self::Nether | Self::NetherBeta173 | Self::NetherSkyblock | Self::OverworldHell => 0.5,
            Self::OverworldParadise | Self::Debug => 0.,
            _ => seasons.celestial_angle(partial),
        }
    }
    pub fn cloud_height(self) -> f32 {
        match self {
            Self::Flat => 236.,
            Self::OverworldFloating => 32.,
            Self::OverworldAmplified | Self::Empty | Self::Debug => 108.,
            _ => self.height() as f32 - 20.,
        }
    }
    pub(super) const fn uses_retro_surface(self) -> bool {
        matches!(
            self,
            Self::OverworldRetro | Self::OverworldIndev | Self::OverworldClassic
        )
    }
    pub(crate) const fn is_skyblock(self) -> bool {
        matches!(self, Self::OverworldSkyblock | Self::NetherSkyblock)
    }
    pub const fn has_ceiling(self) -> bool {
        self.is_nether()
    }
    pub const fn has_floor(self) -> bool {
        !matches!(
            self,
            Self::OverworldFloating
                | Self::OverworldSkyblock
                | Self::NetherSkyblock
                | Self::Empty
                | Self::Debug
        )
    }
    pub const fn has_sky(self) -> bool {
        !self.is_nether()
    }
    pub const fn has_clouds(self) -> bool {
        self.has_sky()
    }
    pub(crate) const fn is_hot(self) -> bool {
        self.is_nether() || matches!(self, Self::OverworldHell)
    }
    pub const fn is_nether(self) -> bool {
        matches!(
            self,
            Self::Nether | Self::NetherBeta173 | Self::NetherSkyblock
        )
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
            Self::Nether
            | Self::NetherBeta173
            | Self::NetherSkyblock
            | Self::Empty
            | Self::Debug
            | Self::OverworldRetro
            | Self::OverworldClassic
            | Self::OverworldIndev => SeasonConfig::None,
            _ => SeasonConfig::Cycle,
        }
    }
}
impl std::str::FromStr for WorldType {
    type Err = std::io::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .chain([Self::Debug])
            .find(|v| v.key() == s || v.key().strip_prefix("minecraft:") == Some(s))
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unsupported world type {s}"),
                )
            })
    }
}
