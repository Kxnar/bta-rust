//! Optional per-frame inputs that extend [`crate::FrameDetails`] without changing it.
//!
//! Callers construct a [`RenderExtraState`] with `..Default::default()` and hand
//! it to [`crate::BtaRenderer::set_extra_state`]. Everything defaults to "off",
//! so a caller that never sets it renders exactly as before.
use bta_world::{BlockPos, entities::EntityRenderState};
use glam::DVec3;

/// World type tag that drives sky, fog and fluid tinting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dimension {
    #[default]
    Overworld,
    /// `WorldTypeTags.NETHER`: red-brown fog, no sun, moon, stars or clouds.
    Nether,
}

/// Precipitation drawn around the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherState {
    /// `WeatherManager.getWeatherIntensity() * getWeatherPower()`, 0..=1.
    pub precipitation: f32,
    /// Snow instead of rain.
    pub snow: bool,
    /// Thunderstorm darkening, 0..=1.
    pub thunder: f32,
    /// `Weather.getFogDistanceMultiplier()`; 1 leaves the fog distance unchanged.
    pub fog_distance_multiplier: f32,
}
impl Default for WeatherState {
    fn default() -> Self {
        Self {
            precipitation: 0.,
            snow: false,
            thunder: 0.,
            fog_distance_multiplier: 1.,
        }
    }
}

/// One `EntityLightning` bolt; `seed` selects its jagged path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightningBolt {
    pub pos: DVec3,
    pub seed: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleKind {
    /// Block break / hit fragment. `piece` picks one of the 4x4 sub-tiles.
    BlockBreak {
        block: u16,
        meta: u8,
        piece: u8,
    },
    Smoke,
    LargeSmoke,
    Explosion,
    Flame,
    SoulFlame,
    BlueFlame,
    Splash,
    RainSplash,
    WaterDrip,
    LavaDrip,
    LavaSpark,
    Bubble,
    Portal,
    Heart,
    Crit,
    Note,
    Firefly,
    /// A falling snowflake: one flake cell of `environment/snow.png`.
    Snowflake,
}

/// A camera-facing particle. `age` is the life fraction 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub kind: ParticleKind,
    pub pos: DVec3,
    pub age: f32,
    /// Half-extent in blocks (BTA's `particleScale * 0.1`).
    pub size: f32,
    /// Multiplied with the texture; `[1.; 4]` for untinted particles.
    pub color: [f32; 4],
}
impl Particle {
    pub fn new(kind: ParticleKind, pos: DVec3) -> Self {
        Self {
            kind,
            pos,
            age: 0.,
            size: 0.1,
            color: [1.; 4],
        }
    }
}

/// Full-screen and first-person effects.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenEffects {
    /// `(hurtTime - partialTick) / maxHurtTime`, 0 when not hurt.
    pub hurt: f32,
    /// `attackedAtYaw` in degrees, used by the hurt camera tilt.
    pub hurt_yaw: f32,
    /// Fire burning on the player.
    pub burning: bool,
    /// `timeInPortal` 0..=1.
    pub portal: f32,
    /// Vignette strength 0..=1 (BTA draws it with `1 - brightness`).
    pub vignette: f32,
    /// Camera inside lava (red EXP fog).
    pub in_lava: bool,
    /// Carved pumpkin helmet: `misc/pumpkinblur.png` over the screen.
    pub pumpkin: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArmorMaterial {
    #[default]
    Leather,
    Chain,
    Iron,
    Gold,
    Diamond,
    Steel,
}
impl ArmorMaterial {
    pub(crate) const ALL: [Self; 6] = [
        Self::Leather,
        Self::Chain,
        Self::Iron,
        Self::Gold,
        Self::Diamond,
        Self::Steel,
    ];
    pub(crate) fn texture_stem(self) -> &'static str {
        match self {
            Self::Leather => "cloth",
            Self::Chain => "chain",
            Self::Iron => "iron",
            Self::Gold => "gold",
            Self::Diamond => "diamond",
            Self::Steel => "steel",
        }
    }
}

/// Steve (or Alex) with armor, for third-person view and the inventory preview.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerModel {
    pub position: DVec3,
    pub body_yaw: f32,
    pub head_yaw: f32,
    pub head_pitch: f32,
    pub limb_swing: f32,
    pub limb_swing_amount: f32,
    pub swing_progress: f32,
    pub sneaking: bool,
    pub hurt_ticks: u8,
    /// Helmet, chestplate, leggings, boots.
    pub armor: [Option<ArmorMaterial>; 4],
}
impl Default for PlayerModel {
    fn default() -> Self {
        Self {
            position: DVec3::ZERO,
            body_yaw: 0.,
            head_yaw: 0.,
            head_pitch: 0.,
            limb_swing: 0.,
            limb_swing_amount: 0.,
            swing_progress: 0.,
            sneaking: false,
            hurt_ticks: 0,
            armor: [None; 4],
        }
    }
}

/// Mobs, vehicles and objects beyond the passive/hostile mobs `FrameDetails` carries
/// (filled from `bta_world::Sim::extended_entities`).
#[derive(Clone, Debug, PartialEq)]
pub enum ExtraEntity {
    /// `size` is 1, 2 or 4; `squish` is `MobSlime.squishAmount`.
    Slime {
        size: u8,
        squish: f32,
    },
    Spider,
    /// `tentacle_angle` in radians, `body_pitch` in degrees.
    Squid {
        tentacle_angle: f32,
        body_pitch: f32,
    },
    Ghast {
        attacking: bool,
        age_ticks: f32,
    },
    ZombiePigman,
    ArmoredZombie,
    Pigman,
    Scorpion,
    Snowman,
    Deer,
    /// `tail_angle` in radians (`MobWolf.getTailRotation`).
    Wolf {
        tamed: bool,
        angry: bool,
        sitting: bool,
        tail_angle: f32,
    },
    /// A firefly cluster; `count` glowing points around the position.
    FireflyCluster {
        count: u8,
        color: [f32; 3],
    },
    Boat,
    Minecart,
    /// Pitch in degrees; `shake` is the arrow wobble after impact.
    Arrow {
        pitch: f32,
        shake: f32,
    },
    FallingBlock {
        block: u16,
        meta: u8,
    },
    /// A thrown or fired item (snowball, egg, pebble, fireball, cannonball): drawn like
    /// `EntityRendererSnowball`, the item's icon facing the camera at `scale`.
    Projectile {
        item: u16,
        scale: f32,
    },
    /// Remaining fuse ticks (BTA flashes white every 5 ticks).
    PrimedTnt {
        fuse: f32,
    },
    /// `art/<motive>.png`; size in blocks; yaw picks the wall facing.
    Painting {
        motive: String,
        width: u8,
        height: u8,
    },
    /// Fishing rod bobber + dark line back to `owner_eye`.
    FishingBobber {
        owner_eye: DVec3,
    },
    /// Ambient butterfly with flapping colored wings.
    Butterfly {
        color: u8,
        variant: u8,
        scale: f32,
        wing_phase: f32,
    },
    /// 3D hand-cannon cannonball (normal dark iron or bouncy purple).
    Cannonball {
        bouncy: bool,
    },
    Player(Box<PlayerModel>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TileEntityKind {
    /// `rotation` is the standing sign's 0..15 metadata or the wall facing 2..5.
    Sign {
        lines: [String; 4],
        wall: bool,
        rotation: u8,
    },
    /// Spins a miniature of `mob` (a `bta_assets` model id such as `"pig"`).
    MobSpawner { mob: String, rotation: f32 },
    /// BTA 8.0.1 chests are plain blocks; `lid_angle` > 0 draws an opened lid.
    Chest {
        lid_angle: f32,
        facing: u8,
        double: bool,
    },
    /// BTA 8.0.1 custom 24×16 flag (`TileEntityFlag`).
    Flag {
        facing: u8,
        /// 24×16 palette indices (0 = transparent/white, 1..=3 = color slots).
        pixels: Vec<u8>,
        palette: [[u8; 3]; 3],
    },
}

/// Java `shaders/post/base.fsh` colorblind assist modes.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorblindMode {
    #[default]
    None = 0,
    Protanopia = 1,
    Deuteranopia = 2,
    Tritanopia = 3,
    Grayscale = 4,
}

/// Orthographic projection parameters for BTA `ScreenPhotoMode`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrthoCamera {
    /// Half-height of the orthographic frustum in world blocks (`2^iZoom` scaled).
    pub half_height: f32,
    /// `ScreenPhotoMode.getFog`: `2^(16*slider - 8)` multiplier on fog distance.
    pub fog_multiplier: f32,
}

impl Default for OrthoCamera {
    fn default() -> Self {
        Self {
            half_height: 16.0,
            fog_multiplier: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TileEntityRender {
    pub pos: BlockPos,
    pub kind: TileEntityKind,
}

/// Everything beyond [`crate::FrameDetails`]. Defaults render nothing extra.
#[derive(Clone, Debug)]
pub struct RenderExtraState {
    pub dimension: Dimension,
    /// Block being mined and `curBlockDamageMP` progress 0..=1.
    pub breaking: Option<(BlockPos, f32)>,
    pub weather: WeatherState,
    pub lightning: Vec<LightningBolt>,
    pub particles: Vec<Particle>,
    pub screen: ScreenEffects,
    pub entities: Vec<EntityRenderState<ExtraEntity>>,
    pub tile_entities: Vec<TileEntityRender>,
    /// Draw the local player's body (F5 third-person view).
    pub third_person_player: Option<PlayerModel>,
    /// Armor and pose for `UiDrawList::player_preview`.
    pub preview_player: Option<PlayerModel>,
    /// Absolute game tick for dynamic textures; `None` follows `season.time`.
    pub animation_tick: Option<u64>,
    /// Draw ground shadow blobs (`misc/shadow.png`) under entities.
    pub entity_shadows: bool,
    /// `World.skylightSubtracted` (`Sim::sky_darkness`): the night darkening plus
    /// `Weather.lightSubtracted` (rain 3, snow 1, storm 5). `None` derives it from
    /// the season clock alone (clear weather).
    pub sky_darkness: Option<u8>,
    /// Java `GameSettings.BRIGHTNESS` (`0.0` = Moody, `0.5` = Default, `1.0` = Bright).
    /// When `Some`, `LightmapHelper` uses `k = brightness - 0.5`; when `None`, falls back
    /// to `RenderFrameInput::gamma` directly.
    pub brightness_setting: Option<f32>,
    /// Java `GameSettings.GAMMA` (`0.0..=1.0`, default `0.5` -> exponent `1.0`).
    /// Post-pass computes `pow(rgb, 1.5 - display_gamma)`.
    pub display_gamma: f32,
    /// Java `GameSettings.COLORBLINDNESS_FIX` (`shaders/post/base.fsh`).
    pub colorblind: ColorblindMode,
    /// Optional multiplier on the fixed 70° hand FOV (e.g. zoom key).
    pub hand_fov_scale: f32,
    /// Easy Bridge target block highlight box (`GameSettings.EASY_BRIDGE_OUTLINE`).
    pub easy_bridge_outline: Option<BlockPos>,
    /// Active orthographic camera for `ScreenPhotoMode`.
    pub photo_ortho: Option<OrthoCamera>,
    /// Moon phase `0..8` (`Sim::moon_phase`).
    pub moon_phase: u8,
    /// Rainbow opacity `0..=1` when a rainbow is visible after rain.
    pub rainbow_alpha: f32,
}

impl Default for RenderExtraState {
    fn default() -> Self {
        Self {
            dimension: Dimension::Overworld,
            breaking: None,
            weather: WeatherState::default(),
            lightning: Vec::new(),
            particles: Vec::new(),
            screen: ScreenEffects::default(),
            entities: Vec::new(),
            tile_entities: Vec::new(),
            third_person_player: None,
            preview_player: None,
            animation_tick: None,
            entity_shadows: false,
            sky_darkness: None,
            brightness_setting: None,
            display_gamma: 0.5,
            colorblind: ColorblindMode::None,
            hand_fov_scale: 1.0,
            easy_bridge_outline: None,
            photo_ortho: None,
            moon_phase: 0,
            rainbow_alpha: 0.0,
        }
    }
}
