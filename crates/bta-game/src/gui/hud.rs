//! The in-game HUD: crosshair, hotbar, hearts, armor, air, the held-item name, the
//! info overlay and the F3 debug screen. Anchors follow BTA's `HudComponent` layouts.

use super::{GuiContext, Ui, WHITE, draw_stack, sheets, short_world_type, stack_name};
use bta_assets::PreparedAssets;
use bta_render::UiSprite;
use bta_world::{BlockPos, Direction, InputCommand, Sim, Weather};
use std::time::Instant;

/// HUD state that outlives a frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct HudState {
    /// F3 debug overlay.
    pub(crate) show_f3: bool,
    pub(super) hotbar_swap: HotbarSwap,
    tooltip: Tooltip,
}

/// `Minecraft.hotbarSwapAnimationProgress` (HUD-08): 3 after advancing a hotbar row and
/// -3 after going back, stepping to 0 once per tick.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HotbarSwap {
    ticks: i8,
    partial: f32,
}

impl HotbarSwap {
    /// The rows to draw as `(HotbarOffset delta, y offset)`, back to front.
    fn rows(self) -> [Option<(u8, f32)>; 2] {
        let progress = f32::from(self.ticks);
        match self.ticks {
            0 => [None, Some((0, 0.0))],
            1.. => {
                let y = (22.0 * (progress - self.partial) / 3.0).trunc();
                [Some((27, y - 22.0)), Some((0, y))]
            }
            _ => {
                let y = (22.0 * (progress + self.partial) / 3.0).trunc();
                [Some((9, y + 22.0)), Some((0, y))]
            }
        }
    }
}

/// `HudComponentDynamicTooltip` timers: 2.5 s shown, the last 0.5 s fading.
const TOOLTIP_DISPLAY: f32 = 2.5;
const TOOLTIP_FADE: f32 = 0.5;

/// An item's label text, color and tile-entity flag.
type ItemLabel = (String, [u8; 3], bool);

/// `HudComponentDynamicTooltip`'s fields.
#[derive(Clone, Debug)]
struct Tooltip {
    last_id: i32,
    last_slot: i32,
    item: Option<ItemLabel>,
    item_time: f32,
    system: Option<(String, [u8; 3])>,
    system_time: f32,
    last_frame: Option<Instant>,
}

impl Default for Tooltip {
    fn default() -> Self {
        Self {
            last_id: -1,
            last_slot: -1,
            item: None,
            item_time: 0.0,
            system: None,
            system_time: 0.0,
            last_frame: None,
        }
    }
}

/// What the tooltip draws this frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TooltipDraw {
    pub(super) text: String,
    pub(super) color: [u8; 3],
    pub(super) alpha: u8,
    /// A tile-entity item: a magenta " \u{2022}" follows the name.
    pub(super) bullet: bool,
}

impl Tooltip {
    /// `HudComponentDynamicTooltip.render`'s state update; `delta` is `Time.delta`
    /// in seconds and does not run while the game is paused.
    fn update(
        &mut self,
        held: Option<(i32, i32, Option<ItemLabel>)>,
        delta: f32,
        paused: bool,
    ) -> Option<TooltipDraw> {
        if let Some((id, slot, item)) = held
            && (id != self.last_id || slot != self.last_slot)
        {
            self.item = item;
            self.item_time = TOOLTIP_DISPLAY;
            self.last_id = id;
            self.last_slot = slot;
            self.system_time = 0.0;
        }
        if !paused {
            if self.system_time > 0.0 {
                self.system_time -= delta;
            }
            if self.item_time > 0.0 {
                self.item_time -= delta;
            }
        }
        let (text, color, time, bullet) =
            if let (Some((text, color)), true) = (&self.system, self.system_time > 0.0) {
                (text, *color, self.system_time, false)
            } else if let (Some((text, color, nbt)), true) = (&self.item, self.item_time > 0.0) {
                (text, *color, self.item_time, *nbt)
            } else {
                return None;
            };
        let alpha = if time < TOOLTIP_FADE {
            time / TOOLTIP_FADE
        } else {
            1.0
        };
        let alpha = (f64::from(alpha) * 255.0) as u8;
        (alpha >= 1).then(|| TooltipDraw {
            text: text.clone(),
            color,
            alpha,
            bullet,
        })
    }
}

impl HudState {
    /// `Minecraft.runTick`: step the hotbar swap, then handle this tick's row keys.
    pub(crate) fn tick_hotbar_swap(&mut self, commands: &[InputCommand], locked: bool) {
        let swap = &mut self.hotbar_swap;
        swap.ticks -= swap.ticks.signum();
        for command in commands {
            if let InputCommand::CycleHotbarRow { reverse } = command
                && !locked
            {
                swap.ticks = if *reverse { -3 } else { 3 };
            }
        }
    }

    pub(crate) fn set_partial_tick(&mut self, partial: f32) {
        self.hotbar_swap.partial = partial.clamp(0.0, 1.0);
    }

    /// `HudComponentDynamicTooltip.setString`: a system message that replaces the
    /// item name for 2.5 seconds.
    pub(crate) fn show_option_feedback(&mut self, text: String) {
        self.tooltip.system = Some((text, [255, 255, 255]));
        self.tooltip.system_time = TOOLTIP_DISPLAY;
    }

    /// Advance and read the tooltip; called only on frames that draw the HUD.
    pub(super) fn tooltip(
        &mut self,
        ctx: &GuiContext<'_>,
        sim: &Sim,
        paused: bool,
    ) -> Option<TooltipDraw> {
        let now = Instant::now();
        let delta = self
            .tooltip
            .last_frame
            .replace(now)
            .map_or(0.0, |at| now.duration_since(at).as_secs_f32().min(0.25));
        let slot = i32::from(sim.inventory.hotbar_offset) + i32::from(sim.inventory.selected);
        let stack = sim.inventory.held();
        let id = stack.map_or(-1, |s| i32::from(s.id));
        let item = if id != self.tooltip.last_id || slot != self.tooltip.last_slot {
            stack.map(|it| {
                let (color, nbt) = tooltip_style(ctx.assets, &it);
                (stack_name(ctx.assets, it), color, nbt)
            })
        } else {
            None
        };
        let held = Some((id, slot, item));
        self.tooltip.update(held, delta, paused)
    }
}

/// `ItemStack.getDisplayColor` (`overrideColor` then `color` in the stack tag) and
/// whether the tag holds `tileEntityData`.
fn tooltip_style(assets: &PreparedAssets, stack: &bta_world::ItemStack) -> ([u8; 3], bool) {
    use bta_core::nbt::NbtTag;
    let data = stack.data.get();
    let color = match (data.get("overrideColor"), data.get("color")) {
        (Some(NbtTag::Byte(over)), Some(NbtTag::Byte(c))) if *over != 0 => {
            usize::from(*c as u8).min(15)
        }
        _ => 0,
    };
    let [r, g, b, _] = assets.chat_colors[color];
    ([r, g, b], data.contains_key("tileEntityData"))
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

/// `HudComponentHealthBar`: `heartsFlashTime / 3 % 2 == 1`, only from ten ticks up.
pub(crate) fn heart_flash(hearts_flash_time: u32) -> bool {
    hearts_flash_time >= 10 && hearts_flash_time / 3 % 2 == 1
}

/// The `preview/<name>` overlay for heart `n` (`i * 2 + 1`) of a bar at `health` with
/// `healing` points of food in reach.
pub(crate) fn healing_preview(n: i32, health: i32, healing: i32) -> Option<&'static str> {
    if healing <= 0 || n < health {
        None
    } else if n == health {
        Some("half_right")
    } else if n < health + healing {
        Some("full")
    } else if n == health + healing {
        Some("half")
    } else {
        None
    }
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
/// Hide the info overlay when the F3 screen is enabled.
pub(super) fn draw_hud(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    tooltip: Option<TooltipDraw>,
    show_f3: bool,
    swap: HotbarSwap,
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
    if swap.ticks != 0 {
        ui.list
            .scissor(Some([cx + 8.0, hy + 3.0, 176.0, 16.0].map(|v| v * ui.s)));
    }
    for (delta, dy) in swap.rows().into_iter().flatten() {
        let row = usize::from(sim.inventory.hotbar_offset + delta) % 36;
        for i in 0..9 {
            if let Some(it) = sim.inventory.slots[row + i] {
                draw_stack(ui, ctx, it, cx + 8.0 + i as f32 * 20.0, hy + 3.0 + dy);
            }
        }
    }
    if swap.ticks != 0 {
        ui.list.scissor(None);
    }
    // HudComponentHealthBar.isVisible: hidden for invulnerable game modes.
    let survival = !sim.player.gamemode.invulnerable();
    // HUD-01/02/04: each snapped widget collapses onto an invisible parent.
    let worn: [Option<ArmorWidget>; 4] = std::array::from_fn(|slot| armor_widget(sim, slot));
    let vehicle = sim.vehicle_health();
    let under_liquid = survival && sim.head_under_water_or_acid();
    let fire_bar = if survival { sim.player.fire_bar() } else { 0 };
    let live = super::hud_layout::Live {
        hearts: survival,
        vehicle: vehicle.is_some(),
        oxygen: under_liquid,
        fire: sim.player.is_burning() && survival,
        armor: worn.map(|piece| piece.is_some()),
    };
    let bounds = |part: Part| part.bounds_live(ctx.config, lw, lh, &live);
    if survival {
        let p = &sim.player;
        // `styleFolder`: Hardcore hearts use their own sprites.
        let style = if p.gamemode == bta_world::Gamemode::Hardcore {
            "hardcore"
        } else {
            "survival"
        };
        let [hearts_x, hearts_y, _, _] = bounds(Part::Hearts);
        let show_regen = ctx.config.option_switch("food_health_regen_overlay", true);
        let healing = if show_regen {
            sim.potential_healing()
        } else {
            0
        };
        let pixel = |rel: String| sheets::pixel_sprite(ctx.assets, &rel);
        let flash = heart_flash(p.hearts_flash_time());
        let mut jitter = bta_core::rng::JavaRandom::new(sim.ticks as i64 * 312_871);
        for i in 0..10 {
            let x = hearts_x + i as f32 * 8.0;
            // HudComponentHealthBar: one `nextInt(2)` per heart at four health or less.
            let shake = if p.health <= 4 {
                jitter.next_int_bounded(2) as f32
            } else {
                0.0
            };
            let y = hearts_y + shake;
            if flash {
                if let Some(spr) = pixel("gui/sprites/hud/heart/container_blinking.png".into()) {
                    ui.pixel_sprite(&spr, x, y, 1.0);
                }
            } else {
                ui.sprite(UiSprite::HeartContainer, x, y, 9.0, 9.0, WHITE);
            }
            let n = i * 2 + 1;
            // The previous health blinks while the hurt window is on.
            if flash {
                let name = if n < p.prev_health {
                    Some("full_blinking")
                } else if n == p.prev_health {
                    Some("half_blinking")
                } else {
                    None
                };
                if let Some(spr) =
                    name.and_then(|name| pixel(format!("gui/sprites/hud/heart/{style}/{name}.png")))
                {
                    ui.pixel_sprite(&spr, x, y, 1.0);
                }
            }
            let heart = if n < p.health {
                Some((UiSprite::HeartFull, "full"))
            } else if n == p.health {
                Some((UiSprite::HeartHalf, "half"))
            } else {
                None
            };
            if let Some((sprite, name)) = heart {
                if style == "survival" {
                    ui.sprite(sprite, x, y, 9.0, 9.0, WHITE);
                } else if let Some(spr) = pixel(format!("gui/sprites/hud/heart/{style}/{name}.png"))
                {
                    ui.pixel_sprite(&spr, x, y, 1.0);
                }
            }
            if let Some(name) = healing_preview(n, p.health, healing)
                && let Some(spr) =
                    pixel(format!("gui/sprites/hud/heart/{style}/preview/{name}.png"))
            {
                ui.pixel_sprite(&spr, x, y, 1.0);
            }
        }
    }
    if let Some((health, max, flash)) = vehicle {
        let [x, y, _, _] = bounds(Part::Vehicle);
        draw_vehicle_bar(ui, ctx, [x, y], sim.ticks, health, max, flash);
    }
    for (slot, piece) in worn.iter().enumerate() {
        if let Some(piece) = piece {
            // `HumanArmorShape` order is head, chest, legs, boots.
            let part = [Part::Helmet, Part::Chestplate, Part::Leggings, Part::Boots][slot];
            let [x, y, _, _] = bounds(part);
            draw_armor_widget(ui, ctx, [x, y], slot, piece, sim.ticks);
        }
    }
    if under_liquid {
        // HudComponentOxygenBar: shown only with the head under water or acid.
        let (full, pop) = air_bubbles(sim.player.air_supply);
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
    if fire_bar > 0 {
        let [x0, y, _, _] = bounds(Part::Fire);
        if let Some(spr) = sheets::pixel_sprite(ctx.assets, "gui/sprites/hud/fire.png") {
            for i in 0..fire_bar / 2 {
                ui.pixel_sprite(&spr, x0 + i as f32 * 8.0, y, 1.0);
            }
        }
    }
    if let Some(tip) = tooltip {
        let [x, y, w, _] = bounds(Part::HeldName);
        let a = tip.alpha;
        let color = [tip.color[0], tip.color[1], tip.color[2], a];
        if tip.bullet {
            // The component is as wide as the name plus the bullet, so both center.
            let name = ui.width(&tip.text);
            let total = name + ui.width(" \u{2022}");
            let left = x + w / 2.0 - (total / 2.0).floor();
            ui.text(left, y, &tip.text, color);
            // `TextFormatting.MAGENTA` is chat code 2.
            let [r, g, b, _] = ctx.assets.chat_colors[2];
            ui.text(left + name, y, " \u{2022}", [r, g, b, a]);
        } else {
            ui.centered(x + w / 2.0, y, &tip.text, color);
        }
    }
    if !show_f3 {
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

/// `HudComponentArmorBar.ArmorState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArmorState {
    Half,
    Full,
    Infinite,
}

/// One worn piece as `HudComponentArmorBar` shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ArmorWidget {
    pub(crate) id: u16,
    pub(crate) state: ArmorState,
    pub(crate) current: f64,
    pub(crate) max: f64,
}

/// `ArmorState.calculate`: `None` is `EMPTY`, which hides the widget by default
/// (`HIDE_*_BAR` is `WHEN_NOT_WEARING`).
pub(crate) fn armor_state(max: i32, damage: i32) -> Option<ArmorState> {
    if max <= 0 {
        return Some(ArmorState::Infinite);
    }
    let current = max - damage;
    if current <= 0 {
        None
    } else if current as f32 / max as f32 > 0.5 {
        Some(ArmorState::Full)
    } else {
        Some(ArmorState::Half)
    }
}

fn armor_widget(sim: &bta_world::Sim, slot: usize) -> Option<ArmorWidget> {
    let stack = sim.player.armor[slot]?;
    let max =
        bta_world::inventory::armor_properties(stack.id).map_or(0, |a| i32::from(a.durability));
    let state = armor_state(max, i32::from(stack.meta))?;
    Some(ArmorWidget {
        id: stack.id,
        state,
        current: if max > 0 {
            f64::from(max - i32::from(stack.meta))
        } else {
            0.0
        },
        max: f64::from(max),
    })
}

/// The `gui/hud/armor_bar/item/<item>` folder of a worn item.
fn armor_item_folder(id: u16, slot: usize) -> Option<String> {
    let material = match id {
        16426..=16429 => "leather",
        16430..=16433 => "chainmail",
        16434..=16437 => "iron",
        16438..=16441 => "diamond",
        16442..=16445 => "gold",
        16489..=16492 => "steel",
        16508 => return Some("armor_quiver".into()),
        16501 => return Some("armor_quiver_gold".into()),
        16527 => return Some("armor_boots_iceskates".into()),
        _ => return None,
    };
    let shape = ["helmet", "chestplate", "leggings", "boots"][slot];
    Some(format!("armor_{shape}_{material}"))
}

/// `java.awt.Color.HSBtoRGB` without the alpha byte.
pub(crate) fn hsb_to_rgb(hue: f32, saturation: f32, brightness: f32) -> [u8; 3] {
    let channel = |v: f32| (v * 255.0 + 0.5) as u8;
    if saturation == 0.0 {
        let v = channel(brightness);
        return [v, v, v];
    }
    let h = (hue - hue.floor()) * 6.0;
    let f = h - h.floor();
    let p = brightness * (1.0 - saturation);
    let q = brightness * (1.0 - saturation * f);
    let t = brightness * (1.0 - saturation * (1.0 - f));
    let (r, g, b) = match h as i32 {
        0 => (brightness, t, p),
        1 => (q, brightness, p),
        2 => (p, brightness, t),
        3 => (p, q, brightness),
        4 => (t, p, brightness),
        _ => (brightness, p, q),
    };
    [channel(r), channel(g), channel(b)]
}

/// `HudComponentArmorBar.render`: the icon plus the durability strip beneath it.
fn draw_armor_widget(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    [x, y]: [f32; 2],
    slot: usize,
    piece: &ArmorWidget,
    ticks: u64,
) {
    let mut icon_y = y;
    if piece.max > 0.0 && piece.current / piece.max <= 0.15 {
        let seed = (ticks as i64)
            .wrapping_mul(312_871)
            .wrapping_add((slot as i64).wrapping_mul(2_654_435_769));
        icon_y += bta_core::rng::JavaRandom::new(seed).next_int_bounded(2) as f32;
    }
    let state = match piece.state {
        ArmorState::Half => "half",
        ArmorState::Full => "full",
        ArmorState::Infinite => "infinite",
    };
    let sprite = armor_item_folder(piece.id, slot)
        .and_then(|folder| {
            sheets::pixel_sprite(
                ctx.assets,
                &format!("gui/sprites/hud/armor_bar/item/{folder}/{state}.png"),
            )
        })
        .or_else(|| {
            let shape = ["helmet", "chestplate", "leggings", "boots"][slot];
            sheets::pixel_sprite(
                ctx.assets,
                &format!("gui/sprites/hud/armor_bar/slot/{shape}/generic_item.png"),
            )
        });
    if let Some(sprite) = sprite {
        ui.pixel_sprite(&sprite, x, icon_y, 1.0);
    }
    // `drawDurabilityBar`: a 2px black strip with a 1px colored bar.
    let bar_y = y + 10.0;
    ui.fill([x, bar_y, 9.0, 2.0], [0, 0, 0, 255]);
    if piece.state == ArmorState::Infinite {
        ui.fill([x, bar_y, 9.0, 1.0], [255, 0, 255, 255]);
        return;
    }
    let ratio = piece.current / piece.max;
    let bar_max = 9.0_f32;
    let width = (ratio * f64::from(bar_max) + 0.5).floor() as f32;
    let progress = (ratio * 255.0 + 0.5).floor() as i32;
    let [r, g, b] = hsb_to_rgb(progress as f32 / 255.0 / 3.0, 1.0, 1.0);
    let bg = [((255 - progress) / 4) as u8, 0x3F, 0, 255];
    ui.fill([x, bar_y, bar_max, 1.0], bg);
    if width > 0.0 {
        ui.fill([x, bar_y, width, 1.0], [r, g, b, 255]);
    }
}

/// `HudComponentVehicleHealthBar.render` for the saddled pig (health only: Java's
/// `prevHealth` blink is not tracked on actors).
fn draw_vehicle_bar(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    [x, y]: [f32; 2],
    ticks: u64,
    health: i32,
    max: i32,
    flash: u8,
) {
    let flash = heart_flash(u32::from(flash));
    let mut jitter = bta_core::rng::JavaRandom::new(ticks as i64 * 312_871);
    let base = "gui/sprites/hud/heart/vehicle/pig";
    let pixel = |name: &str| sheets::pixel_sprite(ctx.assets, &format!("{base}/{name}.png"));
    for i in 0..(max + 1) / 2 {
        let hx = x + i as f32 * 8.0;
        let hy = y + if health <= 4 {
            jitter.next_int_bounded(2) as f32
        } else {
            0.0
        };
        let container = if flash {
            "container_blinking"
        } else {
            "container"
        };
        let n = i * 2 + 1;
        let fill = if n < health {
            Some("full")
        } else if n == health {
            Some("half")
        } else {
            None
        };
        for name in [Some(container), fill].into_iter().flatten() {
            if let Some(spr) = pixel(name) {
                ui.pixel_sprite(&spr, hx, hy, 1.0);
            }
        }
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

pub(super) fn draw_f3(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, sim: &Sim) {
    let has = |item| sim.player.creative() || has_item_containing(sim, ctx.assets, item);
    let compass = has("tool_compass");
    let clock = has("tool_clock");
    let calendar = has("tool_calendar");
    let position = sim.player.position;
    let [x, y, z] = position.floor().to_array().map(|v| v as i32);
    let pos = BlockPos { x, y, z };
    let time = sim.seasons.time;
    let day_time = time % 24000;
    let seed = sim.world.generator.seed;
    let entity_count = sim.entities.loaded_count() + 1;
    let light = |pos| {
        let light = sim.world.packed_light(pos);
        format!("Light: Sky: {} Block: {}", light >> 4, light & 15)
    };

    let debug = ctx.debug.cloned().unwrap_or_default();
    let mut left = DebugColumn::default();
    left.line("Better than Adventure! 8.0.1");
    left.line(format!("{:.0} fps", debug.fps));
    left.line(format!(
        "Sections: {}/{} Q: {}",
        debug.drawn_sections, debug.resident_sections, debug.drawn_quads
    ));
    left.line(format!("Mesh jobs: {}", debug.mesh_jobs));
    left.line(format!("E: {entity_count}"));
    left.line(format!("P: {}. T: All: {entity_count}", debug.particles));
    left.line(format!(
        "Loaded: {}, Queued: {}, Undecorated: {}",
        debug.chunks_loaded,
        debug.chunks_in_flight,
        sim.world.undecorated_chunk_count()
    ));
    left.gap();
    if compass {
        left.line(format!("X: {:?}", position.x));
        left.line(format!("Y: {:?}", position.y));
        left.line(format!("Z: {:?}", position.z));
        left.line(format!("Chunk: {}, {}", x >> 4, z >> 4));
        let yaw = java_round(sim.player.yaw).rem_euclid(360);
        let pitch = java_round(sim.player.pitch);
        let direction = ctx.assets.lang.translate(facing_key(sim.player.yaw));
        left.line(format!("Facing: {yaw}°, {pitch}° ({direction})"));
    } else {
        left.line("Hold a compass for more information");
    }
    if clock {
        if !compass {
            left.gap();
        }
        left.line(light(pos));
    }

    left.gap();
    left.line(format!("Entities: {entity_count}"));
    left.line(format!(
        "Tile Entities: {}",
        sim.world.loaded_tile_entity_count()
    ));
    left.gap();
    if clock {
        let hour = (day_time / 1000 + 6) % 24;
        let minute = ((day_time % 1000) as f64 / 1000.0 * 60.0) as i32;
        let zero = if minute < 10 { "0" } else { "" };
        left.line(format!(
            "Time: {hour}:{zero}{minute} (Day {})",
            time / 24000
        ));
    } else {
        left.line("Hold a clock for more information");
    }
    left.gap();
    if calendar {
        let lang = &ctx.assets.lang;
        let season = season_label_key(sim.world.generator.world_type, sim.seasons);
        left.line(format!("Season: {}", lang.translate(season)));
        let weather = sim.weather();
        let (name, duration, power) =
            sim.weather_manager
                .active_weather()
                .map_or(("None", 0, 0.0), |current| {
                    (
                        weather_label_key(current).map_or("None", |key| lang.translate(key)),
                        weather.duration,
                        weather.power,
                    )
                });
        let percent = |n: f32| (f64::from(n) * 100.0).round() as i32;
        left.line(format!(
            "Weather: {name} ({}s I: {}% P: {}%)",
            duration / 20,
            percent(weather.intensity),
            percent(power)
        ));
        left.line(format!("Biome: {}", sim.world.biome_at(pos).unwrap_or("?")));
        let floor100 = |n: f64| ((n * 100.0).trunc() / 100.0) as f32;
        if let (Some(temperature), Some(humidity)) =
            (sim.world.temperature_at(x, z), sim.world.humidity_at(x, z))
        {
            left.line(format!(
                "Temperature: {:?} Humidity: {:?}",
                floor100(temperature),
                floor100(humidity)
            ));
        }
        let [direction, intensity] = sim.world.wind_at_debug_height(time);
        let yaw = java_round(floor100(f64::from(direction)) * 360.0 + 270.0).rem_euclid(360);
        let power = java_round(floor100(f64::from(intensity)) * 100.0);
        left.line(format!("Wind: {yaw}°, {power}%"));
    } else {
        left.line("Hold a rotary calendar for more information");
    }
    left.gap();
    left.line(format!("Seed: {seed}"));
    left.gap();
    left.line("CTRL + F3: Show Frametimes");
    left.line("F3 + Q: Show Keyboard Shortcuts");

    let info = ctx.info;
    let mut right = DebugColumn::default();
    right.line(format!("Used memory: {}MB", debug.rss_mib as u64));
    right.line(format!("Peak memory: {}MB", debug.peak_rss_mib as u64));
    right.line(format!("BTA-Rust: {}", env!("CARGO_PKG_VERSION")));
    right.line("Renderer: wgpu");
    right.gap();
    right.line(info.driver.as_str());
    right.line(info.gpu_name.as_str());
    right.line(info.driver_info.as_str());
    right.line(info.backend.as_str());
    if let Some((available, total)) = info.gpu_pci_path.as_deref().and_then(video_memory) {
        right.line(format!(
            "Available Video Memory ({available}MB) of {total}MB"
        ));
    }
    right.line(format!("Resolution: {}x{}", ui.w, ui.h));
    let scale = ctx.config.render_scale();
    right.line(format!(
        "Render Resolution: {}x{}",
        ((ui.w * scale) as u32).max(1),
        ((ui.h * scale) as u32).max(1),
    ));
    let mut target = DebugColumn {
        y: right.y,
        lines: Vec::new(),
    };
    if let Some(hit) = sim.target()
        && let Some(block) = sim
            .registry
            .blocks
            .iter()
            .find(|b| b.id == sim.world.block(hit.pos))
    {
        let meta = sim.world.meta(hit.pos);
        let id = block.id;
        target.gap();
        target.line("Looking at:");
        target.line(stack_name(
            ctx.assets,
            bta_world::ItemStack::with_meta(id, 1, i16::from(meta)),
        ));
        let key = super::stack_key(
            ctx.assets,
            bta_world::ItemStack::with_meta(id, 1, i16::from(meta)),
        )
        .map_or_else(|| block.translation_key.clone(), |(key, _)| key);
        target.line(key);
        target.line(format!("{} [{id}:{meta}]", block.namespace_id));
        if compass {
            let BlockPos { x, y, z } = hit.pos;
            target.line(format!("[{x}, {y}, {z}]"));
        }
        let harvest = bta_world::inventory::MiningProperties::for_block(
            &sim.registry,
            id,
            sim.inventory.held(),
        )
        .harvestable;
        target.line(format!("Harvest: {harvest}"));
        if clock {
            target.line(light(hit.pos.offset(hit.face)));
        }
        let (signal, direct, strength) = sim.world.block_signal(hit.pos, hit.face.opposite());
        target.line(format!("Signal: {signal}"));
        target.line(format!("Direct signal: {direct}"));
        if let Some(strength) = strength {
            target.line(format!("Signal strength: {strength}"));
        }
        if let Some(properties) = sim.registry.block_props(id) {
            for tag in &properties.tags {
                target.line(tag.to_ascii_lowercase());
            }
        }
    }

    // HudIngame batches the two columns' rectangles before drawing either column's text.
    let text = [(right, true), (left, false), (target, true)]
        .into_iter()
        .flat_map(|(column, right)| column.lines.into_iter().map(move |line| (line, right)))
        .map(|((y, text), right)| {
            let width = ui.width(&text).ceil();
            let x = if right { ui.lw - width - 2.0 } else { 2.0 };
            (x, y, width, text)
        })
        .collect::<Vec<_>>();
    for (x, y, width, _) in &text {
        ui.fill([x - 1.0, y - 1.0, width + 2.0, 10.0], [51, 51, 51, 153]);
    }
    for (x, y, _, text) in text {
        ui.text_flat(x, y, &text, WHITE);
    }
}

fn video_memory(device: &std::path::Path) -> Option<(u64, u64)> {
    use std::{
        path::PathBuf,
        sync::{LazyLock, Mutex},
        time::{Duration, Instant},
    };
    type VramSample = (PathBuf, Instant, Option<(u64, u64)>);
    static CACHE: LazyLock<Mutex<Option<VramSample>>> = LazyLock::new(Default::default);
    let now = Instant::now();
    if let Ok(guard) = CACHE.lock()
        && let Some((path, stamp, value)) = guard.as_ref()
        && path == device
        && now.duration_since(*stamp) < Duration::from_millis(250)
    {
        return *value;
    }
    let read = |name| {
        std::fs::read_to_string(device.join(name))
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
    };
    let result = (|| {
        let total = read("mem_info_vram_total")?;
        let used = read("mem_info_vram_used")?;
        let mib = 1024 * 1024;
        Some((total.saturating_sub(used) / mib, total / mib))
    })();
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((device.to_path_buf(), now, result));
    }
    result
}

struct DebugColumn {
    y: f32,
    lines: Vec<(f32, String)>,
}

impl Default for DebugColumn {
    fn default() -> Self {
        Self {
            y: 3.0,
            lines: Vec::new(),
        }
    }
}

impl DebugColumn {
    fn gap(&mut self) {
        self.y += 6.0;
    }

    fn line(&mut self, text: impl Into<String>) {
        self.lines.push((self.y, text.into()));
        self.y += 10.0;
    }
}

fn java_round(value: f32) -> i32 {
    (f64::from(value) + 0.5).floor() as i32
}

fn facing_key(yaw: f32) -> &'static str {
    [
        "direction.south",
        "direction.west",
        "direction.north",
        "direction.east",
    ][java_round(yaw * 4.0 / 360.0).rem_euclid(4) as usize]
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

fn season_label_key(kind: bta_world::WorldType, state: bta_world::SeasonState) -> &'static str {
    use bta_world::{WorldType, seasons::Season};
    if state.default_colormap {
        return "season.null.name";
    }
    match (kind, state.season()) {
        (WorldType::OverworldHell, _) => "season.overworld.hell.name",
        (WorldType::OverworldWinter, _) => "season.overworld.winter.endless.name",
        (_, Season::Spring) => "season.overworld.spring.name",
        (_, Season::Summer) => "season.overworld.summer.name",
        (_, Season::Fall) => "season.overworld.fall.name",
        (_, Season::Winter) => "season.overworld.winter.name",
    }
}

fn weather_label_key(weather: Weather) -> Option<&'static str> {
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
    let creative = sim.player.creative();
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
        let key = season_label_key(sim.world.generator.world_type, sim.seasons);
        lines.push((
            ctx.assets.lang.translate(key).to_owned(),
            color([128, 255, 255, 255]),
        ));
    }
    if show_calendar && on[5] {
        let default = Weather::default_for(sim.world.generator.world_type);
        let current = sim.weather().current;
        if current != default
            && let Some(key) = weather_label_key(current)
        {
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
    fn hud_hearts_armor_tooltips_and_overlays() {
        use bta_world::WorldType;
        for (kind, key) in [
            (WorldType::Debug, "season.null.name"),
            (WorldType::OverworldDefault, "season.overworld.spring.name"),
            (
                WorldType::OverworldWinter,
                "season.overworld.winter.endless.name",
            ),
            (WorldType::OverworldHell, "season.overworld.hell.name"),
        ] {
            assert_eq!(
                season_label_key(kind, kind.season_config().state(2500)),
                key
            );
        }
        {
            // HUD-03: `heartsFlashTime / 3 % 2 == 1` from ten ticks up.
            let flashing: Vec<u32> = (0..=20).filter(|t| heart_flash(*t)).collect();
            assert_eq!(flashing, vec![10, 11, 15, 16, 17]);
            // Healing 3 at health 5 (hearts n = 1, 3, 5, ...): n=5 is `half_right`.
            let names: Vec<_> = (0..5).map(|i| healing_preview(i * 2 + 1, 5, 3)).collect();
            assert_eq!(names, [None, None, Some("half_right"), Some("full"), None]);
            assert_eq!(healing_preview(9, 5, 4), Some("half"));
            assert_eq!(healing_preview(5, 5, 0), None);
        }
        {
            // HUD-05: `HudComponentDynamicTooltip.render`.
            let mut tip = Tooltip::default();
            let pick = |id, slot| Some((id, slot, Some(("Pickaxe".to_string(), [255; 3], true))));
            let shown = tip.update(pick(5, 0), 0.0, false).unwrap();
            assert_eq!((shown.alpha, shown.bullet), (255, true));
            // Paused frames keep the timer, even for a long time.
            assert!(tip.update(pick(5, 0), 100.0, true).is_some());
            assert_eq!(tip.item_time, TOOLTIP_DISPLAY);
            // Half way through the 0.5 s fade the label is half transparent.
            let fading = tip.update(pick(5, 0), 2.25, false).unwrap();
            assert_eq!(fading.alpha, 127);
            assert!(tip.update(pick(5, 0), 0.5, false).is_none());
            // Selecting another slot with the same item id restarts it.
            assert!(tip.update(pick(5, 1), 0.0, false).is_some());
            // A system string overrides the item name until the slot changes.
            tip.system = Some(("Fullbright: ON".into(), [255; 3]));
            tip.system_time = TOOLTIP_DISPLAY;
            let sys = tip.update(pick(5, 1), 0.1, false).unwrap();
            assert_eq!((sys.text.as_str(), sys.bullet), ("Fullbright: ON", false));
            // Creative Ctrl+wheel uses the same system tooltip for flight speed.
            tip.system = Some(("Flight Speed: 104%".into(), [255; 3]));
            tip.system_time = TOOLTIP_DISPLAY;
            let flight = tip.update(pick(5, 1), 0.1, false).unwrap();
            assert_eq!(flight.text, "Flight Speed: 104%");
            tip.system = Some(("Flight Speed: OFF".into(), [255; 3]));
            tip.system_time = TOOLTIP_DISPLAY;
            let off = tip.update(pick(5, 1), 0.1, false).unwrap();
            assert_eq!(off.text, "Flight Speed: OFF");
            let back = tip.update(pick(5, 2), 0.0, false).unwrap();
            assert_eq!(back.text, "Pickaxe");
        }
        {
            // HUD-01: `ArmorState.calculate` and `HSBtoRGB` for the durability strip.
            assert_eq!(armor_state(0, 0), Some(ArmorState::Infinite));
            assert_eq!(armor_state(100, 100), None);
            assert_eq!(armor_state(100, 50), Some(ArmorState::Half));
            assert_eq!(armor_state(100, 49), Some(ArmorState::Full));
            assert_eq!(hsb_to_rgb(0.0, 1.0, 1.0), [255, 0, 0]);
            assert_eq!(hsb_to_rgb(1.0 / 3.0, 1.0, 1.0), [0, 255, 0]);
            assert_eq!(
                armor_item_folder(16426, 0).as_deref(),
                Some("armor_helmet_leather")
            );
            assert_eq!(
                armor_item_folder(16441, 3).as_deref(),
                Some("armor_boots_diamond")
            );
        }
        {
            assert_eq!(weather_label_key(Weather::Nether), None);
            assert_eq!(
                weather_label_key(Weather::HellClear),
                Some("weather.overworld.hell.clear.name")
            );
            assert_eq!(
                weather_label_key(Weather::BloodRain),
                Some("weather.overworld.rain.blood.name")
            );
        }
        {
            assert!(crosshair_is_visible(0, false));
            assert!(crosshair_is_visible(1, false));
            assert!(!crosshair_is_visible(2, false));
            for immersive in 0..3 {
                assert!(!crosshair_is_visible(immersive, true));
            }
        }
        {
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
        {
            // HUD-08: Minecraft.runTick and HudComponentHotbar.render.
            let mut hud = HudState::default();
            let tick = |hud: &mut HudState, commands: &[InputCommand], locked| {
                hud.tick_hotbar_swap(commands, locked);
                hud.hotbar_swap.ticks
            };
            let next = [InputCommand::CycleHotbarRow { reverse: false }];
            let back = [InputCommand::CycleHotbarRow { reverse: true }];
            assert_eq!(tick(&mut hud, &next, true), 0, "carrying locks the hotbar");
            let seen = [&next[..], &[], &[], &[], &[]].map(|c| tick(&mut hud, c, false));
            assert_eq!(seen, [3, 2, 1, 0, 0]);
            let seen = [&back[..], &[], &next, &back].map(|c| tick(&mut hud, c, false));
            assert_eq!(seen, [-3, -2, 3, -3]);

            let rows = |ticks, partial| HotbarSwap { ticks, partial }.rows();
            assert_eq!(rows(0, 0.5), [None, Some((0, 0.0))]);
            // The old row leaves upwards while the new one rises from 22 pixels below.
            assert_eq!(rows(3, 0.0), [Some((27, 0.0)), Some((0, 22.0))]);
            assert_eq!(rows(2, 0.5), [Some((27, -11.0)), Some((0, 11.0))]);
            assert_eq!(rows(1, 0.75), [Some((27, -21.0)), Some((0, 1.0))]);
            assert_eq!(rows(-3, 0.0), [Some((9, 0.0)), Some((0, -22.0))]);
            assert_eq!(rows(-2, 0.25), [Some((9, 10.0)), Some((0, -12.0))]);
        }
    }
}
