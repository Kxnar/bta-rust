//! Positions for the HUD components the native client renders.

use super::hud;
use crate::config::GameConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    ChatInput,
    Hotbar,
    Crosshair,
    RotationLock,
    Subtitles,
    Log,
    Info,
    Chat,
    HeldName,
    Hearts,
    Armor,
    Oxygen,
}

impl Part {
    pub(super) const ALL: [Self; 12] = [
        Self::ChatInput,
        Self::Hotbar,
        Self::Crosshair,
        Self::RotationLock,
        Self::Subtitles,
        Self::Log,
        Self::Info,
        Self::Chat,
        Self::HeldName,
        Self::Hearts,
        Self::Armor,
        Self::Oxygen,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::ChatInput => "Chat Input",
            Self::Hotbar => "Hotbar",
            Self::Crosshair => "Crosshair",
            Self::RotationLock => "Rotation Lock",
            Self::Subtitles => "Subtitles",
            Self::Log => "Developer Log",
            Self::Info => "Information Overlay",
            Self::Chat => "Chat",
            Self::HeldName => "Held Item Name",
            Self::Hearts => "Health Bar",
            Self::Armor => "Armor Bar",
            Self::Oxygen => "Oxygen Bar",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::ChatInput => "chat_input",
            Self::Hotbar => "hotbar",
            Self::Crosshair => "crosshair",
            Self::RotationLock => "rotation_lock",
            Self::Subtitles => "subtitles_box",
            Self::Log => "log",
            Self::Info => "info_overlay",
            Self::Chat => "chat",
            Self::HeldName => "dynamic_tooltip",
            Self::Hearts => "health_bar",
            Self::Armor => "armor_bar",
            Self::Oxygen => "oxygen_bar",
        }
    }

    pub(super) fn bounds(self, config: &GameConfig, width: f32, height: f32) -> [f32; 4] {
        if self == Self::Subtitles {
            return super::options::subtitle_bounds(config, width, height);
        }
        let pad = config.screen_padding();
        let hotbar = || Self::Hotbar.bounds(config, width, height);
        let [mut x, mut y, w, h] = match self {
            Self::ChatInput => [pad, height - pad - 12.0, (width - 2.0 * pad).max(0.0), 12.0],
            Self::Hotbar => {
                let [x, y] = hud::hotbar_origin(width, height, pad);
                [x, y, 187.0, 22.0]
            }
            Self::Crosshair => {
                let [x, y] = hud::crosshair_origin(width, height, pad);
                [x, y, 15.0, 15.0]
            }
            Self::RotationLock => {
                let [x, y, w, _] = Self::Crosshair.bounds(config, width, height);
                [x + w, y - 1.0, 24.0, 16.0]
            }
            Self::Info => [pad, pad, 142.0, 70.0],
            Self::Log => [width - pad - 160.0, pad, 160.0, 59.0],
            Self::Chat => {
                let [x, y, _, _] = Self::ChatInput.bounds(config, width, height);
                [
                    x,
                    y - 124.0,
                    320.0_f32.min((width - 2.0 * pad).max(0.0)),
                    92.0,
                ]
            }
            Self::HeldName => {
                let [x, y, w, _] = hotbar();
                [
                    x + (w - 125.0) / 2.0,
                    hud::held_tooltip_y(height, pad) + y
                        - hud::hotbar_origin(width, height, pad)[1],
                    124.0,
                    9.0,
                ]
            }
            Self::Hearts => {
                let [x, y, _, _] = hotbar();
                [x + 5.0, y - 10.0, 81.0, 9.0]
            }
            Self::Armor => {
                let [x, y, _, _] = Self::Hearts.bounds(config, width, height);
                [x, y - 10.0, 81.0, 9.0]
            }
            Self::Oxygen => {
                let [x, y, w, _] = hotbar();
                [x + w - 81.0, y - 10.0, 81.0, 9.0]
            }
            Self::Subtitles => unreachable!(),
        };
        if let Some(v) = config.extra.get(&self.key("x")).filter(|v| v.is_finite()) {
            x = pad
                + (if self == Self::ChatInput {
                    width - 2.0 * pad - 24.0
                } else {
                    width - 2.0 * pad - w
                })
                .max(0.0)
                    * v.clamp(0.0, 1.0);
        }
        if let Some(v) = config.extra.get(&self.key("y")).filter(|v| v.is_finite()) {
            y = pad + (height - 2.0 * pad - h).max(0.0) * v.clamp(0.0, 1.0);
        }
        [
            x + self.offset(config, "dx"),
            y + self.offset(config, "dy"),
            if self == Self::ChatInput {
                w.min((width - pad - x).max(24.0))
            } else {
                w
            },
            h,
        ]
    }

    fn key(self, field: &str) -> String {
        format!("hud_layout.{}.{field}", self.id())
    }

    fn offset(self, config: &GameConfig, axis: &str) -> f32 {
        config
            .extra
            .get(&self.key(axis))
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    }

    pub(super) fn move_to(self, config: &mut GameConfig, screen: [f32; 2], origin: [f32; 2]) {
        let [_, _, width, height] = self.bounds(config, screen[0], screen[1]);
        let pad = config.screen_padding();
        if self == Self::Subtitles {
            for (i, size) in [width, height].into_iter().enumerate() {
                let span = (screen[i] - 2.0 * pad).max(1.0);
                config.extra.insert(
                    ["subtitle_anchor_x", "subtitle_anchor_y"][i].into(),
                    ((origin[i] - pad + size) / span).clamp((size / span).min(1.0), 1.0),
                );
                config
                    .extra
                    .remove(["subtitle_offset_x", "subtitle_offset_y"][i]);
            }
            return;
        }
        for (i, size) in [width, height].into_iter().enumerate() {
            let size = if i == 0 && self == Self::ChatInput {
                24.0
            } else {
                size
            };
            let span = (screen[i] - 2.0 * pad - size).max(1.0);
            config.extra.insert(
                self.key(["x", "y"][i]),
                ((origin[i] - pad) / span).clamp(0.0, 1.0),
            );
            config.extra.remove(&self.key(["dx", "dy"][i]));
        }
    }

    pub(super) fn nudge(self, config: &mut GameConfig, delta: [f32; 2]) {
        for (i, d) in delta.into_iter().enumerate() {
            let key = if self == Self::Subtitles {
                ["subtitle_offset_x", "subtitle_offset_y"][i].into()
            } else {
                self.key(["dx", "dy"][i])
            };
            *config.extra.entry(key).or_insert(0.0) += d;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotbar_edit_moves_dependent_hud_parts_until_independently_placed() {
        let mut config = GameConfig::default();
        let screen = [404.0, 244.0];
        let before = Part::Hearts.bounds(&config, screen[0], screen[1]);
        Part::Hotbar.nudge(&mut config, [12.0, -7.0]);
        let moved = Part::Hearts.bounds(&config, screen[0], screen[1]);
        assert_eq!(moved, [before[0] + 12.0, before[1] - 7.0, 81.0, 9.0]);
        Part::Hearts.move_to(&mut config, screen, [2.0, 2.0]);
        Part::Hotbar.nudge(&mut config, [10.0, 10.0]);
        let restored = serde_json::from_slice(&serde_json::to_vec(&config).unwrap()).unwrap();
        assert_eq!(
            Part::Hearts.bounds(&restored, 804.0, 484.0),
            [2.0, 2.0, 81.0, 9.0]
        );
    }

    #[test]
    fn moved_chat_input_keeps_chat_attached_and_input_on_screen() {
        let mut config = GameConfig::default();
        Part::ChatInput.move_to(&mut config, [404.0, 244.0], [150.0, 140.0]);
        let [x, y, width, _] = Part::ChatInput.bounds(&config, 404.0, 244.0);
        assert!((x - 150.0).abs() < 0.01);
        assert!((y - 140.0).abs() < 0.01);
        assert_eq!(x + width, 402.0);
        let [chat_x, chat_y, _, _] = Part::Chat.bounds(&config, 404.0, 244.0);
        assert_eq!([chat_x, chat_y], [x, y - 124.0]);
    }
}
