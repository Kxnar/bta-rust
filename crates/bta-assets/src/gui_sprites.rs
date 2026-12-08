//! Core GUI, HUD, and sky sprites eagerly decoded at startup, plus the lazily loaded
//! title-screen background list (`bg/backgrounds.json`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::RgbaImage;
use crate::font::page_file_name;
use crate::json_util::parse_lenient;

/// Number of `FontDefault` pages (`font_00.png`..`font_0B.png`).
pub(crate) const FONT_PAGE_COUNT: usize = 12;

/// `(field, path relative to textures/)` for every eagerly loaded sprite.
pub const SPRITE_PATHS: &[(&str, &str)] = &[
    ("mclogo", "gui/title/mclogo.png"),
    ("background_dirt", "gui/background.png"),
    ("button", "gui/sprites/widgets/button/button.png"),
    (
        "button_highlighted",
        "gui/sprites/widgets/button/button_highlighted.png",
    ),
    (
        "button_disabled",
        "gui/sprites/widgets/button/button_disabled.png",
    ),
    ("hotbar", "gui/sprites/hud/hotbar.png"),
    ("hotbar_selection", "gui/sprites/hud/hotbar_selection.png"),
    ("hotbar_selector", "gui/sprites/hud/hotbar_selector.png"),
    ("crosshair", "gui/sprites/hud/crosshair.png"),
    ("heart_container", "gui/sprites/hud/heart/container.png"),
    ("heart_full", "gui/sprites/hud/heart/survival/full.png"),
    ("heart_half", "gui/sprites/hud/heart/survival/half.png"),
    ("armor_empty", "gui/sprites/hud/armor_empty.png"),
    ("armor_half", "gui/sprites/hud/armor_half.png"),
    ("armor_full", "gui/sprites/hud/armor_full.png"),
    ("air_full", "gui/sprites/hud/air.png"),
    ("air_pop", "gui/sprites/hud/air_pop.png"),
    ("container_inventory", "gui/container/inventory.png"),
    ("container_crafting", "gui/container/crafting.png"),
    ("container_furnace", "gui/container/furnace.png"),
    ("tooltip_inner", "gui/sprites/tooltip/default/inner.png"),
    ("tooltip_border", "gui/sprites/tooltip/default/border.png"),
    ("sun", "terrain/sun.png"),
    ("moon", "terrain/moon.png"),
    ("clouds", "environment/clouds.png"),
];

/// `gui.scaling` from a sprite's `.png.mcmeta`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteScaling {
    Stretch,
    Tile {
        width: u32,
        height: u32,
    },
    NineSlice {
        width: u32,
        height: u32,
        top: u32,
        left: u32,
        right: u32,
        bottom: u32,
    },
}

/// Art and geometry for a TooltipElement.Style.
#[derive(Clone, Debug)]
pub struct TooltipStyle {
    pub id: String,
    pub translation_key: String,
    /// Left, top, right and bottom padding around the inner sprite.
    pub padding: [f32; 4],
    pub inner: RgbaImage,
    pub border: RgbaImage,
    pub inner_scaling: SpriteScaling,
    pub border_scaling: SpriteScaling,
}

/// Eagerly decoded GUI sprites. A sprite missing from the cache is a 0x0 image and its
/// field name is listed in [`GuiSprites::missing`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GuiSprites {
    #[serde(skip)]
    pub tooltip_styles: Vec<TooltipStyle>,
    pub mclogo: RgbaImage,
    pub(crate) background_dirt: RgbaImage,
    pub button: RgbaImage,
    pub(crate) button_highlighted: RgbaImage,
    pub(crate) button_disabled: RgbaImage,
    pub hotbar: RgbaImage,
    pub(crate) hotbar_selection: RgbaImage,
    pub(crate) hotbar_selector: RgbaImage,
    pub crosshair: RgbaImage,
    pub(crate) heart_container: RgbaImage,
    pub heart_full: RgbaImage,
    pub(crate) heart_half: RgbaImage,
    pub(crate) armor_empty: RgbaImage,
    pub(crate) armor_half: RgbaImage,
    pub(crate) armor_full: RgbaImage,
    pub(crate) air_full: RgbaImage,
    pub(crate) air_pop: RgbaImage,
    pub container_inventory: RgbaImage,
    pub(crate) container_crafting: RgbaImage,
    pub(crate) container_furnace: RgbaImage,
    pub(crate) tooltip_inner: RgbaImage,
    pub tooltip_border: RgbaImage,
    pub sun: RgbaImage,
    pub moon: RgbaImage,
    pub clouds: RgbaImage,
    /// `font_00.png`..`font_0B.png` (index = [`crate::GlyphInfo::page`]).
    pub font_pages: Vec<RgbaImage>,
    /// `.mcmeta` GUI scaling for the button and tooltip sprites, keyed by field name.
    #[serde(skip)]
    pub(crate) scaling: Vec<(&'static str, SpriteScaling)>,
    /// Title-screen backgrounds listed in `bg/backgrounds.json` that exist on disk,
    /// in index order. Decode one with [`GuiSprites::load_title_background`].
    #[serde(skip)]
    pub title_backgrounds: Vec<PathBuf>,
    /// Field names of sprites that were absent or failed to decode.
    pub missing: Vec<String>,
    /// Root for on-demand GUI sheets, widgets and HUD sprites.
    #[serde(skip)]
    pub(crate) gui_dir: PathBuf,
}

/// Field-name dispatch shared by [`GuiSprites::get`] and [`GuiSprites::slot_mut`].
macro_rules! sprite_fields {
    ($s:ident, $key:ident, $($r:tt)+) => {
        Some(match $key {
            "mclogo" => $($r)+ $s.mclogo,
            "background_dirt" => $($r)+ $s.background_dirt,
            "button" => $($r)+ $s.button,
            "button_highlighted" => $($r)+ $s.button_highlighted,
            "button_disabled" => $($r)+ $s.button_disabled,
            "hotbar" => $($r)+ $s.hotbar,
            "hotbar_selection" => $($r)+ $s.hotbar_selection,
            "hotbar_selector" => $($r)+ $s.hotbar_selector,
            "crosshair" => $($r)+ $s.crosshair,
            "heart_container" => $($r)+ $s.heart_container,
            "heart_full" => $($r)+ $s.heart_full,
            "heart_half" => $($r)+ $s.heart_half,
            "armor_empty" => $($r)+ $s.armor_empty,
            "armor_half" => $($r)+ $s.armor_half,
            "armor_full" => $($r)+ $s.armor_full,
            "air_full" => $($r)+ $s.air_full,
            "air_pop" => $($r)+ $s.air_pop,
            "container_inventory" => $($r)+ $s.container_inventory,
            "container_crafting" => $($r)+ $s.container_crafting,
            "container_furnace" => $($r)+ $s.container_furnace,
            "tooltip_inner" => $($r)+ $s.tooltip_inner,
            "tooltip_border" => $($r)+ $s.tooltip_border,
            "sun" => $($r)+ $s.sun,
            "moon" => $($r)+ $s.moon,
            "clouds" => $($r)+ $s.clouds,
            _ => return None,
        })
    };
}

impl GuiSprites {
    /// Load from `<assets>/textures/` and the cache's `bg/` directory.
    pub fn load(textures: &Path, bg_dir: &Path) -> Self {
        let font_dir = textures.join("gui/font/default");
        let font_paths: Vec<(String, PathBuf)> = (0..FONT_PAGE_COUNT)
            .map(|p| {
                let name = page_file_name(p);
                (format!("font/{name}"), font_dir.join(name))
            })
            .collect();
        let jobs: Vec<(String, PathBuf)> = SPRITE_PATHS
            .iter()
            .map(|(k, rel)| (k.to_string(), textures.join(rel)))
            .chain(font_paths)
            .collect();
        let decoded: Vec<Result<RgbaImage>> =
            jobs.par_iter().map(|(_, p)| RgbaImage::load(p)).collect();

        let mut out = Self::default();
        for ((key, path), img) in jobs.into_iter().zip(decoded) {
            let img = img.unwrap_or_else(|e| {
                tracing::warn!("gui sprite {key} ({}): {e:#}", path.display());
                out.missing.push(key.clone());
                RgbaImage::default()
            });
            if key.starts_with("font/") {
                out.font_pages.push(img);
            } else if let Some(slot) = out.slot_mut(&key) {
                *slot = img;
            }
        }
        out.bind_cache(textures, bg_dir);
        out
    }

    /// Rebind paths after publishing a staged cache. Only decoded pixels are serialized.
    pub(crate) fn bind_cache(&mut self, textures: &Path, bg_dir: &Path) {
        self.gui_dir = textures.join("gui");
        self.scaling.clear();
        for (key, rel) in SPRITE_PATHS {
            if !(key.starts_with("button") || key.starts_with("tooltip")) {
                continue;
            }
            let meta = textures.join(format!("{rel}.mcmeta"));
            if let Some(s) = std::fs::read(&meta)
                .ok()
                .and_then(|b| parse_scaling(&b).ok().flatten())
            {
                self.scaling.push((key, s));
            }
        }
        self.tooltip_styles = self.load_tooltip_styles();
        self.title_backgrounds = match title_background_paths(bg_dir) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("title backgrounds: {e:#}");
                Vec::new()
            }
        };
    }

    fn load_tooltip_styles(&self) -> Vec<TooltipStyle> {
        let dir = self.gui_dir.join("sprites/tooltip");
        let json = |path| {
            std::fs::read(path)
                .ok()
                .and_then(|bytes| parse_lenient::<serde_json::Value>(&bytes).ok())
        };
        let list = json(dir.join("styles.json"));
        let mut styles = Vec::new();
        let ids = list
            .as_ref()
            .and_then(|v| v["styles"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str());
        let start_default = list.as_ref().and_then(|v| v["replace"].as_bool()) != Some(true);
        for id in start_default
            .then_some("default")
            .into_iter()
            .chain(ids)
            .chain(["default"])
        {
            if !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                || styles.iter().any(|s: &TooltipStyle| s.id == id)
            {
                continue;
            }
            let path = |part| format!("sprites/tooltip/{id}/{part}.png");
            let load = |part, prepared: &RgbaImage| {
                if id == "default" && prepared.width > 0 {
                    Ok(prepared.clone())
                } else {
                    self.load_sprite(&path(part))
                }
            };
            let (Ok(inner), Ok(border)) = (
                load("inner", &self.tooltip_inner),
                load("border", &self.tooltip_border),
            ) else {
                continue;
            };
            let props = json(dir.join(id).join("properties.json")).unwrap_or_default();
            let padding = &props["padding"];
            let scaling = |part| {
                if id == "default" {
                    self.scaling_of(if part == "inner" {
                        "tooltip_inner"
                    } else {
                        "tooltip_border"
                    })
                } else {
                    self.load_sprite_scaling(&path(part)).ok().flatten()
                }
                .unwrap_or(SpriteScaling::Stretch)
            };
            styles.push(TooltipStyle {
                id: id.to_owned(),
                translation_key: props["key"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("options.tooltipStyle.{id}")),
                padding: ["left", "top", "right", "bottom"].map(|side| {
                    padding
                        .as_i64()
                        .or_else(|| padding.get(side).and_then(|v| v.as_i64()))
                        .unwrap_or(3) as f32
                }),
                inner,
                border,
                inner_scaling: scaling("inner"),
                border_scaling: scaling("border"),
            });
        }
        styles
    }

    /// Decode any prepared GUI texture by its jar-relative path below `textures/gui`,
    /// e.g. `container/creative.png` or `sprites/widgets/switch/switch.png`.
    pub fn load_sprite(&self, rel: &str) -> Result<RgbaImage> {
        RgbaImage::load(&self.sprite_path(rel)?)
    }

    /// Read the jar's nine-slice or tiling metadata for an on-demand widget.
    pub fn load_sprite_scaling(&self, rel: &str) -> Result<Option<SpriteScaling>> {
        let mut path = self.sprite_path(rel)?;
        if let Some(name) = path.file_name() {
            let mut metadata_name = name.to_owned();
            metadata_name.push(".mcmeta");
            path.set_file_name(metadata_name);
        }
        match std::fs::read(path) {
            Ok(bytes) => parse_scaling(&bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn sprite_path(&self, rel: &str) -> Result<PathBuf> {
        let path = Path::new(rel);
        if self.gui_dir.as_os_str().is_empty()
            || !path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            bail!("invalid GUI sprite path {rel}");
        }
        Ok(self.gui_dir.join(path))
    }

    /// Mutable access to a sprite by its field name.
    pub(crate) fn slot_mut(&mut self, key: &str) -> Option<&mut RgbaImage> {
        sprite_fields!(self, key, &mut)
    }

    /// Sprite by field name (e.g. `"hotbar"`).
    pub fn get(&self, key: &str) -> Option<&RgbaImage> {
        sprite_fields!(self, key, &)
    }

    /// GUI scaling of a sprite (button/tooltip), from its `.png.mcmeta`.
    pub fn scaling_of(&self, key: &str) -> Option<SpriteScaling> {
        self.scaling
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, s)| *s)
    }

    /// Decode title background `index` (into [`GuiSprites::title_backgrounds`]).
    pub fn load_title_background(&self, index: usize) -> Result<RgbaImage> {
        let Some(p) = self.title_backgrounds.get(index) else {
            bail!(
                "title background {index} out of range ({} available)",
                self.title_backgrounds.len()
            );
        };
        RgbaImage::load(p)
    }
}

#[derive(Deserialize)]
struct BackgroundIndex {
    #[serde(default)]
    backgrounds: Vec<String>,
}

/// Paths of the title backgrounds listed in `<bg_dir>/backgrounds.json` that exist.
pub(crate) fn title_background_paths(bg_dir: &Path) -> Result<Vec<PathBuf>> {
    let index = bg_dir.join("backgrounds.json");
    let bytes = std::fs::read(&index).with_context(|| format!("reading {}", index.display()))?;
    let idx: BackgroundIndex =
        parse_lenient(&bytes).with_context(|| format!("parsing {}", index.display()))?;
    Ok(idx
        .backgrounds
        .iter()
        .filter(|n| !n.is_empty() && !n.contains("..") && !n.contains('/') && !n.contains('\\'))
        .map(|n| bg_dir.join(format!("{n}.png")))
        .filter(|p| p.is_file())
        .collect())
}

fn parse_scaling(bytes: &[u8]) -> Result<Option<SpriteScaling>> {
    let v: serde_json::Value = parse_lenient(bytes)?;
    let Some(s) = v.pointer("/gui/scaling") else {
        return Ok(None);
    };
    let u = |k: &str| s.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let (width, height) = (u("width"), u("height"));
    Ok(Some(match s.get("type").and_then(|t| t.as_str()) {
        Some("tile") => SpriteScaling::Tile { width, height },
        Some("nine_slice") => {
            let b = s.get("border");
            let side = |k: &str| match b {
                Some(serde_json::Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
                Some(o) => o.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                None => 0,
            };
            SpriteScaling::NineSlice {
                width,
                height,
                top: side("top"),
                left: side("left"),
                right: side("right"),
                bottom: side("bottom"),
            }
        }
        _ => SpriteScaling::Stretch,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_forms() {
        let n = br#"{"gui":{"scaling":{"type":"nine_slice","width":200,"height":20,
            "border":{"top":2,"left":2,"right":2,"bottom":3}}}}"#;
        assert_eq!(
            parse_scaling(n).unwrap(),
            Some(SpriteScaling::NineSlice {
                width: 200,
                height: 20,
                top: 2,
                left: 2,
                right: 2,
                bottom: 3
            })
        );
        let u = br#"{"gui":{"scaling":{"type":"nine_slice","width":25,"height":25,"border":3}}}"#;
        assert!(matches!(
            parse_scaling(u).unwrap(),
            Some(SpriteScaling::NineSlice {
                top: 3,
                bottom: 3,
                ..
            })
        ));
        let t = br#"{"gui":{"scaling":{"type":"tile","width":8,"height":8}}}"#;
        assert_eq!(
            parse_scaling(t).unwrap(),
            Some(SpriteScaling::Tile {
                width: 8,
                height: 8
            })
        );
        assert_eq!(parse_scaling(b"{}").unwrap(), None);
    }

    #[test]
    fn background_index_is_lenient_and_filtered() {
        let dir = std::env::temp_dir().join(format!("bta-assets-bg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("backgrounds.json"),
            r#"{"replace": false, "backgrounds": ["a_0", "missing", "../evil", "b_1",]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("a_0.png"), b"x").unwrap();
        std::fs::write(dir.join("b_1.png"), b"x").unwrap();
        let p = title_background_paths(&dir).unwrap();
        assert_eq!(p, vec![dir.join("a_0.png"), dir.join("b_1.png")]);
        let sprites = GuiSprites {
            title_backgrounds: p,
            ..Default::default()
        };
        assert!(sprites.load_title_background(5).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_sprite_path_has_a_field() {
        let mut s = GuiSprites::default();
        for (k, _) in SPRITE_PATHS {
            assert!(s.slot_mut(k).is_some(), "{k}");
            assert!(s.get(k).is_some(), "{k}");
        }
        assert!(s.get("nope").is_none());
    }
}
