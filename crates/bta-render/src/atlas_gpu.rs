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
    pub light: TextureView,
    pub font: TextureView,
    pub background: TextureView,
    pub background_opaque: bool,
    pub nearest: Sampler,
    pub linear: Sampler,
    light_texture: Texture,
    last_light: Option<(f32, f32)>,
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
            bytes_per_row: Some(size.width * 4),
            rows_per_image: Some(size.height),
        },
        size,
    );
}
fn image_view(d: &Device, q: &Queue, name: &str, image: &RgbaImage) -> TextureView {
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
        let font = assets
            .gui
            .get("font/default/font_00.png")
            .or_else(|| assets.gui.get("ascii.png"))
            .map_or_else(
                || image_view(d, q, "fallback ASCII", &crate::ui::fallback_font()),
                |img| image_view(d, q, "BTA font", img),
            );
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
            item_layers,
            light,
            font,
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
    pub fn update(&mut self, q: &Queue, season: SeasonState, partial: f32, gamma: f32) {
        let key = (season.ambient_brightness(partial), gamma.clamp(0., 1.));
        if self.last_light == Some(key) {
            return;
        }
        let rgba = LightmapHelper::generate_colorized_lightmap(key.0, key.1);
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
