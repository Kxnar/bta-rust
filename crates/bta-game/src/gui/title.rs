//! The out-of-game screens: title menu, world list, world deletion, Create World,
//! World Settings and Asset Packs.

use super::{
    Action, DARK_GRAY, GRAY, GuiContext, GuiState, RED, Rgba, Screen, TextEdit, Ui, WHITE, YELLOW,
    icon_button, sheets, world_settings::WorldChoice, world_text::WorldText,
};
use crate::config::{PrismWorldSummary, WorldSummary};
use bta_assets::PreparedAssets;
use bta_render::UiSprite;
use bta_world::{Gamemode, WorldType};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Seconds each title backdrop is shown.
const BACKDROP_SECONDS: f32 = 20.0;
const BACKDROP_FADE: f32 = 0.6;
const SPLASH: Rgba = [0xFF, 0xFF, 0x00, 255];
/// Shown when the prepared assets carry no `splashes.txt`.
const FALLBACK_SPLASH: &str = "Better than Adventure!";
const WORLD_DOUBLE_CLICK: Duration = Duration::from_millis(250);

pub(super) const NEW_ISSUE: &str = "https://github.com/Kxnar/bta-rust/issues/new";
const LINKS: &[(&str, [u8; 3], Option<&str>)] = &[
    ("credits", [159, 159, 159], None),
    (
        "website",
        [90, 169, 56],
        Some("https://github.com/Kxnar/bta-rust"),
    ),
    // ("discord", [88, 101, 242], Some("https://betterthanadventure.net/discord")),
    // ("youtube", [255, 0, 0], Some("https://www.youtube.com/channel/UC_GT4t8Io87-UTzaGNnsuMg")),
];

/// Title screen backdrop cycle and splash choice.
#[derive(Clone, Debug)]
pub(crate) struct TitleState {
    /// When the title screen was (re)opened; drives the backdrop cycle.
    pub(super) since: Instant,
    backdrop_seed: usize,
    /// Splash shown under the logo (index into `PreparedAssets::splashes`).
    splash: Option<usize>,
    link_widths: [f32; LINKS.len()],
    holiday: Option<&'static str>,
    snow: super::title_holidays::Snow,
}

impl Default for TitleState {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as usize);
        Self {
            since: Instant::now(),
            backdrop_seed: seed,
            splash: None,
            link_widths: [0.; LINKS.len()],
            holiday: super::title_holidays::today(),
            snow: Default::default(),
        }
    }
}

impl TitleState {
    /// Restart the backdrop cycle and pick a new splash.
    pub(super) fn reopen(&mut self) {
        self.since = Instant::now();
        self.splash = None;
        self.link_widths.fill(0.);
        self.holiday = super::title_holidays::today();
        self.snow = Default::default();
    }
}

/// Native saves and Prism worlds shown on Select World.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorldListState {
    pub(crate) native: Vec<WorldSummary>,
    pub(crate) prism: Vec<PrismWorldSummary>,
    pub(crate) selected: Option<usize>,
    selected_prism: Option<usize>,
    rename: WorldText,
    rename_focused: bool,
    /// List scroll, logical pixels.
    pub(super) scroll: f32,
    last_click: Option<(usize, Instant)>,
}

impl WorldListState {
    fn move_selection(&mut self, up: bool, down: bool) {
        let next = if up {
            self.selected.and_then(|index| index.checked_sub(1))
        } else if down {
            Some(self.selected.map_or(0, |index| index + 1))
        } else {
            None
        };
        if let Some(index) = next.filter(|&index| index < self.native.len()) {
            self.selected = Some(index);
            self.selected_prism = None;
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CreateForm {
    fields: [WorldText; 2],
    pub(crate) world_type: WorldChoice,
    pub(crate) cheats: bool,
    focus: Option<usize>,
    /// `Survival`, `Creative`, `Hardcore`, `Adventure`.
    pub(crate) mode: u8,
    /// Placeholder seed shown in the empty Seed field (used when it stays empty).
    pub(crate) seed_hint: Option<i64>,
    pub(super) settings: super::world_settings::Settings,
}

impl Default for CreateForm {
    fn default() -> Self {
        Self {
            fields: Default::default(),
            world_type: WorldChoice::Standard(WorldType::OverworldExtended),
            cheats: false,
            focus: None,
            mode: 0,
            seed_hint: None,
            settings: Default::default(),
        }
    }
}

impl CreateForm {
    fn create_action(&self, seed: i64) -> Action {
        let name = self.fields[0].value.clone();
        let gamemode = self.gamemode();
        match self.world_type {
            WorldChoice::Gallery => Action::CreateDebugGallery {
                name,
                seed,
                gamemode,
                cheats: self.cheats,
            },
            WorldChoice::Standard(world_type) => Action::CreateWorld {
                name,
                seed,
                world_type,
                gamemode,
                settings: self.creation_settings(),
            },
        }
    }

    fn creation_settings(&self) -> bta_world::CreationSettings {
        use bta_core::nbt::NbtTag;
        let overrides = self
            .settings
            .mob_overrides
            .iter()
            .map(|(key, &allow)| (key.clone(), NbtTag::Byte(i8::from(allow))))
            .collect();
        bta_world::CreationSettings {
            cheats_enabled: self.cheats,
            game_rules: self.settings.rules.clone(),
            overworld_settings: self
                .settings
                .dimension_settings(self.world_type.generator(), false),
            nether_settings: self
                .settings
                .dimension_settings(self.world_type.generator(), true),
            spawn_config: [
                (
                    "hostile".into(),
                    NbtTag::Byte(i8::from(self.settings.allow_hostile)),
                ),
                (
                    "passive".into(),
                    NbtTag::Byte(i8::from(self.settings.allow_passive)),
                ),
                ("overrides".into(), NbtTag::Compound(overrides)),
            ]
            .into(),
        }
    }

    /// The selected `ScreenCreateWorld.GAMEMODES` entry.
    pub(crate) fn gamemode(&self) -> Gamemode {
        Gamemode::CREATABLE[usize::from(self.mode.min(3))]
    }

    fn reroll_seed(&mut self, seed: i64) {
        self.fields[1].set(String::new());
        self.seed_hint = Some(seed);
    }

    fn set_focus(&mut self, field: Option<usize>, tick: u64) {
        if self.focus != field
            && let Some(index) = field
        {
            self.fields[index].focus(tick);
        }
        self.focus = field;
    }

    fn advance_focus(&mut self, tick: u64) {
        self.set_focus(Some(usize::from(self.focus == Some(0))), tick);
    }
}

const WORLD_FIELD_LIMITS: [usize; 2] = [32, 1000];

/// Seed text uses the generated seed when empty or numerically zero.
fn parse_seed(text: &str) -> Option<i64> {
    if text.is_empty() {
        return None;
    }
    if let Some(value) = text
        .parse::<i64>()
        .ok()
        .or_else(|| parse_non_ascii_number(text))
    {
        return (value != 0).then_some(value);
    }
    let mut h: i32 = 0;
    for u in text.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(u));
    }
    Some(i64::from(h))
}

fn parse_non_ascii_number(text: &str) -> Option<i64> {
    if text.is_ascii() {
        return None;
    }
    // Long.parseLong uses Character.digit on UTF-16 units. These are the
    // non-ASCII decimal zeroes in the Java 17 basic multilingual plane.
    const ZEROES: [u16; 36] = [
        0x0660, 0x06f0, 0x07c0, 0x0966, 0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66, 0x0ce6,
        0x0d66, 0x0de6, 0x0e50, 0x0ed0, 0x0f20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0,
        0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0,
        0xaa50, 0xabf0, 0xff10,
    ];
    let mut ascii = String::with_capacity(text.len());
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.len() < text.len() {
        ascii.push(char::from(text.as_bytes()[0]));
    }
    for unit in digits.encode_utf16() {
        let unit = if unit < 128 {
            unit as u8
        } else {
            let index = ZEROES
                .partition_point(|&zero| zero <= unit)
                .checked_sub(1)?;
            let digit = unit - ZEROES[index];
            if digit >= 10 {
                return None;
            }
            b'0' + digit as u8
        };
        if !unit.is_ascii_digit() {
            return None;
        }
        ascii.push(char::from(unit));
    }
    ascii.parse().ok()
}

pub(crate) fn world_type_label(t: WorldType) -> &'static str {
    match t {
        WorldType::OverworldDefault => "Overworld Default",
        WorldType::OverworldExtended => "Overworld Extended",
        WorldType::Flat => "Flat",
        preset => short_world_type(preset.key()),
    }
}

fn world_type_def(assets: &PreparedAssets, t: WorldType) -> Option<&str> {
    assets
        .registry
        .world_types
        .iter()
        .find(|d| d.key == t.key())
        .map(|d| d.translation_key.as_str())
}

/// `worldType.*.name` from the language files.
pub(crate) fn world_type_name(assets: &PreparedAssets, t: WorldType) -> String {
    world_type_def(assets, t)
        .and_then(|k| assets.lang.get(&format!("{k}.name")).map(str::to_string))
        .unwrap_or_else(|| world_type_label(t).to_string())
}

/// `worldType.*.desc` lines for the tooltip.
pub(crate) fn world_type_description(assets: &PreparedAssets, t: WorldType) -> Option<Vec<String>> {
    let k = world_type_def(assets, t)?;
    let desc = assets.lang.get(&format!("{k}.desc"))?;
    Some(
        std::iter::once(world_type_name(assets, t))
            .chain(desc.split("\\n").map(str::to_string))
            .collect(),
    )
}

pub(crate) fn short_world_type(key: &str) -> &str {
    key.rsplit(':').next().unwrap_or(key)
}

impl GuiState {
    pub(crate) fn refresh_worlds(
        &mut self,
        native: Vec<WorldSummary>,
        prism: Vec<PrismWorldSummary>,
    ) {
        self.worlds.native = native;
        self.worlds.prism = prism;
        if self
            .worlds
            .selected
            .is_some_and(|i| i >= self.worlds.native.len())
        {
            self.worlds.selected = None;
        }
        if self
            .worlds
            .selected_prism
            .is_some_and(|i| i >= self.worlds.prism.len())
        {
            self.worlds.selected_prism = None;
        }
    }

    /// `ScreenMainMenu`: panorama backdrop, logo, splash and the BTA button column.
    pub(super) fn title_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let (lw, lh) = (ui.lw, ui.lh);
        let n = sheets::title_background_count(ctx.assets);
        if n > 0 {
            let t = self.title.since.elapsed().as_secs_f32();
            let cycle = (t / BACKDROP_SECONDS) as usize;
            self.backdrop = Some((self.title.backdrop_seed + cycle) % n);
            ui.opaque_base();
            let (w, h) = (ui.w, ui.h);
            ui.list
                .sprite(UiSprite::TitleBackdrop, 0.0, 0.0, w, h, WHITE);
            let phase = t % BACKDROP_SECONDS;
            let fade_in = if cycle == 0 {
                0.0
            } else {
                1.0 - phase / BACKDROP_FADE
            };
            let fade_out = (phase - (BACKDROP_SECONDS - BACKDROP_FADE)) / BACKDROP_FADE;
            let fade = fade_in.max(fade_out).clamp(0.0, 1.0);
            if fade > 0.0 {
                ui.fill([0.0, 0.0, lw, lh], [0, 0, 0, (fade * 255.0) as u8]);
            }
        } else {
            self.backdrop = None;
            ui.dirt_background();
        }
        let cx = (lw / 2.0).floor();
        // Keep the cog above the angled splash without moving it toward the buttons.
        super::port_logo::draw(ui, cx, 18.);
        let splashes = &ctx.assets.splashes;
        if self.title.splash.is_none_or(|i| i >= splashes.len()) && !splashes.is_empty() {
            self.title.splash =
                Some((self.title.backdrop_seed.wrapping_mul(2654435761) >> 7) % splashes.len());
        }
        let splash = self
            .title
            .splash
            .and_then(|i| splashes.get(i))
            .map_or(FALLBACK_SPLASH, String::as_str);
        let splash = if let Some(key) = self.title.holiday {
            if key.ends_with(".xmas") {
                self.title.snow.draw(ui, ctx.assets, self.gui_tick());
            }
            ctx.assets.lang.get(key).unwrap_or(splash)
        } else {
            splash
        };
        self.draw_splash(ui, cx + 140.0, 80.0, splash);

        // Leave four pixels below the 104px button group for the three-line footer.
        let y = ((lh / 4.0).floor() + 48.0).min(lh - 104. - 4. - 30.);
        let ready = ctx.info.cache.is_some();
        let tr = &ctx.assets.lang;
        if ui.button(
            [cx - 100.0, y, 200.0, 20.0],
            tr.get("gui.main_menu.button.singleplayer")
                .unwrap_or("Singleplayer"),
            true,
        ) {
            self.worlds.selected_prism = None;
            self.push(Screen::Worlds);
        }
        let mp = [cx - 100.0, y + 24.0, 200.0, 20.0];
        ui.button(
            mp,
            tr.get("gui.main_menu.button.multiplayer")
                .unwrap_or("Multiplayer"),
            false,
        );
        let mp_hover = ui.hovered(mp);
        // `ScreenMainMenu` button 3 opens Options on `OptionsPages.ASSET_PACKS`; the
        // cache screen stays the way in while the assets are not prepared.
        if ui.button(
            [cx - 100.0, y + 48.0, 200.0, 20.0],
            tr.get("gui.main_menu.button.asset_packs")
                .unwrap_or("Asset Packs"),
            true,
        ) {
            if ready {
                self.open_options(super::options::Page::AssetPacks);
            } else {
                self.push(Screen::AssetPacks);
            }
        }
        // Button 9 (`button_language`) opens `OptionsPages.LANGUAGE`.
        let lang = [cx + 104.0, y + 84.0, 20.0, 20.0];
        let tex = if ui.hovered(lang) {
            "gui/sprites/misc/button_language_highlighted.png"
        } else {
            "gui/sprites/misc/button_language.png"
        };
        let lang_clicked = match sheets::pixel_sprite(ctx.assets, tex) {
            Some(sprite) => {
                ui.pixel_sprite(&sprite, lang[0], lang[1], 1.0);
                let hit = ui.clicked(lang);
                ui.clicks += u32::from(hit);
                hit
            }
            None => ui.button(lang, "", true),
        };
        if lang_clicked {
            self.open_options(super::options::Page::LanguagePacks);
        }
        if ui.button(
            [cx - 100.0, y + 84.0, 98.0, 20.0],
            tr.get("gui.main_menu.button.options")
                .unwrap_or("Options..."),
            true,
        ) {
            self.push(Screen::Options);
        }
        if ui.button(
            [cx + 2.0, y + 84.0, 98.0, 20.0],
            tr.get("gui.main_menu.button.quit_game")
                .unwrap_or("Quit Game"),
            true,
        ) {
            out.push(Action::Quit);
        }
        if icon_button(
            ui,
            ctx,
            [cx - 124., y + 84., 20., 20.],
            "gui/sprites/misc/button_support",
        ) {
            out.push(Action::OpenUrl(NEW_ISSUE.into()));
        }
        ui.text(
            2.,
            2.,
            "Better than Adventure! 8.0.1",
            if n == 0 { [80, 80, 80, 255] } else { WHITE },
        );
        if ready {
            for (line, offset) in [
                (tr.translate("gui.main_menu.label.disclaimer.1"), 30.),
                (tr.translate("gui.main_menu.label.disclaimer.2"), 20.),
                (
                    "Not an official BTA product. Not associated with the BTA devs.",
                    10.,
                ),
            ] {
                ui.text(lw - ui.width(line).ceil() - 2., lh - offset, line, WHITE);
            }
            self.title_links(ui, ctx, out);
        } else {
            ui.text(2., lh - 10., "Assets not prepared - open Asset Packs", RED);
        }
        if mp_hover {
            ui.tooltip(&["Multiplayer".into(), "Not available in BTA-Rust yet".into()]);
        }
    }

    fn title_links(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        // ClickableLabelElement hit-tests the width from the preceding frame.
        let top = ui.lh - 1. - LINKS.len() as f32 * 12.;
        for (i, &(key, color, target)) in LINKS.iter().enumerate() {
            let Some(icon) = sheets::pixel_sprite(
                ctx.assets,
                &format!("gui/sprites/screen/main_menu/icon_{key}.png"),
            ) else {
                continue;
            };
            let y = top + i as f32 * 12.;
            let width = icon.size[0] as f32;
            let old = [1., y, self.title.link_widths[i].max(width + 4.), 12.];
            let hover = ui.hovered(old);
            let label_key = format!("gui.main_menu.button.{key}");
            let label = if key == "website" {
                "GitHub"
            } else {
                ctx.assets.lang.translate(&label_key)
            };
            let w = width
                + if hover {
                    8. + ui.width(label).ceil()
                } else {
                    4.
                };
            self.title.link_widths[i] = w;
            ui.fill(
                [1., y, w, 12.],
                if hover {
                    [128, 128, 192, 127]
                } else {
                    [0, 0, 0, 127]
                },
            );
            let tint: [u8; 3] = if hover { [255, 255, 160] } else { color };
            for shift in [1, 0] {
                for &(dx, dy, len, mut rgba) in &icon.runs {
                    for c in 0..3 {
                        rgba[c] =
                            (u16::from(rgba[c]) * u16::from(tint[c] >> (shift * 2)) / 255) as u8;
                    }
                    ui.fill(
                        [
                            3. + f32::from(dx) + shift as f32,
                            y + 1. + f32::from(dy) + shift as f32,
                            f32::from(len),
                            1.,
                        ],
                        rgba,
                    );
                }
            }
            if hover {
                ui.cursor_icon = winit::window::CursorIcon::Pointer;
                ui.text(7. + width, y + 2., label, [255, 255, 160, 255]);
            }
            if ui.clicked(old) {
                ui.clicks += 1;
                if let Some(url) = target {
                    out.push(Action::OpenUrl(url.into()));
                } else {
                    self.push(Screen::Credits);
                }
            }
        }
    }

    pub(super) fn rename_world_popup(
        &mut self,
        ui: &mut Ui<'_>,
        lang: &bta_assets::Lang,
        dir: String,
        out: &mut Vec<Action>,
    ) {
        let tick = self.gui_tick();
        let cx = (ui.lw / 2.).floor();
        let (x, y) = (cx - 70., (ui.lh / 2.).floor() - 46.);
        ui.fill([x - 1., y - 1., 142., 94.], GRAY);
        ui.dirt([x, y, 140., 92.], [64, 64, 64, 255]);
        ui.centered(
            cx,
            y + 8.,
            lang.translate("gui.select_world.label.rename_title"),
            WHITE,
        );
        ui.centered(
            cx,
            y + 24.,
            lang.translate("gui.select_world.label.world_name"),
            WHITE,
        );
        let field = [x + 8., y + 40., 124., 20.];
        let state = &mut self.worlds;
        if ui.input.pressed || ui.input.right_pressed {
            let focused = ui.hovered(field);
            if focused && !state.rename_focused {
                state.rename.focus(tick);
            }
            state.rename_focused = focused;
            if focused && ui.input.right_pressed {
                state.rename.set(String::new());
            }
        }
        if state.rename_focused {
            for edit in &ui.input.text_edits {
                state.rename.edit(edit, 1000, &mut self.chat);
            }
            if ui.input.text_edits.is_empty() {
                state.rename.insert(&ui.input.text, 1000);
                if ui.input.backspace {
                    state.rename.erase(false, false);
                }
            }
        }
        state.rename.draw(ui, field, "", state.rename_focused, tick);
        if ui.button(
            [x + 8., y + 64., 61., 20.],
            lang.translate("gui.select_world.button.rename"),
            true,
        ) || ui.input.enter
        {
            out.push(Action::RenameWorld(dir, state.rename.value.clone()));
            self.pop();
        } else if ui.button(
            [x + 71., y + 64., 61., 20.],
            lang.translate("gui.select_world.button.cancel"),
            true,
        ) {
            self.pop();
        }
    }

    /// `ScreenSelectWorld`: native saves plus PrismLauncher BTA worlds to import.
    pub(super) fn world_list(
        &mut self,
        ui: &mut Ui<'_>,
        lang: &bta_assets::Lang,
        out: &mut Vec<Action>,
    ) {
        self.worlds
            .move_selection(ui.input.key_up, ui.input.key_down);
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        let top = 32.0;
        let bottom = (lh - 64.0).max(top + 36.0);
        ui.dirt([0.0, top, lw, bottom - top], [32, 32, 32, 255]);
        enum Row {
            Native(usize),
            Header(&'static str),
            Prism(usize),
            Note(&'static str),
        }
        let mut rows: Vec<Row> = (0..self.worlds.native.len()).map(Row::Native).collect();
        if self.worlds.native.is_empty() {
            rows.push(Row::Note("No worlds yet - create one below."));
        }
        rows.push(Row::Header("Prism / MultiMC worlds"));
        if self.worlds.prism.is_empty() {
            rows.push(Row::Note("No Prism or MultiMC worlds found."));
        }
        rows.extend((0..self.worlds.prism.len()).map(Row::Prism));
        let row_h = |r: &Row| match r {
            Row::Native(_) | Row::Prism(_) => 36.0,
            Row::Header(_) | Row::Note(_) => 16.0,
        };
        let content: f32 = rows.iter().map(row_h).sum::<f32>() + 4.0;
        let view = bottom - top;
        if ui.hovered([0.0, top, lw, view]) {
            self.worlds.scroll -= ui.input.scroll * 18.0;
        }
        self.worlds.scroll = self.worlds.scroll.clamp(0.0, (content - view).max(0.0));
        let x = cx - 110.0;
        let mut y = top + 4.0 - self.worlds.scroll.round();
        let mut open: Option<PathBuf> = None;
        let mouse_in_list = ui.hovered([0.0, top, lw, view]);
        for row in &rows {
            let h = row_h(row);
            let visible = y + h > top && y < bottom;
            match *row {
                Row::Native(i) if visible => {
                    let wsum = &self.worlds.native[i];
                    let r = [x - 2.0, y - 2.0, 224.0, 36.0];
                    if self.worlds.selected == Some(i) {
                        ui.fill(r, DARK_GRAY);
                        ui.fill(
                            [r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0],
                            [0, 0, 0, 255],
                        );
                    }
                    let name = ui.ellipsize(&wsum.name, 216.0);
                    // `ScreenSelectWorld` draws corrupted saves in red.
                    ui.text(
                        x + 2.0,
                        y + 1.0,
                        &name,
                        if wsum.corrupted { RED } else { WHITE },
                    );
                    let sub =
                        ui.ellipsize(&format!("{} (seed {})", wsum.dir_name, wsum.seed), 216.0);
                    ui.text(x + 2.0, y + 12.0, &sub, DARK_GRAY);
                    ui.text(
                        x + 2.0,
                        y + 22.0,
                        short_world_type(&wsum.world_type),
                        DARK_GRAY,
                    );
                    if mouse_in_list && ui.clicked(r) {
                        let double = self.worlds.selected == Some(i)
                            && self
                                .worlds
                                .last_click
                                .is_some_and(|(j, t)| j == i && t.elapsed() < WORLD_DOUBLE_CLICK);
                        if double && !wsum.corrupted {
                            open = Some(wsum.path.clone());
                        }
                        self.worlds.selected = Some(i);
                        self.worlds.selected_prism = None;
                        self.worlds.last_click = Some((i, Instant::now()));
                    }
                }
                Row::Prism(i) if visible => {
                    let p = &self.worlds.prism[i];
                    let r = [x - 2.0, y - 2.0, 224.0, 36.0];
                    if self.worlds.selected_prism == Some(i) {
                        ui.fill(r, DARK_GRAY);
                        ui.fill(
                            [r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0],
                            [0, 0, 0, 255],
                        );
                    }
                    let name = p
                        .summary
                        .as_ref()
                        .map_or(p.dir_name.as_str(), |s| s.name.as_str());
                    let name = ui.ellipsize(name, 216.0);
                    ui.text(x + 2.0, y + 1.0, &name, WHITE);
                    let sub = ui.ellipsize(&p.reference(), 216.0);
                    ui.text(x + 2.0, y + 12.0, &sub, DARK_GRAY);
                    let third = match &p.summary {
                        Some(sm) => {
                            format!("{} - seed {}", short_world_type(&sm.world_type), sm.seed)
                        }
                        None => "unreadable level.dat".into(),
                    };
                    let third = ui.ellipsize(&third, 216.0);
                    ui.text(x + 2.0, y + 22.0, &third, DARK_GRAY);
                    if mouse_in_list && ui.clicked(r) {
                        self.worlds.selected_prism = Some(i);
                        self.worlds.selected = None;
                    }
                }
                Row::Header(t) if visible => ui.text(x + 2.0, y + 4.0, t, YELLOW),
                Row::Note(t) if visible => ui.text(x + 2.0, y + 4.0, t, GRAY),
                _ => {}
            }
            y += h;
        }
        // Scrollbar.
        if content > view {
            let sx = cx + 124.0;
            ui.fill([sx, top, 6.0, view], [0, 0, 0, 255]);
            let th = (view * view / content).clamp(32.0, view - 8.0).min(view);
            let ty = top + (self.worlds.scroll / (content - view)) * (view - th);
            ui.fill([sx, ty, 6.0, th], DARK_GRAY);
            ui.fill([sx, ty, 5.0, th - 1.0], [192, 192, 192, 255]);
        }
        // Cover rows that scrolled past the list edges, then shade the edges.
        ui.dirt([0.0, 0.0, lw, top], [64, 64, 64, 255]);
        ui.dirt([0.0, bottom, lw, lh - bottom], [64, 64, 64, 255]);
        ui.gradient([0.0, top, lw, 4.0], [0, 0, 0, 255], [0, 0, 0, 0]);
        ui.gradient([0.0, bottom - 4.0, lw, 4.0], [0, 0, 0, 0], [0, 0, 0, 255]);
        ui.centered(
            cx,
            16.0,
            lang.translate("gui.select_world.label.title"),
            WHITE,
        );

        let sel = self
            .worlds
            .selected
            .and_then(|i| self.worlds.native.get(i))
            .map(|w| (w.path.clone(), w.dir_name.clone(), w.corrupted));
        let prism_ok = self
            .worlds
            .selected_prism
            .and_then(|i| self.worlds.prism.get(i))
            .is_some_and(|p| p.summary.is_some());
        let (r1, r2) = (lh - 52.0, lh - 28.0);
        if ui.button(
            [cx - 154.0, r1, 150.0, 20.0],
            lang.translate("gui.select_world.button.play_selected_world"),
            sel.as_ref().is_some_and(|s| !s.2),
        ) && let Some((path, _, false)) = &sel
        {
            open = Some(path.clone());
        }
        if ui.button(
            [cx + 4.0, r1, 150.0, 20.0],
            lang.translate("gui.select_world.button.create_new_world"),
            true,
        ) {
            self.form = CreateForm::default();
            self.push(Screen::Create);
        }
        if self.worlds.selected_prism.is_some() {
            if ui.button([cx - 154., r2, 150., 20.], "Import World", prism_ok)
                && let Some(i) = self.worlds.selected_prism
            {
                out.push(Action::ImportPrism(i));
            }
        } else {
            let folder = [cx - 154., r2, 20., 20.];
            let hot = ui.hovered(folder);
            ui.sheet(
                if hot {
                    "world_folder_hover"
                } else {
                    "world_folder"
                },
                [0., 0., 20., 20.],
                folder[0],
                folder[1],
            );
            if hot && ui.input.pressed && !ui.consumed {
                ui.consumed = true;
                ui.clicks += 1;
                let path = sel
                    .as_ref()
                    .map_or_else(crate::config::WorldManager::default_root, |s| s.0.clone());
                out.push(Action::OpenFolder(path));
            }
            if ui.button(
                [cx - 126., r2, 57., 20.],
                lang.translate("gui.select_world.button.rename"),
                sel.as_ref().is_some_and(|s| !s.2),
            ) && let Some(i) = self.worlds.selected
            {
                let world = &self.worlds.native[i];
                let dir = world.dir_name.clone();
                self.worlds.rename = Default::default();
                self.worlds.rename.set(world.name.clone());
                self.worlds.rename_focused = false;
                self.push(Screen::RenameWorld(dir));
            }
        }
        let delete_button = self.worlds.selected_prism.is_none()
            && ui.button(
                [cx - 61., r2, 57., 20.],
                lang.translate("gui.select_world.button.delete"),
                sel.is_some(),
            );
        let delete_key = ui.input.key.as_deref() == Some("Delete");
        if (delete_button || delete_key)
            && let Some((_, dir, _)) = sel
        {
            if delete_key && ui.input.shift {
                out.push(Action::DeleteWorld(dir));
                self.worlds.selected = None;
                self.worlds.last_click = None;
            } else {
                self.push(Screen::ConfirmDelete(dir));
            }
            return;
        }
        if ui.button(
            [cx + 4., r2, 150., 20.],
            lang.translate("gui.select_world.button.cancel"),
            true,
        ) {
            self.pop();
        }
        if let Some(p) = open {
            out.push(Action::OpenWorld(p));
        }
    }

    /// `ScreenYesNo` for world deletion.
    pub(super) fn confirm_delete(&mut self, ui: &mut Ui<'_>, dir: &str, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        let name = self
            .worlds
            .native
            .iter()
            .find(|w| w.dir_name == dir)
            .map_or(dir, |w| w.name.as_str())
            .to_string();
        ui.centered(
            cx,
            70.0,
            "Are you sure you want to delete this world?",
            WHITE,
        );
        let line = ui.ellipsize(
            &format!("'{name}' will be lost forever! (A long time!)"),
            lw - 8.0,
        );
        ui.centered(cx, 90.0, &line, WHITE);
        let y = (lh / 6.0).floor() + 96.0;
        if ui.button([cx - 155.0, y, 150.0, 20.0], "Delete", true) {
            out.push(Action::DeleteWorld(dir.to_string()));
            self.pop();
            self.worlds.selected = None;
        }
        if ui.button([cx + 5.0, y, 150.0, 20.0], "Cancel", true) {
            self.pop();
        }
    }

    /// `ScreenCreateWorld`: name and seed fields with random buttons, gamemode and
    /// cheats toggles, World Settings, Create New World and Cancel (layout measured
    /// on the live Java capture `create_world`).
    pub(super) fn create(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let lw = ui.lw;
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        let tr = &ctx.assets.lang;
        ui.centered(
            cx,
            20.0,
            tr.translate("gui.create_world.label.title"),
            WHITE,
        );
        let x = cx - 100.0;
        let tick = self.gui_tick();
        let fields = [[x, 60.0, 176.0, 20.0], [x, 100.0, 176.0, 20.0]];
        if ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed {
            let field = fields.iter().position(|&rect| ui.hovered(rect));
            self.form.set_focus(field, tick);
            if let Some(index) = field {
                ui.consumed = true;
                if ui.input.right_pressed {
                    self.form.fields[index].set(String::new());
                }
            }
        }
        let mut submit = ui.input.enter;
        for edit in &ui.input.text_edits {
            match edit {
                TextEdit::Complete { .. } => self.form.advance_focus(tick),
                TextEdit::Submit => {
                    submit = true;
                    break;
                }
                _ => {
                    if let Some(index) = self.form.focus {
                        self.form.fields[index].edit(
                            edit,
                            WORLD_FIELD_LIMITS[index],
                            &mut self.chat,
                        );
                    }
                }
            }
        }
        if ui.input.tab {
            self.form.advance_focus(tick);
        }
        if let Some(index) = self.form.focus {
            let field = &mut self.form.fields[index];
            field.insert(&ui.input.text, WORLD_FIELD_LIMITS[index]);
            if ui.input.backspace {
                field.erase(false, false);
            }
        }
        let mut seed_hint = *self
            .form
            .seed_hint
            .get_or_insert_with(crate::cli::random_seed);
        let hints = [
            if self.form.world_type == WorldChoice::Gallery {
                "BTA Debug Gallery".to_owned()
            } else {
                tr.translate("gui.create_world.label.new_world").to_owned()
            },
            seed_hint.to_string(),
        ];
        for (i, (label, rect)) in [
            tr.translate("gui.create_world.label.world_name"),
            tr.translate("gui.create_world.label.seed"),
        ]
        .into_iter()
        .zip(fields)
        .enumerate()
        {
            let y = rect[1];
            ui.text(x, y - 13.0, label, GRAY);
            self.form.fields[i].draw(ui, rect, &hints[i], self.form.focus == Some(i), tick);
            // `button_random`: a fresh name or seed.
            let rb = [x + 180.0, y, 20.0, 20.0];
            if icon_button(ui, ctx, rb, "gui/sprites/misc/button_random") {
                if i == 0 {
                    if let Some(name) =
                        super::world_names::generate(ctx.assets, &ctx.config.language)
                    {
                        self.form.fields[i].set(name);
                    }
                } else {
                    seed_hint = crate::cli::random_seed();
                    self.form.reroll_seed(seed_hint);
                }
            }
        }
        const MODES: [&str; 4] = [
            "gamemode.survival.name",
            "gamemode.creative.name",
            "gamemode.hardcore.name",
            "gamemode.adventure.name",
        ];
        let mode = MODES[usize::from(self.form.mode.min(3))];
        if ui.button(
            [x, 124.0, 98.0, 20.0],
            &tr.translate("gui.create_world.button.gamemode")
                .replace("%s", tr.translate(mode)),
            true,
        ) {
            // ScreenCreateWorld.buttonClicked: the next mode, with cheats reset
            // to whether it is Creative (WORLD-08).
            self.form.mode = (self.form.mode + 1) % 4;
            self.form.cheats = self.form.gamemode() == Gamemode::Creative;
        }
        let cheats = tr.translate(if self.form.cheats {
            "gui.create_world.button.cheats.on"
        } else {
            "gui.create_world.button.cheats.off"
        });
        if ui.button(
            [x + 102.0, 124.0, 98.0, 20.0],
            &tr.translate("gui.create_world.button.cheats")
                .replace("%s", cheats),
            true,
        ) {
            self.form.cheats = !self.form.cheats;
        }
        if ui.button(
            [x, 148.0, 200.0, 20.0],
            tr.translate("gui.create_world.button.world_settings"),
            true,
        ) {
            self.push(Screen::WorldSettings);
        }
        if ui.button(
            [x, (ui.lh / 4.).floor() + 116., 200.0, 20.0],
            ctx.assets
                .lang
                .translate("gui.create_world.button.create_new_world"),
            true,
        ) || submit
        {
            let seed = parse_seed(&self.form.fields[1].value).unwrap_or(seed_hint);
            out.push(self.form.create_action(seed));
            self.form.seed_hint = None;
        }
        if ui.button(
            [x, (ui.lh / 4.).floor() + 140., 200., 20.],
            ctx.assets.lang.translate("gui.create_world.button.cancel"),
            true,
        ) {
            self.pop();
        }
    }

    /// Asset/cache information with the BTA 8.0.1 (re-)prepare action.
    pub(super) fn asset_packs(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        out: &mut Vec<Action>,
    ) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.dirt_background();
        ui.centered(cx, 16.0, "Asset Packs", WHITE);
        let a = ctx.assets;
        let g = &a.gui_sprites;
        let sprite_total = bta_assets::gui_sprites::SPRITE_PATHS.len();
        let ready = ctx.info.cache.is_some();
        let lines: Vec<(String, Rgba)> = vec![
            ("Better than Adventure! 8.0.1 (default)".into(), WHITE),
            (
                match &ctx.info.cache {
                    Some(p) => format!("Cache: {}", p.display()),
                    None => "Cache: not prepared".into(),
                },
                if ready { GRAY } else { RED },
            ),
            (
                format!(
                    "GUI sprites: {} of {} loaded",
                    sprite_total.saturating_sub(g.missing.len()),
                    sprite_total
                ),
                GRAY,
            ),
            (
                format!("Title backgrounds: {}", g.title_backgrounds.len()),
                GRAY,
            ),
            (format!("Font pages: {}", g.font_pages.len()), GRAY),
            (format!("Item render hints: {}", a.item_hints.len()), GRAY),
            (format!("Block textures: {} layers", a.atlas.layers), GRAY),
            (
                format!("Entity models: {}", a.entity_geo.models.len()),
                GRAY,
            ),
        ];
        let top = 32.0;
        let bottom = (lh - 64.0).max(top + 20.0);
        ui.dirt([0.0, top, lw, bottom - top], [32, 32, 32, 255]);
        ui.gradient([0.0, top, lw, 4.0], [0, 0, 0, 255], [0, 0, 0, 0]);
        ui.gradient([0.0, bottom - 4.0, lw, 4.0], [0, 0, 0, 0], [0, 0, 0, 255]);
        for (i, (l, c)) in lines.iter().enumerate() {
            let y = top + 8.0 + i as f32 * 12.0;
            if y + 8.0 > bottom {
                break;
            }
            let l = ui.ellipsize(l, lw - 16.0);
            ui.centered(cx, y, &l, *c);
        }
        let label = if ctx.preparing {
            "Preparing BTA 8.0.1..."
        } else if ready {
            "Re-prepare BTA 8.0.1 Cache"
        } else {
            "Prepare BTA 8.0.1"
        };
        if ui.button([cx - 100.0, lh - 52.0, 200.0, 20.0], label, !ctx.preparing) {
            out.push(Action::Prepare);
        }
        if ui.button([cx - 100.0, lh - 28.0, 200.0, 20.0], "Done", true) {
            self.pop();
        }
    }

    /// Pulsing splash on a -20 degree baseline (`ScreenMainMenu.drawScreen`).
    fn draw_splash(&self, ui: &mut Ui<'_>, cx: f32, y: f32, splash: &str) {
        let ms = self.epoch.elapsed().as_millis() % 1000;
        let pulse = 1.8 - ((ms as f32 / 1000.0 * std::f32::consts::TAU).sin() * 0.1).abs();
        let sc = pulse * 100.0 / (ui.width(splash) + 32.0);
        let (sin, cos) = (-20f32).to_radians().sin_cos();
        let total = ui.width(splash);
        let s = ui.s;
        let mut prefix = String::new();
        for ch in splash.chars() {
            let lx = -total / 2.0 + ui.width(&prefix);
            let ly = -8.0;
            let x = cx + (lx * cos - ly * sin) * sc;
            let yy = y + (lx * sin + ly * cos) * sc;
            ui.list
                .text_shadow([x * s, yy * s], &ch.to_string(), s * sc, SPLASH);
            prefix.push(ch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::UiInput;
    use bta_render::UiDrawList;

    /// WORLD-28: Extended is the default. The gallery follows Java’s Debug preset.
    #[test]
    fn title_create_world_defaults_and_settings() {
        let root = bta_assets::paths::version_root();
        if let Some(assets) = crate::launcher::load_assets_if_prepared(&root).unwrap() {
            let mut ctx = GuiContext {
                config: &mut crate::config::GameConfig {
                    gui_scale: 1,
                    ..Default::default()
                },
                sim: None,
                third_person: false,
                assets: &assets,
                subtitles: &[],
                controllers: &[],
                icon: &|_, _| 0,
                measure: &|s| s.len() as f32 * 6.,
                info: &crate::gui::SystemInfo {
                    cache: Some(root),
                    ..Default::default()
                },
                debug: None,
                preparing: false,
            };
            for (screen, mouse, url) in [
                (
                    Screen::Title,
                    [6., 293.],
                    "https://github.com/Kxnar/bta-rust",
                ),
                (Screen::Title, [86., 217.], NEW_ISSUE),
                (Screen::Pause, [86., 189.], NEW_ISSUE),
            ] {
                let mut gui = GuiState::default();
                gui.push(screen);
                let input = UiInput {
                    mouse,
                    pressed: true,
                    down: true,
                    ..Default::default()
                };
                let actions = gui.draw(&mut UiDrawList::new(), 400., 300., &input, &mut ctx);
                assert!(
                    actions
                        .iter()
                        .any(|a| matches!(a, Action::OpenUrl(u) if u == url))
                );
            }
        }
        {
            use bta_core::nbt::NbtTag;
            let mut form = CreateForm {
                cheats: true,
                ..Default::default()
            };
            assert!(form.creation_settings().overworld_settings.is_empty());
            form.settings.open();
            form.settings.allow_hostile = false;
            form.settings
                .mob_overrides
                .insert("minecraft:pig".into(), false);
            form.settings
                .mob_overrides
                .insert("minecraft:cow".into(), true);
            form.settings
                .rules
                .insert("fireSpread".into(), NbtTag::String("foliage".into()));
            form.settings
                .rules
                .insert("keepInventory".into(), NbtTag::Byte(1));
            let settings = form.creation_settings();
            assert_eq!(settings.game_rules.len(), 18);
            assert_eq!(settings.spawn_config["hostile"], NbtTag::Byte(0));
            assert_eq!(settings.spawn_config["passive"], NbtTag::Byte(1));
            assert_eq!(
                settings.spawn_config["overrides"].get_byte("minecraft:pig"),
                Some(0)
            );
            assert_eq!(
                settings.spawn_config["overrides"].get_byte("minecraft:cow"),
                Some(1)
            );
            let tmp = crate::scenario::TempDir::new("world-rules").unwrap();
            let manager = crate::config::WorldManager::new(tmp.path().join("saves"));
            let summary = manager
                .create_from_menu(
                    "Settings",
                    "New World",
                    1,
                    WorldType::Flat,
                    settings.clone(),
                )
                .unwrap();
            for (dim, expected) in [
                (0, &settings.overworld_settings),
                (1, &settings.nether_settings),
            ] {
                let data =
                    bta_core::level::DimensionData::from_world_dir(&summary.path, dim).unwrap();
                assert_eq!(&data.dimension_settings, expected);
                assert_eq!(
                    expected["minecraft:world_settings/starting_biome/enabled"],
                    NbtTag::Byte(0)
                );
            }
            let level = bta_world::WorldStorage::open(summary.path).unwrap().level;
            assert!(level.cheats_enabled);
            assert_eq!(level.game_rules, settings.game_rules);
            assert_eq!(level.spawn_config, settings.spawn_config);
        }
        {
            assert_eq!(
                CreateForm::default().world_type.generator(),
                WorldType::OverworldExtended
            );
            assert_eq!(
                crate::gui::world_settings::TYPES[..2],
                [WorldType::OverworldExtended, WorldType::OverworldDefault]
                    .map(WorldChoice::Standard)
            );
            let mut form = CreateForm::default();
            let types = crate::gui::world_settings::TYPES;
            form.world_type = types[types.len() - 1];
            form.fields[0].set("Exhibits".into());
            assert!(
                matches!(form.create_action(42), Action::CreateDebugGallery { name, seed: 42, .. } if name == "Exhibits")
            );
            form.world_type = types[types.len() - 2];
            assert!(matches!(
                form.create_action(42),
                Action::CreateWorld {
                    world_type: WorldType::Debug,
                    ..
                }
            ));
        }
        {
            assert_eq!(parse_seed("12345"), Some(12345));
            assert_eq!(parse_seed("-7"), Some(-7));
            assert_eq!(parse_seed(""), None);
            assert_eq!(parse_seed("0"), None);
            assert_eq!(parse_seed("-٠"), None);
            assert_eq!(parse_seed("+１２"), Some(12));
            assert_eq!(parse_seed("  "), Some(1024));
            assert_eq!(parse_seed(" 1 "), Some(32_303));
            // Java "hello".hashCode() == 99162322
            assert_eq!(parse_seed("hello"), Some(99_162_322));
            assert_eq!(
                short_world_type("minecraft:overworld.default"),
                "overworld.default"
            );
        }
        {
            let mut form = CreateForm {
                seed_hint: Some(77),
                ..CreateForm::default()
            };
            form.fields[1].set("manual seed".to_owned());
            form.reroll_seed(0);
            assert!(form.fields[1].value.is_empty());
            assert_eq!(form.seed_hint, Some(0));
        }
    }

    #[test]
    fn world_list_keyboard_selection_and_delete_use_the_selected_native_world() {
        fn frame(gui: &mut GuiState, input: UiInput) -> Vec<Action> {
            let mut list = UiDrawList::default();
            let mut drag = None;
            let mut ui = Ui::with_scale(&mut list, 400.0, 300.0, 1, &input, &mut drag, &|_| 32.0);
            let mut actions = Vec::new();
            gui.world_list(&mut ui, &Default::default(), &mut actions);
            actions
        }

        let mut gui = GuiState::default();
        gui.push(Screen::Worlds);
        gui.worlds.native = ["first", "second"]
            .map(|name| WorldSummary {
                corrupted: false,
                dir_name: name.to_owned(),
                path: PathBuf::from(name),
                name: name.to_owned(),
                seed: 0,
                last_played: 0,
                world_type: "minecraft:overworld.default".to_owned(),
            })
            .into();
        for selected in [0, 1, 1] {
            frame(
                &mut gui,
                UiInput {
                    key_down: true,
                    ..UiInput::default()
                },
            );
            assert_eq!(gui.worlds.selected, Some(selected));
        }
        frame(
            &mut gui,
            UiInput {
                key_up: true,
                ..UiInput::default()
            },
        );
        assert_eq!(gui.worlds.selected, Some(0));

        let mut input = UiInput {
            key: Some("Delete".to_owned()),
            ..UiInput::default()
        };
        assert!(frame(&mut gui, input.clone()).is_empty());
        assert_eq!(gui.top(), Some(&Screen::ConfirmDelete("first".to_owned())));
        gui.pop();
        input.shift = true;
        assert!(matches!(
            frame(&mut gui, input).as_slice(),
            [Action::DeleteWorld(dir)] if dir == "first"
        ));
        assert_eq!(gui.worlds.selected, None);
    }
}
