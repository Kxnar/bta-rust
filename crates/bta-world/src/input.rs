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
    pub use_pressed: bool,
    pub commands: Vec<InputCommand>,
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
    StoreItem { player_slot: u8, container_slot: u8 },
    TakeItem { container_slot: u8 },
    Respawn,
    ToggleFly,
    ToggleGamemode,
    Craft(String),
    DropItem,
    OpenInventory,
    SetTime(i64),
    Teleport([f64; 3]),
}

/// FIFO for live controls or replay producers. Backpressure keeps tick frames intact.
pub fn frame_queue(
    capacity: usize,
) -> (
    crossbeam_channel::Sender<InputFrame>,
    crossbeam_channel::Receiver<InputFrame>,
) {
    crossbeam_channel::bounded(capacity)
}
