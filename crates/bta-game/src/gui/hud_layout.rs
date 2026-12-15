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
    Boots,
    Leggings,
    Chestplate,
    Helmet,
    Vehicle,
    Oxygen,
    Fire,
    Acid,
    HeldCount,
}

/// Which snapped components currently show. `LayoutSnap` collapses a component onto
/// an invisible parent's slot unless the HUD editor is open (HUD-04).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Live {
    pub(super) hearts: bool,
    pub(super) vehicle: bool,
    pub(super) oxygen: bool,
    pub(super) fire: bool,
    /// Helmet, chestplate, leggings, boots, matching Player::armor.
    pub(super) armor: [bool; 4],
}

impl Live {
    /// The editor lays everything out as if visible.
    pub(super) const EDITOR: Self = Self {
        hearts: true,
        vehicle: true,
        oxygen: true,
        fire: true,
        armor: [true; 4],
    };
}

impl Part {
    pub(super) const ALL: [Self; 19] = [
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
        Self::Boots,
        Self::Leggings,
        Self::Chestplate,
        Self::Helmet,
        Self::Vehicle,
        Self::Oxygen,
        Self::Fire,
        Self::Acid,
        Self::HeldCount,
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
            Self::Boots => "Boots Bar",
            Self::Leggings => "Leggings Bar",
            Self::Chestplate => "Chestplate Bar",
            Self::Helmet => "Helmet Bar",
            Self::Vehicle => "Vehicle Health Bar",
            Self::Oxygen => "Oxygen Bar",
            Self::Fire => "Fire Bar",
            Self::Acid => "Acid Bar",
            Self::HeldCount => "Held Item Count",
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
            Self::Boots => "boots_bar",
            Self::Leggings => "leggings_bar",
            Self::Chestplate => "chestplate_bar",
            Self::Helmet => "helmet_bar",
            Self::Vehicle => "vehicle_bar",
            Self::Oxygen => "oxygen_bar",
            Self::Fire => "fire_bar",
            Self::Acid => "acid_bar",
            Self::HeldCount => "held_item_count",
        }
    }

    pub(super) fn bounds(self, config: &GameConfig, width: f32, height: f32) -> [f32; 4] {
        self.bounds_live(config, width, height, &Live::EDITOR)
    }

    /// `LayoutSnap` position of a bar stacked above `parent` (`TOP_LEFT` to
    /// `BOTTOM_LEFT`, offset -1): collapses onto an invisible parent.
    fn stacked(
        parent: Self,
        parent_visible: bool,
        config: &GameConfig,
        width: f32,
        height: f32,
        live: &Live,
    ) -> [f32; 4] {
        let [x, y, _, _] = parent.bounds_live(config, width, height, live);
        [x, if parent_visible { y - 10.0 } else { y }, 81.0, 9.0]
    }

    /// The armor widget `n` steps left of the boots (`CENTER_LEFT` to `CENTER_RIGHT`,
    /// offset -3, collapsing by the parent's width).
    fn armor_step(
        parent: Self,
        parent_visible: bool,
        config: &GameConfig,
        width: f32,
        height: f32,
        live: &Live,
    ) -> [f32; 4] {
        let [x, y, _, _] = parent.bounds_live(config, width, height, live);
        [if parent_visible { x - 12.0 } else { x }, y, 9.0, 12.0]
    }

    pub(super) fn bounds_live(
        self,
        config: &GameConfig,
        width: f32,
        height: f32,
        live: &Live,
    ) -> [f32; 4] {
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
            Self::Boots => {
                // LayoutSnap(HOTBAR, TOP_RIGHT, BOTTOM_RIGHT, 0, -1), 9x12.
                let [x, y, w, _] = hotbar();
                [x + w - 9.0, y - 13.0, 9.0, 12.0]
            }
            Self::Leggings => {
                Self::armor_step(Self::Boots, live.armor[3], config, width, height, live)
            }
            Self::Chestplate => {
                Self::armor_step(Self::Leggings, live.armor[2], config, width, height, live)
            }
            Self::Helmet => {
                Self::armor_step(Self::Chestplate, live.armor[1], config, width, height, live)
            }
            Self::Vehicle => Self::stacked(Self::Hearts, live.hearts, config, width, height, live),
            Self::Oxygen => Self::stacked(Self::Vehicle, live.vehicle, config, width, height, live),
            Self::Fire => Self::stacked(Self::Oxygen, live.oxygen, config, width, height, live),
            Self::Acid => Self::stacked(Self::Fire, live.fire, config, width, height, live),
            Self::HeldCount => {
                // LayoutSnap(HOTBAR, CENTER_RIGHT, CENTER_LEFT): the 24x24 base box.
                let [x, y, w, h] = hotbar();
                [x + w, y + (h * 0.5).floor() - 12.0, 24.0, 24.0]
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
    fn hud_layout_snapping_and_dependent_parts() {
        {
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
        {
            let mut config = GameConfig::default();
            Part::ChatInput.move_to(&mut config, [404.0, 244.0], [150.0, 140.0]);
            let [x, y, width, _] = Part::ChatInput.bounds(&config, 404.0, 244.0);
            assert!((x - 150.0).abs() < 0.01);
            assert!((y - 140.0).abs() < 0.01);
            assert_eq!(x + width, 402.0);
            let [chat_x, chat_y, _, _] = Part::Chat.bounds(&config, 404.0, 244.0);
            assert_eq!([chat_x, chat_y], [x, y - 124.0]);
        }
        {
            // HUD-04 / HUD-02: health -> vehicle -> oxygen -> fire -> acid chain.
            let config = GameConfig::default();
            let (w, h) = (404.0, 244.0);
            let hearts = Part::Hearts.bounds(&config, w, h);
            let mut live = Live::EDITOR;
            assert_eq!(
                Part::Vehicle.bounds_live(&config, w, h, &live)[1],
                hearts[1] - 10.0
            );
            assert_eq!(
                Part::Oxygen.bounds_live(&config, w, h, &live)[1],
                hearts[1] - 20.0
            );
            // Oxygen sits above the left health bar, not at the right of the hotbar.
            assert_eq!(Part::Oxygen.bounds_live(&config, w, h, &live)[0], hearts[0]);
            // Without a vehicle the oxygen bar drops into its slot; without health too.
            live.vehicle = false;
            assert_eq!(
                Part::Oxygen.bounds_live(&config, w, h, &live)[1],
                hearts[1] - 10.0
            );
            live.hearts = false;
            assert_eq!(Part::Oxygen.bounds_live(&config, w, h, &live)[1], hearts[1]);
            live.oxygen = false;
            assert_eq!(Part::Fire.bounds_live(&config, w, h, &live)[1], hearts[1]);
        }
        {
            // HUD-01: boots at the hotbar's top-right, each next piece 12px left.
            let config = GameConfig::default();
            let (w, h) = (404.0, 244.0);
            let [hx, hy, hw, _] = Part::Hotbar.bounds(&config, w, h);
            let live = Live::EDITOR;
            let at = |part: Part| part.bounds_live(&config, w, h, &live);
            assert_eq!(at(Part::Boots), [hx + hw - 9.0, hy - 13.0, 9.0, 12.0]);
            assert_eq!(at(Part::Leggings)[0], hx + hw - 21.0);
            assert_eq!(at(Part::Chestplate)[0], hx + hw - 33.0);
            assert_eq!(at(Part::Helmet)[0], hx + hw - 45.0);
            let mut live = Live::EDITOR;
            live.armor = [true, true, true, false];
            assert_eq!(
                Part::Leggings.bounds_live(&config, w, h, &live)[0],
                hx + hw - 9.0
            );
        }
    }
}
