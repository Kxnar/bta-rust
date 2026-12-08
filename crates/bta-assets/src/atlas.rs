//! Block `Texture2DArray` baker: every block/fluid/particle texture normalized to a
//! 16x16 RGBA8 layer. Layer 0 is a procedural magenta/black "missing" texture.
//!
//! BTA ships per-texel mask siblings next to some textures: `<tex>.cmask.png` (which
//! texels receive the biome/colour tint) and `<tex>.emiss.png` (which texels glow at
//! full brightness). These are not layers of their own; they are baked into the
//! 8-bit [`BlockTextureArray::cmask_bytes`] / [`BlockTextureArray::emiss_bytes`] planes.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::paths::namespaced;

pub(crate) const TILE: u32 = 16;
pub(crate) const LAYER_BYTES: usize = (TILE * TILE * 4) as usize;
pub(crate) const MISSING_LAYER: u16 = 0;
pub(crate) const MISSING_NAME: &str = "minecraft:missingno";
/// Bytes per layer in the 8-bit mask planes (`cmask_bytes`, `emiss_bytes`).
pub(crate) const MASK_LAYER_BYTES: usize = (TILE * TILE) as usize;
/// Colour-mask value for texels of a texture without a `.cmask.png` (tint everything).
pub(crate) const CMASK_DEFAULT: u8 = 255;
/// Emissive-mask value for texels of a texture without an `.emiss.png` (no glow).
pub(crate) const EMISS_DEFAULT: u8 = 0;
/// Suffix of colour-mask sibling textures.
pub(crate) const CMASK_SUFFIX: &str = ".cmask.png";
/// Suffix of emissive-mask sibling textures.
pub(crate) const EMISS_SUFFIX: &str = ".emiss.png";

/// Bincode encodes a byte slice and a Vec<u8> identically. Borrow the whole
/// pixel buffer for one copy instead of asking the decoder for each channel.
fn pixel_bytes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    if d.is_human_readable() {
        Vec::deserialize(d)
    } else {
        #[derive(Deserialize)]
        #[serde(transparent)]
        struct Bytes<'a>(#[serde(borrow)] std::borrow::Cow<'a, [u8]>);
        Ok(Bytes::deserialize(d)?.0.into_owned())
    }
}

/// Pre-baked block texture array, uploaded directly as a GPU `Texture2DArray`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BlockTextureArray {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    /// `layers * 16 * 16 * 4` bytes, layer-major, rows top-to-bottom.
    #[serde(deserialize_with = "pixel_bytes")]
    pub rgba_bytes: Vec<u8>,
    pub(crate) name_to_layer: FxHashMap<String, u16>,
    pub layer_names: Vec<String>,
    /// Any pixel with alpha < 255 (cutout or translucent).
    pub layer_has_alpha: Vec<bool>,
    /// Any pixel with 0 < alpha < 255 (needs blending, not just alpha test).
    pub(crate) layer_is_translucent: Vec<bool>,
    /// Animated textures (vertical frame strips); frame 0 is the base layer.
    pub animations: Vec<TextureAnimation>,
    /// `layers * 16 * 16` bytes: per-texel tint weight from the sibling `.cmask.png`
    /// (red channel scaled by alpha), or `CMASK_DEFAULT` (255) if there is none.
    #[serde(deserialize_with = "pixel_bytes")]
    pub cmask_bytes: Vec<u8>,
    /// `layers * 16 * 16` bytes: per-texel emissive weight from the sibling `.emiss.png`
    /// (red channel scaled by alpha), or `EMISS_DEFAULT` (0) if there is none.
    #[serde(deserialize_with = "pixel_bytes")]
    pub emiss_bytes: Vec<u8>,
    /// Layer has a `.cmask.png` sibling.
    pub layer_has_cmask: Vec<bool>,
    /// Layer has an `.emiss.png` sibling with at least one non-zero texel.
    pub layer_is_emissive: Vec<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TextureAnimation {
    pub layer: u16,
    pub frame_count: u16,
    /// Ticks per frame (`.mcmeta` `frametime`, default 1).
    pub frame_time: u32,
    pub interpolate: bool,
    /// Explicit frame order from `.mcmeta`. Empty means `0..frame_count`.
    pub frame_order: Vec<u16>,
    /// Effective ticks for each entry of `frame_order`. Empty for uniform timing.
    pub frame_times: Vec<u32>,
    /// `frame_count * 16 * 16 * 4` bytes of normalized frames.
    #[serde(deserialize_with = "pixel_bytes")]
    pub frames_rgba: Vec<u8>,
}

impl BlockTextureArray {
    /// Layer for a texture reference (`minecraft:block/stone` or `block/stone`); 0 if unknown.
    #[inline]
    pub fn layer(&self, name: &str) -> u16 {
        if let Some(&l) = self.name_to_layer.get(name) {
            return l;
        }
        if !name.contains(':') {
            return self
                .name_to_layer
                .get(&namespaced(name))
                .copied()
                .unwrap_or(MISSING_LAYER);
        }
        MISSING_LAYER
    }

    pub fn layer_rgba(&self, layer: u16) -> &[u8] {
        let start = layer as usize * LAYER_BYTES;
        &self.rgba_bytes[start..start + LAYER_BYTES]
    }

    /// 256-byte colour mask of `layer` (row-major, top-to-bottom).
    pub fn layer_cmask(&self, layer: u16) -> &[u8] {
        let start = layer as usize * MASK_LAYER_BYTES;
        &self.cmask_bytes[start..start + MASK_LAYER_BYTES]
    }

    /// 256-byte emissive mask of `layer` (row-major, top-to-bottom).
    pub fn layer_emiss(&self, layer: u16) -> &[u8] {
        let start = layer as usize * MASK_LAYER_BYTES;
        &self.emiss_bytes[start..start + MASK_LAYER_BYTES]
    }

    pub fn texture_count(&self) -> usize {
        self.layers.saturating_sub(1) as usize
    }
}

/// A decoded RGBA8 image.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    #[serde(deserialize_with = "pixel_bytes")]
    pub rgba: Vec<u8>,
}

impl RgbaImage {
    pub(crate) fn decode_png(bytes: &[u8]) -> Result<Self> {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)?.to_rgba8();
        Ok(Self {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        })
    }

    pub(crate) fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        Self::decode_png(&bytes).with_context(|| format!("decoding {}", path.display()))
    }

    #[inline]
    fn px(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
}

/// Result of normalizing one source texture.
#[derive(Debug, Clone)]
pub struct NormalizedTexture {
    /// Frames, each exactly 16x16 RGBA8 (`LAYER_BYTES`). Frame 0 is the base layer.
    pub frames: Vec<Vec<u8>>,
}

/// Normalize a source image to 16x16 frames.
///
/// * `16 x (16*N)` vertical strips (and generally `W x (W*N)`) become N frames.
/// * Frames whose size is an integer multiple of 16 are box-filtered (alpha weighted).
/// * Anything else is nearest-neighbour resampled.
pub fn normalize_texture(img: &RgbaImage) -> NormalizedTexture {
    let (w, h) = (img.width.max(1), img.height.max(1));
    let (frame_h, count) = if h > w && h % w == 0 {
        (w, h / w)
    } else {
        (h, 1)
    };
    let frames = (0..count)
        .map(|f| resample_frame(img, f * frame_h, w, frame_h))
        .collect();
    NormalizedTexture { frames }
}

fn resample_frame(img: &RgbaImage, y0: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; LAYER_BYTES];
    if img.rgba.len() < (img.width * img.height * 4) as usize || img.width == 0 {
        return missing_texture();
    }
    if w == TILE && h == TILE {
        for y in 0..TILE {
            let src = (((y0 + y) * img.width) * 4) as usize;
            let dst = (y * TILE * 4) as usize;
            out[dst..dst + (TILE * 4) as usize]
                .copy_from_slice(&img.rgba[src..src + (TILE * 4) as usize]);
        }
        return out;
    }
    let box_filter = w.is_multiple_of(TILE) && h.is_multiple_of(TILE);
    for ty in 0..TILE {
        for tx in 0..TILE {
            let px = if box_filter {
                let (bw, bh) = (w / TILE, h / TILE);
                let (mut r, mut g, mut b, mut a) = (0u64, 0u64, 0u64, 0u64);
                for sy in 0..bh {
                    for sx in 0..bw {
                        let p = img.px(tx * bw + sx, y0 + ty * bh + sy);
                        let pa = p[3] as u64;
                        r += p[0] as u64 * pa;
                        g += p[1] as u64 * pa;
                        b += p[2] as u64 * pa;
                        a += pa;
                    }
                }
                let n = (bw * bh) as u64;
                match (r.checked_div(a), g.checked_div(a), b.checked_div(a)) {
                    (Some(r), Some(g), Some(b)) => [r as u8, g as u8, b as u8, (a / n) as u8],
                    _ => [0, 0, 0, 0],
                }
            } else {
                let sx = (tx * w / TILE).min(w - 1);
                let sy = (ty * h / TILE).min(h - 1);
                img.px(sx, y0 + sy)
            };
            let i = ((ty * TILE + tx) * 4) as usize;
            out[i..i + 4].copy_from_slice(&px);
        }
    }
    out
}

/// Procedural 16x16 magenta/black checkerboard (8x8 quadrants).
pub(crate) fn missing_texture() -> Vec<u8> {
    let mut out = vec![0u8; LAYER_BYTES];
    for y in 0..TILE {
        for x in 0..TILE {
            let magenta = ((x / 8) + (y / 8)) % 2 == 0;
            let i = ((y * TILE + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(if magenta {
                &[248, 0, 248, 255]
            } else {
                &[0, 0, 0, 255]
            });
        }
    }
    out
}

fn alpha_flags(layer: &[u8]) -> (bool, bool) {
    let mut has_alpha = false;
    let mut translucent = false;
    for a in layer.iter().skip(3).step_by(4) {
        if *a < 255 {
            has_alpha = true;
            if *a > 0 {
                translucent = true;
                break;
            }
        }
    }
    (has_alpha, translucent)
}

#[derive(Debug, Default, Deserialize)]
struct McMeta {
    animation: Option<McMetaAnimation>,
}

#[derive(Debug, Default, Deserialize)]
struct McMetaAnimation {
    frametime: Option<i32>,
    #[serde(default)]
    interpolate: bool,
    frames: Option<Vec<serde_json::Value>>,
}

impl McMetaAnimation {
    fn into_texture(self, layer: u16, tex: NormalizedTexture) -> Option<TextureAnimation> {
        if tex.frames.len() < 2 {
            return None;
        }
        let frame_count = tex.frames.len().min(u16::MAX as usize) as u16;
        let frame_time = self.frametime.unwrap_or(1).max(1) as u32;
        let (frame_order, mut frame_times): (Vec<_>, Vec<_>) = self
            .frames
            .into_iter()
            .flatten()
            .filter_map(|frame| {
                let index = frame.as_u64().or_else(|| frame["index"].as_u64())?;
                let time = frame["time"]
                    .as_i64()
                    .and_then(|time| i32::try_from(time).ok())
                    .map_or(frame_time, |time| time.max(1) as u32);
                (index < u64::from(frame_count)).then_some((index as u16, time))
            })
            .unzip();
        if frame_times.iter().all(|&time| time == frame_time) {
            frame_times.clear();
        }
        Some(TextureAnimation {
            layer,
            frame_count,
            frame_time,
            interpolate: self.interpolate,
            frame_order,
            frame_times,
            frames_rgba: tex.frames.concat(),
        })
    }
}

/// Decode a runtime item icon's frame strip using the same metadata as blocks.
pub fn decode_item_animation(img: &RgbaImage, metadata: &[u8]) -> Option<TextureAnimation> {
    serde_json::from_slice::<McMeta>(metadata)
        .ok()?
        .animation?
        .into_texture(0, normalize_texture(img))
}

/// True for `.cmask.png` / `.emiss.png` mask siblings (never layers of their own).
pub fn is_mask_png(name: &str) -> bool {
    name.ends_with(CMASK_SUFFIX) || name.ends_with(EMISS_SUFFIX)
}

/// Raw inputs for one atlas texture.
#[derive(Debug, Clone, Default)]
pub(crate) struct TextureSourceData {
    pub(crate) png: Vec<u8>,
    pub(crate) mcmeta: Option<Vec<u8>>,
    /// Sibling `.cmask.png` bytes.
    pub(crate) cmask: Option<Vec<u8>>,
    /// Sibling `.emiss.png` bytes.
    pub(crate) emiss: Option<Vec<u8>>,
}

/// Bake all PNGs under `<texture_dir>` (normally `.../assets/minecraft/textures/block`)
/// into a texture array. Texture names are `minecraft:block/<relative path w/o .png>`.
/// `.cmask.png`/`.emiss.png` siblings are baked into the mask planes, not as layers.
pub fn bake_block_atlas(texture_dir: &Path) -> Result<BlockTextureArray> {
    bake_block_sources(&block_sources(texture_dir, "minecraft")?)
}

pub(crate) fn bake_namespaced_block_atlas(assets: &Path) -> Result<BlockTextureArray> {
    let mut namespaces = std::fs::read_dir(assets)?.collect::<std::io::Result<Vec<_>>>()?;
    namespaces.sort_by_key(|entry| entry.file_name());
    let mut sources = Vec::new();
    for namespace in namespaces {
        let blocks = namespace.path().join("textures/block");
        if blocks.is_dir() {
            sources.extend(block_sources(
                &blocks,
                &namespace.file_name().to_string_lossy(),
            )?);
        }
    }
    bake_block_sources(&sources)
}

fn block_sources(texture_dir: &Path, namespace: &str) -> Result<Vec<(String, PathBuf)>> {
    let mut files = Vec::new();
    collect_pngs(texture_dir, &mut files)?;
    files.sort();
    Ok(files
        .into_iter()
        .filter(|p| !p.to_str().is_some_and(is_mask_png))
        .filter_map(|p| {
            let rel = p
                .strip_prefix(texture_dir)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            let stem = rel.strip_suffix(".png")?;
            Some((format!("{namespace}:block/{stem}"), p))
        })
        .collect())
}

fn bake_block_sources(sources: &[(String, PathBuf)]) -> Result<BlockTextureArray> {
    bake_from_sources_with_masks(sources, |p| {
        let sibling = |suffix: &str| {
            let s = p.to_str()?.strip_suffix(".png")?;
            std::fs::read(format!("{s}{suffix}")).ok()
        };
        Ok(TextureSourceData {
            png: std::fs::read(p)?,
            mcmeta: std::fs::read(append_ext(p, ".mcmeta")).ok(),
            cmask: sibling(CMASK_SUFFIX),
            emiss: sibling(EMISS_SUFFIX),
        })
    })
}

fn append_ext(p: &Path, ext: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// 16x16 single-channel mask from a mask PNG: red channel scaled by alpha, frame 0.
pub(crate) fn mask_plane(png: &[u8]) -> Result<Vec<u8>> {
    let img = RgbaImage::decode_png(png)?;
    let frame = normalize_texture(&img).frames.swap_remove(0);
    Ok(frame
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| ((p[0] as u32 * p[3] as u32 + 127) / 255) as u8)
        .collect())
}

struct DecodedTexture {
    tex: NormalizedTexture,
    anim: Option<McMetaAnimation>,
    cmask: Option<Vec<u8>>,
    emiss: Option<Vec<u8>>,
}

/// Bake from `(name, source)` pairs; `read` yields the PNG plus optional `.mcmeta`,
/// `.cmask.png`, and `.emiss.png` bytes.
pub(crate) fn bake_from_sources_with_masks<S, F>(
    sources: &[(String, S)],
    read: F,
) -> Result<BlockTextureArray>
where
    S: Sync,
    F: Fn(&S) -> Result<TextureSourceData> + Sync,
{
    let decoded: Vec<Option<DecodedTexture>> = sources
        .par_iter()
        .map(|(name, src)| {
            let TextureSourceData {
                png,
                mcmeta: meta,
                cmask,
                emiss,
            } = match read(src) {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("atlas: cannot read {name}: {e:#}");
                    return None;
                }
            };
            let plane = |bytes: Option<Vec<u8>>, kind: &str| {
                bytes.and_then(|b| match mask_plane(&b) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        tracing::warn!("atlas: cannot decode {kind} mask of {name}: {e:#}");
                        None
                    }
                })
            };
            let cmask = plane(cmask, "cmask");
            let emiss = plane(emiss, "emiss");
            let img = match RgbaImage::decode_png(&png) {
                Ok(i) => i,
                Err(e) => {
                    tracing::warn!("atlas: cannot decode {name}: {e:#}");
                    return None;
                }
            };
            let anim = meta
                .and_then(|m| serde_json::from_slice::<McMeta>(&m).ok())
                .and_then(|m| m.animation);
            let tex = if anim.is_some() {
                normalize_texture(&img)
            } else {
                NormalizedTexture {
                    frames: vec![resample_frame(&img, 0, img.width, img.height)],
                }
            };
            Some(DecodedTexture {
                tex,
                anim,
                cmask,
                emiss,
            })
        })
        .collect();

    let mut atlas = BlockTextureArray {
        width: TILE,
        height: TILE,
        ..Default::default()
    };
    let missing = missing_texture();
    push_layer(&mut atlas, MISSING_NAME.to_string(), &missing, None, None);
    for ((name, _), dec) in sources.iter().zip(decoded) {
        let Some(DecodedTexture {
            tex,
            anim,
            cmask,
            emiss,
        }) = dec
        else {
            continue;
        };
        if atlas.layers as usize >= u16::MAX as usize {
            anyhow::bail!("too many block textures for u16 layer indices");
        }
        let layer = push_layer(
            &mut atlas,
            name.clone(),
            &tex.frames[0],
            cmask.as_deref(),
            emiss.as_deref(),
        );
        if let Some(anim) = anim.and_then(|meta| meta.into_texture(layer, tex)) {
            atlas.animations.push(anim);
        }
    }
    Ok(atlas)
}

fn push_layer(
    atlas: &mut BlockTextureArray,
    name: String,
    rgba: &[u8],
    cmask: Option<&[u8]>,
    emiss: Option<&[u8]>,
) -> u16 {
    let layer = atlas.layers as u16;
    let (has_alpha, translucent) = alpha_flags(rgba);
    atlas.rgba_bytes.extend_from_slice(rgba);
    match cmask {
        Some(m) => atlas.cmask_bytes.extend_from_slice(m),
        None => atlas
            .cmask_bytes
            .extend(std::iter::repeat_n(CMASK_DEFAULT, MASK_LAYER_BYTES)),
    }
    match emiss {
        Some(m) => atlas.emiss_bytes.extend_from_slice(m),
        None => atlas
            .emiss_bytes
            .extend(std::iter::repeat_n(EMISS_DEFAULT, MASK_LAYER_BYTES)),
    }
    atlas.layer_has_cmask.push(cmask.is_some());
    atlas
        .layer_is_emissive
        .push(emiss.is_some_and(|m| m.iter().any(|&v| v != 0)));
    atlas.name_to_layer.insert(name.clone(), layer);
    atlas.layer_names.push(name);
    atlas.layer_has_alpha.push(has_alpha);
    atlas.layer_is_translucent.push(translucent);
    atlas.layers += 1;
    layer
}

fn collect_pngs(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let rd = std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))?;
    for entry in rd {
        let entry = entry?;
        let ft = entry.file_type()?;
        let p = entry.path();
        if ft.is_dir() {
            collect_pngs(&p, out)?;
        } else if p.extension().is_some_and(|e| e == "png") {
            out.push(p);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> RgbaImage {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&f(x, y));
            }
        }
        RgbaImage {
            width: w,
            height: h,
            rgba,
        }
    }

    #[test]
    fn passthrough_16() {
        let img = solid(16, 16, |x, y| [x as u8, y as u8, 7, 255]);
        let n = normalize_texture(&img);
        assert_eq!(n.frames.len(), 1);
        assert_eq!(n.frames[0], img.rgba);
    }

    #[test]
    fn animated_strip_extracts_frames() {
        // 16x64 => 4 frames, each a different red value.
        let img = solid(16, 64, |_, y| [(y / 16) as u8 * 10, 0, 0, 255]);
        let n = normalize_texture(&img);
        assert_eq!(n.frames.len(), 4);
        assert_eq!(&n.frames[0][0..4], &[0, 0, 0, 255]);
        assert_eq!(&n.frames[3][0..4], &[30, 0, 0, 255]);
        assert!(n.frames.iter().all(|f| f.len() == LAYER_BYTES));
    }

    #[test]
    fn downsample_32_box_filter() {
        // 2x2 blocks of alternating 0/200 average to 100.
        let img = solid(32, 32, |x, y| {
            let v = if (x + y) % 2 == 0 { 0 } else { 200 };
            [v, v, v, 255]
        });
        let n = normalize_texture(&img);
        assert_eq!(n.frames.len(), 1);
        assert_eq!(&n.frames[0][0..4], &[100, 100, 100, 255]);
    }

    #[test]
    fn box_filter_ignores_transparent_colour() {
        let img = solid(32, 32, |x, _| {
            if x % 2 == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 0]
            }
        });
        let n = normalize_texture(&img);
        assert_eq!(&n.frames[0][0..4], &[255, 0, 0, 127]);
    }

    #[test]
    fn upsample_8_nearest() {
        let img = solid(8, 8, |x, y| [x as u8, y as u8, 0, 255]);
        let n = normalize_texture(&img);
        // tx=3 -> sx=1, ty=5 -> sy=2
        let i = (5 * 16 + 3) * 4;
        assert_eq!(&n.frames[0][i..i + 4], &[1, 2, 0, 255]);
    }

    #[test]
    fn missing_is_checker_and_alpha_flags() {
        let m = missing_texture();
        assert_eq!(&m[0..4], &[248, 0, 248, 255]);
        assert_eq!(&m[8 * 4..8 * 4 + 4], &[0, 0, 0, 255]);
        assert_eq!(alpha_flags(&m), (false, false));
        let mut cut = m.clone();
        cut[3] = 0;
        assert_eq!(alpha_flags(&cut), (true, false));
        cut[7] = 128;
        assert_eq!(alpha_flags(&cut), (true, true));
    }

    #[test]
    fn bake_assigns_layers_and_animations() {
        let mut png16 = Vec::new();
        let strip = image::RgbaImage::from_fn(16, 32, |_, y| {
            image::Rgba([if y < 16 { 1 } else { 2 }, 0, 0, 255])
        });
        strip
            .write_to(
                &mut std::io::Cursor::new(&mut png16),
                image::ImageFormat::Png,
            )
            .unwrap();
        let sources = vec![("minecraft:block/anim".to_string(), png16.clone())];
        let atlas = bake_from_sources_with_masks(&sources, |b| {
            Ok(TextureSourceData {
                png: b.clone(),
                mcmeta: Some(
                    br#"{"animation":{"frametime":3,"frames":[{"index":1,"time":2},0,{"index":1,"time":200000}]}}"#
                        .to_vec(),
                ),
                ..Default::default()
            })
        })
        .unwrap();
        assert_eq!(atlas.layers, 2);
        assert_eq!(atlas.layer("minecraft:block/anim"), 1);
        assert_eq!(atlas.layer("block/anim"), 1);
        assert_eq!(atlas.layer("minecraft:block/nope"), 0);
        assert_eq!(atlas.animations.len(), 1);
        assert_eq!(atlas.animations[0].frame_order, [1, 0, 1]);
        assert_eq!(atlas.animations[0].frame_times, [2, 3, 200000]);
        assert_eq!(atlas.animations[0].frame_count, 2);
        assert_eq!(atlas.animations[0].frame_time, 3);
        assert_eq!(atlas.layer_rgba(1)[0], 1);
        assert_eq!(atlas.cmask_bytes.len(), 2 * MASK_LAYER_BYTES);
        assert!(atlas.layer_cmask(1).iter().all(|&v| v == CMASK_DEFAULT));
        assert!(atlas.layer_emiss(1).iter().all(|&v| v == EMISS_DEFAULT));
    }

    fn png(img: image::RgbaImage) -> Vec<u8> {
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn masks_are_baked_into_planes() {
        let base = png(image::RgbaImage::from_pixel(
            16,
            16,
            image::Rgba([9, 9, 9, 255]),
        ));
        // Top half white, bottom half transparent white (alpha 0 => no tint).
        let cmask = png(image::RgbaImage::from_fn(16, 16, |_, y| {
            image::Rgba([255, 255, 255, if y < 8 { 255 } else { 0 }])
        }));
        let emiss = png(image::RgbaImage::from_fn(16, 16, |x, _| {
            image::Rgba([if x == 0 { 200 } else { 0 }, 0, 0, 255])
        }));
        let sources = vec![
            (
                "minecraft:block/a".to_string(),
                (base.clone(), Some(cmask), Some(emiss)),
            ),
            ("minecraft:block/b".to_string(), (base, None, None)),
        ];
        let atlas = bake_from_sources_with_masks(&sources, |(p, c, e)| {
            Ok(TextureSourceData {
                png: p.clone(),
                mcmeta: None,
                cmask: c.clone(),
                emiss: e.clone(),
            })
        })
        .unwrap();
        assert_eq!(atlas.layers, 3);
        assert_eq!(atlas.emiss_bytes.len(), 3 * MASK_LAYER_BYTES);
        let c = atlas.layer_cmask(1);
        assert_eq!(c[0], 255);
        assert_eq!(c[15 * 16], 0);
        let e = atlas.layer_emiss(1);
        assert_eq!((e[0], e[1]), (200, 0));
        assert_eq!(atlas.layer_has_cmask, vec![false, true, false]);
        assert_eq!(atlas.layer_is_emissive, vec![false, true, false]);
        assert!(atlas.layer_cmask(2).iter().all(|&v| v == 255));
        assert!(atlas.layer_cmask(0).iter().all(|&v| v == 255));
        assert!(is_mask_png("x/grass/side.cmask.png") && is_mask_png("a.emiss.png"));
        assert!(!is_mask_png("a.png"));
    }
}
