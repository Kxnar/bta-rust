//! Extra BTA GUI textures beyond the renderer's fixed [`bta_render::UiSprite`] set.
//!
//! * [`PixelSprite`]: small sprites (`hotbar_selector3.png`, achievement frames,
//!   heart variants...) decoded once and emitted as run-length rectangles, which keeps
//!   them pixel exact at any GUI scale.
//! * [`SheetAtlas`]: the large container sheets (`container.png`, `dispenser.png`,
//!   `trommel.png`, `blastfurnace.png`, `creative.png`, the guidebook, sign plaque and
//!   achievement frames) packed into one image, upscaled 4x with nearest filtering and
//!   cached under the data directory. [`install`] appends it to the prepared title
//!   background list, so the renderer's backdrop texture can show it in game; the 4x
//!   upscale keeps the backdrop's linear sampler from blurring texel edges at GUI
//!   scales 2-4.

use bta_assets::{PreparedAssets, RgbaImage};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

/// Nearest-neighbour upscale applied to the sheet atlas.
pub(crate) const ATLAS_UPSCALE: u32 = 4;
const ATLAS_WIDTH: u32 = 1024;
const PAD: u32 = 2;

/// `(name, path relative to textures/, crop [x, y, w, h] or None for the opaque bbox)`.
pub(crate) const SHEETS: &[(&str, &str, Option<[u32; 4]>)] = &[
    ("world_folder", "gui/sprites/misc/button_folder.png", None),
    (
        "world_folder_hover",
        "gui/sprites/misc/button_folder_highlighted.png",
        None,
    ),
    ("label_scroll", "gui/scroll.png", Some([0, 0, 113, 34])),
    (
        "container",
        "gui/container/container.png",
        Some([0, 0, 176, 222]),
    ),
    (
        "dispenser",
        "gui/container/dispenser.png",
        Some([0, 0, 176, 166]),
    ),
    (
        "activator",
        "gui/container/activator.png",
        Some([0, 0, 190, 166]),
    ),
    (
        "flag_editor",
        "gui/container/flag_editor.png",
        Some([0, 0, 176, 255]),
    ),
    (
        "trommel",
        "gui/container/trommel.png",
        Some([0, 0, 256, 192]),
    ),
    (
        "blastfurnace",
        "gui/container/blastfurnace.png",
        Some([0, 0, 256, 166]),
    ),
    (
        "furnace",
        "gui/container/furnace.png",
        Some([0, 0, 256, 166]),
    ),
    (
        "creative",
        "gui/container/creative.png",
        Some([0, 0, 300, 168]),
    ),
    (
        "guidebook",
        "gui/container/guidebook/guidebook.png",
        Some([0, 0, 256, 256]),
    ),
    ("doom", "gui/hud/doom.png", Some([0, 0, 256, 256])),
    ("sign", "entity/sign.png", Some([0, 0, 64, 32])),
    (
        "ach_normal",
        "gui/sprites/screen/achievement/achievement.png",
        None,
    ),
    (
        "ach_special",
        "gui/sprites/screen/achievement/achievement_special.png",
        None,
    ),
    (
        "ach_secret",
        "gui/sprites/screen/achievement/achievement_secret.png",
        None,
    ),
    ("toast", "gui/sprites/toast.png", None),
    (
        "toast_music",
        "gui/sprites/toast_music.png",
        Some([0, 0, 160, 32]),
    ),
    (
        "guide_cover",
        "gui/container/guidebook/cover.png",
        Some([0, 0, 256, 256]),
    ),
    (
        "guide_mob",
        "gui/container/guidebook/mob.png",
        Some([0, 0, 256, 256]),
    ),
    (
        "switch",
        "gui/sprites/widgets/switch/switch.png",
        Some([0, 0, 200, 20]),
    ),
    (
        "switch_hl",
        "gui/sprites/widgets/switch/switch_highlighted.png",
        Some([0, 0, 200, 20]),
    ),
    (
        "switch_bg",
        "gui/sprites/widgets/switch/switch_background.png",
        Some([0, 0, 200, 20]),
    ),
    (
        "switch_dis",
        "gui/sprites/widgets/switch/switch_disabled.png",
        Some([0, 0, 200, 20]),
    ),
    (
        "slider_bg",
        "gui/sprites/widgets/slider/slider_background.png",
        Some([0, 0, 200, 20]),
    ),
    ("hud_designer", "gui/designer_bg.png", Some([0, 0, 16, 16])),
    (
        "controller_layout",
        "gui/controller/layout.png",
        Some([0, 0, 232, 164]),
    ),
    (
        "slider",
        "gui/sprites/widgets/slider/slider.png",
        Some([0, 0, 8, 20]),
    ),
    (
        "slider_disabled",
        "gui/sprites/widgets/slider/slider_disabled.png",
        Some([0, 0, 8, 20]),
    ),
    (
        "slider_hl",
        "gui/sprites/widgets/slider/slider_highlighted.png",
        Some([0, 0, 8, 20]),
    ),
    (
        "button",
        "gui/sprites/widgets/button/button.png",
        Some([0, 0, 200, 20]),
    ),
    (
        "button_hl",
        "gui/sprites/widgets/button/button_highlighted.png",
        Some([0, 0, 200, 20]),
    ),
    ("guide_slot", "gui/sprites/screen/guidebook/slot.png", None),
];

/// A small sprite as horizontal runs of identical pixels.
macro_rules! art_sheet {
    ($s:literal, $w:literal, $h:literal) => {
        (
            concat!("art_", $s),
            concat!("art/", $s, ".png"),
            Some([0, 0, $w, $h]),
        )
    };
}

/// `ScreenPaintingPicker` art textures (`minecraft:art/<suffix>`), sheet `art_<suffix>`,
/// in `ArtType` order.
pub(crate) const ART_SHEETS: &[(&str, &str, Option<[u32; 4]>)] = &[
    art_sheet!("kebab", 16, 16),
    art_sheet!("aztec", 16, 16),
    art_sheet!("alban", 16, 16),
    art_sheet!("aztec2", 16, 16),
    art_sheet!("bomb", 16, 16),
    art_sheet!("plant", 16, 16),
    art_sheet!("wasteland", 16, 16),
    art_sheet!("geology", 16, 16),
    art_sheet!("cactus_bird", 16, 16),
    art_sheet!("pool", 32, 16),
    art_sheet!("courbet", 32, 16),
    art_sheet!("sea", 32, 16),
    art_sheet!("sunset", 32, 16),
    art_sheet!("creebet", 32, 16),
    art_sheet!("allegory", 32, 16),
    art_sheet!("wanderer", 16, 32),
    art_sheet!("graham", 16, 32),
    art_sheet!("monologue", 16, 32),
    art_sheet!("match", 32, 32),
    art_sheet!("bust", 32, 32),
    art_sheet!("stage", 32, 32),
    art_sheet!("void", 32, 32),
    art_sheet!("skull_and_roses", 32, 32),
    art_sheet!("fighters", 64, 32),
    art_sheet!("the_bull", 64, 32),
    art_sheet!("dresses", 48, 48),
    art_sheet!("the_blanket", 48, 48),
    art_sheet!("dod_fagel", 48, 48),
    art_sheet!("skeleton", 64, 48),
    art_sheet!("donkey_kong", 64, 48),
    art_sheet!("death_and_the_maiden", 64, 48),
    art_sheet!("the_box", 48, 64),
    art_sheet!("the_golden_apple", 48, 64),
    art_sheet!("pointer", 64, 64),
    art_sheet!("pigscene", 64, 64),
    art_sheet!("burning_skull", 64, 64),
];

#[derive(Clone, Debug, Default)]
pub(crate) struct PixelSprite {
    pub(crate) size: [u32; 2],
    /// `(x, y, len, rgba)`
    pub(crate) runs: Vec<(u16, u16, u16, [u8; 4])>,
}

impl PixelSprite {
    pub(crate) fn from_image(img: &RgbaImage) -> Self {
        let mut runs = vec![];
        for y in 0..img.height {
            let mut x = 0;
            while x < img.width {
                let at = |x: u32| {
                    let i = ((y * img.width + x) * 4) as usize;
                    [
                        img.rgba[i],
                        img.rgba[i + 1],
                        img.rgba[i + 2],
                        img.rgba[i + 3],
                    ]
                };
                let c = at(x);
                let start = x;
                while x < img.width && at(x) == c {
                    x += 1;
                }
                if c[3] > 0 {
                    runs.push((start as u16, y as u16, (x - start) as u16, c));
                }
            }
        }
        Self {
            size: [img.width, img.height],
            runs,
        }
    }
}

type PixelCache = Mutex<HashMap<String, Option<Arc<PixelSprite>>>>;

fn pixel_cache() -> &'static PixelCache {
    static CACHE: OnceLock<PixelCache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Decode (once) a sprite under `textures/`; `None` if it is missing.
pub(crate) fn pixel_sprite(assets: &PreparedAssets, rel: &str) -> Option<Arc<PixelSprite>> {
    let mut cache = pixel_cache().lock().ok()?;
    cache
        .entry(rel.to_string())
        .or_insert_with(|| {
            assets
                .load_texture(rel)
                .ok()
                .map(|img| Arc::new(PixelSprite::from_image(&img)))
        })
        .clone()
}

/// Compose the board with the picture using TileEntityRendererSign's
/// ZERO/SRC_COLOR blend. The barricade replaces the wood entirely.
pub(super) fn sign_face(
    assets: &PreparedAssets,
    paint: Option<&str>,
    picture: &str,
    dim: bool,
) -> Option<Arc<PixelSprite>> {
    let mut cache = pixel_cache().lock().ok()?;
    cache
        .entry(format!(
            "sign-face/{}/{picture}/{dim}",
            paint.unwrap_or("plain")
        ))
        .or_insert_with(|| {
            let path = paint.map_or_else(
                || "entity/sign.png".to_string(),
                |s| format!("entity/sign/{s}.png"),
            );
            let wood = assets.load_texture(&path).ok()?;
            let image = (picture != "none")
                .then(|| assets.load_texture(&format!("gui/sign/{picture}.png")).ok())
                .flatten();
            let width = (wood.width * 24 / 64).max(image.as_ref().map_or(0, |i| i.width));
            let height = (wood.height * 12 / 32).max(image.as_ref().map_or(0, |i| i.height));
            if width == 0 || height == 0 {
                return None;
            }
            let mut face = RgbaImage {
                width,
                height,
                rgba: Vec::with_capacity((width * height * 4) as usize),
            };
            for y in 0..height {
                for x in 0..width {
                    let u = ((2 * width + 24 * x) * wood.width) / (64 * width);
                    let v = ((2 * height + 12 * y) * wood.height) / (32 * height);
                    let base = ((u + v * wood.width) * 4) as usize;
                    let mut texel = [255; 4];
                    let shade = |v: u8| {
                        if dim {
                            ((3 * u16::from(v) + 2) / 4) as u8
                        } else {
                            v
                        }
                    };
                    for (v, &channel) in texel[..3].iter_mut().zip(&wood.rgba[base..base + 3]) {
                        *v = shade(channel);
                    }
                    if let Some(img) = &image {
                        let offset = ((x * img.width / width
                            + (y * img.height / height) * img.width)
                            * 4) as usize;
                        // Discard transparent texels before multiplying. On the
                        // unselected cards GL tints both draw calls separately.
                        if img.rgba[offset + 3] != 0 {
                            for (v, &pixel) in
                                texel[..3].iter_mut().zip(&img.rgba[offset..offset + 3])
                            {
                                *v = if picture == "barricade" {
                                    shade(pixel)
                                } else {
                                    ((u16::from(*v) * u16::from(shade(pixel)) + 127) / 255) as u8
                                };
                            }
                        }
                    }
                    face.rgba.extend_from_slice(&texel);
                }
            }
            Some(Arc::new(PixelSprite::from_image(&face)))
        })
        .clone()
}

/// The packed sheet atlas registered as an extra title background.
#[derive(Clone, Debug)]
pub(crate) struct SheetAtlas {
    /// Index for `BtaRenderer::set_title_backdrop`.
    pub(crate) backdrop_index: usize,
    /// Title backgrounds that exist before the atlas entry.
    pub(crate) title_backgrounds: usize,
    /// Atlas size in source texels (before the upscale).
    pub(crate) size: [u32; 2],
    entries: HashMap<String, [u32; 4]>,
}

impl SheetAtlas {
    /// `[x, y, w, h]` of a sheet inside the atlas (source texels).
    pub(crate) fn entry(&self, name: &str) -> Option<[u32; 4]> {
        self.entries.get(name).copied()
    }

    /// UV rectangle `[u0, v0, u1, v1]` of `src` (texels inside sheet `name`).
    pub(crate) fn uv(&self, name: &str, src: [f32; 4]) -> Option<[f32; 4]> {
        let [ex, ey, _, _] = self.entry(name)?;
        let [w, h] = self.size.map(|v| v as f32);
        let x = ex as f32 + src[0];
        let y = ey as f32 + src[1];
        Some([x / w, y / h, (x + src[2]) / w, (y + src[3]) / h])
    }
}

/// Installed atlas. Each install after a [`reset`] leaks one small `SheetAtlas`
/// (asset pack reloads only).
static ATLAS: std::sync::RwLock<Option<&'static SheetAtlas>> = std::sync::RwLock::new(None);

/// The installed atlas, if [`install`] ran in this process.
pub(crate) fn atlas() -> Option<&'static SheetAtlas> {
    ATLAS.read().ok().and_then(|a| *a)
}

/// Forget the sheet atlas and decoded sprites so the next [`install`] and
/// [`pixel_sprite`] read the (asset pack) textures of the newly loaded assets.
pub(crate) fn reset() {
    if let Ok(mut a) = ATLAS.write() {
        *a = None;
    }
    if let Ok(mut c) = pixel_cache().lock() {
        c.clear();
    }
}

/// Number of genuine title-screen backgrounds (excluding the sheet atlas).
pub(crate) fn title_background_count(assets: &PreparedAssets) -> usize {
    match atlas() {
        Some(a) => a
            .title_backgrounds
            .min(assets.gui_sprites.title_backgrounds.len()),
        None => assets.gui_sprites.title_backgrounds.len(),
    }
}

fn crop(img: &RgbaImage, r: Option<[u32; 4]>) -> RgbaImage {
    let [x0, y0, w, h] = r.unwrap_or_else(|| {
        // Opaque bounding box.
        let (mut minx, mut miny, mut maxx, mut maxy) = (img.width, img.height, 0, 0);
        for y in 0..img.height {
            for x in 0..img.width {
                if img.rgba[((y * img.width + x) * 4 + 3) as usize] > 0 {
                    minx = minx.min(x);
                    miny = miny.min(y);
                    maxx = maxx.max(x + 1);
                    maxy = maxy.max(y + 1);
                }
            }
        }
        if maxx <= minx {
            [0, 0, img.width, img.height]
        } else {
            [0, 0, maxx, maxy]
        }
    });
    let w = w.min(img.width.saturating_sub(x0));
    let h = h.min(img.height.saturating_sub(y0));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y0 + h {
        let i = ((y * img.width + x0) * 4) as usize;
        rgba.extend_from_slice(&img.rgba[i..i + (w * 4) as usize]);
    }
    RgbaImage {
        width: w,
        height: h,
        rgba,
    }
}

/// Shelf-pack `sizes` into rows of `ATLAS_WIDTH`; returns positions and total height.
fn pack(sizes: &[[u32; 2]]) -> (Vec<[u32; 2]>, u32) {
    let mut out = vec![[0, 0]; sizes.len()];
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i][1]));
    let (mut x, mut y, mut row) = (0, 0, 0);
    for i in order {
        let [w, h] = sizes[i];
        if x + w + PAD > ATLAS_WIDTH {
            x = 0;
            y += row + PAD;
            row = 0;
        }
        out[i] = [x, y];
        x += w + PAD;
        row = row.max(h);
    }
    (out, y + row)
}

fn atlas_path(assets: &PreparedAssets) -> PathBuf {
    let tag: String = assets
        .cache_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "cache".into())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    crate::config::data_dir().join("gui-cache").join(format!(
        "sheets-{tag}-x{ATLAS_UPSCALE}-v{}-{}.png",
        3,
        SHEETS.len() + ART_SHEETS.len() + bta_assets::SIGN_BOARD_COLORS.len()
    ))
}

/// Install the sheet atlas (logging failures) and share the assets.
pub(crate) fn shared(mut assets: PreparedAssets) -> std::sync::Arc<PreparedAssets> {
    if let Err(e) = install(&mut assets) {
        tracing::warn!("GUI sheet atlas unavailable: {e:#}");
    }
    std::sync::Arc::new(assets)
}

/// Build (or reuse) the sheet atlas and append it to the title background list.
/// Call before the assets are shared with a renderer. Missing sheets are skipped.
pub(crate) fn install(assets: &mut PreparedAssets) -> anyhow::Result<()> {
    if let Some(a) = atlas() {
        let path = atlas_path(assets);
        let list = &mut assets.gui_sprites.title_backgrounds;
        if list.len() == a.title_backgrounds {
            list.push(path);
        }
        return Ok(());
    }
    let mut images = vec![];
    for (name, rel, region) in SHEETS.iter().chain(ART_SHEETS) {
        if let Ok(img) = assets.load_texture(rel) {
            images.push((name.to_string(), crop(&img, *region)));
        }
    }
    for color in bta_assets::SIGN_BOARD_COLORS {
        if let Ok(img) = assets.load_texture(&format!("entity/sign/{color}.png")) {
            images.push((format!("sign-board-{color}"), img));
        }
    }
    anyhow::ensure!(!images.is_empty(), "no GUI sheets in the prepared cache");
    let sizes: Vec<[u32; 2]> = images.iter().map(|(_, i)| [i.width, i.height]).collect();
    let (pos, height) = pack(&sizes);
    let size = [ATLAS_WIDTH, height.next_power_of_two().max(64)];
    let path = atlas_path(assets);
    if !path.is_file() {
        let u = ATLAS_UPSCALE;
        let (w, h) = (size[0] * u, size[1] * u);
        let mut out = image::RgbaImage::new(w, h);
        for ((_, img), [px, py]) in images.iter().zip(&pos) {
            for y in 0..img.height {
                for x in 0..img.width {
                    let i = ((y * img.width + x) * 4) as usize;
                    let c = image::Rgba([
                        img.rgba[i],
                        img.rgba[i + 1],
                        img.rgba[i + 2],
                        img.rgba[i + 3],
                    ]);
                    for dy in 0..u {
                        for dx in 0..u {
                            out.put_pixel((px + x) * u + dx, (py + y) * u + dy, c);
                        }
                    }
                }
            }
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
        out.save_with_format(&tmp, image::ImageFormat::Png)?;
        std::fs::rename(&tmp, &path)?;
    }
    let entries = images
        .iter()
        .zip(&pos)
        .map(|((name, img), [x, y])| (name.clone(), [*x, *y, img.width, img.height]))
        .collect();
    let list = &mut assets.gui_sprites.title_backgrounds;
    let atlas = SheetAtlas {
        backdrop_index: list.len(),
        title_backgrounds: list.len(),
        size,
        entries,
    };
    list.push(path);
    if let Ok(mut slot) = ATLAS.write() {
        *slot = Some(Box::leak(Box::new(atlas)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_and_packing() {
        let img = RgbaImage {
            width: 3,
            height: 2,
            rgba: vec![
                1, 1, 1, 255, 1, 1, 1, 255, 0, 0, 0, 0, //
                2, 2, 2, 255, 3, 3, 3, 128, 3, 3, 3, 128,
            ],
        };
        let s = PixelSprite::from_image(&img);
        assert_eq!(
            s.runs,
            vec![
                (0, 0, 2, [1, 1, 1, 255]),
                (0, 1, 1, [2, 2, 2, 255]),
                (1, 1, 2, [3, 3, 3, 128])
            ]
        );
        let (pos, h) = pack(&[[600, 100], [600, 50], [300, 40]]);
        assert_eq!(pos[0], [0, 0]);
        assert_eq!(pos[1], [0, 102]);
        assert_eq!(pos[2], [602, 102]);
        assert_eq!(h, 152);
        let c = crop(&img, None);
        assert_eq!((c.width, c.height), (3, 2));
        let c = crop(&img, Some([1, 1, 5, 5]));
        assert_eq!((c.width, c.height), (2, 1));
    }
}
