//! Native Linux audio for BTA 8.0.1 via Rodio and the system's default output
//! device (including PipeWire through its ALSA plugin).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bta_assets::PreparedAssets;

mod music;
mod playback;
mod record_codec;
mod subtitles;

pub use music::{
    MusicAction, MusicContext, MusicDirector, MusicFrequency, MusicSettings, Soundtrack,
};
pub use subtitles::{SUBTITLE_LIFETIME, Subtitle};

const MAX_VOICES: usize = 28;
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
    slider_gain: f32,
    volume: f32,
    pitch: f32,
    placement: Placement,
}

#[derive(Clone, Copy)]
enum Placement {
    Positional { position: [f32; 3], distance: f32 },
    Global,
    Unattenuated,
    Streaming,
}

struct RecordRequest {
    event: String,
    position: [f32; 3],
    master_gain: f32,
}

enum Request {
    Play(PlayRequest),
    Preview(Option<PlayRequest>),
    /// Start a music track (replacing any playing one), or stop with `None`.
    Music(Option<String>),
    Record(Option<RecordRequest>),
}

struct Controls {
    volume: AtomicU32,
    muted: AtomicBool,
    /// Per-[`SoundCategory`] slider values (`f32` bits), indexed by discriminant.
    categories: [AtomicU32; SoundCategory::COUNT],
    available: AtomicBool,
    music_playing: AtomicBool,
    record_playing: AtomicBool,
    listener_position: Mutex<[f32; 3]>,
    /// `Minecraft.activeCamera`'s position, which admits new positional sounds.
    camera_position: Mutex<Option<[f32; 3]>>,
    /// `(title, artist)` of a track that just started, for the MusicToast.
    now_playing: Mutex<Option<(String, String)>>,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            volume: AtomicU32::new(1.0_f32.to_bits()),
            muted: AtomicBool::new(false),
            categories: std::array::from_fn(|_| AtomicU32::new(1.0_f32.to_bits())),
            available: AtomicBool::new(false),
            music_playing: AtomicBool::new(false),
            record_playing: AtomicBool::new(false),
            listener_position: Mutex::new([0.0; 3]),
            camera_position: Mutex::new(None),
            now_playing: Mutex::new(None),
        }
    }
}

impl Controls {
    fn master(&self) -> f32 {
        f32::from_bits(self.volume.load(Relaxed))
    }

    /// `SoundCategoryHelper.getEffectiveVolume`: category times master volume.
    fn gain(&self, category: SoundCategory) -> f32 {
        self.master() * f32::from_bits(self.categories[category as usize].load(Relaxed))
    }

    fn can_play_sounds(&self) -> bool {
        self.available.load(Relaxed)
            && !self.muted.load(Relaxed)
            && SoundCategory::ALL
                .iter()
                .any(|&category| self.gain(category) > 0.0)
    }

    /// Background music follows focus mute even while it is already playing.
    fn music_controls(&self) -> (f32, bool) {
        (self.gain(SoundCategory::Music), self.muted.load(Relaxed))
    }
}

/// Non-blocking handle to a background audio worker. Dropping it closes the
/// request queue and lets the worker release the output device.
pub struct AudioEngine {
    requests: Option<Sender<Request>>,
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
        let controls = Arc::new(Controls::default());
        let subtitle_keys = assets
            .sounds
            .events
            .iter()
            .filter_map(|(name, e)| Some((name.clone(), e.subtitle()?.to_owned())))
            .collect();
        let requests = if headless {
            None
        } else {
            let (sender, receiver) = channel();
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

    /// `SoundEngine.playSound`: a non-positional sound (GUI clicks, portal travel).
    pub fn play_sound(&self, event: &str, category: SoundCategory, volume: f32, pitch: f32) {
        self.heard(event, [0.0; 3]);
        self.queue(event, category, volume, pitch, Placement::Global);
    }

    /// `SoundEngine.playSoundAt`: silent (and without a subtitle) when the active
    /// camera is beyond the attenuation distance, which a volume above 1 widens
    /// instead of raising the gain (AUDIO-34); otherwise linear roll-off from the
    /// listener (the interpolated head) to that distance.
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
        let camera = self
            .controls
            .camera_position
            .lock()
            .ok()
            .and_then(|camera| *camera)
            .unwrap_or(listener);
        let [x, y, z] = std::array::from_fn(|i| pos[i] - camera[i]);
        if !x.hypot(y).hypot(z).is_finite() || x.hypot(y).hypot(z) > range {
            return;
        }
        let [x, y, z] = std::array::from_fn(|i| pos[i] - listener[i]);
        let distance = x.hypot(y).hypot(z);
        if !distance.is_finite() {
            return;
        }
        self.heard(event, pos.map(f64::from));
        self.queue(
            event,
            category,
            volume,
            pitch,
            Placement::Positional {
                position: pos,
                distance,
            },
        );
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

    /// Capture the slider gain when the sound is requested.
    fn queue(
        &self,
        event: &str,
        category: SoundCategory,
        volume: f32,
        pitch: f32,
        placement: Placement,
    ) {
        let slider_gain = self.controls.gain(category);
        if let Some(requests) = &self.requests
            && self.is_available()
            && !self.controls.muted.load(Relaxed)
            && slider_gain > 0.0
            && volume.is_finite()
            && volume > 0.0
            && pitch.is_finite()
        {
            let _ = requests.send(Request::Play(PlayRequest {
                event: event.to_owned(),
                slider_gain,
                volume,
                pitch,
                placement,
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
                slider_gain: self.controls.gain(SoundCategory::Entity),
                volume: 1.0,
                pitch: 1.0,
                placement: Placement::Unattenuated,
            });
            if request.is_none() || !self.controls.muted.load(Relaxed) {
                let _ = tx.send(Request::Preview(request));
            }
        }
    }

    /// The active camera (`Minecraft.activeCamera`) that new positional sounds are
    /// culled against; third-person views place it away from the head.
    pub fn set_camera_position(&self, position: [f32; 3]) {
        if position.into_iter().all(f32::is_finite)
            && let Ok(mut camera) = self.controls.camera_position.lock()
        {
            *camera = Some(position);
        }
    }

    /// The interpolated player's head is the streaming source's listener.
    pub fn set_listener_position(&self, position: [f32; 3]) {
        if self.controls.can_play_sounds()
            && position.into_iter().all(f32::is_finite)
            && let Ok(mut listener) = self.controls.listener_position.lock()
        {
            *listener = position;
        }
    }

    /// Replace the single positional record source. A missing event stops the
    /// current record, independent of which jukebox emitted the ejection.
    pub fn play_record(&self, event: Option<&str>, position: [i32; 3]) {
        if let Some(requests) = &self.requests
            && self.controls.can_play_sounds()
        {
            let record = event.map(|event| RecordRequest {
                event: event.to_owned(),
                position: position.map(|coordinate| coordinate as f32),
                master_gain: self.controls.master(),
            });
            if record.is_some() {
                self.controls.record_playing.store(true, Relaxed);
            }
            if requests.send(Request::Record(record)).is_err() {
                self.controls.record_playing.store(false, Relaxed);
            }
        }
    }

    /// Start a music event (`music.bta.overworld`...), replacing the current track.
    pub fn play_music(&self, event_name: &str) {
        if let Some(requests) = &self.requests
            && self.is_available()
        {
            self.controls.music_playing.store(true, Relaxed);
            if requests
                .send(Request::Music(Some(event_name.to_owned())))
                .is_err()
            {
                self.controls.music_playing.store(false, Relaxed);
            }
        }
    }

    pub fn stop_music(&self) {
        if let Some(requests) = &self.requests {
            let _ = requests.send(Request::Music(None));
        }
    }

    /// The `(title, artist)` credit of a music track that started since the last
    /// call (BTA `MusicToast`), taken once.
    pub fn take_now_playing(&self) -> Option<(String, String)> {
        self.controls.now_playing.lock().ok()?.take()
    }

    /// Whether a music track is playing (or was just requested).
    pub fn is_music_playing(&self) -> bool {
        self.controls.music_playing.load(Relaxed) || self.controls.record_playing.load(Relaxed)
    }

    /// Set a category volume (0..1) under the master volume. Non-finite values
    /// are ignored.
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

    /// Set the master volume in the range 0 to 1. Non-finite values are ignored.
    pub fn set_master_volume(&self, volume: f32) {
        if volume.is_finite() {
            self.controls
                .volume
                .store(volume.clamp(0.0, 1.0).to_bits(), Relaxed);
        }
    }

    /// Mute new effects and background music while existing effects finish.
    pub fn set_muted(&self, muted: bool) {
        self.controls.muted.store(muted, Relaxed);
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
    /// `ENTITY_LAND`: a fall landing on the block.
    Land,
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
        BlockSoundKind::Land => (&sound.step, v * 0.5, p * 0.75),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landing_uses_the_step_sample_at_the_java_gain_and_pitch() {
        let stone = BlockSound {
            step: "step.stone".into(),
            broken: "break.stone".into(),
            volume: 1.0,
            pitch: 1.0,
        };
        assert_eq!(
            block_sound(&stone, BlockSoundKind::Land),
            Some(("step.stone", 0.5, 0.75))
        );
    }

    #[test]
    fn queued_effects_keep_initial_slider_gain_across_a_burst_and_focus_changes() {
        let (sender, receiver) = channel();
        let engine = AudioEngine {
            requests: Some(sender),
            controls: Arc::new(Controls::default()),
            subtitle_keys: HashMap::new(),
            subtitles: Mutex::default(),
        };
        engine.controls.available.store(true, Relaxed);
        engine.set_master_volume(0.5);
        engine.set_category_volume(SoundCategory::World, 0.5);
        let listener = [1.0, 2.0, 3.0];
        for id in 0..96 {
            engine.play_sound_at(
                &id.to_string(),
                SoundCategory::World,
                [4.0, 6.0, 15.0],
                listener,
                1.0,
                1.0,
            );
        }
        engine.set_master_volume(0.75);
        engine.set_muted(true);
        engine.play_sound("muted", SoundCategory::World, 1.0, 1.0);
        engine.set_muted(false);
        engine.play_sound("unmuted", SoundCategory::World, 1.0, 1.0);
        for id in 0..96 {
            let Request::Play(request) = receiver.try_recv().unwrap() else {
                panic!("expected an effect");
            };
            assert_eq!(request.event, id.to_string());
            assert_eq!(request.slider_gain, 0.25);
            assert!(matches!(
                request.placement,
                Placement::Positional {
                    position: [4.0, 6.0, 15.0],
                    distance: 13.0
                }
            ));
        }
        let Request::Play(request) = receiver.try_recv().unwrap() else {
            panic!("expected the unmuted effect");
        };
        assert_eq!(request.event, "unmuted");
        assert_eq!(request.slider_gain, 0.375);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn queued_records_capture_master_independent_of_music_and_world_sliders() {
        let (sender, receiver) = channel();
        let engine = AudioEngine {
            requests: Some(sender),
            controls: Arc::new(Controls::default()),
            subtitle_keys: HashMap::new(),
            subtitles: Mutex::default(),
        };
        engine.controls.available.store(true, Relaxed);
        engine.set_master_volume(0.75);
        engine.set_category_volume(SoundCategory::Music, 0.0);
        engine.set_category_volume(SoundCategory::World, 0.0);
        engine.play_record(Some("record.cat"), [21, 12, -37]);
        assert!(engine.is_music_playing());
        engine.set_master_volume(0.25);
        let Ok(Request::Record(Some(request))) = receiver.try_recv() else {
            panic!("expected the record start");
        };
        assert_eq!(request.event, "record.cat");
        assert_eq!(request.position, [21.0, 12.0, -37.0]);
        assert_eq!(request.master_gain, 0.75);
        engine.play_record(None, [0; 3]);
        assert!(matches!(receiver.try_recv(), Ok(Request::Record(None))));
    }

    /// AUDIO-34: a new positional sound is admitted against the active camera, while
    /// the gain still rolls off from the listener.
    #[test]
    fn positional_sounds_are_admitted_against_the_camera() {
        let (sender, receiver) = channel();
        let engine = AudioEngine {
            requests: Some(sender),
            controls: Arc::new(Controls::default()),
            subtitle_keys: HashMap::new(),
            subtitles: Mutex::default(),
        };
        engine.controls.available.store(true, Relaxed);
        let head = [0.0, 0.0, 0.0];
        // Beyond 16 blocks of the head, but inside range of a third-person camera.
        engine.play_sound_at(
            "random.click",
            SoundCategory::World,
            [20.0, 0.0, 0.0],
            head,
            1.0,
            1.0,
        );
        assert!(receiver.try_recv().is_err());
        engine.set_camera_position([10.0, 0.0, 0.0]);
        engine.play_sound_at(
            "random.click",
            SoundCategory::World,
            [20.0, 0.0, 0.0],
            head,
            1.0,
            1.0,
        );
        assert!(receiver.try_recv().is_ok());
        // Near the head but beyond 16 blocks of the camera: culled.
        engine.set_camera_position([-10.0, 0.0, 0.0]);
        engine.play_sound_at(
            "random.click",
            SoundCategory::World,
            [8.0, 0.0, 0.0],
            head,
            1.0,
            1.0,
        );
        assert!(receiver.try_recv().is_err());
    }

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
}
