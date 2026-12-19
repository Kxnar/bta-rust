//! Fast warm loader for prepared BTA 8.0.1 assets, texture arrays, models, lang, and colormaps.
//!
//! `bta-prepare` writes the cache (see [`paths`]); this crate reads it. Heavy work
//! (registry export, model resolution, atlas baking) happens once at prepare time,
//! so a warm [`PreparedAssets::load`] is a handful of `bincode` reads plus a few
//! small PNG decodes.

pub mod atlas;
pub(crate) mod colormap;
pub mod entity_geo;
pub(crate) mod font;
pub mod gui_sprites;
pub(crate) mod item_hints;
pub(crate) mod json_util;
pub mod lang;
pub mod models;
pub mod packs;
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
/// Sign picture IDs in BTA's saved `EnumSignPicture` order.
pub const SIGN_PICTURES: [&str; 45] = [
    "none",
    "arrow_right",
    "arrow_left",
    "arrow_down",
    "arrow_up",
    "caution",
    "mobs",
    "trees",
    "chest",
    "pickaxe",
    "wolf",
    "sword",
    "hoe",
    "axe",
    "shovel",
    "bowl",
    "tnt",
    "mob_farm",
    "mine",
    "redstone",
    "farm",
    "barricade",
    "question_mark",
    "face_smile",
    "face_sad",
    "face_crying",
    "face_gasp",
    "face_thinking",
    "face_confused",
    "big_sign",
    "mob_zombie",
    "mob_skeleton",
    "mob_creeper",
    "one_player",
    "two_players",
    "three_players",
    "cross",
    "craft",
    "afk",
    "brb",
    "heart",
    "arrows_left_right",
    "arrows_up_down",
    "check",
    "exit",
];

/// Painted sign textures in block metadata order.
pub const SIGN_BOARD_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "lightblue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "silver",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

pub use colormap::{Colormap, Colormaps};
pub use entity_geo::{CubeUv, EntityBone, EntityCube, EntityGeoLibrary, EntityModel};
pub use font::{FontChoice, FontMetrics, GlyphInfo};
pub use gui_sprites::{GuiSprites, SpriteScaling, TooltipStyle};
pub use item_hints::{ItemRenderHint, ItemRenderHints};
pub use lang::Lang;
pub use models::{Archetype, BakedModel, BlockVisual, BlockVisualLookup, ModelLibrary, TintSource};
pub use sounds::SoundIndex;

/// GUI/font textures eagerly loaded at startup if present (relative to `textures/gui/`).
/// BTA 8 replaced the Beta `gui.png`/`icons.png` sheets with sprite atlases; the legacy
/// names are kept so packs that still ship them work.
pub(crate) const EAGER_GUI_TEXTURES: &[&str] = &[
    "background.png",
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
    pub chat_colors: [[u8; 4]; 16],
    pub portal_colors: [[u8; 4]; 16],
    pub sign_colors: [[u8; 4]; 16],
    pub cache_dir: PathBuf,
    pub manifest: PreparedManifest,
    pub registry: RegistryBundle,
    pub atlas: BlockTextureArray,
    pub visuals: BlockVisualLookup,
    pub lang: Lang,
    pub sounds: SoundIndex,
    pub colormaps: Colormaps,
    /// Keyed by path relative to `textures/gui/` (e.g. `"background.png"`).
    pub gui: BTreeMap<String, RgbaImage>,
    /// `FontDefault` glyph metrics (`font.txt` + `glyph_sizes.bin`).
    pub font: FontMetrics,
    alternate_fonts: std::sync::OnceLock<(font::AlternateFonts, Vec<RgbaImage>)>,
    /// Core GUI/HUD/sky sprites, font pages, and the title background list.
    pub gui_sprites: GuiSprites,
    /// Entity `.geo.json` models and primary mob textures.
    pub entity_geo: EntityGeoLibrary,
    /// `ItemModelDispatcher` render hints.
    pub item_hints: ItemRenderHints,
    model_display_overrides: models::ModelDisplayOverrides,
    /// Filled by its own thread, so that no frame and no load waits for the JSON files.
    model_extras: std::sync::Arc<std::sync::OnceLock<models::BlockModelExtras>>,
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
                "no prepared BTA 8.0.1 cache under {} (run `bta-rust prepare` first)",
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
                if let Some(resources) = &manifest.resources_dir {
                    gameplay
                        .sounds
                        .roots
                        .push(Path::new(resources).join("minecraft/sounds"));
                }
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
        let (gameplay, colormaps, mut gui, side_time) = side?;
        let (font, gui_sprites, entity_geo, item_hints, ui_time) = ui??;
        const FIRST_FONT_PAGE: &str = "font/default/font_00.png";
        let first_page = gui_sprites
            .font_pages
            .first()
            .filter(|page| page.width > 0)
            .cloned()
            .or_else(|| RgbaImage::load(&assets.join("textures/gui").join(FIRST_FONT_PAGE)).ok());
        if let Some(page) = first_page {
            gui.insert(FIRST_FONT_PAGE.to_owned(), page);
        }
        timings.ui_assets = ui_time;
        timings.binaries = t0.elapsed();
        timings.side_assets = side_time;
        timings.atlas_baked_on_demand = baked;

        let tv = Instant::now();
        let visuals = BlockVisualLookup::build(&registry, &models, &atlas);
        let model_display_overrides =
            match std::fs::read(cache_dir.join(paths::MODEL_DISPLAY_OVERRIDES)) {
                Ok(bytes) => {
                    serde_json::from_slice(&bytes).context("reading pack model display poses")?
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
                Err(error) => return Err(error).context("reading pack model display poses"),
            };
        let model_extras = std::sync::Arc::<std::sync::OnceLock<_>>::default();
        {
            let (cell, dir) = (model_extras.clone(), assets.join("models"));
            let bindings = registry.block_models.clone();
            std::thread::spawn(move || {
                cell.get_or_init(|| match ModelLibrary::load_dir(&dir) {
                    Ok(library) => library.extras(&bindings),
                    Err(error) => {
                        tracing::warn!("block model overlays and poses: {error:#}");
                        models::BlockModelExtras::default()
                    }
                });
            });
        }
        timings.visuals = tv.elapsed();
        timings.total = t0.elapsed();
        tracing::info!(
            "loaded prepared BTA assets from {} in {:.1}ms ({} blocks, {} layers)",
            cache_dir.display(),
            timings.total.as_secs_f64() * 1e3,
            registry.blocks.len(),
            atlas.layers
        );
        let mut assets = Self {
            chat_colors: [[255; 4]; 16],
            portal_colors: [[255; 4]; 16],
            sign_colors: [[0, 0, 0, 255]; 16],
            cache_dir,
            manifest,
            registry,
            atlas,
            visuals,
            lang: gameplay.lang,
            sounds: gameplay.sounds,
            colormaps,
            gui,
            font,
            alternate_fonts: Default::default(),
            gui_sprites,
            entity_geo,
            item_hints,
            model_display_overrides,
            model_extras,
            splashes: gameplay.splashes,
            gameplay_sprites: gameplay.sprites,
            timings,
        };
        if let Ok(colors) = assets.color_palette("misc/colors_chat.png") {
            assets.chat_colors = colors;
        }
        if let Ok(colors) = assets.color_palette("misc/colors_signs.png") {
            assets.sign_colors = colors;
        }
        if let Ok(colors) = assets.color_palette("misc/colors_portal.png") {
            assets.portal_colors = colors;
        }
        Ok(assets)
    }

    /// BlockColorCustom.getFallbackColor uses the default colormap at (1.0, 0.7).
    /// Applied to the foliage sprite when shown as an item instead of in the world.
    pub fn flat_plant_item_color(&self, id: u16) -> [u8; 4] {
        if self.visuals.get(usize::from(id), 0).tint != TintSource::Grass {
            return [255; 4];
        }
        self.colormaps
            .get("grass", "default")
            .map_or([255; 4], |map| {
                let c = map.sample(1.0, 0.7);
                [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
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

    /// A pack model uses its resolved display pose or the identity pose.
    pub fn pack_block_display(
        &self,
        visual: &BlockVisual,
        context: &str,
    ) -> Option<models::ModelDisplayPos> {
        let model = self.visuals.model(visual)?;
        let display = self.model_display_overrides.get(&model.id)?;
        Some(display.get(context).copied().unwrap_or_default())
    }

    /// GUI pose for a JSON block model: pack override, otherwise the item
    /// `gui` transform exported from `ItemModelBlock.getDisplayPos("gui")`.
    pub fn block_gui_display(
        &self,
        visual: &BlockVisual,
        block_id: u16,
    ) -> Option<models::ModelDisplayPos> {
        if let Some(pose) = self.pack_block_display(visual, "gui") {
            return Some(pose);
        }
        self.visuals.model(visual)?;
        if let Some(transform) = self
            .registry
            .item_models
            .iter()
            .find(|model| model.item_id == block_id)
            .and_then(|model| model.gui_transform.as_ref())
        {
            return Some(models::ModelDisplayPos {
                // The exporter stores `DisplayPos` translations, already divided by 16.
                translation: transform.translation.map(|value| value * 16.),
                rotation: transform.rotation,
                scale: transform.scale,
            });
        }
        Some(models::ModelDisplayPos {
            rotation: [30., 225., 0.],
            scale: [0.625; 3],
            ..Default::default()
        })
    }

    fn model_extras(&self) -> &models::BlockModelExtras {
        self.model_extras.wait()
    }

    /// MODEL-14: how `ItemModelBlock` holds a 3D block in the right or left hand.
    pub fn third_person_block(&self, block: u16, left_handed: bool) -> models::ModelDisplayPos {
        self.model_extras()
            .third_person
            .get(&block)
            .map_or(models::THIRD_PERSON_BLOCK, |poses| {
                poses[usize::from(left_handed)]
            })
    }

    /// MODEL-10: `BlockModel.getOverlayTexture`, the north side or a JSON model's
    /// `overlay` texture, as an atlas layer.
    pub fn block_overlay_layer(&self, block: u16, meta: u8) -> Option<u16> {
        let visual = self.visuals.get(block.into(), meta);
        let layer = match self.visuals.model(visual) {
            None => visual.side_layers[2],
            Some(model) => {
                let name = self.model_extras().overlays.get(&model.id)?;
                self.atlas.layer(name)
            }
        };
        (layer != atlas::MISSING_LAYER).then_some(layer)
    }

    /// Item renders full-bright (`ItemModelStandard.itemfullBright`).
    pub fn item_is_fullbright(&self, item_id: u16) -> bool {
        self.item_hints.is_fullbright(item_id)
    }

    /// Read a sixteen-entry horizontal BTA palette (Colors.fillColorArray).
    pub fn color_palette(&self, path: &str) -> Result<[[u8; 4]; 16]> {
        let image = self.load_texture(path)?;
        anyhow::ensure!(
            (image.width, image.height) == (16, 1),
            "invalid palette dimensions for {path}"
        );
        let mut colors = [[255; 4]; 16];
        for (out, rgba) in colors.iter_mut().zip(image.rgba.as_chunks::<4>().0) {
            out.copy_from_slice(rgba);
        }
        Ok(colors)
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

    fn alternate_fonts(&self) -> &(font::AlternateFonts, Vec<RgbaImage>) {
        self.alternate_fonts.get_or_init(|| {
            font::AlternateFonts::load(
                &self
                    .cache_dir
                    .join(paths::ASSETS_DIR)
                    .join("textures/gui/font"),
                self.gui_sprites.font_pages.len(),
            )
        })
    }

    /// Complete GPU layer order, including the optional monospace and Unicode faces.
    pub fn font_texture_pages(&self) -> Vec<&RgbaImage> {
        self.gui_sprites
            .font_pages
            .iter()
            .chain(&self.alternate_fonts().1)
            .collect()
    }

    pub fn font_glyph(&self, font: FontChoice, ch: char) -> Option<GlyphInfo> {
        if font == FontChoice::Default
            && let Some(glyph) = self.font.glyph(ch)
        {
            return Some(glyph);
        }
        self.alternate_fonts().0.glyph(&self.font, font, ch)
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
