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

pub const APP_DIR: &str = "bta-rust";
const CONFIG_FILE: &str = "config.json";

/// `$XDG_CONFIG_HOME/bta-rust` (falls back to `~/.config/bta-rust`).
pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR)
}

/// `$XDG_DATA_HOME/bta-rust` (falls back to `~/.local/share/bta-rust`).
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR)
}

/// User settings. Unknown or missing fields fall back to their defaults so older and
/// newer config files both load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameConfig {
    pub render_distance: u32,
    pub fov: f32,
    pub vsync: bool,
    pub smooth_lighting: bool,
    pub greedy_meshing: bool,
    pub gpu_culling: bool,
    pub colorized_lightmap: bool,
    pub master_volume: f32,
    pub mouse_sensitivity: f32,
    pub force_software_gpu: bool,
    pub selected_bta_source: Option<PathBuf>,
    /// Offline profile name written to new player records.
    pub profile_name: String,
    /// Native world directory name last launched from the launcher.
    pub last_world: Option<String>,
    /// Music category volume (multiplied by `master_volume`).
    pub music_volume: f32,
    /// Sound-effect category volume (multiplied by `master_volume`).
    pub sfx_volume: f32,
    /// Java `GameSettings.BRIGHTNESS` (`0.0` Moody, `0.5` Default, `1.0` Bright): the
    /// lightmap curve uses `k = brightness - 0.5`.
    pub brightness: f32,
    /// Java `GameSettings.GAMMA` (`0.0..=1.0`, default `0.5`, shown as `int(200 * g)%`):
    /// the post pass applies `pow(rgb, 1.5 - gamma)`.
    pub gamma: f32,
    /// Java `GameSettings.COLORBLINDNESS_FIX`: 0 None, 1 Protanopia, 2 Deuteranopia,
    /// 3 Tritanopia, 4 Grayscale.
    pub colorblind: u8,
    /// Java `GameSettings.GUI_SCALE`: `0` = Auto (the largest that fits), else `n`x
    /// capped by the maximum (see [`crate::gui::scaled_resolution`]).
    pub gui_scale: u32,
    /// Draw the BTA HUD vignette.
    pub vignette: bool,
    /// Action name -> winit `KeyCode` debug name (see [`KEYBINDS`]).
    pub keybinds: BTreeMap<String, String>,
    /// `GameSettings.FLIGHT_SMOOTHNESS` (`0..=1`, default `0.5`).
    pub flight_smoothness: f32,
    /// `GameSettings.PLACEMENT_MODE`: 0 Default, 1 Auto, 2 Horizontal, 3 Vertical.
    pub placement_mode: u8,
    /// `GameSettings.AUTO_HIT`: holding attack keeps swinging at entities.
    pub auto_hit: bool,
    /// `GameSettings.EASY_BRIDGE`.
    pub easy_bridge: bool,
    /// `GameSettings.EASY_BRIDGE_OUTLINE`.
    pub easy_bridge_outline: bool,
    /// `GameSettings.VIEW_BOBBING`.
    pub view_bobbing: bool,
    /// `GameSettings.ITEM_CLUMPING`.
    pub item_clumping: bool,
    /// `GameSettings.TOGGLE_SNEAKING`.
    pub toggle_sneaking: bool,
    /// `GameSettings.IMMERSIVE_MODE`: 0 full HUD, 1 hide HUD (keep outline), 2 hide all.
    pub immersive_mode: u8,
    /// `GameSettings.DIFFICULTY`: 0 Peaceful, 1 Easy, 2 Normal, 3 Hard.
    pub difficulty: u8,
    /// `GameSettings.INVERT_MOUSE`.
    pub invert_mouse: bool,
    /// HUD info overlays toggled from the inventory icons: compass/coords, facing,
    /// clock, calendar/season, biome, weather.
    pub overlays: [bool; 6],
    /// Further BTA options that are stored and shown on the Options screen but have
    /// no renderer hook yet (key -> value; see `gui::options`).
    pub extra: BTreeMap<String, f32>,
    /// Config schema version (older files stored brightness as the raw curve `k`).
    #[serde(default)]
    pub config_version: u32,
}

/// Current [`GameConfig::config_version`].
pub const CONFIG_VERSION: u32 = 2;

/// Remappable controls: `(action, label, default winit KeyCode name)`, with the
/// BTA 8.0.1 `GameSettings` defaults (`R` guidebook/recipe, `U` usage, `Tab` hotbar
/// row, `Left Ctrl` fly, `P` photo mode, `C` zoom). An empty key is unbound.
pub const KEYBINDS: &[(&str, &str, &str)] = &[
    ("forward", "Forward", "KeyW"),
    ("left", "Left", "KeyA"),
    ("back", "Back", "KeyS"),
    ("right", "Right", "KeyD"),
    ("jump", "Jump", "Space"),
    ("sneak", "Sneak", "ShiftLeft"),
    ("fly", "Fly/Noclip", "ControlLeft"),
    ("sprint", "Sprint", ""),
    ("inventory", "Inventory", "KeyE"),
    ("drop", "Drop Item", "KeyQ"),
    ("chat", "Chat", "KeyT"),
    ("command", "Command", "Slash"),
    ("guidebook", "Guidebook / Show Recipe", "KeyR"),
    ("show_usage", "Show Usage", "KeyU"),
    ("hotbar_switch", "Hotbar Switch", "Tab"),
    ("hotbar_left", "Hotbar Left", "Comma"),
    ("hotbar_right", "Hotbar Right", "Period"),
    ("achievements", "Achievements", ""),
    ("player_list", "Player List", "KeyL"),
    ("gamemode", "Game Mode", "KeyM"),
    ("zoom", "Zoom", "KeyC"),
    ("photo_mode", "Photo Mode", "KeyP"),
    ("perspective", "Perspective", "F5"),
    ("hide_hud", "Immersive Mode", "F1"),
    ("screenshot", "Screenshot", "F2"),
    ("debug", "Debug Info", "F3"),
    ("fullscreen", "Fullscreen", "F11"),
];

/// Display name of a winit `KeyCode` debug name (`KeyW` -> `W`, `ShiftLeft` -> `LSHIFT`).
pub fn key_display(code: &str) -> String {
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
        "" => "NONE".into(),
        other => other.to_ascii_uppercase(),
    }
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            render_distance: 12,
            fov: 70.0,
            vsync: false,
            smooth_lighting: true,
            greedy_meshing: true,
            gpu_culling: true,
            colorized_lightmap: false,
            master_volume: 0.8,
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
            vignette: true,
            keybinds: default_keybinds(),
            flight_smoothness: 0.5,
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
            config_version: CONFIG_VERSION,
        }
    }
}

pub const RENDER_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 2..=32;
/// The Options screen slider (BTA's 2..24 chunks; the CLI accepts up to 32).
pub const OPTIONS_RENDER_DISTANCE: std::ops::RangeInclusive<u32> = 2..=24;

pub fn default_keybinds() -> BTreeMap<String, String> {
    KEYBINDS
        .iter()
        .map(|(a, _, k)| (a.to_string(), k.to_string()))
        .collect()
}

impl GameConfig {
    pub fn default_path() -> PathBuf {
        config_dir().join(CONFIG_FILE)
    }

    /// Clamp out-of-range values (hand-edited files) to something the game can run.
    pub fn sanitized(mut self) -> Self {
        if self.config_version < 2 {
            // Version 1 stored brightness as the raw lightmap coefficient `k`
            // (0 = Java Default); Java's option is `k + 0.5`.
            if self.brightness.is_finite() {
                self.brightness = (self.brightness + 0.5).min(1.0);
            }
            // BTA 8.0.1 moved the guidebook to R and Left Ctrl to fly/noclip.
            if self.keybinds.get("guidebook").map(String::as_str) == Some("KeyG") {
                self.keybinds.insert("guidebook".into(), "KeyR".into());
            }
            if self.keybinds.get("sprint").map(String::as_str) == Some("ControlLeft") {
                self.keybinds.insert("sprint".into(), String::new());
            }
            if self.keybinds.get("achievements").map(String::as_str) == Some("KeyL") {
                self.keybinds.insert("achievements".into(), String::new());
            }
            self.config_version = CONFIG_VERSION;
        }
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
        self.colorblind = self.colorblind.min(4);
        self.placement_mode = self.placement_mode.min(3);
        self.immersive_mode = self.immersive_mode.min(2);
        self.difficulty = self.difficulty.min(3);
        self.gui_scale = self.gui_scale.min(16);
        self.keybinds
            .retain(|a, _| KEYBINDS.iter().any(|(k, _, _)| k == a));
        for (a, _, k) in KEYBINDS {
            self.keybinds
                .entry(a.to_string())
                .or_insert_with(|| k.to_string());
        }
        self
    }

    /// Key (winit `KeyCode` debug name) bound to `action`.
    pub fn key_for(&self, action: &str) -> &str {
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

    /// Actions bound to `key` (several actions may share a key).
    pub fn actions_for<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        KEYBINDS
            .iter()
            .map(|(a, _, _)| *a)
            .filter(move |a| self.key_for(a) == key)
    }

    /// Load from `path`; a missing file yields defaults.
    pub fn load_from(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice::<Self>(&bytes)
                .with_context(|| format!("parsing {}", path.display()))?
                .sanitized()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn load() -> Result<Self> {
        Self::load_from(&Self::default_path())
    }

    /// Atomically write pretty JSON to `path` (temp file + rename).
    pub fn save_to(&self, path: &Path) -> Result<()> {
        let mut json = serde_json::to_vec_pretty(self)?;
        json.push(b'\n');
        write_atomic(path, &json)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::default_path())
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
pub struct WorldSummary {
    /// Directory name inside the saves root (the stable identifier).
    pub dir_name: String,
    pub path: PathBuf,
    /// `LevelName` from `level.dat`.
    pub name: String,
    pub seed: i64,
    /// Milliseconds since the Unix epoch (`LastPlayed`).
    pub last_played: i64,
    /// Overworld world type key such as `minecraft:overworld.default`.
    pub world_type: String,
}

impl WorldSummary {
    pub fn read(path: &Path) -> Result<Self> {
        let level = LevelData::from_world_dir(path)
            .with_context(|| format!("reading level.dat in {}", path.display()))?;
        let world_type = DimensionData::from_world_dir(path, 0)
            .map(|d| d.world_type)
            .unwrap_or_default();
        Ok(Self {
            dir_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_owned(),
            name: level.level_name,
            seed: level.random_seed,
            last_played: level.last_played,
            world_type,
        })
    }
}

/// A world discovered in a Prism Launcher instance. Never modified.
#[derive(Clone, Debug, Serialize)]
pub struct PrismWorldSummary {
    pub instance: String,
    pub dir_name: String,
    pub path: PathBuf,
    /// `None` when `level.dat` could not be parsed.
    pub summary: Option<WorldSummary>,
}

impl PrismWorldSummary {
    /// `instance/world`, the reference accepted by `launcher --import-prism`.
    pub fn reference(&self) -> String {
        format!("{}/{}", self.instance, self.dir_name)
    }
}

/// Reject names that could escape the saves directory or confuse other tools.
pub fn validate_world_dir_name(name: &str) -> Result<()> {
    ensure!(!name.trim().is_empty(), "world name must not be empty");
    ensure!(
        name.len() <= 128,
        "world name must be at most 128 bytes long"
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
    Ok(())
}

/// Java `WorldConfiguration.getFolderName`: trim, fall back to `New World` when
/// empty, replace ``[\/\n\r\t\0\f`?*\\<>|":]`` with `_`, then probe `name`,
/// `name (1)`, `name (2)`, ... until `taken` reports a free directory.
pub fn unique_folder_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let trimmed = name.trim();
    let base: String = if trimmed.is_empty() {
        "New World"
    } else {
        trimmed
    }
    .chars()
    .map(|c| {
        if matches!(
            c,
            '/' | '\n'
                | '\r'
                | '\t'
                | '\0'
                | '\x0c'
                | '`'
                | '?'
                | '*'
                | '\\'
                | '<'
                | '>'
                | '|'
                | '"'
                | ':'
        ) || c.is_control()
        {
            '_'
        } else {
            c
        }
    })
    .collect();
    // A leading dot would hide the directory (and `..` escape the root).
    let base = match base.strip_prefix('.') {
        Some(rest) => format!("_{rest}"),
        None => base,
    };
    let base: String = base.chars().take(120).collect();
    if !taken(&base) {
        return base;
    }
    (1u32..)
        .map(|i| format!("{base} ({i})"))
        .find(|n| !taken(n))
        .expect("unbounded suffix search")
}

/// Native world library rooted at `$XDG_DATA_HOME/bta-rust/saves`.
#[derive(Clone, Debug)]
pub struct WorldManager {
    root: PathBuf,
}

impl WorldManager {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn default_root() -> PathBuf {
        data_dir().join("saves")
    }

    pub fn open_default() -> Self {
        Self::new(Self::default_root())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn world_path(&self, dir_name: &str) -> Result<PathBuf> {
        validate_world_dir_name(dir_name)?;
        Ok(self.root.join(dir_name))
    }

    /// Native worlds with a readable `level.dat`, most recently played first.
    pub fn list_native(&self) -> Result<Vec<WorldSummary>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e).with_context(|| format!("listing {}", self.root.display())),
        };
        let mut worlds: Vec<_> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.join("level.dat").is_file())
            .filter_map(|p| match WorldSummary::read(&p) {
                Ok(s) => Some(s),
                Err(e) => {
                    tracing::warn!("skipping unreadable world {}: {e:#}", p.display());
                    None
                }
            })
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
    pub fn resolve(&self, name_or_path: &str) -> Result<PathBuf> {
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
    pub fn create_world(&self, dir_name: &str, seed: i64, kind: WorldType) -> Result<WorldSummary> {
        let path = self.world_path(dir_name)?;
        ensure!(
            !path.exists(),
            "{} already exists; refusing to overwrite",
            path.display()
        );
        fs::create_dir_all(&self.root)?;
        World::create_new(&path, dir_name, seed, kind)
            .with_context(|| format!("creating world in {}", path.display()))?;
        WorldSummary::read(&path)
    }

    /// [`unique_folder_name`] against this saves root: Create World never refuses an
    /// existing name, it picks `New World (1)`, `New World (2)`, ...
    pub fn unique_dir_name(&self, name: &str) -> String {
        unique_folder_name(name, |n| self.root.join(n).exists())
    }

    /// Create a world under a deduplicated folder name; `level_name` is stored as
    /// the display name (`LevelName`).
    pub fn create_world_unique(
        &self,
        level_name: &str,
        seed: i64,
        kind: WorldType,
    ) -> Result<WorldSummary> {
        let dir = self.unique_dir_name(level_name);
        let path = self.world_path(&dir)?;
        fs::create_dir_all(&self.root)?;
        let display = if level_name.trim().is_empty() {
            "New World"
        } else {
            level_name.trim()
        };
        World::create_new(&path, display, seed, kind)
            .with_context(|| format!("creating world in {}", path.display()))?;
        WorldSummary::read(&path)
    }

    /// Permanently delete a native world. Only direct children of the root holding a
    /// `level.dat` can be removed.
    pub fn delete_world(&self, dir_name: &str) -> Result<()> {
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
    pub fn import_copy(&self, source: &Path, dir_name: &str) -> Result<WorldSummary> {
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
    pub fn import_prism(&self, world: &PrismWorldSummary, dir_name: &str) -> Result<WorldSummary> {
        self.import_copy(&world.path, dir_name)
    }
}

/// Recursively copy a save, skipping `session.lock` and symlinks.
pub fn copy_world_tree(src: &Path, dst: &Path) -> Result<()> {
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

/// Read-only discovery of worlds inside Prism instances (`instances/*/{.minecraft,minecraft}/saves`).
pub fn discover_prism_worlds(prism_root: Option<&Path>) -> Vec<PrismWorldSummary> {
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
pub fn find_prism_world<'a>(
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
    fn config_roundtrip_and_defaults() {
        let dir = TempDir::new("config").unwrap();
        let path = dir.path().join("nested/config.json");
        // Missing file yields defaults.
        let defaults = GameConfig::load_from(&path).unwrap();
        assert_eq!(defaults, GameConfig::default());
        assert_eq!(defaults.render_distance, 12);
        assert_eq!(defaults.fov, 70.0);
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
        assert_eq!(defaults.master_volume, 0.8);
        assert_eq!(defaults.mouse_sensitivity, 0.15);
        assert!(!defaults.force_software_gpu && defaults.selected_bta_source.is_none());

        let custom = GameConfig {
            render_distance: 20,
            fov: 90.0,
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
            r#"{"render_distance": 99, "fov": 75.5, "unknown": 1}"#,
        )
        .unwrap();
        let partial = GameConfig::load_from(&path).unwrap();
        assert_eq!(partial.render_distance, 32);
        assert_eq!(partial.fov, 75.5);
        assert_eq!(partial.master_volume, 0.8);
    }

    #[test]
    fn brightness_migrates_from_v1_and_new_defaults_match_java() {
        let d = GameConfig::default();
        assert_eq!((d.brightness, d.gamma, d.gui_scale), (0.5, 0.5, 0));
        assert_eq!(d.key_for("guidebook"), "KeyR");
        assert_eq!(d.key_for("show_usage"), "KeyU");
        assert_eq!(d.key_for("hotbar_switch"), "Tab");
        assert_eq!(d.key_for("fly"), "ControlLeft");
        assert_eq!(d.key_for("photo_mode"), "KeyP");
        assert_eq!(d.key_for("zoom"), "KeyC");
        let old: GameConfig =
            serde_json::from_str(r#"{"brightness": 0.0, "render_distance": 8}"#).unwrap();
        let old = old.sanitized();
        assert_eq!(old.brightness, 0.5, "v1 k=0 is Java Default");
        assert_eq!(old.config_version, CONFIG_VERSION);
        let new: GameConfig =
            serde_json::from_str(r#"{"brightness": 0.0, "config_version": 2}"#).unwrap();
        assert_eq!(new.sanitized().brightness, 0.0, "v2 0.0 stays Moody");
    }

    #[test]
    fn unique_world_folders_follow_java_get_folder_name() {
        let taken = |set: &'static [&'static str]| move |n: &str| set.contains(&n);
        assert_eq!(unique_folder_name("New World", taken(&[])), "New World");
        assert_eq!(
            unique_folder_name("New World", taken(&["New World"])),
            "New World (1)"
        );
        assert_eq!(
            unique_folder_name("New World", taken(&["New World", "New World (1)"])),
            "New World (2)"
        );
        assert_eq!(unique_folder_name("   ", taken(&[])), "New World");
        assert_eq!(unique_folder_name("a/b:c?*", taken(&[])), "a_b_c__");
        assert_eq!(unique_folder_name("..", taken(&[])), "_.");

        let dir = TempDir::new("unique").unwrap();
        let manager = WorldManager::new(dir.path().join("saves"));
        let a = manager
            .create_world_unique("New World", 1, WorldType::Flat)
            .unwrap();
        let b = manager
            .create_world_unique("New World", 2, WorldType::Flat)
            .unwrap();
        assert_eq!(a.dir_name, "New World");
        assert_eq!(b.dir_name, "New World (1)");
        assert_eq!(b.name, "New World");
    }

    #[test]
    fn world_manager_create_list_import_delete() {
        let dir = TempDir::new("worlds").unwrap();
        let manager = WorldManager::new(dir.path().join("saves"));
        assert!(manager.list_native().unwrap().is_empty());

        let created = manager
            .create_world("Flat Test", 42, WorldType::Flat)
            .unwrap();
        assert_eq!(created.name, "Flat Test");
        assert_eq!(created.seed, 42);
        assert_eq!(created.world_type, "minecraft:flat");
        assert!(
            manager
                .create_world("Flat Test", 1, WorldType::Flat)
                .is_err()
        );
        assert!(
            manager
                .create_world("../escape", 1, WorldType::Flat)
                .is_err()
        );

        // A fake Prism instance holding one world.
        let prism = dir.path().join("prism");
        let source = prism.join("instances/bta.v8.0.1.mmc/minecraft/saves/New World");
        World::create_new(&source, "New World", 7, WorldType::OverworldDefault).unwrap();
        fs::write(source.join("session.lock"), b"lock").unwrap();
        let before = fs::read(source.join("level.dat")).unwrap();

        let discovered = discover_prism_worlds(Some(&prism));
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].reference(), "bta.v8.0.1.mmc/New World");
        assert_eq!(discovered[0].summary.as_ref().unwrap().seed, 7);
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
}
