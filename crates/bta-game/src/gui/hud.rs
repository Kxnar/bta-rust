//! The in-game HUD: crosshair, hotbar, hearts, armor, air, the held-item name, the
//! info overlay and the F3 debug screen. Anchors follow BTA's `HudComponent` layouts.

use super::{
    BUTTON_TEXT, GuiContext, Ui, WHITE, block_name, draw_stack, sheets, short_world_type,
    stack_name,
};
use crate::app::yes_no;
use bta_assets::PreparedAssets;
use bta_render::UiSprite;
use bta_world::{BlockPos, Direction, Sim, Weather};
use std::time::Instant;

/// HUD state that outlives a frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct HudState {
    /// F3 debug overlay.
    pub(crate) show_f3: bool,
    /// `MusicToast`: `(title, artist, shown at)`.
    pub(super) music_toast: Option<(String, String, Instant)>,
    held_name: Option<(u16, Instant)>,
    option_feedback: Option<(String, Instant)>,
}

impl HudState {
    pub(crate) fn show_option_feedback(&mut self, text: String) {
        self.option_feedback = Some((text, Instant::now()));
    }

    pub(super) fn option_feedback(&self) -> Option<(&str, f32)> {
        let (text, at) = self.option_feedback.as_ref()?;
        let alpha = ((2.5 - at.elapsed().as_secs_f32()) / 0.5).clamp(0.0, 1.0);
        (alpha > 0.0).then_some((text.as_str(), alpha))
    }

    /// Opacity of the held-item name above the hotbar (2 s, then a short fade).
    pub(super) fn held_name_alpha(&mut self, sim: Option<&Sim>) -> f32 {
        let held = sim.and_then(|s| s.inventory.held()).map(|s| s.id);
        match (held, self.held_name) {
            (None, _) => {
                self.held_name = None;
                0.0
            }
            (Some(id), Some((cur, at))) if cur == id => {
                let t = at.elapsed().as_secs_f32();
                (1.0 - (t - 2.0) / 0.5).clamp(0.0, 1.0)
            }
            (Some(id), _) => {
                self.held_name = Some((id, Instant::now()));
                1.0
            }
        }
    }
}

/// `HudComponentHotbar` size: the 6 px page strip plus the 182 px `hotbar.png`.
pub(crate) const HOTBAR_SIZE: [f32; 2] = [187.0, 22.0];

/// Top-left of the BTA hotbar component: `LayoutAbsolute(0.5, 1.0, BOTTOM_CENTER)`,
/// i.e. `pad + (int)(0.5 * (w - 2 pad)) - (int)(187 * 0.5)` and `h - pad - 22`.
pub(crate) fn hotbar_origin(lw: f32, lh: f32, pad: f32) -> [f32; 2] {
    let x = pad + ((0.5 * (lw - 2.0 * pad)) as i32) as f32 - (HOTBAR_SIZE[0] * 0.5).floor();
    let y = pad + ((lh - 2.0 * pad) as i32) as f32 - HOTBAR_SIZE[1];
    [x, y]
}

/// `HudComponentCrosshair` (15x15, `LayoutAbsolute(0.5, 0.5, CENTER)`): top-left
/// `pad + (int)(0.5 * (w - 2 pad)) - (int)(15 * 0.5)` on each axis.
pub(crate) fn crosshair_origin(lw: f32, lh: f32, pad: f32) -> [f32; 2] {
    let axis = |v: f32| pad + ((0.5 * ((v as i32) as f32 - 2.0 * pad)) as i32) as f32 - 7.0;
    [axis(lw), axis(lh)]
}

/// `HudComponentDynamicTooltip` text top: `LayoutSnap(HOTBAR, ..., 0, -29)`, the
/// same in survival and creative.
pub(crate) fn held_tooltip_y(lh: f32, pad: f32) -> f32 {
    lh - pad - 57.0
}

/// `HudComponentHotbar`: the page strip index `((HotbarOffset + 27) % 36) / 9`.
pub(crate) fn hotbar_selector_index(offset: u8) -> u8 {
    ((offset % 36 + 27) % 36) / 9
}

/// BTA bubble counts `(full, popping)` for an air supply out of 300.
pub(crate) fn air_bubbles(air: i32) -> (i32, i32) {
    let ceil_div = |a: i32| (a * 10 + 299).div_euclid(300);
    let full = ceil_div(air - 2).max(0);
    let pop = (ceil_div(air) - full).max(0);
    (full, pop)
}

/// The crosshair remains visible in the first immersive mode.
pub(super) fn draw_crosshair(ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
    if crosshair_is_visible(ctx.config.immersive_mode, ctx.third_person)
        && ctx.sim.is_some_and(|sim| !sim.player.dead)
    {
        let [x, y, _, _] = super::hud_layout::Part::Crosshair.bounds(ctx.config, ui.lw, ui.lh);
        let s = ui.s;
        ui.list.crosshair_inverted(x * s, y * s, 15.0 * s);
    }
}

fn crosshair_is_visible(immersive: u8, third_person: bool) -> bool {
    immersive < 2 && !third_person
}

/// In-game HUD: hotbar, held item name, hearts, armor and air,
/// plus the F3 overlay when `show_f3` is set.
pub(super) fn draw_hud(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    held_alpha: f32,
    option_feedback: Option<(&str, f32)>,
    show_f3: bool,
) {
    let Some(sim) = ctx.sim else { return };
    let (lw, lh) = (ui.lw, ui.lh);
    use super::hud_layout::Part;
    let bounds = |part: Part| part.bounds(ctx.config, lw, lh);
    // HudComponentHotbar.drawOrientedBackgrounds: hotbar at +5, the page strip
    // `hotbar_selector<n>` with `n = ((HotbarOffset + 27) % 36) / 9` (3 for the
    // first page) and the selection.
    let [cx, hy, _, _] = bounds(Part::Hotbar);
    let hx = cx + 5.0;
    ui.sprite(UiSprite::Hotbar, hx, hy, 182.0, 22.0, WHITE);
    let strip = format!(
        "gui/sprites/hud/hotbar_selector{}.png",
        hotbar_selector_index(sim.inventory.hotbar_offset)
    );
    if let Some(strip) = sheets::pixel_sprite(ctx.assets, &strip) {
        ui.pixel_sprite(&strip, cx, hy, 1.0);
    }
    if let Some(locked) = sim.placement_rotation {
        let [x, y, _, _] = bounds(Part::RotationLock);
        let icons = rotation_icons(locked, [sim.player.yaw, sim.player.pitch]);
        draw_rotation_icons(ui, ctx, [x, y], icons);
    }
    let sel = f32::from(sim.inventory.selected.min(8));
    let carrying = sim.player.held_object.is_some();
    if carrying
        && let Some(locked) =
            sheets::pixel_sprite(ctx.assets, "gui/sprites/hud/hotbar_selection_locked.png")
    {
        ui.pixel_sprite(&locked, cx + 4.0 + sel * 20.0, hy - 1.0, 1.0);
    } else {
        ui.sprite(
            UiSprite::HotbarSelection,
            cx + 4.0 + sel * 20.0,
            hy - 1.0,
            24.0,
            24.0,
            if carrying { [230, 178, 98, 255] } else { WHITE },
        );
    }
    for (i, slot) in sim.inventory.hotbar().iter().enumerate() {
        if let Some(it) = *slot {
            draw_stack(ui, ctx, it, cx + 8.0 + i as f32 * 20.0, hy + 3.0);
        }
    }
    let survival = !sim.player.creative;
    if survival {
        let p = &sim.player;
        let [hearts_x, hearts_y, _, _] = bounds(Part::Hearts);
        let show_regen = ctx.config.option_switch("food_health_regen_overlay", true);
        for i in 0..10 {
            let x = hearts_x + i as f32 * 8.0;
            // Hearts shake at low health (GuiIngame uses a per-tick random).
            let jitter = if p.health <= 4 {
                ((sim.ticks as i64 * 312_871 + i as i64 * 7).rem_euclid(3) - 1) as f32
            } else {
                0.0
            };
            let y = hearts_y + jitter;
            ui.sprite(UiSprite::HeartContainer, x, y, 9.0, 9.0, WHITE);
            let n = i * 2 + 1;
            if n < p.health {
                ui.sprite(UiSprite::HeartFull, x, y, 9.0, 9.0, WHITE);
            } else if n == p.health {
                ui.sprite(UiSprite::HeartHalf, x, y, 9.0, 9.0, WHITE);
            }
            // Queued food healing: preview hearts up to `health + queued`.
            let goal = (p.health + p.queued_healing()).min(20);
            let queued = |hp: i32| show_regen && hp > p.health && hp <= goal;
            let name = match (queued(n), queued(n + 1)) {
                (true, true) => Some("full"),
                (false, true) => Some("half_right"),
                (true, false) => Some("half"),
                _ => None,
            };
            if let Some(name) = name {
                let rel = format!("gui/sprites/hud/heart/survival/preview/{name}.png");
                if let Some(spr) = sheets::pixel_sprite(ctx.assets, &rel) {
                    ui.pixel_sprite(&spr, x, y, 1.0);
                }
            }
        }
        if p.armor_points > 0 {
            let [x, y, _, _] = bounds(Part::Armor);
            for i in 0..10 {
                let n = i * 2 + 1;
                let sprite = if n < p.armor_points {
                    UiSprite::ArmorFull
                } else if n == p.armor_points {
                    UiSprite::ArmorHalf
                } else {
                    UiSprite::ArmorEmpty
                };
                ui.sprite(sprite, x + i as f32 * 8.0, y, 9.0, 9.0, WHITE);
            }
        }
        if p.air_supply < 300 {
            let (full, pop) = air_bubbles(p.air_supply);
            let [x0, y, _, _] = bounds(Part::Oxygen);
            for i in 0..(full + pop).min(10) {
                let sprite = if i < full {
                    UiSprite::AirFull
                } else {
                    UiSprite::AirPop
                };
                ui.sprite(sprite, x0 + i as f32 * 8.0, y, 9.0, 9.0, WHITE);
            }
        }
    }
    let alpha = if carrying { 1.0 } else { held_alpha };
    if let Some((text, alpha)) = option_feedback {
        let [x, y, w, _] = bounds(Part::HeldName);
        ui.centered(x + w / 2.0, y, text, [255, 255, 255, (alpha * 255.0) as u8]);
    } else if alpha > 0.0
        && let Some(it) = sim.displayed_item()
    {
        let name = stack_name(ctx.assets, it.id, it.meta);
        let [x, y, w, _] = bounds(Part::HeldName);
        let a = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
        ui.centered(x + w / 2.0, y, &name, [255, 255, 255, a]);
    }
    if show_f3 {
        draw_f3(ui, ctx, sim);
    } else {
        draw_info_overlay(ui, ctx, sim);
    }
    if super::options::developer_mode(ctx.config) {
        let [x, y, w, _] = bounds(Part::Log);
        for (i, line) in super::console::recent(6).iter().enumerate() {
            let line = ui.ellipsize(line, w);
            ui.text(x, y + i as f32 * 10.0, &line, WHITE);
        }
    }
    if super::options::subtitles_enabled(ctx.config) && !ctx.subtitles.is_empty() {
        draw_subtitles(ui, ctx, ctx.subtitles, 255);
    }
}

fn rotation_icons(
    [locked_yaw, locked_pitch]: [f32; 2],
    [yaw, pitch]: [f32; 2],
) -> [&'static str; 2] {
    use Direction::*;
    let yaw_index = |yaw: f32| (-f64::from(yaw) / 90.0 + 0.5).floor().rem_euclid(4.0) as usize;
    let main = if locked_pitch < -45.0 {
        match pitch {
            p if p < -45.0 => South,
            p if p > 45.0 => North,
            _ => Down,
        }
    } else if locked_pitch > 45.0 {
        match pitch {
            p if p < -45.0 => North,
            p if p > 45.0 => South,
            _ => Up,
        }
    } else {
        let locked_horizontal = (6 - yaw_index(locked_yaw)) % 4;
        let view_quarter_turns = (4 - yaw_index(yaw)) % 4;
        let relative = (locked_horizontal + 4 - view_quarter_turns) % 4;
        match (Direction::HORIZONTAL[relative], pitch) {
            (South, p) if p < -45.0 => Up,
            (North, p) if p < -45.0 => Down,
            (South, p) if p > 45.0 => Down,
            (North, p) if p > 45.0 => Up,
            (dir, _) => dir,
        }
    };
    [
        ["down", "up", "back", "front", "left", "right"][main as usize],
        if locked_pitch.is_sign_negative() {
            "upper"
        } else {
            "downer"
        },
    ]
}

pub(super) fn draw_rotation_icons(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    [x, y]: [f32; 2],
    [main, vertical]: [&str; 2],
) {
    let mode = ctx.config.option_value("rotation_overlay_mode", 0.0) as u8;
    let style = if mode.is_multiple_of(2) {
        "cube"
    } else {
        "arrow"
    };
    for (icon, [x, y]) in [(main, [x, y]), (vertical, [x + 16.0, y + 4.0])] {
        let path = format!("gui/sprites/hud/rotation/{style}_{icon}.png");
        if let Some(sprite) = sheets::pixel_sprite(ctx.assets, &path) {
            ui.pixel_sprite(&sprite, x, y, 1.0);
        }
    }
}

pub(super) fn draw_subtitles(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    subtitles: &[bta_audio::Subtitle],
    opacity: u8,
) {
    // HudComponents.SUBTITLES is a 100x50 box with its bottom right at (1, 0.75).
    // drawChat uses five rows at most and defaults to right and bottom alignment.
    const ROW_HEIGHT: f32 = 9.0;
    const MAX_ROWS: usize = 5;
    let entries = &subtitles[..subtitles.len().min(MAX_ROWS)];
    let lang = &ctx.assets.lang;
    let left = ui.width("<");
    let right = ui.width(">");
    let widest = entries
        .iter()
        .map(|entry| ui.width(lang.translate(&entry.key)))
        .fold(0.0, f32::max);
    let width = widest + left + right + 6.0;
    let [x, y, box_width, box_height] = super::options::subtitle_bounds(ctx.config, ui.lw, ui.lh);
    let [horizontal, vertical] = super::options::subtitle_alignment(ctx.config);
    let x = x + ((box_width - width).max(0.0) * horizontal).round();
    let y = y + ((box_height - ROW_HEIGHT * entries.len() as f32).max(0.0) * vertical).round();
    let now = Instant::now();
    let player = ctx.sim.map(|sim| &sim.player);
    for (idx, entry) in entries.iter().enumerate() {
        let alpha = entry.alpha(now).min(opacity);
        if alpha == 0 {
            continue;
        }
        let y = y + (entries.len() - 1 - idx) as f32 * ROW_HEIGHT;
        let color = [255, 255, 255, alpha];
        ui.fill([x, y - 1.0, width, ROW_HEIGHT], [0, 0, 0, alpha / 2]);
        ui.centered(
            x + (width / 2.0).trunc(),
            y,
            lang.translate(&entry.key),
            color,
        );
        match player.and_then(|p| entry.arrow(p.position.x, p.position.z, p.yaw)) {
            Some("<") => ui.text_flat(x + 1.0, y, "<", color),
            Some(">") => ui.text_flat(x + width - right - 1.0, y, ">", color),
            _ => {}
        }
    }
}

fn draw_f3(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, sim: &Sim) {
    let p = sim.player.position;
    let eye = sim.player.eye();
    let block = |v: glam::DVec3| BlockPos {
        x: v.x.floor() as i32,
        y: v.y.floor() as i32,
        z: v.z.floor() as i32,
    };
    let (bp, ebp) = (block(p), block(eye));
    let light = sim.world.packed_light(ebp);
    let t = sim.seasons.time;
    let mut left = vec![format!(
        "BTA-Rust {} (Better than Adventure! 8.0.1)",
        env!("CARGO_PKG_VERSION")
    )];
    if let Some(d) = ctx.debug {
        left.push(format!(
            "{:.0} fps ({:.2} ms, p95 {:.2}, p99 {:.2})",
            d.fps, d.median_ms, d.p95_ms, d.p99_ms
        ));
        left.push(format!(
            "C: {}/{} sections, {} quads, {} jobs",
            d.drawn_sections, d.resident_sections, d.drawn_quads, d.mesh_jobs
        ));
        left.push(format!(
            "Chunks: {} loaded, {} streaming, RD {}",
            d.chunks_loaded, d.chunks_in_flight, d.render_distance
        ));
    }
    left.push(String::new());
    left.push(format!("XYZ: {:.3} / {:.5} / {:.3}", p.x, p.y, p.z));
    left.push(format!("Block: {} {} {}", bp.x, bp.y, bp.z));
    left.push(format!(
        "Chunk: {} {} {} in {} {} {}",
        bp.x & 15,
        bp.y & 15,
        bp.z & 15,
        bp.x >> 4,
        bp.y >> 4,
        bp.z >> 4
    ));
    left.push(format!(
        "Facing: {} ({:.1} / {:.1})",
        facing(sim.player.yaw),
        sim.player.yaw,
        sim.player.pitch
    ));
    left.push(format!(
        "Biome: {}",
        biome_at(sim, bp).unwrap_or_else(|| "?".into())
    ));
    left.push(format!(
        "Season: {:?} ({:.0}%), day {}",
        sim.seasons.season(),
        sim.seasons.progress() * 100.0,
        t.div_euclid(24000)
    ));
    left.push(format!("Time: {}", t.rem_euclid(24000)));
    left.push(format!(
        "Light: {} ({} sky, {} block)",
        (light >> 4).max(light & 15),
        light >> 4,
        light & 15
    ));
    left.push(format!(
        "Mode: {}{}",
        if sim.player.creative {
            "creative"
        } else {
            "survival"
        },
        if sim.player.flying { ", flying" } else { "" }
    ));
    if let Some(hit) = sim.target() {
        left.push(format!(
            "Looking at: {} {} {} ({:?})",
            hit.pos.x, hit.pos.y, hit.pos.z, hit.face
        ));
        left.push(format!(
            "{} ({}:{})",
            block_name(ctx.assets, sim.world.block(hit.pos)),
            sim.world.block(hit.pos),
            sim.world.meta(hit.pos)
        ));
    }
    let info = ctx.info;
    let mut right = vec![
        format!("Rust {} / wgpu", info.backend),
        format!("GPU: {}", info.gpu_name),
        info.driver.clone(),
        format!(
            "MDI {}, count {}, cull {}",
            yes_no(info.mdi),
            yes_no(info.mdi_count),
            yes_no(info.gpu_culling)
        ),
    ];
    if let Some(d) = ctx.debug {
        right.push(format!("Mem: {:.0} MiB", d.rss_mib));
    }
    right.push(format!("Ticks: {}", sim.ticks));
    right.retain(|l| !l.is_empty());

    // Lay out in device pixels at the largest text scale where both columns fit
    // side by side; otherwise stack the right column under the left one.
    let lws: Vec<f32> = left.iter().map(|l| ui.width(l)).collect();
    let rws: Vec<f32> = right.iter().map(|l| ui.width(l)).collect();
    let max_l = lws.iter().copied().fold(0.0, f32::max);
    let max_r = rws.iter().copied().fold(0.0, f32::max);
    let fits = |fs: f32| (max_l + max_r + 8.0) * fs <= ui.w;
    let mut fs = ui.s;
    while fs > 1.0 && !fits(fs) {
        fs -= 1.0;
    }
    let side_by_side = fits(fs);
    let line = 9.0 * fs;
    let bg = [0x50, 0x50, 0x50, 0x90];
    let mut draw = |l: &str, w: f32, x: f32, y: f32| {
        ui.list.rect([x - fs, y - fs, w * fs + 2.0 * fs, line], bg);
        ui.list.text([x, y], l, fs, BUTTON_TEXT);
    };
    for (i, (l, w)) in left.iter().zip(&lws).enumerate() {
        if !l.is_empty() {
            draw(l, *w, 2.0 * fs, 2.0 * fs + i as f32 * line);
        }
    }
    let right_y0 = if side_by_side {
        2.0 * fs
    } else {
        2.0 * fs + (left.len() as f32 + 1.0) * line
    };
    let screen_w = ui.w;
    for (i, (l, w)) in right.iter().zip(&rws).enumerate() {
        let x = if side_by_side {
            screen_w - w * fs - 2.0 * fs
        } else {
            2.0 * fs
        };
        draw(l, *w, x, right_y0 + i as f32 * line);
    }
}

fn facing(yaw: f32) -> &'static str {
    match (((yaw.rem_euclid(360.0) + 45.0) / 90.0) as i32) % 4 {
        0 => "south (+Z)",
        1 => "west (-X)",
        2 => "north (-Z)",
        _ => "east (+X)",
    }
}

fn biome_key_at(sim: &Sim, p: BlockPos) -> Option<String> {
    let sp = bta_world::SectionPos {
        x: p.x >> 4,
        y: p.y.clamp(0, 255) >> 4,
        z: p.z >> 4,
    };
    let n = sim.world.snapshot_section_3x3(sp)?;
    let (s, ly) = match n.sections[13].as_ref() {
        Some(s) => (s.clone(), (p.y.clamp(0, 255) & 15) as usize),
        None => {
            // Upper empty air sections are pruned; Overworld biomes match column section 0.
            let base = sim.world.snapshot_section_3x3(bta_world::SectionPos {
                x: sp.x,
                y: 0,
                z: sp.z,
            })?;
            (base.sections[13].as_ref()?.clone(), 0)
        }
    };
    let id = s.get_biome((p.x & 15) as usize, ly, (p.z & 15) as usize);
    n.biome_registry
        .iter()
        .find(|(_, v)| **v == i32::from(id))
        .map(|(k, _)| k.clone())
}

fn biome_at(sim: &Sim, p: BlockPos) -> Option<String> {
    biome_key_at(sim, p).map(|k| short_world_type(&k).to_string())
}

fn biome_display_name(sim: &Sim, assets: &PreparedAssets, p: BlockPos) -> Option<String> {
    let key = biome_key_at(sim, p)?;
    if let Some(def) = assets
        .registry
        .biomes
        .iter()
        .find(|b| b.registry_key == key)
        && let Some(label) = assets.lang.get(&def.translation_key)
    {
        return Some(label.to_string());
    }
    let short = short_world_type(&key);
    let tail = short.rsplit('.').next().unwrap_or(short);
    Some(
        tail.split('_')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                match c.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

pub(super) fn has_item_containing(sim: &Sim, assets: &PreparedAssets, needle: &str) -> bool {
    sim.inventory.slots.iter().flatten().any(|st| {
        assets
            .registry
            .items
            .iter()
            .find(|i| i.id == st.id)
            .is_some_and(|i| i.namespace_id.contains(needle))
    })
}

fn format_floor10(v: f64) -> String {
    let scaled = (v * 10.0).trunc() / 10.0;
    format!("{scaled:.1}")
}

fn weather_label_key(weather: Weather, default: Weather) -> Option<&'static str> {
    if weather == default {
        return None;
    }
    Some(match weather {
        Weather::Clear => "weather.overworld.clear.name",
        Weather::Rain => "weather.overworld.rain.name",
        Weather::Snow => "weather.overworld.snow.name",
        Weather::Storm => "weather.overworld.storm.name",
        Weather::Fog => "weather.overworld.fog.name",
        Weather::HellClear => "weather.overworld.hell.clear.name",
        Weather::WoodsClear => "weather.overworld.woods.clear.name",
        Weather::WinterSnow => "weather.overworld.winter.snow.name",
        Weather::BloodRain => "weather.overworld.rain.blood.name",
        Weather::Nether => return None,
    })
}

/// BTA `HudComponentInfoOverlay`: top-left coords, direction, time, season, weather, biome.
/// In Creative all lines show; in Survival Compass/Clock/Calendar gate their sections.
fn draw_info_overlay(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, sim: &Sim) {
    let creative = sim.player.creative;
    let show_compass = creative || has_item_containing(sim, ctx.assets, "tool_compass");
    let show_clock = creative || has_item_containing(sim, ctx.assets, "tool_clock");
    let show_calendar = creative || has_item_containing(sim, ctx.assets, "tool_calendar");
    let mode = ctx.config.option_value("overlay_mode", 0.0) as u8;
    let mut lines = Vec::with_capacity(11);
    let color = |rgb| if mode == 2 { rgb } else { WHITE };
    // `VERSION_IN_OVERLAY`: `"Better than Adventure!" + TextFormatting.WHITE +
    // Global.VERSION`, then `FPS_IN_OVERLAY`: `Minecraft.lingDebugFPS` (`"<n> fps"`).
    if ctx.config.option_switch("show_version", false) {
        lines.push((
            "Better than Adventure! 8.0.1".into(),
            color([255, 255, 96, 255]),
        ));
    }
    if ctx.config.option_switch("show_fps", false) {
        let fps = ctx.debug.map_or(0.0, |d| d.fps);
        lines.push((format!("{} fps", fps.round() as i64), WHITE));
    }
    let p = sim.player.position;
    let on = ctx.config.overlays;
    if show_compass && on[0] {
        let [x, y, z] = p.to_array().map(format_floor10);
        if mode == 0 {
            lines.push((format!("x: {x} y: {y} z: {z}"), WHITE));
        } else {
            lines.extend([
                (format!("x: {x}"), color([255, 128, 128, 255])),
                (format!("y: {y}"), color([128, 255, 128, 255])),
                (format!("z: {z}"), color([128, 128, 255, 255])),
            ]);
        }
    }
    if show_compass && on[1] {
        let dir = ["North", "East", "South", "West"]
            [((sim.player.yaw * 4.0 / 360.0 + 0.5).floor() as i32 + 2).rem_euclid(4) as usize];
        lines.push((dir.into(), WHITE));
    }
    if show_clock && on[2] {
        let t = sim.seasons.time;
        let ticks = t.rem_euclid(24000);
        let hours = (ticks / 1000 + 6) % 24;
        let mins = ((ticks % 1000) * 60) / 1000;
        let day = t.div_euclid(24000);
        let day_unit = ctx.assets.lang.translate("unit.day");
        let clock = color([255, 255, 128, 255]);
        if mode == 0 {
            lines.push((format!("{hours}:{mins:02} {day_unit} {day}"), clock));
        } else {
            lines.push((format!("{hours}:{mins:02}"), clock));
            lines.push((format!("{day_unit} {day}"), clock));
        }
    }
    if show_calendar && on[3] {
        let season = match sim.seasons.season() {
            bta_world::seasons::Season::Spring => "Spring",
            bta_world::seasons::Season::Summer => "Summer",
            bta_world::seasons::Season::Fall => "Fall",
            bta_world::seasons::Season::Winter => "Winter",
        };
        lines.push((season.into(), color([128, 255, 255, 255])));
    }
    if show_calendar && on[5] {
        let default = Weather::default_for(sim.world.generator.world_type);
        if let Some(key) = weather_label_key(sim.weather().current, default) {
            lines.push((
                ctx.assets.lang.translate(key).to_owned(),
                color([255, 128, 255, 255]),
            ));
        }
    }
    if show_calendar && on[4] {
        let bp = BlockPos {
            x: p.x.floor() as i32,
            y: p.y.floor() as i32,
            z: p.z.floor() as i32,
        };
        if let Some(biome) = biome_display_name(sim, ctx.assets, bp) {
            lines.push((biome, WHITE));
        }
    }
    // LayoutAbsolute(0, 0, TOP_LEFT) at SCREEN_PADDING, text inset by two pixels.
    let [x, y, _, _] = super::hud_layout::Part::Info.bounds(ctx.config, ui.lw, ui.lh);
    for (i, (line, color)) in lines.iter().enumerate() {
        ui.text(x + 2.0, y + 2.0 + i as f32 * 10.0, line, *color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_overlay_uses_localization_and_skips_the_world_default() {
        assert_eq!(weather_label_key(Weather::Clear, Weather::Clear), None);
        assert_eq!(
            weather_label_key(Weather::HellClear, Weather::HellClear),
            None
        );
        assert_eq!(
            weather_label_key(Weather::BloodRain, Weather::HellClear),
            Some("weather.overworld.rain.blood.name")
        );
    }

    #[test]
    fn crosshair_follows_camera_and_immersive_mode() {
        assert!(crosshair_is_visible(0, false));
        assert!(crosshair_is_visible(1, false));
        assert!(!crosshair_is_visible(2, false));
        for immersive in 0..3 {
            assert!(!crosshair_is_visible(immersive, true));
        }
    }

    #[test]
    fn air_bubble_counts() {
        assert_eq!(air_bubbles(300), (10, 0));
        assert_eq!(air_bubbles(299), (10, 0));
        assert_eq!(air_bubbles(150), (5, 0));
        assert_eq!(air_bubbles(152), (5, 1));
        assert_eq!(air_bubbles(0), (0, 0));
        assert_eq!(air_bubbles(-10), (0, 0));
    }

    #[test]
    fn facing_names() {
        assert_eq!(facing(0.0), "south (+Z)");
        assert_eq!(facing(90.0), "west (-X)");
        assert_eq!(facing(180.0), "north (-Z)");
        assert_eq!(facing(270.0), "east (+X)");
        assert_eq!(facing(359.0), "south (+Z)");
    }

    #[test]
    fn hud_anchors_match_java_layouts() {
        assert_eq!(hotbar_selector_index(0), 3);
        assert_eq!(hotbar_selector_index(9), 0);
        assert_eq!(hotbar_selector_index(27), 2);
        // Measured from the Java BTA 8.0.1 flat_hud capture: component at (120, 216).
        assert_eq!(hotbar_origin(427.0, 240.0, 2.0), [120.0, 216.0]);
        assert_eq!(hotbar_origin(427.0, 240.0, 15.0), [120.0, 203.0]);
        // 1280x720 at GUI scale 3: the 15x15 crosshair at int(0.5 * w) - 7.
        assert_eq!(crosshair_origin(427.0, 240.0, 2.0), [206.0, 113.0]);
        assert_eq!(crosshair_origin(426.0, 240.0, 15.0), [206.0, 113.0]);
        // The held-item tooltip snaps 29 px above the hotbar top (h - 22 - 29 - 8).
        assert_eq!(held_tooltip_y(240.0, 2.0), 181.0);
        // `drawStringCentered`: `x - width / 2` in ints (floors both parts).
        use super::super::centered_left;
        assert_eq!(centered_left(213.5, 41.0), 193.0);
        assert_eq!(centered_left(213.0, 40.0), 193.0);
        assert_eq!(centered_left(10.9, 3.0), 9.0);
    }
}
