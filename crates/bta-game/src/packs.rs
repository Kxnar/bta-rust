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

fn holiday_theme(config: &GameConfig) -> Option<&'static str> {
    use chrono::Datelike;
    let date = chrono::Local::now();
    match (
        config.option_switch("holiday_textures", true),
        date.month(),
        date.day(),
    ) {
        (true, 10, 31) => Some("halloween"),
        (true, 12, 20..=26) => Some("xmas"),
        _ => None,
    }
}

/// Load `cache_dir` and apply `config.language` (`I18n.reload`).
pub(crate) fn load_assets(cache_dir: &Path, config: &GameConfig) -> Result<PreparedAssets> {
    let mut assets = PreparedAssets::load(cache_dir)
        .with_context(|| format!("loading prepared assets from {}", cache_dir.display()))?;
    apply_language(&mut assets, &config.language);
    Ok(assets)
}

pub(crate) struct PackSelection {
    pub(crate) assets: PreparedAssets,
    pub(crate) applied: Vec<String>,
    pub(crate) skipped: Vec<String>,
}

pub(crate) fn applied_names(cache: &Path) -> Vec<String> {
    let manifest = std::fs::read(cache.join("overlay.json"))
        .ok()
        .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok());
    manifest
        .as_ref()
        .and_then(|data| data["packs"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|value| value["file"].as_str().map(str::to_owned))
        .collect()
}

pub(crate) fn load_selection(base: &Path, config: &GameConfig) -> Result<PackSelection> {
    load_available_selection(base, config, &available_asset_packs())
}

fn load_available_selection(
    base: &Path,
    config: &GameConfig,
    available: &[AssetPack],
) -> Result<PackSelection> {
    let selected = packs::select_packs(available, &config.asset_packs);
    let mut skipped: Vec<String> = config
        .asset_packs
        .iter()
        .filter(|name| !selected.iter().any(|pack| pack.file_name == **name))
        .cloned()
        .collect();
    let mut theme = holiday_theme(config);
    let load = |selection: &[&AssetPack], theme| {
        let dir = packs::themed_overlay_cache(base, selection, theme)?;
        load_assets(&dir, config)
    };
    if let Ok(assets) = load(&selected, theme) {
        return Ok(PackSelection {
            assets,
            applied: selected.iter().map(|pack| pack.file_name.clone()).collect(),
            skipped,
        });
    }

    // Fault isolation is only needed when the full stack could not load.
    let mut assets = match load(&[], theme) {
        Ok(assets) => assets,
        Err(error) if theme.is_some() => {
            tracing::warn!("holiday textures failed to load: {error:#}");
            theme = None;
            load(&[], theme)?
        }
        Err(error) => return Err(error),
    };
    let mut accepted = Vec::new();
    for pack in selected {
        accepted.push(pack);
        match load(&accepted, theme) {
            Ok(candidate) => assets = candidate,
            Err(error) => {
                tracing::warn!("asset pack {} failed to load: {error:#}", pack.file_name);
                skipped.push(pack.file_name.clone());
                accepted.pop();
            }
        }
    }
    Ok(PackSelection {
        assets,
        applied: accepted
            .into_iter()
            .map(|pack| pack.file_name.clone())
            .collect(),
        skipped,
    })
}

/// Prepared cache `base` with the selected asset packs and language.
pub(crate) fn load_with_packs(base: &Path, config: &GameConfig) -> Result<PreparedAssets> {
    let selection = load_selection(base, config)?;
    if !selection.skipped.is_empty() {
        tracing::warn!("asset packs skipped: {}", selection.skipped.join(", "));
    }
    Ok(selection.assets)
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn unreadable_layer_keeps_the_valid_packs_on_both_sides() {
        let Some(prepared) =
            bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
        else {
            return;
        };
        let root = std::env::temp_dir().join(format!(
            "bta-pack-selection-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let base = root.join("base");
        std::os::unix::fs::symlink(prepared, &base).unwrap();
        let make_pack = |name: &str, resource: &str| {
            let pack = root.join(name);
            let resource = pack.join("assets/minecraft").join(resource);
            std::fs::create_dir_all(resource.parent().unwrap()).unwrap();
            std::fs::write(pack.join("pack.txt"), name).unwrap();
            std::fs::write(resource, name).unwrap();
            AssetPack::open(&pack).unwrap()
        };
        let available = [
            make_pack("lower", "lower.txt"),
            make_pack("invalid", "textures/block"),
            make_pack("upper", "upper.txt"),
        ];
        let config = GameConfig {
            asset_packs: ["lower", "invalid", "upper"].map(str::to_owned).into(),
            extra: [("holiday_textures".to_owned(), 0.0)].into(),
            ..Default::default()
        };
        let selection = load_available_selection(&base, &config, &available).unwrap();
        assert_eq!(selection.applied, ["lower", "upper"]);
        assert_eq!(selection.skipped, ["invalid"]);
        assert_eq!(
            applied_names(&selection.assets.cache_dir),
            selection.applied
        );
        for name in selection.applied {
            let path = selection
                .assets
                .cache_dir
                .join("assets/minecraft")
                .join(format!("{name}.txt"));
            assert_eq!(std::fs::read_to_string(path).unwrap(), name);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
