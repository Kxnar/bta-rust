//! BTA 8.0.1 `ScreenOptions`: a scrolling page list on the left (nine `OptionsPages`
//! with their item icons), a scrolling pane of collapsible `OptionsCategory` sections
//! on the right, per-option reset icons, keybind rows with a clear button, a live
//! Search page and the `200x20` Done button.
//!
//! Switches, buttons and resets commit immediately; sliders preview their value
//! while dragged and commit one `ConfigChanged` when the drag is released.

mod catalog;
mod hud_editor;
pub(super) mod layout;
mod packs;

pub(super) use hud_editor::{HudEditor, subtitle_bounds};

pub(crate) use catalog::{
    Page, TooltipSettings, autosave_seconds, developer_mode, music_settings, music_toasts_enabled,
    mute_on_lost_focus, particle_settings, player_hurt_sounds, player_skin, subtitle_alignment,
    subtitles_enabled, tooltip_settings,
};

use super::{Action, BUTTON_HOVER, GuiContext, GuiState, Ui, WHITE, draw_item_icon, sheets};
use crate::config::{DEBUG_CHORDS, KEYBINDS, key_display};
use bta_world::ItemStack;
use catalog::{Opt, Widget, gui_scale_from_slider, gui_scale_widget, page_sections};
use layout::{
    CONTROL_W, DIM, HAIRLINE, HEADER, KEY_CLEAR_W, KEY_W, OptionsLayout, PAGE_H, ROW, SCROLLBAR_W,
    SEPARATOR, TOP,
};
use std::collections::BTreeSet;

/// Idle sidebar page label (`-8421505` = `#7F7F7F`).
const PAGE_IDLE: super::Rgba = [0x7F, 0x7F, 0x7F, 255];

/// Persistent Options screen state.
#[derive(Clone, Debug, Default)]
pub(crate) struct OptionsState {
    pub(crate) page: Page,
    /// Pane scroll in logical pixels.
    pub(crate) scroll: f32,
    pub(crate) page_scroll: f32,
    pane_drag: Option<(f32, f32)>,
    sidebar_drag: Option<(f32, f32)>,
    /// Collapsed `OptionsCategory` sections (`page/section`).
    pub(crate) collapsed: BTreeSet<String>,
    search: super::world_text::WorldText,
    pub(crate) search_focus: bool,
    /// Keybind waiting for a key.
    pub(crate) rebinding: Option<&'static str>,
    /// Slider edits waiting for the drag to end; `true` when one needs a rebuild.
    dirty: Option<bool>,
    /// `GUI_SCALE` preview while its slider is dragged; committed on release.
    gui_scale_preview: Option<u32>,
    /// Asset/language pack lists of the pack pages.
    packs: packs::PacksState,
}

/// ScreenOptions anchors a scrollbar drag at the original click, anywhere on the track.
fn drag_scrollbar(
    ui: &mut Ui,
    track: [f32; 4],
    ratio: f32,
    drag: &mut Option<(f32, f32)>,
    scroll: &mut f32,
) {
    if !ui.input.down || ratio > 1. {
        *drag = None;
    } else if ui.clicked(track) {
        *drag = Some((ui.mouse[1], *scroll));
    }
    if let Some((y, start)) = *drag {
        *scroll = start + (ui.mouse[1] - y) * (1. / ratio);
    }
}

/// What a click in the pane asks for besides config edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    OpenWorlds,
    OpenScreenshots,
    Prepare,
    ReloadSound,
    OpenAchievements,
    OpenSoundTest,
    OpenTextureViewer,
    OpenFontViewer,
    OpenModelViewer,
    OpenSeedViewer,
    ForceAmbientMusic,
    EnableCheats,
    WipeStats,
    UnlockStats,
    EditHud,
    ControllerSetup,
}

/// One laid-out pane row.
enum Row {
    Header(String, String, Option<Page>),
    Opt(Opt),
    /// A page-level `ShortcutComponent` outside any category: a `200x20` button
    /// centred in the full content row.
    Shortcut(Opt),
    /// An asset/language pack component with its height (see [`packs`]).
    Pack(packs::PackRow, f32),
    Search,
}

/// Rows of a page, honoring collapsed sections and the search query.
fn rows(st: &OptionsState, dev: bool) -> Vec<Row> {
    let mut out = vec![];
    let searching = st.page == Page::Search;
    let q = if searching {
        st.search.value.to_lowercase()
    } else {
        String::new()
    };
    if searching {
        out.push(Row::Search);
        if q.is_empty() {
            return out;
        }
    }
    let pages = if searching {
        &Page::ALL[..]
    } else {
        std::slice::from_ref(&st.page)
    };
    for &page in pages {
        if searching && (page == Page::Search || (page == Page::Debug && !dev)) {
            continue;
        }
        let mut first_match = true;
        for (section, opts) in page_sections(page) {
            if section.is_empty() {
                if !searching {
                    out.extend(opts.into_iter().map(Row::Shortcut));
                }
                continue;
            }
            let opts: Vec<Opt> = if searching {
                opts.into_iter()
                    // ShortcutComponent.matchesSearchTerm always returns false.
                    .filter(|o| !matches!(o, Opt::EditHud | Opt::ControllerSetup))
                    .filter(|o| o.label().to_lowercase().contains(&q))
                    .collect()
            } else {
                opts
            };
            if opts.is_empty() {
                continue;
            }
            // SearchFieldComponent rebuilds an independent category tree per query.
            if searching && first_match {
                first_match = false;
                let key = format!("Search/{}", page.title());
                let collapsed = st.collapsed.contains(&key);
                out.push(Row::Header(page.title().into(), key, Some(page)));
                if collapsed {
                    break;
                }
            }
            let prefix = if searching { "Search/" } else { "" };
            let key = format!("{prefix}{}/{section}", page.title());
            let collapsed = st.collapsed.contains(&key);
            out.push(Row::Header(section.into(), key, None));
            if !collapsed {
                out.extend(opts.into_iter().map(|opt| match opt {
                    Opt::EditHud
                    | Opt::ControllerSetup
                    | Opt::OpenAchievements
                    | Opt::OpenTextureViewer
                    | Opt::OpenFontViewer
                    | Opt::OpenModelViewer
                    | Opt::OpenSoundTest
                    | Opt::OpenSeedViewer
                    | Opt::ForceAmbientMusic
                    | Opt::WipeStats
                    | Opt::UnlockStats
                    | Opt::EnableCheats => Row::Shortcut(opt),
                    _ => Row::Opt(opt),
                }));
            }
        }
    }
    out
}

fn row_height(r: &Row) -> f32 {
    match r {
        Row::Header(..) => HEADER,
        Row::Search => 26.,
        Row::Opt(_) | Row::Shortcut(_) => ROW,
        Row::Pack(_, h) => *h,
    }
}

/// Item id for the first namespace in `names` that exists.
fn icon_item(ctx: &GuiContext<'_>, names: &[&str]) -> Option<u16> {
    let reg = &ctx.assets.registry;
    names.iter().find_map(|ns| {
        reg.items
            .iter()
            .find(|i| i.namespace_id == *ns)
            .map(|i| i.id)
            .or_else(|| {
                reg.blocks
                    .iter()
                    .find(|b| b.namespace_id == *ns)
                    .map(|b| bta_world::inventory::block_item(reg, b.id))
            })
    })
}

impl GuiState {
    /// Open the options screen at `page`.
    pub(crate) fn open_options(&mut self, page: Page) {
        self.options.page = page;
        self.options.search_focus = false;
        self.options.scroll = 0.0;
        self.options.gui_scale_preview = None;
        self.push(super::Screen::Options);
    }

    pub(super) fn options_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &mut GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let holiday_textures = ctx.config.option_switch("holiday_textures", true);
        let (lw, lh) = (ui.lw, ui.lh);
        let in_world = ctx.sim.is_some();
        let geo = OptionsLayout::new(lw);
        let pane_x = geo.sidebar + SEPARATOR;
        if in_world {
            ui.options_frame(true, Some(geo.sidebar));
        } else {
            ui.options_dirt(geo.sidebar, self.options.scroll);
        }
        let cx = (lw / 2.0).floor();
        ui.centered(cx, 5.0, "Options", WHITE);
        let gui_max = super::max_gui_scale(ui.w, ui.h);
        let bottom = lh - 28.0;
        let clip = [TOP, bottom];

        // Key capture for a pending rebind.
        if let Some(action) = self.options.rebinding
            && let Some(key) = ui.input.key.clone()
        {
            if key != "Escape" {
                ctx.config.keybinds.insert(action.to_string(), key);
                out.push(Action::ConfigChanged { rebuild: false });
            }
            self.options.rebinding = None;
        }

        ui.list.scissor(Some(ui.px([0., TOP, lw, bottom - TOP])));
        // Page list.
        let delta = ui.input.scroll;
        if ui.input.alt && delta.trunc() != 0. {
            let scale = ctx.config.gui_scale as i32;
            let max = gui_max as i32;
            let next = if delta > 0. {
                if scale == 0 || scale + delta as i32 > max {
                    0
                } else {
                    scale + delta as i32
                }
            } else {
                ((if scale == 0 { max } else { scale }) + delta as i32).max(1)
            } as u32;
            if next != ctx.config.gui_scale {
                ctx.config.gui_scale = next;
                self.options.gui_scale_preview = None;
                out.push(Action::ConfigChanged { rebuild: false });
            }
        }
        let wheel = if ui.input.alt {
            0.
        } else {
            delta / if ui.input.ctrl { 0.01 } else { 0.05 }
        };
        // `OptionsPage.isVisible`: Debug only with Developer Mode.
        let dev = developer_mode(ctx.config);
        let pages: Vec<Page> = Page::ALL
            .into_iter()
            .filter(|p| *p != Page::Debug || dev)
            .collect();
        // `getTotalPagesListHeight` (20 per page); a list that fits is centred
        // (`top + (bottom - top - h) / 2`), otherwise it scrolls from `top`.
        let pages_h = pages.len() as f32 * PAGE_H;
        let page_max = (pages_h - (bottom - TOP)).max(0.0);
        if (0.0..=geo.sidebar).contains(&ui.mouse[0]) {
            self.options.page_scroll -= wheel;
        }
        let track = [geo.page_scrollbar_x, TOP, SCROLLBAR_W, bottom - TOP];
        drag_scrollbar(
            ui,
            track,
            track[3] / pages_h,
            &mut self.options.sidebar_drag,
            &mut self.options.page_scroll,
        );
        self.options.page_scroll = self.options.page_scroll.clamp(0., page_max);
        let list_y = if page_max > 0.0 {
            TOP - self.options.page_scroll
        } else {
            TOP + ((bottom - TOP - pages_h) / 2.0).floor()
        };
        if pages_h >= track[3] {
            ui.fill(track, [0, 0, 0, 255]);
            let th = ((track[3] / pages_h) * track[3])
                .floor()
                .clamp(32.0, track[3]);
            let ty = TOP + ((track[3] - th) * self.options.page_scroll / page_max.max(1.)).floor();
            ui.fill([track[0], ty, SCROLLBAR_W, th], [128, 128, 128, 255]);
            ui.fill(
                [track[0] + 1., ty, SCROLLBAR_W - 1.0, th - 1.0],
                [192, 192, 192, 255],
            );
        }
        for (i, page) in pages.iter().enumerate() {
            let y = list_y + PAGE_H * i as f32;
            if y + PAGE_H <= TOP || y >= bottom {
                continue;
            }
            let r = [geo.page_x, y, geo.page_w, PAGE_H];
            let selected = *page == self.options.page;
            let hover = ui.hovered(r) && (TOP..bottom).contains(&ui.mouse[1]);
            if let Some(id) = icon_item(ctx, page.icon()) {
                draw_item_icon(ui, ctx, ItemStack::new(id, 1), r[0], y + 1.0, 16.0);
            }
            // `drawPagesListItems`: hover (-96) overrides selected (-1) and the
            // idle -8421505.
            let c = if hover {
                BUTTON_HOVER
            } else if selected {
                WHITE
            } else {
                PAGE_IDLE
            };
            ui.text(r[0] + 19.0, y + 6.0, page.title(), c);
            if hover && ui.input.pressed && !ui.consumed {
                ui.consumed = true;
                ui.clicks += 1;
                if !selected {
                    if self.options.page == Page::AssetPacks {
                        out.push(Action::ApplyPendingAssetPacks);
                    }
                    self.options.page = *page;
                    self.options.scroll = 0.0;
                    self.options.search_focus = false;
                }
            }
        }

        // Option pane.
        let pane_r = geo.scrollbar_x;
        let searching = self.options.page == Page::Search;
        let search_rects = |y: f32| {
            let center = geo.row_x + (geo.row_w / 2.).floor();
            (
                [center - 75., y + 4., 150., 18.],
                [center + 76., y + 3., 12., 20.],
            )
        };
        let tick = self.gui_tick();
        if searching {
            let (field, clear) = search_rects(TOP - self.options.scroll.trunc());
            let old = self.options.search.value.clone();
            if ui.input.pressed && !ui.consumed && (TOP..bottom).contains(&ui.mouse[1]) {
                self.options.search_focus = ui.clicked(field);
                if self.options.search_focus {
                    self.options.search.focus(tick);
                } else if ui.clicked(clear) {
                    self.options.search.set(String::new());
                    ui.clicks += 1;
                }
            }
            if self.options.search_focus {
                let search = &mut self.options.search;
                for edit in &ui.input.text_edits {
                    search.edit(edit, 20, &mut self.chat);
                }
                if ui.input.text_edits.is_empty() {
                    search.insert(&ui.input.text, 20);
                    if ui.input.backspace {
                        search.erase(false, false);
                    }
                }
            }
            if old != self.options.search.value {
                self.options.scroll = 0.;
                self.options.collapsed.retain(|k| !k.starts_with("Search/"));
            }
        }
        self.options.packs.refresh(self.options.page);
        let rows: Vec<Row> = rows(&self.options, dev)
            .into_iter()
            .map(|r| match r {
                Row::Opt(Opt::Pack(p)) | Row::Shortcut(Opt::Pack(p)) => {
                    Row::Pack(p, self.options.packs.height(p, ctx.config))
                }
                r => r,
            })
            .collect();
        let mut pack_event = None;
        let content: f32 = rows.iter().map(row_height).sum::<f32>();
        let view = bottom - TOP;
        let max_scroll = (content - view).max(0.0);
        if ui.mouse[0] > geo.row_x && ui.mouse[0] < lw {
            self.options.scroll -= wheel;
        }
        let track = [pane_r, TOP, SCROLLBAR_W, bottom - TOP];
        drag_scrollbar(
            ui,
            track,
            view / content,
            &mut self.options.pane_drag,
            &mut self.options.scroll,
        );
        self.options.scroll = self.options.scroll.clamp(0.0, max_scroll);
        let ww = CONTROL_W;
        let wx = geo.control_x;
        let label_x = geo.child_x + if searching { 16. } else { 0. };
        let mut y = TOP - self.options.scroll.trunc();
        let mut toggle_section = None;
        let mut committed: Option<bool> = None;
        let mut request = None;
        for row in &rows {
            let h = row_height(row);
            let visible = y + h > clip[0] && y < clip[1];
            match row {
                Row::Search if visible => {
                    let (field, clear) = search_rects(y);
                    self.options.search.draw(
                        ui,
                        field,
                        "Search...",
                        self.options.search_focus,
                        tick,
                    );
                    let tex = if ui.hovered(clear) {
                        "gui/sprites/screen/options/clear_highlighted.png"
                    } else {
                        "gui/sprites/screen/options/clear.png"
                    };
                    if let Some(s) = sheets::pixel_sprite(ctx.assets, tex) {
                        ui.pixel_sprite(&s, clear[0], clear[1], 1.);
                    }
                }
                Row::Header(title, key, page) if visible => {
                    let collapsed = self.options.collapsed.contains(key);
                    let mark = if collapsed { "\u{25b7}" } else { "\u{25bd}" };
                    let x = if searching && page.is_none() {
                        geo.child_x
                    } else {
                        geo.row_x
                    };
                    let r = [x, y, geo.row_x + geo.row_w - x, HEADER];
                    let hover = ui.hovered(r);
                    let c = if hover { BUTTON_HOVER } else { DIM };
                    ui.text(x, y + 12., mark, c);
                    if let Some(page) = page
                        && let Some(id) = icon_item(ctx, page.icon())
                    {
                        draw_item_icon(ui, ctx, ItemStack::new(id, 1), x + 11., y + 7., 16.);
                    }
                    ui.text(
                        x + if page.is_some() { 30. } else { 10. },
                        y + 12.,
                        title,
                        c,
                    );
                    if hover && ui.input.pressed && !ui.consumed && ui.mouse[1] >= clip[0] {
                        ui.consumed = true;
                        ui.clicks += 1;
                        toggle_section = Some(key.clone());
                    }
                }
                Row::Pack(p, _) if visible => {
                    let (x, w) = if p.is_shortcut() {
                        (geo.row_x, geo.row_w)
                    } else {
                        (label_x, wx + ww - label_x)
                    };
                    if let Some(e) = self.options.packs.draw(ui, ctx, *p, x, y, w, clip) {
                        pack_event = Some(e);
                    }
                }
                Row::Shortcut(opt) if visible => {
                    let (x, w) = if matches!(opt, Opt::EditHud | Opt::ControllerSetup) {
                        (geo.child_x, geo.child_w)
                    } else {
                        (geo.row_x, geo.row_w)
                    };
                    let r = [(x + w / 2.0).floor() - 100.0, y + 2.0, 200.0, 20.0];
                    let enabled = !matches!(opt, Opt::EnableCheats | Opt::UnlockStats) || in_world;
                    let label = opt.label();
                    let key = match opt {
                        Opt::EditHud => Some("gui.options.page.general.button.edit_hud"),
                        Opt::ControllerSetup => {
                            Some("gui.options.page.controls.button.controller_setup")
                        }
                        Opt::OpenWorlds => {
                            Some("gui.options.page.general.button.open_worlds_folder")
                        }
                        Opt::OpenScreenshots => {
                            Some("gui.options.page.general.button.open_screenshots_folder")
                        }
                        _ => None,
                    };
                    let label = key.and_then(|k| ctx.assets.lang.get(k)).unwrap_or(&label);
                    // Draw partially visible buttons under the pane scissor.
                    let consumed = ui.consumed;
                    ui.consumed |= !(clip[0]..clip[1]).contains(&ui.mouse[1]);
                    let clicked = ui.button(r, label, enabled);
                    ui.consumed = consumed || clicked;
                    if clicked {
                        request = match opt {
                            Opt::OpenWorlds => Some(Request::OpenWorlds),
                            Opt::OpenScreenshots => Some(Request::OpenScreenshots),
                            Opt::ReloadSound => Some(Request::ReloadSound),
                            Opt::EditHud => Some(Request::EditHud),
                            Opt::ControllerSetup => Some(Request::ControllerSetup),
                            Opt::OpenAchievements => Some(Request::OpenAchievements),
                            Opt::OpenTextureViewer => Some(Request::OpenTextureViewer),
                            Opt::OpenFontViewer => Some(Request::OpenFontViewer),
                            Opt::OpenModelViewer => Some(Request::OpenModelViewer),
                            Opt::OpenSoundTest => Some(Request::OpenSoundTest),
                            Opt::OpenSeedViewer => Some(Request::OpenSeedViewer),
                            Opt::ForceAmbientMusic => Some(Request::ForceAmbientMusic),
                            Opt::EnableCheats => Some(Request::EnableCheats),
                            Opt::WipeStats => Some(Request::WipeStats),
                            Opt::UnlockStats => Some(Request::UnlockStats),
                            _ => None,
                        };
                    }
                }
                Row::Opt(opt) if visible => {
                    let wy = y + 2.;
                    let label = if *opt == Opt::PlacementMode {
                        ctx.assets
                            .lang
                            .translate("options.placementMode")
                            .to_owned()
                    } else {
                        opt.label()
                    };
                    let l = ui.ellipsize(&label, wx - label_x - 40.0);
                    ui.text(label_x, wy + 6.0, &l, WHITE);
                    let enabled = *opt != Opt::Difficulty
                        || ctx.sim.is_some_and(|sim| {
                            !sim.world
                                .storage
                                .as_ref()
                                .is_some_and(|save| save.level.difficulty_lock)
                        });
                    let preview_scale = self
                        .options
                        .gui_scale_preview
                        .unwrap_or(ctx.config.gui_scale);
                    let changed = enabled
                        && if *opt == Opt::GuiScale {
                            preview_scale != 0
                        } else {
                            opt.changed(ctx.config, gui_max)
                        };
                    let reset_x = geo.reset_x;
                    let line_from = label_x + ui.width(&label).min(wx - label_x - 40.0) + 8.0;
                    let line_to = if changed { reset_x - 8.0 } else { wx - 8.0 };
                    if line_to > line_from {
                        ui.fill_clipped(
                            [line_from, wy + 10.0, line_to - line_from, 1.0],
                            HAIRLINE,
                            clip,
                        );
                    }
                    if changed {
                        let r = [reset_x, wy, 20.0, 20.0];
                        let hover = ui.hovered(r);
                        let tex = if hover {
                            "gui/sprites/misc/icon_reset_highlighted.png"
                        } else {
                            "gui/sprites/misc/icon_reset.png"
                        };
                        if wy >= clip[0]
                            && wy + 20.0 <= clip[1] + 2.0
                            && let Some(s) = sheets::pixel_sprite(ctx.assets, tex)
                        {
                            ui.pixel_sprite(&s, reset_x, wy, 1.0);
                        }
                        if hover && ui.input.pressed && !ui.consumed {
                            ui.consumed = true;
                            ui.clicks += 1;
                            opt.reset(ctx.config);
                            if *opt == Opt::GuiScale {
                                self.options.gui_scale_preview = None;
                            }
                            committed = Some(committed.unwrap_or(false) | opt.rebuild());
                        }
                    }
                    let mut wr = [wx, wy, ww, 20.0];
                    if *opt == Opt::Difficulty {
                        // Difficulty lock button beside a narrower slider.
                        wr[2] = ww - 22.0;
                        let lock = [wx + ww - 20.0, wy, 20.0, 20.0];

                        if let Some(s) = sheets::pixel_sprite(
                            ctx.assets,
                            if !enabled {
                                "gui/sprites/widgets/button/button_locked_disabled.png"
                            } else if ui.hovered(lock) {
                                "gui/sprites/widgets/button/button_locked_highlighted.png"
                            } else {
                                "gui/sprites/widgets/button/button_locked.png"
                            },
                        ) && wy >= clip[0]
                            && wy + 20.0 <= clip[1] + 2.0
                        {
                            ui.pixel_sprite(&s, lock[0], lock[1], 1.0);
                        }
                    }
                    if enabled && ui.hovered(wr) && ui.mouse[1] >= clip[0] && ui.mouse[1] < clip[1]
                    {
                        ui.cursor_icon = winit::window::CursorIcon::Pointer;
                    }
                    let widget = if *opt == Opt::GuiScale {
                        gui_scale_widget(preview_scale, gui_max)
                    } else {
                        opt.widget(ctx.config, gui_max)
                    };
                    match widget {
                        Widget::TooltipStyle => {
                            let styles = ui.tooltip_styles;
                            let last = styles.len().saturating_sub(1);
                            let mut index = if ctx.config.tooltip_style == "default" {
                                styles.iter().position(|s| s.id == "default").unwrap_or(0)
                            } else {
                                ui.tooltip_style
                            };
                            let v = index as f32 / last.max(1) as f32;
                            if let Some(nv) = ui.bta_slider(wr, "", v, clip) {
                                index = (nv * last as f32).round() as usize;
                                if let Some(style) = styles.get(index)
                                    && ctx.config.tooltip_style != style.id
                                {
                                    ctx.config.tooltip_style.clone_from(&style.id);
                                    self.options.dirty.get_or_insert(false);
                                }
                            }
                            if let Some(style) = styles.get(index)
                                && wy >= clip[0]
                                && wy + 20. <= clip[1]
                            {
                                ui.tooltip_style = index;
                                let label = ctx.assets.lang.translate(&style.translation_key);
                                let w = ui.width(label);
                                let x = wr[0] + (wr[2] / 2.).floor() - (w / 2.).floor();
                                let y = wy + 6.;
                                ui.tooltip_background([x - 2., y - 2., w + 3., 12.]);
                                ui.text_flat(x, y, label, WHITE);
                            }
                        }
                        Widget::Switch(on) => {
                            if ui.switch(wr, on, clip) {
                                opt.toggle(ctx.config);
                                committed = Some(committed.unwrap_or(false) | opt.rebuild());
                            }
                        }
                        Widget::Slider(v, label) => {
                            let label = if !enabled {
                                ctx.assets.lang.translate("options.difficulty.locked")
                            } else if *opt == Opt::PlacementMode {
                                ctx.assets.lang.translate(&label)
                            } else {
                                &label
                            };
                            if let Some(nv) = ui.options_slider(wr, label, v, clip, enabled) {
                                if *opt == Opt::GuiScale {
                                    // Java `applyOnRelease`: preview the knob/label
                                    // and keep `resolution.setScale` until release.
                                    let next = gui_scale_from_slider(nv, gui_max);
                                    self.options.gui_scale_preview = Some(next);
                                    if next != ctx.config.gui_scale {
                                        self.options.dirty.get_or_insert(false);
                                    }
                                } else {
                                    let before = ctx.config.clone();
                                    opt.set_slider(ctx.config, nv, gui_max);
                                    if *ctx.config != before {
                                        let d = self.options.dirty.get_or_insert(false);
                                        *d |= opt.rebuild();
                                    }
                                }
                            }
                        }
                        Widget::Button(label) => {
                            if wy >= clip[0] && wy + 20.0 <= clip[1] && ui.button(wr, &label, true)
                            {
                                request = Some(match opt {
                                    Opt::ReloadSound => Request::ReloadSound,
                                    Opt::OpenAchievements => Request::OpenAchievements,
                                    _ => Request::Prepare,
                                });
                            }
                        }
                        Widget::Key(action) => {
                            let key = ctx.config.key_for(action).to_string();
                            let chord = DEBUG_CHORDS.contains(&action);
                            let clash = !key.is_empty()
                                && KEYBINDS.iter().any(|(a, _, _)| {
                                    *a != action
                                        && DEBUG_CHORDS.contains(a) == chord
                                        && ctx.config.key_for(a) == key
                                });
                            let shown = if self.options.rebinding == Some(action) {
                                "> ??? <".to_string()
                            } else if clash {
                                format!("\u{a7}c{}", key_display(&key))
                            } else {
                                key_display(&key)
                            };
                            let kr = [wx, wy, KEY_W, 20.0];
                            if wy >= clip[0] && wy + 20.0 <= clip[1] {
                                if ui.button(kr, &shown, true) {
                                    self.options.rebinding = Some(action);
                                }
                                let cr = [wx + KEY_W, wy, KEY_CLEAR_W, 20.0];
                                let tex = if ui.hovered(cr) {
                                    "gui/sprites/screen/options/clear_highlighted.png"
                                } else {
                                    "gui/sprites/screen/options/clear.png"
                                };
                                if let Some(s) = sheets::pixel_sprite(ctx.assets, tex) {
                                    ui.pixel_sprite(&s, cr[0], cr[1], 1.0);
                                }
                                if ui.hovered(cr) && ui.input.pressed && !ui.consumed {
                                    ui.consumed = true;
                                    ui.clicks += 1;
                                    ctx.config
                                        .keybinds
                                        .insert(action.to_string(), String::new());
                                    committed = Some(committed.unwrap_or(false));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            y += h;
        }
        if let Some(key) = toggle_section
            && !self.options.collapsed.remove(&key)
        {
            self.options.collapsed.insert(key);
        }
        ui.list.scissor(None);
        if !in_world {
            for (x, width) in [(0., geo.sidebar), (pane_x, lw - pane_x)] {
                ui.list
                    .linear_fade(ui.px([x, TOP, width, 4.]), [0., 0., 0., 1.], [0, 0, 0, 255]);
                ui.list.linear_fade(
                    ui.px([x, bottom - 4., width, 4.]),
                    [0., 1., 0., 0.],
                    [0, 0, 0, 255],
                );
            }
        }
        if content >= view {
            // Scrollbar: black track, `#C0C0C0` thumb with a `#808080` edge.
            ui.fill(track, [0, 0, 0, 255]);
            let th = if content > view {
                ((view / content) * track[3]).floor().clamp(32.0, track[3])
            } else {
                track[3]
            };
            let ty = if max_scroll > 0.0 {
                TOP + ((track[3] - th) * self.options.scroll / max_scroll).floor()
            } else {
                TOP
            };
            ui.fill([pane_r, ty, SCROLLBAR_W, th], [128, 128, 128, 255]);
            ui.fill(
                [pane_r + 1., ty, SCROLLBAR_W - 1.0, th - 1.0],
                [192, 192, 192, 255],
            );
        }
        if !ui.dragging() {
            if let Some(scale) = self.options.gui_scale_preview.take()
                && scale != ctx.config.gui_scale
            {
                ctx.config.gui_scale = scale;
                self.options.dirty.get_or_insert(false);
            }
            if let Some(rebuild) = self.options.dirty.take() {
                committed = Some(committed.unwrap_or(false) | rebuild);
            }
        }
        let mut pack_action = None;
        match pack_event {
            Some(packs::PackEvent::Selection) => committed = Some(committed.unwrap_or(false)),
            Some(packs::PackEvent::Language) => {
                committed = Some(committed.unwrap_or(false));
                pack_action = Some(Action::ReloadLanguage);
            }
            Some(packs::PackEvent::Apply) => pack_action = Some(Action::ApplyAssetPacks),
            Some(packs::PackEvent::OpenFolder(dir)) => pack_action = Some(Action::OpenFolder(dir)),
            None => {}
        }
        if let Some(rebuild) = committed {
            out.push(Action::ConfigChanged { rebuild });
        }
        if holiday_textures != ctx.config.option_switch("holiday_textures", true) {
            out.push(Action::RefreshPackTextures);
        }
        out.extend(pack_action);
        match request {
            Some(Request::OpenWorlds) => out.push(Action::OpenFolder(
                crate::config::WorldManager::default_root(),
            )),
            Some(Request::OpenScreenshots) => {
                out.push(Action::OpenFolder(crate::live::screenshot_dir()))
            }
            Some(Request::Prepare) => out.push(Action::Prepare),
            Some(Request::ReloadSound) => out.push(Action::ReloadSound),
            Some(Request::OpenAchievements) => self.push(super::Screen::Achievements),
            Some(Request::OpenTextureViewer) => self.push(super::Screen::TextureViewer),
            Some(Request::OpenFontViewer) => self.push(super::Screen::FontViewer),
            Some(Request::OpenModelViewer) => self.push(super::Screen::ModelViewer),
            Some(Request::OpenSoundTest) => self.push(super::Screen::SoundTest),
            Some(Request::OpenSeedViewer) => out.push(Action::OpenSeedViewer),
            Some(Request::ForceAmbientMusic) => out.push(Action::ForceAmbientMusic),
            Some(Request::EnableCheats) => out.push(Action::EnableCheats),
            Some(Request::WipeStats) => out.push(Action::WipeStats),
            Some(Request::UnlockStats) => out.push(Action::UnlockStats),
            Some(Request::EditHud) => self.push(super::Screen::HudEditor),
            Some(Request::ControllerSetup) => self.push(super::Screen::ControllerSetup),
            None => {}
        }
        if ui.button([cx - 100.0, lh - 24.0, 200.0, 20.0], "Done", true) {
            if self.options.page == Page::AssetPacks {
                out.push(Action::ApplyPendingAssetPacks);
            }
            self.options.rebinding = None;
            self.options.search_focus = false;
            self.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_screen_shortcuts_tooltips_and_search() {
        {
            let rows = rows(&OptionsState::default(), false);
            let ui = rows
                .iter()
                .position(
                    |row| matches!(row, Row::Header(title, _, _) if title == "User Interface"),
                )
                .unwrap();
            assert_eq!(rows.iter().map(row_height).sum::<f32>(), 648.);
            assert_eq!(TOP + rows[..ui].iter().map(row_height).sum::<f32>(), 216.);
            assert!(matches!(rows[ui + 1], Row::Shortcut(Opt::EditHud)));
            assert!(matches!(rows[ui + 2], Row::Opt(Opt::GuiScale)));
        }
        {
            use crate::gui::{SystemInfo, UiInput};
            let Some(assets) =
                crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                    .unwrap()
            else {
                return;
            };
            let mut state = GuiState::default();
            state.open_options(Page::General);
            let rows = rows(&state.options, false);
            let row = rows
                .iter()
                .position(|row| matches!(row, Row::Opt(Opt::TooltipStyle)))
                .unwrap();
            let y = TOP + rows[..row].iter().map(row_height).sum::<f32>() + 12.;
            let geometry = OptionsLayout::new(800.);
            let mut config = crate::config::GameConfig {
                gui_scale: 1,
                ..Default::default()
            };
            let mut ctx = GuiContext {
                config: &mut config,
                sim: None,
                third_person: false,
                assets: &assets,
                subtitles: &[],
                controllers: &[],
                icon: &|_, _| 0,
                measure: &|s| s.len() as f32 * 6.,
                info: &SystemInfo::default(),
                debug: None,
                preparing: false,
            };
            let mut list = bta_render::UiDrawList::new();
            let mut input = UiInput {
                mouse: [geometry.control_x + CONTROL_W - 1., y],
                pressed: true,
                down: true,
                ..Default::default()
            };
            let mut click = input.clone();
            click.mouse = [geometry.control_x + 5., TOP + 2. * ROW + 12.];
            state.draw(&mut list, 800., 720., &click, &mut ctx);
            assert_eq!(ctx.config.difficulty, 2);
            state.draw(&mut list, 800., 720., &input, &mut ctx);
            assert_eq!(ctx.config.tooltip_style, "stone");
            input.pressed = false;
            input.down = false;
            input.released = true;
            assert!(
                state
                    .draw(&mut list, 800., 720., &input, &mut ctx)
                    .iter()
                    .any(|a| matches!(a, Action::ConfigChanged { rebuild: false }))
            );
            input = UiInput {
                mouse: [geometry.reset_x + 10., y],
                pressed: true,
                down: true,
                ..Default::default()
            };
            state.draw(&mut list, 800., 720., &input, &mut ctx);
            assert_eq!(ctx.config.tooltip_style, "default");
            let mut wheel = UiInput {
                mouse: [600., 400.],
                scroll: -1.,
                ..Default::default()
            };
            for (ctrl, expected) in [(false, 20.), (true, 120.), (true, 160.)] {
                wheel.ctrl = ctrl;
                state.draw(&mut list, 960., 540., &wheel, &mut ctx);
                assert_eq!(state.options.scroll, expected);
            }
            wheel.alt = true;
            wheel.scroll = 1.;
            for scale in [2, 0] {
                state.draw(&mut list, 960., 540., &wheel, &mut ctx);
                assert_eq!(ctx.config.gui_scale, scale);
            }
            wheel.scroll = -1.;
            state.draw(&mut list, 960., 540., &wheel, &mut ctx);
            assert_eq!(ctx.config.gui_scale, 1);
            wheel.alt = false;
            // `ToggleableOptionComponent.applyOnRelease`: GUI Scale knob/label
            // preview while dragged; `config.gui_scale` commits once on release.
            // Other sliders still write through on every drag frame.
            {
                let (w, h) = (1280., 720.);
                let gui_max = crate::gui::max_gui_scale(w, h);
                assert_eq!(gui_max, 3);
                let geometry = OptionsLayout::new(w);
                let slider_x = |pos: f32| geometry.control_x + 4. + pos * (CONTROL_W - 8.);
                let row_center = |page: Page, opt: Opt| {
                    let page_rows = super::rows(
                        &OptionsState {
                            page,
                            ..Default::default()
                        },
                        false,
                    );
                    let i = page_rows
                        .iter()
                        .position(|row| matches!(row, Row::Opt(found) if *found == opt))
                        .unwrap();
                    TOP + page_rows[..i].iter().map(row_height).sum::<f32>() + 12.
                };
                for page in [Page::Accessibility, Page::General] {
                    ctx.config.gui_scale = 1;
                    state.options.page = page;
                    state.options.scroll = 0.;
                    let y = row_center(page, Opt::GuiScale);
                    let mut input = UiInput {
                        mouse: [slider_x(1.0), y],
                        pressed: true,
                        down: true,
                        ..Default::default()
                    };
                    state.draw(&mut list, w, h, &input, &mut ctx);
                    input.pressed = false;
                    input.mouse[0] = slider_x(0.0);
                    let actions = state.draw(&mut list, w, h, &input, &mut ctx);
                    assert_eq!(ctx.config.gui_scale, 1, "{page:?} kept scale while dragged");
                    assert!(
                        !actions
                            .iter()
                            .any(|a| matches!(a, Action::ConfigChanged { .. })),
                        "{page:?} deferred ConfigChanged while dragged"
                    );
                    input.mouse[0] = slider_x(0.5);
                    state.draw(&mut list, w, h, &input, &mut ctx);
                    assert_eq!(ctx.config.gui_scale, 1, "{page:?} kept scale mid-drag");
                    input.down = false;
                    input.released = true;
                    let actions = state.draw(&mut list, w, h, &input, &mut ctx);
                    assert_eq!(ctx.config.gui_scale, 2, "{page:?} committed on release");
                    assert!(
                        actions
                            .iter()
                            .any(|a| matches!(a, Action::ConfigChanged { rebuild: false }))
                    );
                }
                ctx.config.gui_scale = 1;
                ctx.config.fov = 70.;
                state.options.page = Page::General;
                state.options.scroll = 0.;
                let y = row_center(Page::General, Opt::Fov);
                let mut input = UiInput {
                    mouse: [slider_x(0.4), y],
                    pressed: true,
                    down: true,
                    ..Default::default()
                };
                state.draw(&mut list, w, h, &input, &mut ctx);
                input.pressed = false;
                input.mouse[0] = slider_x(1.0);
                state.draw(&mut list, w, h, &input, &mut ctx);
                assert_eq!(ctx.config.fov, 130.);
                input.down = false;
                input.released = true;
                state.draw(&mut list, w, h, &input, &mut ctx);
                assert_eq!(ctx.config.fov, 130.);
                ctx.config.gui_scale = 1;
                ctx.config.fov = 70.;
                state.options.page = Page::General;
                state.options.scroll = 0.;
            }
            click.mouse = [957., 300.];
            state.draw(&mut list, 960., 540., &click, &mut ctx);
            click.pressed = false;
            click.mouse[1] -= 122.;
            state.draw(&mut list, 960., 540., &click, &mut ctx);
            assert_eq!(state.options.scroll, 0.);
            wheel.scroll = -2.;
            state.draw(&mut list, 960., 540., &wheel, &mut ctx);
            click.pressed = true;
            for (y, path) in [
                (476., crate::config::WorldManager::default_root()),
                (500., crate::live::screenshot_dir()),
            ] {
                click.mouse = [600., y];
                let actions = state.draw(&mut list, 960., 540., &click, &mut ctx);
                assert!(
                    actions
                        .iter()
                        .any(|a| matches!(a, Action::OpenFolder(dir) if dir == &path))
                );
                click.mouse[0] = 894.;
                assert!(
                    !state
                        .draw(&mut list, 960., 540., &click, &mut ctx)
                        .iter()
                        .any(|a| matches!(a, Action::OpenFolder(_)))
                );
            }
            state.options.page = Page::Search;
            state.options.scroll = 0.;
            click.mouse = [600., 36.];
            use crate::gui::TextEdit;
            click.text_edits = vec![
                TextEdit::Text("soud".into()),
                TextEdit::Move {
                    forward: false,
                    word: false,
                },
                TextEdit::Text("n".into()),
            ];
            state.draw(&mut list, 960., 540., &click, &mut ctx);
            assert_eq!(state.options.search.value, "sound");
            click.text_edits.clear();
            for (x, y, key) in [
                (280., 89., "Search/Player/Player"),
                (260., 65., "Search/Player"),
            ] {
                click.mouse = [x, y];
                state.draw(&mut list, 960., 540., &click, &mut ctx);
                assert!(state.options.collapsed.contains(key));
            }
            click.mouse = [682., 36.];
            state.draw(&mut list, 960., 540., &click, &mut ctx);
            assert!(state.options.search.value.is_empty());
            assert!(
                !state
                    .options
                    .collapsed
                    .iter()
                    .any(|key| key.starts_with("Search/"))
            );
        }
        {
            let mut st = OptionsState {
                page: Page::Search,
                ..Default::default()
            };
            assert!(matches!(rows(&st, false).as_slice(), [Row::Search]));
            for query in [
                "open hud editor",
                "controller setup",
                "discord",
                "rich presence",
                "worlds folder",
                "screenshots folder",
            ] {
                st.search.set(query.into());
                assert!(matches!(rows(&st, false).as_slice(), [Row::Search]));
            }
            st.search.set("SoUnD".into());
            let results = rows(&st, false);
            assert!(matches!(
                results.as_slice(),
                [
                    Row::Search,
                    Row::Header(_, _, Some(Page::Player)),
                    Row::Header(_, _, None),
                    Row::Opt(Opt::Extra("hurt_sound", ..)),
                    Row::Header(_, _, Some(Page::Audio)),
                    Row::Header(_, _, None),
                    Row::Opt(Opt::Extra("selected_soundtrack", ..)),
                    Row::Opt(Opt::Extra("vol_cave", ..))
                ]
            ));
            assert_eq!(results.iter().map(row_height).sum::<f32>(), 194.);
            st.search.set("bright".into());
            let r = rows(&st, false);
            let opts: Vec<Opt> = r
                .iter()
                .filter_map(|r| match r {
                    Row::Opt(o) => Some(*o),
                    _ => None,
                })
                .collect();
            assert_eq!(opts, vec![Opt::Brightness]);
            st.page = Page::General;
            st.collapsed.insert("General/Miscellaneous".into());
            assert!(matches!(
                rows(&st, false).as_slice(),
                [
                    ..,
                    Row::Shortcut(Opt::OpenWorlds),
                    Row::Shortcut(Opt::OpenScreenshots)
                ]
            ));
            st.collapsed.insert("General/Gameplay".into());
            assert!(
                rows(&st, false)
                    .iter()
                    .all(|r| !matches!(r, Row::Opt(Opt::Fov)))
            );
        }
    }
}
