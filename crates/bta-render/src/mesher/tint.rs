//! Biome, seasonal, and water colormap sampling across chunk edges.

use super::*;

pub(super) fn tint_palette(
    colormaps: &Colormaps,
    source: TintSource,
    n: &SectionNeighborhood,
    season: SeasonState,
) -> [u32; 256] {
    let Some(name) = source.colormap_name() else {
        return [0xffffff; 256];
    };
    // BTA BlockColorWater samples colormap/water/default.png per block with no 3x3 filter.
    if source == TintSource::Water {
        let Some(map) = colormaps.water() else {
            return [0xffffff; 256];
        };
        return std::array::from_fn(|i| {
            let (x, z) = ((i / 16) as i32, (i % 16) as i32);
            map.sample(n.temperature_at(x, z), n.humidity_at(x, z))
        });
    }
    let variants = [
        "overworld_spring",
        "overworld_summer",
        "overworld_fall",
        "overworld_winter",
    ];
    let (maps, t) = if season.default_colormap {
        let m = colormaps.get(name, "default");
        ([m, m], 0.)
    } else if let Some(fixed) = season.fixed {
        let m = colormaps.get(name, variants[fixed as usize]);
        ([m, m], 0.0f32)
    } else {
        let day = season.time.div_euclid(24000).rem_euclid(56);
        let prev = (day + 49) / 14 % 4;
        let t = ((day + 7) % 14) as f32 / 14.;
        (
            [prev as usize, (prev as usize + 1) % 4].map(|k| colormaps.get(name, variants[k])),
            t,
        )
    };
    if maps.iter().all(Option::is_none) {
        return [0xffffff; 256];
    }
    // Include a one-column halo so the tint filter spans chunk edges and corners.
    let samples: [u32; 18 * 18] = std::array::from_fn(|i| {
        let (x, z) = ((i / 18) as i32 - 1, (i % 18) as i32 - 1);
        let temperature = n.temperature_at(x, z);
        let humidity = n.humidity_at(x, z);
        let [a, b] = maps.map(|m| m.map_or(0xffffff, |m| m.sample(temperature, humidity)));
        [0, 8, 16].into_iter().fold(0, |color, k| {
            color
                | (((((a >> k) & 255u32) as f32 * (1. - t) + ((b >> k) & 255u32) as f32 * t)
                    as u32)
                    << k)
        })
    });
    std::array::from_fn(|i| {
        let start = 18 * (i / 16) + i % 16;
        let mut channels = [0; 3];
        for dx in 0..3 {
            for &color in &samples[start + dx * 18..][..3] {
                for (sum, shift) in channels.iter_mut().zip([0, 8, 16]) {
                    *sum += (color >> shift) & 255;
                }
            }
        }
        (channels[0] / 9) | ((channels[1] / 9) << 8) | ((channels[2] / 9) << 16)
    })
}
/// `Colors.allRedstoneColors[power]` from `misc/colors_redstone.png` (16x1).
pub(super) fn redstone_color(assets: &PreparedAssets, power: u8) -> u32 {
    static PALETTE: std::sync::OnceLock<[u32; 16]> = std::sync::OnceLock::new();
    let palette = PALETTE.get_or_init(|| {
        let fallback = std::array::from_fn(|i| {
            let f = i as f32 / 15.;
            let r = if i == 0 { 0.3 } else { f * 0.6 + 0.4 };
            let g = (f * f * 0.7 - 0.5).max(0.);
            ((r * 255.) as u32) << 16 | ((g * 255.) as u32) << 8
        });
        assets
            .load_texture("misc/colors_redstone.png")
            .ok()
            .filter(|im| im.width >= 16 && im.rgba.len() >= 64)
            .map_or(fallback, |im| {
                std::array::from_fn(|i| {
                    let p = &im.rgba[i * 4..i * 4 + 3];
                    u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2])
                })
            })
    });
    palette[usize::from(power.min(15))]
}
