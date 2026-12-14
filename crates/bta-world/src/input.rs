use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InputFrame {
    pub forward: f32,
    pub strafe: f32,
    pub jump: bool,
    pub sneak: bool,
    pub sprint: bool,
    /// Absolute look in degrees, with optional relative motion applied afterwards.
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub look_delta: [f32; 2],
    pub attack_held: bool,
    /// Windowed input supplies discrete clicks separately from continuous block mining.
    pub attack_click: Option<AttackClick>,
    /// The client skipped mining input for this tick, including the stop callback.
    pub attack_suppressed: bool,
    pub use_pressed: bool,
    pub left_handed: bool,
    /// Apply same-tick slot keybinds after a fresh mouse or trigger click.
    pub defer_hotbar_controls: bool,
    pub commands: Vec<InputCommand>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttackClick {
    Inactive,
    Tile,
    Any,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum InputCommand {
    SelectHotbar(u8),
    CycleHotbarRow { reverse: bool },
    SetFlightSpeed(f32),
    SetFlightSmoothness(f32),
    ToggleNoclip,
    WakeUp,
    FireBouncyCannonball,
    PickCreative(u16),
    PickBlock { pos: [i32; 3] },
    PickBlockWithData { pos: [i32; 3] },
    StoreItem { player_slot: u8, container_slot: u8 },
    TakeItem { container_slot: u8 },
    Respawn,
    ToggleFly,
    ToggleGamemode,
    SetGamemode(crate::Gamemode),
    Craft(String),
    DropItem,
    DropStack,
    OpenInventory,
    SetTime(i64),
    Teleport([f64; 3]),
}

impl InputCommand {
    pub(crate) fn selects_hotbar(&self) -> bool {
        matches!(self, Self::SelectHotbar(_) | Self::CycleHotbarRow { .. })
    }
}
