use crate::gpu::{extent, texture};
use anyhow::{Result, ensure};
use bta_assets::{PreparedAssets, RgbaImage, atlas::TextureAnimation};
use bta_world::{WorldType, lighting::lightmap_for_world};
use rayon::prelude::*;
use std::collections::BTreeMap;
use wgpu::*;

pub(crate) struct AtlasGpu {
    pub(crate) atlas: TextureView,
    pub(crate) item_layers: BTreeMap<u16, u16>,
    /// Creative-catalog stacks whose icon depends on the metadata (dye colours,
    /// coloured items...): `(id, meta) -> layer`.
    pub(crate) stack_layers: BTreeMap<(u16, i16), u16>,
    pub(crate) cmask: TextureView,
    pub(crate) emiss: TextureView,
    pub(crate) layer_flags: Buffer,
    pub(crate) icon_pixels: Vec<[u16; 16]>,
    pub(crate) item_animations: Vec<TextureAnimation>,
    pub(crate) light: TextureView,
    pub(crate) font: TextureView,
    pub sprites: TextureView,
    pub(crate) backdrop: TextureView,
    pub(crate) skins: TextureView,
    pub(crate) celestial: TextureView,
    pub(crate) aurora: TextureView,
    /// Rain, snow, shadow, cracks, particles, overlays and paintings at 256x256.
    pub(crate) misc: TextureView,
    pub(crate) painting_layers: rustc_hash::FxHashMap<String, u32>,
    atlas_texture: Texture,
    mask_textures: [Texture; 2],
    terrain_pixels: Vec<u8>,
    mipmaps: (u32, bool),
    animated_layers: std::collections::BTreeSet<u16>,
    pub(crate) sprite_sizes: Vec<[f32; 2]>,
    pub(crate) background: TextureView,
    pub(crate) background_opaque: bool,
    pub(crate) nearest: Sampler,
    pub(crate) linear: Sampler,
    light_texture: Texture,
    custom_lightmaps: [Option<RgbaImage>; 2],
    last_light: Option<(LightmapMode, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum LightmapMode {
    Fullbright,
    Custom { ambient: f32, dimension: usize },
    Color { ambient: f32, min_light: f32 },
    Gray { darkness: f32, min_light: f32 },
}

fn lightmap_mode(
    frame: &crate::FrameWorld<'_>,
    effects: &crate::FrameEffects,
    config: &crate::RendererConfig,
    custom_available: bool,
) -> LightmapMode {
    if effects.fullbright {
        return LightmapMode::Fullbright;
    }
    let dimension = usize::from(effects.dimension == crate::Dimension::Nether);
    let world_type = frame.source.map(|world| world.generator.world_type);
    let min_light = if world_type == Some(WorldType::Debug) {
        1.
    } else if world_type.map_or(dimension == 1, WorldType::is_nether) {
        0.15
    } else {
        0.05
    };
    let ambient = |sample| {
        frame.ambient_light.map_or_else(
            || frame.season.ambient_brightness(sample),
            |[current, end]| if sample == 1. { end } else { current },
        )
    };
    if config.custom_lightmap && custom_available {
        LightmapMode::Custom {
            ambient: ambient(1.),
            dimension,
        }
    } else if config.colorized_lightmap {
        LightmapMode::Color {
            ambient: ambient(frame.partial_tick),
            min_light,
        }
    } else {
        let darkness = frame
            .lightmap_sky_darkness
            .or(effects.sky_darkness)
            .unwrap_or_else(|| frame.season.sky_darkness(frame.partial_tick));
        let smooth = config.smooth_lighting && effects.photo_ortho.is_none();
        let darkness = if smooth {
            frame.smoothed_sky_darkness.unwrap_or(f32::from(darkness))
        } else {
            f32::from(darkness)
        };
        LightmapMode::Gray {
            darkness,
            min_light,
        }
    }
}
fn write(q: &Queue, t: &Texture, mip: u32, size: Extent3d, bytes: &[u8]) {
    q.write_texture(
        TexelCopyTextureInfo {
            mip_level: mip,
            ..t.as_image_copy()
        },
        bytes,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(
                size.width
                    * if t.format() == TextureFormat::R8Unorm {
                        1
                    } else {
                        4
                    },
            ),
            rows_per_image: Some(size.height),
        },
        size,
    );
}
pub(crate) fn image_view(d: &Device, q: &Queue, name: &str, image: &RgbaImage) -> TextureView {
    let t = texture(
        d,
        name,
        extent(image.width, image.height, 1),
        TextureFormat::Rgba8Unorm,
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        1,
    );
    write(q, &t, 0, t.size(), &image.rgba);
    t.create_view(&Default::default())
}
// Keep each image at native texel density. The caller scales UVs into the occupied rectangle.
fn image_array(
    d: &Device,
    q: &Queue,
    label: &str,
    images: &[&RgbaImage],
) -> (TextureView, Vec<[f32; 2]>) {
    let w = images.iter().map(|i| i.width).max().unwrap_or(1).max(1);
    let h = images.iter().map(|i| i.height).max().unwrap_or(1).max(1);
    let t = texture(
        d,
        label,
        extent(w, h, images.len().max(1) as u32),
        TextureFormat::Rgba8Unorm,
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        1,
    );
    let sizes = images
        .iter()
        .enumerate()
        .map(|(layer, im)| {
            if im.width > 0 && im.height > 0 {
                q.write_texture(
                    TexelCopyTextureInfo {
                        origin: Origin3d {
                            x: 0,
                            y: 0,
                            z: layer as u32,
                        },
                        ..t.as_image_copy()
                    },
                    &im.rgba,
                    TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(im.width * 4),
                        rows_per_image: Some(im.height),
                    },
                    extent(im.width, im.height, 1),
                );
            }
            [im.width as f32 / w as f32, im.height as f32 / h as f32]
        })
        .collect();
    (
        t.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        }),
        sizes,
    )
}
/// Fixed layers of the misc texture array, followed by sign pictures and paintings.
pub(crate) mod misc {
    use super::*;
    pub(crate) const SIZE: u32 = 256;
    pub(crate) const RAIN: u32 = 0;
    pub(crate) const SNOW: u32 = 1;
    pub(crate) const SHADOW: u32 = 2;
    pub(crate) const WATER: u32 = 3;
    pub(crate) const VIGNETTE: u32 = 4;
    pub(crate) const WHITE: u32 = 5;
    /// `block/breaking/0..9.png`.
    pub(crate) const BREAKING: u32 = 6;
    /// `particle/puff_0..7.png`.
    pub(crate) const PUFF: u32 = 16;
    /// `particle/puff_large_0..3.png`.
    pub(crate) const PUFF_LARGE: u32 = 24;
    pub(crate) const FIRE: u32 = 28;
    pub(crate) const FIRE_SOUL: u32 = 29;
    pub(crate) const FIRE_BLUE: u32 = 30;
    pub(crate) const HEART: u32 = 31;
    pub(crate) const NOTE: u32 = 32;
    pub(crate) const BUBBLE: u32 = 33;
    pub(crate) const FIREFLY: u32 = 34;
    /// `particle/splash_rain_0..3.png`.
    pub(crate) const SPLASH: u32 = 35;
    pub(crate) const BUBBLE_LAVA: u32 = 39;
    pub(crate) const PUMPKIN: u32 = 40;
    pub(crate) const ART_BACKING: u32 = 41;
    pub(crate) const BLOOD_RAIN: u32 = 42;
    pub(crate) const SIGN_PICTURES: u32 = 43;
    fn paths() -> Vec<String> {
        let mut v: Vec<String> = [
            "environment/rain.png",
            "environment/snow.png",
            "misc/shadow.png",
            "misc/water.png",
            "misc/vignette.png",
            "misc/white.png",
        ]
        .map(String::from)
        .to_vec();
        v.extend((0..10).map(|i| format!("block/breaking/{i}.png")));
        v.extend((0..8).map(|i| format!("particle/puff_{i}.png")));
        v.extend((0..4).map(|i| format!("particle/puff_large_{i}.png")));
        v.extend(
            [
                "particle/fire.png",
                "particle/fire_soul.png",
                "particle/fire_blue.png",
                "particle/heart.png",
                "particle/note.png",
                "particle/bubble.png",
                "particle/firefly.png",
            ]
            .map(String::from),
        );
        v.extend((0..4).map(|i| format!("particle/splash_rain_{i}.png")));
        v.extend(
            [
                "particle/bubble_lava.png",
                "misc/pumpkinblur.png",
                "art/backing.png",
                "environment/rain_blood.png",
            ]
            .map(String::from),
        );
        debug_assert_eq!(v.len(), SIGN_PICTURES as usize);
        v.extend(bta_assets::SIGN_PICTURES.map(|name| format!("gui/sign/{name}.png")));
        v
    }
    /// Nearest-neighbour resample so every layer tiles with plain `fract(uv)`.
    fn resample(im: &RgbaImage) -> Vec<u8> {
        let n = SIZE as usize;
        let mut out = vec![0u8; n * n * 4];
        if im.width == 0 || im.height == 0 {
            out.fill(255);
            return out;
        }
        // Animated strips (pumpkin blur, vignette) keep their first square frame.
        let h = im.height.min(im.width.max(1) * 8);
        for y in 0..n {
            let sy = y * h as usize / n;
            for x in 0..n {
                let sx = x * im.width as usize / n;
                let i = (sy * im.width as usize + sx) * 4;
                out[(y * n + x) * 4..][..4].copy_from_slice(&im.rgba[i..i + 4]);
            }
        }
        out
    }
    pub(crate) fn build(
        d: &Device,
        q: &Queue,
        assets: &PreparedAssets,
    ) -> (TextureView, rustc_hash::FxHashMap<String, u32>) {
        let mut names = paths();
        let mut paintings = rustc_hash::FxHashMap::default();
        let art_dir = assets
            .cache_dir
            .join(bta_assets::paths::ASSETS_DIR)
            .join("textures/art");
        let mut motives: Vec<String> = std::fs::read_dir(&art_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|n| n.strip_suffix(".png").map(str::to_owned))
            .filter(|n| n != "backing")
            .collect();
        motives.sort();
        for m in motives {
            paintings.insert(m.clone(), names.len() as u32);
            names.push(format!("art/{m}.png"));
        }
        let images: Vec<Vec<u8>> = names
            .par_iter()
            .map(|path| {
                let image = assets.load_texture(path).unwrap_or_default();
                resample(&image)
            })
            .collect();
        let layers = (images.len() as u32).min(d.limits().max_texture_array_layers);
        let t = texture(
            d,
            "misc effects array",
            extent(SIZE, SIZE, layers),
            TextureFormat::Rgba8Unorm,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            1,
        );
        let bytes: Vec<u8> = images.into_iter().take(layers as usize).flatten().collect();
        write(q, &t, 0, t.size(), &bytes);
        paintings.retain(|_, l| *l < layers);
        (
            t.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..Default::default()
            }),
            paintings,
        )
    }
}
// Every terrain layer is a 16×16 tile, so mip 4 is the final isolated texel.
const TERRAIN_MIP_LEVELS: u32 = 5;

fn fill_transparent_rgb(pixels: &mut [u8], levels: u32) {
    // Java scans each footprint from the requested level down, in X-major order.
    for tile in pixels.as_chunks_mut::<1024>().0 {
        let texels = tile.as_chunks_mut::<4>().0;
        for mip in (1..=levels).rev() {
            let side = 1 << mip;
            for y in (0..16).step_by(side) {
                for x in (0..16).step_by(side) {
                    let source = (x..x + side)
                        .flat_map(|px| (y..y + side).map(move |py| px + py * 16))
                        .map(|i| texels[i])
                        .find(|p| p[3] > 0);
                    if let Some([r, g, b, _]) = source {
                        for row in texels.as_chunks_mut::<16>().0.iter_mut().skip(y).take(side) {
                            for px in &mut row[x..x + side] {
                                if px[3] == 0 {
                                    *px = [r, g, b, 0];
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// Texture.blendColor combines two texels with integer alpha weights.
fn blend_texels(mut a: [u8; 4], mut b: [u8; 4]) -> [u8; 4] {
    let (mut aw, mut bw) = (u16::from(a[3]), u16::from(b[3]));
    let mut alpha = (aw + bw) / 2;
    match (aw, bw) {
        (0, 0) => (aw, bw) = (1, 1),
        (0, _) => {
            a = b;
            alpha /= 2;
        }
        (_, 0) => {
            b = a;
            alpha /= 2;
        }
        _ => {}
    }
    let mut pixel = [0, 0, 0, alpha as u8];
    for c in 0..3 {
        pixel[c] = ((u32::from(a[c]) * u32::from(aw) + u32::from(b[c]) * u32::from(bw))
            / u32::from(aw + bw)) as u8;
    }
    pixel
}

fn downsample<const N: usize>(
    pixels: &[u8],
    side: u32,
    smooth: bool,
    blend: impl Fn([u8; N], [u8; N]) -> [u8; N],
) -> Vec<u8> {
    let side = side as usize;
    let mut out = Vec::with_capacity(pixels.len() / 4);
    for tile in pixels.as_chunks::<N>().0.chunks_exact(side * side) {
        for y in (0..side).step_by(2) {
            for x in (0..side).step_by(2) {
                let i = y * side + x;
                let pixel = if smooth {
                    blend(
                        blend(tile[i], tile[i + 1]),
                        blend(tile[i + side], tile[i + side + 1]),
                    )
                } else {
                    tile[i]
                };
                out.extend_from_slice(&pixel);
            }
        }
    }
    out
}

fn icon_alpha_map(tile: &[u8; 1024]) -> [u16; 16] {
    std::array::from_fn(|y| {
        (0..16).fold(0, |bits, x| {
            bits | (u16::from(tile[(y * 16 + x) * 4 + 3] > 0) << x)
        })
    })
}

impl AtlasGpu {
    pub(crate) fn set_mipmaps(
        &mut self,
        q: &Queue,
        atlas: &bta_assets::atlas::BlockTextureArray,
        levels: u8,
        smooth: bool,
    ) {
        let levels = u32::from(levels).min(TERRAIN_MIP_LEVELS - 1);
        if self.mipmaps == (levels, smooth) {
            return;
        }
        self.mipmaps = (levels, smooth);
        if levels == 0 {
            return;
        }
        let layers = atlas.layers;
        let mut pixels = self.terrain_pixels.clone();
        fill_transparent_rgb(&mut pixels, levels);
        let mut masks = [atlas.cmask_bytes.clone(), atlas.emiss_bytes.clone()];
        for mip in 1..=levels {
            let side = 16 >> mip;
            pixels = downsample(&pixels, side * 2, smooth, blend_texels);
            write(
                q,
                &self.atlas_texture,
                mip,
                extent(side, side, layers),
                &pixels,
            );
            for (mask, texture) in masks.iter_mut().zip(&self.mask_textures) {
                // Prepared masks already encode alpha in the single channel.
                *mask = downsample(mask, side * 2, smooth, |[a], [b]| [a.midpoint(b)]);
                write(q, texture, mip, extent(side, side, layers), mask);
            }
            for &layer in &self.animated_layers {
                if u32::from(layer) >= atlas.layers {
                    continue;
                }
                let start = usize::from(layer) * 1024;
                let rgba = self.terrain_pixels[start..start + 1024].try_into().unwrap();
                self.upload_animated_mip(q, layer, rgba, mip);
            }
        }
    }

    pub(crate) fn restore_animated_layers(
        &mut self,
        q: &Queue,
        atlas: &bta_assets::BlockTextureArray,
    ) {
        for layer in std::mem::take(&mut self.animated_layers) {
            if u32::from(layer) >= atlas.layers {
                if let Some(animation) = self
                    .item_animations
                    .iter()
                    .find(|animation| animation.layer == layer)
                {
                    let rgba = animation.frames_rgba[..1024].try_into().unwrap();
                    self.icon_pixels[usize::from(layer)] = icon_alpha_map(rgba);
                    self.upload_animated_mip(q, layer, rgba, 0);
                }
                continue;
            }
            let rgba: &[u8; 1024] = atlas.layer_rgba(layer).try_into().expect("16x16 RGBA tile");
            let start = usize::from(layer) * 1024;
            self.terrain_pixels[start..start + 1024].copy_from_slice(rgba);
            self.upload_animated_mip(q, layer, rgba, 0);
        }
        // The next frame rebuilds enabled higher levels using the static filter.
        self.mipmaps.0 = 0;
    }

    /// Animated textures use nearest decimation in Java for both mipmap types.
    pub(crate) fn upload_layer(&mut self, q: &Queue, layer: u16, rgba: &[u8; 1024]) {
        self.animated_layers.insert(layer);
        let start = usize::from(layer) * 1024;
        if start >= self.terrain_pixels.len() {
            self.icon_pixels[usize::from(layer)] = icon_alpha_map(rgba);
            self.upload_animated_mip(q, layer, rgba, 0);
            return;
        }
        self.terrain_pixels[start..start + 1024].copy_from_slice(rgba);
        for mip in 0..=self.mipmaps.0 {
            self.upload_animated_mip(q, layer, rgba, mip);
        }
    }

    fn upload_animated_mip(&self, q: &Queue, layer: u16, rgba: &[u8; 1024], mip: u32) {
        let side = 16 >> mip;
        let stride = 1usize << mip;
        let mut pixels = [0; 1024];
        let count = (side * side) as usize;
        for (i, pixel) in pixels.as_chunks_mut::<4>().0[..count]
            .iter_mut()
            .enumerate()
        {
            let side = side as usize;
            let src = (i / side * 16 + i % side) * stride * 4;
            pixel.copy_from_slice(&rgba[src..src + 4]);
        }
        q.write_texture(
            TexelCopyTextureInfo {
                mip_level: mip,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: u32::from(layer),
                },
                ..self.atlas_texture.as_image_copy()
            },
            &pixels[..count * 4],
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 4),
                rows_per_image: Some(side),
            },
            extent(side, side, 1),
        );
    }
    pub(crate) fn new(
        d: &Device,
        q: &Queue,
        assets: &PreparedAssets,
        skin_set: &crate::entities_gpu::SkinSet,
    ) -> Result<Self> {
        let a = &assets.atlas;
        ensure!(
            a.width == 16
                && a.height == 16
                && a.layers > 0
                && a.layers <= d.limits().max_texture_array_layers
                && a.layers <= 16384
                && a.rgba_bytes.len() == a.layers as usize * 1024,
            "unsupported prepared block texture array dimensions"
        );
        // Preserve prepared block layer IDs. Inventory and hand draws can then
        // use the same sampler and the same instanced batch for item icons.
        let mut names = assets
            .registry
            .items
            .iter()
            .filter_map(|item| item.icon_texture.as_deref())
            .chain(
                assets
                    .registry
                    .creative_catalog
                    .iter()
                    .flatten()
                    .filter_map(|c| c.icon_texture.as_deref()),
            )
            .filter_map(|id| id.strip_prefix("minecraft:item/"))
            .map(str::to_owned)
            // Partly filled buckets have sprites no catalog entry references.
            .chain(
                bta_world::ItemStack::bucket_icon_variants()
                    .into_iter()
                    .map(|(_, icon)| icon),
            )
            .collect::<Vec<_>>();
        names.sort_unstable();
        names.dedup();
        let icons = names
            .par_iter()
            .map(|name| {
                let path = format!("item/{name}.png");
                match assets.load_texture(&path) {
                    Ok(image) => {
                        let animation = if image.height > image.width {
                            let metadata = assets
                                .cache_dir
                                .join(bta_assets::paths::ASSETS_DIR)
                                .join("textures")
                                .join(format!("{path}.mcmeta"));
                            std::fs::read(metadata).ok().and_then(|metadata| {
                                bta_assets::atlas::decode_item_animation(&image, &metadata)
                            })
                        } else {
                            None
                        };
                        let first = animation
                            .as_ref()
                            .map(|animation| animation.frames_rgba[..1024].to_vec())
                            .or_else(|| {
                                bta_assets::atlas::normalize_texture(&image)
                                    .frames
                                    .into_iter()
                                    .next()
                            })?;
                        Some((first, animation))
                    }
                    Err(_) => None,
                }
            })
            .collect::<Vec<_>>();
        let mut base = a.rgba_bytes.clone();
        // BTA's DynamicTextureWaterStill/Flow desaturate water to grayscale when
        // biome water tinting is enabled so colormap/water/default.png tints it cleanly.
        for (layer, name) in a.layer_names.iter().enumerate() {
            if name.ends_with("fluid/water/still") || name.ends_with("fluid/water/flowing") {
                let start = layer * 1024;
                if let Some(slice) = base.get_mut(start..start + 1024) {
                    for px in slice.as_chunks_mut::<4>().0 {
                        let g =
                            ((u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2])) / 3) as u8;
                        px[0] = g;
                        px[1] = g;
                        px[2] = g;
                    }
                }
            }
        }
        let mut icon_layers = BTreeMap::new();
        let mut item_animations = Vec::new();
        for (name, icon) in names.into_iter().zip(icons) {
            if let Some((pixels, animation)) = icon {
                let layer = u16::try_from(base.len() / 1024)?;
                icon_layers.insert(name, layer);
                base.extend_from_slice(&pixels);
                if let Some(mut animation) = animation {
                    animation.layer = layer;
                    item_animations.push(animation);
                }
            }
        }
        let layers = (base.len() / 1024) as u32;
        ensure!(
            layers <= d.limits().max_texture_array_layers,
            "combined block/item atlas needs {layers} layers"
        );
        let item_layers = assets
            .registry
            .items
            .iter()
            .map(|i| {
                let icon = i.icon_texture.as_deref().unwrap_or("");
                let layer = icon
                    .strip_prefix("minecraft:item/")
                    .and_then(|n| icon_layers.get(n).copied())
                    .unwrap_or_else(|| a.layer(icon));
                (i.id, layer)
            })
            .collect::<BTreeMap<u16, u16>>();
        // Keyed by the runtime stack, so tagged catalog entries (bucket `State`/
        // `Charges` in the item Data) land on the metadata their stack carries
        // instead of colliding with the untagged entry of the same id/meta.
        let stack_layers = assets
            .registry
            .creative_catalog
            .iter()
            .flatten()
            .filter_map(|c| {
                let icon = c.icon_texture.as_deref()?;
                let layer = icon
                    .strip_prefix("minecraft:item/")
                    .and_then(|n| icon_layers.get(n).copied())
                    .unwrap_or_else(|| a.layer(icon));
                let stack = bta_world::ItemStack::from_creative_entry(c);
                (item_layers.get(&c.id) != Some(&layer)).then_some(((stack.id, stack.meta), layer))
            })
            .chain(
                bta_world::ItemStack::bucket_icon_variants()
                    .into_iter()
                    .filter_map(|(s, icon)| Some(((s.id, s.meta), *icon_layers.get(&icon)?))),
            )
            .collect();
        let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
        let tex = texture(
            d,
            "block texture array",
            extent(16, 16, layers),
            TextureFormat::Rgba8Unorm,
            usage,
            TERRAIN_MIP_LEVELS,
        );
        write(q, &tex, 0, tex.size(), &base);
        let icon_pixels = base
            .as_chunks::<1024>()
            .0
            .iter()
            .map(icon_alpha_map)
            .collect();
        let mask_texture = |label, bytes: &[u8]| -> Result<Texture> {
            ensure!(
                bytes.len() == a.layers as usize * 256,
                "invalid {label} array"
            );
            let tex = texture(
                d,
                label,
                extent(16, 16, a.layers),
                TextureFormat::R8Unorm,
                usage,
                TERRAIN_MIP_LEVELS,
            );
            write(q, &tex, 0, tex.size(), bytes);
            Ok(tex)
        };
        let mask_textures = [
            mask_texture("block color masks", &a.cmask_bytes)?,
            mask_texture("block emission masks", &a.emiss_bytes)?,
        ];
        let [cmask, emiss] = mask_textures.each_ref().map(|tex| {
            tex.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..Default::default()
            })
        });
        let mut flags = vec![0u32; layers as usize];
        for (layer, flag) in flags.iter_mut().take(a.layers as usize).enumerate() {
            let cs = &a.cmask_bytes[layer * 256..(layer + 1) * 256];
            let cmode = if cs.iter().all(|&b| b == 0) {
                0u32
            } else if cs.iter().all(|&b| b == 255) {
                1u32
            } else {
                2u32
            };
            let es = &a.emiss_bytes[layer * 256..(layer + 1) * 256];
            let emode = if es.iter().all(|&b| b == 0) {
                0u32
            } else if es.iter().all(|&b| b == 255) {
                1u32
            } else {
                2u32
            };
            let fluid_top = a.layer_names[layer].ends_with("fluid/water/still")
                || a.layer_names[layer].ends_with("fluid/lava/still");
            *flag = cmode | (emode << 2) | (u32::from(fluid_top) << 4);
        }
        // BlockModelWireRedstone colours the whole dust texture (setColorOpaque3f).
        for name in [
            "minecraft:block/wire_redstone_straight",
            "minecraft:block/wire_redstone_cross",
        ] {
            let layer = usize::from(a.layer(name));
            if layer != 0 && layer < flags.len() {
                flags[layer] = (flags[layer] & !3) | 1;
            }
        }
        let layer_flags = crate::gpu::buffer(
            d,
            "layer flags",
            (flags.len().max(1) * 4) as u64,
            BufferUsages::STORAGE | BufferUsages::COPY_DST,
        );
        q.write_buffer(&layer_flags, 0, bytemuck::cast_slice(&flags));
        let atlas = tex.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
        let light_texture = texture(
            d,
            "BTA lightmap",
            extent(16, 16, 1),
            TextureFormat::Rgba8Unorm,
            usage,
            1,
        );
        let light = light_texture.create_view(&Default::default());
        let nearest = d.create_sampler(&SamplerDescriptor {
            label: Some("nearest texel"),
            mipmap_filter: MipmapFilterMode::Linear,
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            ..Default::default()
        });
        let linear = d.create_sampler(&SamplerDescriptor {
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let gui = &assets.gui_sprites;
        let (font, _) = if assets.font.page_count > 0 {
            image_array(d, q, "BTA font pages", &assets.font_texture_pages())
        } else {
            let fallback;
            let image = if let Some(image) = assets.gui.get("ascii.png") {
                image
            } else {
                fallback = crate::fallback_font::fallback_font();
                &fallback
            };
            image_array(d, q, "fallback ASCII font", &[image])
        };
        let images = crate::ui::UiSprite::KEYS
            .iter()
            .map(|k| gui.get(k).unwrap())
            .chain(
                gui.tooltip_styles
                    .iter()
                    .flat_map(|s| [&s.inner, &s.border]),
            )
            .collect::<Vec<_>>();
        let (sprites, sprite_sizes) = image_array(d, q, "native UI sprites", &images);
        let (celestial, _) = image_array(d, q, "sun and moon", &[&gui.sun, &gui.moon]);
        let (skins, _) = image_array(
            d,
            q,
            "entity skins",
            &skin_set.images.iter().collect::<Vec<_>>(),
        );
        let (misc, painting_layers) = misc::build(d, q, assets);
        let backdrop = gui
            .load_title_background(0)
            .ok()
            .filter(|im| im.width > 0)
            .map(|im| image_view(d, q, "title backdrop", &im))
            .unwrap_or_else(|| {
                image_view(
                    d,
                    q,
                    "blank backdrop",
                    &RgbaImage {
                        width: 1,
                        height: 1,
                        rgba: vec![0, 0, 0, 255],
                    },
                )
            });
        let background = image_view(
            d,
            q,
            "menu background",
            assets.gui.get("background.png").unwrap_or(&RgbaImage {
                width: 1,
                height: 1,
                rgba: vec![80, 65, 48, 255],
            }),
        );
        Ok(Self {
            atlas,
            cmask,
            emiss,
            layer_flags,
            icon_pixels,
            item_animations,
            item_layers,
            stack_layers,
            light,
            font,
            sprites,
            backdrop,
            skins,
            celestial,
            aurora: image_view(
                d,
                q,
                "aurora",
                &assets
                    .load_texture("environment/aurora.png")
                    .unwrap_or_else(|_| RgbaImage {
                        width: 1,
                        height: 1,
                        rgba: vec![0; 4],
                    }),
            ),
            misc,
            painting_layers,
            atlas_texture: tex,
            mask_textures,
            terrain_pixels: base[..a.rgba_bytes.len()].to_vec(),
            mipmaps: (0, true),
            animated_layers: Default::default(),
            sprite_sizes,
            background,
            background_opaque: assets
                .gui
                .get("background.png")
                .is_none_or(|im| im.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)),
            nearest,
            linear,
            light_texture,
            custom_lightmaps: ["environment/lightmap0.png", "environment/lightmap1.png"].map(
                |path| {
                    assets
                        .load_texture(path)
                        .ok()
                        .filter(|img| img.width >= 2 && img.height >= 32)
                },
            ),
            last_light: None,
        })
    }
    pub(crate) fn update(
        &mut self,
        q: &Queue,
        frame: &crate::FrameWorld<'_>,
        effects: &crate::FrameEffects,
        config: &crate::RendererConfig,
    ) {
        let dimension = usize::from(effects.dimension == crate::Dimension::Nether);
        let mode = lightmap_mode(
            frame,
            effects,
            config,
            self.custom_lightmaps[dimension].is_some(),
        );
        let brightness = effects
            .brightness_setting
            .unwrap_or(effects.lightmap_gamma + 0.5)
            .clamp(0., 1.);
        let key = (mode, brightness);
        if self.last_light == Some(key) {
            return;
        }
        let rgba = match mode {
            LightmapMode::Fullbright => [[255; 4]; 256],
            LightmapMode::Custom { ambient, dimension } => custom_lightmap(
                self.custom_lightmaps[dimension].as_ref().unwrap(),
                ambient,
                brightness,
            ),
            LightmapMode::Color { ambient, min_light } => {
                world_lightmap(None, ambient, brightness, min_light)
            }
            LightmapMode::Gray {
                darkness,
                min_light,
            } => world_lightmap(Some(darkness), 0., brightness, min_light),
        };
        write(
            q,
            &self.light_texture,
            0,
            self.light_texture.size(),
            bytemuck::cast_slice(&rgba),
        );
        self.last_light = Some(key);
    }
}

/// LightmapHelper samples the sky rows at the daylight column and block rows at column zero.
fn custom_lightmap(image: &RgbaImage, ambient: f32, brightness: f32) -> [[u8; 4]; 256] {
    let width = image.width as usize;
    let daylight = ((ambient - 0.2) / 0.8).clamp(0.0, 1.0);
    let column = (daylight * (width - 2) as f32).floor() as usize;
    std::array::from_fn(|i| {
        let sky = 4 * ((i / 16) * width + column);
        let block = 4 * ((16 + i % 16) * width);
        let mut color = [255; 4];
        for (channel, out) in color[..3].iter_mut().enumerate() {
            let value = (f32::from(image.rgba[sky + channel]) / 255.
                + f32::from(image.rgba[block + channel]) / 255.)
                .min(1.);
            let inv = 1. - value;
            let curve = 1. - inv * inv * inv * inv;
            *out = ((value * (1. - brightness) + curve * brightness) * 255.) as u8;
        }
        color
    })
}

fn world_lightmap(
    gray_sky_darken: Option<f32>,
    ambient: f32,
    brightness: f32,
    min_light: f32,
) -> [[u8; 4]; 256] {
    let pixels = lightmap_for_world(
        gray_sky_darken.unwrap_or_default(),
        ambient,
        brightness,
        gray_sky_darken.is_none(),
        min_light,
        false,
    );
    std::array::from_fn(|i| {
        let [r, g, b] = pixels[i / 16][i % 16];
        [r, g, b, 255]
    })
}

#[cfg(test)]
mod tests {
    use super::{blend_texels, downsample, fill_transparent_rgb, world_lightmap};

    fn rgb_digest(pixels: &[[u8; 4]; 256]) -> u64 {
        pixels
            .iter()
            .flat_map(|rgba| &rgba[..3])
            .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
            })
    }

    #[test]
    fn lightmap_ramps_interpolation_and_brightness() {
        {
            use super::{LightmapMode, WorldType, lightmap_mode};
            use bta_world::{Sim, Weather, World};

            let config = crate::RendererConfig {
                colorized_lightmap: true,
                custom_lightmap: true,
                ..Default::default()
            };
            for (kind, weather, ambient, min_light, expected) in [
                (
                    WorldType::OverworldDefault,
                    Weather::Clear,
                    1.,
                    0.05,
                    0x97d3_38d7_4c22_3730,
                ),
                (
                    WorldType::OverworldDefault,
                    Weather::Rain,
                    0.75,
                    0.05,
                    0xfca3_a0e1_dc9e_00f8,
                ),
                (
                    WorldType::OverworldDefault,
                    Weather::Storm,
                    0.578125,
                    0.05,
                    0xca61_03dc_266e_b581,
                ),
                (
                    WorldType::OverworldHell,
                    Weather::Clear,
                    0.2,
                    0.05,
                    0xcec8_5045_166e_5bf2,
                ),
                (
                    WorldType::Nether,
                    Weather::Clear,
                    0.2,
                    0.15,
                    0x0d07_86f3_c62f_5fd1,
                ),
            ] {
                let mut sim = Sim::new(World::new(77, kind)).unwrap();
                sim.seasons.time = 6000;
                sim.weather_manager.override_weather(weather, 1000, 1.);
                let world = crate::FrameWorld::from_sim(&sim, 6, 0.5);
                let effects = crate::FrameEffects::default();
                assert_eq!(
                    lightmap_mode(&world, &effects, &config, false),
                    LightmapMode::Color { ambient, min_light }
                );
                assert_eq!(
                    rgb_digest(&world_lightmap(None, ambient, 0.5, min_light)),
                    expected,
                    "{kind:?} {weather:?}",
                );
                if weather == Weather::Storm {
                    let img = bta_assets::RgbaImage {
                        width: 34,
                        height: 32,
                        rgba: (0..32)
                            .flat_map(|y| {
                                (0..34).flat_map(move |x| {
                                    [
                                        (x * 3 + y * 2) as u8,
                                        (x + y * 5) as u8,
                                        (x * 4 + y) as u8,
                                        255,
                                    ]
                                })
                            })
                            .collect(),
                    };
                    assert_eq!(
                        lightmap_mode(&world, &effects, &config, true),
                        LightmapMode::Custom {
                            ambient,
                            dimension: 0
                        }
                    );
                    assert_eq!(
                        rgb_digest(&super::custom_lightmap(&img, ambient, 0.5)),
                        0x3366_dc66_8277_1aa5
                    );
                }
            }
            for (brightness, expected) in [(0., 0xe691_4ed0_a600_733e), (1., 0xecd7_d2fa_b2e3_f252)]
            {
                assert_eq!(
                    rgb_digest(&world_lightmap(None, 0.2, brightness, 0.15)),
                    expected
                );
            }
            let source = World::new(77, WorldType::Debug);
            let world = crate::FrameWorld {
                source: Some(&source),
                ..Default::default()
            };
            assert_eq!(
                lightmap_mode(
                    &world,
                    &crate::FrameEffects::default(),
                    &crate::RendererConfig::default(),
                    false
                ),
                LightmapMode::Gray {
                    darkness: 0.,
                    min_light: 1.
                }
            );
            assert_eq!(world_lightmap(Some(0.), 1., 0., 1.), [[255; 4]; 256]);
        }
        {
            use super::{LightmapMode, WorldType, lightmap_mode};
            use bta_world::{InputFrame, Sim, Weather, World};

            let mut sim = Sim::new(World::new(77, WorldType::OverworldDefault)).unwrap();
            sim.weather_manager
                .override_weather(Weather::Clear, 1000, 1.);
            let darkness_at = |time| sim.sky_darkness_at(bta_world::SeasonState::new(time), 1.);
            sim.seasons.time = (10000..10700)
                .find(|&time| darkness_at(time) == 3 && darkness_at(time + 1) == 4)
                .unwrap();
            sim.step(InputFrame::default()).unwrap();
            assert_eq!(sim.smoothed_sky_darkness(0.), 3.);
            assert_eq!(sim.smoothed_sky_darkness(1.), 3.);
            assert_eq!(sim.sky_darkness(1.), 4);
            sim.step(InputFrame::default()).unwrap();
            let world = crate::FrameWorld::from_sim(&sim, 6, 0.5);
            let mut effects = crate::FrameEffects::default();
            let config = crate::RendererConfig::default();
            let mode = lightmap_mode(&world, &effects, &config, false);
            let LightmapMode::Gray {
                darkness,
                min_light,
            } = mode
            else {
                panic!("expected gray lightmap")
            };
            assert_eq!(darkness, 3.005);
            assert_eq!(
                rgb_digest(&world_lightmap(Some(darkness), 0., 0.5, min_light)),
                0x4e9b_d893_9cd8_bb15
            );
            effects.photo_ortho = Some(crate::OrthoCamera::default());
            assert_eq!(
                lightmap_mode(&world, &effects, &config, false),
                LightmapMode::Gray {
                    darkness: 4.,
                    min_light: 0.05
                }
            );
            assert_eq!(
                rgb_digest(&world_lightmap(Some(4.), 0., 0.5, 0.05)),
                0xe807_8c2d_7b25_3afa
            );
            effects.fullbright = true;
            assert_eq!(
                lightmap_mode(&world, &effects, &config, true),
                LightmapMode::Fullbright
            );
        }
        {
            let mut image = bta_assets::RgbaImage {
                width: 4,
                height: 32,
                rgba: vec![0; 4 * 32 * 4],
            };
            image.rgba[4 * (4 * 7 + 2)] = 80;
            image.rgba[4 * (4 * (16 + 5)) + 1] = 120;
            let day = super::custom_lightmap(&image, 1., 0.);
            assert_eq!(day[7 * 16 + 5], [80, 120, 0, 255]);
            let night = super::custom_lightmap(&image, 0.2, 0.);
            assert_eq!(night[7 * 16 + 5], [0, 120, 0, 255]);
        }
        {
            let moody = world_lightmap(Some(0.), 1., 0., 0.05);
            let default = world_lightmap(Some(0.), 1., 0.5, 0.05);
            let bright = world_lightmap(Some(0.), 1., 1., 0.05);
            // Mid-level block light (sky=0, block=8) shows clear Moody < Default < Bright ordering.
            assert!(
                moody[8][0] < default[8][0],
                "{:?} vs {:?}",
                moody[8],
                default[8]
            );
            assert!(
                default[8][0] < bright[8][0],
                "{:?} vs {:?}",
                default[8],
                bright[8]
            );
            // Nether min_light=0.15 lifts dark cells above Overworld min_light=0.05.
            let nether = world_lightmap(Some(0.), 1., 0.5, 0.15);
            assert!(nether[0][0] > default[0][0]);
        }
    }

    #[test]
    fn terrain_mip_and_transparent_bleed() {
        {
            let tile = [
                [255, 0, 0, 255],
                [0, 255, 0, 0],
                [0, 0, 255, 255],
                [0, 0, 255, 255],
            ];
            assert_eq!(
                downsample(tile.as_flattened(), 2, false, blend_texels),
                tile[0]
            );
            assert_eq!(
                downsample(tile.as_flattened(), 2, true, blend_texels),
                [50, 0, 204, 159],
            );
        }
        {
            let mut tiles = [[0; 1024]; 2];
            tiles[0][4..8].copy_from_slice(&[0, 255, 0, 255]);
            tiles[0][64..68].copy_from_slice(&[255, 0, 0, 255]);
            fill_transparent_rgb(tiles.as_flattened_mut(), 1);
            assert_eq!(&tiles[0][..4], &[255, 0, 0, 0]);
            assert_eq!(&tiles[0][8..12], &[0; 4]);
            assert_eq!(tiles[1], [0; 1024]);
        }
    }
}
