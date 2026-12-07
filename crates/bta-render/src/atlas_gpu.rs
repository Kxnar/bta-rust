use crate::gpu::{extent, texture};
use anyhow::{Result, ensure};
use bta_assets::{PreparedAssets, RgbaImage};
use bta_world::{SeasonState, lighting::LightmapHelper};
use rayon::prelude::*;
use std::collections::BTreeMap;
use wgpu::*;

pub(crate) struct AtlasGpu {
    pub atlas: TextureView,
    pub item_layers: BTreeMap<u16, u16>,
    pub cmask: TextureView,
    pub emiss: TextureView,
    pub layer_flags: Buffer,
    pub icon_pixels: Vec<[u16; 16]>,
    pub light: TextureView,
    pub font: TextureView,
    pub sprites: TextureView,
    pub backdrop: TextureView,
    pub skins: TextureView,
    pub celestial: TextureView,
    pub sprite_sizes: Vec<[f32; 2]>,
    pub background: TextureView,
    pub background_opaque: bool,
    pub nearest: Sampler,
    pub linear: Sampler,
    light_texture: Texture,
    last_light: Option<(f32, f32, Option<u8>)>,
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
impl AtlasGpu {
    pub fn new(d: &Device, q: &Queue, assets: &PreparedAssets) -> Result<Self> {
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
            .filter_map(|id| id.strip_prefix("minecraft:item/"))
            .collect::<Vec<_>>();
        names.sort_unstable();
        names.dedup();
        let icons = names
            .par_iter()
            .map(|name| {
                let path = format!("item/{name}.png");
                match assets.load_texture(&path) {
                    Ok(image) => bta_assets::atlas::normalize_texture(&image)
                        .frames
                        .into_iter()
                        .next(),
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
        for (name, pixels) in names.into_iter().zip(icons) {
            if let Some(pixels) = pixels {
                let layer = u16::try_from(base.len() / 1024)?;
                icon_layers.insert(name, layer);
                base.extend_from_slice(&pixels);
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
            .collect();
        let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
        let tex = texture(
            d,
            "block texture array",
            extent(16, 16, layers),
            TextureFormat::Rgba8Unorm,
            usage,
            5,
        );
        write(q, &tex, 0, tex.size(), &base);
        let icon_pixels = base
            .as_chunks::<1024>()
            .0
            .iter()
            .map(|tile| {
                std::array::from_fn(|y| {
                    (0..16).fold(0, |bits, x| {
                        bits | (u16::from(tile[(y * 16 + x) * 4 + 3] > 0) << x)
                    })
                })
            })
            .collect();
        let mask_view = |label, bytes: &[u8]| -> Result<TextureView> {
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
                1,
            );
            write(q, &tex, 0, tex.size(), bytes);
            Ok(tex.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..Default::default()
            }))
        };
        let cmask = mask_view("block color masks", &a.cmask_bytes)?;
        let emiss = mask_view("block emission masks", &a.emiss_bytes)?;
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
            *flag = cmode | (emode << 2);
        }
        let layer_flags = crate::gpu::buffer(
            d,
            "layer flags",
            (flags.len().max(1) * 4) as u64,
            BufferUsages::STORAGE | BufferUsages::COPY_DST,
        );
        q.write_buffer(&layer_flags, 0, bytemuck::cast_slice(&flags));
        let mut pixels = base;
        for mip in 1..5 {
            let w = 16usize >> mip;
            let prev = w * 2;
            let mut next = vec![0; w * w * 4 * layers as usize];
            for (src, dst) in pixels
                .chunks_exact(prev * prev * 4)
                .zip(next.chunks_exact_mut(w * w * 4))
            {
                for y in 0..w {
                    for x in 0..w {
                        let mut sum = [0u32; 4];
                        for dy in 0..2 {
                            for dx in 0..2 {
                                let i = 4 * ((2 * y + dy) * prev + 2 * x + dx);
                                let alpha = u32::from(src[i + 3]);
                                sum[3] += alpha;
                                for k in 0..3 {
                                    sum[k] += u32::from(src[i + k]) * alpha;
                                }
                            }
                        }
                        let i = 4 * (y * w + x);
                        for k in 0..3 {
                            dst[i + k] = (sum[k] / sum[3].max(1)) as u8;
                        }
                        dst[i + 3] = (sum[3] / 4) as u8;
                    }
                }
            }
            write(q, &tex, mip, extent(w as u32, w as u32, layers), &next);
            pixels = next;
        }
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
            label: Some("pixel nearest, mip linear"),
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        let linear = d.create_sampler(&SamplerDescriptor {
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let gui = &assets.gui_sprites;
        let (font, _) = if assets.font.page_count > 0 {
            image_array(
                d,
                q,
                "BTA font pages",
                &gui.font_pages.iter().collect::<Vec<_>>(),
            )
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
            .collect::<Vec<_>>();
        let (sprites, sprite_sizes) = image_array(d, q, "native UI sprites", &images);
        let (celestial, _) = image_array(d, q, "sun and moon", &[&gui.sun, &gui.moon]);
        let empty = RgbaImage::default();
        let images = bta_assets::entity_geo::ENTITY_TEXTURES
            .iter()
            .map(|(key, _)| assets.entity_geo.texture(key).unwrap_or(&empty))
            .collect::<Vec<_>>();
        let (skins, _) = image_array(d, q, "entity skins", &images);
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
            item_layers,
            light,
            font,
            sprites,
            backdrop,
            skins,
            celestial,
            sprite_sizes,
            background,
            background_opaque: assets
                .gui
                .get("background.png")
                .is_none_or(|im| im.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)),
            nearest,
            linear,
            light_texture,
            last_light: None,
        })
    }
    pub fn update(
        &mut self,
        q: &Queue,
        season: SeasonState,
        partial: f32,
        gamma: f32,
        colorized: bool,
    ) {
        let key = (
            season.ambient_brightness(partial),
            gamma.clamp(0., 1.),
            (!colorized).then(|| season.sky_darkness(partial)),
        );
        if self.last_light == Some(key) {
            return;
        }
        let rgba = match key.2 {
            Some(dark) => LightmapHelper::generate_gray_lightmap(dark, key.1),
            None => LightmapHelper::generate_colorized_lightmap(key.0, key.1),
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
