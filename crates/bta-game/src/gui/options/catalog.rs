//! Every option `ScreenOptions` shows: the nine `OptionsPages`, their
//! `OptionsCategory` sections, and how each [`Opt`] reads, edits and resets its
//! stored value in [`GameConfig`].

use crate::config::{GameConfig, KEYBINDS};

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

pub(super) fn on_off(b: bool) -> &'static str {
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
}
