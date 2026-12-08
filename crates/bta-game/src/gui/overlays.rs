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
    pub(crate) scroll: f32,
    /// Sort column (0..3) and descending flag for the item lists.
    pub(crate) sort: Option<(usize, bool)>,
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
        Unit::Count => v.to_string(),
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

/// Item ids with any `(crafted, used, mined/depleted)` counts for a tab.
fn item_rows(
    ctx: &GuiContext<'_>,
    stats: &std::collections::BTreeMap<String, i64>,
    blocks: bool,
) -> Vec<(u16, [i64; 3])> {
    let mut rows: std::collections::BTreeMap<u16, [i64; 3]> = Default::default();
    for s in &ctx.assets.registry.stats {
        let Some(id) = s.item_id else { continue };
        let Some(&v) = stats.get(&s.key) else {
            continue;
        };
        if v == 0 || (id < 16384) != blocks {
            continue;
        }
        let col = match (blocks, s.name_key.as_str()) {
            (true, "stat.craftItem") | (false, "stat.breakItem") => 0,
            (true, "stat.useItem") | (false, "stat.craftItem") => 1,
            (true, "stat.mineBlock") | (false, "stat.useItem") => 2,
            _ => continue,
        };
        rows.entry(id).or_default()[col] += v;
    }
    rows.into_iter().collect()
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
        let blocks = item_rows(ctx, &stats, true);
        let items = item_rows(ctx, &stats, false);
        let (rows_h, content) = match self.stats.tab {
            StatsTab::General => (10.0, GENERAL_STATS.len() as f32 * 10.0 + 4.0),
            StatsTab::Blocks => (20.0, 20.0 + blocks.len() as f32 * 20.0 + 4.0),
            StatsTab::Items => (20.0, 20.0 + items.len() as f32 * 20.0 + 4.0),
        };
        let view = bottom - top;
        let max = (content + 1.0 - view).max(0.0);
        let area = [0.0, top, lw, view];
        if ui.hovered(area) && ui.input.scroll != 0.0 {
            self.stats.scroll = (self.stats.scroll - ui.input.scroll * rows_h).clamp(0.0, max);
        }
        self.stats.scroll = self.stats.scroll.clamp(0.0, max);
        // Measured on the Java `stats_screen` capture: labels at `cx - 106`, values
        // right-aligned to `cx + 107`, 10 px General rows from `top + 5`.
        let x0 = cx - 106.0;
        let right = cx + 107.0;
        let y0 = top + 5.0 - self.stats.scroll;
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
                let list = if self.stats.tab == StatsTab::Blocks {
                    &blocks
                } else {
                    &items
                };
                let icons: [&str; 3] = if self.stats.tab == StatsTab::Blocks {
                    ["crafted", "used", "mined"]
                } else {
                    ["depleted", "crafted", "used"]
                };
                let cols = [x0 + 115.0, x0 + 165.0, x0 + 215.0];
                let hy = y0 - 4.0;
                for (k, name) in icons.iter().enumerate() {
                    let hx = cols[k] - 36.0;
                    if hy >= top - 2.0 {
                        let slot = if self.stats.sort.is_some_and(|(c, _)| c == k) {
                            "gui/sprites/screen/stats/slot_raised.png"
                        } else {
                            "gui/sprites/screen/stats/slot.png"
                        };
                        for rel in [
                            slot.to_string(),
                            format!("gui/sprites/screen/stats/{name}.png"),
                        ] {
                            if let Some(s) = sheets::pixel_sprite(ctx.assets, &rel) {
                                ui.pixel_sprite(&s, hx, hy, 1.0);
                            }
                        }
                        let r = [hx, hy, 18.0, 18.0];
                        if ui.hovered(r) && ui.input.pressed && !ui.consumed {
                            ui.consumed = true;
                            ui.clicks += 1;
                            self.stats.sort = match self.stats.sort {
                                Some((c, desc)) if c == k => Some((k, !desc)),
                                _ => Some((k, true)),
                            };
                        }
                    }
                }
                let mut list = list.clone();
                if let Some((c, desc)) = self.stats.sort {
                    list.sort_by_key(|(_, v)| if desc { -v[c] } else { v[c] });
                }
                for (i, (id, vals)) in list.iter().enumerate() {
                    let y = y0 + 20.0 + i as f32 * 20.0;
                    if y < top || y + 18.0 > bottom {
                        continue;
                    }
                    if let Some(s) =
                        sheets::pixel_sprite(ctx.assets, "gui/sprites/screen/stats/slot.png")
                    {
                        ui.pixel_sprite(&s, x0, y, 1.0);
                    }
                    draw_item_icon(ui, ctx, ItemStack::new(*id, 1), x0 + 1.0, y + 1.0, 16.0);
                    let c = if i % 2 == 0 { WHITE } else { ROW_GRAY };
                    for (k, v) in vals.iter().enumerate() {
                        let t = if *v == 0 {
                            "-".to_string()
                        } else {
                            v.to_string()
                        };
                        let w = ui.width(&t);
                        ui.text(cols[k] - w, y + 5.0, &t, c);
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
            top + (view - th) * self.stats.scroll / max
        } else {
            top
        };
        ui.fill([sx, ty, 6.0, th], [128, 128, 128, 255]);
        ui.fill([sx, ty, 5.0, th - 1.0], [192, 192, 192, 255]);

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
                self.stats.scroll = 0.0;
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
    fn music_toast_triggers_slides_in_and_decays() {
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

    #[test]
    fn stat_formats_follow_java_types() {
        assert_eq!(format_stat(0, Unit::Time), "0.0 s");
        assert_eq!(format_stat(0, Unit::Distance), "0 cm");
        assert_eq!(format_stat(250, Unit::Distance), "2.50 m");
        assert_eq!(format_stat(20 * 60 * 2, Unit::Time), "2.00 m");
        assert_eq!(format_stat(5, Unit::Count), "5");
    }
}
