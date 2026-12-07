//! Prepared-cache layout shared by `bta-prepare` (writer) and `bta-assets` (reader).
//!
//! ```text
//! $XDG_CACHE_HOME/bta-rust/v8.0.1/
//!   current                      -> name of the active <sha256_prefix16> dir
//!   <sha256_prefix16>/
//!     manifest.json  ready.stamp
//!     registry.json  registry.bin  models.bin  atlas_blocks.bin
//!     assets/minecraft/{textures,models,lang,sounds}/...  recipes/  terrain.tiles  items.tiles
//!     sounds/                    -> OGG files (JAR + symlinks into Prism resources)
//! ```

use std::path::{Path, PathBuf};

/// Directory under `$XDG_CACHE_HOME/bta-rust/` for this BTA target.
pub const VERSION_DIR: &str = "v8.0.1";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const READY_STAMP: &str = "ready.stamp";
pub const REGISTRY_JSON: &str = "registry.json";
pub const REGISTRY_BIN: &str = "registry.bin";
pub const MODELS_BIN: &str = "models.bin";
pub const ATLAS_BIN: &str = "atlas_blocks.bin";
pub const CURRENT_POINTER: &str = "current";
pub const ASSETS_DIR: &str = "assets/minecraft";
pub const SOUNDS_DIR: &str = "sounds";

/// Version of the binary cache encodings in this crate (bumped whenever a `.bin`
/// layout changes). Recorded in `ready.stamp` next to `PREPARED_SCHEMA_VERSION`.
pub const CACHE_FORMAT_VERSION: u32 = 1;

/// Exact contents of a valid `ready.stamp`.
pub fn ready_stamp_contents() -> String {
    format!(
        "bta-rust prepared cache\nschema={}\nformat={}\n",
        bta_core::registry::PREPARED_SCHEMA_VERSION,
        CACHE_FORMAT_VERSION
    )
}

/// `$XDG_CACHE_HOME/bta-rust`, falling back to `~/.cache/bta-rust`, then the temp dir.
pub fn cache_base() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(x);
        if p.is_absolute() {
            return p.join("bta-rust");
        }
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join(".cache").join("bta-rust");
    }
    std::env::temp_dir().join("bta-rust-cache")
}

/// `$XDG_CACHE_HOME/bta-rust/v8.0.1`.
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
    dir.join(READY_STAMP).is_file().then_some(dir)
}

/// Normalize a texture/model reference to a namespaced id (`block/x` -> `minecraft:block/x`).
pub fn namespaced(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}
