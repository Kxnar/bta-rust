//! BTA biome colormaps (`textures/colormap/<name>/<variant>.png`).
//!
//! Lookup follows the BTA/Beta formula on a 256x256 grid:
//! `x = (255 * (1 - T)) as usize`, `y = (255 * (1 - H * T)) as usize` with `T, H`
//! clamped to `[0, 1]`. Smaller maps (BTA ships several 1x1/16x16 seasonal maps)
//! are sampled proportionally.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

use crate::atlas::RgbaImage;

#[derive(Debug, Clone)]
pub struct Colormap {
    pub width: u32,
    pub height: u32,
    /// `0xRRGGBB` per pixel, row-major.
    pub pixels: Vec<u32>,
}

impl Colormap {
    pub fn from_image(img: &RgbaImage) -> Self {
        let pixels = img
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32)
            .collect();
        Self {
            width: img.width.max(1),
            height: img.height.max(1),
            pixels,
        }
    }

    /// Grid coordinates on the canonical 256x256 map.
    #[inline]
    pub fn grid_coords(temperature: f64, humidity: f64) -> (usize, usize) {
        let t = temperature.clamp(0.0, 1.0);
        let h = humidity.clamp(0.0, 1.0);
        let x = (255.0 * (1.0 - t)) as usize;
        let y = (255.0 * (1.0 - h * t)) as usize;
        (x, y)
    }

    /// Colour (`0xRRGGBB`) for a temperature/humidity pair.
    #[inline]
    pub fn sample(&self, temperature: f64, humidity: f64) -> u32 {
        let (x, y) = Self::grid_coords(temperature, humidity);
        let (w, h) = (self.width as usize, self.height as usize);
        let (px, py) = if w == 256 && h == 256 {
            (x, y)
        } else {
            (x * w / 256, y * h / 256)
        };
        self.pixels
            .get(py.min(h - 1) * w + px.min(w - 1))
            .copied()
            .unwrap_or(0xFF_FF_FF)
    }
}

/// All colormaps keyed `"<name>/<variant>"`, e.g. `"grass/default"`, `"oak/overworld_fall"`.
#[derive(Debug, Clone, Default)]
pub struct Colormaps {
    pub maps: BTreeMap<String, Colormap>,
}

impl Colormaps {
    /// Load every PNG under `<colormap_dir>/<name>/<variant>.png`.
    pub fn load_dir(colormap_dir: &Path) -> Result<Self> {
        Ok(Self::from_images(Self::decode_dir(colormap_dir)?))
    }

    pub fn from_images(images: BTreeMap<String, RgbaImage>) -> Self {
        Self {
            maps: images
                .into_iter()
                .map(|(k, v)| (k, Colormap::from_image(&v)))
                .collect(),
        }
    }

    /// Decode seasonal maps once when preparing the local binary cache.
    pub fn decode_dir(colormap_dir: &Path) -> Result<BTreeMap<String, RgbaImage>> {
        let mut maps = BTreeMap::new();
        if !colormap_dir.is_dir() {
            return Ok(maps);
        }
        for entry in std::fs::read_dir(colormap_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            for f in std::fs::read_dir(entry.path())? {
                let p = f?.path();
                if p.extension().is_none_or(|e| e != "png") {
                    continue;
                }
                let Some(variant) = p.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                    continue;
                };
                match RgbaImage::load(&p) {
                    Ok(img) => {
                        maps.insert(format!("{name}/{variant}"), img);
                    }
                    Err(e) => tracing::warn!("colormap {}: {e:#}", p.display()),
                }
            }
        }
        Ok(maps)
    }

    /// `name/variant`, falling back to `name/default`.
    pub fn get(&self, name: &str, variant: &str) -> Option<&Colormap> {
        self.maps
            .get(&format!("{name}/{variant}"))
            .or_else(|| self.maps.get(&format!("{name}/default")))
    }

    pub fn grass(&self) -> Option<&Colormap> {
        self.get("grass", "default")
    }

    /// Generic foliage (BTA's oak colormap).
    pub fn foliage(&self) -> Option<&Colormap> {
        self.get("oak", "default")
    }

    pub fn water(&self) -> Option<&Colormap> {
        self.get("water", "default")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient() -> Colormap {
        // pixel(x, y) = x << 8 | y, so lookups reveal the chosen coordinates.
        let mut pixels = Vec::with_capacity(256 * 256);
        for y in 0..256u32 {
            for x in 0..256u32 {
                pixels.push((x << 8) | y);
            }
        }
        Colormap {
            width: 256,
            height: 256,
            pixels,
        }
    }

    #[test]
    fn bta_formula_coordinates() {
        assert_eq!(Colormap::grid_coords(1.0, 1.0), (0, 0));
        assert_eq!(Colormap::grid_coords(0.0, 0.0), (255, 255));
        assert_eq!(Colormap::grid_coords(0.5, 1.0), (127, 127));
        // H is multiplied by T before inverting.
        let (t, h) = (0.8f64, 0.4f64);
        assert_eq!(
            Colormap::grid_coords(t, h),
            (
                (255.0 * (1.0 - t)) as usize,
                (255.0 * (1.0 - h * t)) as usize
            )
        );
        assert_eq!(Colormap::grid_coords(t, h), (50, 173));
        // Clamping.
        assert_eq!(Colormap::grid_coords(2.0, -1.0), (0, 255));
    }

    #[test]
    fn sample_reads_row_major() {
        let m = gradient();
        let (x, y) = Colormap::grid_coords(0.7, 0.6);
        assert_eq!(m.sample(0.7, 0.6), ((x as u32) << 8) | y as u32);
        assert_eq!(m.sample(1.0, 1.0), 0);
    }

    #[test]
    fn small_maps_scale_and_variant_fallback() {
        let one = Colormap {
            width: 1,
            height: 1,
            pixels: vec![0x123456],
        };
        assert_eq!(one.sample(0.2, 0.9), 0x123456);
        let mut cm = Colormaps::default();
        cm.maps.insert("oak/default".into(), one.clone());
        assert_eq!(cm.get("oak", "overworld_fall").unwrap().pixels, one.pixels);
        assert!(cm.foliage().is_some());
        assert!(cm.grass().is_none());
    }
}
