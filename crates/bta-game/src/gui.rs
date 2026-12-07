//! Native Vulkan 2D GUI built on [`bta_render::UiDrawList`]: launcher/title screen,
//! world selection and creation, options, pause menu, inventory/crafting overlay,
//! the in-game HUD and the F3 performance/debug overlay.
//!
//! Everything here is immediate mode and pure: screens draw into a draw list from
//! read-only game state and return [`Action`]s that the app applies afterwards.

use crate::config::{GameConfig, PrismWorldSummary, RENDER_DISTANCE_RANGE, WorldSummary};
use bta_assets::PreparedAssets;
use bta_render::{UiDrawList, UiTexture};
use bta_world::{BlockPos, ItemStack, Sim, WorldType, inventory::block_item};
use std::path::PathBuf;

pub type Rgba = [u8; 4];
pub const WHITE: Rgba = [255, 255, 255, 255];
pub const GRAY: Rgba = [160, 160, 160, 255];
pub const DARK: Rgba = [80, 80, 80, 255];
pub const YELLOW: Rgba = [255, 255, 160, 255];
pub const GREEN: Rgba = [120, 255, 120, 255];
pub const RED: Rgba = [255, 96, 96, 255];

/// Mouse and keyboard state the GUI reads for one frame.
#[derive(Clone, Debug, Default)]
pub struct UiInput {
    pub mouse: [f32; 2],
    pub pressed: bool,
    pub down: bool,
    pub released: bool,
    pub right_pressed: bool,
    pub scroll: f32,
    pub text: String,
    pub backspace: bool,
    pub enter: bool,
    pub tab: bool,
}

impl UiInput {
    /// Clear per-frame edges, keeping held state and the cursor position.
    pub fn end_frame(&mut self) {
        self.pressed = false;
        self.released = false;
        self.right_pressed = false;
        self.scroll = 0.0;
        self.text.clear();
        self.backspace = false;
        self.enter = false;
        self.tab = false;
    }
}

/// Minecraft-style GUI scale: the largest integer scale keeping a 320x240 canvas.
pub fn gui_scale(w: f32, h: f32) -> f32 {
    let mut s = 1.0;
    while s < 4.0 && w / (s + 1.0) >= 320.0 && h / (s + 1.0) >= 240.0 {
        s += 1.0;
    }
    s
}

fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] < r[0] + r[2] && p[1] < r[1] + r[3]
}

/// Immediate-mode drawing helper bound to one frame.
pub struct Ui<'a> {
    pub list: &'a mut UiDrawList,
    pub w: f32,
    pub h: f32,
    pub s: f32,
    pub input: &'a UiInput,
    drag: &'a mut Option<u32>,
    next_id: u32,
    /// Set when a widget consumed the click this frame.
    pub consumed: bool,
}

impl<'a> Ui<'a> {
    pub fn new(
        list: &'a mut UiDrawList,
        w: f32,
        h: f32,
        input: &'a UiInput,
        drag: &'a mut Option<u32>,
    ) -> Self {
        if !input.down {
            *drag = None;
        }
        Self {
            list,
            w,
            h,
            s: gui_scale(w, h),
            input,
            drag,
            next_id: 0,
            consumed: false,
        }
    }

    pub fn background(&mut self) {
        let tile = 32.0 * self.s;
        self.list.textured_rect(
            [0.0, 0.0, self.w, self.h],
            UiTexture::Background,
            [0.0, 0.0, self.w / tile, self.h / tile],
            [64, 64, 64, 255],
        );
    }

    pub fn dim(&mut self) {
        self.list
            .rect([0.0, 0.0, self.w, self.h], [16, 16, 16, 150]);
    }

    pub fn text(&mut self, pos: [f32; 2], t: &str, color: Rgba) {
        self.list.text_shadow(pos, t, self.s, color);
    }

    pub fn text_scaled(&mut self, pos: [f32; 2], t: &str, scale: f32, color: Rgba) {
        self.list.text_shadow(pos, t, scale, color);
    }

    pub fn text_width(&self, t: &str) -> f32 {
        t.chars().count() as f32 * 8.0 * self.s
    }

    /// Largest integer text scale (at most the GUI scale) at which `t` fits `width`.
    pub fn fit_scale(&self, t: &str, width: f32) -> f32 {
        let n = t.chars().count().max(1) as f32;
        let mut sc = self.s;
        while sc > 1.0 && n * 8.0 * sc > width {
            sc -= 1.0;
        }
        sc
    }

    /// Label centered inside a widget rectangle, shrunk to fit its width.
    fn label_in(&mut self, r: [f32; 4], t: &str, color: Rgba) {
        let sc = self.fit_scale(t, r[2] - 4.0 * self.s);
        let tw = t.chars().count() as f32 * 8.0 * sc;
        self.list.text_shadow(
            [r[0] + (r[2] - tw) / 2.0, r[1] + (r[3] - 8.0 * sc) / 2.0],
            t,
            sc,
            color,
        );
    }

    pub fn centered(&mut self, cx: f32, y: f32, t: &str, color: Rgba) {
        let x = cx - self.text_width(t) / 2.0;
        self.text([x, y], t, color);
    }

    pub fn panel(&mut self, r: [f32; 4]) {
        let s = self.s;
        self.list.rect(r, [0, 0, 0, 255]);
        self.list.rect(
            [r[0] + s, r[1] + s, r[2] - 2.0 * s, r[3] - 2.0 * s],
            [198, 198, 198, 255],
        );
        self.list.rect(
            [
                r[0] + 2.0 * s,
                r[1] + 2.0 * s,
                r[2] - 4.0 * s,
                r[3] - 4.0 * s,
            ],
            [170, 170, 170, 255],
        );
    }

    pub fn dark_panel(&mut self, r: [f32; 4]) {
        self.list.rect(r, [0, 0, 0, 170]);
    }

    pub fn hovered(&self, r: [f32; 4]) -> bool {
        inside(r, self.input.mouse)
    }

    fn clicked(&mut self, r: [f32; 4]) -> bool {
        let hit = self.input.pressed && !self.consumed && self.hovered(r);
        if hit {
            self.consumed = true;
        }
        hit
    }

    pub fn button(&mut self, r: [f32; 4], label: &str, enabled: bool) -> bool {
        let s = self.s;
        let hover = enabled && self.hovered(r);
        let fill = match (enabled, hover) {
            (false, _) => [44, 44, 44, 255],
            (true, true) => [126, 136, 191, 255],
            (true, false) => [111, 111, 111, 255],
        };
        self.list.rect(r, [0, 0, 0, 255]);
        self.list
            .rect([r[0] + s, r[1] + s, r[2] - 2.0 * s, r[3] - 2.0 * s], fill);
        let hi = if enabled {
            [170, 170, 170, 255]
        } else {
            [70, 70, 70, 255]
        };
        self.list.rect([r[0] + s, r[1] + s, r[2] - 2.0 * s, s], hi);
        self.list.rect(
            [r[0] + s, r[1] + r[3] - 2.0 * s, r[2] - 2.0 * s, s],
            [60, 60, 60, 255],
        );
        let color = match (enabled, hover) {
            (false, _) => GRAY,
            (true, true) => YELLOW,
            _ => [224, 224, 224, 255],
        };
        self.label_in(r, label, color);
        enabled && self.clicked(r)
    }

    /// Horizontal slider over `0..=1`. Returns `Some(v)` while dragging; the caller
    /// commits when [`Ui::slider_released`] reports the drag ended.
    pub fn slider(&mut self, r: [f32; 4], label: &str, value: f32) -> Option<f32> {
        let id = self.next_id;
        self.next_id += 1;
        let s = self.s;
        self.list.rect(r, [0, 0, 0, 255]);
        self.list.rect(
            [r[0] + s, r[1] + s, r[2] - 2.0 * s, r[3] - 2.0 * s],
            [40, 40, 40, 255],
        );
        if self.input.pressed && !self.consumed && self.hovered(r) {
            *self.drag = Some(id);
            self.consumed = true;
        }
        let active = *self.drag == Some(id);
        let mut v = value.clamp(0.0, 1.0);
        if active {
            v = ((self.input.mouse[0] - r[0] - 4.0 * s) / (r[2] - 8.0 * s)).clamp(0.0, 1.0);
        }
        let knob = [r[0] + v * (r[2] - 8.0 * s), r[1], 8.0 * s, r[3]];
        self.list.rect(knob, [0, 0, 0, 255]);
        self.list.rect(
            [
                knob[0] + s,
                knob[1] + s,
                knob[2] - 2.0 * s,
                knob[3] - 2.0 * s,
            ],
            if active || self.hovered(r) {
                [160, 170, 220, 255]
            } else {
                [140, 140, 140, 255]
            },
        );
        self.label_in(r, label, WHITE);
        active.then_some(v)
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Single-line text field; returns true when the text changed.
    pub fn text_field(
        &mut self,
        r: [f32; 4],
        text: &mut String,
        focused: bool,
        max: usize,
    ) -> bool {
        let s = self.s;
        self.list
            .rect(r, if focused { WHITE } else { [160, 160, 160, 255] });
        self.list.rect(
            [r[0] + s, r[1] + s, r[2] - 2.0 * s, r[3] - 2.0 * s],
            [0, 0, 0, 255],
        );
        let mut changed = false;
        if focused {
            for c in self.input.text.chars() {
                if !c.is_control() && c.is_ascii() && text.chars().count() < max {
                    text.push(c);
                    changed = true;
                }
            }
            if self.input.backspace {
                changed |= text.pop().is_some();
            }
        }
        let caret = if focused { "_" } else { "" };
        let shown = format!("{text}{caret}");
        let fit = ((r[2] - 8.0 * s) / (8.0 * s)).max(1.0) as usize;
        let tail: String = shown
            .chars()
            .skip(shown.chars().count().saturating_sub(fit))
            .collect();
        self.text(
            [r[0] + 4.0 * s, r[1] + (r[3] - 8.0 * s) / 2.0],
            &tail,
            WHITE,
        );
        changed
    }

    /// Inventory slot with optional item icon and count; returns true when clicked.
    pub fn slot(
        &mut self,
        x: f32,
        y: f32,
        item: Option<ItemStack>,
        icon: &dyn Fn(u16) -> u16,
        highlight: bool,
    ) -> bool {
        let s = self.s;
        let r = [x, y, 18.0 * s, 18.0 * s];
        self.list.rect(r, [55, 55, 55, 255]);
        self.list.rect(
            [x + s, y + s, 16.0 * s + s, 16.0 * s + s],
            [255, 255, 255, 255],
        );
        self.list.rect(
            [x + s, y + s, 16.0 * s, 16.0 * s],
            if highlight {
                [200, 200, 120, 255]
            } else {
                [139, 139, 139, 255]
            },
        );
        if let Some(it) = item {
            self.list
                .atlas_icon([x + s, y + s, 16.0 * s, 16.0 * s], icon(it.id));
            if it.count > 1 {
                let t = it.count.to_string();
                let tx = x + 17.0 * s - self.text_width(&t);
                self.text([tx, y + 10.0 * s], &t, WHITE);
            }
        }
        if self.hovered(r) {
            self.list
                .rect([x + s, y + s, 16.0 * s, 16.0 * s], [255, 255, 255, 80]);
        }
        self.clicked(r)
    }
}

/// Information shown on the title screen and the F3 overlay.
#[derive(Clone, Debug, Default)]
pub struct SystemInfo {
    pub gpu_name: String,
    pub backend: String,
    pub driver: String,
    pub mdi: bool,
    pub mdi_count: bool,
    pub gpu_culling: bool,
    pub cache: Option<PathBuf>,
}

/// Live performance numbers for the F3 overlay.
#[derive(Clone, Debug, Default)]
pub struct DebugInfo {
    pub fps: f64,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub cpu_submit_ms: f64,
    pub rss_mib: f64,
    pub resident_sections: usize,
    pub drawn_sections: usize,
    pub drawn_quads: u32,
    pub mesh_jobs: usize,
    pub chunks_loaded: usize,
    pub chunks_in_flight: usize,
    pub render_distance: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    Title,
    Worlds,
    Create,
    Options,
    Pause,
    Inventory,
    Loading(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvTab {
    Inventory,
    Creative,
    Crafting,
}

#[derive(Clone, Debug)]
pub struct CreateForm {
    pub name: String,
    pub seed: String,
    pub world_type: WorldType,
    pub creative: bool,
    pub focus: u8,
}

impl Default for CreateForm {
    fn default() -> Self {
        Self {
            name: "New World".into(),
            seed: String::new(),
            world_type: WorldType::OverworldDefault,
            creative: false,
            focus: 0,
        }
    }
}

/// Things the GUI asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    OpenWorld(PathBuf),
    QuickOverworld,
    Prepare,
    ImportPrism(usize),
    CreateWorld {
        name: String,
        seed: i64,
        world_type: WorldType,
        creative: bool,
    },
    Resume,
    SaveWorld,
    SaveQuit,
    Quit,
    /// Options changed; `rebuild` means the renderer must be recreated.
    ConfigChanged {
        rebuild: bool,
    },
    Craft(String),
    PickCreative(u16),
    SwapSlots(usize, usize),
    CloseScreen,
}

/// A craftable recipe resolved against the registry.
#[derive(Clone, Debug)]
pub struct Craftable {
    pub name: String,
    pub item: u16,
    pub count: u16,
}

pub struct GuiState {
    pub stack: Vec<Screen>,
    pub drag: Option<u32>,
    pub selected_world: Option<usize>,
    pub scroll: f32,
    pub form: CreateForm,
    pub native: Vec<WorldSummary>,
    pub prism: Vec<PrismWorldSummary>,
    pub status: Option<(String, std::time::Instant)>,
    pub show_f3: bool,
    pub tab: InvTab,
    pub held_slot: Option<usize>,
    pub palette_scroll: f32,
    pub craftable: Vec<Craftable>,
    craft_key: Option<[Option<ItemStack>; 36]>,
    /// Pending options commit (slider drag ended).
    options_dirty: Option<bool>,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            stack: vec![],
            drag: None,
            selected_world: None,
            scroll: 0.0,
            form: CreateForm::default(),
            native: vec![],
            prism: vec![],
            status: None,
            show_f3: false,
            tab: InvTab::Inventory,
            held_slot: None,
            palette_scroll: 0.0,
            craftable: vec![],
            craft_key: None,
            options_dirty: None,
        }
    }
}

/// Read-only context screens draw from.
pub struct GuiContext<'a> {
    pub config: &'a mut GameConfig,
    pub sim: Option<&'a Sim>,
    pub assets: &'a PreparedAssets,
    pub icon: &'a dyn Fn(u16) -> u16,
    pub info: &'a SystemInfo,
    pub debug: Option<&'a DebugInfo>,
    pub oxygen: Option<f32>,
    pub preparing: bool,
}

/// Seed text: integers are used as-is, anything else hashes like Java's `String.hashCode`.
pub fn parse_seed(text: &str) -> Option<i64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(v) = t.parse::<i64>() {
        return Some(v);
    }
    let mut h: i32 = 0;
    for u in t.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(u));
    }
    Some(i64::from(h))
}

pub fn world_type_label(t: WorldType) -> &'static str {
    match t {
        WorldType::OverworldDefault => "Overworld Default",
        WorldType::OverworldExtended => "Overworld Extended",
        WorldType::Flat => "Flat",
    }
}

pub fn short_world_type(key: &str) -> &str {
    key.rsplit(':').next().unwrap_or(key)
}

pub fn block_name(assets: &PreparedAssets, id: u16) -> String {
    assets
        .registry
        .blocks
        .iter()
        .find(|b| b.id == id)
        .map_or_else(
            || format!("block {id}"),
            |b| assets.lang.name_of(&b.translation_key).to_string(),
        )
}

pub fn item_name(assets: &PreparedAssets, id: u16) -> String {
    assets
        .registry
        .items
        .iter()
        .find(|i| i.id == id)
        .map_or_else(
            || format!("item {id}"),
            |i| assets.lang.name_of(&i.translation_key).to_string(),
        )
}

fn facing(yaw: f32) -> &'static str {
    match (((yaw.rem_euclid(360.0) + 45.0) / 90.0) as i32) % 4 {
        0 => "south (+Z)",
        1 => "west (-X)",
        2 => "north (-Z)",
        _ => "east (+X)",
    }
}

fn biome_at(sim: &Sim, p: BlockPos) -> Option<String> {
    let sp = bta_world::SectionPos {
        x: p.x >> 4,
        y: p.y.clamp(0, 255) >> 4,
        z: p.z >> 4,
    };
    let n = sim.world.snapshot_section_3x3(sp)?;
    let s = n.sections[13].as_ref()?;
    let id = s.get_biome(
        (p.x & 15) as usize,
        (p.y.clamp(0, 255) & 15) as usize,
        (p.z & 15) as usize,
    );
    n.biome_registry
        .iter()
        .find(|(_, v)| **v == i32::from(id))
        .map(|(k, _)| short_world_type(k).to_string())
}

/// In-game HUD: crosshair, hotbar, held item name, survival bars, mining progress,
/// plus the F3 overlay when `debug` is set.
pub fn draw_hud(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, show_f3: bool) {
    let Some(sim) = ctx.sim else { return };
    let (w, h, s) = (ui.w, ui.h, ui.s);
    // Crosshair.
    let (cx, cy) = ((w / 2.0).floor(), (h / 2.0).floor());
    ui.list.rect(
        [cx - 5.0 * s, cy - s / 2.0, 10.0 * s, s],
        [230, 230, 230, 220],
    );
    ui.list.rect(
        [cx - s / 2.0, cy - 5.0 * s, s, 10.0 * s],
        [230, 230, 230, 220],
    );
    // Hotbar.
    let bw = 182.0 * s;
    let x0 = ((w - bw) / 2.0).floor();
    let y0 = h - 22.0 * s;
    ui.list.rect([x0, y0, bw, 22.0 * s], [0, 0, 0, 150]);
    for (i, slot) in sim.inventory.slots.iter().take(9).enumerate() {
        let x = x0 + (1.0 + 20.0 * i as f32) * s;
        ui.list
            .rect([x, y0 + s, 20.0 * s, 20.0 * s], [90, 90, 90, 160]);
        ui.list
            .rect([x + s, y0 + 2.0 * s, 18.0 * s, 18.0 * s], [30, 30, 30, 180]);
        if let Some(it) = *slot {
            ui.list.atlas_icon(
                [x + 2.0 * s, y0 + 3.0 * s, 16.0 * s, 16.0 * s],
                (ctx.icon)(it.id),
            );
            if it.count > 1 {
                let t = it.count.to_string();
                let tx = x + 19.0 * s - ui.text_width(&t);
                ui.text([tx, y0 + 12.0 * s], &t, WHITE);
            }
        }
    }
    let sel = f32::from(sim.inventory.selected.min(8));
    let sx = x0 + (20.0 * sel - 0.0) * s;
    for r in [
        [sx, y0 - s, 22.0 * s, 2.0 * s],
        [sx, y0 + 21.0 * s, 22.0 * s, 2.0 * s],
        [sx, y0 - s, 2.0 * s, 24.0 * s],
        [sx + 20.0 * s, y0 - s, 2.0 * s, 24.0 * s],
    ] {
        ui.list.rect(r, WHITE);
    }
    // Held item name.
    if let Some(it) = sim.inventory.held() {
        let name = item_name(ctx.assets, it.id);
        let y = y0 - if sim.player.creative { 14.0 } else { 34.0 } * s;
        ui.centered(w / 2.0, y, &name, WHITE);
    }
    // Survival status: health (no damage model yet, always full) and oxygen.
    if !sim.player.creative {
        let by = y0 - 10.0 * s;
        for i in 0..10 {
            let x = x0 + (i as f32 * 8.0) * s;
            ui.list.rect([x, by, 7.0 * s, 7.0 * s], [0, 0, 0, 200]);
            ui.list
                .rect([x + s, by + s, 5.0 * s, 5.0 * s], [220, 30, 30, 255]);
        }
        if let Some(o) = ctx.oxygen.filter(|o| *o < 1.0) {
            let n = (o * 10.0).ceil() as i32;
            for i in 0..n {
                let x = x0 + bw - (i as f32 * 8.0 + 8.0) * s;
                ui.list.rect([x, by, 7.0 * s, 7.0 * s], [0, 0, 0, 200]);
                ui.list
                    .rect([x + s, by + s, 5.0 * s, 5.0 * s], [80, 160, 255, 255]);
            }
        }
    }
    // Mining progress.
    if let Some(m) = sim.mining.filter(|m| m.progress > 0.0) {
        let bw = 60.0 * s;
        let r = [cx - bw / 2.0, cy + 10.0 * s, bw, 4.0 * s];
        ui.list.rect(r, [0, 0, 0, 180]);
        ui.list.rect(
            [
                r[0] + s,
                r[1] + s,
                (bw - 2.0 * s) * m.progress.clamp(0.0, 1.0),
                2.0 * s,
            ],
            [120, 220, 120, 255],
        );
    }
    if show_f3 {
        draw_f3(ui, ctx, sim);
    }
}

fn draw_f3(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, sim: &Sim) {
    let p = sim.player.position;
    let eye = sim.player.eye();
    let bp = BlockPos {
        x: p.x.floor() as i32,
        y: p.y.floor() as i32,
        z: p.z.floor() as i32,
    };
    let ebp = BlockPos {
        x: eye.x.floor() as i32,
        y: eye.y.floor() as i32,
        z: eye.z.floor() as i32,
    };
    let light = sim.world.packed_light(ebp);
    let t = sim.seasons.time;
    let day_time = t.rem_euclid(24000);
    let mut left = vec![format!(
        "BTA-Rust {} (Better than Adventure! 8.0.1)",
        env!("CARGO_PKG_VERSION")
    )];
    if let Some(d) = ctx.debug {
        left.push(format!(
            "{:.0} fps  median {:.2} ms  p95 {:.2} ms  p99 {:.2} ms",
            d.fps, d.median_ms, d.p95_ms, d.p99_ms
        ));
        left.push(format!("CPU submit {:.2} ms", d.cpu_submit_ms));
        left.push(format!(
            "Sections {} drawn / {} resident, {} quads, {} mesh jobs",
            d.drawn_sections, d.resident_sections, d.drawn_quads, d.mesh_jobs
        ));
        left.push(format!(
            "Chunks {} loaded, {} streaming, render distance {}",
            d.chunks_loaded, d.chunks_in_flight, d.render_distance
        ));
    }
    left.push(String::new());
    left.push(format!("XYZ: {:.3} / {:.5} / {:.3}", p.x, p.y, p.z));
    left.push(format!(
        "Block: {} {} {}  Chunk: {} {} in {} {}",
        bp.x,
        bp.y,
        bp.z,
        bp.x & 15,
        bp.z & 15,
        bp.x >> 4,
        bp.z >> 4
    ));
    left.push(format!(
        "Facing: {} (yaw {:.1} / pitch {:.1})",
        facing(sim.player.yaw),
        sim.player.yaw,
        sim.player.pitch
    ));
    left.push(format!(
        "Biome: {}",
        biome_at(sim, bp).unwrap_or_else(|| "?".into())
    ));
    left.push(format!(
        "Season: {:?} ({:.0}%)  Day {}  Time {}",
        sim.seasons.season(),
        sim.seasons.progress() * 100.0,
        t.div_euclid(24000),
        day_time
    ));
    left.push(format!("Light: sky {} block {}", light >> 4, light & 15));
    left.push(format!(
        "Mode: {}{}",
        if sim.player.creative {
            "creative"
        } else {
            "survival"
        },
        if sim.player.flying { ", flying" } else { "" }
    ));
    match sim.target() {
        Some(hit) => left.push(format!(
            "Targeted block: {} {} {} = {} ({}:{}) face {:?}",
            hit.pos.x,
            hit.pos.y,
            hit.pos.z,
            block_name(ctx.assets, sim.world.block(hit.pos)),
            sim.world.block(hit.pos),
            sim.world.meta(hit.pos),
            hit.face
        )),
        None => left.push("Targeted block: none".into()),
    }
    let info = ctx.info;
    let mut right = vec![
        format!("GPU: {}", info.gpu_name),
        format!("{} {}", info.backend, info.driver),
        format!(
            "MDI: {}  count: {}  compute cull: {}",
            yes(info.mdi),
            yes(info.mdi_count),
            yes(info.gpu_culling)
        ),
    ];
    if let Some(d) = ctx.debug {
        right.push(format!("RSS: {:.0} MiB", d.rss_mib));
    }
    right.push(format!("Ticks: {}", sim.ticks));
    // Largest text scale at which both columns fit side by side.
    let chars = |v: &[String]| v.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
    let (lc, rc) = (chars(&left), chars(&right));
    let saved = ui.s;
    let mut s = saved;
    while s > 1.0 && (lc + rc + 4.0) * 8.0 * s > ui.w {
        s -= 1.0;
    }
    ui.s = s;
    let line = 10.0 * s;
    for (i, l) in left.iter().enumerate() {
        if l.is_empty() {
            continue;
        }
        let y = 2.0 * s + i as f32 * line;
        ui.list
            .rect([s, y - s, ui.text_width(l) + 2.0 * s, line], [0, 0, 0, 110]);
        ui.text([2.0 * s, y], l, [224, 224, 224, 255]);
    }
    for (i, l) in right.iter().enumerate() {
        let y = 2.0 * s + i as f32 * line;
        let x = ui.w - ui.text_width(l) - 2.0 * s;
        ui.list.rect(
            [x - s, y - s, ui.text_width(l) + 2.0 * s, line],
            [0, 0, 0, 110],
        );
        ui.text([x, y], l, [224, 224, 224, 255]);
    }
    ui.s = saved;
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

impl GuiState {
    pub fn top(&self) -> Option<&Screen> {
        self.stack.last()
    }

    /// True when the game view is visible without any menu (cursor should be grabbed).
    pub fn in_game(&self) -> bool {
        self.stack.is_empty()
    }

    /// The simulation keeps running under the inventory but not under menus.
    pub fn sim_paused(&self) -> bool {
        self.stack.iter().any(|s| *s != Screen::Inventory)
    }

    pub fn push(&mut self, s: Screen) {
        self.scroll = 0.0;
        self.held_slot = None;
        self.stack.push(s);
    }

    pub fn pop(&mut self) {
        self.stack.pop();
        self.held_slot = None;
        self.drag = None;
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), std::time::Instant::now()));
    }

    pub fn refresh_worlds(&mut self, native: Vec<WorldSummary>, prism: Vec<PrismWorldSummary>) {
        self.native = native;
        self.prism = prism;
        if self.selected_world.is_some_and(|i| i >= self.native.len()) {
            self.selected_world = None;
        }
    }

    fn update_craftable(&mut self, sim: &Sim) {
        if self.craft_key == Some(sim.inventory.slots) {
            return;
        }
        self.craft_key = Some(sim.inventory.slots);
        self.craftable.clear();
        let reg = &sim.registry;
        for r in &reg.recipes {
            let Some(out) = &r.output else { continue };
            let mut inv = sim.inventory.clone();
            if !inv.craft(&r.name, reg) {
                continue;
            }
            let item = reg
                .items
                .iter()
                .find(|i| i.namespace_id == out.id)
                .map(|i| i.id)
                .or_else(|| {
                    reg.blocks
                        .iter()
                        .find(|b| b.namespace_id == out.id)
                        .map(|b| block_item(reg, b.id))
                });
            if let Some(item) = item {
                self.craftable.push(Craftable {
                    name: r.name.clone(),
                    item,
                    count: out.amount,
                });
            }
        }
    }

    /// Draw the active screen (or the HUD) and return the actions it requested.
    pub fn draw(
        &mut self,
        list: &mut UiDrawList,
        w: f32,
        h: f32,
        input: &UiInput,
        ctx: &mut GuiContext<'_>,
    ) -> Vec<Action> {
        list.clear();
        let mut actions = vec![];
        let screen = self.top().cloned();
        if matches!(screen, Some(Screen::Inventory))
            && let Some(sim) = ctx.sim
        {
            self.update_craftable(sim);
        }
        let mut drag = self.drag;
        {
            let mut ui = Ui::new(list, w, h, input, &mut drag);
            if ctx.sim.is_some() && !matches!(screen, Some(Screen::Loading(_))) {
                draw_hud(&mut ui, ctx, self.show_f3 && screen.is_none());
            }
            match screen {
                None => {}
                Some(Screen::Title) => self.title(&mut ui, ctx, &mut actions),
                Some(Screen::Worlds) => self.worlds(&mut ui, &mut actions),
                Some(Screen::Create) => self.create(&mut ui, &mut actions),
                Some(Screen::Options) => self.options(&mut ui, ctx, &mut actions),
                Some(Screen::Pause) => self.pause(&mut ui, &mut actions),
                Some(Screen::Inventory) => self.inventory(&mut ui, ctx, &mut actions),
                Some(Screen::Loading(msg)) => {
                    ui.background();
                    ui.centered(w / 2.0, h / 2.0 - 4.0 * ui.s, &msg, WHITE);
                }
            }
            if let Some((msg, at)) = &self.status {
                if at.elapsed().as_secs_f32() < 4.0 {
                    let s = ui.s;
                    let tw = ui.text_width(msg);
                    ui.list.rect(
                        [(w - tw) / 2.0 - 4.0 * s, 4.0 * s, tw + 8.0 * s, 12.0 * s],
                        [0, 0, 0, 170],
                    );
                    ui.centered(w / 2.0, 6.0 * s, msg, YELLOW);
                } else {
                    self.status = None;
                }
            }
        }
        self.drag = drag;
        actions
    }

    fn title(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let (w, h, s) = (ui.w, ui.h, ui.s);
        ui.background();
        let big = (s * 4.0).max(4.0);
        let title = "BTA-RUST";
        let tw = title.len() as f32 * 8.0 * big;
        let ty = (h * 0.06).max(4.0 * s);
        ui.text_scaled([(w - tw) / 2.0, ty], title, big, [255, 220, 120, 255]);
        ui.centered(
            w / 2.0,
            ty + 8.0 * big + 4.0 * s,
            "Better than Adventure! 8.0.1 - native Rust client",
            GRAY,
        );
        let bw = 200.0 * s;
        let bh = 20.0 * s;
        let x = (w - bw) / 2.0;
        let mut y = ty + 8.0 * big + 14.0 * s;
        let ready = ctx.info.cache.is_some();
        let buttons: [(&str, Action, bool); 5] = [
            (
                "Singleplayer Worlds",
                Action::OpenWorld(PathBuf::new()),
                true,
            ),
            ("Import Prism World", Action::ImportPrism(usize::MAX), true),
            ("Quick Overworld", Action::QuickOverworld, ready),
            ("Options", Action::ConfigChanged { rebuild: false }, true),
            ("Quit", Action::Quit, true),
        ];
        for (label, action, enabled) in buttons {
            if ui.button([x, y, bw, bh], label, enabled) {
                match action {
                    Action::OpenWorld(_) | Action::ImportPrism(_) => {
                        self.push(Screen::Worlds);
                        if label.starts_with("Import") {
                            self.scroll = self.native.len() as f32;
                        }
                    }
                    Action::ConfigChanged { .. } => self.push(Screen::Options),
                    a => out.push(a),
                }
            }
            y += bh + 3.0 * s;
        }
        let prepare_label = if ctx.preparing {
            "Preparing BTA 8.0.1..."
        } else if ready {
            "Re-prepare BTA 8.0.1 Cache"
        } else {
            "Prepare BTA 8.0.1"
        };
        if ui.button([x, y + 3.0 * s, bw, bh], prepare_label, !ctx.preparing) {
            out.push(Action::Prepare);
        }
        // System info footer.
        let info = ctx.info;
        let lines = [
            format!("GPU: {} ({} {})", info.gpu_name, info.backend, info.driver),
            format!(
                "Multi-draw indirect: {}{}  GPU culling: {}",
                yes(info.mdi),
                if info.mdi_count { " (+count)" } else { "" },
                yes(info.gpu_culling)
            ),
            match &info.cache {
                Some(p) => format!("Prepared cache: {}", p.display()),
                None => "Prepared cache: missing - press Prepare BTA 8.0.1".into(),
            },
        ];
        let longest = lines.iter().max_by_key(|l| l.chars().count()).unwrap();
        let fs = ui.fit_scale(longest, w - 4.0).min((s - 1.0).max(1.0));
        for (i, l) in lines.iter().enumerate() {
            let y = h - (lines.len() - i) as f32 * 10.0 * fs - 2.0 * fs;
            let color = if i == 2 && !ready { RED } else { GRAY };
            ui.text_scaled([2.0 * fs, y], l, fs, color);
        }
    }

    fn worlds(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let (w, h, s) = (ui.w, ui.h, ui.s);
        ui.background();
        ui.centered(w / 2.0, 8.0 * s, "Select World", WHITE);
        let list_x = (w - 270.0 * s).max(0.0) / 2.0;
        let list_w = (270.0 * s).min(w);
        let top = 22.0 * s;
        let bottom = h - 56.0 * s;
        ui.dark_panel([0.0, top, w, bottom - top]);
        let row = 30.0 * s;
        let rows = self.native.len() + 1 + self.prism.len().max(1);
        let visible = ((bottom - top) / row).floor().max(1.0);
        let max_scroll = (rows as f32 - visible).max(0.0);
        if ui.hovered([0.0, top, w, bottom - top]) {
            self.scroll -= ui.input.scroll;
        }
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        let first = self.scroll.floor() as usize;
        let mut idx = 0usize;
        let draw_row = |ui: &mut Ui<'_>, idx: usize, f: &mut dyn FnMut(&mut Ui<'_>, [f32; 4])| {
            if idx < first {
                return;
            }
            let y = top + (idx - first) as f32 * row + 2.0 * s;
            if y + row > bottom {
                return;
            }
            f(ui, [list_x, y, list_w, row - 4.0 * s]);
        };
        if self.native.is_empty() {
            draw_row(ui, idx, &mut |ui, r| {
                ui.text(
                    [r[0] + 4.0 * s, r[1] + 4.0 * s],
                    "No native worlds yet - create one below.",
                    GRAY,
                );
            });
            idx += 1;
        }
        let mut open: Option<PathBuf> = None;
        for (i, wsum) in self.native.iter().enumerate() {
            let selected = self.selected_world == Some(i);
            let mut clicked = false;
            draw_row(ui, idx, &mut |ui, r| {
                if selected {
                    ui.list.rect(r, [128, 128, 128, 255]);
                    ui.list.rect(
                        [r[0] + s, r[1] + s, r[2] - 2.0 * s, r[3] - 2.0 * s],
                        [0, 0, 0, 255],
                    );
                } else if ui.hovered(r) {
                    ui.list.rect(r, [255, 255, 255, 30]);
                }
                ui.text([r[0] + 4.0 * s, r[1] + 3.0 * s], &wsum.name, WHITE);
                let sub = format!(
                    "{} - seed {} - {}",
                    wsum.dir_name,
                    wsum.seed,
                    short_world_type(&wsum.world_type)
                );
                ui.text([r[0] + 4.0 * s, r[1] + 14.0 * s], &sub, GRAY);
                clicked = ui.clicked(r);
            });
            if clicked {
                if selected {
                    open = Some(wsum.path.clone());
                }
                self.selected_world = Some(i);
            }
            idx += 1;
        }
        draw_row(ui, idx, &mut |ui, r| {
            ui.text(
                [r[0] + 4.0 * s, r[1] + 12.0 * s],
                "Prism worlds (copied on import):",
                YELLOW,
            );
        });
        idx += 1;
        if self.prism.is_empty() {
            draw_row(ui, idx, &mut |ui, r| {
                ui.text(
                    [r[0] + 4.0 * s, r[1] + 4.0 * s],
                    "No Prism BTA worlds found.",
                    GRAY,
                );
            });
        }
        for (i, p) in self.prism.iter().enumerate() {
            let mut import = false;
            draw_row(ui, idx, &mut |ui, r| {
                let name = p
                    .summary
                    .as_ref()
                    .map_or(p.dir_name.as_str(), |s| s.name.as_str());
                ui.text([r[0] + 4.0 * s, r[1] + 3.0 * s], name, WHITE);
                let sub = match &p.summary {
                    Some(sm) => format!(
                        "{} - seed {} - {}",
                        p.reference(),
                        sm.seed,
                        short_world_type(&sm.world_type)
                    ),
                    None => format!("{} - unreadable level.dat", p.reference()),
                };
                ui.text([r[0] + 4.0 * s, r[1] + 14.0 * s], &sub, GRAY);
                let b = [r[0] + r[2] - 64.0 * s, r[1] + 3.0 * s, 60.0 * s, 20.0 * s];
                import = ui.button(b, "Import", p.summary.is_some());
            });
            if import {
                out.push(Action::ImportPrism(i));
            }
            idx += 1;
        }
        let bw = 150.0 * s;
        let bh = 20.0 * s;
        let gap = 4.0 * s;
        let x0 = w / 2.0 - bw - gap / 2.0;
        let y0 = h - 50.0 * s;
        let sel = self.selected_world.and_then(|i| self.native.get(i));
        if ui.button([x0, y0, bw, bh], "Play Selected World", sel.is_some())
            && let Some(sel) = sel
        {
            open = Some(sel.path.clone());
        }
        if ui.button([x0 + bw + gap, y0, bw, bh], "Create New World", true) {
            self.form = CreateForm::default();
            self.push(Screen::Create);
        }
        if ui.button([x0, y0 + bh + gap, bw, bh], "Quick Overworld", true) {
            out.push(Action::QuickOverworld);
        }
        if ui.button([x0 + bw + gap, y0 + bh + gap, bw, bh], "Back", true) {
            self.pop();
        }
        if let Some(p) = open {
            out.push(Action::OpenWorld(p));
        }
    }

    fn create(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let (w, h, s) = (ui.w, ui.h, ui.s);
        ui.background();
        ui.centered(w / 2.0, 16.0 * s, "Create New World", WHITE);
        let fw = 200.0 * s;
        let x = (w - fw) / 2.0;
        let mut y = 40.0 * s;
        if ui.input.tab {
            self.form.focus = (self.form.focus + 1) % 2;
        }
        ui.text([x, y], "World Name", GRAY);
        y += 10.0 * s;
        let r = [x, y, fw, 20.0 * s];
        if ui.input.pressed && ui.hovered(r) {
            self.form.focus = 0;
        }
        let focus = self.form.focus;
        ui.text_field(r, &mut self.form.name, focus == 0, 64);
        y += 28.0 * s;
        ui.text([x, y], "Seed (blank for random)", GRAY);
        y += 10.0 * s;
        let r = [x, y, fw, 20.0 * s];
        if ui.input.pressed && ui.hovered(r) {
            self.form.focus = 1;
        }
        ui.text_field(r, &mut self.form.seed, focus == 1, 32);
        y += 28.0 * s;
        let label = format!("World Type: {}", world_type_label(self.form.world_type));
        if ui.button([x, y, fw, 20.0 * s], &label, true) {
            self.form.world_type = match self.form.world_type {
                WorldType::OverworldDefault => WorldType::OverworldExtended,
                WorldType::OverworldExtended => WorldType::Flat,
                WorldType::Flat => WorldType::OverworldDefault,
            };
        }
        y += 24.0 * s;
        let label = format!(
            "Game Mode: {}",
            if self.form.creative {
                "Creative"
            } else {
                "Survival"
            }
        );
        if ui.button([x, y, fw, 20.0 * s], &label, true) {
            self.form.creative = !self.form.creative;
        }
        let name_ok = crate::config::validate_world_dir_name(self.form.name.trim()).is_ok();
        let by = (h - 30.0 * s).max(y + 30.0 * s);
        let bw = 98.0 * s;
        if (ui.button([x, by, bw, 20.0 * s], "Create", name_ok) || ui.input.enter && name_ok)
            && name_ok
        {
            let seed = parse_seed(&self.form.seed).unwrap_or_else(crate::cli::random_seed);
            out.push(Action::CreateWorld {
                name: self.form.name.trim().to_string(),
                seed,
                world_type: self.form.world_type,
                creative: self.form.creative,
            });
        }
        if ui.button([x + fw - bw, by, bw, 20.0 * s], "Cancel", true) {
            self.pop();
        }
        if !name_ok {
            ui.centered(w / 2.0, by - 12.0 * s, "Invalid world name", RED);
        }
    }

    fn options(&mut self, ui: &mut Ui<'_>, ctx: &mut GuiContext<'_>, out: &mut Vec<Action>) {
        let (w, h, s) = (ui.w, ui.h, ui.s);
        if ctx.sim.is_some() {
            ui.dim();
        } else {
            ui.background();
        }
        ui.centered(w / 2.0, 12.0 * s, "Options", WHITE);
        let c = &mut *ctx.config;
        let bw = 150.0 * s;
        let bh = 20.0 * s;
        let gap = 4.0 * s;
        let x0 = w / 2.0 - bw - gap / 2.0;
        let x1 = w / 2.0 + gap / 2.0;
        let mut y = 30.0 * s;
        let (lo, hi) = (
            *RENDER_DISTANCE_RANGE.start() as f32,
            *RENDER_DISTANCE_RANGE.end() as f32,
        );
        // Sliders: value updates live; commit (save) when the drag ends.
        let mut committed_rebuild = None;
        let rd = (c.render_distance as f32 - lo) / (hi - lo);
        if let Some(v) = ui.slider(
            [x0, y, bw, bh],
            &format!("Render Distance: {}", c.render_distance),
            rd,
        ) {
            let new = (lo + v * (hi - lo)).round() as u32;
            if new != c.render_distance {
                c.render_distance = new;
                self.options_dirty = Some(true);
            }
        }
        if let Some(v) = ui.slider(
            [x1, y, bw, bh],
            &format!("FOV: {:.0}", c.fov),
            (c.fov - 30.0) / 80.0,
        ) {
            c.fov = (30.0 + v * 80.0).round();
            self.options_dirty.get_or_insert(false);
        }
        y += bh + gap;
        if let Some(v) = ui.slider(
            [x0, y, bw, bh],
            &format!("Master Volume: {:.0}%", c.master_volume * 100.0),
            c.master_volume,
        ) {
            c.master_volume = (v * 100.0).round() / 100.0;
            self.options_dirty.get_or_insert(false);
        }
        if let Some(v) = ui.slider(
            [x1, y, bw, bh],
            &format!("Sensitivity: {:.0}%", c.mouse_sensitivity / 0.3 * 100.0),
            c.mouse_sensitivity / 0.6,
        ) {
            c.mouse_sensitivity = (v * 0.6).max(0.005);
            self.options_dirty.get_or_insert(false);
        }
        y += bh + gap;
        let on = |b: bool| if b { "ON" } else { "OFF" };
        let toggles: [(&str, &mut bool, bool); 5] = [
            ("VSync", &mut c.vsync, true),
            ("Smooth Lighting", &mut c.smooth_lighting, false),
            ("Greedy Meshing", &mut c.greedy_meshing, true),
            ("GPU Culling", &mut c.gpu_culling, true),
            ("Colorized Lightmap", &mut c.colorized_lightmap, false),
        ];
        for (i, (label, value, rebuild)) in toggles.into_iter().enumerate() {
            let x = if i % 2 == 0 { x0 } else { x1 };
            if ui.button([x, y, bw, bh], &format!("{label}: {}", on(*value)), true) {
                *value = !*value;
                committed_rebuild = Some(committed_rebuild.unwrap_or(false) | rebuild);
            }
            if i % 2 == 1 {
                y += bh + gap;
            }
        }
        if !ui.dragging()
            && let Some(rebuild) = self.options_dirty.take()
        {
            committed_rebuild = Some(committed_rebuild.unwrap_or(false) | rebuild);
        }
        if let Some(rebuild) = committed_rebuild {
            out.push(Action::ConfigChanged { rebuild });
        }
        let by = (h - 30.0 * s).max(y + bh + gap * 2.0);
        if ui.button([(w - 200.0 * s) / 2.0, by, 200.0 * s, bh], "Done", true) {
            self.pop();
        }
    }

    fn pause(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let (w, h, s) = (ui.w, ui.h, ui.s);
        ui.dim();
        ui.centered(w / 2.0, h / 4.0 - 16.0 * s, "Game Menu", WHITE);
        let bw = 200.0 * s;
        let bh = 20.0 * s;
        let x = (w - bw) / 2.0;
        let mut y = h / 4.0;
        if ui.button([x, y, bw, bh], "Back to Game", true) {
            out.push(Action::Resume);
        }
        y += bh + 4.0 * s;
        if ui.button([x, y, bw, bh], "Save World", true) {
            out.push(Action::SaveWorld);
        }
        y += bh + 4.0 * s;
        if ui.button([x, y, bw, bh], "Options...", true) {
            self.push(Screen::Options);
        }
        y += bh + 16.0 * s;
        if ui.button([x, y, bw, bh], "Save and Quit to Title", true) {
            out.push(Action::SaveQuit);
        }
    }

    fn inventory(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let Some(sim) = ctx.sim else {
            self.pop();
            return;
        };
        let (w, h, s) = (ui.w, ui.h, ui.s);
        ui.dim();
        let pw = 176.0 * s;
        let ph = 196.0 * s;
        let px = ((w - pw) / 2.0).floor();
        let py = ((h - ph) / 2.0).floor().max(0.0);
        ui.panel([px, py, pw, ph]);
        // Tabs.
        let creative = sim.player.creative;
        if !creative && self.tab == InvTab::Creative {
            self.tab = InvTab::Inventory;
        }
        let tabs: &[(InvTab, &str)] = if creative {
            &[
                (InvTab::Inventory, "Inventory"),
                (InvTab::Crafting, "Crafting"),
                (InvTab::Creative, "Blocks"),
            ]
        } else {
            &[
                (InvTab::Inventory, "Inventory"),
                (InvTab::Crafting, "Crafting"),
            ]
        };
        let tw = (pw - 8.0 * s) / tabs.len() as f32;
        for (i, (tab, label)) in tabs.iter().enumerate() {
            let r = [
                px + 4.0 * s + i as f32 * tw,
                py + 4.0 * s,
                tw - 2.0 * s,
                14.0 * s,
            ];
            let label = if *tab == self.tab {
                format!("[{label}]")
            } else {
                label.to_string()
            };
            if ui.button(r, &label, true) {
                self.tab = *tab;
                self.held_slot = None;
            }
        }
        let gx = px + 7.0 * s;
        let content_y = py + 22.0 * s;
        let icon = ctx.icon;
        let mut tooltip: Option<String> = None;
        match self.tab {
            InvTab::Inventory => {
                let label = match sim.screen {
                    Some(bta_world::sim::Screen::Workbench(_)) => "Workbench (use Crafting tab)",
                    Some(bta_world::sim::Screen::Chest(_)) => "Chest",
                    Some(bta_world::sim::Screen::Furnace(_)) => "Furnace",
                    _ => "Click two slots to swap them",
                };
                ui.text([gx, content_y + 2.0 * s], label, [64, 64, 64, 255]);
            }
            InvTab::Crafting => {
                ui.text([gx, content_y], "Craftable now:", [64, 64, 64, 255]);
                if self.craftable.is_empty() {
                    ui.text(
                        [gx, content_y + 12.0 * s],
                        "Nothing - gather materials",
                        [90, 90, 90, 255],
                    );
                }
                for (i, c) in self.craftable.iter().take(18).enumerate() {
                    let x = gx + (i % 9) as f32 * 18.0 * s;
                    let y = content_y + 10.0 * s + (i / 9) as f32 * 18.0 * s;
                    let stack = ItemStack::new(c.item, c.count);
                    if ui.slot(x, y, Some(stack), icon, false) {
                        out.push(Action::Craft(c.name.clone()));
                    }
                    if ui.hovered([x, y, 18.0 * s, 18.0 * s]) {
                        tooltip = Some(format!("{} x{}", item_name(ctx.assets, c.item), c.count));
                    }
                }
            }
            InvTab::Creative => {
                let palette: Vec<u16> = sim
                    .world
                    .blocks
                    .palette
                    .iter()
                    .copied()
                    .filter(|&id| id != 0)
                    .collect();
                let rows = palette.len().div_ceil(9);
                let shown_rows = 4usize;
                let area = [gx, content_y, 162.0 * s, shown_rows as f32 * 18.0 * s];
                if ui.hovered(area) {
                    self.palette_scroll -= ui.input.scroll;
                }
                self.palette_scroll = self
                    .palette_scroll
                    .clamp(0.0, rows.saturating_sub(shown_rows) as f32);
                let first = self.palette_scroll.floor() as usize * 9;
                for (i, &id) in palette.iter().skip(first).take(shown_rows * 9).enumerate() {
                    let x = gx + (i % 9) as f32 * 18.0 * s;
                    let y = content_y + (i / 9) as f32 * 18.0 * s;
                    let item = block_item(&sim.registry, id);
                    if ui.slot(x, y, Some(ItemStack::new(item, 1)), icon, false) {
                        out.push(Action::PickCreative(id));
                    }
                    if ui.hovered([x, y, 18.0 * s, 18.0 * s]) {
                        tooltip = Some(block_name(ctx.assets, id));
                    }
                }
            }
        }
        // Player inventory: 27 main slots and the hotbar.
        let inv_y = py + ph - 90.0 * s;
        let mut clicked = None;
        for (i, &slot) in sim.inventory.slots.iter().enumerate().skip(9) {
            let x = gx + ((i - 9) % 9) as f32 * 18.0 * s;
            let y = inv_y + ((i - 9) / 9) as f32 * 18.0 * s;
            if ui.slot(x, y, slot, icon, self.held_slot == Some(i)) {
                clicked = Some(i);
            }
            if let Some(it) = slot
                && ui.hovered([x, y, 18.0 * s, 18.0 * s])
            {
                tooltip = Some(item_name(ctx.assets, it.id));
            }
        }
        for i in 0..9 {
            let x = gx + i as f32 * 18.0 * s;
            let y = inv_y + 58.0 * s;
            let hl = self.held_slot == Some(i) || sim.inventory.selected as usize == i;
            if ui.slot(x, y, sim.inventory.slots[i], icon, hl) {
                clicked = Some(i);
            }
            if let Some(it) = sim.inventory.slots[i]
                && ui.hovered([x, y, 18.0 * s, 18.0 * s])
            {
                tooltip = Some(item_name(ctx.assets, it.id));
            }
        }
        if let Some(i) = clicked {
            match self.held_slot.take() {
                Some(j) if j != i => out.push(Action::SwapSlots(j, i)),
                Some(_) => {}
                None if sim.inventory.slots[i].is_some() => self.held_slot = Some(i),
                None => {}
            }
        }
        if ui.input.pressed && !ui.consumed && !ui.hovered([px, py, pw, ph]) {
            out.push(Action::CloseScreen);
        }
        if let Some(t) = tooltip {
            let [mx, my] = ui.input.mouse;
            let tw = ui.text_width(&t);
            ui.list.rect(
                [mx + 8.0 * s, my - 12.0 * s, tw + 6.0 * s, 12.0 * s],
                [16, 0, 16, 240],
            );
            ui.text([mx + 11.0 * s, my - 10.0 * s], &t, WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_and_scale() {
        assert_eq!(parse_seed("12345"), Some(12345));
        assert_eq!(parse_seed("-7"), Some(-7));
        assert_eq!(parse_seed("  "), None);
        // Java "hello".hashCode() == 99162322
        assert_eq!(parse_seed("hello"), Some(99_162_322));
        assert_eq!(gui_scale(1280.0, 720.0), 3.0);
        assert_eq!(gui_scale(640.0, 480.0), 2.0);
        assert_eq!(gui_scale(320.0, 240.0), 1.0);
        assert_eq!(gui_scale(3840.0, 2160.0), 4.0);
    }

    #[test]
    fn buttons_click_and_sliders_drag() {
        let mut list = UiDrawList::new();
        let mut drag = None;
        let input = UiInput {
            mouse: [50.0, 15.0],
            pressed: true,
            down: true,
            ..Default::default()
        };
        let mut ui = Ui::new(&mut list, 640.0, 480.0, &input, &mut drag);
        assert!(ui.button([0.0, 0.0, 100.0, 40.0], "A", true));
        // A click is consumed by the first widget only.
        assert!(!ui.button([0.0, 0.0, 100.0, 40.0], "B", true));
        let mut drag = None;
        let mut list = UiDrawList::new();
        let mut ui = Ui::new(&mut list, 640.0, 480.0, &input, &mut drag);
        // Scale 2: the knob is 16 px wide, so x=50 maps to (50 - 8) / (116 - 16).
        let v = ui.slider([0.0, 0.0, 116.0, 40.0], "S", 0.0).unwrap();
        assert!((v - 0.42).abs() < 1e-4, "{v}");
        assert!(ui.dragging());
    }

    #[test]
    fn facing_names() {
        assert_eq!(facing(0.0), "south (+Z)");
        assert_eq!(facing(90.0), "west (-X)");
        assert_eq!(facing(180.0), "north (-Z)");
        assert_eq!(facing(270.0), "east (+X)");
        assert_eq!(facing(359.0), "south (+Z)");
    }
}
