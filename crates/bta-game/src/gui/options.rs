//! BTA 8.0.1 `ScreenOptions`: a scrolling page list on the left (nine
//! `OptionsPages` with their item icons), a scrolling pane of collapsible
//! `OptionsCategory` sections on the right, real `SwitchElement` / `SliderElement`
//! widgets (`widgets/switch/*`, `widgets/slider/*`), per-option reset icons, keybind
//! rows with a clear button, a live Search page and the `200x20` Done button.
//!
//! Layout constants come from `ScreenOptions` (`TOP_SPACING = 24`,
//! `BUTTON_SPACING = 4`, `SEPARATOR_WIDTH = 8`, `PADDING = 8`,
//! `PAGE_BUTTON_HEIGHT = 20`) and were checked against the live Java captures
//! (`options_general`, `options_video`, `options_controls`).

use super::{Action, GuiContext, GuiState, Rgba, Ui, WHITE, draw_item_icon, sheets};
use crate::config::{GameConfig, KEYBINDS, key_display};
use bta_world::ItemStack;
use std::collections::BTreeSet;

const TOP: f32 = 24.0;
const SPACING: f32 = 4.0;
const SEPARATOR: f32 = 8.0;
const PAD: f32 = 8.0;
const PAGE_H: f32 = 20.0;
const ROW: f32 = 24.0;
const HEADER: f32 = 18.0;
const SCROLLBAR_W: f32 = 6.0;
/// Inactive page labels and section headers.
const DIM: Rgba = [0x80, 0x80, 0x80, 255];
/// The hairline between a label and its widget.
const HAIRLINE: Rgba = [128, 128, 128, 90];
/// The extra darkening of the title/bottom bands and the column separator.
const BAND: Rgba = [0, 0, 0, 0x60];

/// `ScreenOptions.init` geometry for a `w`-wide scaled screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OptionsLayout {
    /// Sidebar width `S = int(W * 0.25)`.
    pub(crate) sidebar: f32,
    /// Sidebar page rows: `x = 4`, width `S - 8`.
    pub(crate) page_x: f32,
    pub(crate) page_w: f32,
    /// Sidebar scrollbar `x = S - 6`.
    pub(crate) page_scrollbar_x: f32,
    /// Top-level content rows: `x = S + 16`, width `W - S - 32`.
    pub(crate) row_x: f32,
    pub(crate) row_w: f32,
    /// Option rows inside a category: indented 16, same right edge.
    pub(crate) child_x: f32,
    pub(crate) child_w: f32,
    /// Main control (`100x20`) right-aligned in the child row.
    pub(crate) control_x: f32,
    /// Reset button (`20x20`) directly left of the control, no gap.
    pub(crate) reset_x: f32,
    /// Content scrollbar `x = W - 6`, width 6.
    pub(crate) scrollbar_x: f32,
}

/// Main option control size.
pub(crate) const CONTROL_W: f32 = 100.0;
/// `KeyBindingComponent`: binding button and clear button widths (no gap).
pub(crate) const KEY_W: f32 = 88.0;
pub(crate) const KEY_CLEAR_W: f32 = 12.0;

impl OptionsLayout {
    pub(crate) fn new(w: f32) -> Self {
        let sidebar = (w * 0.25).floor();
        let row_x = sidebar + 16.0;
        let row_w = w - sidebar - 32.0;
        let control_x = row_x + row_w - CONTROL_W;
        Self {
            sidebar,
            page_x: 4.0,
            page_w: sidebar - 8.0,
            page_scrollbar_x: sidebar - SCROLLBAR_W,
            row_x,
            row_w,
            child_x: row_x + 16.0,
            child_w: row_w - 16.0,
            control_x,
            reset_x: control_x - 20.0,
            scrollbar_x: w - SCROLLBAR_W,
        }
    }
}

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
}

impl Page {
    pub(crate) const ALL: [Page; 9] = [
        Page::General,
        Page::Player,
        Page::Audio,
        Page::Video,
        Page::Controls,
        Page::Accessibility,
        Page::AssetPacks,
        Page::LanguagePacks,
        Page::Search,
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
        }
    }
}

/// Persistent Options screen state.
#[derive(Clone, Debug, Default)]
pub(crate) struct OptionsState {
    pub(crate) page: Page,
    /// Pane scroll in logical pixels.
    pub(crate) scroll: f32,
    pub(crate) page_scroll: f32,
    /// Collapsed `OptionsCategory` sections (`page/section`).
    pub(crate) collapsed: BTreeSet<String>,
    pub(crate) search: String,
    pub(crate) search_focus: bool,
    /// Keybind waiting for a key.
    pub(crate) rebinding: Option<&'static str>,
    /// Slider being dragged (`id` of the option).
    dirty: Option<bool>,
}

/// What a row shows on the right.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Widget {
    Switch(bool),
    /// Normalized position and the centered label.
    Slider(f32, String),
    /// A plain stone button (opens something).
    Button(String),
    /// A keybind (`KEYBINDS` action).
    Key(&'static str),
    /// Read-only information line.
    Info(String),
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
    ImmersiveMode,
    Overlay(usize),
    ItemClumping,
    OpenWorlds,
    OpenScreenshots,
    MasterVolume,
    Music,
    Sound,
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
    ProfileName,
    AssetInfo,
    Prepare,
    Language,
    Key(&'static str),
    /// Stored-only BTA option: `(config.extra key, label, kind)`.
    Extra(&'static str, &'static str, ExtraKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtraKind {
    /// Switch with its default.
    Switch(bool),
    /// Percentage slider with its default (0..=1, shown as `int(100 v)%`).
    Percent(u8),
    /// FPS limit 10..=300 (default 165).
    Fps,
    /// Render scale (default 1x).
    RenderScale,
    /// Autosave interval in minutes (default 5).
    Autosave,
    /// Cloud height (default 128).
    CloudHeight,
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
                std::iter::once(GuiScale)
                    .chain(std::iter::once(ImmersiveMode))
                    .chain((0..6).map(Overlay))
                    .chain([Extra("show_fps", "FPS Overlay", E::Switch(false))])
                    .collect(),
            ),
            (
                "Miscellaneous",
                vec![
                    ItemClumping,
                    Extra("autosave", "Autosave Interval", E::Autosave),
                    OpenWorlds,
                    OpenScreenshots,
                ],
            ),
        ],
        Page::Player => vec![(
            "Player",
            vec![
                ProfileName,
                Extra("show_cape", "Show Cape", E::Switch(true)),
                Extra("left_handed", "Left Handed", E::Switch(false)),
            ],
        )],
        Page::Audio => vec![(
            "Audio",
            vec![
                MasterVolume,
                Music,
                Sound,
                Extra("vol_world", "World Volume", E::Percent(100)),
                Extra("vol_weather", "Weather Volume", E::Percent(100)),
                Extra("vol_entities", "Entities Volume", E::Percent(100)),
                Extra("vol_gui", "GUI Volume", E::Percent(100)),
                Extra("music_toast", "Music Toast", E::Switch(true)),
            ],
        )],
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
                    Extra("connected_glass", "Connected Glass", E::Switch(true)),
                    Extra("fog", "Enable Fog", E::Switch(true)),
                    Extra("biome_water", "Biome Water", E::Switch(true)),
                    Extra("clouds", "Clouds", E::Switch(true)),
                    Extra("cloud_height", "Cloud Height", E::CloudHeight),
                    Extra("leaf_shadow", "Leaf Shadowing", E::Switch(true)),
                    Vignette,
                ],
            ),
            (
                "Performance",
                vec![RenderDistance, GreedyMeshing, GpuCulling],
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
            ("Movement", vec![ToggleSneaking]),
            (
                "Keyboard",
                KEYBINDS.iter().map(|(a, _, _)| Key(a)).collect(),
            ),
        ],
        Page::Accessibility => vec![(
            "Accessibility",
            vec![
                Colorblind,
                Extra("camera_shake", "Hurt Camera Shake", E::Switch(true)),
                Extra("text_shadow", "Text Shadows", E::Switch(true)),
            ],
        )],
        Page::AssetPacks => vec![("Textures", vec![AssetInfo, Prepare])],
        Page::LanguagePacks => vec![("Language Packs", vec![Language])],
        Page::Search => vec![],
    }
}

fn on_off(b: bool) -> &'static str {
    if b { "ON" } else { "OFF" }
}

fn extra(c: &GameConfig, key: &str, default: f32) -> f32 {
    c.extra.get(key).copied().unwrap_or(default)
}

fn extra_default(k: ExtraKind) -> f32 {
    match k {
        ExtraKind::Switch(b) => f32::from(u8::from(b)),
        ExtraKind::Percent(p) => f32::from(p) / 100.0,
        ExtraKind::Fps => 155.0 / 290.0,
        ExtraKind::RenderScale => 2.0 / 3.0,
        ExtraKind::Autosave => 4.0 / 14.0,
        ExtraKind::CloudHeight => 0.5,
    }
}

/// Slider position of `v` among `n` evenly spaced steps.
fn step(v: u32, n: u32) -> f32 {
    v as f32 / (n.max(2) - 1) as f32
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
            Opt::GuiScale => "GUI Scale".into(),
            Opt::ImmersiveMode => "Immersive Mode".into(),
            Opt::Overlay(i) => OVERLAY_LABELS[i].into(),
            Opt::ItemClumping => "Item Clumping".into(),
            Opt::OpenWorlds => "Worlds Folder".into(),
            Opt::OpenScreenshots => "Screenshots Folder".into(),
            Opt::MasterVolume => "Master Volume".into(),
            Opt::Music => "Music".into(),
            Opt::Sound => "Sound".into(),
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
            Opt::ProfileName => "Username".into(),
            Opt::AssetInfo => "Better than Adventure! 8.0.1".into(),
            Opt::Prepare => "Prepared Cache".into(),
            Opt::Language => "English (US)".into(),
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
            Opt::Fov => Widget::Slider((c.fov - 30.0) / 100.0, format!("{:.0}°", c.fov)),
            Opt::Difficulty => Widget::Slider(
                step(u32::from(c.difficulty), 4),
                ["Peaceful", "Easy", "Normal", "Hard"][usize::from(c.difficulty.min(3))].into(),
            ),
            Opt::PlacementMode => Widget::Slider(
                step(u32::from(c.placement_mode), 4),
                ["Default", "Auto", "Horizontal", "Vertical"][usize::from(c.placement_mode.min(3))]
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
            Opt::Sound => Widget::Slider(c.sfx_volume, pct(c.sfx_volume)),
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
                let (lo, hi) = (2.0, 24.0);
                Widget::Slider(
                    (c.render_distance as f32 - lo) / (hi - lo),
                    format!("{} chunks", c.render_distance),
                )
            }
            Opt::GreedyMeshing => Widget::Switch(c.greedy_meshing),
            Opt::GpuCulling => Widget::Switch(c.gpu_culling),
            Opt::Sensitivity => {
                let v = sensitivity_pos(c);
                Widget::Slider(v, format!("{}%", (200.0 * v) as i32))
            }
            Opt::InvertMouse => Widget::Switch(c.invert_mouse),
            Opt::FlightSmoothness => Widget::Slider(c.flight_smoothness, pct(c.flight_smoothness)),
            Opt::ToggleSneaking => Widget::Switch(c.toggle_sneaking),
            Opt::ProfileName => Widget::Info(c.profile_name.clone()),
            Opt::AssetInfo => Widget::Info("Default".into()),
            Opt::Prepare => Widget::Button("Re-prepare".into()),
            Opt::Language => Widget::Info("Selected".into()),
            Opt::Key(a) => Widget::Key(a),
            Opt::Extra(key, _, kind) => {
                let v = extra(c, key, extra_default(kind));
                match kind {
                    ExtraKind::Switch(_) => Widget::Switch(v > 0.5),
                    ExtraKind::Percent(_) => Widget::Slider(v, pct(v)),
                    ExtraKind::Fps => {
                        let fps = 10 + (v * 290.0).round() as i32;
                        let label = if fps >= 300 {
                            "Unlimited".to_string()
                        } else {
                            fps.to_string()
                        };
                        Widget::Slider(v, label)
                    }
                    ExtraKind::RenderScale => {
                        let s = [0.25, 0.5, 1.0, 1.5][from_step(v, 4) as usize];
                        Widget::Slider(v, format!("{s}x"))
                    }
                    ExtraKind::Autosave => {
                        let m = 1 + from_step(v, 15);
                        Widget::Slider(v, format!("{m} min"))
                    }
                    ExtraKind::CloudHeight => {
                        Widget::Slider(v, format!("{}", 64 + (v * 128.0).round() as i32))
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
            Opt::Fov => c.fov = (30.0 + v * 100.0).round().clamp(30.0, 130.0),
            Opt::Difficulty => c.difficulty = from_step(v, 4) as u8,
            Opt::PlacementMode => c.placement_mode = from_step(v, 4) as u8,
            Opt::GuiScale => {
                let n = gui_max.max(1);
                let idx = from_step(v, n + 1);
                c.gui_scale = if idx == 0 { 0 } else { n + 1 - idx };
            }
            Opt::ImmersiveMode => c.immersive_mode = from_step(v, 3) as u8,
            Opt::MasterVolume => c.master_volume = (v * 100.0).round() / 100.0,
            Opt::Music => c.music_volume = (v * 100.0).round() / 100.0,
            Opt::Sound => c.sfx_volume = (v * 100.0).round() / 100.0,
            Opt::Gamma => c.gamma = (v * 200.0).round() / 200.0,
            Opt::Colorblind => c.colorblind = from_step(v, 5) as u8,
            Opt::LightmapStyle => c.colorized_lightmap = v >= 0.5,
            Opt::Brightness => c.brightness = (v * 200.0).round() / 200.0,
            Opt::RenderDistance => c.render_distance = (2.0 + v * 22.0).round() as u32,
            Opt::Sensitivity => c.mouse_sensitivity = (v * 0.3).max(0.005),
            Opt::FlightSmoothness => c.flight_smoothness = (v * 100.0).round() / 100.0,
            Opt::Extra(key, _, _) => {
                c.extra.insert(key.into(), v);
            }
            _ => {}
        }
    }

    /// Flip a switch.
    pub(crate) fn toggle(self, c: &mut GameConfig) {
        match self {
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
            Opt::Key(a) => c.key_for(a) != d.key_for(a),
            Opt::ProfileName | Opt::AssetInfo | Opt::Prepare | Opt::Language => false,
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
            Opt::ImmersiveMode => c.immersive_mode = d.immersive_mode,
            Opt::Overlay(i) => c.overlays[i] = d.overlays[i],
            Opt::ItemClumping => c.item_clumping = d.item_clumping,
            Opt::MasterVolume => c.master_volume = d.master_volume,
            Opt::Music => c.music_volume = d.music_volume,
            Opt::Sound => c.sfx_volume = d.sfx_volume,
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
    (c.mouse_sensitivity / 0.3).clamp(0.0, 1.0)
}

/// What a click in the pane asks for besides config edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    OpenWorlds,
    OpenScreenshots,
    Prepare,
}

/// One laid-out pane row.
enum Row {
    Header(String, String),
    Opt(Opt),
    Note(String),
}

/// Rows of a page, honoring collapsed sections and the search query.
fn rows(st: &OptionsState) -> Vec<Row> {
    let mut out = vec![];
    let pages: Vec<Page> = if st.page == Page::Search {
        Page::ALL[..8].to_vec()
    } else {
        vec![st.page]
    };
    let q = st.search.trim().to_lowercase();
    for page in pages {
        for (section, opts) in page_sections(page) {
            let opts: Vec<Opt> = if st.page == Page::Search {
                if q.is_empty() {
                    continue;
                }
                opts.into_iter()
                    .filter(|o| o.label().to_lowercase().contains(&q))
                    .collect()
            } else {
                opts
            };
            if opts.is_empty() {
                continue;
            }
            let title = if st.page == Page::Search {
                format!("{} - {section}", page.title())
            } else {
                section.to_string()
            };
            let key = format!("{}/{section}", page.title());
            let collapsed = st.collapsed.contains(&key);
            out.push(Row::Header(title, key));
            if !collapsed {
                out.extend(opts.into_iter().map(Row::Opt));
            }
        }
    }
    if st.page == Page::Search && out.is_empty() {
        out.push(Row::Note(if q.is_empty() {
            "Type to search all options".into()
        } else {
            "No matching options".into()
        }));
    }
    out
}

fn row_height(r: &Row) -> f32 {
    match r {
        Row::Header(..) => HEADER,
        Row::Opt(_) | Row::Note(_) => ROW,
    }
}

/// Item id for the first namespace in `names` that exists.
fn icon_item(ctx: &GuiContext<'_>, names: &[&str]) -> Option<u16> {
    let reg = &ctx.assets.registry;
    names.iter().find_map(|ns| {
        reg.items
            .iter()
            .find(|i| i.namespace_id == *ns)
            .map(|i| i.id)
            .or_else(|| {
                reg.blocks
                    .iter()
                    .find(|b| b.namespace_id == *ns)
                    .map(|b| bta_world::inventory::block_item(reg, b.id))
            })
    })
}

impl Ui<'_> {
    /// Draw a horizontally split sheet sprite: the left half and the right half of
    /// a `sw`-wide source (vanilla button rendering), clipped to `clip_y`.
    pub(crate) fn sheet_split(&mut self, name: &str, sw: f32, dst: [f32; 4], clip: [f32; 2]) {
        let [x, y, w, h] = dst;
        let half = (w / 2.0).floor();
        self.sheet_clipped(name, [0.0, 0.0, half, h], [x, y, half, h], clip);
        self.sheet_clipped(
            name,
            [sw - (w - half), 0.0, w - half, h],
            [x + half, y, w - half, h],
            clip,
        );
    }

    /// [`Ui::sheet_tinted`] cropped to the logical rows `clip = [top, bottom]`.
    pub(crate) fn sheet_clipped(
        &mut self,
        name: &str,
        src: [f32; 4],
        dst: [f32; 4],
        clip: [f32; 2],
    ) {
        let top = dst[1].max(clip[0]);
        let bottom = (dst[1] + dst[3]).min(clip[1]);
        if bottom <= top || dst[3] <= 0.0 {
            return;
        }
        let k = src[3] / dst[3];
        let s = [
            src[0],
            src[1] + (top - dst[1]) * k,
            src[2],
            (bottom - top) * k,
        ];
        self.sheet_tinted(name, s, [dst[0], top, dst[2], bottom - top], WHITE);
    }

    /// `fill` cropped to `clip` rows.
    pub(crate) fn fill_clipped(&mut self, r: [f32; 4], c: Rgba, clip: [f32; 2]) {
        let top = r[1].max(clip[0]);
        let bottom = (r[1] + r[3]).min(clip[1]);
        if bottom > top {
            self.fill([r[0], top, r[2], bottom - top], c);
        }
    }

    /// The `ScreenOptions`-style frame over the world (or dirt): title band, bottom
    /// band and the column separator.
    pub(crate) fn options_frame(&mut self, in_world: bool, separator_x: Option<f32>) {
        let (lw, lh) = (self.lw, self.lh);
        if in_world {
            self.world_scrim();
            self.fill([0.0, 0.0, lw, TOP], BAND);
            self.fill([0.0, lh - 28.0, lw, 28.0], BAND);
            if let Some(x) = separator_x {
                self.fill([x, TOP, SEPARATOR, lh - 28.0 - TOP], BAND);
            }
        } else {
            self.dirt_background();
            self.dirt([0.0, TOP, lw, lh - 28.0 - TOP], [32, 32, 32, 255]);
        }
    }

    /// BTA `SwitchElement`: background plus a `2w/3` handle on the left (OFF) or
    /// right (ON) with the state centered on the handle. Returns true on click.
    pub(crate) fn switch(&mut self, r: [f32; 4], on: bool, clip: [f32; 2]) -> bool {
        let [x, y, w, h] = r;
        let hover = self.hovered(r) && self.mouse[1] >= clip[0] && self.mouse[1] < clip[1];
        self.sheet_split("switch_bg", 200.0, r, clip);
        let hw = (2.0 * w / 3.0).floor();
        let hx = if on { x + (w / 3.0).floor() + 1.0 } else { x };
        let handle = if hover { "switch_hl" } else { "switch" };
        self.sheet_split(handle, 200.0, [hx, y, hw, h], clip);
        if y + (h - 8.0) / 2.0 + 8.0 <= clip[1] && y >= clip[0] - 6.0 {
            let c = if hover {
                super::BUTTON_HOVER
            } else {
                super::BUTTON_TEXT
            };
            self.centered(hx + hw / 2.0, y + (h - 8.0) / 2.0, on_off(on), c);
        }
        let hit = hover && self.input.pressed && !self.consumed;
        if hit {
            self.consumed = true;
            self.clicks += 1;
        }
        hit
    }

    /// BTA `SliderElement`: background, `8x20` handle over `w - 8`, centered label.
    /// Returns the dragged position.
    pub(crate) fn bta_slider(
        &mut self,
        r: [f32; 4],
        label: &str,
        value: f32,
        clip: [f32; 2],
    ) -> Option<f32> {
        let [x, y, w, h] = r;
        let id = self.next_widget_id();
        let inside = self.hovered(r) && self.mouse[1] >= clip[0] && self.mouse[1] < clip[1];
        if self.input.pressed && !self.consumed && inside {
            self.set_drag(id);
            self.consumed = true;
        }
        let active = self.is_dragging(id);
        let mut v = value.clamp(0.0, 1.0);
        if active {
            v = ((self.mouse[0] - x - 4.0) / (w - 8.0)).clamp(0.0, 1.0);
        }
        let hover = active || inside;
        self.sheet_split("slider_bg", 200.0, r, clip);
        let hx = (x + v * (w - 8.0)).floor();
        let handle = if hover { "slider_hl" } else { "slider" };
        self.sheet_clipped(handle, [0.0, 0.0, 8.0, 20.0], [hx, y, 8.0, h], clip);
        if y + (h - 8.0) / 2.0 + 8.0 <= clip[1] && y >= clip[0] - 6.0 {
            let c = if hover {
                super::BUTTON_HOVER
            } else {
                super::BUTTON_TEXT
            };
            let t = self.ellipsize(label, w - 4.0);
            self.centered(x + w / 2.0, y + (h - 8.0) / 2.0, &t, c);
        }
        active.then_some(v)
    }
}

impl GuiState {
    /// Open the options screen at `page`.
    pub(crate) fn open_options(&mut self, page: Page) {
        self.options.page = page;
        self.options.scroll = 0.0;
        self.push(super::Screen::Options);
    }

    /// `ScreenOptions`.
    pub(super) fn options_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &mut GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let (lw, lh) = (ui.lw, ui.lh);
        let in_world = ctx.sim.is_some();
        let geo = OptionsLayout::new(lw);
        let pane_x = geo.sidebar + SEPARATOR;
        ui.options_frame(in_world, Some(geo.sidebar));
        let cx = (lw / 2.0).floor();
        ui.centered(cx, 5.0, "Options", WHITE);
        let gui_max = super::max_gui_scale(ui.w, ui.h);
        let bottom = lh - 28.0;
        let clip = [TOP, bottom];

        // Key capture for a pending rebind.
        if let Some(action) = self.options.rebinding
            && let Some(key) = ui.input.key.clone()
        {
            if key != "Escape" {
                ctx.config.keybinds.insert(action.to_string(), key);
                out.push(Action::ConfigChanged { rebuild: false });
            }
            self.options.rebinding = None;
        }

        // ---- page list
        let page_area = [0.0, TOP, geo.sidebar, bottom - TOP];
        let pages_h = Page::ALL.len() as f32 * PAGE_H + SPACING * 2.0;
        let page_max = (pages_h - (bottom - TOP)).max(0.0);
        if ui.hovered(page_area) && ui.input.scroll != 0.0 {
            self.options.page_scroll =
                (self.options.page_scroll - ui.input.scroll * 10.0).clamp(0.0, page_max);
        }
        if page_max > 0.0 {
            let track = [geo.page_scrollbar_x, TOP, SCROLLBAR_W, bottom - TOP];
            ui.fill(track, [0, 0, 0, 255]);
            let th = ((track[3] / pages_h) * track[3]).clamp(32.0, track[3]);
            let ty = TOP + (track[3] - th) * self.options.page_scroll / page_max;
            ui.fill([track[0], ty, SCROLLBAR_W, th], [128, 128, 128, 255]);
            ui.fill(
                [track[0], ty, SCROLLBAR_W - 1.0, th - 1.0],
                [192, 192, 192, 255],
            );
        }
        for (i, page) in Page::ALL.iter().enumerate() {
            let y = TOP + SPACING + PAGE_H * i as f32 - self.options.page_scroll;
            if y + PAGE_H <= TOP || y >= bottom {
                continue;
            }
            let r = [geo.page_x, y, geo.page_w, PAGE_H];
            let selected = *page == self.options.page;
            let hover = ui.hovered(r) && ui.mouse[1] < bottom;
            if let Some(id) = icon_item(ctx, page.icon()) {
                draw_item_icon(ui, ctx, ItemStack::new(id, 1), r[0], y + 1.0, 16.0);
            }
            let c = if selected {
                WHITE
            } else if hover {
                super::BUTTON_HOVER
            } else {
                DIM
            };
            ui.text(r[0] + 19.0, y + 6.0, page.title(), c);
            if hover && ui.input.pressed && !ui.consumed {
                ui.consumed = true;
                ui.clicks += 1;
                if !selected {
                    self.options.page = *page;
                    self.options.scroll = 0.0;
                    self.options.search_focus = *page == Page::Search;
                }
            }
        }

        // ---- option pane
        let pane_r = geo.scrollbar_x;
        let mut y0 = TOP + PAD;
        if self.options.page == Page::Search {
            let field = [
                pane_x + PAD,
                TOP + PAD,
                pane_r - pane_x - 2.0 * PAD - 24.0,
                20.0,
            ];
            if ui.input.pressed && ui.hovered(field) {
                self.options.search_focus = true;
                ui.consumed = true;
            }
            let focus = self.options.search_focus;
            if ui.text_field(field, &mut self.options.search, focus, 32) {
                self.options.scroll = 0.0;
            }
            if self.options.search.is_empty() && !focus {
                ui.text(field[0] + 4.0, field[1] + 6.0, "Search...", DIM);
            }
            let clear = [field[0] + field[2] + 4.0, field[1], 20.0, 20.0];
            if ui.button(clear, "X", !self.options.search.is_empty()) {
                self.options.search.clear();
            }
            y0 += 28.0;
        }
        let rows = rows(&self.options);
        let content: f32 = rows.iter().map(row_height).sum::<f32>() + PAD;
        let view = bottom - y0;
        let max_scroll = (content - view).max(0.0);
        let pane = [pane_x, TOP, pane_r - pane_x, bottom - TOP];
        if ui.hovered(pane) && ui.input.scroll != 0.0 {
            self.options.scroll =
                (self.options.scroll - ui.input.scroll * 24.0).clamp(0.0, max_scroll);
        }
        self.options.scroll = self.options.scroll.clamp(0.0, max_scroll);
        let ww = CONTROL_W;
        let wx = geo.control_x;
        let label_x = geo.child_x;
        let clip = [clip[0].max(y0 - PAD), clip[1]];
        let mut y = y0 - self.options.scroll;
        let mut toggle_section = None;
        let mut committed: Option<bool> = None;
        let mut request = None;
        for row in &rows {
            let h = row_height(row);
            let visible = y + h > clip[0] && y < clip[1];
            match row {
                Row::Header(title, key) if visible => {
                    let collapsed = self.options.collapsed.contains(key);
                    let mark = if collapsed { "\u{25b7}" } else { "\u{25bd}" };
                    let t = format!("{mark} {title}");
                    let r = [pane_x + PAD, y, ui.width(&t) + 4.0, 12.0];
                    let hover = ui.hovered(r);
                    if y + 4.0 >= clip[0] && y + 12.0 <= clip[1] {
                        let c = if hover { super::BUTTON_HOVER } else { DIM };
                        ui.text(pane_x + PAD, y + 4.0, &t, c);
                    }
                    if hover && ui.input.pressed && !ui.consumed && ui.mouse[1] >= clip[0] {
                        ui.consumed = true;
                        ui.clicks += 1;
                        toggle_section = Some(key.clone());
                    }
                }
                Row::Note(t) if visible => ui.text(label_x, y + 6.0, t, DIM),
                Row::Opt(opt) if visible => {
                    let wy = y;
                    let label = opt.label();
                    if wy + 6.0 >= clip[0] && wy + 14.0 <= clip[1] {
                        let l = ui.ellipsize(&label, wx - label_x - 40.0);
                        ui.text(label_x, wy + 6.0, &l, WHITE);
                    }
                    let changed = opt.changed(ctx.config, gui_max);
                    let reset_x = geo.reset_x;
                    let line_from = label_x + ui.width(&label).min(wx - label_x - 40.0) + 9.0;
                    let line_to = if changed { reset_x - 8.0 } else { wx - 8.0 };
                    if line_to > line_from {
                        ui.fill_clipped(
                            [line_from, wy + 10.0, line_to - line_from, 1.0],
                            HAIRLINE,
                            clip,
                        );
                    }
                    if changed {
                        let r = [reset_x, wy, 20.0, 20.0];
                        let hover = ui.hovered(r);
                        let tex = if hover {
                            "gui/sprites/misc/icon_reset_highlighted.png"
                        } else {
                            "gui/sprites/misc/icon_reset.png"
                        };
                        if wy >= clip[0]
                            && wy + 20.0 <= clip[1] + 2.0
                            && let Some(s) = sheets::pixel_sprite(ctx.assets, tex)
                        {
                            ui.pixel_sprite(&s, reset_x, wy, 1.0);
                        }
                        if hover && ui.input.pressed && !ui.consumed {
                            ui.consumed = true;
                            ui.clicks += 1;
                            opt.reset(ctx.config);
                            committed = Some(committed.unwrap_or(false) | opt.rebuild());
                        }
                    }
                    let mut wr = [wx, wy, ww, 20.0];
                    if *opt == Opt::Difficulty {
                        // Difficulty lock button beside a narrower slider.
                        wr[2] = ww - 24.0;
                        let lock = [wx + ww - 20.0, wy, 20.0, 20.0];
                        ui.sheet_split("button", 200.0, lock, clip);
                        if let Some(s) = sheets::pixel_sprite(
                            ctx.assets,
                            "gui/sprites/widgets/button/button_locked.png",
                        ) && wy >= clip[0]
                            && wy + 20.0 <= clip[1] + 2.0
                        {
                            ui.pixel_sprite(&s, lock[0], lock[1], 1.0);
                        }
                    }
                    match opt.widget(ctx.config, gui_max) {
                        Widget::Switch(on) => {
                            if ui.switch(wr, on, clip) {
                                opt.toggle(ctx.config);
                                committed = Some(committed.unwrap_or(false) | opt.rebuild());
                            }
                        }
                        Widget::Slider(v, label) => {
                            if let Some(nv) = ui.bta_slider(wr, &label, v, clip) {
                                let before = ctx.config.clone();
                                opt.set_slider(ctx.config, nv, gui_max);
                                if *ctx.config != before {
                                    let d = self.options.dirty.get_or_insert(false);
                                    *d |= opt.rebuild();
                                }
                            }
                        }
                        Widget::Button(label) => {
                            if wy >= clip[0] && wy + 20.0 <= clip[1] && ui.button(wr, &label, true)
                            {
                                request = Some(match opt {
                                    Opt::OpenWorlds => Request::OpenWorlds,
                                    Opt::OpenScreenshots => Request::OpenScreenshots,
                                    _ => Request::Prepare,
                                });
                            }
                        }
                        Widget::Info(t) => {
                            if wy + 14.0 <= clip[1] {
                                let t = ui.ellipsize(&t, ww);
                                let tw = ui.width(&t);
                                ui.text(wx + ww - tw, wy + 6.0, &t, DIM);
                            }
                        }
                        Widget::Key(action) => {
                            let key = ctx.config.key_for(action).to_string();
                            let clash = !key.is_empty()
                                && KEYBINDS
                                    .iter()
                                    .any(|(a, _, _)| *a != action && ctx.config.key_for(a) == key);
                            let shown = if self.options.rebinding == Some(action) {
                                "> ??? <".to_string()
                            } else if clash {
                                format!("\u{a7}c{}", key_display(&key))
                            } else {
                                key_display(&key)
                            };
                            let kr = [wx, wy, KEY_W, 20.0];
                            if wy >= clip[0] && wy + 20.0 <= clip[1] {
                                if ui.button(kr, &shown, true) {
                                    self.options.rebinding = Some(action);
                                }
                                let cr = [wx + KEY_W, wy, KEY_CLEAR_W, 20.0];
                                let tex = if ui.hovered(cr) {
                                    "gui/sprites/screen/options/clear_highlighted.png"
                                } else {
                                    "gui/sprites/screen/options/clear.png"
                                };
                                if let Some(s) = sheets::pixel_sprite(ctx.assets, tex) {
                                    ui.pixel_sprite(&s, cr[0], cr[1], 1.0);
                                }
                                if ui.hovered(cr) && ui.input.pressed && !ui.consumed {
                                    ui.consumed = true;
                                    ui.clicks += 1;
                                    ctx.config
                                        .keybinds
                                        .insert(action.to_string(), String::new());
                                    committed = Some(committed.unwrap_or(false));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            y += h;
        }
        if let Some(key) = toggle_section
            && !self.options.collapsed.remove(&key)
        {
            self.options.collapsed.insert(key);
        }
        // Scrollbar: black track, `#C0C0C0` thumb with a `#808080` edge.
        let track = [pane_r, TOP, SCROLLBAR_W, bottom - TOP];
        ui.fill(track, [0, 0, 0, 255]);
        let th = if content > view {
            ((view / content) * track[3]).clamp(32.0, track[3])
        } else {
            track[3]
        };
        let ty = if max_scroll > 0.0 {
            TOP + (track[3] - th) * self.options.scroll / max_scroll
        } else {
            TOP
        };
        ui.fill([pane_r, ty, SCROLLBAR_W, th], [128, 128, 128, 255]);
        ui.fill(
            [pane_r, ty, SCROLLBAR_W - 1.0, th - 1.0],
            [192, 192, 192, 255],
        );

        if !ui.dragging()
            && let Some(rebuild) = self.options.dirty.take()
        {
            committed = Some(committed.unwrap_or(false) | rebuild);
        }
        if let Some(rebuild) = committed {
            out.push(Action::ConfigChanged { rebuild });
        }
        match request {
            Some(Request::OpenWorlds) => out.push(Action::OpenFolder(
                crate::config::WorldManager::default_root(),
            )),
            Some(Request::OpenScreenshots) => {
                out.push(Action::OpenFolder(crate::live::screenshot_dir()))
            }
            Some(Request::Prepare) => out.push(Action::Prepare),
            None => {}
        }
        if ui.button([cx - 100.0, lh - 24.0, 200.0, 20.0], "Done", true) {
            self.options.rebinding = None;
            self.options.search_focus = false;
            self.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_rows_and_labels_match_java() {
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
            Widget::Slider(155.0 / 290.0, "165".into())
        );
    }

    #[test]
    fn sliders_switches_and_reset_round_trip() {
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
        assert_eq!(Opt::Fov.widget(&c, 3), Widget::Slider(1.0, "130°".into()));
        Opt::Fov.set_slider(&mut c, 0.0, 3);
        assert_eq!(c.fov, 30.0);
    }

    #[test]
    fn options_geometry_matches_screen_options() {
        // 1280x720 at GUI scale 3: W = 426.
        let g = OptionsLayout::new(426.0);
        assert_eq!(g.sidebar, 106.0);
        assert_eq!((g.page_x, g.page_w, g.page_scrollbar_x), (4.0, 98.0, 100.0));
        assert_eq!((g.row_x, g.row_w), (122.0, 288.0));
        assert_eq!((g.child_x, g.child_w), (138.0, 272.0));
        assert_eq!((g.control_x, g.reset_x), (310.0, 290.0));
        assert_eq!(g.control_x + CONTROL_W, 426.0 - 16.0);
        assert_eq!(g.scrollbar_x, 420.0);
        assert_eq!(KEY_W + KEY_CLEAR_W, CONTROL_W);
        // 1920x1080 at GUI scale 4: W = 480.
        let g = OptionsLayout::new(480.0);
        assert_eq!((g.sidebar, g.row_x, g.control_x), (120.0, 136.0, 364.0));
    }

    #[test]
    fn search_filters_across_pages() {
        let mut st = OptionsState {
            page: Page::Search,
            ..Default::default()
        };
        assert!(matches!(rows(&st).as_slice(), [Row::Note(_)]));
        st.search = "bright".into();
        let r = rows(&st);
        let opts: Vec<Opt> = r
            .iter()
            .filter_map(|r| match r {
                Row::Opt(o) => Some(*o),
                _ => None,
            })
            .collect();
        assert_eq!(opts, vec![Opt::Brightness]);
        st.page = Page::General;
        st.collapsed.insert("General/Gameplay".into());
        assert!(rows(&st).iter().all(|r| !matches!(r, Row::Opt(Opt::Fov))));
    }
}
