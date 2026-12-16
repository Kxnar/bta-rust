//! Native-resolution block sprites. Layer zero is the missing texture.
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

/// Offset in texels into the packed planes and native frame dimensions.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Sprite {
    pub offset: usize,
    pub width: u32,
    pub height: u32,
}

impl Sprite {
    fn range(self, channels: usize) -> std::ops::Range<usize> {
        self.offset * channels
            ..(self.offset + self.width as usize * self.height as usize) * channels
    }
}

/// Packed native frames. Width and height are maximum layer dimensions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BlockTextureArray {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub sprites: Vec<Sprite>,
    pub mask_sprites: [Vec<Sprite>; 2],
    pub mask_animations: [Vec<TextureAnimation>; 2],
    /// RGBA bytes, layer-major, rows top-to-bottom.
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
    /// Per-texel tint weight from the sibling `.cmask.png`
    /// (red channel scaled by alpha), or `CMASK_DEFAULT` (255) if there is none.
    #[serde(deserialize_with = "pixel_bytes")]
    pub cmask_bytes: Vec<u8>,
    /// Per-texel emissive weight from the sibling `.emiss.png`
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
    pub random: bool,
    /// Explicit frame order from `.mcmeta`. Empty means `0..frame_count`.
    pub frame_order: Vec<u16>,
    /// Effective ticks for each entry of `frame_order`. Empty for uniform timing.
    pub frame_times: Vec<u32>,
    /// Concatenated native RGBA frames.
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
        &self.rgba_bytes[self.sprites[layer as usize].range(4)]
    }

    pub fn layer_cmask(&self, layer: u16) -> &[u8] {
        &self.cmask_bytes[self.mask_sprites[0][layer as usize].range(1)]
    }

    pub fn layer_emiss(&self, layer: u16) -> &[u8] {
        &self.emiss_bytes[self.mask_sprites[1][layer as usize].range(1)]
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
}

/// Split only strips with animation metadata. Static rectangular sprites retain all rows.
fn decode_sprite(img: RgbaImage, metadata: Option<&[u8]>) -> (RgbaImage, Option<TextureAnimation>) {
    let meta = metadata
        .and_then(|m| serde_json::from_slice::<McMeta>(m).ok())
        .and_then(|m| m.animation);
    if let Some(meta) = meta
        && img.height > img.width
        && img.height.is_multiple_of(img.width)
    {
        let size = img.width as usize * img.width as usize * 4;
        let first = RgbaImage {
            width: img.width,
            height: img.width,
            rgba: img.rgba[..size].to_vec(),
        };
        let count = img.height / img.width;
        return (first, Some(meta.into_texture(count, img.rgba)));
    }
    (img, None)
}

fn missing_texture() -> Vec<u8> {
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
    #[serde(default)]
    random: bool,
    frames: Option<Vec<serde_json::Value>>,
}

impl McMetaAnimation {
    fn into_texture(self, count: u32, frames_rgba: Vec<u8>) -> TextureAnimation {
        let frame_count = count.min(u16::MAX as u32) as u16;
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
        TextureAnimation {
            layer: 0,
            frame_count,
            frame_time,
            interpolate: self.interpolate,
            random: self.random,
            frame_order,
            frame_times,
            frames_rgba,
        }
    }
}

/// Decode a runtime item icon's frame strip using the same metadata as blocks.
pub fn decode_item_animation(img: &RgbaImage, metadata: &[u8]) -> Option<TextureAnimation> {
    decode_sprite(img.clone(), Some(metadata)).1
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
    mask_meta: [Option<Vec<u8>>; 2],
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
            mask_meta: [sibling(".cmask.png.mcmeta"), sibling(".emiss.png.mcmeta")],
        })
    })
}

fn append_ext(p: &Path, ext: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

pub fn mask_plane(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|p| ((p[0] as u32 * p[3] as u32 + 127) / 255) as u8)
        .collect()
}

type DecodedSprite = (RgbaImage, Option<TextureAnimation>);
struct DecodedTexture {
    base: DecodedSprite,
    masks: [Option<DecodedSprite>; 2],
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
                mask_meta,
            } = match read(src) {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("atlas: cannot read {name}: {e:#}");
                    return None;
                }
            };
            let img = match RgbaImage::decode_png(&png) {
                Ok(i) => i,
                Err(e) => {
                    tracing::warn!("atlas: cannot decode {name}: {e:#}");
                    return None;
                }
            };
            let base = decode_sprite(img, meta.as_deref());
            let mut meta = mask_meta.iter();
            let masks = [cmask, emiss].map(|bytes| {
                let metadata = meta.next().unwrap().as_deref();
                let image = RgbaImage::decode_png(&bytes?).ok()?;
                Some(decode_sprite(image, metadata))
            });
            Some(DecodedTexture { base, masks })
        })
        .collect();

    let mut atlas = BlockTextureArray {
        width: TILE,
        height: TILE,
        ..Default::default()
    };
    let missing = RgbaImage {
        width: TILE,
        height: TILE,
        rgba: missing_texture(),
    };
    push_layer(&mut atlas, MISSING_NAME.to_string(), &missing, None, None);
    for ((name, _), dec) in sources.iter().zip(decoded) {
        let Some(DecodedTexture {
            base: (img, anim),
            masks,
        }) = dec
        else {
            continue;
        };
        let layer = u16::try_from(atlas.layers).context("too many block textures")?;
        let mut planes = [None, None];
        for (index, mask) in masks.into_iter().enumerate() {
            if let Some((image, animation)) = mask {
                planes[index] = Some(image);
                if let Some(mut animation) = animation {
                    animation.layer = layer;
                    atlas.mask_animations[index].push(animation);
                }
            }
        }
        push_layer(
            &mut atlas,
            name.clone(),
            &img,
            planes[0].as_ref(),
            planes[1].as_ref(),
        );
        if let Some(mut anim) = anim {
            anim.layer = layer;
            atlas.animations.push(anim);
        }
    }
    Ok(atlas)
}

fn push_layer(
    atlas: &mut BlockTextureArray,
    name: String,
    image: &RgbaImage,
    cmask: Option<&RgbaImage>,
    emiss: Option<&RgbaImage>,
) {
    let layer = atlas.layers as u16;
    let rgba = &image.rgba;
    atlas.width = atlas.width.max(image.width);
    atlas.height = atlas.height.max(image.height);
    atlas.sprites.push(Sprite {
        offset: atlas.rgba_bytes.len() / 4,
        width: image.width,
        height: image.height,
    });
    let (has_alpha, translucent) = alpha_flags(rgba);
    atlas.rgba_bytes.extend_from_slice(rgba);
    atlas.layer_has_cmask.push(cmask.is_some());
    atlas.layer_is_emissive.push(emiss.is_some_and(|m| {
        m.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| u16::from(p[0]) * u16::from(p[3]) >= 128)
    }));
    for (index, (mask, bytes, default)) in [
        (cmask, &mut atlas.cmask_bytes, CMASK_DEFAULT),
        (emiss, &mut atlas.emiss_bytes, EMISS_DEFAULT),
    ]
    .into_iter()
    .enumerate()
    {
        let dims = mask.unwrap_or(image);
        atlas.mask_sprites[index].push(Sprite {
            offset: bytes.len(),
            width: dims.width,
            height: dims.height,
        });
        if let Some(mask) = mask {
            bytes.extend(mask_plane(&mask.rgba));
        } else {
            bytes.extend(std::iter::repeat_n(default, rgba.len() / 4));
        }
    }
    atlas.name_to_layer.insert(name.clone(), layer);
    atlas.layer_names.push(name);
    atlas.layer_has_alpha.push(has_alpha);
    atlas.layer_is_translucent.push(translucent);
    atlas.layers += 1;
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

    #[test]
    fn native_frames_and_alpha_flags() {
        let image = RgbaImage {
            width: 32,
            height: 256,
            rgba: (0..32 * 256)
                .flat_map(|i| [i as u8, (i / 1024) as u8, 7, 255])
                .collect(),
        };
        let (first, anim) = decode_sprite(image.clone(), Some(br#"{"animation":{"frametime":7}}"#));
        let anim = anim.unwrap();
        assert_eq!(
            (first.width, first.height, anim.frame_count, anim.frame_time),
            (32, 32, 8, 7)
        );
        assert_eq!(first.rgba, image.rgba[..4096]);
        assert_eq!(anim.frames_rgba, image.rgba);
        let m = missing_texture();
        assert_eq!(
            (&m[0..4], &m[8 * 4..8 * 4 + 4]),
            (&[248, 0, 248, 255][..], &[0, 0, 0, 255][..])
        );
        assert_eq!(alpha_flags(&m), (false, false));
        let mut cut = m;
        cut[3] = 0;
        assert_eq!(alpha_flags(&cut), (true, false));
        cut[7] = 128;
        assert_eq!(alpha_flags(&cut), (true, true));
    }

    #[test]
    fn bake_layers_animations_and_masks() {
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
        let sources = vec![("minecraft:block/anim".to_string(), png16)];
        let atlas = bake_from_sources_with_masks(&sources, |b| {
            Ok(TextureSourceData {
                png: b.clone(),
                mcmeta: Some(
                    br#"{"animation":{"frametime":3,"random":true,"frames":[{"index":1,"time":2},0,{"index":1,"time":200000}]}}"#
                        .to_vec(),
                ),
                ..Default::default()
            })
        })
        .unwrap();
        assert_eq!(
            (
                atlas.layers,
                atlas.layer("minecraft:block/anim"),
                atlas.layer("block/anim"),
                atlas.layer("minecraft:block/nope")
            ),
            (2, 1, 1, 0)
        );
        assert!(atlas.animations[0].random);
        assert_eq!(atlas.animations[0].frame_order, [1, 0, 1]);
        assert_eq!(atlas.animations[0].frame_times, [2, 3, 200000]);
        assert_eq!(atlas.layer_rgba(1)[0], 1);
        assert!(atlas.layer_cmask(1).iter().all(|&v| v == CMASK_DEFAULT));
        assert!(atlas.layer_emiss(1).iter().all(|&v| v == EMISS_DEFAULT));

        let png = |img: image::RgbaImage| {
            let mut out = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .unwrap();
            out
        };
        let hd = image::RgbaImage::from_fn(64, 128, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let meta = Some(br#"{"animation":{"frametime":3}}"#.to_vec());
        let baked = bake_from_sources_with_masks(
            &[("minecraft:block/hd".into(), png(hd.clone()))],
            |bytes| {
                Ok(TextureSourceData {
                    png: bytes.clone(),
                    mcmeta: meta.clone(),
                    emiss: Some(bytes.clone()),
                    mask_meta: [None, meta.clone()],
                    cmask: Some(png(image::RgbaImage::from_pixel(
                        16,
                        16,
                        image::Rgba([57, 0, 0, 255]),
                    ))),
                })
            },
        )
        .unwrap();
        assert_eq!(baked.layer_rgba(1), &hd.as_raw()[..64 * 64 * 4]);
        assert_eq!(baked.layer_cmask(1), [57; 256]);
        assert_eq!(baked.layer_emiss(1)[63], 63);
        assert_eq!(baked.mask_animations[1][0].frames_rgba, *hd.as_raw());
        assert_eq!(baked.animations[0].frames_rgba, *hd.as_raw());
        let base = png(image::RgbaImage::from_pixel(
            16,
            16,
            image::Rgba([9, 9, 9, 255]),
        ));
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
                ..Default::default()
            })
        })
        .unwrap();
        assert_eq!(
            (
                atlas.layers,
                atlas.layer_cmask(1)[0],
                atlas.layer_cmask(1)[15 * 16]
            ),
            (3, 255, 0)
        );
        assert_eq!((atlas.layer_emiss(1)[0], atlas.layer_emiss(1)[1]), (200, 0));
        assert_eq!(atlas.layer_has_cmask, vec![false, true, false]);
        assert_eq!(atlas.layer_is_emissive, vec![false, true, false]);
        assert!(
            is_mask_png("x/grass/side.cmask.png")
                && is_mask_png("a.emiss.png")
                && !is_mask_png("a.png")
        );
    }
}
