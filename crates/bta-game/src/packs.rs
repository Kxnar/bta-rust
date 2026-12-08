//! Asset and language packs for the graphical client: the `texturepacks/` and
//! `languages/` folders under the data directory, and loading the prepared cache
//! with the selected packs layered over it (see [`bta_assets::packs`]).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bta_assets::PreparedAssets;
use bta_assets::packs::{self, AssetPack};

use crate::config::{GameConfig, data_dir};

/// `<data dir>/texturepacks` (`TexturePackList` creates it on startup).
pub(crate) fn asset_pack_dir() -> PathBuf {
    let d = data_dir().join("texturepacks");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// `<data dir>/languages` (`I18n` creates it on startup).
pub(crate) fn language_dir() -> PathBuf {
    let d = data_dir().join("languages");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Every asset pack in [`asset_pack_dir`].
pub(crate) fn available_asset_packs() -> Vec<AssetPack> {
    packs::scan_asset_packs(&asset_pack_dir())
}

/// Cache directory for the packs `config` selects over the prepared cache `base`:
/// `base` itself without packs, or when the overlay cannot be built.
pub(crate) fn cache_dir_for(base: &Path, config: &GameConfig) -> PathBuf {
    let available = available_asset_packs();
    let selected = packs::select_packs(&available, &config.asset_packs);
    use chrono::Datelike;
    let date = chrono::Local::now();
    let theme = match (
        config.option_switch("holiday_textures", true),
        date.month(),
        date.day(),
    ) {
        (true, 10, 31) => Some("halloween"),
        (true, 12, 20..=26) => Some("xmas"),
        _ => None,
    };
    match packs::themed_overlay_cache(base, &selected, theme) {
        Ok(dir) => dir,
        Err(e) => {
            tracing::warn!("asset packs unavailable, using the default pack: {e:#}");
            base.to_path_buf()
        }
    }
}

/// Load `cache_dir` and apply `config.language` (`I18n.reload`).
pub(crate) fn load_assets(cache_dir: &Path, config: &GameConfig) -> Result<PreparedAssets> {
    let mut assets = PreparedAssets::load(cache_dir)
        .with_context(|| format!("loading prepared assets from {}", cache_dir.display()))?;
    apply_language(&mut assets, &config.language);
    Ok(assets)
}

/// Prepared cache `base` with the selected asset packs and language. A broken
/// overlay falls back to the plain prepared cache.
pub(crate) fn load_with_packs(base: &Path, config: &GameConfig) -> Result<PreparedAssets> {
    let dir = cache_dir_for(base, config);
    match load_assets(&dir, config) {
        Err(e) if dir != base => {
            tracing::warn!("asset pack overlay failed to load, using the default pack: {e:#}");
            load_assets(base, config)
        }
        r => r,
    }
}

fn apply_language(assets: &mut PreparedAssets, id: &str) {
    let lang = packs::find_language(&language_dir(), id);
    if lang.is_default() {
        return;
    }
    match lang.apply(&assets.lang) {
        Ok(l) => {
            tracing::info!("language {} ({} keys)", lang.display_name(), l.len());
            assets.lang = l;
        }
        Err(e) => tracing::warn!("language pack {}: {e:#}", lang.id),
    }
}
