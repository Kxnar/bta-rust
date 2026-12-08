//! Native Linux audio for BTA 8.0.1 via Rodio and the system's default output
//! device (including PipeWire through its ALSA plugin).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bta_assets::PreparedAssets;

mod music;
mod playback;
mod subtitles;

pub use music::{
    MusicAction, MusicContext, MusicDirector, MusicFrequency, MusicSettings, Soundtrack,
};
pub use subtitles::{SUBTITLE_LIFETIME, Subtitle};

const MAX_VOICES: usize = 32;
/// `SoundEntry.attenuationDistance` default.
const ROLLOFF_DISTANCE: f32 = 16.0;

/// `net.minecraft.core.sound.SoundCategory`: each has its own volume slider
/// (`SoundCategoryHelper`), applied under the master volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundCategory {
    /// `MUSIC_VOLUME`: background music (and `playBackgroundSound` ambience).
    Music,
    /// `WORLD_SOUNDS_VOLUME`: blocks, explosions, portals, fire, fluids.
    World,
    /// `WEATHER_SOUNDS_VOLUME`: rain and thunder.
    Weather,
    /// `ENTITY_SOUNDS_VOLUME`: everything played through `World.playSoundAtEntity`.
    Entity,
    /// `CAVE_SOUNDS_VOLUME`: `World`'s random `ambient.cave.cave` sounds.
    Cave,
    /// `GUI_SOUNDS_VOLUME`: button clicks and other screen sounds.
    Gui,
}

impl SoundCategory {
    pub const COUNT: usize = 6;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Music,
        Self::World,
        Self::Weather,
        Self::Entity,
        Self::Cave,
        Self::Gui,
    ];
}

struct PlayRequest {
    event: String,
    category: SoundCategory,
    volume: f32,
    pitch: f32,
}

enum Request {
    Play(PlayRequest),
    Preview(Option<PlayRequest>),
    /// Start a music track (replacing any playing one), or stop with `None`.
    Music(Option<String>),
}

struct Controls {
    volume: AtomicU32,
    /// Per-[`SoundCategory`] slider values (`f32` bits), indexed by discriminant.
    categories: [AtomicU32; SoundCategory::COUNT],
    available: AtomicBool,
    music_playing: AtomicBool,
    /// `(title, artist)` of a track that just started, for the MusicToast.
    now_playing: Mutex<Option<(String, String)>>,
}

impl Controls {
    fn master(&self) -> f32 {
        f32::from_bits(self.volume.load(Relaxed))
    }

    /// `SoundCategoryHelper.getEffectiveVolume`: category times master volume.
    fn gain(&self, category: SoundCategory) -> f32 {
        self.master() * f32::from_bits(self.categories[category as usize].load(Relaxed))
    }

    fn gains(&self) -> [f32; SoundCategory::COUNT] {
        SoundCategory::ALL.map(|c| self.gain(c))
    }
}

/// Non-blocking handle to a background audio worker. Dropping it closes the
/// request queue and lets the worker release the output device.
pub struct AudioEngine {
    requests: Option<SyncSender<Request>>,
    controls: Arc<Controls>,
    /// Event name -> `SoundEvent.subtitleKey` for the loaded sounds.
    subtitle_keys: HashMap<String, String>,
    /// `Minecraft.subtitleTracker`, fed even when audio is unavailable or muted.
    subtitles: Mutex<subtitles::SubtitleTracker>,
}

impl AudioEngine {
    /// Start opening the default audio device in the background. Events sent
    /// before the device is ready are ignored. Headless mode skips device setup.
    pub fn new(assets: &PreparedAssets, headless: bool) -> Self {
        let controls = Arc::new(Controls {
            volume: AtomicU32::new(1.0_f32.to_bits()),
            categories: std::array::from_fn(|_| AtomicU32::new(1.0_f32.to_bits())),
            available: AtomicBool::new(false),
            music_playing: AtomicBool::new(false),
            now_playing: Mutex::new(None),
        });
        let subtitle_keys = assets
            .sounds
            .events
            .iter()
            .filter_map(|(name, e)| Some((name.clone(), e.subtitle()?.to_owned())))
            .collect();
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
        Self {
            requests,
            controls,
            subtitle_keys,
            subtitles: Mutex::default(),
        }
    }

    /// `SoundEngine.playSound`: a non-positional sound at `min(volume, 1) * 0.25`
    /// of its category's effective volume (GUI clicks, portal travel).
    pub fn play_sound(&self, event: &str, category: SoundCategory, volume: f32, pitch: f32) {
        self.heard(event, [0.0; 3]);
        self.queue(event, category, volume.min(1.0) * 0.25, pitch);
    }

    /// `SoundEngine.playSoundAt`: silent (and without a subtitle) beyond the
    /// attenuation distance, which a volume above 1 widens instead of raising the
    /// gain; otherwise linear roll-off to that distance.
    pub fn play_sound_at(
        &self,
        event: &str,
        category: SoundCategory,
        pos: [f32; 3],
        listener: [f32; 3],
        volume: f32,
        pitch: f32,
    ) {
        let range = ROLLOFF_DISTANCE * volume.max(1.0);
        let Some(gain) = distance_gain(pos, listener, range) else {
            return;
        };
        self.heard(event, pos.map(f64::from));
        self.queue(event, category, volume.min(1.0) * gain, pitch);
    }

    /// `SubtitleTracker.heardSound` for an event that has a subtitle key.
    fn heard(&self, event: &str, pos: [f64; 3]) {
        let key = self.subtitle_keys.get(event).or_else(|| {
            let name = playback::alias(event)?;
            self.subtitle_keys.get(name)
        });
        if let (Some(key), Ok(mut tracker)) = (key, self.subtitles.lock()) {
            tracker.heard(event, key, pos, Instant::now());
        }
    }

    /// Queue a sound for the worker. Dropped when the queue is full, audio is
    /// unavailable, or the category's effective volume is zero.
    fn queue(&self, event: &str, category: SoundCategory, volume: f32, pitch: f32) {
        if let Some(requests) = &self.requests
            && self.is_available()
            && self.controls.gain(category) > 0.0
            && volume.is_finite()
            && volume > 0.0
            && pitch.is_finite()
            && pitch > 0.0
        {
            let _ = requests.try_send(Request::Play(PlayRequest {
                event: event.to_owned(),
                category,
                volume,
                pitch,
            }));
        }
    }

    /// `SubtitleTracker.tick` then its entries in `entryMap` (first-heard) order.
    pub fn subtitles(&self) -> Vec<Subtitle> {
        self.subtitles
            .lock()
            .map(|mut t| t.tick(Instant::now()).to_vec())
            .unwrap_or_default()
    }

    /// Replace or stop the single named voice used by the debug sound test.
    pub fn preview(&self, event: Option<String>) {
        if let Some(tx) = &self.requests {
            let request = event.map(|event| PlayRequest {
                event,
                category: SoundCategory::Entity,
                volume: 1.0,
                pitch: 1.0,
            });
            let _ = tx.try_send(Request::Preview(request));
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

    /// Set a category volume (0..1) under the master volume, live, including for
    /// playing voices. Non-finite values are ignored.
    pub fn set_category_volume(&self, category: SoundCategory, volume: f32) {
        if volume.is_finite() {
            self.controls.categories[category as usize]
                .store(volume.clamp(0.0, 1.0).to_bits(), Relaxed);
        }
    }

    /// The category's effective volume (`SoundCategoryHelper.getEffectiveVolume`).
    pub fn effective_volume(&self, category: SoundCategory) -> f32 {
        self.controls.gain(category)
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

    /// Whether the background worker has an open audio output.
    pub(crate) fn is_available(&self) -> bool {
        self.controls.available.load(Relaxed)
    }
}

/// What happened to a block (`EnumBlockSoundEffectType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockSoundKind {
    /// `STEP`: something walked on it.
    Step,
    /// `MINE`: it was broken (the break sound).
    Break,
    /// `PLACE`: it was placed.
    Place,
    /// `DIG`: a mining tap (every fourth mining tick).
    Hit,
}

/// A block's `BlockSound`: step and break sound names, volume and pitch.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockSound {
    pub step: String,
    pub broken: String,
    pub volume: f32,
    pub pitch: f32,
}

/// `(event, volume, pitch)` like `World.playBlockSoundEffect`: `MINE` plays the
/// break sound and every other kind the step sound, scaled by the kind's
/// `modifyVolume`/`modifyPitch`. An empty name (fire's step) is silent.
pub(crate) fn block_sound(sound: &BlockSound, kind: BlockSoundKind) -> Option<(&str, f32, f32)> {
    let (v, p) = (sound.volume, sound.pitch);
    let (name, volume, pitch) = match kind {
        BlockSoundKind::Step => (&sound.step, v * 0.15, p),
        BlockSoundKind::Break => (&sound.broken, (v + 1.0) / 2.0, p * 0.8),
        BlockSoundKind::Place => (&sound.step, (v + 1.0) / 2.0, p * 0.8),
        BlockSoundKind::Hit => (&sound.step, (v + 1.0) / 8.0, p * 0.5),
    };
    (!name.is_empty()).then_some((name.as_str(), volume, pitch))
}

impl AudioEngine {
    /// Play a block's step/break/place/dig sound.
    pub fn play_block_sound(
        &self,
        sound: &BlockSound,
        kind: BlockSoundKind,
        pos: [f32; 3],
        listener: [f32; 3],
    ) {
        // `World.playBlockSoundEffect` plays in `WORLD_SOUNDS`.
        if let Some((event, volume, pitch)) = block_sound(sound, kind) {
            self.play_sound_at(event, SoundCategory::World, pos, listener, volume, pitch);
        }
    }
}

/// Linear roll-off gain, or `None` beyond `range` (where `playSoundWithIdAtPos`
/// returns before playing or recording a subtitle).
fn distance_gain(sound_pos: [f32; 3], listener_pos: [f32; 3], range: f32) -> Option<f32> {
    let [x, y, z] = std::array::from_fn(|i| sound_pos[i] - listener_pos[i]);
    let distance = x.hypot(y).hypot(z);
    (distance <= range).then(|| 1.0 - distance / range)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_sounds_follow_block_sound_effect_types() {
        let sound = |step: &str, broken: &str, volume, pitch| BlockSound {
            step: step.into(),
            broken: broken.into(),
            volume,
            pitch,
        };
        let glass = sound("step.stone", "random.glass", 1.0, 1.0);
        assert_eq!(
            block_sound(&glass, BlockSoundKind::Break),
            Some(("random.glass", 1.0, 0.8))
        );
        assert_eq!(
            block_sound(&glass, BlockSoundKind::Step),
            Some(("step.stone", 0.15, 1.0))
        );
        let metal = sound("step.stone", "step.stone", 1.0, 1.5);
        assert_eq!(
            block_sound(&metal, BlockSoundKind::Hit),
            Some(("step.stone", 0.25, 0.75))
        );
        assert_eq!(
            block_sound(&metal, BlockSoundKind::Place),
            Some(("step.stone", 1.0, 1.2))
        );
        let fire = sound("", "random.fizz", 0.5, 2.6);
        assert_eq!(block_sound(&fire, BlockSoundKind::Step), None);
        assert_eq!(
            block_sound(&fire, BlockSoundKind::Break),
            Some(("random.fizz", 0.75, 2.6 * 0.8))
        );
    }

    #[test]
    fn positional_gain_rolls_off_in_three_dimensions() {
        let g = |p, range| distance_gain(p, [0.0; 3], range);
        assert_eq!(
            distance_gain([1.0; 3], [1.0; 3], ROLLOFF_DISTANCE),
            Some(1.0)
        );
        assert_eq!(
            distance_gain([4.0, 4.0, 7.0], [0.0, 0.0, 7.0], ROLLOFF_DISTANCE),
            Some(1.0 - 2.0_f32.sqrt() / 4.0)
        );
        assert_eq!(g([0.0, 0.0, 8.0], ROLLOFF_DISTANCE), Some(0.5));
        // At the attenuation distance the sound is in range but silent.
        assert_eq!(g([16.0, 0.0, 0.0], ROLLOFF_DISTANCE), Some(0.0));
        assert_eq!(g([0.0, 17.0, 0.0], ROLLOFF_DISTANCE), None);
        assert_eq!(g([f32::NAN, 0.0, 0.0], ROLLOFF_DISTANCE), None);
        // A ghast (volume 10) still carries 80 blocks away.
        assert_eq!(g([80.0, 0.0, 0.0], 160.0), Some(0.5));
    }
}
