//! Component controls from `ScreenHudEditor`.

use std::time::Instant;

use super::catalog::{ExtraKind, Opt, SUBTITLE_HORIZONTAL, SUBTITLE_VERTICAL, SUBTITLES, Widget};
use crate::config::GameConfig;
use crate::gui::{Action, GuiContext, Ui, WHITE, hud, hud_layout::Part};
use bta_render::UiSprite;

const POSITION_KEYS: [&str; 2] = ["subtitle_anchor_x", "subtitle_anchor_y"];
const OFFSET_KEYS: [&str; 2] = ["subtitle_offset_x", "subtitle_offset_y"];
const DEFAULT_POSITION: [f32; 2] = [1.0, 0.75];
const SIZE: [f32; 2] = [100.0, 50.0];

fn position(config: &GameConfig) -> [f32; 2] {
    std::array::from_fn(|i| config.option_value(POSITION_KEYS[i], DEFAULT_POSITION[i]))
}

fn offset(config: &GameConfig) -> [f32; 2] {
    OFFSET_KEYS.map(|key| {
        config
            .extra
            .get(key)
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    })
}

fn available(width: f32, height: f32, padding: f32) -> [f32; 2] {
    [width, height].map(|n| n - 2.0 * padding)
}

pub(in crate::gui) fn subtitle_bounds(config: &GameConfig, width: f32, height: f32) -> [f32; 4] {
    let [x, y] = position(config);
    let [offset_x, offset_y] = offset(config);
    let padding = config.screen_padding();
    let [w, h] = available(width, height, padding);
    [
        padding + (x * w).trunc() - SIZE[0] + offset_x,
        padding + (y * h).trunc() - SIZE[1] + offset_y,
        SIZE[0],
        SIZE[1],
    ]
}

fn settings(part: Part) -> &'static [Opt] {
    match part {
        Part::Subtitles => &[SUBTITLES, SUBTITLE_HORIZONTAL, SUBTITLE_VERTICAL],
        Part::Info => &[
            Opt::Extra("show_fps", "FPS in Overlay", ExtraKind::Switch(false)),
            Opt::Extra(
                "show_version",
                "Version in Overlay",
                ExtraKind::Switch(false),
            ),
        ],
        Part::Chat => &[Opt::Extra(
            "chat_visibility",
            "Chat Visibility",
            ExtraKind::Choice(&["Always Show", "Only Show When Chatting", "Never Show"], 0),
        )],
        _ => &[],
    }
}

fn preview_part(ui: &mut Ui<'_>, ctx: &GuiContext<'_>, part: Part, [x, y, w, h]: [f32; 4]) {
    let sprite = match part {
        Part::Crosshair => Some(UiSprite::Crosshair),
        Part::Hotbar => Some(UiSprite::Hotbar),
        _ => None,
    };
    if let Some(sprite) = sprite {
        let (x, w) = if part == Part::Hotbar {
            (x + 5.0, w - 5.0)
        } else {
            (x, w)
        };
        ui.sprite(sprite, x, y, w, h, WHITE);
    }
    let bar = match part {
        Part::Hearts => Some(UiSprite::HeartFull),
        Part::Oxygen => Some(UiSprite::AirFull),
        _ => None,
    };
    if let Some(sprite) = bar {
        for index in 0..10 {
            ui.sprite(sprite, x + index as f32 * 8.0, y, 9.0, 9.0, WHITE);
        }
    }
    // The Java previews: armor widgets show a half-worn sample piece, the fire
    // bar five flames and the vehicle bar full pig hearts.
    let pixel = |ui: &mut Ui<'_>, rel: &str, x: f32, y: f32| {
        if let Some(spr) = super::super::sheets::pixel_sprite(ctx.assets, rel) {
            ui.pixel_sprite(&spr, x, y, 1.0);
        }
    };
    match part {
        Part::Helmet | Part::Chestplate | Part::Leggings | Part::Boots => {
            let item = match part {
                Part::Helmet => "armor_helmet_leather",
                Part::Chestplate => "armor_chestplate_iron",
                Part::Leggings => "armor_leggings_gold",
                _ => "armor_boots_diamond",
            };
            pixel(
                ui,
                &format!("gui/sprites/hud/armor_bar/item/{item}/half.png"),
                x,
                y,
            );
            ui.fill([x, y + 10.0, 9.0, 2.0], [0, 0, 0, 255]);
        }
        Part::Fire => {
            for i in 0..5 {
                pixel(ui, "gui/sprites/hud/fire.png", x + i as f32 * 8.0, y);
            }
        }
        Part::Vehicle => {
            for i in 0..10 {
                let hx = x + i as f32 * 8.0;
                pixel(ui, "gui/sprites/hud/heart/vehicle/pig/container.png", hx, y);
                pixel(ui, "gui/sprites/hud/heart/vehicle/pig/full.png", hx, y);
            }
        }
        Part::Acid => {
            for i in 0..5 {
                pixel(ui, "gui/sprites/hud/acid.png", x + i as f32 * 8.0, y);
            }
        }
        _ => {}
    }
    match part {
        Part::ChatInput => {
            ui.fill([x, y, w, h], [0, 0, 0, 128]);
            ui.text(x + 2.0, y + 2.0, "> _", WHITE);
        }
        Part::Chat => ui.text(x + 2.0, y + h - 10.0, "<Player> Hello!", WHITE),
        Part::Info => ui.text(x + 2.0, y + 2.0, "Better than Adventure!", WHITE),
        Part::Log => ui.text(x + 2.0, y + 2.0, "[INFO] Loaded world", WHITE),
        Part::HeldName => ui.centered(x + w / 2.0, y, "Pickaxe", WHITE),
        Part::RotationLock => hud::draw_rotation_icons(ui, ctx, [x, y], ["front", "downer"]),
        _ => {}
    }
}

#[derive(Default)]
pub(in crate::gui) struct HudEditor {
    selected: Option<Part>,
    drag: Option<([f32; 2], [f32; 2])>,
    menu: Option<(Part, [f32; 2])>,
    pending: bool,
    help: bool,
}

impl HudEditor {
    pub(in crate::gui) fn draw(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &mut GuiContext<'_>,
        out: &mut Vec<Action>,
    ) -> bool {
        let key = ui.input.key.as_deref();
        let pressed =
            |name| key.is_some_and(|key| !key.is_empty() && key == ctx.config.key_for(name));
        let exit = pressed("hud_exit");
        let onboarding = pressed("hud_onboarding");
        let select = pressed("hud_select");
        let context = pressed("hud_context");
        let reset = pressed("hud_reset");
        let nudge = [
            f32::from(u8::from(pressed("hud_nudge_right")))
                - f32::from(u8::from(pressed("hud_nudge_left"))),
            f32::from(u8::from(pressed("hud_nudge_down")))
                - f32::from(u8::from(pressed("hud_nudge_up"))),
        ];
        if onboarding {
            self.menu = None;
            self.help = !self.help;
        } else if self.help && (ui.input.pressed || ui.input.enter || exit) {
            self.help = false;
            return false;
        }
        if exit || (self.menu.is_some() && key == Some("Escape")) {
            if std::mem::take(&mut self.pending) {
                out.push(Action::ConfigChanged { rebuild: false });
            }
            self.drag = None;
            if self.menu.take().is_none() {
                return true;
            }
        }
        let mut changed = false;
        let screen = [ui.lw, ui.lh];
        let parts = || Part::ALL.into_iter();
        let hovered = parts()
            .rev()
            .find(|part| ui.hovered(part.bounds(ctx.config, screen[0], screen[1])));
        let mouse = ui.mouse.map(f32::trunc);
        let opening_menu = self.menu.is_none()
            && context
            && hovered.is_some_and(|part| !settings(part).is_empty());
        if self.menu.is_none() && !self.help {
            if opening_menu {
                if let Some(part) = hovered {
                    self.selected = Some(part);
                    self.menu = Some((part, mouse));
                    self.drag = None;
                }
            } else if select {
                self.selected = hovered;
                self.drag = hovered.map(|part| {
                    let [x, y, _, _] = part.bounds(ctx.config, screen[0], screen[1]);
                    (mouse, [x, y])
                });
            }
            if let Some(part) = self.selected
                && let Some((start, origin)) = self.drag
            {
                let delta = [mouse[0] - start[0], mouse[1] - start[1]];
                if delta.into_iter().any(|d| d.abs() > 3.0) || self.pending {
                    part.move_to(
                        ctx.config,
                        screen,
                        [origin[0] + delta[0], origin[1] + delta[1]],
                    );
                    self.pending = true;
                }
                if !ui.input.hud_select_down {
                    self.drag = None;
                }
            } else if reset {
                let previous = ctx.config.extra.len();
                ctx.config.extra.retain(|key, _| {
                    !key.starts_with("hud_layout.")
                        && !POSITION_KEYS.contains(&key.as_str())
                        && !OFFSET_KEYS.contains(&key.as_str())
                });
                changed |= previous != ctx.config.extra.len();
            } else if let Some(part) = self.selected
                && nudge != [0.0; 2]
            {
                let speed = if ui.input.hud_fast_down { 10.0 } else { 1.0 };
                part.nudge(ctx.config, nudge.map(|value| value * speed));
                changed = true;
            }
        }

        ui.dirt_background();
        for y in (0..ui.lh as u32).step_by(32) {
            for x in (0..ui.lw as u32).step_by(32) {
                ui.sheet_tinted(
                    "hud_designer",
                    [0.0, 0.0, 16.0, 16.0],
                    [x as f32, y as f32, 32.0, 32.0],
                    WHITE,
                );
            }
        }
        let preview =
            ["mob.wolf.whine", "random.drr", "random.bow"].map(|event| bta_audio::Subtitle {
                event: event.into(),
                key: format!("subtitles.{event}"),
                pos: [0.0; 3],
                heard: Instant::now(),
            });
        let opacity = if super::subtitles_enabled(ctx.config) && ctx.config.immersive_mode == 0 {
            255
        } else {
            166
        };
        hud::draw_subtitles(ui, ctx, &preview, opacity);

        for part in parts() {
            let [x, y, w, h] = part.bounds(ctx.config, ui.lw, ui.lh);
            preview_part(ui, ctx, part, [x, y, w, h]);
            let color = if self.selected == Some(part) {
                [255, 0, 0, 255]
            } else if hovered == Some(part) {
                [255, 255, 255, 255]
            } else {
                [160, 160, 160, 255]
            };
            for edge in [
                [x, y, w, 1.0],
                [x, y + h, w, 1.0],
                [x, y, 1.0, h],
                [x + w, y, 1.0, h],
            ] {
                ui.fill(edge, color);
            }
        }
        if let Some(part) = hovered.or(self.selected) {
            ui.centered(ui.lw / 2.0, 36.0, part.label(), WHITE);
        }
        ui.centered(ui.lw / 2.0, 8.0, "HUD Editor", WHITE);
        let binding =
            |config: &GameConfig, action| crate::config::key_display(config.key_for(action));
        ui.centered(
            ui.lw / 2.0,
            22.0,
            &format!(
                "Move with {}. Settings with {}.",
                binding(ctx.config, "hud_select"),
                binding(ctx.config, "hud_context")
            ),
            WHITE,
        );
        ui.centered(
            ui.lw / 2.0,
            ui.lh - 16.0,
            &format!(
                "{} resets. {} goes back.",
                binding(ctx.config, "hud_reset"),
                binding(ctx.config, "hud_exit")
            ),
            WHITE,
        );

        if let Some((part, [x, y])) = self.menu {
            let options = settings(part);
            let width = 174.0
                + options
                    .iter()
                    .map(|o| ui.width(&o.label()))
                    .fold(0.0, f32::max);
            let height = 8.0 + options.len() as f32 * 24.0;
            let origin = |click: f32, screen: f32, span: f32| {
                let start = if click > screen / 2.0 {
                    click - span
                } else {
                    click
                };
                start.clamp(0.0, (screen - span).max(0.0))
            };
            let x = origin(x, ui.lw, width);
            let y = origin(y, ui.lh, height);
            let area = [x, y, width, height];
            if !opening_menu && (ui.input.pressed || ui.input.right_pressed) && !ui.hovered(area) {
                self.menu = None;
            } else {
                ui.fill(area, [34, 34, 34, 255]);
                ui.fill(
                    [x + 2.0, y + 2.0, width - 4.0, height - 4.0],
                    [51, 51, 51, 255],
                );
                let clip = [0.0, ui.lh];
                for (idx, opt) in options.iter().copied().enumerate() {
                    let row_y = y + 4.0 + idx as f32 * 24.0;
                    ui.text(x + 4.0, row_y + 6.0, &opt.label(), WHITE);
                    let r = [x + width - 154.0, row_y, 150.0, 20.0];
                    match opt.widget(ctx.config, 3) {
                        Widget::Switch(on) if ui.switch(r, on, clip) => {
                            opt.toggle(ctx.config);
                            changed = true;
                        }
                        Widget::Slider(value, label) => {
                            if let Some(next) = ui.bta_slider(r, &label, value, clip) {
                                opt.set_slider(ctx.config, next, 3);
                                self.pending = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if self.help {
            let x = ui.lw / 2.0;
            let y = ui.lh / 2.0 - 44.0;
            ui.fill([0.0, 0.0, ui.lw, ui.lh], [0, 0, 0, 150]);
            ui.panel([x - 122.0, y, 244.0, 88.0]);
            let dark = [40, 40, 40, 255];
            for (row, text) in [
                "Welcome to the HUD Editor!".into(),
                format!(
                    "Hold {} and move components.",
                    binding(ctx.config, "hud_select")
                ),
                format!(
                    "Press {} for component settings.",
                    binding(ctx.config, "hud_context")
                ),
                format!(
                    "Hold {} to nudge faster.",
                    binding(ctx.config, "hud_nudge_fast")
                ),
                "Click to begin.".into(),
            ]
            .iter()
            .enumerate()
            {
                ui.centered(x, y + 8.0 + row as f32 * 15.0, text, dark);
            }
        }
        if !ui.input.down && self.drag.is_none() {
            changed |= std::mem::take(&mut self.pending);
        }
        if changed {
            out.push(Action::ConfigChanged { rebuild: false });
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_editor_updates_live_layout_and_alignment() {
        let mut config = GameConfig::default();
        assert_eq!(
            subtitle_bounds(&config, 404.0, 244.0),
            [302.0, 132.0, 100.0, 50.0]
        );
        assert_eq!(super::super::subtitle_alignment(&config), [1.0, 1.0]);
        config.extra.insert("screen_padding".into(), 0.15);
        assert_eq!(
            subtitle_bounds(&config, 404.0, 244.0),
            [289.0, 125.0, 100.0, 50.0]
        );
        config.extra.remove("screen_padding");

        Part::Subtitles.move_to(&mut config, [404.0, 244.0], [202.0, 72.0]);
        SUBTITLE_HORIZONTAL.set_slider(&mut config, 0.5, 3);
        SUBTITLE_VERTICAL.set_slider(&mut config, 0.0, 3);
        let serialized = serde_json::to_vec(&config).unwrap();
        let config = serde_json::from_slice(&serialized).unwrap();
        assert_eq!(
            subtitle_bounds(&config, 404.0, 244.0),
            [202.0, 72.0, 100.0, 50.0]
        );
        assert_eq!(
            subtitle_bounds(&config, 804.0, 484.0),
            [502.0, 192.0, 100.0, 50.0]
        );
        assert_eq!(super::super::subtitle_alignment(&config), [0.5, 0.0]);
    }
}
