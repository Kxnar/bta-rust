//! Entity appearances, weather, screen and lighting effects for one rendered frame.
use bta_world::{
    BlockPos, ItemStack,
    entities::{EntityKind, HostileKind, MobKind, VehiclePose},
};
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
    /// Local precipitation intensity, after the biome permits rain or snow.
    pub precipitation: f32,
    /// Opacity of rain curtains after the native intensity threshold.
    pub rain_curtain_strength: Option<f32>,
    /// Weather intensity times power for the sun, moon and stars.
    /// Unspecified values use precipitation for standalone renderer callers.
    pub celestial_obscuration: Option<f32>,
    /// Snow instead of rain.
    pub snow: bool,
    /// Blood rain selects a separate texture that scrolls in reverse.
    pub blood_rain: bool,
    /// `Weather.getFogDistanceMultiplier()`; 1 leaves the fog distance unchanged.
    pub fog_distance_multiplier: f32,
}
impl Default for WeatherState {
    fn default() -> Self {
        Self {
            precipitation: 0.,
            rain_curtain_strength: None,
            celestial_obscuration: None,
            snow: false,
            blood_rain: false,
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleKind {
    /// Block fragment with a shared U/V origin in the interval [0, 0.75).
    BlockBreak {
        block: u16,
        meta: u8,
        face: bta_world::Direction,
        uv_offset: f32,
    },
    Smoke,
    LargeSmoke,
    RedstoneDust {
        power: u8,
        stage: u8,
    },
    AshMote,
    DeathPuff,
    SlimeChunk {
        uv: [f32; 2],
    },
    Explosion,
    Flame,
    SoulFlame,
    BlueFlame,
    Splash {
        stage: u8,
    },
    Drip {
        fluid: u16,
        uv: f32,
    },
    Boiling {
        acid: bool,
        popping: bool,
    },
    Leaf {
        uv: [f32; 2],
    },
    ItemFragment {
        item: u16,
        uv: f32,
    },
    Footstep,
    Rubyglass {
        face: bta_world::Direction,
        seed: i64,
    },
    Puff {
        light: u8,
    },
    LavaSpark,
    Bubble,
    Portal {
        dye: u8,
        stage: u8,
    },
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

/// Full-screen and first-person effects.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenEffects {
    /// `(hurtTime - partialTick) / maxHurtTime`, 0 when not hurt.
    pub hurt: f32,
    /// `attackedAtYaw` in degrees, used by the hurt camera tilt.
    pub hurt_yaw: f32,
    /// Fire burning on the player.
    pub burning: bool,
    pub sulfuric_fire: bool,
    /// `timeInPortal` 0..=1.
    pub portal: f32,
    /// Vignette strength 0..=1 (BTA draws it with `1 - brightness`).
    pub vignette: f32,
    /// Camera inside lava (red EXP fog).
    pub in_lava: bool,
    /// The block whose texture covers the view of a player stuck inside it.
    pub in_wall: Option<(u16, u8)>,
    /// Carved pumpkin helmet: `misc/pumpkinblur.png` over the screen.
    pub pumpkin: bool,
    /// `WorldRenderer.getViewMatrix` nausea warp: the lerped `timeInPortal`, or 0
    /// when `GameSettings.SCREEN_MOTION_EFFECTS` is off.
    pub portal_warp: f32,
    /// `WorldRenderer.tick + partialTick`, the warp's spin phase.
    pub warp_ticks: f32,
}

impl ScreenEffects {
    /// `getViewMatrix`: with `f = 5 / (t² + 5) - 0.04 t`, squared, rotate by
    /// `(tick + pt) * 20°` about `(0, √½, √½)`, scale X by `1 / f`, rotate back.
    pub fn portal_warp_matrix(&self) -> Option<glam::Mat4> {
        let t = self.portal_warp;
        if t <= 0. {
            return None;
        }
        let f = 5. / (t * t + 5.) - t * 0.04;
        let f = f * f;
        let axis = glam::Vec3::new(0., 1., 1.).normalize();
        let a = (self.warp_ticks * 20.).to_radians();
        Some(
            glam::Mat4::from_axis_angle(axis, a)
                * glam::Mat4::from_scale(glam::Vec3::new(1. / f, 1., 1.))
                * glam::Mat4::from_axis_angle(axis, -a),
        )
    }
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
    Quiver,
    GoldenQuiver,
    IceSkates,
}
impl ArmorMaterial {
    pub(crate) const STANDARD: [Self; 6] = [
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
            Self::Quiver => "quiver",
            Self::GoldenQuiver => "quiver_golden",
            Self::IceSkates => "skates",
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
    /// `tickCount + partialTick`, the idle arm sway's phase.
    pub age_ticks: f32,
    pub sneaking: bool,
    /// Riding a vehicle or sitting in a seat (MODEL-08).
    pub mounted: bool,
    /// Carrying a block in both arms (`Player.getHeldObject`).
    pub carrying: bool,
    pub holding_item: bool,
    /// `BlockLogicBed.DIRECTION` of the bed slept in (MODEL-03).
    pub sleeping: Option<u8>,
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
            age_ticks: 0.,
            sneaking: false,
            mounted: false,
            carrying: false,
            holding_item: false,
            sleeping: None,
            hurt_ticks: 0,
            armor: [None; 4],
        }
    }
}

/// Appearance submitted with an interpolated entity pose.
#[derive(Clone, Debug, PartialEq)]
pub enum EntityAppearance {
    Dropped(ItemStack),
    Passive(MobKind),
    Sheep {
        color: u8,
        sheared: bool,
    },
    Hostile(HostileKind),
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
    /// `MobRendererGiant`: the plain zombie model scaled by `MobGiant.GIANT_SCALE` (6).
    Giant,
    Pigman,
    Scorpion,
    Snowman,
    Deer,
    /// `tail_angle` in radians (`MobWolf.getTailRotation`).
    /// `armor` is `MobRendererWolf` layer 1 (`geometry.wolf` inflation 0.5).
    Wolf {
        tamed: bool,
        angry: bool,
        sitting: bool,
        tail_angle: f32,
        shake: Option<bta_world::entities::WolfShakePose>,
        armor: Option<ArmorMaterial>,
    },
    /// A firefly cluster; `count` glowing points around the position.
    FireflyCluster {
        count: u8,
        color: [f32; 3],
    },
    Boat {
        pose: VehiclePose,
    },
    Minecart {
        pose: VehiclePose,
        /// The chest or furnace the cart carries, as block and metadata.
        cargo: Option<(u16, u8)>,
    },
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
        border: Option<&'static str>,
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
    /// Hand-cannon cannonball. Both variants use `minecraft:cannonball`.
    Cannonball {
        bouncy: bool,
    },
    Player(Box<PlayerModel>),
}

impl EntityAppearance {
    pub(crate) fn from_saved(kind: EntityKind, data: &bta_core::nbt::Compound) -> Self {
        use bta_core::nbt::NbtTag;
        if kind == EntityKind::Passive(MobKind::Sheep) {
            let color = match data.get("Color") {
                Some(NbtTag::Byte(v)) => *v as u8 & 15,
                _ => 0,
            };
            let sheared = matches!(data.get("Sheared"), Some(NbtTag::Byte(v)) if *v != 0);
            Self::Sheep { color, sheared }
        } else {
            kind.into()
        }
    }
}

impl From<EntityKind> for EntityAppearance {
    fn from(kind: EntityKind) -> Self {
        match kind {
            EntityKind::Dropped(stack) => Self::Dropped(stack),
            EntityKind::Passive(mob) => Self::Passive(mob),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TileEntityKind {
    MovingBlock {
        block: u16,
        meta: u8,
        offset: [f32; 3],
        half_head: bool,
        retracting_base: Option<u16>,
    },
    /// `rotation` is the standing sign's 0..15 metadata or the wall facing 2..5.
    Sign {
        ink: u8,
        paint: Option<u8>,
        picture: u8,
        glowing: bool,
        lines: [String; 4],
        wall: bool,
        rotation: u8,
    },
    JarButterfly {
        color: u8,
        y: f32,
        yaw: f32,
        flap: f32,
    },
    /// Spins a miniature of `mob` (a `bta_assets` model id such as `"pig"`).
    MobSpawner {
        mob: String,
        rotation: f32,
    },
    /// BTA 8.0.1 chests are plain blocks; `lid_angle` > 0 draws an opened lid.
    Chest {
        lid_angle: f32,
        facing: u8,
        double: bool,
    },
    Statue {
        material: &'static str,
        facing: u8,
        pose: u8,
        armor: [Option<ArmorMaterial>; 4],
        held: Option<bta_world::ItemStack>,
    },
    Basket {
        level: u8,
    },
    /// BTA 8.0.1 custom 24×16 flag (`TileEntityFlag`).
    Flag {
        yaw: f32,
        flipped: bool,
        short: bool,
        /// 24×16 palette indices (0 = white, 1..=3 = color slots).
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

/// Environment, player and display effects sampled for a frame.
#[derive(Clone, Debug)]
pub struct FrameEffects {
    pub held_map: Option<bta_world::sim::maps::HeldMap>,
    pub dimension: Dimension,
    /// Terrain mip levels requested by the player (0–4).
    pub terrain_mipmap_levels: u8,
    /// Use alpha-weighted mip generation instead of nearest decimation.
    pub terrain_mipmap_smooth: bool,
    /// Block being mined and `curBlockDamageMP` progress 0..=1.
    pub breaking: Option<(BlockPos, f32)>,
    pub weather: WeatherState,
    pub lightning: Vec<LightningBolt>,
    pub particles: Vec<Particle>,
    pub screen: ScreenEffects,
    pub tile_entities: Vec<TileEntityRender>,
    /// Draw the local player's body (F5 third-person view).
    pub third_person_player: Option<PlayerModel>,
    /// Armor and pose for `UiDrawList::player_preview`.
    pub preview_player: Option<PlayerModel>,
    /// Absolute game tick for dynamic textures; `None` follows `season.time`.
    pub animation_tick: Option<u64>,
    /// Draw ground shadow blobs (`misc/shadow.png`) under entities.
    pub entity_shadows: bool,
    pub items_3d: bool,
    /// `World.skylightSubtracted` (`Sim::sky_darkness`): the night darkening plus
    /// `Weather.lightSubtracted` (rain 3, snow 1, storm 5). `None` derives it from
    /// the season clock alone (clear weather).
    pub sky_darkness: Option<u8>,
    /// Java `GameSettings.BRIGHTNESS` (`0.0` = Moody, `0.5` = Default, `1.0` = Bright).
    /// When `Some`, `LightmapHelper` uses `k = brightness - 0.5`; when `None`, falls back
    /// to `lightmap_gamma` directly.
    pub brightness_setting: Option<f32>,
    /// Direct lightmap adjustment used when no brightness setting is supplied.
    pub lightmap_gamma: f32,
    /// Java `GameSettings.GAMMA` (`0.0..=1.0`, default `0.5` -> exponent `1.0`).
    /// Post-pass computes `pow(rgb, 1.5 - display_gamma)`.
    pub display_gamma: f32,
    /// Java `GameSettings.COLORBLINDNESS_FIX` (`shaders/post/base.fsh`).
    pub colorblind: ColorblindMode,
    pub post_processing: PostProcessing,
    /// Optional multiplier on the fixed 70° hand FOV (e.g. zoom key).
    pub hand_fov_scale: f32,
    /// GameSettings.FOV_MODIFICATION also gates the hand's water adjustment.
    pub contextual_fov: bool,
    /// Local EntityCamera deathTime including the fractional tick.
    pub camera_death_time: Option<f32>,
    /// Easy Bridge target block highlight box (`GameSettings.EASY_BRIDGE_OUTLINE`).
    pub easy_bridge_outline: Option<BlockPos>,
    /// Keep world outlines when first-person zoom hides the held item.
    pub outline_during_zoom: bool,
    pub view_support_mode: bool,
    pub fullbright: bool,
    pub outline_visibility: f32,
    pub fancy_sign_outlines: bool,
    /// Active orthographic camera for `ScreenPhotoMode`.
    pub photo_ortho: Option<OrthoCamera>,
    /// `PhotoModeRenderer` shader index (`0` = NONE, `1..=10` = the Java photo passes).
    pub photo_shader: u8,
    /// `ScreenPhotoMode.intensityValue`, passed as the photo `intensity` uniform.
    pub photo_intensity: f32,
    /// Rainbow opacity `0..=1` when a rainbow is visible after rain.
    pub rainbow_alpha: f32,
    /// The local player's `Player.PlayerConfig` (Options → Player).
    pub player_skin: PlayerSkin,
    /// Debug-page wireframes (`SHOW_CHUNK_BORDERS`, `SHOW_COLLISION_BOXES`): world
    /// space line segments with their colour, drawn after the selection outline.
    pub debug_lines: Vec<([glam::Vec3; 2], [u8; 4])>,
}

/// Per-frame world post-processing parameters. Color multipliers are expressed
/// as deltas from neutral so the default has no effect.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PostProcessing {
    pub brightness: f32,
    pub contrast: f32,
    pub exposure: f32,
    pub saturation: f32,
    pub channels: [f32; 3],
    pub heat_haze: f32,
    pub time: f32,
    pub bloom: u8,
    pub fxaa: bool,
}

impl PostProcessing {
    pub(crate) fn active(self) -> bool {
        self.fxaa
            || self.bloom > 0
            || self.heat_haze > 0.0
            || [
                self.brightness,
                self.contrast,
                self.exposure,
                self.saturation,
            ] != [0.0; 4]
            || self.channels != [0.0; 3]
    }
}

/// `Player.PlayerConfig` toggles the renderer reads: `MobRendererPlayer` hides
/// the outer-layer bones and `ItemRenderer` mirrors the first-person hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerSkin {
    pub left_handed: bool,
    pub cape: bool,
    pub hat: bool,
    pub jacket: bool,
    pub sleeve_left: bool,
    pub sleeve_right: bool,
    pub pant_left: bool,
    pub pant_right: bool,
}

impl Default for PlayerSkin {
    fn default() -> Self {
        Self {
            left_handed: false,
            cape: true,
            hat: true,
            jacket: true,
            sleeve_left: true,
            sleeve_right: true,
            pant_left: true,
            pant_right: true,
        }
    }
}

impl PlayerSkin {
    /// `MobRendererPlayer.setupAnimations` / `drawFirstPersonHand`: whether a
    /// `player` model bone is drawn.
    pub fn bone_visible(&self, bone: &str) -> bool {
        match bone {
            "hat" => self.hat,
            "jacket" => self.jacket,
            "leftSleeve" => self.sleeve_left,
            "rightSleeve" => self.sleeve_right,
            "leftPant" => self.pant_left,
            "rightPant" => self.pant_right,
            _ => true,
        }
    }
}

impl FrameEffects {
    /// WorldRenderer.getFOVModifier applies death after the water adjustment.
    pub fn death_fov(degrees: f32, death_time: Option<f32>) -> f32 {
        match death_time {
            None => degrees,
            Some(t) => degrees / ((1. - 500. / (t + 500.)) * 2. + 1.),
        }
    }

    pub(crate) fn hand_fov_degrees(&self, underwater: bool) -> f32 {
        let base = if self.contextual_fov && underwater {
            60.
        } else {
            70.
        };
        (Self::death_fov(base, self.camera_death_time) * self.hand_fov_scale.clamp(0.1, 2.))
            .clamp(10., 110.)
    }
}

#[test]
fn java_hand_projection_underwater_and_during_death() {
    let mut fx = FrameEffects::default();
    assert_eq!(fx.hand_fov_degrees(false), 70.);
    assert_eq!(fx.hand_fov_degrees(true), 60.);
    fx.contextual_fov = false;
    assert_eq!(fx.hand_fov_degrees(true), 70.);
    for (time, air, water) in [
        (10., 67.35849, 57.735847),
        (10.5, 67.234245, 57.62935),
        (11., 67.110695, 57.523453),
        (20.5, 64.888695, 55.618877),
    ] {
        fx.camera_death_time = Some(time);
        fx.contextual_fov = false;
        assert_eq!(fx.hand_fov_degrees(true), air);
        fx.contextual_fov = true;
        assert_eq!(fx.hand_fov_degrees(false), air);
        assert_eq!(fx.hand_fov_degrees(true), water);
    }
}

impl Default for FrameEffects {
    fn default() -> Self {
        Self {
            held_map: None,
            dimension: Dimension::Overworld,
            terrain_mipmap_levels: 0,
            terrain_mipmap_smooth: true,
            breaking: None,
            weather: WeatherState::default(),
            lightning: Vec::new(),
            particles: Vec::new(),
            screen: ScreenEffects::default(),
            tile_entities: Vec::new(),
            third_person_player: None,
            preview_player: None,
            animation_tick: None,
            entity_shadows: false,
            items_3d: false,
            sky_darkness: None,
            brightness_setting: None,
            lightmap_gamma: 0.,
            display_gamma: 0.5,
            colorblind: ColorblindMode::None,
            post_processing: PostProcessing::default(),
            hand_fov_scale: 1.0,
            contextual_fov: true,
            camera_death_time: None,
            easy_bridge_outline: None,
            outline_during_zoom: false,
            view_support_mode: false,
            fullbright: false,
            outline_visibility: 0.25,
            fancy_sign_outlines: true,
            photo_ortho: None,
            photo_shader: 0,
            photo_intensity: 1.0,
            rainbow_alpha: 0.0,
            player_skin: PlayerSkin::default(),
            debug_lines: Vec::new(),
        }
    }
}
