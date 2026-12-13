//! Asset Packs and Language Packs page components: `SelectedTexturePackListComponent`,
//! `AvailableTexturePackListComponent`, `LanguagePackListComponent` and their
//! `ShortcutComponent`s (Open Folder, Apply Asset Packs).
//!
//! Selection edits only change [`GameConfig::asset_packs`] (`GameSettings.SKIN`);
//! "Apply Asset Packs" reloads the assets (`TexturePackList.refreshIfReady`). A
//! language click stores `GameSettings.LANGUAGE` and reloads translations at once.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bta_assets::RgbaImage;
use bta_assets::packs::{self, AssetPack, LanguagePack, PackManifest};

use super::Page;
use crate::config::GameConfig;
use crate::gui::sheets::PixelSprite;
use crate::gui::{GuiContext, Rgba, Ui, WHITE};

/// Entry height and pitch (`BUTTON_HEIGHT = 32`, rows every 35 px from `y + 3`).
const ENTRY_H: f32 = 32.0;
const PITCH: f32 = 35.0;
/// Text colour `0x808080`.
const GRAY: Rgba = [0x80, 0x80, 0x80, 255];
/// `TextFormatting.RED`.
const RED: Rgba = [0xFF, 0x55, 0x55, 255];
/// "No asset packs found :(" (`0x5F7F7F7F`).
const EMPTY: Rgba = [0x7F, 0x7F, 0x7F, 0x5F];
/// `AvailableTexturePackListComponent.tick`: rescan every 40 ticks.
const RESCAN: Duration = Duration::from_secs(2);

/// One pack-page row of the options pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PackRow {
    OpenAssetFolder,
    ApplyAssetPacks,
    SelectedAssets,
    AvailableAssets,
    OpenLanguageFolder,
    Languages,
}

impl PackRow {
    pub(crate) fn label(self) -> &'static str {
        match self {
            PackRow::OpenAssetFolder | PackRow::OpenLanguageFolder => "Open Folder",
            PackRow::ApplyAssetPacks => "Apply Asset Packs",
            PackRow::SelectedAssets | PackRow::AvailableAssets | PackRow::Languages => "",
        }
    }

    /// `ShortcutComponent`: a centred 200x20 button in a 24 px row.
    pub(crate) fn is_shortcut(self) -> bool {
        matches!(
            self,
            PackRow::OpenAssetFolder | PackRow::ApplyAssetPacks | PackRow::OpenLanguageFolder
        )
    }
}

/// What a pack row asks the options screen to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PackEvent {
    /// `config.asset_packs` changed (saved; applied by "Apply Asset Packs").
    Selection,
    Apply,
    OpenFolder(PathBuf),
    /// `config.language` changed.
    Language,
}

#[derive(Clone, Debug)]
struct Drag {
    file_name: String,
    /// Mouse y and the entry's y when the drag started.
    start_mouse: f32,
}

/// Scanned packs and decoded thumbnails, refreshed while a pack page is open.
#[derive(Clone, Debug, Default)]
pub(crate) struct PacksState {
    assets: Vec<AssetPack>,
    languages: Vec<LanguagePack>,
    scanned: Option<(Page, Instant)>,
    thumbs: HashMap<String, Option<Arc<PixelSprite>>>,
    drag: Option<Drag>,
}

/// `pack.png` drawn into a 32x32 quad (nearest sampling).
fn thumb_sprite(img: &RgbaImage) -> Arc<PixelSprite> {
    let n = ENTRY_H as u32;
    let mut rgba = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let sx = (x * img.width / n).min(img.width.saturating_sub(1));
            let sy = (y * img.height / n).min(img.height.saturating_sub(1));
            let i = ((sy * img.width + sx) * 4) as usize;
            rgba.extend_from_slice(img.rgba.get(i..i + 4).unwrap_or(&[0; 4]));
        }
    }
    Arc::new(PixelSprite::from_image(&RgbaImage {
        width: n,
        height: n,
        rgba,
    }))
}

impl PacksState {
    /// Rescan the folders when a pack page opens, and the asset packs every two
    /// seconds while it stays open (`tick`).
    pub(crate) fn refresh(&mut self, page: Page) {
        if !matches!(page, Page::AssetPacks | Page::LanguagePacks) {
            self.scanned = None;
            self.drag = None;
            return;
        }
        let stale = match self.scanned {
            Some((p, t)) => p != page || (page == Page::AssetPacks && t.elapsed() >= RESCAN),
            None => true,
        };
        if !stale {
            return;
        }
        if page == Page::AssetPacks {
            let fresh = crate::packs::available_asset_packs();
            // Keep decoded thumbnails of packs that did not change.
            let fps: Vec<(String, u64)> = self
                .assets
                .iter()
                .map(|p| (p.file_name.clone(), p.fingerprint))
                .collect();
            self.thumbs.retain(|k, _| {
                k.is_empty()
                    || fresh.iter().any(|p| {
                        &p.file_name == k && fps.iter().any(|(n, f)| n == k && *f == p.fingerprint)
                    })
            });
            self.assets = fresh;
        } else {
            self.languages = packs::scan_language_packs(&crate::packs::language_dir());
        }
        self.scanned = Some((page, Instant::now()));
    }

    /// Selected packs that exist, lowest priority first (`selectedPacks`).
    fn selected(&self, config: &GameConfig) -> Vec<AssetPack> {
        packs::select_packs(&self.assets, &config.asset_packs)
            .into_iter()
            .cloned()
            .collect()
    }

    fn available(&self, config: &GameConfig) -> Vec<&AssetPack> {
        self.assets
            .iter()
            .filter(|p| !config.asset_packs.contains(&p.file_name))
            .collect()
    }

    pub(crate) fn height(&self, row: PackRow, config: &GameConfig) -> f32 {
        match row {
            PackRow::SelectedAssets => 3.0 + (1 + self.selected(config).len()) as f32 * PITCH,
            PackRow::AvailableAssets => match self.available(config).len() {
                0 => 20.0,
                n => 3.0 + n as f32 * PITCH,
            },
            // Java reports `n * 32` while drawing every 35 px; the pitch is used here
            // so the last language is not cut off at the end of the pane.
            PackRow::Languages => 3.0 + self.languages.len() as f32 * PITCH,
            _ => super::layout::ROW,
        }
    }

    fn thumb(
        &mut self,
        ctx: &GuiContext<'_>,
        pack: Option<&AssetPack>,
    ) -> Option<Arc<PixelSprite>> {
        let key = pack.map_or(String::new(), |p| p.file_name.clone());
        let entry = self.thumbs.entry(key).or_insert_with(|| match pack {
            Some(p) => p.thumbnail.as_ref().map(thumb_sprite),
            None => packs::default_thumbnail(&ctx.assets.cache_dir).map(|i| thumb_sprite(&i)),
        });
        entry.clone().or_else(|| {
            ctx.assets
                .load_texture("gui/unknown_pack.png")
                .ok()
                .map(|i| thumb_sprite(&i))
        })
    }

    /// Draw a list row at `[x, y, w]`; entries are only drawn when fully inside
    /// `clip` (like the other pane widgets).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &mut GuiContext<'_>,
        row: PackRow,
        x: f32,
        y: f32,
        w: f32,
        clip: [f32; 2],
    ) -> Option<PackEvent> {
        if row.is_shortcut() {
            let b = [(x + w / 2.0).floor() - 100.0, y + 2.0, 200.0, 20.0];
            if b[1] < clip[0] || b[1] + 20.0 > clip[1] || !ui.button(b, row.label(), true) {
                return None;
            }
            return Some(match row {
                PackRow::ApplyAssetPacks => PackEvent::Apply,
                PackRow::OpenLanguageFolder => PackEvent::OpenFolder(crate::packs::language_dir()),
                _ => PackEvent::OpenFolder(crate::packs::asset_pack_dir()),
            });
        }
        match row {
            PackRow::SelectedAssets => self.draw_selected(ui, ctx, x, y, w, clip),
            PackRow::AvailableAssets => self.draw_available(ui, ctx, x, y, w, clip),
            PackRow::Languages => self.draw_languages(ui, ctx, x, y, w, clip),
            _ => None,
        }
    }

    fn draw_available(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &mut GuiContext<'_>,
        x: f32,
        y: f32,
        w: f32,
        clip: [f32; 2],
    ) -> Option<PackEvent> {
        let list: Vec<AssetPack> = self.available(ctx.config).into_iter().cloned().collect();
        if list.is_empty() {
            if y + 4.0 >= clip[0] && y + 12.0 <= clip[1] {
                ui.centered(x + w / 2.0, y + 4.0, "No asset packs found :(", EMPTY);
            }
            return None;
        }
        let mut event = None;
        for (i, pack) in list.iter().enumerate() {
            let ey = y + 3.0 + i as f32 * PITCH;
            if ey < clip[0] || ey + ENTRY_H > clip[1] {
                continue;
            }
            let r = [x, ey, w, ENTRY_H];
            let hover = self.drag.is_none() && ui.hovered(r);
            let thumb = self.thumb(ctx, Some(pack));
            entry(
                ui,
                thumb.as_deref(),
                &pack.manifest,
                r,
                hover,
                hover.then_some("+"),
            );
            if hover
                && (ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed)
                && !ui.consumed
            {
                ui.consumed = true;
                ui.clicks += 1;
                // `setTexturePack`: appended as the highest priority.
                ctx.config.asset_packs.push(pack.file_name.clone());
                event = Some(PackEvent::Selection);
            }
        }
        event
    }

    fn draw_selected(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &mut GuiContext<'_>,
        x: f32,
        y: f32,
        w: f32,
        clip: [f32; 2],
    ) -> Option<PackEvent> {
        let selected = self.selected(ctx.config);
        let total_h = 3.0 + (1 + selected.len()) as f32 * PITCH;
        let mouse = ui.mouse;
        let mut event = None;

        // Drop a dragged entry (`TexturePackButton.onRelease`).
        if let Some(d) = self.drag.clone()
            && !ui.input.down
        {
            self.drag = None;
            let inside =
                mouse[0] >= x && mouse[0] <= x + w && mouse[1] >= y && mouse[1] <= y + total_h;
            let packs = &mut ctx.config.asset_packs;
            let before = packs.clone();
            if !inside {
                packs.retain(|n| n != &d.file_name);
            } else {
                // `shiftAmount = draggedY / 32` (Java integer division).
                let shift = ((mouse[1] - d.start_mouse) / ENTRY_H).trunc() as i64;
                shift_pack(packs, &selected, &d.file_name, shift);
            }
            return (*packs != before).then_some(PackEvent::Selection);
        }
        let shift = self
            .drag
            .as_ref()
            .map(|d| ((mouse[1] - d.start_mouse) / ENTRY_H).trunc() as i64);
        let dragged_index = self
            .drag
            .as_ref()
            .and_then(|d| selected.iter().position(|p| p.file_name == d.file_name));

        // Index 0 is the Default pack; selected packs follow.
        let mut dragged_draw = None;
        for i in 0..=selected.len() {
            let pack = i.checked_sub(1).map(|j| &selected[j]);
            let base_y = y + 3.0 + i as f32 * PITCH;
            if dragged_index.is_some_and(|d| d + 1 == i) {
                dragged_draw = Some((i, base_y));
                continue;
            }
            let mut ey = base_y;
            if let (Some(d), Some(s), true) = (dragged_index, shift, i > 0) {
                let (j, d) = (i as i64 - 1, d as i64);
                if s < 0 && j < d && j >= d + s {
                    ey += PITCH;
                }
                if s > 0 && j > d && j <= d + s {
                    ey -= PITCH;
                }
            }
            if ey < clip[0] || ey + ENTRY_H > clip[1] {
                continue;
            }
            let r = [x, ey, w, ENTRY_H];
            let hover = self.drag.is_none() && ui.hovered(r);
            let thumb = self.thumb(ctx, pack);
            let manifest = pack.map_or_else(PackManifest::default_pack, |p| p.manifest.clone());
            let button = (hover && pack.is_some()).then_some("-");
            let minus = entry(ui, thumb.as_deref(), &manifest, r, hover, button);
            let Some(pack) = pack else { continue };
            if !hover || ui.consumed {
                continue;
            }
            if (minus && ui.input.pressed) || ui.input.right_pressed {
                // `unsetTexturePack`.
                ui.consumed = true;
                ui.clicks += 1;
                ctx.config.asset_packs.retain(|n| n != &pack.file_name);
                event = Some(PackEvent::Selection);
            } else if ui.input.pressed {
                ui.consumed = true;
                self.drag = Some(Drag {
                    file_name: pack.file_name.clone(),
                    start_mouse: mouse[1],
                });
            }
        }
        if let (Some((i, base_y)), Some(d)) = (dragged_draw, &self.drag) {
            let ey = base_y + (mouse[1] - d.start_mouse);
            let pack = &selected[i - 1];
            let thumb = self.thumb(ctx, Some(pack));
            if ey >= clip[0] - ENTRY_H && ey <= clip[1] {
                entry(
                    ui,
                    thumb.as_deref(),
                    &pack.manifest,
                    [x, ey, w, ENTRY_H],
                    true,
                    None,
                );
            }
        }
        event
    }

    fn draw_languages(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &mut GuiContext<'_>,
        x: f32,
        y: f32,
        w: f32,
        clip: [f32; 2],
    ) -> Option<PackEvent> {
        let mut event = None;
        for (i, lang) in self.languages.iter().enumerate() {
            let ey = y + 3.0 + i as f32 * PITCH;
            if ey < clip[0] || ey + ENTRY_H > clip[1] {
                continue;
            }
            if ctx.config.language == lang.id {
                highlight(ui, [x, ey, w, ENTRY_H]);
            }
            let cx = x + w / 2.0;
            let name = ui.ellipsize(&lang.display_name(), w);
            ui.centered(cx, ey + 1.0, &name, WHITE);
            let credits = if lang.credits.is_empty() {
                "Unknown Credits".to_string()
            } else {
                lang.credits.join(", ")
            };
            let credits = ui.ellipsize(&credits, w);
            ui.centered(cx, ey + 12.0, &credits, GRAY);
            let r = [x, ey, w, ENTRY_H];
            if ui.hovered(r) && ui.input.pressed && !ui.consumed {
                ui.consumed = true;
                ui.clicks += 1;
                if ctx.config.language != lang.id {
                    ctx.config.language = lang.id.clone();
                    event = Some(PackEvent::Language);
                }
            }
        }
        event
    }
}

/// `TexturePackList.shiftPack` on the stored selection. `selected` is the subset
/// that exists, in stored order; missing packs keep their stored slots.
fn shift_pack(packs: &mut [String], selected: &[AssetPack], name: &str, shift: i64) {
    let order: Vec<&str> = selected.iter().map(|p| p.file_name.as_str()).collect();
    let Some(cur) = order.iter().position(|n| *n == name) else {
        return;
    };
    if shift == 0 {
        return;
    }
    let new = (cur as i64 + shift).clamp(0, order.len() as i64 - 1) as usize;
    let mut moved: Vec<&str> = order.clone();
    let item = moved.remove(cur);
    moved.insert(new, item);
    // Write the new order back into the slots the existing packs occupied.
    let mut it = moved.into_iter().map(str::to_owned);
    for slot in packs.iter_mut() {
        if order.contains(&slot.as_str())
            && let Some(n) = it.next()
        {
            *slot = n;
        }
    }
}

/// Hover/selection box: a `0x808080` frame 2 px outside, black 1 px outside.
fn highlight(ui: &mut Ui<'_>, r: [f32; 4]) {
    ui.fill([r[0] - 2.0, r[1] - 2.0, r[2] + 4.0, r[3] + 4.0], GRAY);
    ui.fill(
        [r[0] - 1.0, r[1] - 1.0, r[2] + 2.0, r[3] + 2.0],
        [0, 0, 0, 255],
    );
}

/// One `TexturePackButton`. Returns whether the mouse is over its `+`/`-` button.
fn entry(
    ui: &mut Ui<'_>,
    thumb: Option<&PixelSprite>,
    m: &PackManifest,
    r: [f32; 4],
    highlighted: bool,
    button: Option<&str>,
) -> bool {
    let [x, y, w, h] = r;
    if highlighted {
        highlight(ui, r);
    }
    if let Some(t) = thumb {
        ui.pixel_sprite(t, x, y, 1.0);
    }
    let tx = x + h + 2.0;
    let mut version_color = GRAY;
    let (name, line1, line2) = if m.is_broken() {
        version_color = RED;
        (
            format!("\u{a7}c{}", m.name),
            m.line1.as_str(),
            m.line2.as_str(),
        )
    } else if m.is_compatible() {
        (m.name.clone(), m.line1.as_str(), m.line2.as_str())
    } else {
        version_color = RED;
        (
            format!("\u{a7}c{}", m.name),
            "Outdated pack!",
            "This pack was not made for this version of BTA!",
        )
    };
    let mut right = x + w;
    let mut over_button = false;
    if let Some(label) = button {
        let b = [x + w - 21.0, y + (h - 20.0) / 2.0, 20.0, 20.0];
        over_button = ui.hovered(b);
        // Drawn without consuming the click: the row decides what it means.
        let consumed = ui.consumed;
        ui.consumed = true;
        ui.button(b, label, true);
        ui.consumed = consumed;
        right -= 23.0;
    }
    let vw = ui.width(&m.pack_version);
    ui.text_flat(right - vw - 2.0, y + 1.0, &m.pack_version, version_color);
    let max = (right - vw - 6.0 - tx).max(0.0);
    let name = ui.ellipsize(&name, max);
    ui.text_flat(tx, y + 1.0, &name, WHITE);
    let max = (x + w - tx).max(0.0);
    let line1 = ui.ellipsize(line1, max);
    ui.text_flat(tx, y + 12.0, &line1, GRAY);
    let line2 = ui.ellipsize(line2, max);
    ui.text_flat(tx, y + 22.0, &line2, GRAY);
    over_button
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(name: &str) -> AssetPack {
        AssetPack {
            file_name: name.into(),
            source: packs::PackSource::Dir(name.into()),
            manifest: PackManifest::default_pack(),
            thumbnail: None,
            fingerprint: 0,
        }
    }

    #[test]
    fn options_packs_rows_and_shifting() {
        {
            let sel = [pack("a"), pack("b"), pack("c")];
            let mut v: Vec<String> = ["a", "gone", "b", "c"].map(String::from).to_vec();
            shift_pack(&mut v, &sel, "a", 1);
            assert_eq!(v, ["b", "gone", "a", "c"]);
            shift_pack(&mut v, &sel, "a", 9);
            assert_eq!(v, ["b", "gone", "c", "a"]);
            shift_pack(&mut v, &sel, "a", -9);
            assert_eq!(v, ["a", "gone", "b", "c"]);
            shift_pack(&mut v, &sel, "x", 1);
            assert_eq!(v, ["a", "gone", "b", "c"]);
        }
        {
            let mut st = PacksState {
                assets: vec![pack("a.zip"), pack("b")],
                ..Default::default()
            };
            let mut c = GameConfig::default();
            assert_eq!(st.height(PackRow::SelectedAssets, &c), 38.0);
            assert_eq!(st.height(PackRow::AvailableAssets, &c), 73.0);
            c.asset_packs = vec!["b".into(), "a.zip".into(), "missing".into()];
            assert_eq!(st.height(PackRow::SelectedAssets, &c), 108.0);
            assert_eq!(st.height(PackRow::AvailableAssets, &c), 20.0);
            st.languages = vec![LanguagePack::default_language()];
            assert_eq!(st.height(PackRow::Languages, &c), 38.0);
            assert_eq!(st.height(PackRow::ApplyAssetPacks, &c), 24.0);
            assert!(PackRow::ApplyAssetPacks.is_shortcut() && !PackRow::Languages.is_shortcut());
        }
    }
}
