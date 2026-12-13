//! `ScreenStats` (General / Blocks / Items) and the BTA `MusicToast`.

use super::{Action, GuiContext, GuiState, Rgba, Ui, WHITE, draw_item_icon, sheets};
use bta_world::ItemStack;
use std::time::Instant;

/// Seconds a music toast stays fully visible (plus slide in/out).
pub(crate) const MUSIC_TOAST_SECONDS: f32 = 5.0;
/// Alternate rows of the General list.
const ROW_GRAY: Rgba = [0x90, 0x90, 0x90, 255];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StatsTab {
    #[default]
    General,
    Blocks,
    Items,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct StatsState {
    pub(crate) tab: StatsTab,
    scroll: [f32; 3],
    blocks: ListSort,
    items: ListSort,
}

type StatRow = (u16, [Option<i64>; 3]);

#[derive(Clone, Debug, Default)]
struct ListSort {
    column: Option<usize>,
    ascending: bool,
    pressed: Option<usize>,
}

impl ListSort {
    fn click(&mut self, column: usize) {
        self.pressed = Some(column);
        if self.column != Some(column) {
            self.column = Some(column);
            self.ascending = false;
        } else if !self.ascending {
            self.ascending = true;
        } else {
            self.column = None;
        }
    }

    fn apply(&self, rows: &mut [StatRow]) {
        // Missing StatItem definitions come last in both directions. Ties
        // and the third (unsorted) mode use ascending numeric item ID.
        rows.sort_unstable_by(|(a, left), (b, right)| {
            let Some(c) = self.column else {
                return a.cmp(b);
            };
            match (left[c], right[c]) {
                (Some(x), Some(y)) if self.ascending => x.cmp(&y),
                _ => right[c].cmp(&left[c]),
            }
            .then_with(|| a.cmp(b))
        });
    }
}

/// `StatList.generalStats` order: `(lang key, unit)`.
pub(crate) const GENERAL_STATS: [(&str, Unit); 23] = [
    ("stat.startGame", Unit::Count),
    ("stat.createWorld", Unit::Count),
    ("stat.loadWorld", Unit::Count),
    ("stat.joinMultiplayer", Unit::Count),
    ("stat.leaveGame", Unit::Count),
    ("stat.playOneMinute", Unit::Time),
    ("stat.walkOneCm", Unit::Distance),
    ("stat.swimOneCm", Unit::Distance),
    ("stat.fallOneCm", Unit::Distance),
    ("stat.climbOneCm", Unit::Distance),
    ("stat.flyOneCm", Unit::Distance),
    ("stat.diveOneCm", Unit::Distance),
    ("stat.minecartOneCm", Unit::Distance),
    ("stat.boatOneCm", Unit::Distance),
    ("stat.pigOneCm", Unit::Distance),
    ("stat.jump", Unit::Count),
    ("stat.drop", Unit::Count),
    ("stat.damageDealt", Unit::Count),
    ("stat.damageTaken", Unit::Count),
    ("stat.deaths", Unit::Count),
    ("stat.mobKills", Unit::Count),
    ("stat.playerKills", Unit::Count),
    ("stat.fishCaught", Unit::Count),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Count,
    /// Ticks, shown like `StatBase.timeStatType`.
    Time,
    /// Centimetres, shown like `StatBase.distanceStatType`.
    Distance,
}

/// Format a stat value like the Java stat types.
pub(crate) fn format_stat(v: i64, unit: Unit) -> String {
    match unit {
        Unit::Count => {
            // Stat.numberFormat is NumberFormat.getIntegerInstance(Locale.US).
            let mut digits = v.to_string();
            let mut at = digits.len();
            while at > 3 + usize::from(v < 0) {
                at -= 3;
                digits.insert(at, ',');
            }
            digits
        }
        Unit::Time => {
            let s = v as f64 / 20.0;
            let m = s / 60.0;
            let h = m / 60.0;
            let d = h / 24.0;
            let y = d / 365.0;
            if y > 0.5 {
                format!("{y:.2} y")
            } else if d > 0.5 {
                format!("{d:.2} d")
            } else if h > 0.5 {
                format!("{h:.2} h")
            } else if m > 0.5 {
                format!("{m:.2} m")
            } else {
                format!("{s:.1} s")
            }
        }
        Unit::Distance => {
            let m = v as f64 / 100.0;
            let km = m / 1000.0;
            if km > 0.5 {
                format!("{km:.2} km")
            } else if m > 0.5 {
                format!("{m:.2} m")
            } else {
                format!("{v} cm")
            }
        }
    }
}

/// The live value of a general stat (`name_key` lookup in the registry).
fn general_value(
    ctx: &GuiContext<'_>,
    stats: &std::collections::BTreeMap<String, i64>,
    key: &str,
) -> i64 {
    ctx.assets
        .registry
        .stats
        .iter()
        .filter(|s| s.name_key == key)
        .filter_map(|s| stats.get(&s.key))
        .sum()
}

/// A registered stat with no counter reads as zero. Only a missing
/// stat definition produces a dash. Each list needs its primary stat.
fn item_rows(
    ctx: &GuiContext<'_>,
    stats: &std::collections::BTreeMap<String, i64>,
    blocks: bool,
) -> Vec<StatRow> {
    let mut rows = std::collections::BTreeMap::new();
    for s in &ctx.assets.registry.stats {
        let Some(id) = s.item_id else { continue };
        if (id < 16384) != blocks {
            continue;
        }
        let col = match (blocks, s.name_key.as_str()) {
            (true, "stat.craftItem") | (false, "stat.breakItem") => 0,
            (true, "stat.useItem") | (false, "stat.craftItem") => 1,
            (true, "stat.mineBlock") | (false, "stat.useItem") => 2,
            _ => continue,
        };
        rows.entry(id).or_insert([None; 3])[col] = Some(stats.get(&s.key).copied().unwrap_or(0));
    }
    rows.into_iter()
        .filter(|(_, v)| v[2].is_some() && v.iter().flatten().any(|&n| n > 0))
        .collect()
}

fn stat_value(value: Option<i64>) -> String {
    value.map_or_else(|| "-".into(), |n| format_stat(n, Unit::Count))
}

impl GuiState {
    /// `ScreenStats`: title, a 10 px row list between `y = 32` and `height - 64`,
    /// the three `100x20` tabs at `height - 52` and the `150x20` Done button.
    pub(super) fn stats_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let _ = out;
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        let (top, bottom) = (32.0, lh - 64.0);
        ui.dirt([0.0, top, lw, bottom - top], [32, 32, 32, 255]);
        ui.gradient([0.0, top, lw, 4.0], [0, 0, 0, 255], [0, 0, 0, 0]);
        ui.gradient([0.0, bottom - 4.0, lw, 4.0], [0, 0, 0, 0], [0, 0, 0, 255]);
        ui.centered(cx, 20.0, "Statistics", WHITE);
        let stats = self.achievements.stats.clone();
        let mut blocks = item_rows(ctx, &stats, true);
        let mut items = item_rows(ctx, &stats, false);
        let content = match self.stats.tab {
            StatsTab::General => GENERAL_STATS.len() as f32 * 10.,
            StatsTab::Blocks => 20. + blocks.len() as f32 * 20.,
            StatsTab::Items => 20. + items.len() as f32 * 20.,
        };
        let view = bottom - top;
        let max = content - (view - 4.);
        let scroll = &mut self.stats.scroll[self.stats.tab as usize];
        if ui.hovered([0., top, lw, view]) {
            *scroll -= ui.input.scroll * 20.;
        }
        // ScrolledSelectionList.capYPosition centers short lists.
        *scroll = if max < 0. {
            (max / 2.).trunc()
        } else {
            scroll.clamp(0., max)
        };
        let scroll = scroll.trunc();
        let mut tooltip = None;
        // Measured on the Java `stats_screen` capture: labels at `cx - 106`, values
        // right-aligned to `cx + 107`, 10 px General rows from `top + 5`.
        let x0 = cx - 106.0;
        let right = cx + 107.0;
        let y0 = top + 5.0 - scroll;
        match self.stats.tab {
            StatsTab::General => {
                for (i, (key, unit)) in GENERAL_STATS.iter().enumerate() {
                    let y = y0 + i as f32 * 10.0;
                    if y < top || y + 8.0 > bottom {
                        continue;
                    }
                    let c = if i % 2 == 0 { WHITE } else { ROW_GRAY };
                    let label = ctx.assets.lang.translate(key).to_string();
                    ui.text(x0, y, &label, c);
                    let v = format_stat(general_value(ctx, &stats, key), *unit);
                    let w = ui.width(&v);
                    ui.text(right - w, y, &v, c);
                }
            }
            StatsTab::Blocks | StatsTab::Items => {
                let (list, sort, icons) = if self.stats.tab == StatsTab::Blocks {
                    (
                        &mut blocks,
                        &mut self.stats.blocks,
                        ["crafted", "used", "mined"],
                    )
                } else {
                    (
                        &mut items,
                        &mut self.stats.items,
                        ["depleted", "crafted", "used"],
                    )
                };
                let left = cx - 108.;
                let cols = [left + 115., left + 165., left + 215.];
                let header = top + 4. - scroll;
                let first_row = header + 20.;
                let [mx, my] = ui.mouse;
                let inside = (top..=bottom).contains(&my);
                if !ui.input.down {
                    sort.pressed = None;
                }
                if inside && my < first_row && ui.input.pressed && !ui.consumed {
                    // clickedHeader uses the list hitbox, two pixels left of the drawing origin.
                    if let Some(k) = cols
                        .iter()
                        .position(|&end| (end - 38. ..end - 2.).contains(&mx))
                    {
                        sort.click(k);
                        ui.consumed = true;
                        ui.clicks += 1;
                    }
                }
                sort.apply(list);
                let hovered_row = (inside && my >= first_row)
                    .then(|| ((my - first_row) / 20.) as usize)
                    .filter(|&i| i < list.len());
                for (k, name) in icons.iter().enumerate() {
                    let end = cols[k];
                    let pressed = sort.pressed == Some(k);
                    let offset = if pressed { 1. } else { 0. };
                    let slot = if pressed { "slot" } else { "slot_raised" };
                    let arrow = if sort.ascending {
                        "arrow_up"
                    } else {
                        "arrow_down"
                    };
                    for (sprite, x, y) in [
                        (slot, end - 18. + offset, header + 1. + offset),
                        (*name, end - 18. + offset, header + 1. + offset),
                        (arrow, end - 36., header + 1.),
                    ] {
                        if sprite == arrow && sort.column != Some(k) {
                            continue;
                        }
                        if let Some(s) = sheets::pixel_sprite(
                            ctx.assets,
                            &format!("gui/sprites/screen/stats/{sprite}.png"),
                        ) {
                            for &(rx, ry, len, color) in &s.runs {
                                ui.fill_clipped(
                                    [x + f32::from(rx), y + f32::from(ry), f32::from(len), 1.],
                                    color,
                                    [top, bottom],
                                );
                            }
                        }
                    }
                    if inside && hovered_row.is_none() && (end - 18. ..=end).contains(&mx) {
                        tooltip = Some(format!("stat.{name}"));
                    }
                }
                for (i, (id, vals)) in list.iter().enumerate() {
                    let y = first_row + i as f32 * 20.;
                    if hovered_row == Some(i) && (left + 40. ..=left + 60.).contains(&mx) {
                        tooltip = ctx
                            .assets
                            .registry
                            .items
                            .iter()
                            .find(|item| item.id == *id)
                            .map(|item| format!("{}.name", item.translation_key));
                    }
                    if y + 1. < top || y + 19. > bottom {
                        continue;
                    }
                    if let Some(s) =
                        sheets::pixel_sprite(ctx.assets, "gui/sprites/screen/stats/slot.png")
                    {
                        ui.pixel_sprite(&s, left + 41., y + 1., 1.);
                    }
                    draw_item_icon(ui, ctx, ItemStack::new(*id, 1), left + 42., y + 2., 16.);
                    let c = if i % 2 == 0 { WHITE } else { ROW_GRAY };
                    for (k, v) in vals.iter().enumerate() {
                        let t = stat_value(*v);
                        ui.text(cols[k] - ui.width(&t).ceil(), y + 5., &t, c);
                    }
                }
            }
        }
        // Scrollbar at `width / 2 + 124`.
        let sx = cx + 124.0;
        ui.fill([sx, top, 6.0, view], [0, 0, 0, 255]);
        let th = if content > view {
            ((view * view / content).floor()).clamp(32.0, view - 8.0)
        } else {
            view
        };
        let ty = if max > 0.0 {
            top + (view - th) * scroll / max
        } else {
            top
        };
        ui.fill([sx, ty, 6.0, th], [128, 128, 128, 255]);
        ui.fill([sx, ty, 5.0, th - 1.0], [192, 192, 192, 255]);

        if let Some(key) = tooltip {
            ui.item_tooltip(ctx.assets.lang.translate(&key).trim(), 8., -8.);
        }
        let by = lh - 52.0;
        let tabs = [
            (StatsTab::General, "General", true),
            (StatsTab::Blocks, "Blocks", !blocks.is_empty()),
            (StatsTab::Items, "Items", !items.is_empty()),
        ];
        for (i, (tab, label, enabled)) in tabs.into_iter().enumerate() {
            let r = [cx - 154.0 + 108.0 * i as f32, by, 100.0, 20.0];
            if ui.button(r, label, enabled) && self.stats.tab != tab {
                self.stats.tab = tab;
            }
        }
        if ui.button([cx + 4.0, lh - 28.0, 150.0, 20.0], "Done", true) {
            self.pop();
        }
    }

    /// Show the `MusicToast` for a track that just started.
    pub(crate) fn show_music_toast(&mut self, title: impl Into<String>, artist: impl Into<String>) {
        self.hud.music_toast = Some((title.into(), artist.into(), Instant::now()));
    }

    /// BTA `MusicToast`: `toast_music.png` sliding in at the top right with a disc
    /// icon, the track title and its artist.
    pub(super) fn draw_music_toast(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        if ctx.config.extra.get("music_toast").copied().unwrap_or(1.0) < 0.5 {
            return;
        }
        let Some((title, artist, at)) = &self.hud.music_toast else {
            return;
        };
        let Some(slide) = music_toast_slide(at.elapsed().as_secs_f32()) else {
            self.hud.music_toast = None;
            return;
        };
        let x = ui.lw - 160.0;
        let y = -32.0 * slide;
        // On the title screen `UiSprite::TitleBackdrop` is bound to the panorama
        // photo rather than the packed GUI sheet atlas, so draw `toast_music.png`
        // directly via `PixelSprite` whenever the sheet atlas isn't the active backdrop.
        let atlas_active = sheets::atlas().is_some_and(|a| self.backdrop == Some(a.backdrop_index));
        let drew = atlas_active && ui.sheet("toast_music", [0.0, 0.0, 160.0, 32.0], x, y);
        if !drew {
            if let Some(sp) = sheets::pixel_sprite(ctx.assets, "gui/sprites/toast_music.png") {
                ui.pixel_sprite(&sp, x, y, 1.0);
            } else {
                ui.panel([x, y, 160.0, 32.0]);
            }
        }
        if let Some(id) = ctx
            .assets
            .registry
            .items
            .iter()
            .find(|i| i.namespace_id == "minecraft:item/record_cat")
            .map(|i| i.id)
        {
            draw_item_icon(ui, ctx, ItemStack::new(id, 1), x + 8.0, y + 8.0, 16.0);
        }
        let t = ui.ellipsize(title, 124.0);
        let a = ui.ellipsize(artist, 124.0);
        if artist.is_empty() {
            ui.text(x + 30.0, y + 12.0, &t, WHITE);
        } else {
            ui.text(x + 30.0, y + 7.0, &t, WHITE);
            ui.text(x + 30.0, y + 18.0, &a, [175, 175, 175, 255]);
        }
    }
}

/// How far the `MusicToast` is slid out above the screen (`1` hidden .. `0` fully
/// shown) `age` seconds after the track started; `None` once it should be dropped.
pub(crate) fn music_toast_slide(age: f32) -> Option<f32> {
    let total = MUSIC_TOAST_SECONDS + 1.0;
    (age <= total)
        .then(|| super::achievements::toast_slide(age / total * super::achievements::TOAST_SECONDS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlays_music_toast_and_stats_formatting() {
        {
            let mut g = GuiState::default();
            assert!(g.hud.music_toast.is_none());
            g.show_music_toast("Sweden", "C418");
            let (title, artist, _) = g.hud.music_toast.as_ref().unwrap();
            assert_eq!((title.as_str(), artist.as_str()), ("Sweden", "C418"));
            // Hidden at the start, fully shown mid-way, sliding out, gone after 6 s.
            assert_eq!(music_toast_slide(0.0), Some(1.0));
            assert_eq!(music_toast_slide(3.0), Some(0.0));
            let early = music_toast_slide(0.4).unwrap();
            let later = music_toast_slide(0.6).unwrap();
            assert!(1.0 > early && early > later && later >= 0.0);
            let leaving = music_toast_slide(5.8).unwrap();
            assert!(0.0 < leaving && leaving < 1.0);
            assert_eq!(music_toast_slide(MUSIC_TOAST_SECONDS + 1.01), None);
        }
        {
            let mut state = StatsState::default();
            let mut rows = [
                (16384, [Some(0), Some(0), Some(2)]),
                (16385, [Some(3), Some(0), Some(5)]),
                (16479, [None, Some(0), Some(2)]),
            ];
            state.blocks.click(1);
            for (column, expected) in [
                (0, [16385, 16384, 16479]),
                (0, [16384, 16385, 16479]),
                (0, [16384, 16385, 16479]),
                (2, [16385, 16384, 16479]),
                (2, [16384, 16479, 16385]),
                (2, [16384, 16385, 16479]),
            ] {
                state.items.click(column);
                state.items.apply(&mut rows);
                assert_eq!(rows.map(|r| r.0), expected);
            }
            assert_eq!(state.items.column, None);
            assert_eq!(state.blocks.column, Some(1));
            assert_eq!(stat_value(None), "-");
            assert_eq!(stat_value(Some(0)), "0");
            assert_eq!(stat_value(Some(1111)), "1,111");
        }
        {
            assert_eq!(format_stat(0, Unit::Time), "0.0 s");
            assert_eq!(format_stat(0, Unit::Distance), "0 cm");
            assert_eq!(format_stat(250, Unit::Distance), "2.50 m");
            assert_eq!(format_stat(20 * 60 * 2, Unit::Time), "2.00 m");
            assert_eq!(format_stat(5, Unit::Count), "5");
        }
    }
}
