//! ScreenWorldSettings, ScreenPaged and WorldTypeButtonComponent (8.0.1).
use super::{
    BUTTON_HOVER, BUTTON_TEXT, GRAY, GuiContext, GuiState, Ui, WHITE, centered_left,
    draw_item_icon,
    options::layout::{OptionsLayout, ROW, TOP},
    sheets,
    title::{world_type_description, world_type_name},
    world_text::WorldText,
};
use bta_core::nbt::{Compound, NbtTag as Tag};
use bta_render::UiSprite;
use bta_world::{ItemStack, WorldType};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(crate) struct Settings {
    pub(super) rules: Compound,
    pub(super) allow_hostile: bool,
    pub(super) allow_passive: bool,
    pub(super) mob_overrides: BTreeMap<String, bool>,
    pub(super) scroll: f32,
    pub(super) scroll_drag: Option<(f32, f32)>,
    page: usize,
    collapsed: [bool; 2],
    opened: bool,
    enabled: [bool; 2],
    biome: [Option<&'static str>; 2],
    popup: Option<Chooser>,
}

#[derive(Clone, Debug, Default)]
struct Chooser {
    dimension: Option<usize>,
    selected: usize,
    search: WorldText,
    focused: bool,
    scroll: f32,
    drag: Option<(f32, f32)>,
}

// Registries.GAME_RULES iterates in key order. Integer rules are persisted,
// but ScreenWorldSettings only creates controls for Boolean and Enum rules.
const RULES: [(&str, &str, Option<bool>); 15] = [
    ("allowSleeping", "allow_sleeping", Some(true)),
    ("allowSprinting", "allow_sprinting", Some(false)),
    ("doDaylightCycle", "do_day_night_cycle", Some(true)),
    ("doExplosionGriefing", "do_explosion_griefing", Some(true)),
    ("doFireBurn", "do_fire_burn", Some(true)),
    ("doInstantHealing", "do_instant_healing", Some(false)),
    ("doLightningBurn", "do_lightning_burn", Some(true)),
    ("doMobGriefing", "do_mob_griefing", Some(true)),
    ("doNightmares", "do_nightmares", Some(true)),
    ("doSeasonalGrowth", "do_seasonal_growth", Some(true)),
    ("doWeatherCycle", "do_weather_cycle", Some(true)),
    ("dwarfMode", "dwarf_mode", Some(false)),
    ("fireSpread", "fire_spread", None),
    ("keepInventory", "keep_inventory", Some(false)),
    ("treecapitator", "treecapitator", Some(false)),
];
const FIRE: [&str; 3] = ["all", "foliage", "none"];

impl Default for Settings {
    fn default() -> Self {
        let mut rules = Compound::new();
        for (key, _, default) in RULES {
            rules.insert(
                key.into(),
                match default {
                    Some(on) => Tag::Byte(i8::from(on)),
                    None => Tag::String(FIRE[0].into()),
                },
            );
        }
        for (key, n) in [
            ("randomTickSpeed", 4),
            ("itemDespawnDelay", 600),
            ("playerItemDespawnDelay", 720),
        ] {
            rules.insert(key.into(), Tag::Int(n));
        }
        Self {
            rules,
            allow_hostile: true,
            allow_passive: true,
            mob_overrides: BTreeMap::new(),
            scroll: 0.,
            scroll_drag: None,
            page: 0,
            collapsed: [false; 2],
            opened: false,
            enabled: [false; 2],
            biome: [None; 2],
            popup: None,
        }
    }
}

#[cfg(test)]
impl GuiState {
    pub(crate) fn gallery_settings_page(&mut self, index: usize) {
        self.form.settings.open();
        self.form.settings.page = index;
    }
}

impl Settings {
    pub(super) fn open(&mut self) {
        self.opened = true;
        self.page = 0;
        self.scroll = 0.;
        self.scroll_drag = None;
        self.popup = None;
    }
    // SettingNodesValues only serializes nodes whose value has been read.
    // Closing a branch hides its children but does not delete their values.
    pub(super) fn dimension_settings(&self, kind: WorldType, nether: bool) -> Compound {
        let mut tag = Compound::new();
        if self.opened {
            let i = usize::from(nether);
            tag.insert(
                "minecraft:world_settings/starting_biome/enabled".into(),
                Tag::Byte(i8::from(self.enabled[i])),
            );
            if let Some(value) = self.biome_value(kind, i) {
                tag.insert(
                    "minecraft:world_settings/starting_biome/value".into(),
                    Tag::String(value.into()),
                );
            }
        }
        tag
    }
    fn biome_value(&self, kind: WorldType, i: usize) -> Option<&'static str> {
        if !self.enabled[i] {
            return self.biome[i];
        }
        let values = biomes(kind, i);
        Some(
            self.biome[i]
                .filter(|v| values.contains(v))
                .unwrap_or(values[0]),
        )
    }
    fn validate(&mut self, kind: WorldType) {
        for i in 0..2 {
            self.biome[i] = self.biome_value(kind, i);
        }
    }
    pub(super) fn typing(&self) -> bool {
        self.popup.as_ref().is_some_and(|p| p.focused)
    }
    pub(super) fn close_popup(&mut self) -> bool {
        self.popup.take().is_some()
    }
}

const PAGES: [(&str, u16); 3] = [
    ("gui.world_settings.page.world_settings.title", 16538),
    ("gui.world_settings.page.game_rules.title", 16467),
    ("gui.world_settings.page.mob_spawning.title", 16472),
];
const IDLE: [u8; 4] = [127, 127, 127, 255];

fn pressed(ui: &Ui<'_>) -> bool {
    !ui.consumed && (ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed)
}

impl GuiState {
    pub(super) fn world_settings(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        let layout = OptionsLayout::new(ui.lw);
        let bottom = ui.lh - 28.;
        let cx = (ui.lw / 2.).floor();
        let lang = &ctx.assets.lang;
        let mouse = ui.mouse;
        let modal = self.form.settings.popup.is_some();
        if modal {
            ui.mouse = [-1., -1.];
        }
        ui.options_frame(false, Some(layout.sidebar));
        ui.centered(
            cx,
            5.,
            lang.translate("gui.world_settings.label.title"),
            WHITE,
        );
        let settings = &mut self.form.settings;
        let first = TOP + ((bottom - TOP - 60.) / 2.).floor().max(0.);
        for (i, (title, id)) in PAGES.into_iter().enumerate() {
            let y = first + i as f32 * 20.;
            let hovered = ui.hovered([layout.page_x, y, layout.page_w, 20.]);
            if pressed(ui)
                && (0. ..=layout.sidebar).contains(&ui.mouse[0])
                && (y..=y + 20.).contains(&ui.mouse[1])
            {
                settings.page = i;
                settings.scroll = 0.;
                settings.scroll_drag = None;
                ui.consumed = true;
                ui.clicks += 1;
            }
            let color = if hovered {
                BUTTON_HOVER
            } else if settings.page == i {
                WHITE
            } else {
                IDLE
            };
            draw_item_icon(ui, ctx, ItemStack::new(id, 1), layout.page_x, y + 1., 16.);
            ui.text(layout.page_x + 19., y + 6., lang.translate(title), color);
        }
        match settings.page {
            0 => dimensions(
                ui,
                ctx,
                settings,
                &mut self.form.world_type,
                &layout,
                bottom,
            ),
            1 => game_rules(ui, ctx, settings, &layout, bottom),
            _ => super::mob_settings::draw(ui, ctx, &mut self.form.settings, &layout, bottom),
        }
        if ui.button(
            [cx - 100., ui.lh - 24., 200., 20.],
            lang.translate("gui.world_settings.button.done"),
            true,
        ) {
            self.pop();
        }
        ui.mouse = mouse;
        if modal {
            self.world_type_popup(ui, ctx);
        }
    }
}

enum Hit {
    None,
    Reset,
    Change,
}
enum Control<'a> {
    Button(&'a str),
    Switch(bool),
    BiomeSwitch(bool),
}

// All ButtonElement rows here are 20px high and narrower than the 200px
// texture. Clip the middle tile and preserve the right border even on a
// partially scrolled row, including the disabled current choice.
fn button_surface(
    ui: &mut Ui<'_>,
    [x, y, w, h]: [f32; 4],
    clip: [f32; 2],
    enabled: bool,
    hover: bool,
) {
    let (sprite, right) = match (enabled, hover) {
        (false, _) => (UiSprite::ButtonDisabled, 1.),
        (true, true) => (UiSprite::ButtonHighlighted, 2.),
        (true, false) => (UiSprite::Button, 2.),
    };
    let top = y.max(clip[0]);
    let bottom = (y + h).min(clip[1]);
    for (dx, u, width) in [(0., 0., w - right), (w - right, 200. - right, right)] {
        ui.sprite_uv(
            sprite,
            [x + dx, top, width, bottom - top],
            [
                u / 200.,
                (top - y) / h,
                (u + width) / 200.,
                (bottom - y) / h,
            ],
            WHITE,
        );
    }
}

fn control(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    layout: &OptionsLayout,
    y: f32,
    label: &str,
    changed: bool,
    control: Control<'_>,
) -> Hit {
    let clip = [TOP, ui.lh - 28.];
    if y + 20. <= TOP || y >= clip[1] {
        return Hit::None;
    }
    let x = layout.control_x;
    let [mx, my] = ui.mouse;
    let over = (TOP..=clip[1]).contains(&my) && (y..=y + 20.).contains(&my);
    let hover = over && (x..=x + 100.).contains(&mx);
    let label_hover = over && (layout.row_x..=x + 100.).contains(&mx);
    let text_clip = clip.map(|v| v * ui.s);
    ui.list.text_shadow_clipped(
        [layout.row_x * ui.s, (y + 6.) * ui.s],
        label,
        ui.s,
        if label_hover { BUTTON_HOVER } else { WHITE },
        text_clip,
    );
    let start = layout.row_x + ui.width(label) + 8.;
    let end = if changed { layout.reset_x } else { x } - 8.;
    if end > start {
        ui.fill_clipped([start, y + 10., end - start, 1.], [127, 127, 127, 95], clip);
    }
    let reset = changed && over && (layout.reset_x..x).contains(&mx);
    if changed {
        let sprite = if reset {
            "gui/sprites/misc/icon_reset_highlighted.png"
        } else {
            "gui/sprites/misc/icon_reset.png"
        };
        if let Some(icon) = sheets::pixel_sprite(ctx.assets, sprite) {
            for &(rx, ry, len, color) in &icon.runs {
                ui.fill_clipped(
                    [
                        layout.reset_x + f32::from(rx),
                        y + f32::from(ry),
                        f32::from(len),
                        1.,
                    ],
                    color,
                    clip,
                );
            }
        }
    }
    let rect = [x, y, 100., 20.];
    let (center, text) = match control {
        Control::Button(text) => {
            button_surface(ui, rect, clip, true, hover);
            (x + 50., text)
        }
        Control::Switch(on) | Control::BiomeSwitch(on) => {
            ui.sheet_split("switch_bg", 200., rect, clip);
            let left = x + if on { 34. } else { 0. };
            ui.sheet_split(
                if hover { "switch_hl" } else { "switch" },
                200.,
                [left, y, 66., 20.],
                clip,
            );
            let key = if matches!(control, Control::BiomeSwitch(_)) {
                if on {
                    "world_settings.values.on"
                } else {
                    "world_settings.values.off"
                }
            } else if on {
                "gui.world_settings.page.game_rules.button.on"
            } else {
                "gui.world_settings.page.game_rules.button.off"
            };
            (left + 33., ctx.assets.lang.translate(key))
        }
    };
    let tx = centered_left(center, ui.width(text));
    ui.list.text_shadow_clipped(
        [tx * ui.s, (y + 6.) * ui.s],
        text,
        ui.s,
        if hover { BUTTON_HOVER } else { BUTTON_TEXT },
        text_clip,
    );
    if hover || reset {
        ui.cursor_icon = winit::window::CursorIcon::Pointer;
        if pressed(ui) {
            ui.consumed = true;
            ui.clicks += 1;
            return if reset { Hit::Reset } else { Hit::Change };
        }
    }
    Hit::None
}

fn game_rules(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    settings: &mut Settings,
    layout: &OptionsLayout,
    bottom: f32,
) {
    let total = RULES.len() as f32 * ROW;
    let view = bottom - TOP;
    if ui.mouse[0] > layout.row_x {
        settings.scroll -= ui.input.scroll * if ui.input.ctrl { 100. } else { 20. };
    }
    settings.scroll = settings.scroll.clamp(0., (total - view).max(0.));
    let lang = &ctx.assets.lang;
    for (i, (key, translation, default)) in RULES.into_iter().enumerate() {
        let y = TOP + 4. + ROW * i as f32 - settings.scroll.floor();
        let name = format!("gamerule.{translation}.name");
        let label = lang.translate(&name);
        match settings.rules.get_mut(key) {
            Some(Tag::Byte(value)) => {
                let on = *value != 0;
                let initial = default.unwrap();
                match control(
                    ui,
                    ctx,
                    layout,
                    y,
                    label,
                    on != initial,
                    Control::Switch(on),
                ) {
                    Hit::Change => *value = i8::from(!on),
                    Hit::Reset => *value = i8::from(initial),
                    Hit::None => {}
                }
            }
            Some(Tag::String(value)) => {
                let index = FIRE.iter().position(|v| *v == value.as_str()).unwrap_or(0);
                let text = format!("gamerule.fire_spread.value.{value}");
                match control(
                    ui,
                    ctx,
                    layout,
                    y,
                    label,
                    index != 0,
                    Control::Button(lang.translate(&text)),
                ) {
                    Hit::Change => *value = FIRE[(index + 1) % FIRE.len()].into(),
                    Hit::Reset => *value = FIRE[0].into(),
                    Hit::None => {}
                }
            }
            _ => {}
        }
    }
    scrollbar(
        ui,
        [layout.scrollbar_x, TOP, 6., view],
        total,
        &mut settings.scroll,
        &mut settings.scroll_drag,
        false,
    );
}

fn scrollbar(
    ui: &mut Ui<'_>,
    track: [f32; 4],
    total: f32,
    scroll: &mut f32,
    drag: &mut Option<(f32, f32)>,
    popup: bool,
) {
    let [x, y, _, view] = track;
    if total <= view {
        *drag = None;
        return;
    }
    let ratio = view / total;
    let h = (view * ratio).floor().max(if popup { 1. } else { 32. });
    let top = y + ((view - h) * *scroll / (total - view)).floor();
    if !popup {
        ui.fill(track, [0, 0, 0, 255]);
    }
    ui.fill([x, top, 6., h], [128, 128, 128, 255]);
    ui.fill(
        [x + if popup { 0. } else { 1. }, top, 5., h - 1.],
        [192, 192, 192, 255],
    );
    if ui.input.pressed && !ui.consumed && ui.hovered(if popup { [x, top, 6., h] } else { track }) {
        *drag = Some((ui.mouse[1], *scroll));
        ui.consumed = true;
    }
    if !ui.input.down {
        *drag = None;
    } else if let Some((start, old)) = *drag {
        *scroll = (old + (ui.mouse[1] - start) / ratio).clamp(0., total - view);
    }
}

/// The gallery is a prebuilt Debug save, not a separate Java registry entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldChoice {
    Standard(WorldType),
    Gallery,
}

impl WorldChoice {
    pub(super) fn generator(self) -> WorldType {
        match self {
            Self::Standard(kind) => kind,
            Self::Gallery => WorldType::Debug,
        }
    }

    fn name(self, assets: &bta_assets::PreparedAssets) -> String {
        match self {
            Self::Standard(kind) => world_type_name(assets, kind),
            Self::Gallery => "Debug Gallery".into(),
        }
    }
}

// WorldTypeGroups.GROUPS is independent of WorldType's numeric registry order.
pub(super) const TYPES: [WorldChoice; 19] = {
    use WorldChoice::Standard;
    use WorldType::*;
    [
        Standard(OverworldExtended),
        Standard(OverworldDefault),
        Standard(OverworldWinter),
        Standard(OverworldFloating),
        Standard(OverworldAmplified),
        Standard(OverworldIslands),
        Standard(OverworldInland),
        Standard(Flat),
        Standard(OverworldHell),
        Standard(OverworldWoods),
        Standard(OverworldParadise),
        Standard(OverworldBeta173),
        Standard(OverworldClassic),
        Standard(OverworldIndev),
        Standard(OverworldRetro),
        Standard(OverworldSkyblock),
        Standard(Empty),
        Standard(Debug),
        WorldChoice::Gallery,
    ]
};

impl Chooser {
    fn new(dimension: Option<usize>, selected: usize, count: usize) -> Self {
        let total = count as f32 * 20.;
        let initial = if total > 138. {
            selected as f32 / (count - 4) as f32 * ((total + 140.) / total) - 140. / total
        } else {
            0.
        };
        Self {
            dimension,
            selected,
            scroll: initial.clamp(0., 1.) * (total - 113.).max(0.),
            ..Default::default()
        }
    }
}

impl GuiState {
    fn world_type_popup(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        let tick = self.gui_tick();
        let cx = (ui.lw / 2.).floor();
        let Some(popup) = self.form.settings.popup.as_mut() else {
            return;
        };
        let dimension = popup.dimension;
        let heading = if dimension.is_some() { 0. } else { 16. };
        let height = 156. + heading;
        let (x, top) = (cx - 75., (ui.lh / 2.).floor() - height / 2.);
        let panel = [x, top, 150., height];
        if pressed(ui) && !ui.hovered(panel) {
            self.form.settings.close_popup();
            ui.consumed = true;
            return;
        }
        let lang = &ctx.assets.lang;
        ui.fill([0., 0., ui.lw, ui.lh], [16, 16, 16, 192]);
        ui.fill([x - 1., top - 1., 152., height + 2.], GRAY);
        ui.dirt(panel, [64, 64, 64, 255]);
        if dimension.is_none() {
            ui.centered(
                cx,
                top + 8.,
                lang.translate("gui.world_settings.label.select_world_type"),
                WHITE,
            );
        }
        let search = [x + 8., top + 8. + heading, 134., 20.];
        let old = popup.search.value.clone();
        if pressed(ui) {
            let focus = ui.hovered(search);
            if focus && !popup.focused {
                popup.search.focus(tick);
            }
            popup.focused = focus;
            if focus && ui.input.right_pressed {
                popup.search.set(String::new());
            }
        }
        if popup.focused {
            for edit in &ui.input.text_edits {
                popup.search.edit(edit, 1000, &mut self.chat);
            }
            if ui.input.text_edits.is_empty() {
                popup.search.insert(&ui.input.text, 1000);
                if ui.input.backspace {
                    popup.search.erase(false, false);
                }
            }
        }
        popup.search.draw(
            ui,
            search,
            lang.translate("gui.inventory.creative.label.search"),
            popup.focused,
            tick,
        );
        let query = popup.search.value.to_lowercase();
        let mut old_count = 0;
        let previous = old.to_lowercase();
        let choices: Vec<_> = match dimension {
            Some(i) => biomes(self.form.world_type.generator(), i)
                .iter()
                .map(|key| biome_label(ctx, key).to_owned())
                .collect(),
            None => TYPES.iter().map(|t| t.name(ctx.assets)).collect(),
        };
        let filtered: Vec<_> = choices
            .into_iter()
            .enumerate()
            .filter_map(|(index, name)| {
                let lower = name.to_lowercase();
                old_count += usize::from(lower.contains(&previous));
                lower.contains(&query).then_some((index, name))
            })
            .collect();
        if filtered.len() != old_count {
            popup.scroll = 0.;
        }
        let total = filtered.len() as f32 * 20.;
        let can_scroll = total > 138.;
        let width = if can_scroll { 126. } else { 132. };
        let top = search[1] + 26.;
        let clip = [top, top + 113.];
        let inside = ui.hovered([x + 9., top, width, 113.]);
        ui.fill([x + 8., top - 1., 134., 115.], GRAY);
        ui.fill([x + 9., top, 132., 113.], [0, 0, 0, 255]);
        if can_scroll {
            if ui.hovered([x + 8., search[1], 134., 140.]) {
                popup.scroll =
                    (popup.scroll - ui.input.scroll * (total - 113.) / 12.).clamp(0., total - 113.);
            }
            scrollbar(
                ui,
                [x + 135., top, 6., 113.],
                total,
                &mut popup.scroll,
                &mut popup.drag,
                true,
            );
        }
        let mut selected = None;
        let mut tip = None;
        for (i, (index, name)) in filtered.into_iter().enumerate() {
            let row = [
                x + 9.,
                top + i as f32 * 20. - popup.scroll.floor(),
                width,
                20.,
            ];
            if row[1] + 20. <= top || row[1] >= clip[1] {
                continue;
            }
            let hover = inside && ui.hovered(row);
            let enabled = index != popup.selected;
            button_surface(ui, row, clip, enabled, hover);
            let color = if !enabled {
                GRAY
            } else if hover {
                BUTTON_HOVER
            } else {
                BUTTON_TEXT
            };
            let tx = centered_left(row[0] + width / 2., ui.width(&name));
            ui.list.text_shadow_clipped(
                [tx * ui.s, (row[1] + 6.) * ui.s],
                &name,
                ui.s,
                color,
                clip.map(|v| v * ui.s),
            );
            if hover && enabled {
                ui.cursor_icon = winit::window::CursorIcon::Pointer;
                if pressed(ui) {
                    selected = Some(index);
                    ui.consumed = true;
                    ui.clicks += 1;
                }
            }
            if hover && dimension.is_none() {
                let WorldChoice::Standard(kind) = TYPES[index] else {
                    tip = Some("Block and mob exhibits with fixed gallery rules.".to_owned());
                    continue;
                };
                let mut lines = world_type_description(ctx.assets, kind).unwrap_or_default();
                if !lines.is_empty() {
                    lines.remove(0);
                }
                lines.push(format!("§7{}", kind.key()));
                tip = Some(lines.join("\n"));
            }
        }
        if let Some(index) = selected {
            if let Some(i) = dimension {
                self.form.settings.biome[i] =
                    Some(biomes(self.form.world_type.generator(), i)[index]);
            } else {
                self.form.world_type = TYPES[index];
                self.form
                    .settings
                    .validate(self.form.world_type.generator());
            }
            self.form.settings.close_popup();
        } else if let Some(text) = tip {
            ui.item_tooltip(&text, 0., 0.);
        }
    }
}

// BiomeSettingNode.getValues uses the preset's allBiomes() array in order.
// The first entry is also the default and the fallback after a preset change.
fn biomes(kind: WorldType, dimension: usize) -> &'static [&'static str] {
    use WorldType::*;
    match (dimension, kind) {
        (1, OverworldBeta173) => &["minecraft:nether.legacy.hell"],
        (1, _) => &[
            "minecraft:nether.volcanic_islands",
            "minecraft:nether.crag",
            "minecraft:nether.sulfur_pools",
            "minecraft:nether.shelf",
            "minecraft:nether.crystal_forest",
            "minecraft:nether.crystal_plains",
            "minecraft:nether.old_world",
            "minecraft:nether.old_world.desert",
        ],
        (_, OverworldBeta173) => &[
            "minecraft:overworld.legacy.tundra",
            "minecraft:overworld.legacy.savanna",
            "minecraft:overworld.legacy.desert",
            "minecraft:overworld.legacy.swampland",
            "minecraft:overworld.legacy.taiga",
            "minecraft:overworld.legacy.shrubland",
            "minecraft:overworld.legacy.forest",
            "minecraft:overworld.legacy.seasonal_forest",
            "minecraft:overworld.legacy.rainforest",
        ],
        (_, Flat | OverworldSkyblock | Empty | Debug) => &["minecraft:overworld.plains"],
        (_, OverworldHell) => &["minecraft:overworld.hell"],
        (_, OverworldRetro | OverworldClassic | OverworldIndev) => &["minecraft:overworld.retro"],
        _ => &[
            "minecraft:overworld.glacier",
            "minecraft:overworld.tundra",
            "minecraft:overworld.taiga",
            "minecraft:overworld.boreal_forest",
            "minecraft:overworld.grasslands",
            "minecraft:overworld.meadow",
            "minecraft:overworld.birch_forest",
            "minecraft:overworld.shrubland",
            "minecraft:overworld.seasonal_forest",
            "minecraft:overworld.swampland",
            "minecraft:overworld.forest",
            "minecraft:overworld.plains",
            "minecraft:overworld.desert",
            "minecraft:overworld.outback",
            "minecraft:overworld.outback.grassy",
            "minecraft:overworld.caatinga",
            "minecraft:overworld.caatinga.plains",
            "minecraft:overworld.rainforest",
        ],
    }
}

fn biome_label<'a>(ctx: &'a GuiContext<'_>, key: &'static str) -> &'a str {
    ctx.assets
        .registry
        .biomes
        .iter()
        .find(|b| b.registry_key == key)
        .map(|b| ctx.assets.lang.translate(&b.translation_key))
        .unwrap_or(key)
}

fn dimensions(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    settings: &mut Settings,
    kind: &mut WorldChoice,
    layout: &OptionsLayout,
    bottom: f32,
) {
    let lang = &ctx.assets.lang;
    let mut total = ROW;
    for i in 0..2 {
        total += ROW;
        if !settings.collapsed[i] {
            total += 2. + ROW + if settings.enabled[i] { ROW } else { 0. };
        }
    }
    let view = bottom - TOP;
    if ui.mouse[0] > layout.row_x {
        settings.scroll -= ui.input.scroll * if ui.input.ctrl { 100. } else { 20. };
    }
    settings.scroll = settings.scroll.clamp(0., (total - view).max(0.));
    let mut y = TOP + 2. - settings.scroll.floor();
    match control(
        ui,
        ctx,
        layout,
        y + 2.,
        lang.translate("gui.world_settings.label.world_type"),
        *kind != WorldChoice::Standard(WorldType::OverworldExtended),
        Control::Button(&kind.name(ctx.assets)),
    ) {
        Hit::Reset => {
            *kind = WorldChoice::Standard(WorldType::OverworldExtended);
            settings.validate(kind.generator());
        }
        Hit::Change => {
            let index = TYPES.iter().position(|t| *t == *kind).unwrap_or(0);
            settings.popup = Some(Chooser::new(None, index, TYPES.len()));
        }
        Hit::None => {}
    }
    y += ROW;
    let clip = [TOP, bottom];
    for (i, key) in [
        "gui.world_settings.page.world_settings.category.overworld",
        "gui.world_settings.page.world_settings.category.nether",
    ]
    .into_iter()
    .enumerate()
    {
        if pressed(ui)
            && (TOP..bottom).contains(&ui.mouse[1])
            && ui.hovered([layout.row_x, y, layout.row_w, ROW])
        {
            settings.collapsed[i] = !settings.collapsed[i];
            ui.consumed = true;
        }
        for (dx, label) in [
            (0., if settings.collapsed[i] { "▷" } else { "▽" }),
            (10., lang.translate(key)),
        ] {
            ui.list.text_shadow_clipped(
                [(layout.row_x + dx) * ui.s, (y + 12.) * ui.s],
                label,
                ui.s,
                IDLE,
                clip.map(|v| v * ui.s),
            );
        }
        y += ROW;
        if settings.collapsed[i] {
            continue;
        }
        // The category indents its root 16px. NestedNodeComponent contributes
        // 2px above its children, then each visible value contributes 24px.
        y += 2.;
        let mut child = *layout;
        child.row_x += 16.;
        let on = settings.enabled[i];
        match control(
            ui,
            ctx,
            &child,
            y + 2.,
            lang.translate("world_settings.starting_biome.enabled.name"),
            on,
            Control::BiomeSwitch(on),
        ) {
            Hit::Reset | Hit::Change => {
                settings.enabled[i] = !on;
                settings.validate(kind.generator());
            }
            Hit::None => {}
        }
        y += ROW;
        if !settings.enabled[i] {
            continue;
        }
        ui.fill_clipped(
            [layout.row_x, y, layout.row_w + 16., ROW],
            [0, 0, 0, 128],
            clip,
        );
        child.row_x += 16.;
        let choices = biomes(kind.generator(), i);
        let key = settings.biome[i].unwrap_or(choices[0]);
        match control(
            ui,
            ctx,
            &child,
            y + 2.,
            lang.translate("world_settings.starting_biome.value.name"),
            key != choices[0],
            Control::Button(biome_label(ctx, key)),
        ) {
            Hit::Reset => settings.biome[i] = Some(choices[0]),
            Hit::Change => {
                let selected = choices.iter().position(|v| *v == key).unwrap_or(0);
                settings.popup = Some(Chooser::new(Some(i), selected, choices.len()));
            }
            Hit::None => {}
        }
        y += ROW;
    }
    scrollbar(
        ui,
        [layout.scrollbar_x, TOP, 6., view],
        total,
        &mut settings.scroll,
        &mut settings.scroll_drag,
        false,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_settings_follow_java_lazy_nodes_and_type_changes() {
        const ENABLED: &str = "minecraft:world_settings/starting_biome/enabled";
        const VALUE: &str = "minecraft:world_settings/starting_biome/value";
        let mut settings = Settings::default();
        let kind = WorldType::OverworldExtended;
        assert!(settings.dimension_settings(kind, false).is_empty());
        settings.open();
        let initial = settings.dimension_settings(kind, false);
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[ENABLED], Tag::Byte(0));
        settings.enabled = [true, true];
        settings.validate(kind);
        assert_eq!(
            settings.dimension_settings(kind, false)[VALUE],
            Tag::String("minecraft:overworld.glacier".into())
        );
        assert_eq!(
            settings.dimension_settings(kind, true)[VALUE],
            Tag::String("minecraft:nether.volcanic_islands".into())
        );
        settings.enabled[0] = false;
        settings.validate(WorldType::OverworldBeta173);
        assert_eq!(
            settings.dimension_settings(WorldType::OverworldBeta173, false)[VALUE],
            Tag::String("minecraft:overworld.glacier".into())
        );
        assert_eq!(settings.biome[1], Some("minecraft:nether.legacy.hell"));
        settings.enabled[0] = true;
        settings.validate(WorldType::Flat);
        assert_eq!(settings.biome[0], Some("minecraft:overworld.plains"));
        assert_eq!(settings.biome[1], Some("minecraft:nether.volcanic_islands"));
    }
}
