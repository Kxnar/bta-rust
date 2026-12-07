//! Fast warm loader for prepared BTA 8.0.1 assets, texture arrays, models, lang, and colormaps.
//!
//! `bta-prepare` writes the cache (see [`paths`]); this crate reads it. Heavy work
//! (registry export, model resolution, atlas baking) happens once at prepare time,
//! so a warm [`PreparedAssets::load`] is a handful of `bincode` reads plus a few
//! small PNG decodes.

pub mod atlas;
pub mod colormap;
pub mod entity_geo;
pub mod font;
pub mod gui_sprites;
pub mod item_hints;
pub mod json_util;
pub mod lang;
pub mod models;
pub mod paths;
pub mod sounds;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use bta_core::registry::{
    PREPARED_SCHEMA_VERSION, PreparedManifest, RegistryBundle, ResolvedBlockModel,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use atlas::{BlockTextureArray, RgbaImage};
pub use colormap::{Colormap, Colormaps};
pub use entity_geo::{CubeUv, EntityBone, EntityCube, EntityGeoLibrary, EntityModel};
pub use font::{FontMetrics, GlyphInfo};
pub use gui_sprites::{GuiSprites, SpriteScaling};
pub use item_hints::{ItemRenderHint, ItemRenderHints};
pub use lang::Lang;
pub use models::{Archetype, BakedModel, BlockVisual, BlockVisualLookup, ModelLibrary, TintSource};
pub use sounds::SoundIndex;

/// GUI/font textures eagerly loaded at startup if present (relative to `textures/gui/`).
/// BTA 8 replaced the Beta `gui.png`/`icons.png` sheets with sprite atlases; the legacy
/// names are kept so packs that still ship them work.
pub const EAGER_GUI_TEXTURES: &[&str] = &[
    "background.png",
    "font/default/font_00.png",
    "ascii.png",
    "gui.png",
    "icons.png",
    "widgets.png",
];

type SideAssets = (
    GameplayAssetsIndex,
    Colormaps,
    BTreeMap<String, RgbaImage>,
    Duration,
);

type UiAssets = (
    FontMetrics,
    GuiSprites,
    EntityGeoLibrary,
    ItemRenderHints,
    Duration,
);

/// Local binary index for gameplay sprites and title splash text.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct GameplayAssetsIndex {
    #[serde(default)]
    pub splashes: Vec<String>,
    #[serde(default)]
    pub sprites: BTreeSet<String>,
    pub lang: Lang,
    pub sounds: SoundIndex,
    pub colormaps: BTreeMap<String, RgbaImage>,
}

/// Everything the game needs from a prepared cache.
#[derive(Debug)]
pub struct PreparedAssets {
    pub cache_dir: PathBuf,
    pub manifest: PreparedManifest,
    pub registry: RegistryBundle,
    pub models: BTreeMap<String, ResolvedBlockModel>,
    pub atlas: BlockTextureArray,
    pub visuals: BlockVisualLookup,
    pub lang: Lang,
    pub sounds: SoundIndex,
    pub colormaps: Colormaps,
    /// Keyed by path relative to `textures/gui/` (e.g. `"background.png"`).
    pub gui: BTreeMap<String, RgbaImage>,
    /// `FontDefault` glyph metrics (`font.txt` + `glyph_sizes.bin`).
    pub font: FontMetrics,
    /// Core GUI/HUD/sky sprites, font pages, and the title background list.
    pub gui_sprites: GuiSprites,
    /// Entity `.geo.json` models and primary mob textures.
    pub entity_geo: EntityGeoLibrary,
    /// `ItemModelDispatcher` render hints.
    pub item_hints: ItemRenderHints,
    /// Title splash lines in JAR order.
    pub splashes: Vec<String>,
    /// Paths relative to `textures/`. Decode one with [`Self::load_texture`].
    pub gameplay_sprites: BTreeSet<String>,
    pub timings: LoadTimings,
}

#[derive(Debug, Clone, Default)]
pub struct LoadTimings {
    pub binaries: Duration,
    pub side_assets: Duration,
    pub visuals: Duration,
    /// Font, GUI sprites, entity models, and item hints (runs concurrently).
    pub ui_assets: Duration,
    pub total: Duration,
    /// True if `atlas_blocks.bin` was missing and the atlas was baked on demand.
    pub atlas_baked_on_demand: bool,
}

impl PreparedAssets {
    /// Load the active cache under `$XDG_CACHE_HOME/bta-rust/v8.0.1/` (via the `current` pointer).
    pub fn load_default() -> Result<Self> {
        let root = paths::version_root();
        let dir = paths::current_cache_dir(&root).with_context(|| {
            format!(
                "no prepared BTA 8.0.1 cache under {} (run `bta-prepare` first)",
                root.display()
            )
        })?;
        Self::load(&dir)
    }

    /// Load a specific prepared cache directory (`.../v8.0.1/<sha256_prefix16>/`).
    pub fn load(cache_dir: &Path) -> Result<Self> {
        let t0 = Instant::now();
        let cache_dir = cache_dir.to_path_buf();
        let stamp = std::fs::read_to_string(cache_dir.join(paths::READY_STAMP))
            .with_context(|| format!("{} is not a ready prepared cache", cache_dir.display()))?;
        if stamp != paths::ready_stamp_contents() {
            bail!(
                "prepared cache {} has an incompatible format; re-run prepare",
                cache_dir.display()
            );
        }
        let manifest: PreparedManifest =
            serde_json::from_slice(&std::fs::read(cache_dir.join(paths::MANIFEST_FILE))?)
                .context("parsing manifest.json")?;
        if manifest.schema_version != PREPARED_SCHEMA_VERSION {
            bail!(
                "prepared cache schema {} != expected {}",
                manifest.schema_version,
                PREPARED_SCHEMA_VERSION
            );
        }
        let assets = cache_dir.join(paths::ASSETS_DIR);

        let mut timings = LoadTimings::default();
        // Large binaries and small side assets load concurrently.
        let (bins, side, ui) = std::thread::scope(|s| {
            let reg = s.spawn(|| read_bin::<RegistryBundle>(&cache_dir.join(paths::REGISTRY_BIN)));
            let mdl = s.spawn(|| {
                read_bin::<BTreeMap<String, ResolvedBlockModel>>(&cache_dir.join(paths::MODELS_BIN))
            });
            let atl = s.spawn(|| -> Result<(BlockTextureArray, bool)> {
                let p = cache_dir.join(paths::ATLAS_BIN);
                if p.is_file() {
                    Ok((read_bin(&p)?, false))
                } else {
                    Ok((
                        atlas::bake_block_atlas(&assets.join("textures/block"))?,
                        true,
                    ))
                }
            });
            let side = s.spawn(|| -> Result<SideAssets> {
                let t = Instant::now();
                let mut gameplay: GameplayAssetsIndex =
                    read_bin(&cache_dir.join(paths::GAMEPLAY_ASSETS_BIN))?;
                gameplay.sounds.roots =
                    vec![cache_dir.join(paths::SOUNDS_DIR), assets.join("sounds")];
                let colormaps = Colormaps::from_images(std::mem::take(&mut gameplay.colormaps));
                let gui = load_gui(&assets.join("textures/gui"));
                Ok((gameplay, colormaps, gui, t.elapsed()))
            });
            let ui = s.spawn(|| -> Result<UiAssets> {
                let t = Instant::now();
                let textures = assets.join("textures");
                let font = FontMetrics::load(
                    &cache_dir.join(paths::FONT_TXT),
                    &textures.join("gui/font/default"),
                )
                .unwrap_or_else(|e| {
                    tracing::warn!("font metrics: {e:#}");
                    FontMetrics::default()
                });
                let (mut sprites, geo): (GuiSprites, EntityGeoLibrary) =
                    read_bin(&cache_dir.join(paths::UI_ASSETS_BIN))?;
                sprites.bind_cache(&textures, &cache_dir.join(paths::BACKGROUNDS_DIR));
                let hints = ItemRenderHints::load(&cache_dir.join(paths::ITEM_HINTS_JSON))
                    .unwrap_or_else(|e| {
                        tracing::warn!("item render hints: {e:#}");
                        ItemRenderHints::default()
                    });
                Ok((font, sprites, geo, hints, t.elapsed()))
            });
            let bins = (|| -> Result<_> {
                let r = reg
                    .join()
                    .map_err(|_| anyhow::anyhow!("registry loader panicked"))??;
                let m = mdl
                    .join()
                    .map_err(|_| anyhow::anyhow!("model loader panicked"))??;
                let a = atl
                    .join()
                    .map_err(|_| anyhow::anyhow!("atlas loader panicked"))??;
                Ok((r, m, a))
            })();
            let side = side
                .join()
                .map_err(|_| anyhow::anyhow!("side asset loader panicked"))
                .and_then(|r| r);
            let ui = ui
                .join()
                .map_err(|_| anyhow::anyhow!("ui asset loader panicked"));
            (bins, side, ui)
        });
        let (registry, models, (atlas, baked)) = bins?;
        let (gameplay, colormaps, gui, side_time) = side?;
        let (font, gui_sprites, entity_geo, item_hints, ui_time) = ui??;
        timings.ui_assets = ui_time;
        timings.binaries = t0.elapsed();
        timings.side_assets = side_time;
        timings.atlas_baked_on_demand = baked;

        let tv = Instant::now();
        let visuals = BlockVisualLookup::build(&registry, &models, &atlas);
        timings.visuals = tv.elapsed();
        timings.total = t0.elapsed();
        tracing::info!(
            "loaded prepared BTA assets from {} in {:.1}ms ({} blocks, {} layers)",
            cache_dir.display(),
            timings.total.as_secs_f64() * 1e3,
            registry.blocks.len(),
            atlas.layers
        );
        Ok(Self {
            cache_dir,
            manifest,
            registry,
            models,
            atlas,
            visuals,
            lang: gameplay.lang,
            sounds: gameplay.sounds,
            colormaps,
            gui,
            font,
            gui_sprites,
            entity_geo,
            item_hints,
            splashes: gameplay.splashes,
            gameplay_sprites: gameplay.sprites,
            timings,
        })
    }

    /// Item renders as a 3D block model (`ItemModelBlock` + `shouldItemRender3d`).
    pub fn item_is_render_3d(&self, item_id: u16) -> bool {
        self.item_hints.is_render_3d(item_id)
    }

    /// Geometry and atlas faces for a GUI stack that BTA renders as a block.
    /// The baked Dragonfly cuboids can be retrieved with `visuals.model(visual)`.
    pub fn item_block_visual(&self, item_id: u16, meta: i16) -> Option<&BlockVisual> {
        if !self.item_is_render_3d(item_id) {
            return None;
        }
        let i = self
            .registry
            .items
            .binary_search_by_key(&item_id, |item| item.id)
            .ok()?;
        let block = self.registry.items[i].block_id?;
        Some(self.visuals.get(block.into(), meta as u8))
    }

    /// Item renders full-bright (`ItemModelStandard.itemfullBright`).
    pub fn item_is_fullbright(&self, item_id: u16) -> bool {
        self.item_hints.is_fullbright(item_id)
    }

    /// Load any texture under `textures/` on demand (e.g. `"gui/container/crafting.png"`).
    pub fn load_texture(&self, rel: &str) -> Result<RgbaImage> {
        if rel.contains("..") {
            bail!("invalid texture path {rel}");
        }
        RgbaImage::load(
            &self
                .cache_dir
                .join(paths::ASSETS_DIR)
                .join("textures")
                .join(rel),
        )
    }

    pub fn block_by_name(&self, namespace_id: &str) -> Option<&bta_core::registry::BlockDef> {
        let id = paths::namespaced(namespace_id);
        self.registry.blocks.iter().find(|b| b.namespace_id == id)
    }
}

fn load_gui(gui_dir: &Path) -> BTreeMap<String, RgbaImage> {
    EAGER_GUI_TEXTURES
        .iter()
        .filter_map(|rel| {
            let p = gui_dir.join(rel);
            if !p.is_file() {
                return None;
            }
            match RgbaImage::load(&p) {
                Ok(img) => Some((rel.to_string(), img)),
                Err(e) => {
                    tracing::warn!("gui texture {rel}: {e:#}");
                    None
                }
            }
        })
        .collect()
}

/// Read a `bincode` file.
pub fn read_bin<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    bincode::deserialize(&bytes).with_context(|| format!("decoding {}", path.display()))
}

/// Write a `bincode` file atomically (temp file + rename).
pub fn write_bin<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes =
        bincode::serialize(value).with_context(|| format!("encoding {}", path.display()))?;
    write_atomic(path, &bytes)
}

/// Atomic file write: `<path>.tmp` then rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .with_context(|| format!("renaming {} -> {}", tmp.display(), path.display()))?;
    Ok(())
}
