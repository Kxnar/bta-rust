//! Native Linux audio for BTA 8.0.1 via Rodio and the system's default output
//! device (including PipeWire through its ALSA plugin).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};

use bta_assets::PreparedAssets;

mod music;
mod playback;

pub use music::{MusicAction, MusicContext, MusicDirector};

const MAX_VOICES: usize = 32;
const ROLLOFF_DISTANCE: f32 = 16.0;

/// Volume category (BTA's Music and Sound sliders under the master volume).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Sound,
    Music,
}

struct PlayRequest {
    event: String,
    volume: f32,
    pitch: f32,
}

enum Request {
    Play(PlayRequest),
    /// Start a music track (replacing any playing one), or stop with `None`.
    Music(Option<String>),
}

struct Controls {
    volume: AtomicU32,
    sound: AtomicU32,
    music: AtomicU32,
    muted: AtomicBool,
    available: AtomicBool,
    active_voices: AtomicUsize,
    music_playing: AtomicBool,
    /// `(title, artist)` of a track that just started, for the MusicToast.
    now_playing: Mutex<Option<(String, String)>>,
}

impl Controls {
    fn master(&self) -> f32 {
        if self.muted.load(Relaxed) {
            0.0
        } else {
            f32::from_bits(self.volume.load(Relaxed))
        }
    }

    fn gain(&self) -> f32 {
        self.master() * f32::from_bits(self.sound.load(Relaxed))
    }

    fn music_gain(&self) -> f32 {
        self.master() * f32::from_bits(self.music.load(Relaxed))
    }
}

/// Non-blocking handle to a background audio worker. Dropping it closes the
/// request queue and lets the worker release the output device.
pub struct AudioEngine {
    requests: Option<SyncSender<Request>>,
    controls: Arc<Controls>,
}

impl AudioEngine {
    /// Start opening the default audio device in the background. Events sent
    /// before the device is ready are ignored. Headless mode skips device setup.
    pub fn new(assets: &PreparedAssets, headless: bool) -> Self {
        let controls = Arc::new(Controls {
            volume: AtomicU32::new(1.0_f32.to_bits()),
            sound: AtomicU32::new(1.0_f32.to_bits()),
            music: AtomicU32::new(1.0_f32.to_bits()),
            muted: AtomicBool::new(false),
            available: AtomicBool::new(false),
            active_voices: AtomicUsize::new(0),
            music_playing: AtomicBool::new(false),
            now_playing: Mutex::new(None),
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
            let _ = requests.try_send(Request::Play(PlayRequest {
                event: event_name.to_owned(),
                volume,
                pitch,
            }));
        }
    }

    /// Start a music event (`music.bta.overworld`...), replacing the current track.
    pub fn play_music(&self, event_name: &str) {
        if let Some(requests) = &self.requests
            && self.is_available()
        {
            self.controls.music_playing.store(true, Relaxed);
            if requests
                .try_send(Request::Music(Some(event_name.to_owned())))
                .is_err()
            {
                self.controls.music_playing.store(false, Relaxed);
            }
        }
    }

    pub fn stop_music(&self) {
        if let Some(requests) = &self.requests {
            let _ = requests.try_send(Request::Music(None));
        }
    }

    /// The `(title, artist)` credit of a music track that started since the last
    /// call (BTA `MusicToast`), taken once.
    pub fn take_now_playing(&self) -> Option<(String, String)> {
        self.controls.now_playing.lock().ok()?.take()
    }

    /// Whether a music track is playing (or was just requested).
    pub fn is_music_playing(&self) -> bool {
        self.controls.music_playing.load(Relaxed)
    }

    /// Set a category volume (0..1) under the master volume, live.
    pub fn set_category_volume(&self, category: Category, volume: f32) {
        if !volume.is_finite() {
            return;
        }
        let v = volume.clamp(0.0, 1.0).to_bits();
        match category {
            Category::Sound => self.controls.sound.store(v, Relaxed),
            Category::Music => self.controls.music.store(v, Relaxed),
        }
    }

    pub fn category_volume(&self, category: Category) -> f32 {
        f32::from_bits(match category {
            Category::Sound => self.controls.sound.load(Relaxed),
            Category::Music => self.controls.music.load(Relaxed),
        })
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

/// What happened to a block, for its `StepSound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockSoundKind {
    Step,
    Break,
    Place,
    /// Mining progress tick (every 4 ticks while digging).
    Hit,
}

/// `(event, volume, pitch)` for a block's `step_sound` key (`step.stone`...), like
/// `StepSound.getBreakSound` (glass shatters, sand breaks with gravel) and the
/// volume/pitch factors `World.playSoundEffect` callers use.
pub fn block_sound(step_sound: &str, kind: BlockSoundKind) -> Option<(&str, f32, f32)> {
    if step_sound.is_empty() {
        return None;
    }
    Some(match kind {
        BlockSoundKind::Step => (step_sound, 0.15, 1.0),
        BlockSoundKind::Hit => (step_sound, 0.25, 0.5),
        BlockSoundKind::Break => match step_sound {
            "step.crystal" => ("random.glass", 1.0, 0.8),
            "step.sand" => ("step.gravel", 1.0, 0.8),
            s => (s, 1.0, 0.8),
        },
        BlockSoundKind::Place => (step_sound, 1.0, 0.8),
    })
}

impl AudioEngine {
    /// Play a block's step/break/place/hit sound from its `step_sound` key.
    pub fn play_step_sound(
        &self,
        step_sound: &str,
        kind: BlockSoundKind,
        pos: [f32; 3],
        listener: [f32; 3],
    ) {
        if let Some((event, volume, pitch)) = block_sound(step_sound, kind) {
            self.play_positional(event, pos, listener, volume, pitch);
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
    fn block_sounds_follow_step_sound_rules() {
        assert_eq!(
            block_sound("step.crystal", BlockSoundKind::Break),
            Some(("random.glass", 1.0, 0.8))
        );
        assert_eq!(
            block_sound("step.sand", BlockSoundKind::Break).map(|s| s.0),
            Some("step.gravel")
        );
        assert_eq!(
            block_sound("step.grass", BlockSoundKind::Step),
            Some(("step.grass", 0.15, 1.0))
        );
        assert_eq!(block_sound("", BlockSoundKind::Place), None);
    }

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
