//! Native Linux audio for BTA 8.0.1 via Rodio and the system's default output
//! device (including PipeWire through its ALSA plugin).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{SyncSender, sync_channel};

use bta_assets::PreparedAssets;

mod playback;

const MAX_VOICES: usize = 32;
const ROLLOFF_DISTANCE: f32 = 16.0;

struct PlayRequest {
    event: String,
    volume: f32,
    pitch: f32,
}

struct Controls {
    volume: AtomicU32,
    muted: AtomicBool,
    available: AtomicBool,
    active_voices: AtomicUsize,
}

impl Controls {
    fn gain(&self) -> f32 {
        if self.muted.load(Relaxed) {
            0.0
        } else {
            f32::from_bits(self.volume.load(Relaxed))
        }
    }
}

/// Non-blocking handle to a background audio worker. Dropping it closes the
/// request queue and lets the worker release the output device.
pub struct AudioEngine {
    requests: Option<SyncSender<PlayRequest>>,
    controls: Arc<Controls>,
}

impl AudioEngine {
    /// Start opening the default audio device in the background. Events sent
    /// before the device is ready are ignored. Headless mode skips device setup.
    pub fn new(assets: &PreparedAssets, headless: bool) -> Self {
        let controls = Arc::new(Controls {
            volume: AtomicU32::new(1.0_f32.to_bits()),
            muted: AtomicBool::new(false),
            available: AtomicBool::new(false),
            active_voices: AtomicUsize::new(0),
        });
        let requests = if headless {
            None
        } else {
            let (sender, receiver) = sync_channel(MAX_VOICES);
            let sounds = assets.sounds.clone();
            let controls = Arc::clone(&controls);
            match std::thread::Builder::new()
                .name("bta-audio".into())
                .spawn(move || playback::run(&sounds, &controls, &receiver))
            {
                Ok(_) => Some(sender),
                Err(error) => {
                    tracing::debug!(%error, "could not start audio worker");
                    None
                }
            }
        };
        Self { requests, controls }
    }

    /// Queue a sound event. Requests are dropped when the queue is full, audio
    /// is unavailable, or the engine is muted or at zero master volume.
    pub fn play_event(&self, event_name: &str, volume: f32, pitch: f32) {
        if let Some(requests) = &self.requests
            && self.is_available()
            && self.controls.gain() > 0.0
            && volume.is_finite()
            && volume > 0.0
            && pitch.is_finite()
            && pitch > 0.0
        {
            let _ = requests.try_send(PlayRequest {
                event: event_name.to_owned(),
                volume,
                pitch,
            });
        }
    }

    /// Play with linear distance attenuation, reaching silence at 16 blocks.
    pub fn play_positional(
        &self,
        event_name: &str,
        sound_pos: [f32; 3],
        listener_pos: [f32; 3],
        volume: f32,
        pitch: f32,
    ) {
        self.play_event(
            event_name,
            volume * distance_gain(sound_pos, listener_pos),
            pitch,
        );
    }

    /// Set the master volume in the range 0 to 1, including for active voices.
    /// Non-finite values are ignored.
    pub fn set_master_volume(&self, volume: f32) {
        if volume.is_finite() {
            self.controls
                .volume
                .store(volume.clamp(0.0, 1.0).to_bits(), Relaxed);
        }
    }

    /// The configured master volume, independent of mute.
    pub fn master_volume(&self) -> f32 {
        f32::from_bits(self.controls.volume.load(Relaxed))
    }

    pub fn set_muted(&self, muted: bool) {
        self.controls.muted.store(muted, Relaxed);
    }

    /// Whether the background worker has an open audio output.
    pub fn is_available(&self) -> bool {
        self.controls.available.load(Relaxed)
    }

    /// The worker's most recent count of playing voices.
    pub fn active_voice_count(&self) -> usize {
        self.controls.active_voices.load(Relaxed)
    }

    pub fn play_block_sound(
        &self,
        material: &str,
        is_break: bool,
        pos: Option<[f32; 3]>,
        listener: [f32; 3],
    ) {
        let event = match (material, is_break) {
            ("rock" | "stone" | "metal", true) => "dig.stone",
            ("rock" | "stone" | "metal" | "glass", false) => "step.stone",
            ("dirt" | "grass", true) => "dig.grass",
            ("dirt" | "grass", false) => "step.grass",
            ("wood", true) => "dig.wood",
            ("wood", false) => "step.wood",
            ("sand", true) => "dig.sand",
            ("sand", false) => "step.sand",
            ("glass", true) => "dig.glass",
            ("cloth", true) => "dig.cloth",
            ("cloth", false) => "step.cloth",
            ("snow", true) => "dig.snow",
            ("snow", false) => "step.snow",
            ("water", _) => "random.splash",
            _ => return,
        };
        if let Some(pos) = pos {
            self.play_positional(event, pos, listener, 1.0, 1.0);
        } else {
            self.play_event(event, 1.0, 1.0);
        }
    }
}

fn distance_gain(sound_pos: [f32; 3], listener_pos: [f32; 3]) -> f32 {
    let [x, y, z] = std::array::from_fn(|i| sound_pos[i] - listener_pos[i]);
    let distance = x.hypot(y).hypot(z);
    if distance.is_finite() {
        (1.0 - distance / ROLLOFF_DISTANCE).max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positional_gain_rolls_off_in_three_dimensions() {
        assert_eq!(distance_gain([1.0; 3], [1.0; 3]), 1.0);
        assert_eq!(
            distance_gain([4.0, 4.0, 7.0], [0.0, 0.0, 7.0]),
            1.0 - 2.0_f32.sqrt() / 4.0
        );
        assert_eq!(distance_gain([0.0, 0.0, 8.0], [0.0; 3]), 0.5);
        assert_eq!(distance_gain([16.0, 0.0, 0.0], [0.0; 3]), 0.0);
        assert_eq!(distance_gain([0.0, 17.0, 0.0], [0.0; 3]), 0.0);
        assert_eq!(distance_gain([f32::NAN, 0.0, 0.0], [0.0; 3]), 0.0);
    }
}
