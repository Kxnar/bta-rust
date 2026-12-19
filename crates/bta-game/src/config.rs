//! Persistent settings and the native world library.
//!
//! * [`GameConfig`] lives at `$XDG_CONFIG_HOME/bta-rust/config.json`.
//! * [`WorldManager`] owns `$XDG_DATA_HOME/bta-rust/saves/`. Prism worlds are only ever
//!   read; importing copies them into the native saves directory and never overwrites.

use anyhow::{Context, Result, bail, ensure};
use bta_core::level::{DimensionData, LevelData};
use bta_world::{World, WorldType};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) const APP_DIR: &str = "bta-rust";
/// Java GUI_BACKGROUND_COLOR defaults to ARGB 0xC0101010.
pub(crate) const DEFAULT_GUI_BACKGROUND: [u8; 4] = [16, 16, 16, 192];
const CONFIG_FILE: &str = "config.json";

/// `$XDG_CONFIG_HOME/bta-rust` (falls back to `~/.config/bta-rust`).
pub(crate) fn config_dir() -> PathBuf {
    // `dirs` ignores the variable on Windows.
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(dirs::config_dir)
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR)
}

/// `$XDG_DATA_HOME/bta-rust` (falls back to `~/.local/share/bta-rust`).
pub(crate) fn data_dir() -> PathBuf {
    dirs::data_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR)
}

/// User settings. Unknown or missing fields fall back to their defaults so older and
/// newer config files both load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct GameConfig {
    pub(crate) render_distance: u32,
    pub(crate) window_width: u32,
    pub(crate) window_height: u32,
    pub(crate) fov: f32,
    pub(crate) vsync: bool,
    pub(crate) smooth_lighting: bool,
    pub(crate) greedy_meshing: bool,
    pub(crate) gpu_culling: bool,
    pub(crate) colorized_lightmap: bool,
    pub(crate) master_volume: f32,
    pub(crate) mouse_sensitivity: f32,
    pub(crate) force_software_gpu: bool,
    pub(crate) selected_bta_source: Option<PathBuf>,
    /// Offline profile name written to new player records.
    pub(crate) profile_name: String,
    /// Native world directory name last launched from the launcher.
    pub(crate) last_world: Option<String>,
    /// Music category volume (multiplied by `master_volume`).
    pub(crate) music_volume: f32,
    /// Sound-effect category volume (multiplied by `master_volume`).
    pub(crate) sfx_volume: f32,
    /// Java `GameSettings.BRIGHTNESS` (`0.0` Moody, `0.5` Default, `1.0` Bright): the
    /// lightmap curve uses `k = brightness - 0.5`.
    pub(crate) brightness: f32,
    /// Java `GameSettings.GAMMA` (`0.0..=1.0`, default `0.5`, shown as `int(200 * g)%`):
    /// the post pass applies `pow(rgb, 1.5 - gamma)`.
    pub(crate) gamma: f32,
    /// Java `GameSettings.COLORBLINDNESS_FIX`: 0 None, 1 Protanopia, 2 Deuteranopia,
    /// 3 Tritanopia, 4 Grayscale.
    pub(crate) colorblind: u8,
    /// Java `GameSettings.GUI_SCALE`: `0` = Auto (the largest that fits), else `n`x
    /// capped by the maximum (see [`crate::gui::scaled_resolution`]).
    pub(crate) gui_scale: u32,
    pub(crate) gui_background_color: [u8; 4],
    pub(crate) last_creative_inventory_page: usize,
    /// Draw the BTA HUD vignette.
    pub(crate) vignette: bool,
    /// Action name -> winit `KeyCode` debug name (see [`KEYBINDS`]).
    pub(crate) keybinds: BTreeMap<String, String>,
    /// `GameSettings.FLIGHT_SMOOTHNESS` (`0..=1`, default `0.5`).
    pub(crate) flight_smoothness: f32,
    pub(crate) flight_speed: f32,
    /// `GameSettings.PLACEMENT_MODE`: 0 Default, 1 Facing, 2 Side.
    pub(crate) placement_mode: u8,
    /// `GameSettings.AUTO_HIT`: holding attack keeps swinging at entities.
    pub(crate) auto_hit: bool,
    /// `GameSettings.EASY_BRIDGE`.
    pub(crate) easy_bridge: bool,
    /// `GameSettings.EASY_BRIDGE_OUTLINE`.
    pub(crate) easy_bridge_outline: bool,
    /// `GameSettings.VIEW_BOBBING`.
    pub(crate) view_bobbing: bool,
    /// `GameSettings.ITEM_CLUMPING`.
    pub(crate) item_clumping: bool,
    /// `GameSettings.TOGGLE_SNEAKING`.
    pub(crate) toggle_sneaking: bool,
    /// `GameSettings.IMMERSIVE_MODE`: 0 full HUD, 1 hide HUD (keep outline), 2 hide all.
    pub(crate) immersive_mode: u8,
    /// `GameSettings.DIFFICULTY`: 0 Peaceful, 1 Easy, 2 Normal, 3 Hard.
    pub(crate) difficulty: u8,
    /// `GameSettings.INVERT_MOUSE`.
    pub(crate) invert_mouse: bool,
    /// HUD info overlays toggled from the inventory icons: compass/coords, facing,
    /// clock, calendar/season, biome, weather.
    pub(crate) overlays: [bool; 6],
    /// Further BTA options that are stored and shown on the Options screen but have
    /// no renderer hook yet (key -> value; see `gui::options`).
    pub(crate) extra: BTreeMap<String, f32>,
    #[serde(default)]
    pub(crate) selected_controller: String,
    /// `GameSettings.SKIN`: selected asset pack file names in `texturepacks/`,
    /// lowest priority first.
    pub(crate) asset_packs: Vec<String>,
    /// `GameSettings.LANGUAGE`: language pack id (`en_US` is the built-in default).
    pub(crate) language: String,
    pub(crate) tooltip_style: String,
    /// Config schema version.
    #[serde(default = "default_config_version")]
    pub(crate) config_version: u32,
}

/// Current [`GameConfig::config_version`].
pub(crate) const CONFIG_VERSION: u32 = 2;

fn default_config_version() -> u32 {
    CONFIG_VERSION
}

/// Remappable controls: `(action, label, default winit KeyCode name)`, with the
/// BTA 8.0.1 `GameSettings` defaults (`R` guidebook/recipe, `U` usage, `Tab` hotbar
/// row, `Left Ctrl` fly, `P` photo mode, `C` zoom). An empty key is unbound.
pub(crate) const KEYBINDS: &[(&str, &str, &str)] = &[
    ("attack", "Attack", "MouseLeft"),
    ("interact", "Interact", "MouseRight"),
    ("pick_block", "Pick Block", "MouseMiddle"),
    ("forward", "Forward", "KeyW"),
    ("left", "Left", "KeyA"),
    ("back", "Back", "KeyS"),
    ("right", "Right", "KeyD"),
    ("jump", "Jump", "Space"),
    ("sneak", "Sneak", "ShiftLeft"),
    ("fly", "Fly/Noclip", "ControlLeft"),
    ("auto_walk", "Auto Walk", ""),
    ("easy_bridge", "Easy Bridge", ""),
    ("sprint", "Sprint", ""),
    ("inventory", "Inventory", "KeyE"),
    ("drop", "Drop Item", "KeyQ"),
    ("chat", "Chat", "KeyT"),
    ("command", "Command", "Slash"),
    ("guidebook", "Guidebook", "KeyR"),
    ("show_recipe", "Show Recipe In Guidebook", "KeyR"),
    ("show_usage", "Show Usage", "KeyU"),
    ("description", "Show item description", "ControlLeft"),
    ("statistics", "Open Statistics", ""),
    ("toggle_info_overlay", "Toggle Info Overlay", "F4"),
    ("sort_inventory", "Sort Inventory", "MouseMiddle"),
    ("hotbar_switch", "Hotbar Switch", "Tab"),
    ("hotbar_left", "Hotbar Left", "Comma"),
    ("hotbar_right", "Hotbar Right", "Period"),
    ("hotbar_slot_1", "Hotbar Slot 1", "Digit1"),
    ("hotbar_slot_2", "Hotbar Slot 2", "Digit2"),
    ("hotbar_slot_3", "Hotbar Slot 3", "Digit3"),
    ("hotbar_slot_4", "Hotbar Slot 4", "Digit4"),
    ("hotbar_slot_5", "Hotbar Slot 5", "Digit5"),
    ("hotbar_slot_6", "Hotbar Slot 6", "Digit6"),
    ("hotbar_slot_7", "Hotbar Slot 7", "Digit7"),
    ("hotbar_slot_8", "Hotbar Slot 8", "Digit8"),
    ("hotbar_slot_9", "Hotbar Slot 9", "Digit9"),
    ("achievements", "Achievements", ""),
    ("player_list", "Player List", "KeyL"),
    ("gamemode", "Switch gamemode", "KeyN"),
    ("zoom", "Zoom", "KeyC"),
    ("look_left", "Look Left", "ArrowLeft"),
    ("look_right", "Look Right", "ArrowRight"),
    ("look_up", "Look Up", "ArrowUp"),
    ("look_down", "Look Down", "ArrowDown"),
    ("center_view", "Center View", "End"),
    ("cinematic_camera", "Toggle Cinematic Camera", "F8"),
    ("photo_mode", "Photo Mode", "KeyP"),
    ("perspective", "Perspective", "F5"),
    ("hide_hud", "Immersive Mode", "F1"),
    ("screenshot", "Screenshot", "F2"),
    ("debug", "Toggle Debug", "F3"),
    ("release_cursor", "Release Cursor", "F12"),
    ("toggle_frame_limit", "Toggle Frame Limit", ""),
    ("load_chunks_quickly", "Load Chunks Quickly", ""),
    ("collision_boxes", "Show collision boxes", "KeyB"),
    ("chunk_borders", "Show chunk borders", "KeyG"),
    ("clear_chat", "Clear Chat", "KeyC"),
    ("pause_focus", "Pause on lost focus", "KeyP"),
    ("item_debug_info", "Show extra item info", "KeyH"),
    ("debug_texture_atlas", "Toggle Texture Atlas", ""),
    ("debug_texture_layer", "Shift Texture Atlas Layer", ""),
    ("debug_reload_chunks", "Reload Chunks", "KeyA"),
    ("debug_reload_client", "Reload Client Resources", "KeyR"),
    ("debug_lightmap", "Toggle Lightmap Style", "KeyL"),
    ("debug_fullbright", "Toggle Fullbright", "KeyF"),
    ("debug_smooth_lighting", "Toggle Smooth Lighting", "KeyS"),
    ("debug_shortcuts", "Show Debug Shortcuts", "KeyQ"),
    ("fullscreen", "Fullscreen", "F11"),
    ("toggle_fog", "Toggle Fog Distance", ""),
    ("toggle_gamma", "Toggle Gamma", ""),
    ("lock_rotation", "Lock Rotation", "KeyZ"),
    ("show_console", "Show Console", "Backquote"),
    ("hud_select", "Select HUD Component", "MouseLeft"),
    ("hud_context", "Open Component Context Menu", "MouseRight"),
    ("hud_nudge_up", "Nudge Up Selected Component", "ArrowUp"),
    (
        "hud_nudge_down",
        "Nudge Down Selected Component",
        "ArrowDown",
    ),
    (
        "hud_nudge_left",
        "Nudge Left Selected Component",
        "ArrowLeft",
    ),
    (
        "hud_nudge_right",
        "Nudge Right Selected Component",
        "ArrowRight",
    ),
    (
        "hud_nudge_fast",
        "Nudge Selected Component Faster",
        "ShiftLeft",
    ),
    ("hud_reset", "Reset HUD to Default", "KeyR"),
    ("hud_exit", "Exit HUD Editor", "Escape"),
    (
        "hud_onboarding",
        "Show HUD Editor Onboarding Screen",
        "KeyO",
    ),
];

pub(crate) const HOTBAR_BINDINGS: [&str; 9] = [
    "hotbar_slot_1",
    "hotbar_slot_2",
    "hotbar_slot_3",
    "hotbar_slot_4",
    "hotbar_slot_5",
    "hotbar_slot_6",
    "hotbar_slot_7",
    "hotbar_slot_8",
    "hotbar_slot_9",
];

/// Debug actions dispatched only while the Toggle Debug binding is held.
pub(crate) const DEBUG_CHORDS: [&str; 14] = [
    "gamemode",
    "collision_boxes",
    "chunk_borders",
    "clear_chat",
    "pause_focus",
    "item_debug_info",
    "debug_texture_atlas",
    "debug_texture_layer",
    "debug_reload_chunks",
    "debug_reload_client",
    "debug_lightmap",
    "debug_fullbright",
    "debug_smooth_lighting",
    "debug_shortcuts",
];

/// Display name of a winit `KeyCode` debug name (`KeyW` -> `W`, `ShiftLeft` -> `LSHIFT`).
pub(crate) fn key_display(code: &str) -> String {
    if let Some(k) = code.strip_prefix("Key") {
        return k.to_string();
    }
    if let Some(d) = code.strip_prefix("Digit") {
        return d.to_string();
    }
    match code {
        "ShiftLeft" => "LSHIFT".into(),
        "ShiftRight" => "RSHIFT".into(),
        "ControlLeft" => "LCONTROL".into(),
        "ControlRight" => "RCONTROL".into(),
        "AltLeft" => "LMENU".into(),
        "AltRight" => "RMENU".into(),
        "Slash" => "/".into(),
        "Space" => "SPACE".into(),
        "Enter" => "RETURN".into(),
        "Backquote" => "GRAVE".into(),
        "Comma" => ",".into(),
        "Period" => ".".into(),
        "Tab" => "TAB".into(),
        "MouseLeft" => "Mouse 1".into(),
        "MouseRight" => "Mouse 2".into(),
        "MouseMiddle" => "Mouse 3".into(),
        "MouseBack" => "Mouse 4".into(),
        "MouseForward" => "Mouse 5".into(),
        "" => "NONE".into(),
        other => other.to_ascii_uppercase(),
    }
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            render_distance: 12,
            window_width: 854,
            window_height: 480,
            fov: 70.0,
            vsync: false,
            smooth_lighting: true,
            greedy_meshing: true,
            gpu_culling: true,
            colorized_lightmap: false,
            // `GameSettings.MASTER_VOLUME` defaults to 1.0.
            master_volume: 1.0,
            mouse_sensitivity: 0.15,
            force_software_gpu: false,
            selected_bta_source: None,
            profile_name: "Player".into(),
            last_world: None,
            music_volume: 1.0,
            sfx_volume: 1.0,
            brightness: 0.5,
            gamma: 0.5,
            colorblind: 0,
            gui_scale: 0,
            gui_background_color: DEFAULT_GUI_BACKGROUND,
            last_creative_inventory_page: 0,
            vignette: true,
            keybinds: default_keybinds(),
            flight_smoothness: 0.5,
            flight_speed: 0.5,
            placement_mode: 0,
            auto_hit: true,
            easy_bridge: true,
            easy_bridge_outline: true,
            view_bobbing: true,
            item_clumping: true,
            toggle_sneaking: false,
            immersive_mode: 0,
            difficulty: 2,
            invert_mouse: false,
            overlays: [true; 6],
            extra: BTreeMap::new(),
            selected_controller: String::new(),
            asset_packs: Vec::new(),
            language: "en_US".into(),
            tooltip_style: "default".into(),
            config_version: CONFIG_VERSION,
        }
    }
}

pub(crate) const RENDER_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 2..=32;

pub(crate) fn default_keybinds() -> BTreeMap<String, String> {
    KEYBINDS
        .iter()
        .map(|(a, _, k)| (a.to_string(), k.to_string()))
        .collect()
}

impl GameConfig {
    pub(crate) fn window_resolution(&self) -> crate::app::Resolution {
        crate::app::Resolution {
            width: self.window_width.clamp(16, 16384),
            height: self.window_height.clamp(16, 16384),
        }
    }

    /// The position of the Java mouse sensitivity slider for the saved degrees per count.
    pub(crate) fn mouse_sensitivity_position(&self) -> f32 {
        ((self.mouse_sensitivity / 1.2).cbrt() - 0.2) / 0.6
    }

    pub(crate) fn set_mouse_sensitivity_position(&mut self, position: f32) {
        let base = position.clamp(0.0, 1.0) * 0.6 + 0.2;
        self.mouse_sensitivity = (base * base * base * 8.0) * 0.15;
    }

    pub(crate) fn font_choice(&self) -> bta_assets::FontChoice {
        use bta_assets::FontChoice;
        [
            FontChoice::Default,
            FontChoice::Monospace,
            FontChoice::Unicode,
        ][(self.option_value("font", 0.0) * 2.0).round() as usize]
    }

    pub(crate) fn screen_padding(&self) -> f32 {
        (self.option_value("screen_padding", 0.02) * 100.0).trunc()
    }

    pub(crate) fn leaves_quality(&self) -> bta_assets::models::LeavesQuality {
        use bta_assets::models::LeavesQuality::*;
        [Fast, Smart, Fancy][(self.option_value("leaves_quality", 1.) * 2.).round() as usize]
    }
    pub(crate) fn option_value(&self, key: &str, default: f32) -> f32 {
        self.extra
            .get(key)
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(default)
            .clamp(0., 1.)
    }

    pub(crate) fn option_switch(&self, key: &str, default: bool) -> bool {
        self.option_value(key, f32::from(u8::from(default))) > 0.5
    }

    pub(crate) fn render_scale(&self) -> f32 {
        let step = (self.option_value("render_scale", 4. / 6.) * 6.).round() as i32;
        2_f32.powi(step - 4)
    }

    pub(crate) fn frame_limit(&self) -> Option<u32> {
        let fps = (self.option_value("fps_limit", 33. / 60.) * 60.).round() as u32 * 5;
        (fps >= 15).then_some(fps)
    }

    pub(crate) fn default_path() -> PathBuf {
        config_dir().join(CONFIG_FILE)
    }

    /// Clamp out-of-range values (hand-edited files) to something the game can run.
    pub(crate) fn sanitized(mut self) -> Self {
        // Ignore legacy opt-ins while Discord Rich Presence is unavailable.
        self.extra.remove("discord_presence");
        self.render_distance = self
            .render_distance
            .clamp(*RENDER_DISTANCE_RANGE.start(), *RENDER_DISTANCE_RANGE.end());
        if !self.fov.is_finite() {
            self.fov = 70.0;
        }
        // BTA's FOV slider spans `int(cameraFov * 100 + 30)` = 30..=130 degrees.
        self.fov = self.fov.clamp(30.0, 130.0);
        for v in [&mut self.master_volume, &mut self.mouse_sensitivity] {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        self.master_volume = self.master_volume.clamp(0.0, 1.0);
        self.mouse_sensitivity = self.mouse_sensitivity.clamp(0.0, 10.0);
        for v in [&mut self.music_volume, &mut self.sfx_volume] {
            *v = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                1.0
            };
        }
        for v in [
            &mut self.brightness,
            &mut self.gamma,
            &mut self.flight_smoothness,
        ] {
            *v = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.5
            };
        }
        self.flight_speed = if self.flight_speed.is_finite() {
            self.flight_speed.clamp(0.0, 5.0)
        } else {
            0.5
        };
        self.colorblind = self.colorblind.min(4);
        if self.placement_mode > 2 {
            self.placement_mode = 0;
        }
        self.immersive_mode = self.immersive_mode.min(2);
        self.difficulty = self.difficulty.min(3);
        self.gui_scale = self.gui_scale.min(16);
        self.keybinds
            .retain(|a, _| KEYBINDS.iter().any(|(k, _, _)| k == a));
        // The old single guidebook binding opened recipes inside inventories.
        if !self.keybinds.contains_key("show_recipe")
            && let Some(guidebook) = self.keybinds.get("guidebook").cloned()
        {
            self.keybinds.insert("show_recipe".into(), guidebook);
        }
        for (a, _, k) in KEYBINDS {
            self.keybinds
                .entry(a.to_string())
                .or_insert_with(|| k.to_string());
        }
        self
    }

    /// Key (winit `KeyCode` debug name) bound to `action`.
    pub(crate) fn key_for(&self, action: &str) -> &str {
        self.keybinds.get(action).map_or_else(
            || {
                KEYBINDS
                    .iter()
                    .find(|(a, _, _)| *a == action)
                    .map_or("", |(_, _, k)| k)
            },
            String::as_str,
        )
    }

    /// Load from `path`; a missing file yields defaults.
    pub(crate) fn load_from(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice::<Self>(&bytes)
                .with_context(|| format!("parsing {}", path.display()))?
                .sanitized()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub(crate) fn load() -> Result<Self> {
        Self::load_from(&Self::default_path())
    }

    /// Atomically write pretty JSON to `path` (temp file + rename).
    pub(crate) fn save_to(&self, path: &Path) -> Result<()> {
        let mut json = serde_json::to_vec_pretty(self)?;
        json.push(b'\n');
        write_atomic(path, &json)
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let name = path.file_name().context("path has no file name")?;
    let staging = dir.join(format!(
        ".{}.tmp-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    fs::write(&staging, bytes).with_context(|| format!("writing {}", staging.display()))?;
    fs::rename(&staging, path).with_context(|| format!("replacing {}", path.display()))
}

/// Metadata read from a world's `level.dat` and overworld `dimension.dat`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct WorldSummary {
    /// Directory name inside the saves root (the stable identifier).
    pub(crate) dir_name: String,
    pub(crate) path: PathBuf,
    /// `LevelName` from `level.dat`.
    pub(crate) name: String,
    pub(crate) seed: i64,
    /// Milliseconds since the Unix epoch (`LastPlayed`).
    pub(crate) last_played: i64,
    /// Overworld world type key such as `minecraft:overworld.default`.
    pub(crate) world_type: String,
    /// Java `SaveFile.isCorrupted`: no readable level metadata, or a current
    /// save without readable Overworld metadata. Play is disabled.
    pub(crate) corrupted: bool,
}

impl WorldSummary {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let level = LevelData::from_world_dir(path)
            .with_context(|| format!("reading level.dat in {}", path.display()))?;
        Ok(Self::from_level(path, level))
    }

    /// A `ScreenSelectWorld` row for any save directory, as Java
    /// `SaveFormatBase.getSaveFileList` builds it (SAVE-18, SAVE-19, SAVE-20).
    pub(crate) fn discover(path: &Path) -> Self {
        match LevelData::from_world_dir(path) {
            Ok(level) => Self::from_level(path, level),
            Err(e) => {
                tracing::warn!("unreadable level metadata in {}: {e:#}", path.display());
                Self {
                    dir_name: dir_name(path),
                    path: path.to_owned(),
                    name: "Level Metadata Missing!".into(),
                    seed: 0,
                    last_played: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() as i64),
                    world_type: String::new(),
                    corrupted: true,
                }
            }
        }
    }

    fn from_level(path: &Path, level: LevelData) -> Self {
        let dimension = DimensionData::from_world_dir(path, 0).ok();
        let needs_conversion = level.version != bta_core::BTA_SAVE_VERSION;
        let dir_name = dir_name(path);
        Self {
            // Java falls back to the directory name for a blank name (SAVE-22).
            name: if level.level_name.is_empty() {
                dir_name.clone()
            } else {
                level.level_name
            },
            dir_name,
            path: path.to_owned(),
            seed: level.random_seed,
            last_played: level.last_played,
            corrupted: !needs_conversion && dimension.is_none(),
            world_type: dimension.map(|d| d.world_type).unwrap_or_default(),
        }
    }
}

fn dir_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A world discovered in a Prism Launcher instance. Never modified.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct PrismWorldSummary {
    pub(crate) instance: String,
    pub(crate) dir_name: String,
    pub(crate) path: PathBuf,
    /// `None` when `level.dat` could not be parsed.
    pub(crate) summary: Option<WorldSummary>,
}

impl PrismWorldSummary {
    /// `instance/world`, the reference accepted by `launcher --import-prism`.
    pub(crate) fn reference(&self) -> String {
        format!("{}/{}", self.instance, self.dir_name)
    }
}

const MAX_WORLD_DIR_BYTES: usize = 128;

/// Reject names that could escape the saves directory or confuse other tools.
pub(crate) fn validate_world_dir_name(name: &str) -> Result<()> {
    ensure!(!name.trim().is_empty(), "world name must not be empty");
    ensure!(
        name.len() <= MAX_WORLD_DIR_BYTES,
        "world name must be at most {MAX_WORLD_DIR_BYTES} bytes long"
    );
    ensure!(
        name != "." && name != ".." && !name.starts_with('.'),
        "world name must not start with '.'"
    );
    ensure!(
        !name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '\0') || c.is_control()),
        "world name {name:?} contains a path separator or control character"
    );
    #[cfg(windows)]
    {
        ensure!(
            !name.contains(['<', '>', ':', '"', '|', '?', '*']) && !name.ends_with(['.', ' ']),
            "world name {name:?} is not a valid Windows directory name"
        );
        let stem = name.split('.').next().unwrap_or_default().trim_end();
        let stem = stem.to_ascii_uppercase();
        let port = stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"));
        ensure!(
            !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                && !port.is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                }),
            "world name {name:?} is reserved by Windows"
        );
    }
    Ok(())
}

/// Native world library rooted at `$XDG_DATA_HOME/bta-rust/saves`.
#[derive(Clone, Debug)]
pub(crate) struct WorldManager {
    root: PathBuf,
}

impl WorldManager {
    pub(crate) fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub(crate) fn default_root() -> PathBuf {
        data_dir().join("saves")
    }

    pub(crate) fn open_default() -> Self {
        Self::new(Self::default_root())
    }

    pub(crate) fn world_path(&self, dir_name: &str) -> Result<PathBuf> {
        validate_world_dir_name(dir_name)?;
        Ok(self.root.join(dir_name))
    }

    pub(crate) fn rename_world(&self, dir_name: &str, name: &str) -> Result<()> {
        let dir = self.world_path(dir_name)?;
        bta_world::WorldStorage::rename_world(&dir, name)?;
        Ok(())
    }

    /// Every native save directory, most recently played first.
    pub(crate) fn list_native(&self) -> Result<Vec<WorldSummary>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e).with_context(|| format!("listing {}", self.root.display())),
        };
        let mut worlds: Vec<_> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .map(|p| WorldSummary::discover(&p))
            .collect();
        worlds.sort_by(|a, b| {
            b.last_played
                .cmp(&a.last_played)
                .then_with(|| a.dir_name.cmp(&b.dir_name))
        });
        Ok(worlds)
    }

    /// Resolve `name_or_path`: an existing directory path wins, then a native directory
    /// name, then a unique `LevelName` match.
    pub(crate) fn resolve(&self, name_or_path: &str) -> Result<PathBuf> {
        let as_path = Path::new(name_or_path);
        if as_path.join("level.dat").is_file() {
            return Ok(as_path.to_owned());
        }
        if validate_world_dir_name(name_or_path).is_ok() {
            let p = self.root.join(name_or_path);
            if p.join("level.dat").is_file() {
                return Ok(p);
            }
        }
        let matches: Vec<_> = self
            .list_native()?
            .into_iter()
            .filter(|w| w.name == name_or_path)
            .collect();
        match matches.as_slice() {
            [one] => Ok(one.path.clone()),
            [] => bail!(
                "no world {name_or_path:?} (not a save directory and not in {})",
                self.root.display()
            ),
            _ => bail!("several native worlds are named {name_or_path:?}; use the directory name"),
        }
    }

    /// Create and initialize a new native world (spawn chunk generated and saved).
    pub(crate) fn create_world(
        &self,
        dir_name: &str,
        seed: i64,
        kind: WorldType,
    ) -> Result<WorldSummary> {
        validate_world_dir_name(dir_name)?;
        let (dir, name) = self.menu_world_names(dir_name, dir_name)?;
        self.create_configured(&dir, name, seed, kind, Default::default())
    }

    /// WorldConfiguration.getFinalWorldName and getFolderName are independent.
    /// Only the save folder gets a suffix when the display name is reused.
    pub(crate) fn create_from_menu(
        &self,
        raw: &str,
        default_name: &str,
        seed: i64,
        kind: WorldType,
        settings: bta_world::CreationSettings,
    ) -> Result<WorldSummary> {
        let (dir, name) = self.menu_world_names(raw, default_name)?;
        self.create_configured(&dir, name, seed, kind, settings)
    }

    pub(crate) fn menu_world_names<'a>(
        &self,
        raw: &'a str,
        default_name: &'a str,
    ) -> Result<(String, &'a str)> {
        let name = if raw.is_empty() { default_name } else { raw };
        let trimmed = raw.trim_matches(|c: char| c <= ' ');
        let base = if trimmed.is_empty() {
            default_name
        } else {
            trimmed
        };
        let base = base.replace(
            [
                '/', '\n', '\r', '\t', '\0', '\x0c', '`', '?', '*', '\\', '<', '>', '|', '"', ':',
            ],
            "_",
        );
        let mut dir = base.clone();
        let mut count = 1;
        while self.world_path(&dir)?.try_exists()? {
            // Leave room for the suffix even at the native directory byte limit.
            let suffix = format!(" ({count})");
            let mut end = base.len().min(MAX_WORLD_DIR_BYTES - suffix.len());
            while !base.is_char_boundary(end) {
                end -= 1;
            }
            dir = format!("{}{suffix}", &base[..end]);
            count += 1;
        }
        Ok((dir, name))
    }

    fn create_configured(
        &self,
        dir_name: &str,
        name: &str,
        seed: i64,
        kind: WorldType,
        settings: bta_world::CreationSettings,
    ) -> Result<WorldSummary> {
        let path = self.world_path(dir_name)?;
        ensure!(
            !path.exists(),
            "{} already exists; refusing to overwrite",
            path.display()
        );
        fs::create_dir_all(&self.root)?;
        World::create_configured(&path, name, seed, kind, settings)
            .with_context(|| format!("creating world in {}", path.display()))?;
        WorldSummary::read(&path)
    }

    /// Permanently delete a native world. Only direct children of the root holding a
    /// `level.dat` can be removed.
    pub(crate) fn delete_world(&self, dir_name: &str) -> Result<()> {
        let path = self.world_path(dir_name)?;
        ensure!(
            path.join("level.dat").is_file(),
            "{} is not a world",
            path.display()
        );
        let real = path.canonicalize()?;
        ensure!(
            real.parent() == Some(self.root.canonicalize()?.as_path()),
            "refusing to delete {} outside {}",
            real.display(),
            self.root.display()
        );
        fs::remove_dir_all(&real).with_context(|| format!("deleting {}", real.display()))
    }

    /// Copy any world directory into the saves root as `dir_name` (never overwrites;
    /// `session.lock` is skipped). The copy is staged and renamed into place.
    pub(crate) fn import_copy(&self, source: &Path, dir_name: &str) -> Result<WorldSummary> {
        ensure!(
            source.join("level.dat").is_file(),
            "{} has no level.dat",
            source.display()
        );
        let dest = self.world_path(dir_name)?;
        ensure!(
            !dest.exists(),
            "{} already exists; refusing to overwrite",
            dest.display()
        );
        fs::create_dir_all(&self.root)?;
        let staging = self
            .root
            .join(format!(".{dir_name}.import-{}", std::process::id()));
        let _ = fs::remove_dir_all(&staging);
        let result = copy_world_tree(source, &staging).and_then(|()| {
            ensure!(
                !dest.exists(),
                "{} appeared during import; refusing to overwrite",
                dest.display()
            );
            fs::rename(&staging, &dest).context("publishing imported world")?;
            Ok(())
        });
        if let Err(e) = result {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
        WorldSummary::read(&dest)
    }

    /// Import a Prism world under a new native name.
    pub(crate) fn import_prism(
        &self,
        world: &PrismWorldSummary,
        dir_name: &str,
    ) -> Result<WorldSummary> {
        self.import_copy(&world.path, dir_name)
    }
}

/// Recursively copy a save, skipping `session.lock` and symlinks.
pub(crate) fn copy_world_tree(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst).with_context(|| format!("creating {}", dst.display()))?;
    for entry in fs::read_dir(src).with_context(|| format!("reading {}", src.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if kind.is_dir() {
            copy_world_tree(&entry.path(), &to)?;
        } else if kind.is_file() && entry.file_name() != "session.lock" {
            fs::copy(entry.path(), &to)
                .with_context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Read-only discovery of worlds inside BTA Prism instances (`instances/*/{.minecraft,minecraft}/saves`).
pub(crate) fn discover_prism_worlds(prism_root: Option<&Path>) -> Vec<PrismWorldSummary> {
    let Some(root) = prism_root
        .map(Path::to_owned)
        .or_else(bta_prepare::discovery::default_prism_root)
    else {
        return vec![];
    };
    let mut out = Vec::new();
    let mut instances: Vec<_> = fs::read_dir(root.join("instances"))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .collect();
    instances.sort_by_key(|e| e.file_name());
    for inst in instances {
        if !bta_prepare::discovery::is_bta_instance(&inst.path()) {
            continue;
        }
        let instance = inst.file_name().to_string_lossy().into_owned();
        for game_dir in ["minecraft", ".minecraft"] {
            let saves = inst.path().join(game_dir).join("saves");
            let mut worlds: Vec<_> = fs::read_dir(&saves)
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.join("level.dat").is_file())
                .collect();
            worlds.sort();
            for path in worlds {
                out.push(PrismWorldSummary {
                    instance: instance.clone(),
                    dir_name: path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    summary: WorldSummary::read(&path).ok(),
                    path,
                });
            }
        }
    }
    out
}

/// Find `instance/world` (or a unique bare world name) among discovered Prism worlds.
pub(crate) fn find_prism_world<'a>(
    worlds: &'a [PrismWorldSummary],
    reference: &str,
) -> Result<&'a PrismWorldSummary> {
    let matches: Vec<_> = match reference.split_once('/') {
        Some((instance, world)) => worlds
            .iter()
            .filter(|w| w.instance == instance && w.dir_name == world)
            .collect(),
        None => worlds.iter().filter(|w| w.dir_name == reference).collect(),
    };
    match matches.as_slice() {
        [one] => Ok(one),
        [] if worlds.is_empty() => bail!("no Prism world {reference:?}; no Prism worlds found"),
        [] => bail!(
            "no Prism world {reference:?}; known: {}",
            worlds
                .iter()
                .map(PrismWorldSummary::reference)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => bail!("{reference:?} is ambiguous; use instance/world"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::scenario::TempDir;

    #[test]
    fn config_defaults_roundtrip_and_legacy_rebind() {
        {
            let dir = TempDir::new("config").unwrap();
            let path = dir.path().join("nested/config.json");
            // Missing file yields defaults.
            let defaults = GameConfig::load_from(&path).unwrap();
            assert_eq!(defaults, GameConfig::default());
            assert_eq!(defaults.render_distance, 12);
            assert_eq!(defaults.fov, 70.0);
            assert_eq!(
                defaults.window_resolution(),
                crate::app::Resolution {
                    width: 854,
                    height: 480
                }
            );
            assert_eq!(defaults.flight_speed, 0.5);
            let wide = GameConfig {
                fov: 125.0,
                ..GameConfig::default()
            };
            assert_eq!(wide.sanitized().fov, 125.0);
            let wider = GameConfig {
                fov: 170.0,
                ..GameConfig::default()
            };
            assert_eq!(wider.sanitized().fov, 130.0);
            assert!(!defaults.vsync && defaults.smooth_lighting && defaults.greedy_meshing);
            assert!(defaults.gpu_culling && !defaults.colorized_lightmap);
            assert_eq!(defaults.master_volume, 1.0);
            assert_eq!(defaults.mouse_sensitivity, 0.15);
            assert!(!defaults.force_software_gpu && defaults.selected_bta_source.is_none());

            let custom = GameConfig {
                render_distance: 20,
                fov: 90.0,
                window_width: 1024,
                window_height: 768,
                flight_speed: 2.25,
                vsync: true,
                master_volume: 0.25,
                selected_bta_source: Some("/opt/bta/client.jar".into()),
                last_world: Some("Test".into()),
                ..GameConfig::default()
            };
            custom.save_to(&path).unwrap();
            assert_eq!(GameConfig::load_from(&path).unwrap(), custom);

            // Partial and out-of-range files load with defaults and clamping.
            fs::write(
                &path,
                r#"{"render_distance": 99, "fov": 75.5, "unknown": 1, "extra": {"discord_presence": 1, "item_descriptions": 1}}"#,
            )
            .unwrap();
            let partial = GameConfig::load_from(&path).unwrap();
            assert!(!partial.option_switch("discord_presence", false));
            partial.save_to(&path).unwrap();
            assert!(
                !fs::read_to_string(&path)
                    .unwrap()
                    .contains("discord_presence")
            );
            assert_eq!(GameConfig::load_from(&path).unwrap(), partial);
            assert_eq!(partial.option_value("item_descriptions", 0.), 1.);
            assert_eq!(partial.render_distance, 32);
            assert_eq!(partial.fov, 75.5);
            assert_eq!(partial.master_volume, 1.0);
        }
        {
            let d = GameConfig::default();
            assert_eq!(d.gui_background_color, [16, 16, 16, 192]);
            assert_eq!((d.brightness, d.gamma, d.gui_scale), (0.5, 0.5, 0));
            assert_eq!(d.key_for("guidebook"), "KeyR");
            assert_eq!(d.key_for("show_usage"), "KeyU");
            assert_eq!(d.key_for("hotbar_switch"), "Tab");
            assert_eq!(d.key_for("fly"), "ControlLeft");
            assert_eq!(d.key_for("photo_mode"), "KeyP");
            assert_eq!(d.key_for("zoom"), "KeyC");
            let new: GameConfig =
                serde_json::from_str(r#"{"brightness": 0.0, "config_version": 2}"#).unwrap();
            assert_eq!(new.sanitized().brightness, 0.0, "v2 0.0 stays Moody");
            let unversioned: GameConfig = serde_json::from_str(r#"{"brightness": 0.0}"#).unwrap();
            assert_eq!(unversioned.config_version, CONFIG_VERSION);
            assert_eq!(unversioned.sanitized().brightness, 0.0);
        }
        {
            let mut config: GameConfig =
                serde_json::from_str(r#"{"keybinds":{"guidebook":"KeyJ"}}"#).unwrap();
            assert_eq!(config.clone().sanitized().key_for("show_recipe"), "KeyJ");
            config.keybinds.insert("show_recipe".into(), "KeyK".into());
            let config = config.sanitized();
            assert_eq!(config.key_for("guidebook"), "KeyJ");
            assert_eq!(config.key_for("show_recipe"), "KeyK");
        }
    }

    #[test]
    fn world_manager_names_rename_and_discovery() {
        {
            let tmp = TempDir::new("menu-worlds").unwrap();
            let manager = WorldManager::new(tmp.path().join("saves"));
            let long = "界".repeat(42);
            fs::create_dir_all(manager.root.join(&long)).unwrap();
            let (folder, display) = manager.menu_world_names(&long, "New World").unwrap();
            assert_eq!(folder, format!("{} (1)", "界".repeat(41)));
            assert_eq!(display, long);
            for (raw, display, folder) in [
                ("Test", "Test", "Test"),
                ("Test", "Test", "Test (1)"),
                ("  Test ", "  Test ", "Test (2)"),
                ("A:B/C?D", "A:B/C?D", "A_B_C_D"),
                ("A_B_C_D", "A_B_C_D", "A_B_C_D (1)"),
                ("", "New World", "New World"),
                (" ", " ", "New World (1)"),
            ] {
                let world = manager
                    .create_from_menu(raw, "New World", 42, WorldType::Flat, Default::default())
                    .unwrap();
                assert_eq!(world.dir_name, folder);
                assert_eq!(
                    LevelData::from_world_dir(world.path).unwrap().level_name,
                    display
                );
            }
        }
        {
            use bta_core::nbt::{NbtTag, read_gzip_file};
            let tmp = TempDir::new("rename").unwrap();
            let manager = WorldManager::new(tmp.path().join("saves"));
            let world = manager
                .create_world("Original", 42, WorldType::Flat)
                .unwrap();
            let level = world.path.join("level.dat");
            let (_, mut expected) = read_gzip_file(&level).unwrap();
            let NbtTag::Compound(root) = &mut expected else {
                panic!()
            };
            let Some(NbtTag::Compound(data)) = root.get_mut("Data") else {
                panic!()
            };
            data.insert("LevelName".into(), NbtTag::String("Renamed".into()));
            manager.rename_world(&world.dir_name, "Renamed").unwrap();
            assert_eq!(read_gzip_file(level).unwrap().1, expected);
            assert_eq!(manager.list_native().unwrap()[0].name, "Renamed");
        }
        {
            let dir = TempDir::new("worlds").unwrap();
            let manager = WorldManager::new(dir.path().join("saves"));
            assert!(manager.list_native().unwrap().is_empty());

            let created = manager
                .create_world("Flat Test", 42, WorldType::Flat)
                .unwrap();
            assert_eq!(created.name, "Flat Test");
            assert_eq!(created.seed, 42);
            assert_eq!(created.world_type, "minecraft:flat");
            let duplicate = manager
                .create_world("Flat Test", 1, WorldType::Flat)
                .unwrap();
            assert_eq!(duplicate.dir_name, "Flat Test (1)");
            assert_eq!(duplicate.name, "Flat Test");
            assert_eq!(duplicate.seed, 1);
            assert_eq!(WorldSummary::read(&created.path).unwrap().seed, 42);
            manager.delete_world(&duplicate.dir_name).unwrap();
            assert!(
                manager
                    .create_world("../escape", 1, WorldType::Flat)
                    .is_err()
            );

            // A fake Prism instance holding one world.
            let prism = dir.path().join("prism");
            let bta_inst = prism.join("instances/bta.v8.0.1.mmc");
            fs::create_dir_all(bta_inst.join("jarmods")).unwrap();
            fs::write(bta_inst.join("jarmods/bta.jar"), b"x").unwrap();
            fs::write(
                bta_inst.join("mmc-pack.json"),
                br#"{"components":[{"uid":"custom.jarmod.bta"}]}"#,
            )
            .unwrap();
            let source = bta_inst.join("minecraft/saves/New World");
            World::create_new(&source, "New World", 7, WorldType::OverworldDefault).unwrap();
            fs::write(source.join("session.lock"), b"lock").unwrap();
            let before = fs::read(source.join("level.dat")).unwrap();

            let fabric = prism.join("instances/BTA-Legacy");
            fs::create_dir_all(fabric.join("patches")).unwrap();
            fs::write(
                fabric.join("mmc-pack.json"),
                br#"{"components":[{"uid":"custom.jarmod.bta"}]}"#,
            )
            .unwrap();
            fs::write(fabric.join("patches/custom.jarmod.bta.json"), b"{}").unwrap();
            World::create_new(
                fabric.join("minecraft/saves/Legacy World"),
                "Legacy World",
                8,
                WorldType::OverworldDefault,
            )
            .unwrap();

            let vanilla = prism.join("instances/Re-Console/minecraft/saves/Vanilla World");
            World::create_new(&vanilla, "Vanilla World", 9, WorldType::OverworldDefault).unwrap();
            fs::write(
                prism.join("instances/Re-Console/mmc-pack.json"),
                br#"{"components":[{"uid":"net.minecraft","version":"26.1.2"}]}"#,
            )
            .unwrap();

            let discovered = discover_prism_worlds(Some(&prism));
            let refs: Vec<_> = discovered
                .iter()
                .map(PrismWorldSummary::reference)
                .collect();
            assert_eq!(
                refs,
                ["BTA-Legacy/Legacy World", "bta.v8.0.1.mmc/New World"]
            );
            assert_eq!(discovered[1].summary.as_ref().unwrap().seed, 7);
            let world = find_prism_world(&discovered, "bta.v8.0.1.mmc/New World").unwrap();
            assert!(find_prism_world(&discovered, "other/New World").is_err());

            let imported = manager.import_prism(world, "Imported").unwrap();
            assert_eq!(imported.seed, 7);
            assert_eq!(imported.world_type, "minecraft:overworld.default");
            assert!(!imported.path.join("session.lock").exists());
            assert!(imported.path.join("dimensions/0/region").is_dir());
            // Never overwrite, and never touch the source.
            assert!(manager.import_prism(world, "Imported").is_err());
            assert!(manager.import_prism(world, "Flat Test").is_err());
            assert_eq!(fs::read(source.join("level.dat")).unwrap(), before);
            assert!(source.join("session.lock").exists());

            let names: Vec<_> = manager
                .list_native()
                .unwrap()
                .into_iter()
                .map(|w| w.dir_name)
                .collect();
            assert_eq!(names.len(), 2);
            assert!(names.contains(&"Imported".into()) && names.contains(&"Flat Test".into()));
            assert_eq!(manager.resolve("Imported").unwrap(), imported.path);
            // The imported world opens as a playable save.
            World::open_save_dir(&imported.path).unwrap();

            manager.delete_world("Imported").unwrap();
            assert!(manager.delete_world("Imported").is_err());
            assert_eq!(manager.list_native().unwrap().len(), 1);
        }
        {
            let dir = TempDir::new("discovery").unwrap();
            let saves = dir.path().join("saves");
            let manager = WorldManager::new(&saves);
            for name in ["ok", "backup", "bad-metadata", "no-dimension", "blank-name"] {
                World::create_new(saves.join(name), name, 1, WorldType::Flat).unwrap();
            }
            let backup = saves.join("backup");
            let _ = fs::remove_file(backup.join("level.dat_old"));
            fs::rename(backup.join("level.dat"), backup.join("level.dat_old")).unwrap();
            fs::write(saves.join("bad-metadata/level.dat"), b"garbage").unwrap();
            let _ = fs::remove_file(saves.join("bad-metadata/level.dat_old"));
            for f in ["dimension.dat", "dimension.dat_old"] {
                let _ = fs::remove_file(saves.join("no-dimension/dimensions/0").join(f));
            }
            let blank = saves.join("blank-name/level.dat");
            let mut level = LevelData::from_world_dir(saves.join("blank-name")).unwrap();
            level.level_name.clear();
            bta_core::nbt::write_gzip_file(&blank, "", &level.to_nbt()).unwrap();
            fs::create_dir_all(saves.join("empty")).unwrap();
            let rows: std::collections::BTreeMap<_, _> = manager
                .list_native()
                .unwrap()
                .into_iter()
                .map(|w| (w.dir_name.clone(), (w.name, w.corrupted)))
                .collect();
            let row = |d: &str| rows[d].clone();
            assert_eq!(row("ok"), ("ok".into(), false));
            assert_eq!(row("backup"), ("backup".into(), false));
            assert_eq!(
                row("bad-metadata"),
                ("Level Metadata Missing!".into(), true)
            );
            assert_eq!(row("empty"), ("Level Metadata Missing!".into(), true));
            assert_eq!(row("no-dimension"), ("no-dimension".into(), true));
            assert_eq!(row("blank-name"), ("blank-name".into(), false));
        }
    }
}
