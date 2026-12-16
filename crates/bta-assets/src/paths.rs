//! Prepared-cache layout shared by `bta-prepare` (writer) and `bta-assets` (reader).
//!
//! ```text
//! $XDG_CACHE_HOME/bta-rust/v8.0.1/
//!   current                      -> name of the active <sha256_prefix16> dir
//!   <sha256_prefix16>/
//!     manifest.json  ready.stamp
//!     registry.json  registry.bin  models.bin  atlas_blocks.bin
//!     gameplay_assets.bin        -> splash text and gameplay sprite paths
//!     item_render_hints.json     -> ItemModelDispatcher 3D/full-bright hints (exporter sidecar)
//!     assets/minecraft/{textures,models,lang,sounds}/...  recipes/  terrain.tiles  items.tiles
//!     font.txt                   -> FontDefault character table
//!     bg/backgrounds.json  bg/*.png  -> title-screen backgrounds
//!     sounds/                    -> OGG files (JAR + symlinks into Prism resources)
//! ```

use std::path::{Path, PathBuf};

/// Directory under `$XDG_CACHE_HOME/bta-rust/` for this BTA target.
pub(crate) const VERSION_DIR: &str = "v8.0.1";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const READY_STAMP: &str = "ready.stamp";
pub const REGISTRY_JSON: &str = "registry.json";
pub const REGISTRY_BIN: &str = "registry.bin";
pub const MODELS_BIN: &str = "models.bin";
pub(crate) const MODEL_DISPLAY_OVERRIDES: &str = "model_display_overrides.json";
pub const ATLAS_BIN: &str = "atlas_blocks.bin";
pub const UI_ASSETS_BIN: &str = "ui_assets.bin";
pub const GAMEPLAY_ASSETS_BIN: &str = "gameplay_assets.bin";
pub const CURRENT_POINTER: &str = "current";
pub const ASSETS_DIR: &str = "assets/minecraft";
/// Title-screen splash text, relative to the cache directory.
pub const SPLASHES_TXT: &str = "assets/minecraft/textures/gui/title/splashes.txt";
pub const SOUNDS_DIR: &str = "sounds";
/// Exporter sidecar: item id -> `{render_3d, full_bright, is_block}`.
pub const ITEM_HINTS_JSON: &str = "item_render_hints.json";
/// `FontDefault` character table (root of the JAR).
pub const FONT_TXT: &str = "font.txt";
/// Title-screen background index (root of the JAR).
pub const BACKGROUNDS_JSON: &str = "bg/backgrounds.json";
pub const BACKGROUNDS_DIR: &str = "bg";

/// Files (relative to the cache dir) that must exist for a cache to count as complete.
pub const REQUIRED_FILES: &[&str] = &[
    REGISTRY_BIN,
    MODELS_BIN,
    ATLAS_BIN,
    GAMEPLAY_ASSETS_BIN,
    UI_ASSETS_BIN,
    ITEM_HINTS_JSON,
    FONT_TXT,
    BACKGROUNDS_JSON,
    SPLASHES_TXT,
];

/// Version of the binary cache encodings in this crate (bumped whenever a `.bin`
/// layout changes). Recorded in `ready.stamp` next to `PREPARED_SCHEMA_VERSION`.
///
/// * 2: `BlockTextureArray` gained `cmask_bytes`/`emiss_bytes` (mask PNGs are no longer
///   layers); caches gained `font.txt`, `bg/`, and `item_render_hints.json`.
/// * 3: Expanded registry layout and a binary index for splash text and gameplay sprites.
/// * 4: Ordered creative stacks, subtype names, GUI model transforms and full GUI sprite index.
/// * 5: Block break sound names and sound volume/pitch in the registry.
/// * 6: Block animation frame durations and pack-specific texture metadata.
/// * 8: Native sprite extents, packed frames and independently animated masks.
/// * 9: Random frame selection for animated textures.
pub(crate) const CACHE_FORMAT_VERSION: u32 = 9;

/// Exact contents of a valid `ready.stamp`.
pub fn ready_stamp_contents() -> String {
    format!(
        "bta-rust prepared cache\nschema={}\nformat={}\n",
        bta_core::registry::PREPARED_SCHEMA_VERSION,
        CACHE_FORMAT_VERSION
    )
}

/// Cache base under XDG_CACHE_HOME, the user's local data directory on Windows,
/// `~/.cache`, or the temporary directory.
pub(crate) fn cache_base() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(x);
        if p.is_absolute() {
            return p.join("bta-rust");
        }
    }
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        && path.is_absolute()
    {
        return path.join("bta-rust");
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join(".cache").join("bta-rust");
    }
    std::env::temp_dir().join("bta-rust-cache")
}

/// The cache directory for this BTA version.
pub fn version_root() -> PathBuf {
    cache_base().join(VERSION_DIR)
}

/// Resolve the active prepared cache directory under `root` via the `current` pointer.
pub fn current_cache_dir(root: &Path) -> Option<PathBuf> {
    let name = std::fs::read_to_string(root.join(CURRENT_POINTER)).ok()?;
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name.contains("..") {
        return None;
    }
    let dir = root.join(name);
    let stamp = std::fs::read_to_string(dir.join(READY_STAMP)).ok()?;
    (stamp == ready_stamp_contents()).then_some(dir)
}

/// Normalize a texture/model reference to a namespaced id (`block/x` -> `minecraft:block/x`).
pub(crate) fn namespaced(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}
