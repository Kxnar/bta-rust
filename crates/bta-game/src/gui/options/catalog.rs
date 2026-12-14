//! Every option `ScreenOptions` shows: the nine `OptionsPages`, their
//! `OptionsCategory` sections, and how each [`Opt`] reads, edits and resets its
//! stored value in [`GameConfig`].

use super::packs::PackRow;
use crate::config::{DEBUG_CHORDS, GameConfig, HOTBAR_BINDINGS, KEYBINDS};
use crate::present::particles::ParticleQuality;

/// `OptionsPages` in sidebar order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Page {
    #[default]
    General,
    Player,
    Audio,
    Video,
    Controls,
    Accessibility,
    AssetPacks,
    LanguagePacks,
    Search,
    /// `OptionsPageDebug`: listed only with Developer Mode on, always reachable from
    /// the invisible 8x8 `ScreenPause` button 9.
    Debug,
}

impl Page {
    pub(crate) const ALL: [Page; 10] = [
        Page::General,
        Page::Player,
        Page::Audio,
        Page::Video,
        Page::Controls,
        Page::Accessibility,
        Page::AssetPacks,
        Page::LanguagePacks,
        Page::Search,
        Page::Debug,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Player => "Player",
            Page::Audio => "Audio",
            Page::Video => "Video",
            Page::Controls => "Controls",
            Page::Accessibility => "Accessibility",
            Page::AssetPacks => "Asset Packs",
            Page::LanguagePacks => "Language Packs",
            Page::Search => "Search",
            Page::Debug => "Debug Menu",
        }
    }

    /// `OptionsPage` icon (`Blocks.GRASS_RETRO`, `Items.STATUE_STONE`, ...).
    pub(crate) fn icon(self) -> &'static [&'static str] {
        match self {
            Page::General => &["minecraft:block/grass_retro"],
            Page::Player => &[
                "minecraft:item/statue_stone",
                "minecraft:block/statue_stone_lower",
            ],
            Page::Audio => &["minecraft:item/record_cat"],
            Page::Video => &["minecraft:item/flag"],
            Page::Controls => &["minecraft:item/boat"],
            Page::Accessibility => &[
                "minecraft:item/wand_monster_spawner",
                "minecraft:item/wand_monster",
            ],
            Page::AssetPacks => &["minecraft:item/painting"],
            Page::LanguagePacks => &["minecraft:item/book"],
            Page::Search => &["minecraft:block/glass"],
            Page::Debug => &["minecraft:block/bedrock"],
        }
    }
}

/// What a row shows on the right.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Widget {
    TooltipStyle,
    Switch(bool),
    /// Normalized position and the centered label.
    Slider(f32, String),
    /// A plain stone button (opens something).
    Button(String),
    /// A keybind (`KEYBINDS` action).
    Key(&'static str),
}

/// Every option the screen knows; stored values live in [`GameConfig`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opt {
    Fov,
    Difficulty,
    PlacementMode,
    AutoHit,
    EasyBridge,
    EasyBridgeOutline,
    ViewBobbing,
    GuiScale,
    TooltipStyle,
    ImmersiveMode,
    Overlay(usize),
    ItemClumping,
    OpenWorlds,
    OpenScreenshots,
    MasterVolume,
    Music,
    Fullscreen,
    Gamma,
    VSync,
    Colorblind,
    SmoothLighting,
    LightmapStyle,
    Brightness,
    Vignette,
    RenderDistance,
    GreedyMeshing,
    GpuCulling,
    Sensitivity,
    InvertMouse,
    FlightSmoothness,
    ToggleSneaking,
    /// Asset Packs / Language Packs page rows, drawn by [`super::packs`].
    Pack(PackRow),
    /// Audio page `ShortcutComponent` "gui.options.page.audio.reload".
    ReloadSound,
    /// Debug page `ShortcutComponent` "...debug.button.open.achievements".
    OpenAchievements,
    OpenSoundTest,
    OpenTextureViewer,
    OpenFontViewer,
    OpenModelViewer,
    OpenSeedViewer,
    ForceAmbientMusic,
    EnableCheats,
    WipeStats,
    UnlockStats,
    EditHud,
    ControllerSetup,
    Key(&'static str),
    /// BTA option stored in config extras: `(config.extra key, label, kind)`.
    Extra(&'static str, &'static str, ExtraKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtraKind {
    ScreenPadding,
    /// Switch with its default.
    Switch(bool),
    /// Percentage slider with its default (0..=1, shown as `int(100 v)%`).
    Percent(u8),
    /// `GameSettings.CUSTOM_FPS_LIMIT`: `0..=300` in steps of 5, below 15 "Unlimited"
    /// (default 165).
    Fps,
    /// `GameSettings.RENDER_SCALE`: the seven `RenderScale` values (default 1x).
    RenderScale,
    /// `GameSettings.AUTOSAVE_TIMER`: `int(v * 24) * 5` seconds, 0 "Off" (default 5 s).
    Autosave,
    /// `GameSettings.CLOUD_HEIGHT` over `-0.5..=1.0`, shown as `int(v * 100 + 100)%`
    /// (default `0.0`, "Default"). Stored as the slider position.
    CloudHeight,
    /// `GameSettings.MUSIC_FREQUENCY` (default `Default`).
    MusicFrequency,
    /// `GameSettings.SELECTED_SOUNDTRACK` (default `Mixed`).
    Soundtrack,
    /// `GameSettings.MIPMAP_LEVELS`: `OptionRange(0, 5)`, levels 0..=4.
    MipmapLevels,
    /// `GameSettings.MIPMAP_TYPE`: Rough, Smooth (default).
    MipmapType,
    /// `OptionEnum`: its labels and default index.
    Choice(&'static [&'static str], u8),
    /// `OptionRange(default, lowest, highest)` shown as the integer:
    /// `(lowest, highest, default)`.
    Range(u16, u16, u16),
    /// `OptionFloat` on a `FloatOptionComponent(lo, hi)` range, shown as
    /// `round(100 v)%` or "Default" at its default: `(lo, hi, default)` in hundredths.
    Scaled(u16, u16, u16),
    /// `GameSettings.PLAYER_HURT_SOUND` (`Player.PlayerConfig.HurtSound`, default
    /// `MASCULINE`).
    HurtSound,
    /// `GameSettings.TEXTURE_ANIMATIONS`: Off, Procedural, Custom (default).
    TextureAnimation,
}

/// `GameSettings.PLAYER_*` switches in `OptionsPages.PLAYER` order:
/// `(config.extra key, label, PlayerConfig bit)`. Only `left_handed` defaults off.
pub(crate) const PLAYER_SWITCHES: [(&str, &str, PlayerBit); 8] = [
    ("left_handed", "Left Handed", PlayerBit::LeftHand),
    ("show_cape", "Cape", PlayerBit::Cape),
    ("player_hat", "Hat", PlayerBit::Hat),
    ("player_jacket", "Jacket", PlayerBit::Jacket),
    ("player_sleeve_left", "Left Sleeve", PlayerBit::SleeveLeft),
    (
        "player_sleeve_right",
        "Right Sleeve",
        PlayerBit::SleeveRight,
    ),
    ("player_pant_left", "Left Pant Leg", PlayerBit::PantLeft),
    ("player_pant_right", "Right Pant Leg", PlayerBit::PantRight),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerBit {
    LeftHand,
    Cape,
    Hat,
    Jacket,
    SleeveLeft,
    SleeveRight,
    PantLeft,
    PantRight,
}

/// `Player.PlayerConfig.HurtSound` labels (`options.player.hurtsound.*`).
const HURT_SOUNDS: [&str; 3] = ["Masculine", "Feminine", "Neutral"];

/// The stored `Player.PlayerConfig` for the renderer (layers, left hand, cape).
pub(crate) fn player_skin(c: &GameConfig) -> bta_render::PlayerSkin {
    let on = |bit| {
        PLAYER_SWITCHES
            .iter()
            .find(|(_, _, b)| *b == bit)
            .is_some_and(|&(key, _, _)| c.option_switch(key, key != "left_handed"))
    };
    bta_render::PlayerSkin {
        left_handed: on(PlayerBit::LeftHand),
        cape: on(PlayerBit::Cape),
        hat: on(PlayerBit::Hat),
        jacket: on(PlayerBit::Jacket),
        sleeve_left: on(PlayerBit::SleeveLeft),
        sleeve_right: on(PlayerBit::SleeveRight),
        pant_left: on(PlayerBit::PantLeft),
        pant_right: on(PlayerBit::PantRight),
    }
}

/// `HurtSound.hurtSound` / `deathSound` sound event keys.
pub(crate) fn player_hurt_sounds(c: &GameConfig) -> (&'static str, &'static str) {
    match from_step(extra(c, "hurt_sound", 0.0), 3) {
        1 => ("mob.player.feminine.hurt", "mob.player.feminine.death"),
        2 => ("mob.player.neutral.hurt", "mob.player.neutral.death"),
        _ => ("mob.player.masculine.hurt", "mob.player.masculine.death"),
    }
}

/// `Minecraft.getAutosaveTimer`: `int(AUTOSAVE_TIMER * 24) * 5` seconds; `0` is off.
pub(crate) fn autosave_seconds(c: &GameConfig) -> u32 {
    autosave_steps(extra(c, "autosave", AUTOSAVE_DEFAULT)) * 5
}

/// `GameSettings.AUTOSAVE_TIMER` default `0.041666668` (one step, 5 seconds).
const AUTOSAVE_DEFAULT: f32 = 1.0 / 24.0;

fn autosave_steps(v: f32) -> u32 {
    // `f2i(v * 24)`; the epsilon keeps stored `k / 24` positions on step `k`.
    (v.clamp(0.0, 1.0) * 24.0 + 1e-4) as u32
}

const OVERLAY_LABELS: [&str; 6] = [
    "Coordinates Overlay",
    "Facing Overlay",
    "Clock Overlay",
    "Season Overlay",
    "Biome Overlay",
    "Weather Overlay",
];

/// `(page, [(section, options)])`.
pub(crate) fn page_sections(page: Page) -> Vec<(&'static str, Vec<Opt>)> {
    use ExtraKind as E;
    use Opt::*;
    match page {
        Page::General => vec![
            (
                "Gameplay",
                vec![
                    Fov,
                    Difficulty,
                    PlacementMode,
                    AutoHit,
                    EasyBridge,
                    EasyBridgeOutline,
                    ViewBobbing,
                ],
            ),
            (
                "User Interface",
                [
                    EditHud,
                    GuiScale,
                    Extra("screen_padding", "Screen Padding", E::ScreenPadding),
                    TooltipStyle,
                    Extra(
                        "font",
                        "Font",
                        E::Choice(&["Default", "Monospace", "Unicode"], 0),
                    ),
                ]
                .into_iter()
                .chain(std::iter::once(ImmersiveMode))
                .chain((0..6).map(Overlay))
                .chain([
                    Extra(
                        "chat_visibility",
                        "Chat Visibility",
                        E::Choice(&["Always Show", "Only Show When Chatting", "Never Show"], 0),
                    ),
                    Extra("show_fps", "FPS in Overlay", E::Switch(false)),
                    Extra("show_version", "Version in Overlay", E::Switch(false)),
                    Extra(
                        "food_health_regen_overlay",
                        "Show Food Regen",
                        E::Switch(true),
                    ),
                    Extra(
                        "item_descriptions",
                        "Item Description",
                        E::Choice(&ITEM_DESCRIPTIONS, 1),
                    ),
                    Extra(
                        "hide_undiscovered_items",
                        "Hide Undiscovered Items",
                        E::Switch(true),
                    ),
                    Extra("dynamic_cursor", "Dynamic Cursor", E::Switch(true)),
                    Extra("music_toast", "Music Toasts", E::Switch(true)),
                ])
                .collect(),
            ),
            (
                "Miscellaneous",
                vec![
                    Extra(
                        "discord_presence",
                        "Discord Rich Presence",
                        E::Switch(false),
                    ),
                    ItemClumping,
                    Extra("autosave", "Autosave", E::Autosave),
                    OpenWorlds,
                    OpenScreenshots,
                ],
            ),
        ],
        // `OptionsPages.PLAYER`: the nine `GameSettings.PLAYER_*` options.
        Page::Player => vec![(
            "Player",
            PLAYER_SWITCHES
                .iter()
                .map(|&(key, label, _)| Extra(key, label, E::Switch(key != "left_handed")))
                .chain([Extra("hurt_sound", "Hurt Sound", E::HurtSound)])
                .collect(),
        )],
        Page::Audio => vec![
            (
                "Audio",
                vec![
                    SUBTITLES,
                    Extra("selected_soundtrack", "Soundtrack", E::Soundtrack),
                    Extra("music_frequency", "Music Frequency", E::MusicFrequency),
                    Extra("mute_lost_focus", "Mute on Lost Focus", E::Switch(false)),
                    Extra(
                        "title_music",
                        "Play Music on Title Screen",
                        E::Switch(false),
                    ),
                    MasterVolume,
                    Music,
                    Extra("vol_world", "World Volume", E::Percent(100)),
                    Extra("vol_weather", "Weather Volume", E::Percent(100)),
                    Extra("vol_entities", "Entity Volume", E::Percent(100)),
                    Extra("vol_cave", "Cave Sounds Volume", E::Percent(100)),
                    Extra("vol_gui", "GUI Volume", E::Percent(100)),
                ],
            ),
            // A top-level `ShortcutComponent` after the category.
            ("", vec![ReloadSound]),
        ],
        Page::Video => vec![
            (
                "Display",
                vec![
                    Fullscreen,
                    Extra("borderless", "Borderless Fullscreen", E::Switch(true)),
                    Gamma,
                    VSync,
                    Extra("fps_limit", "FPS Limit", E::Fps),
                    Extra("render_scale", "Render Scale", E::RenderScale),
                    Colorblind,
                ],
            ),
            (
                "Visuals",
                vec![
                    SmoothLighting,
                    LightmapStyle,
                    Brightness,
                    Extra("connected_glass", "Connected Glass", E::Switch(false)),
                    Extra("fog", "Enable Fog", E::Switch(true)),
                    Extra("biome_water", "Biome Water", E::Switch(true)),
                    Extra("clouds", "Clouds", E::Switch(true)),
                    Extra("cloud_height", "Cloud Height", E::CloudHeight),
                    Extra(
                        "cloud_render_distance",
                        "Cloud Render Distance",
                        E::Scaled(25, 300, 200),
                    ),
                    Extra("leaf_shadow", "Leaf Shadowing", E::Switch(true)),
                    Vignette,
                    Extra("3Ditems", "3D Items", E::Switch(false)),
                    Extra("aurora", "Aurora", E::Switch(true)),
                    Extra("slime_particles", "Slime Chunk Particles", E::Switch(true)),
                    Extra("block_outline_width", "Outline Visibility", E::Percent(25)),
                ],
            ),
            (
                "Post Processing",
                vec![
                    Extra(
                        "color_correction_overworld",
                        "Overworld Color Correction",
                        E::Percent(50),
                    ),
                    Extra(
                        "color_correction_nether",
                        "Nether Color Correction",
                        E::Percent(50),
                    ),
                    Extra("fxaa", "FXAA", E::Switch(false)),
                    Extra("bloom", "Bloom", E::Choice(&["Off", "Low", "High"], 0)),
                    Extra("heat_haze", "Heat Haze", E::Percent(50)),
                ],
            ),
            (
                "Performance",
                vec![
                    RenderDistance,
                    Extra("mipmap_levels", "Mipmap Levels", E::MipmapLevels),
                    Extra("mipmap_type", "Mipmap Type", E::MipmapType),
                    Extra(
                        "transparency_depth_check",
                        "Translucent Depth Check",
                        E::Switch(true),
                    ),
                    Extra("frustum_culling", "Frustum Culling", E::Switch(true)),
                    Extra(
                        "chunk_rebuilds",
                        "Chunk Rebuilds Per Frame",
                        E::Range(2, 12, 6),
                    ),
                    Extra(
                        "leaves_quality",
                        "Leaves Quality",
                        E::Choice(&["Fast", "Smart", "Fancy"], 2),
                    ),
                    Extra(
                        "particle_quality",
                        "Particle Quality",
                        E::Choice(&["None", "Reduced", "All"], 2),
                    ),
                    Extra("particle_cap", "Max Particles", E::Range(500, 15000, 4000)),
                    Extra(
                        "particle_render_distance",
                        "Particle Render Distance",
                        E::Range(1, 24, 8),
                    ),
                    Extra(
                        "entity_render_distance",
                        "Entity Render Distance",
                        E::Scaled(10, 300, 100),
                    ),
                    Extra("entity_shadows", "Entity Shadows", E::Switch(true)),
                    Extra(
                        "cloud_quality",
                        "Cloud Quality",
                        E::Choice(&["Fast", "Fancy"], 1),
                    ),
                    Extra(
                        "text_outline_quality",
                        "Text Outline Quality",
                        E::Choice(&["Fast", "Fancy"], 1),
                    ),
                    // Port-only renderer switches (no Java counterpart).
                    GreedyMeshing,
                    GpuCulling,
                ],
            ),
        ],
        Page::Controls => vec![
            (
                "Mouse",
                vec![
                    Sensitivity,
                    InvertMouse,
                    Extra("raw_mouse", "Raw Mouse Input", E::Switch(false)),
                    Extra("item_dragging", "Enable Item Dragging", E::Switch(true)),
                    Extra("cinematic", "Cinematic Camera", E::Switch(false)),
                    FlightSmoothness,
                    Extra("turn_with_vehicle", "Turn with Vehicle", E::Switch(true)),
                ],
            ),
            (
                "Keyboard",
                vec![
                    ToggleSneaking,
                    Extra(
                        "swap_crafting_buttons",
                        "Swap Crafting Buttons",
                        E::Switch(false),
                    ),
                ],
            ),
            (
                "Controller",
                vec![
                    ControllerSetup,
                    Extra("controller_sensitivity", "Sensitivity", E::Percent(50)),
                    Extra(
                        "controller_menu_sensitivity",
                        "Menu Sensitivity",
                        E::Percent(50),
                    ),
                    Extra(
                        "controller_deadzone_left",
                        "Deadzone (Left)",
                        E::Percent(25),
                    ),
                    Extra(
                        "controller_deadzone_right",
                        "Deadzone (Right)",
                        E::Percent(25),
                    ),
                    Extra(
                        "controller_swap_triggers",
                        "Swap Triggers",
                        E::Switch(false),
                    ),
                    Extra("controller_swap_ab", "Swap A & B", E::Switch(false)),
                    Extra("controller_swap_xy", "Swap X & Y", E::Switch(false)),
                ],
            ),
            ("Interactions", keys(&["attack", "interact", "pick_block"])),
            ("Movement", keys(&KEY_MOVEMENT)),
            (
                "User Interface",
                std::iter::once(Extra(
                    "force_onscreen_keyboard",
                    "Force Onscreen Keyboard",
                    E::Switch(false),
                ))
                .chain(keys(&KEY_UI))
                .collect(),
            ),
            ("HUD Editor", keys(&KEY_HUD_EDITOR)),
            (
                "Hotbar",
                keys(&KEY_HOTBAR)
                    .into_iter()
                    .chain(keys(&HOTBAR_BINDINGS))
                    .collect(),
            ),
            ("View", keys(&KEY_VIEW)),
            ("Miscellaneous", keys(&KEY_MISC)),
        ],
        Page::Accessibility => vec![(
            "Accessibility",
            vec![
                SUBTITLES,
                GuiScale,
                ViewBobbing,
                Extra(
                    "fov_modification",
                    "Contextual FOV Modification",
                    E::Switch(true),
                ),
                Extra("camera_shake", "Screen Motion Effects", E::Switch(true)),
                Colorblind,
                Extra("turn_with_vehicle", "Turn with Vehicle", E::Switch(true)),
            ],
        )],
        // `OptionsPages.ASSET_PACKS`; an empty title is a component outside any
        // `OptionsCategory`.
        Page::AssetPacks => vec![
            ("", vec![Pack(PackRow::OpenAssetFolder)]),
            (
                "Textures",
                vec![
                    Extra(
                        "texture_animations",
                        "Animated Textures",
                        E::TextureAnimation,
                    ),
                    Extra("custom_animations", "Custom Animations", E::Switch(true)),
                    Extra("mob_variants", "Mob Variants", E::Switch(true)),
                    Extra("custom_lightmap", "Custom Lightmap", E::Switch(true)),
                    Extra(
                        "holiday_textures",
                        "Enable Holiday Textures",
                        E::Switch(true),
                    ),
                ],
            ),
            ("", vec![Pack(PackRow::ApplyAssetPacks)]),
            ("Selected Asset Packs", vec![Pack(PackRow::SelectedAssets)]),
            (
                "Available Asset Packs",
                vec![Pack(PackRow::AvailableAssets)],
            ),
        ],
        Page::LanguagePacks => vec![
            ("", vec![Pack(PackRow::OpenLanguageFolder)]),
            ("Language Packs", vec![Pack(PackRow::Languages)]),
        ],
        Page::Search => vec![],
        Page::Debug => vec![
            (
                "Settings",
                vec![
                    Extra("developer_mode", "Developer Mode", E::Switch(false)),
                    Extra("view_support_mode", "View Supports", E::Switch(false)),
                    Extra("lock_camera", "Lock Camera", E::Switch(false)),
                    Extra("show_debug_screen", "Show Debug Screen", E::Switch(false)),
                    Extra("show_frame_times", "Show Frame Times", E::Switch(false)),
                    Extra("show_chunk_borders", "Show Chunk Borders", E::Switch(false)),
                    Extra(
                        "show_collision_boxes",
                        "Show Collision Boxes",
                        E::Switch(false),
                    ),
                    Extra(
                        "show_item_debug_info",
                        "Advanced Item Info",
                        E::Switch(false),
                    ),
                    Extra(
                        "start_in_fullscreen",
                        "Start In Fullscreen",
                        E::Switch(true),
                    ),
                ],
            ),
            (
                "Debug Controls",
                [
                    Key("debug"),
                    Key("release_cursor"),
                    Key("toggle_frame_limit"),
                    Key("load_chunks_quickly"),
                ]
                .into_iter()
                .chain(keys(&DEBUG_CHORDS))
                .collect(),
            ),
            (
                "Utilities",
                vec![
                    OpenModelViewer,
                    OpenSoundTest,
                    OpenTextureViewer,
                    OpenSeedViewer,
                    OpenFontViewer,
                    OpenAchievements,
                ],
            ),
            (
                "Tests",
                vec![ForceAmbientMusic, EnableCheats, WipeStats, UnlockStats],
            ),
        ],
    }
}

/// `OptionsPages.CONTROLS` keybind categories (Java order). Debug actions have their own page.
const KEY_MOVEMENT: [&str; 10] = [
    "forward",
    "back",
    "left",
    "right",
    "jump",
    "sneak",
    "fly",
    "auto_walk",
    "easy_bridge",
    "sprint",
];
const KEY_UI: [&str; 14] = [
    "inventory",
    "chat",
    "command",
    "guidebook",
    "show_recipe",
    "show_usage",
    "description",
    "achievements",
    "statistics",
    "player_list",
    "hide_hud",
    "debug",
    "toggle_info_overlay",
    "sort_inventory",
];
const KEY_HUD_EDITOR: [&str; 10] = [
    "hud_select",
    "hud_context",
    "hud_nudge_up",
    "hud_nudge_down",
    "hud_nudge_left",
    "hud_nudge_right",
    "hud_nudge_fast",
    "hud_reset",
    "hud_exit",
    "hud_onboarding",
];
const KEY_HOTBAR: [&str; 4] = ["hotbar_left", "hotbar_right", "hotbar_switch", "drop"];
const KEY_VIEW: [&str; 9] = [
    "look_left",
    "look_right",
    "look_up",
    "look_down",
    "center_view",
    "zoom",
    "cinematic_camera",
    "perspective",
    "photo_mode",
];
const KEY_MISC: [&str; 6] = [
    "toggle_fog",
    "toggle_gamma",
    "lock_rotation",
    "screenshot",
    "show_console",
    "fullscreen",
];

fn keys(actions: &[&str]) -> Vec<Opt> {
    actions
        .iter()
        .filter_map(|a| KEYBINDS.iter().find(|(k, _, _)| k == a))
        .map(|(a, _, _)| Opt::Key(a))
        .collect()
}

/// `RenderScale` labels.
const RENDER_SCALES: [&str; 7] = ["0.0625x", "0.125x", "0.25x", "0.5x", "1x", "2x", "4x"];

pub(super) const SUBTITLES: Opt = Opt::Extra("subtitles", "Subtitles", ExtraKind::Switch(false));
pub(super) const SUBTITLE_HORIZONTAL: Opt = Opt::Extra(
    "subtitle_horizontal_alignment",
    "Horizontal Alignment",
    ExtraKind::Choice(&["Left", "Center", "Right"], 2),
);
pub(super) const SUBTITLE_VERTICAL: Opt = Opt::Extra(
    "subtitle_vertical_alignment",
    "Vertical Alignment",
    ExtraKind::Choice(&["Top", "Center", "Bottom"], 2),
);

pub(crate) fn subtitle_alignment(c: &GameConfig) -> [f32; 2] {
    [
        "subtitle_horizontal_alignment",
        "subtitle_vertical_alignment",
    ]
    .map(|key| step(from_step(extra(c, key, 1.0), 3), 3))
}

pub(crate) fn subtitles_enabled(c: &GameConfig) -> bool {
    extra(c, "subtitles", 0.0) > 0.5
}

/// Stored music options (`selected_soundtrack`, `music_frequency`, `title_music`).
pub(crate) fn music_settings(c: &GameConfig) -> bta_audio::MusicSettings {
    let idx = |key, n: u32, d| from_step(extra(c, key, step(d, n)), n) as usize;
    bta_audio::MusicSettings {
        frequency: bta_audio::MusicFrequency::ALL[idx("music_frequency", 5, 2)],
        soundtrack: bta_audio::Soundtrack::ALL[idx("selected_soundtrack", 3, 0)],
        title_music: extra(c, "title_music", 0.0) > 0.5,
        muted: c.master_volume * c.music_volume <= 0.0,
    }
}

/// `GameSettings.PARTICLES_CAP` and whether `PARTICLES_QUALITY` spawns any
/// particles (`NONE` does not).
pub(crate) fn particle_settings(c: &GameConfig) -> (usize, ParticleQuality) {
    let (lo, hi, d) = (500, 15000, 4000);
    let cap = span_value(extra(c, "particle_cap", span_pos(lo, hi, d)), lo, hi);
    let index = from_step(extra(c, "particle_quality", 1.0), 3) as usize;
    let quality = [
        ParticleQuality::None,
        ParticleQuality::Reduced,
        ParticleQuality::All,
    ][index];
    (usize::from(cap), quality)
}

/// `GameSettings.MUSIC_TOASTS`.
pub(crate) fn music_toasts_enabled(c: &GameConfig) -> bool {
    extra(c, "music_toast", 1.0) > 0.5
}

/// `DescriptionPromptEnum` labels (`options.itemDescriptions.*`).
const ITEM_DESCRIPTIONS: [&str; 3] = ["Never Prompt", "Prompt", "Always Show"];

/// The `GameSettings` that shape `TooltipElement.getTooltipText`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TooltipSettings {
    /// `ITEM_DESCRIPTIONS`: 0 Never Prompt, 1 Prompt, 2 Always Show.
    pub(crate) descriptions: u8,
    /// `SHOW_ITEM_DEBUG_INFO` (Debug page, "Advanced Item Info").
    pub(crate) debug: bool,
    /// `SWAP_CRAFTING_BUTTONS`: swaps Shift and Ctrl over a crafting result.
    pub(crate) swap_crafting: bool,
    /// `gui.tooltip.prompt.description` formatted with `KEY_DESCRIPTION.getKeyName()`.
    pub(crate) prompt: String,
}

pub(crate) fn tooltip_settings(c: &GameConfig, lang: &bta_assets::Lang) -> TooltipSettings {
    let key = crate::config::key_display(c.key_for("description"));
    TooltipSettings {
        descriptions: from_step(
            extra(c, "item_descriptions", step(1, 3)),
            ITEM_DESCRIPTIONS.len() as u32,
        ) as u8,
        debug: extra(c, "show_item_debug_info", 0.0) > 0.5,
        swap_crafting: extra(c, "swap_crafting_buttons", 0.0) > 0.5,
        prompt: lang
            .get("gui.tooltip.prompt.description")
            .unwrap_or("%s: Show more...")
            .replacen("%s", &key, 1),
    }
}

/// `GameSettings.DEVELOPER_MODE`: shows the Debug page in the sidebar.
pub(crate) fn developer_mode(c: &GameConfig) -> bool {
    extra(c, "developer_mode", 0.0) > 0.5
}

/// `GameSettings.MUTE_ON_LOST_FOCUS`.
pub(crate) fn mute_on_lost_focus(c: &GameConfig) -> bool {
    extra(c, "mute_lost_focus", 0.0) > 0.5
}

pub(super) fn on_off(b: bool) -> &'static str {
    if b { "ON" } else { "OFF" }
}

fn extra(c: &GameConfig, key: &str, default: f32) -> f32 {
    c.extra.get(key).copied().unwrap_or(default)
}

fn extra_default(k: ExtraKind) -> f32 {
    match k {
        ExtraKind::ScreenPadding => 0.02,
        ExtraKind::Switch(b) => f32::from(u8::from(b)),
        ExtraKind::Percent(p) => f32::from(p) / 100.0,
        ExtraKind::Fps => step(33, 61),
        ExtraKind::RenderScale => step(4, 7),
        ExtraKind::Autosave => AUTOSAVE_DEFAULT,
        ExtraKind::CloudHeight => 1.0 / 3.0,
        ExtraKind::MusicFrequency => step(2, 5),
        ExtraKind::Soundtrack => 0.0,
        ExtraKind::MipmapLevels => 0.,
        ExtraKind::MipmapType => 1.,
        ExtraKind::HurtSound => 0.,
        ExtraKind::TextureAnimation => 1.,
        ExtraKind::Choice(labels, d) => step(u32::from(d), labels.len() as u32),
        ExtraKind::Range(lo, hi, d) | ExtraKind::Scaled(lo, hi, d) => span_pos(lo, hi, d),
    }
}

/// Slider position of `v` among `n` evenly spaced steps.
fn step(v: u32, n: u32) -> f32 {
    v as f32 / (n.max(2) - 1) as f32
}

/// Slider position of `v` over `lo..=hi`.
fn span_pos(lo: u16, hi: u16, v: u16) -> f32 {
    f32::from(v.saturating_sub(lo)) / f32::from(hi.saturating_sub(lo).max(1))
}

/// Value at slider position `pos` over `lo..=hi`, rounded to an integer.
fn span_value(pos: f32, lo: u16, hi: u16) -> u16 {
    lo + (pos.clamp(0.0, 1.0) * f32::from(hi.saturating_sub(lo))).round() as u16
}

fn from_step(pos: f32, n: u32) -> u32 {
    (pos.clamp(0.0, 1.0) * (n.max(2) - 1) as f32).round() as u32
}

impl Opt {
    pub(crate) fn label(self) -> String {
        match self {
            Opt::Fov => "Field of View".into(),
            Opt::Difficulty => "Difficulty".into(),
            Opt::PlacementMode => "Placement Mode".into(),
            Opt::AutoHit => "Auto Hit".into(),
            Opt::EasyBridge => "Easy Bridge".into(),
            Opt::EasyBridgeOutline => "Easy Bridge Outline".into(),
            Opt::ViewBobbing => "View Bobbing".into(),
            Opt::GuiScale => "Global GUI Scale".into(),
            Opt::TooltipStyle => "Tooltip Style".into(),
            Opt::ImmersiveMode => "Immersive Mode".into(),
            Opt::Overlay(i) => OVERLAY_LABELS[i].into(),
            Opt::ItemClumping => "Enable Item Clumping".into(),
            Opt::OpenWorlds => "Worlds Folder".into(),
            Opt::OpenScreenshots => "Screenshots Folder".into(),
            Opt::MasterVolume => "Master Volume".into(),
            Opt::Music => "Music Volume".into(),
            Opt::Fullscreen => "Full Screen".into(),
            Opt::Gamma => "Gamma".into(),
            Opt::VSync => "Enable VSync".into(),
            Opt::Colorblind => "Colorblind Assist".into(),
            Opt::SmoothLighting => "Smooth Lighting".into(),
            Opt::LightmapStyle => "Lightmap Style".into(),
            Opt::Brightness => "Brightness".into(),
            Opt::Vignette => "Vignette".into(),
            Opt::RenderDistance => "Render Distance".into(),
            Opt::GreedyMeshing => "Greedy Meshing".into(),
            Opt::GpuCulling => "GPU Culling".into(),
            Opt::Sensitivity => "Sensitivity".into(),
            Opt::InvertMouse => "Invert Mouse".into(),
            Opt::FlightSmoothness => "Flight Smoothness".into(),
            Opt::ToggleSneaking => "Toggle Sneaking".into(),
            Opt::Pack(r) => r.label().into(),
            Opt::ReloadSound => "Reload Sound Engine".into(),
            Opt::OpenAchievements => "Open Achievements".into(),
            Opt::OpenTextureViewer => "Open Texture Viewer".into(),
            Opt::OpenFontViewer => "Open Font Tester".into(),
            Opt::OpenModelViewer => "Open Model Viewer".into(),
            Opt::OpenSoundTest => "Open Sound Test".into(),
            Opt::OpenSeedViewer => "Open Seed Viewer".into(),
            Opt::ForceAmbientMusic => "Force Ambient Music".into(),
            Opt::EnableCheats => "Enable Cheats".into(),
            Opt::WipeStats => "Delete Stats".into(),
            Opt::UnlockStats => "Unlock all stats".into(),
            Opt::EditHud => "Open HUD Editor...".into(),
            Opt::ControllerSetup => "Controller Setup...".into(),
            Opt::Key(a) => KEYBINDS
                .iter()
                .find(|(k, _, _)| *k == a)
                .map_or(a, |(_, l, _)| l)
                .to_string(),
            Opt::Extra(_, l, _) => l.into(),
        }
    }

    /// The widget for the current config value.
    pub(crate) fn widget(self, c: &GameConfig, gui_max: u32) -> Widget {
        let pct = |v: f32| format!("{}%", (v * 100.0).round() as i32);
        match self {
            Opt::TooltipStyle => Widget::TooltipStyle,
            // `options.fov.min` / `options.fov.max` at the slider ends.
            Opt::Fov => Widget::Slider(
                (c.fov - 30.0) / 100.0,
                match c.fov {
                    f if f <= 30.0 => "Binoculars".into(),
                    f if f >= 130.0 => "Quake Pro".into(),
                    f => format!("{:.0}°", f),
                },
            ),
            Opt::Difficulty => Widget::Slider(
                step(u32::from(c.difficulty), 4),
                ["Peaceful", "Easy", "Normal", "Hard"][usize::from(c.difficulty.min(3))].into(),
            ),
            Opt::PlacementMode => Widget::Button(
                match c.placement_mode {
                    1 => "options.placementMode.facing",
                    2 => "options.placementMode.side",
                    _ => "options.placementMode.default",
                }
                .into(),
            ),
            Opt::AutoHit => Widget::Switch(c.auto_hit),
            Opt::EasyBridge => Widget::Switch(c.easy_bridge),
            Opt::EasyBridgeOutline => Widget::Switch(c.easy_bridge_outline),
            Opt::ViewBobbing => Widget::Switch(c.view_bobbing),
            Opt::GuiScale => {
                // OptionGuiScale: Auto, then max-1 .. 1.
                let n = gui_max.max(1);
                let label = if c.gui_scale == 0 {
                    "Auto".to_string()
                } else {
                    format!("{}x", c.gui_scale.min(n))
                };
                let idx = if c.gui_scale == 0 {
                    0
                } else {
                    n.saturating_sub(c.gui_scale.min(n)) + 1
                };
                Widget::Slider(step(idx.min(n), n + 1), label)
            }
            Opt::ImmersiveMode => Widget::Slider(
                step(u32::from(c.immersive_mode), 3),
                ["Off", "Hide HUD", "Hide All"][usize::from(c.immersive_mode.min(2))].into(),
            ),
            Opt::Overlay(i) => Widget::Switch(c.overlays[i]),
            Opt::ItemClumping => Widget::Switch(c.item_clumping),
            Opt::OpenWorlds | Opt::OpenScreenshots => Widget::Button("Open".into()),
            Opt::MasterVolume => Widget::Slider(c.master_volume, pct(c.master_volume)),
            Opt::Music => Widget::Slider(c.music_volume, pct(c.music_volume)),
            Opt::Fullscreen => Widget::Switch(extra(c, "fullscreen", 0.0) > 0.5),
            Opt::Gamma => Widget::Slider(c.gamma, format!("{}%", (200.0 * c.gamma) as i32)),
            Opt::VSync => Widget::Switch(c.vsync),
            Opt::Colorblind => Widget::Slider(
                step(u32::from(c.colorblind), 5),
                [
                    "None",
                    "Protanopia",
                    "Deuteranopia",
                    "Tritanopia",
                    "Grayscale",
                ][usize::from(c.colorblind.min(4))]
                .into(),
            ),
            Opt::SmoothLighting => Widget::Switch(c.smooth_lighting),
            Opt::LightmapStyle => Widget::Slider(
                f32::from(u8::from(c.colorized_lightmap)),
                if c.colorized_lightmap {
                    "Colorized"
                } else {
                    "Grayscale"
                }
                .into(),
            ),
            Opt::Brightness => Widget::Slider(c.brightness, brightness_label(c.brightness)),
            Opt::Vignette => Widget::Switch(c.vignette),
            Opt::RenderDistance => {
                // `OptionRange("renderDistance", 12, 2, 32)`.
                let (lo, hi) = (2.0, 32.0);
                Widget::Slider(
                    (c.render_distance as f32 - lo) / (hi - lo),
                    format!("{} chunks", c.render_distance),
                )
            }
            Opt::GreedyMeshing => Widget::Switch(c.greedy_meshing),
            Opt::GpuCulling => Widget::Switch(c.gpu_culling),
            Opt::Sensitivity => {
                let v = sensitivity_pos(c);
                let label = match v {
                    v if v <= 0.0 => "*yawn*".to_string(),
                    v if v >= 1.0 => "PLAID".to_string(),
                    v => format!("{}%", (200.0 * v) as i32),
                };
                Widget::Slider(v, label)
            }
            Opt::InvertMouse => Widget::Switch(c.invert_mouse),
            Opt::FlightSmoothness => Widget::Slider(c.flight_smoothness, pct(c.flight_smoothness)),
            Opt::ToggleSneaking => Widget::Switch(c.toggle_sneaking),
            Opt::Pack(r) => Widget::Button(r.label().into()),
            Opt::ReloadSound
            | Opt::OpenAchievements
            | Opt::EditHud
            | Opt::ControllerSetup
            | Opt::OpenTextureViewer
            | Opt::OpenFontViewer
            | Opt::OpenModelViewer
            | Opt::OpenSoundTest
            | Opt::OpenSeedViewer
            | Opt::ForceAmbientMusic
            | Opt::WipeStats
            | Opt::UnlockStats
            | Opt::EnableCheats => Widget::Button(self.label()),
            Opt::Key(a) => Widget::Key(a),
            Opt::Extra(key, _, kind) => {
                let v = extra(c, key, extra_default(kind));
                match kind {
                    ExtraKind::Switch(_) => Widget::Switch(v > 0.5),
                    ExtraKind::Percent(_) => Widget::Slider(v, pct(v)),
                    ExtraKind::Fps => {
                        let fps = from_step(v, 61) * 5;
                        let label = if c.vsync {
                            "VSync".to_string()
                        } else if fps < 15 {
                            "Unlimited".to_string()
                        } else {
                            fps.to_string()
                        };
                        Widget::Slider(v, label)
                    }
                    ExtraKind::RenderScale => {
                        Widget::Slider(v, RENDER_SCALES[from_step(v, 7) as usize].into())
                    }
                    ExtraKind::Autosave => {
                        let n = autosave_steps(v);
                        let label = if n == 0 {
                            "Off".to_string()
                        } else {
                            format!("{} seconds", n * 5)
                        };
                        Widget::Slider(v, label)
                    }
                    ExtraKind::MusicFrequency => {
                        let f = bta_audio::MusicFrequency::ALL[from_step(v, 5) as usize];
                        Widget::Slider(v, f.label().into())
                    }
                    ExtraKind::Soundtrack => {
                        let t = bta_audio::Soundtrack::ALL[from_step(v, 3) as usize];
                        Widget::Slider(v, t.label().into())
                    }
                    ExtraKind::MipmapLevels => {
                        let level = from_step(v, 5);
                        Widget::Slider(step(level, 5), level.to_string())
                    }
                    ExtraKind::MipmapType => {
                        let smooth = v >= 0.5;
                        let label = if smooth { "Smooth" } else { "Rough" };
                        Widget::Slider(f32::from(u8::from(smooth)), label.into())
                    }
                    ExtraKind::HurtSound => {
                        let i = from_step(v, 3);
                        Widget::Slider(step(i, 3), HURT_SOUNDS[i as usize].into())
                    }
                    ExtraKind::Choice(labels, _) => {
                        let n = labels.len() as u32;
                        let i = from_step(v, n);
                        Widget::Slider(step(i, n), labels[i as usize].into())
                    }
                    ExtraKind::Range(lo, hi, _) => {
                        let n = span_value(v, lo, hi);
                        Widget::Slider(span_pos(lo, hi, n), n.to_string())
                    }
                    ExtraKind::ScreenPadding => {
                        Widget::Slider(v, format!("{}px", c.screen_padding()))
                    }
                    ExtraKind::Scaled(lo, hi, d) => {
                        let n = span_value(v, lo, hi);
                        let label = if n == d {
                            "Default".to_string()
                        } else {
                            format!("{n}%")
                        };
                        Widget::Slider(v, label)
                    }
                    ExtraKind::TextureAnimation => {
                        let i = from_step(v, 3);
                        let label = ["Off", "Procedural", "Custom"][i as usize];
                        Widget::Slider(step(i, 3), label.into())
                    }
                    ExtraKind::CloudHeight => {
                        let pct = (v * 150.0).round() as i32 + 50;
                        let label = if pct == 100 {
                            "Default".to_string()
                        } else {
                            format!("{pct}%")
                        };
                        Widget::Slider(v, label)
                    }
                }
            }
        }
    }

    /// Apply a slider position.
    pub(crate) fn set_slider(self, c: &mut GameConfig, v: f32, gui_max: u32) {
        let v = v.clamp(0.0, 1.0);
        match self {
            // BTA `int(cameraFov * 100 + 30)`: 30..=130 degrees.
            Opt::Fov => c.fov = (30.0 + f64::from(v) * 100.0).trunc().clamp(30.0, 130.0) as f32,
            Opt::Difficulty => c.difficulty = from_step(v, 4) as u8,
            Opt::GuiScale => {
                let n = gui_max.max(1);
                let idx = from_step(v, n + 1);
                c.gui_scale = if idx == 0 { 0 } else { n + 1 - idx };
            }
            Opt::ImmersiveMode => c.immersive_mode = from_step(v, 3) as u8,
            Opt::MasterVolume => c.master_volume = (v * 100.0).round() / 100.0,
            Opt::Music => c.music_volume = (v * 100.0).round() / 100.0,
            Opt::Gamma => c.gamma = (v * 200.0).round() / 200.0,
            Opt::Colorblind => c.colorblind = from_step(v, 5) as u8,
            Opt::LightmapStyle => c.colorized_lightmap = v >= 0.5,
            Opt::Brightness => c.brightness = (v * 200.0).round() / 200.0,
            Opt::RenderDistance => c.render_distance = (2.0 + v * 30.0).round() as u32,
            Opt::Sensitivity => c.set_mouse_sensitivity_position(v),
            Opt::FlightSmoothness => c.flight_smoothness = (v * 100.0).round() / 100.0,
            Opt::Extra(key, _, kind) => {
                let v = match kind {
                    ExtraKind::MipmapLevels => step(from_step(v, 5), 5),
                    ExtraKind::MipmapType => v.round(),
                    ExtraKind::Fps => step(from_step(v, 61), 61),
                    ExtraKind::RenderScale => step(from_step(v, 7), 7),
                    // OptionFloat over 0..=1; snapped to the 25 displayed steps.
                    ExtraKind::Autosave => (v * 24.0).round() / 24.0,
                    ExtraKind::HurtSound => step(from_step(v, 3), 3),
                    ExtraKind::TextureAnimation => step(from_step(v, 3), 3),
                    ExtraKind::Choice(labels, _) => {
                        let n = labels.len() as u32;
                        step(from_step(v, n), n)
                    }
                    ExtraKind::Range(lo, hi, _) => span_pos(lo, hi, span_value(v, lo, hi)),
                    ExtraKind::MusicFrequency => step(from_step(v, 5), 5),
                    ExtraKind::Soundtrack => step(from_step(v, 3), 3),
                    _ => v,
                };
                c.extra.insert(key.into(), v);
            }
            _ => {}
        }
    }

    /// Flip a switch.
    pub(crate) fn toggle(self, c: &mut GameConfig) {
        match self {
            Opt::PlacementMode => c.placement_mode = (c.placement_mode + 1) % 3,
            Opt::AutoHit => c.auto_hit = !c.auto_hit,
            Opt::EasyBridge => c.easy_bridge = !c.easy_bridge,
            Opt::EasyBridgeOutline => c.easy_bridge_outline = !c.easy_bridge_outline,
            Opt::ViewBobbing => c.view_bobbing = !c.view_bobbing,
            Opt::Overlay(i) => c.overlays[i] = !c.overlays[i],
            Opt::ItemClumping => c.item_clumping = !c.item_clumping,
            Opt::VSync => c.vsync = !c.vsync,
            Opt::SmoothLighting => c.smooth_lighting = !c.smooth_lighting,
            Opt::Vignette => c.vignette = !c.vignette,
            Opt::GreedyMeshing => c.greedy_meshing = !c.greedy_meshing,
            Opt::GpuCulling => c.gpu_culling = !c.gpu_culling,
            Opt::InvertMouse => c.invert_mouse = !c.invert_mouse,
            Opt::ToggleSneaking => c.toggle_sneaking = !c.toggle_sneaking,
            Opt::Fullscreen => {
                let v = extra(c, "fullscreen", 0.0) > 0.5;
                c.extra.insert("fullscreen".into(), f32::from(u8::from(!v)));
            }
            Opt::Extra(key, _, k) => {
                let v = extra(c, key, extra_default(k)) > 0.5;
                c.extra.insert(key.into(), f32::from(u8::from(!v)));
            }
            _ => {}
        }
    }

    /// Whether a change needs meshes/renderer state rebuilt.
    pub(crate) fn rebuild(self) -> bool {
        matches!(
            self,
            Opt::SmoothLighting | Opt::GreedyMeshing | Opt::RenderDistance | Opt::LightmapStyle
        )
    }

    /// Whether the option differs from its default (shows the reset icon).
    pub(crate) fn changed(self, c: &GameConfig, gui_max: u32) -> bool {
        let d = GameConfig::default();
        match self {
            Opt::TooltipStyle => c.tooltip_style != d.tooltip_style,
            Opt::Key(a) => c.key_for(a) != d.key_for(a),
            Opt::Pack(_) => false,
            Opt::ReloadSound
            | Opt::OpenAchievements
            | Opt::EditHud
            | Opt::ControllerSetup
            | Opt::OpenTextureViewer
            | Opt::OpenFontViewer
            | Opt::OpenModelViewer
            | Opt::OpenSoundTest
            | Opt::OpenSeedViewer
            | Opt::ForceAmbientMusic
            | Opt::WipeStats
            | Opt::UnlockStats
            | Opt::EnableCheats => false,
            Opt::OpenWorlds | Opt::OpenScreenshots => false,
            _ => self.widget(c, gui_max) != self.widget(&d, gui_max),
        }
    }

    /// Restore the default value.
    pub(crate) fn reset(self, c: &mut GameConfig) {
        let d = GameConfig::default();
        match self {
            Opt::Fov => c.fov = d.fov,
            Opt::Difficulty => c.difficulty = d.difficulty,
            Opt::PlacementMode => c.placement_mode = d.placement_mode,
            Opt::AutoHit => c.auto_hit = d.auto_hit,
            Opt::EasyBridge => c.easy_bridge = d.easy_bridge,
            Opt::EasyBridgeOutline => c.easy_bridge_outline = d.easy_bridge_outline,
            Opt::ViewBobbing => c.view_bobbing = d.view_bobbing,
            Opt::GuiScale => c.gui_scale = d.gui_scale,
            Opt::TooltipStyle => c.tooltip_style = d.tooltip_style,
            Opt::ImmersiveMode => c.immersive_mode = d.immersive_mode,
            Opt::Overlay(i) => c.overlays[i] = d.overlays[i],
            Opt::ItemClumping => c.item_clumping = d.item_clumping,
            Opt::MasterVolume => c.master_volume = d.master_volume,
            Opt::Music => c.music_volume = d.music_volume,
            Opt::Gamma => c.gamma = d.gamma,
            Opt::VSync => c.vsync = d.vsync,
            Opt::Colorblind => c.colorblind = d.colorblind,
            Opt::SmoothLighting => c.smooth_lighting = d.smooth_lighting,
            Opt::LightmapStyle => c.colorized_lightmap = d.colorized_lightmap,
            Opt::Brightness => c.brightness = d.brightness,
            Opt::Vignette => c.vignette = d.vignette,
            Opt::RenderDistance => c.render_distance = d.render_distance,
            Opt::GreedyMeshing => c.greedy_meshing = d.greedy_meshing,
            Opt::GpuCulling => c.gpu_culling = d.gpu_culling,
            Opt::Sensitivity => c.mouse_sensitivity = d.mouse_sensitivity,
            Opt::InvertMouse => c.invert_mouse = d.invert_mouse,
            Opt::FlightSmoothness => c.flight_smoothness = d.flight_smoothness,
            Opt::ToggleSneaking => c.toggle_sneaking = d.toggle_sneaking,
            Opt::Fullscreen => {
                c.extra.remove("fullscreen");
            }
            Opt::Key(a) => {
                c.keybinds.insert(a.into(), d.key_for(a).into());
            }
            Opt::Extra(key, _, _) => {
                c.extra.remove(key);
            }
            _ => {}
        }
    }
}

/// `GameSettings.BRIGHTNESS` label: Moody / Default / Bright at 0, 50, 100%.
pub(crate) fn brightness_label(v: f32) -> String {
    let p = (200.0 * v) as i32;
    match p {
        0 => "Moody".into(),
        100 => "Default".into(),
        200 => "Bright".into(),
        p => format!("{p}%"),
    }
}

/// Mouse sensitivity slider position (Java `0.5` = 100% = our `0.15`).
fn sensitivity_pos(c: &GameConfig) -> f32 {
    c.mouse_sensitivity_position().clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_pages_defaults_and_controls() {
        // PICK-11: GameSettings.VIEW_SUPPORT_MODE defaults to off.
        {
            let mut config = GameConfig::default();
            let opt = page_sections(Page::Debug)[0]
                .1
                .iter()
                .copied()
                .find(|o| o.label() == "View Supports")
                .unwrap();
            assert!(!opt.changed(&config, 3));
            opt.toggle(&mut config);
            assert!(config.option_switch("view_support_mode", false));
        }
        {
            let mut config = GameConfig::default();
            let opt = Opt::PlacementMode;
            for mode in ["default", "facing", "side", "default"] {
                assert_eq!(
                    opt.widget(&config, 3),
                    Widget::Button(format!("options.placementMode.{mode}"))
                );
                assert_eq!(opt.changed(&config, 3), mode != "default");
                opt.toggle(&mut config);
            }
            opt.reset(&mut config);
            assert_eq!(config.placement_mode, 0);
        }
        {
            let mut config = GameConfig::default();
            for (position, degrees) in [(0.0, 0.0096), (0.5, 0.15), (1.0, 0.6144)] {
                Opt::Sensitivity.set_slider(&mut config, position, 3);
                assert!((config.mouse_sensitivity - degrees).abs() < 0.000_001);
                assert!((sensitivity_pos(&config) - position).abs() < 0.000_001);
            }
        }
        {
            let sections = page_sections(Page::Video);
            let names: Vec<_> = sections.iter().map(|(n, _)| *n).collect();
            assert_eq!(
                names,
                ["Display", "Visuals", "Post Processing", "Performance"]
            );
            let labels: Vec<_> = sections
                .iter()
                .flat_map(|(_, rows)| rows.iter().map(|o| o.label()))
                .collect();
            // `OptionsPages.VIDEO`, plus the port-only Greedy Meshing / GPU Culling.
            assert_eq!(labels.len(), 7 + 15 + 5 + 14 + 2);
            let c = GameConfig::default();
            let row = |label: &str| {
                *sections
                    .iter()
                    .flat_map(|(_, rows)| rows)
                    .find(|o| o.label() == label)
                    .unwrap_or_else(|| panic!("{label}"))
            };
            for (label, shown) in [
                ("Cloud Render Distance", "Default"),
                ("Entity Render Distance", "Default"),
                ("Bloom", "Off"),
                ("Leaves Quality", "Fancy"),
                ("Particle Quality", "All"),
                ("Max Particles", "4000"),
                ("Particle Render Distance", "8"),
                ("Chunk Rebuilds Per Frame", "6"),
                ("Cloud Quality", "Fancy"),
                ("Outline Visibility", "25%"),
                ("Heat Haze", "50%"),
            ] {
                let Widget::Slider(_, text) = row(label).widget(&c, 3) else {
                    panic!("{label} is not a slider");
                };
                assert_eq!(text, shown, "{label}");
            }
            let mut c = c;
            row("Entity Render Distance").set_slider(&mut c, 1.0, 3);
            assert_eq!(
                row("Entity Render Distance").widget(&c, 3),
                Widget::Slider(1.0, "300%".into())
            );
            assert_eq!(particle_settings(&c), (4000, ParticleQuality::All));
            row("Max Particles").set_slider(&mut c, 0.0, 3);
            row("Particle Quality").set_slider(&mut c, 0.0, 3);
            assert_eq!(particle_settings(&c), (500, ParticleQuality::None));
            assert_eq!(
                row("Particle Quality").widget(&c, 3),
                Widget::Slider(0.0, "None".into())
            );
        }
        {
            for p in &Page::ALL[..8] {
                assert!(!page_sections(*p).is_empty(), "{p:?}");
            }
            let c = GameConfig::default();
            assert_eq!(Opt::Fov.widget(&c, 3), Widget::Slider(0.4, "70°".into()));
            assert_eq!(Opt::Gamma.widget(&c, 3), Widget::Slider(0.5, "100%".into()));
            assert_eq!(brightness_label(0.0), "Moody");
            assert_eq!(brightness_label(0.5), "Default");
            assert_eq!(brightness_label(1.0), "Bright");
            assert_eq!(brightness_label(0.25), "50%");
            assert_eq!(
                Opt::Sensitivity.widget(&c, 3),
                Widget::Slider(0.5, "100%".into())
            );
            assert_eq!(
                Opt::FlightSmoothness.widget(&c, 3),
                Widget::Slider(0.5, "50%".into())
            );
            assert_eq!(
                Opt::Extra("fps_limit", "FPS Limit", ExtraKind::Fps).widget(&c, 3),
                Widget::Slider(step(33, 61), "165".into())
            );
        }
        {
            use bta_assets::FontChoice;
            let rows = page_sections(Page::General);
            let ui = &rows[1].1;
            let (padding, font) = (ui[2], ui[4]);
            let mut config = GameConfig::default();
            assert_eq!(
                padding.widget(&config, 3),
                Widget::Slider(0.02, "2px".into())
            );
            assert_eq!(
                font.widget(&config, 3),
                Widget::Slider(0.0, "Default".into())
            );
            padding.set_slider(&mut config, 0.37, 3);
            font.set_slider(&mut config, 0.5, 3);
            assert_eq!(config.screen_padding(), 37.0);
            assert_eq!(config.font_choice(), FontChoice::Monospace);
            font.set_slider(&mut config, 1.0, 3);
            assert_eq!(config.font_choice(), FontChoice::Unicode);
            font.reset(&mut config);
            padding.reset(&mut config);
            assert_eq!(config.font_choice(), FontChoice::Default);
            assert_eq!(config.screen_padding(), 2.0);
        }
        {
            let audio = page_sections(Page::Audio)[0].1[0];
            let accessibility = page_sections(Page::Accessibility)[0].1[0];
            assert_eq!(audio.label(), "Subtitles");
            assert_eq!(audio, accessibility);
            let mut config = GameConfig::default();
            assert!(!subtitles_enabled(&config));
            audio.toggle(&mut config);
            assert!(subtitles_enabled(&config));
            accessibility.reset(&mut config);
            assert!(!subtitles_enabled(&config));
        }
        {
            let rows = &page_sections(Page::Player)[0].1;
            let labels: Vec<_> = rows.iter().map(|o| o.label()).collect();
            assert_eq!(
                labels,
                [
                    "Left Handed",
                    "Cape",
                    "Hat",
                    "Jacket",
                    "Left Sleeve",
                    "Right Sleeve",
                    "Left Pant Leg",
                    "Right Pant Leg",
                    "Hurt Sound",
                ]
            );
            let mut c = GameConfig::default();
            // GameSettings defaults: only left-handed is off; MASCULINE hurt sound.
            assert_eq!(player_skin(&c), bta_render::PlayerSkin::default());
            assert!(rows.iter().all(|o| !o.changed(&c, 3)));
            assert_eq!(
                rows[8].widget(&c, 3),
                Widget::Slider(0.0, "Masculine".into())
            );
            assert_eq!(player_hurt_sounds(&c).0, "mob.player.masculine.hurt");
            rows[0].toggle(&mut c);
            rows[2].toggle(&mut c);
            rows[7].toggle(&mut c);
            let skin = player_skin(&c);
            assert!(skin.left_handed && !skin.hat && !skin.pant_right && skin.jacket);
            assert!(!skin.bone_visible("hat") && skin.bone_visible("head"));
            rows[8].set_slider(&mut c, 1.0, 3);
            assert_eq!(rows[8].widget(&c, 3), Widget::Slider(1.0, "Neutral".into()));
            assert_eq!(
                player_hurt_sounds(&c),
                ("mob.player.neutral.hurt", "mob.player.neutral.death")
            );
            rows[8].set_slider(&mut c, 0.5, 3);
            assert_eq!(player_hurt_sounds(&c).1, "mob.player.feminine.death");
            for o in rows {
                o.reset(&mut c);
            }
            assert_eq!(player_skin(&c), bta_render::PlayerSkin::default());
        }
        {
            let opt = Opt::Extra("autosave", "Autosave", ExtraKind::Autosave);
            let mut c = GameConfig::default();
            assert_eq!(autosave_seconds(&c), 5);
            assert_eq!(
                opt.widget(&c, 3),
                Widget::Slider(1.0 / 24.0, "5 seconds".into())
            );
            opt.set_slider(&mut c, 1.0, 3);
            assert_eq!(autosave_seconds(&c), 120);
            opt.set_slider(&mut c, 0.0, 3);
            assert_eq!(autosave_seconds(&c), 0);
            assert_eq!(opt.widget(&c, 3), Widget::Slider(0.0, "Off".into()));
            opt.set_slider(&mut c, 0.5, 3);
            assert_eq!(autosave_seconds(&c), 60);
        }
        {
            let mut c = GameConfig::default();
            Opt::Brightness.set_slider(&mut c, 0.0, 3);
            assert_eq!(c.brightness, 0.0);
            assert!(Opt::Brightness.changed(&c, 3));
            Opt::Brightness.reset(&mut c);
            assert_eq!(c.brightness, 0.5);
            Opt::GuiScale.set_slider(&mut c, 0.0, 3);
            assert_eq!(c.gui_scale, 0);
            Opt::GuiScale.set_slider(&mut c, 1.0, 3);
            assert_eq!(c.gui_scale, 1);
            Opt::GuiScale.set_slider(&mut c, 1.0 / 3.0, 3);
            assert_eq!(c.gui_scale, 3);
            Opt::ViewBobbing.toggle(&mut c);
            assert!(!c.view_bobbing && Opt::ViewBobbing.changed(&c, 3));
            Opt::Key("guidebook").reset(&mut c);
            assert_eq!(c.key_for("guidebook"), "KeyR");
            Opt::Fov.set_slider(&mut c, 1.0, 3);
            assert_eq!(c.fov, 130.0);
            assert_eq!(
                Opt::Fov.widget(&c, 3),
                Widget::Slider(1.0, "Quake Pro".into())
            );
            Opt::Fov.set_slider(&mut c, 0.0, 3);
            assert_eq!(c.fov, 30.0);
            Opt::Fov.set_slider(&mut c, 0.406, 3);
            assert_eq!(c.fov, 70.0);
        }
    }
}
