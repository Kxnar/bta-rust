use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bta_assets::SoundIndex;
use bta_assets::sounds::SoundEvent;
use bta_core::rng::JavaRandom;
use rodio::mixer::Mixer;
use rodio::{Decoder, OutputStreamBuilder, Sink, Source};

use crate::{Controls, MAX_VOICES, Placement, PlayRequest, RecordRequest, Request, record_codec};

mod hrtf;

const UPDATE_INTERVAL: Duration = Duration::from_millis(10);
type SoundBytes = Arc<[u8]>;

pub(super) fn run(sounds: &SoundIndex, controls: &Controls, requests: &Receiver<Request>) {
    let failed = Arc::new(AtomicBool::new(false));
    let stream_failed = Arc::clone(&failed);
    let stream = OutputStreamBuilder::from_default_device().and_then(|builder| {
        builder
            .with_sample_rate(hrtf::RATE)
            .with_error_callback(move |error| {
                stream_failed.store(true, Relaxed);
                tracing::debug!(%error, "audio output failed");
            })
            .open_stream_or_fallback()
    });
    let mut stream = match stream {
        Ok(stream) => stream,
        Err(error) => {
            tracing::debug!(%error, "audio output unavailable");
            return;
        }
    };
    stream.log_on_drop(false);
    let mut output = Output {
        mixer: stream.mixer(),
        listener: Listener::default(),
        stereo: stream.config().channel_count() == 2,
    };
    // Rodio's mixer returns None when every voice ends. Keep a silent source so
    // the output callback keeps polling and later sounds still start.
    output.mixer.add(rodio::source::Zero::new(
        if output.stereo { 2 } else { 1 },
        hrtf::RATE,
    ));

    let mut voices = Voices::default();
    let mut cache = HashMap::new();
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as i64);
    let mut rng = JavaRandom::new(seed);
    let mut music_controls = controls.music_controls();
    let mut music: Option<Sink> = None;
    let mut record: Option<RecordVoice> = None;
    let mut preview: Option<Sink> = None;
    controls.available.store(!failed.load(Relaxed), Relaxed);

    while !failed.load(Relaxed) {
        let request = requests.recv_timeout(UPDATE_INTERVAL);
        if music.as_ref().is_some_and(Sink::empty) {
            music = None;
            controls.music_playing.store(false, Relaxed);
        }
        if record
            .as_ref()
            .is_some_and(|active| active.playing.sink.empty())
        {
            record = None;
            controls.record_playing.store(false, Relaxed);
        }
        let listener = controls.listener.lock().map_or(Listener::default(), |p| *p);
        if output.listener != listener {
            output.listener = listener;
            voices.update_listener(listener);
            if let Some(active) = &record {
                active.update_listener(listener);
            }
        }
        let new_controls = controls.music_controls();
        let (music_gain, muted) = new_controls;
        if new_controls != music_controls {
            music_controls = new_controls;
            if music_gain == 0.0 && music.take().is_some() {
                controls.music_playing.store(false, Relaxed);
            } else if let Some(music) = &music {
                music.set_volume(if muted { 0.0 } else { music_gain });
            }
        }
        match request {
            Ok(Request::Play(request)) => {
                if let Some(sound) = resolve(sounds, &request, &mut rng) {
                    voices.start(sound.priority, sound.position, || {
                        let decoder = load_sound(sounds, &mut cache, sound.file)?;
                        Some(start_sink(output, decoder, &sound))
                    });
                }
            }
            Ok(Request::Preview(request)) => {
                drop(preview.take());
                preview = request.and_then(|request| {
                    let sound = resolve(sounds, &request, &mut rng)?;
                    let decoder = load_sound(sounds, &mut cache, sound.file)?;
                    Some(start_sink(output, decoder, &sound).sink)
                });
            }
            Ok(Request::Music(event)) => {
                drop(music.take());
                if event.is_none() {
                    drop(record.take());
                    controls.record_playing.store(false, Relaxed);
                }
                let track = event
                    .filter(|_| record.is_none() && music_gain > 0.0)
                    .and_then(|event| {
                        let request = PlayRequest {
                            event,
                            slider_gain: if muted { 0.0 } else { music_gain },
                            volume: 1.0,
                            pitch: 1.0,
                            placement: Placement::Unattenuated,
                        };
                        let sound = resolve(sounds, &request, &mut rng)?;
                        let sink = start_streamed_sink(sounds, output, &sound)?;
                        if let Some((title, artist)) = sound.credit
                            && let Ok(mut now) = controls.now_playing.lock()
                        {
                            *now = Some((title.to_owned(), artist.to_owned()));
                        }
                        Some(sink.sink)
                    });
                controls.music_playing.store(track.is_some(), Relaxed);
                music = track;
            }
            Ok(Request::Record(request)) => {
                drop(record.take());
                if let Some(request) = request
                    && let Some(sound) = resolve_record(sounds, &request, &mut rng)
                {
                    drop(music.take());
                    controls.music_playing.store(false, Relaxed);
                    record = RecordVoice::start(sounds, output, sound, request.position, listener);
                }
                controls.record_playing.store(record.is_some(), Relaxed);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    controls.available.store(false, Relaxed);
    controls.music_playing.store(false, Relaxed);
    controls.record_playing.store(false, Relaxed);
}

#[derive(Default)]
struct Voices {
    slots: [Option<Voice>; MAX_VOICES],
    next: usize,
}

struct Voice {
    playing: Playing,
    priority: bool,
    position: Option<PositionalGain>,
}

impl Voices {
    fn start(
        &mut self,
        priority: bool,
        position: Option<PositionalGain>,
        create: impl FnOnce() -> Option<Playing>,
    ) {
        let mut indices = (0..MAX_VOICES).map(|offset| (self.next + offset) % MAX_VOICES);
        let slot = indices
            .clone()
            .find(|&slot| {
                self.slots[slot]
                    .as_ref()
                    .is_none_or(|voice| voice.playing.sink.empty())
            })
            .or_else(|| {
                indices.find(|&slot| {
                    self.slots[slot]
                        .as_ref()
                        .is_some_and(|voice| !voice.priority)
                })
            });
        if let Some(slot) = slot
            && let Some(playing) = create()
        {
            self.slots[slot] = Some(Voice {
                playing,
                priority,
                position,
            });
            self.next = (slot + 1) % MAX_VOICES;
        }
    }
    fn update_listener(&self, listener: Listener) {
        for voice in self.slots.iter().flatten() {
            if let Some(position) = voice.position
                && !voice.playing.sink.empty()
            {
                position.update(&voice.playing, listener);
            }
        }
    }
}

// Positive yaw turns from +Z
// towards -X, so the listener's right at zero yaw is -X.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Listener {
    pub position: [f32; 3],
    pub yaw: f32,
}

impl Listener {
    fn angles(self, source: [f32; 3]) -> [f32; 2] {
        let [x, y, z] = std::array::from_fn(|i| source[i] - self.position[i]);
        let horizontal = x.hypot(z);
        if horizontal == 0. && y == 0. {
            return hrtf::LOCAL;
        }
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        let right = -x * cos - z * sin;
        let front = z * cos - x * sin;
        [right.atan2(front), y.atan2(horizontal)]
    }
}

// Publish both angles together without taking a lock on the mixer thread.
#[derive(Clone)]
struct Pan(Arc<AtomicU64>);

impl Pan {
    fn set(&self, [azimuth, elevation]: [f32; 2]) {
        self.0.store(
            (u64::from(azimuth.to_bits()) << 32) | u64::from(elevation.to_bits()),
            Relaxed,
        );
    }

    fn get(&self) -> [f32; 2] {
        let bits = self.0.load(Relaxed);
        [
            f32::from_bits((bits >> 32) as u32),
            f32::from_bits(bits as u32),
        ]
    }
}

struct Playing {
    sink: Sink,
    pan: Option<Pan>,
}

#[derive(Clone, Copy)]
struct Output<'a> {
    mixer: &'a Mixer,
    listener: Listener,
    stereo: bool,
}

fn start_sink(
    output: Output<'_>,
    source: impl Source + Send + 'static,
    sound: &ResolvedSound<'_>,
) -> Playing {
    let (sink, queue) = Sink::new();
    sink.set_volume(sound.gain);
    // OpenAL auto-spatializes mono. Stereo retains its channel positions at any distance.
    let headphones = output.stereo && matches!(source.channels(), 1 | 2);
    let pan = sound
        .position
        .filter(|_| headphones && source.channels() == 1)
        .map(|position| {
            let pan = Pan(Arc::default());
            pan.set(output.listener.angles(position.position));
            pan
        });
    let source = Resampler::new(source, sound.pitch, hrtf::RATE);
    let voice = VoiceOutput {
        channels: source.channels(),
        rate: source.sample_rate(),
        queue,
    };
    sink.append(source);
    if headphones {
        output.mixer.add(hrtf::Headphones::new(voice, pan.clone()));
    } else {
        output.mixer.add(voice);
    }
    Playing { sink, pan }
}

// Each sink plays one fixed-format clip. Rodio 0.21's empty queue advertises
// mono 48 kHz until its first next(), but the mixer configures its resampler
// before then. Supply the clip format up front, including its pitch adjustment.
struct VoiceOutput {
    queue: rodio::queue::SourcesQueueOutput,
    channels: u16,
    rate: u32,
}

impl Iterator for VoiceOutput {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        self.queue.next()
    }
}

impl Source for VoiceOutput {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Resamples a source with pitch scaling directly to `target_rate` using `f64`
/// phase math. Rodio's `SampleRateConverter` multiplies `from * pos` in `u32`,
/// which overflows for high-rate clips (e.g. 176.4 kHz `tile/scrape.ogg` or
/// 192 kHz cave sounds) at non-integer pitch ratios. It also normalizes
/// `current_span_len` to `None` so zero-length Vorbis packets are not dropped.
struct Resampler<S> {
    input: S,
    channels: usize,
    target_rate: u32,
    step: f64,
    out_frame: u64,
    cur_frame: u64,
    cur: Vec<f32>,
    next: Vec<f32>,
    out_ch: usize,
}

impl<S: Source> Resampler<S> {
    fn new(mut input: S, pitch: f32, target_rate: u32) -> Self {
        let channels = usize::from(input.channels().max(1));
        let input_rate = input.sample_rate();
        let raw_step = f64::from(input_rate) * f64::from(pitch) / f64::from(target_rate);
        let step = if raw_step.is_finite() && raw_step > 0.0 {
            raw_step
        } else {
            1.0
        };
        let (mut cur, mut next) = (Vec::new(), Vec::new());
        if step != 1.0 {
            read_frame(&mut input, &mut cur, channels);
            read_frame(&mut input, &mut next, channels);
        }
        Self {
            input,
            channels,
            target_rate,
            step,
            out_frame: 0,
            cur_frame: 0,
            cur,
            next,
            out_ch: 0,
        }
    }

    fn advance_frame(&mut self) {
        self.cur_frame += 1;
        std::mem::swap(&mut self.cur, &mut self.next);
        read_frame(&mut self.input, &mut self.next, self.channels);
    }
}

fn read_frame<I: Iterator<Item = f32>>(input: &mut I, out: &mut Vec<f32>, channels: usize) {
    out.clear();
    for _ in 0..channels {
        match input.next() {
            Some(sample) => out.push(sample),
            None => break,
        }
    }
}

impl<S: Source> Iterator for Resampler<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.step == 1.0 {
            return self.input.next();
        }
        if self.out_ch == 0 {
            let target_pos = self.out_frame as f64 * self.step;
            let target_frame = target_pos.floor() as u64;
            while self.cur_frame < target_frame {
                self.advance_frame();
                if self.cur.is_empty() {
                    return None;
                }
            }
        }
        if self.out_ch >= self.cur.len() {
            return None;
        }
        let target_pos = self.out_frame as f64 * self.step;
        let frac = (target_pos - self.cur_frame as f64) as f32;
        let cur = self.cur[self.out_ch];
        let sample = match self.next.get(self.out_ch) {
            Some(&next) if frac != 0.0 => cur + (next - cur) * frac,
            _ => cur,
        };
        self.out_ch += 1;
        if self.out_ch == self.channels {
            self.out_ch = 0;
            self.out_frame += 1;
        }
        Some(sample)
    }
}

impl<S: Source> Source for Resampler<S> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        self.channels as u16
    }

    fn sample_rate(&self) -> u32 {
        self.target_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Records have their own streaming source, admitted independent of distance.
struct RecordVoice {
    playing: Playing,
    position: PositionalGain,
}

#[derive(Clone, Copy)]
struct PositionalGain {
    position: [f32; 3],
    gain: f32,
    range: f32,
}

impl PositionalGain {
    fn at(self, listener: [f32; 3]) -> f32 {
        let [x, y, z] = std::array::from_fn(|i| self.position[i] - listener[i]);
        self.with_distance((x * x + y * y + z * z).sqrt())
    }

    fn with_distance(self, distance: f32) -> f32 {
        if distance <= 0.0 {
            self.gain
        } else if distance >= self.range {
            0.0
        } else {
            self.gain * (1.0 - distance / self.range)
        }
    }

    fn update(self, playing: &Playing, listener: Listener) {
        if let Some(pan) = &playing.pan {
            pan.set(listener.angles(self.position));
        }
        let sink = &playing.sink;
        let gain = self.at(listener.position);
        if gain != sink.volume() {
            sink.set_volume(gain);
        }
    }
}

impl RecordVoice {
    fn start(
        sounds: &SoundIndex,
        output: Output<'_>,
        mut sound: ResolvedSound<'_>,
        position: [f32; 3],
        listener: Listener,
    ) -> Option<Self> {
        let position = PositionalGain {
            position,
            gain: sound.gain,
            range: sound.attenuation_distance,
        };
        sound.gain = position.at(listener.position);
        sound.position = Some(position);
        let sink = start_streamed_sink(sounds, output, &sound)?;
        Some(Self {
            playing: sink,
            position,
        })
    }

    fn update_listener(&self, listener: Listener) {
        self.position.update(&self.playing, listener);
    }
}

fn start_streamed_sink(
    sounds: &SoundIndex,
    output: Output<'_>,
    sound: &ResolvedSound<'_>,
) -> Option<Playing> {
    let path = sounds.find_file(sound.file)?;
    if record_codec::is_mus(&path) {
        // MUS obfuscation depends on all preceding bytes. Decode the compressed
        // container once so that the Vorbis decoder can seek without restarting it.
        let bytes = record_codec::read_compressed(&path).ok()?;
        let source = Decoder::new_vorbis(Cursor::new(bytes)).ok()?;
        Some(start_sink(output, source, sound))
    } else {
        let file = std::fs::File::open(path).ok()?;
        let source = Decoder::new_vorbis(std::io::BufReader::new(file)).ok()?;
        Some(start_sink(output, source, sound))
    }
}

fn resolve_record<'a>(
    sounds: &'a SoundIndex,
    record: &RecordRequest,
    rng: &mut JavaRandom,
) -> Option<ResolvedSound<'a>> {
    resolve(
        sounds,
        &PlayRequest {
            event: record.event.clone(),
            slider_gain: record.master_gain,
            volume: 1.0,
            pitch: 1.0,
            placement: Placement::Streaming,
        },
        rng,
    )
}

struct ResolvedSound<'a> {
    file: &'a str,
    gain: f32,
    priority: bool,
    pitch: f32,
    attenuation_distance: f32,
    position: Option<PositionalGain>,
    /// MusicToast credit (`title`, `author`) of the chosen entry.
    credit: Option<(&'a str, &'a str)>,
}

fn resolve<'a>(
    index: &'a SoundIndex,
    request: &PlayRequest,
    rng: &mut JavaRandom,
) -> Option<ResolvedSound<'a>> {
    let (mut event, mut volume, mut pitch) =
        (request.event.as_str(), request.volume, request.pitch);

    // Select by weight at each event link so an alias with many variants gets
    // the same share as any other entry with the same weight.
    for _ in 0..=8 {
        let definition = lookup(index, event)?;
        let total: f64 = definition
            .sounds
            .iter()
            .map(|entry| f64::from(entry.weight))
            .sum();
        let mut roll = rng.next_double() * total;
        let entry = definition.sounds.iter().find(|entry| {
            roll -= f64::from(entry.weight);
            roll < 0.0
        })?;
        if entry.is_event && matches!(request.placement, Placement::Streaming) {
            // playMusic follows a link with the original call's gain and pitch.
            event = &entry.name;
            continue;
        }
        pitch *= entry.pitch;
        if !pitch.is_finite() {
            return None;
        }
        let attenuation_distance = entry.attenuation_distance();
        let range = attenuation_distance * volume.max(1.0);
        let (base_volume, priority) = match request.placement {
            Placement::Positional { distance, .. } => {
                if distance > range {
                    return None;
                }
                (volume.min(1.0), volume > 1.0)
            }
            Placement::Global => (volume.min(1.0) * 0.25, false),
            Placement::Unattenuated => (volume, false),
            Placement::Streaming => (volume, true),
        };
        if entry.is_event {
            volume *= entry.volume;
            if !volume.is_finite() || volume <= 0.0 {
                return None;
            }
            event = &entry.name;
            continue;
        }
        if !entry.volume.is_finite() || entry.volume <= 0.0 {
            return None;
        }
        // The backend clamps the source gain before applying distance falloff.
        let gain = (base_volume * request.slider_gain * entry.volume).clamp(0.0, 1.0);
        let position = match request.placement {
            Placement::Positional { position, distance } => {
                let spatial = PositionalGain {
                    position,
                    gain,
                    range,
                };
                (Some(spatial), spatial.with_distance(distance))
            }
            _ => (None, gain),
        };
        return Some(ResolvedSound {
            file: &entry.name,
            gain: position.1,
            priority,
            // The Java sound source clamps after applying the selected entry's pitch.
            pitch: pitch.clamp(0.5, 2.0),
            attenuation_distance,
            position: position.0,
            credit: entry
                .title
                .as_deref()
                .map(|t| (t, entry.artist.as_deref().unwrap_or(""))),
        });
    }
    None
}

/// `SoundRepository.getSoundEvent`, plus the pre-1.0 names some callers still use.
fn lookup<'a>(index: &'a SoundIndex, event: &str) -> Option<&'a SoundEvent> {
    index
        .events
        .get(event)
        .or_else(|| index.events.get(alias(event)?))
}

/// The BTA event behind a legacy event name.
pub(crate) fn alias(event: &str) -> Option<&'static str> {
    Some(match event {
        "ui.button.click" => "random.click",
        "dig.stone" => "step.stone",
        "dig.grass" => "step.grass",
        "dig.wood" => "step.wood",
        "dig.sand" => "step.sand",
        "dig.glass" => "random.glass",
        "dig.cloth" => "step.cloth",
        "dig.snow" => "step.snow",
        _ => return None,
    })
}

fn load_sound<'a>(
    index: &SoundIndex,
    cache: &mut HashMap<&'a str, Option<SoundBytes>>,
    file: &'a str,
) -> Option<Decoder<Cursor<SoundBytes>>> {
    if Path::new(file).is_absolute() {
        return None;
    }
    let bytes = cache.entry(file).or_insert_with(|| {
        let path = index.find_file(file)?;
        record_codec::read_compressed(&path)
            .ok()
            .filter(|bytes| !bytes.is_empty())
            .map(Arc::from)
    });
    match Decoder::new_vorbis(Cursor::new(Arc::clone(bytes.as_ref()?))) {
        Ok(decoder) => Some(decoder),
        Err(_) => {
            *bytes = None;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_assets::{PreparedAssets, paths, sounds::parse_sounds_json};
    use rodio::mixer::mixer;
    use rodio::source::Zero;

    fn request(event: &str) -> PlayRequest {
        PlayRequest {
            event: event.into(),
            slider_gain: 1.0,
            volume: 0.5,
            pitch: 1.0,
            placement: Placement::Unattenuated,
        }
    }

    #[test]
    fn resolve_pitch_weights_gain_and_errors() {
        let sounds = SoundIndex {
            events: parse_sounds_json(
                r#"{
                    "bow": {"sounds": ["bow.ogg"]},
                    "scaled": {"sounds": [{"name": "bow.ogg", "pitch": 0.75}]}
                }"#,
            )
            .unwrap(),
            ..SoundIndex::default()
        };
        let mut rng = JavaRandom::new(42);
        for (event, pitch, expected) in [
            ("bow", -2.5, 0.5),
            ("bow", 0.3, 0.5),
            ("bow", 0.5, 0.5),
            ("bow", 1.5, 1.5),
            ("bow", 2.0, 2.0),
            ("bow", 2.5, 2.0),
            ("scaled", -0.65, 0.5),
        ] {
            let sound = resolve(
                &sounds,
                &PlayRequest {
                    pitch,
                    ..request(event)
                },
                &mut rng,
            )
            .unwrap();
            assert_eq!(sound.pitch, expected);
            // The first frame must already use the pitched rate and both channels.
            let (mx, mut out) = mixer(2, 48_000);
            let mut samples = vec![0.0; 1024];
            samples[1] = 1.0;
            samples[240] = 1.0;
            let source = rodio::buffer::SamplesBuffer::new(2, 48_000, samples);
            let _sink = start_sink(
                Output {
                    listener: Listener::default(),
                    mixer: &mx,
                    stereo: false,
                },
                source,
                &sound,
            );
            let frames: Vec<_> = out.by_ref().take(512).collect();
            assert_eq!(frames[0], 0.0);
            assert_eq!(frames[1], sound.gain);
            assert_eq!(frames[2 * (120.0 / expected) as usize], sound.gain);
        }

        let sounds = SoundIndex {
            events: parse_sounds_json(
                r#"{
                "ui.button.click": {"sounds": [
                    {"name": "ignored.ogg", "weight": 0},
                    {"name": "click", "type": "event", "volume": 0.5, "pitch": 2}
                ]},
                "click": {"sounds": [
                    {"name": "click1.ogg", "volume": 0.5, "pitch": 0.75, "weight": 1},
                    {"name": "click2.ogg", "volume": 0.5, "pitch": 0.75, "weight": 3}
                ]},
                "missing_file": {"sounds": ["missing.ogg"]},
                "cycle": {"sounds": [{"name": "cycle", "type": "event"}]},
                "empty": {"sounds": []},
                "amplified": {"sounds": [{"name": "effect.ogg", "volume": 2}]},
                "linked": {"sounds": [{"name": "amplified", "type": "event", "volume": 2}]}
            }"#,
            )
            .unwrap(),
            ..SoundIndex::default()
        };
        let mut second_variant_count = 0;
        for _ in 0..1000 {
            let sound = resolve(&sounds, &request("ui.button.click"), &mut rng).unwrap();
            assert_eq!((sound.gain, sound.pitch), (0.125, 1.5));
            if sound.file == "click2.ogg" {
                second_variant_count += 1;
            }
        }
        assert!((700..800).contains(&second_variant_count));
        for name in ["missing_event", "cycle", "empty"] {
            assert!(resolve(&sounds, &request(name), &mut rng).is_none());
        }
        let sound = resolve(&sounds, &request("missing_file"), &mut rng).unwrap();
        assert!(load_sound(&sounds, &mut HashMap::new(), sound.file).is_none());
        let mut invalid_cache = HashMap::from([("bad.ogg", Some(Arc::from(&b"invalid OGG"[..])))]);
        assert!(load_sound(&sounds, &mut invalid_cache, "bad.ogg").is_none());
        assert!(invalid_cache["bad.ogg"].is_none());

        let mut req = request("amplified");
        req.volume = 1.0;
        req.placement = Placement::Positional {
            position: [0.0; 3],
            distance: 12.0,
        };
        let sound = resolve(&sounds, &req, &mut rng).unwrap();
        assert_eq!((sound.gain, sound.priority), (0.25, false));
        req.slider_gain = 0.25;
        assert_eq!(resolve(&sounds, &req, &mut rng).unwrap().gain, 0.125);
        req.slider_gain = 1.0;
        req.event = "linked".into();
        let sound = resolve(&sounds, &req, &mut rng).unwrap();
        assert_eq!((sound.gain, sound.priority), (0.625, true));
        req.volume = 10.0;
        req.placement = Placement::Positional {
            position: [0.0; 3],
            distance: 80.0,
        };
        assert_eq!(resolve(&sounds, &req, &mut rng).unwrap().gain, 0.75);
        req.placement = Placement::Global;
        let sound = resolve(&sounds, &req, &mut rng).unwrap();
        assert_eq!((sound.gain, sound.priority), (0.5, false));
    }

    fn pull_mixer(
        out: &mut rodio::mixer::MixerSource,
        samples: usize,
    ) -> (f32, Duration) {
        let started = std::time::Instant::now();
        let mut peak = 0.0_f32;
        let mut slowest = Duration::ZERO;
        for _ in 0..samples {
            let step = std::time::Instant::now();
            let sample = out.next().expect("mixer ended");
            slowest = slowest.max(step.elapsed());
            peak = peak.max(sample.abs());
        }
        (peak, started.elapsed().max(slowest))
    }

    #[test]
    fn high_rate_pitched_voice_keeps_concurrent_and_subsequent_mixer_voices() {
        // These rates * pitch products are coprime to 48_000 and exceed u32::MAX,
        // which overflows rodio 0.21's SampleRateConverter::next() and stalls the mixer.
        for (src_rate, pitch, stereo) in [
            (176_400, 0.5501_f32, true),
            (176_400, 0.5501_f32, false),
            (192_000, 0.517311_f32, true),
        ] {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let (mx, mut out) = mixer(2, hrtf::RATE);
                mx.add(rodio::buffer::SamplesBuffer::new(
                    1,
                    hrtf::RATE,
                    vec![0.25; hrtf::RATE as usize * 2],
                ));
                let samples = vec![0.5; (src_rate / 4) as usize];
                let source = rodio::buffer::SamplesBuffer::new(1, src_rate, samples);
                let _playing = start_sink(
                    Output {
                        listener: Listener::default(),
                        mixer: &mx,
                        stereo,
                    },
                    source,
                    &ResolvedSound {
                        file: "tile/scrape.ogg",
                        gain: 1.0,
                        pitch,
                        priority: false,
                        attenuation_distance: 16.0,
                        position: Some(PositionalGain {
                            position: [0.0, 0.0, 1.0],
                            gain: 1.0,
                            range: 16.0,
                        }),
                        credit: None,
                    },
                );
                let (during_peak, during_time) = pull_mixer(&mut out, 48_000);
                mx.add(rodio::buffer::SamplesBuffer::new(
                    1,
                    hrtf::RATE,
                    vec![0.4; 12_000],
                ));
                let (after_peak, after_time) = pull_mixer(&mut out, 12_000);
                let _ = tx.send((during_peak, during_time, after_peak, after_time));
            });
            let (during_peak, during_time, after_peak, after_time) = rx
                .recv_timeout(Duration::from_secs(2))
                .expect("high-rate pitched voice stalled mixer");
            assert!(
                during_time < Duration::from_millis(250),
                "concurrent mix stalled ({src_rate} Hz @ {pitch}, stereo={stereo}): {during_time:?}"
            );
            assert!(during_peak > 0.05, "concurrent tone went silent");
            assert!(
                after_time < Duration::from_millis(250),
                "subsequent mix stalled ({src_rate} Hz @ {pitch}, stereo={stereo}): {after_time:?}"
            );
            assert!(after_peak > 0.05, "subsequent tone went silent");
        }
    }

    #[test]
    fn statue_scrape_keeps_concurrent_and_subsequent_mixer_voices() {
        if !paths::version_root().join(paths::CURRENT_POINTER).exists() {
            println!("SKIP: no prepared BTA cache");
            return;
        }
        let assets = PreparedAssets::load_default().expect("load prepared BTA cache");
        let scrape = assets
            .sounds
            .resolve_event("tile.scrape")
            .first()
            .map(|entry| entry.name.clone())
            .expect("tile.scrape event");
        let mut cache = HashMap::new();
        let mut decoder =
            load_sound(&assets.sounds, &mut cache, &scrape).expect("decode tile.scrape");
        assert_eq!(decoder.sample_rate(), 176_400);
        let decoded = decoder.by_ref().take(2_000_000).count();
        assert!(decoded > 0, "tile.scrape decoded no samples");

        let dir = std::env::temp_dir().join(format!(
            "bta-scrape-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("tile")).unwrap();
        std::fs::write(dir.join("tile/scrape.ogg"), []).unwrap();
        let empty = SoundIndex {
            roots: vec![dir.clone()],
            ..assets.sounds.clone()
        };
        assert!(
            load_sound(&empty, &mut HashMap::new(), "tile/scrape.ogg").is_none(),
            "empty scrape.ogg must play nothing"
        );
        let _ = std::fs::remove_dir_all(&dir);

        let sound = ResolvedSound {
            file: "tile/scrape.ogg",
            gain: 1.0,
            pitch: 0.5,
            priority: false,
            attenuation_distance: 16.0,
            position: Some(PositionalGain {
                position: [0.0, 0.0, 1.0],
                gain: 1.0,
                range: 16.0,
            }),
            credit: None,
        };

        let (tx, rx) = std::sync::mpsc::channel();
        let sounds = assets.sounds.clone();
        std::thread::spawn(move || {
            let (mx, mut out) = mixer(2, 48_000);
            mx.add(rodio::buffer::SamplesBuffer::new(
                1,
                48_000,
                vec![0.25; 48_000 * 3],
            ));
            let decoder = load_sound(&sounds, &mut HashMap::new(), "tile/scrape.ogg").unwrap();
            let _playing = start_sink(
                Output {
                    listener: Listener::default(),
                    mixer: &mx,
                    stereo: true,
                },
                decoder,
                &ResolvedSound {
                    file: "tile/scrape.ogg",
                    gain: 1.0,
                    pitch: 0.5501,
                    priority: false,
                    attenuation_distance: 16.0,
                    position: Some(PositionalGain {
                        position: [0.0, 0.0, 1.0],
                        gain: 1.0,
                        range: 16.0,
                    }),
                    credit: None,
                },
            );
            let (during_peak, during_time) = pull_mixer(&mut out, 96_000);
            mx.add(rodio::buffer::SamplesBuffer::new(
                1,
                48_000,
                vec![0.4; 24_000],
            ));
            let (after_peak, after_time) = pull_mixer(&mut out, 24_000);
            let _ = tx.send((during_peak, during_time, after_peak, after_time));
        });
        let (during_peak, during_time, after_peak, after_time) = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("tile.scrape mixer stalled");
        assert!(
            during_time < Duration::from_millis(250),
            "concurrent mix stalled: {during_time:?}"
        );
        assert!(
            during_peak > 0.05,
            "concurrent tone went silent while tile.scrape played"
        );
        assert!(
            after_time < Duration::from_millis(250),
            "subsequent mix stalled: {after_time:?}"
        );
        assert!(
            after_peak > 0.05,
            "subsequent sound went silent after tile.scrape"
        );
        let _ = sound;
    }

    #[test]
    fn voices_and_positional_gain() {
        let (mx, mut frames) = mixer(2, 48_000);
        let position = PositionalGain {
            position: [0., 0., 1.],
            gain: 1.,
            range: 16.,
        };
        let sound = ResolvedSound {
            file: "pan",
            gain: position.at([0.; 3]),
            pitch: 1.,
            priority: false,
            attenuation_distance: 16.,
            position: Some(position),
            credit: None,
        };
        let mut impulses = vec![0.; 1024];
        impulses.iter_mut().step_by(128).for_each(|v| *v = 1.);
        let playing = start_sink(
            Output {
                listener: Listener::default(),
                mixer: &mx,
                stereo: true,
            },
            rodio::buffer::SamplesBuffer::new(1, 48_000, impulses),
            &sound,
        );
        let mut turn = |yaw| {
            position.update(
                &playing,
                Listener {
                    position: [0.; 3],
                    yaw,
                },
            );
            let mut ears = [[0.; 128]; 2];
            for i in 0..128 {
                for ear in &mut ears {
                    ear[i] = frames.next().unwrap();
                }
            }
            ears
        };
        let front = turn(0.);
        let left = turn(90.);
        let rear = turn(180.);
        let right = turn(270.);
        assert_eq!(front[0], front[1]);
        assert_ne!(front, rear);
        for (a, b) in left[0].iter().zip(right[1]) {
            assert!((a - b).abs() < 0.00001);
        }
        assert!(left[0][0].abs() > 0.01);
        assert!(left[1][..40].iter().all(|&v| v == 0.));
        let (mx1, mut output) = mixer(1, 44_100);
        let mut voices = Voices::default();
        let create = |samples, volume| {
            let sink = Sink::connect_new(&mx1);
            sink.set_volume(volume);
            sink.append(Zero::new_samples(1, 44_100, samples));
            Some(Playing { sink, pan: None })
        };
        for slot in 0..28 {
            let samples = if slot == 3 { 32 } else { 44_100 };
            voices.start(slot != 1 && slot != 2, None, || create(samples, 1.0));
        }
        assert_eq!(voices.next, 0);
        voices.start(false, None, || None);
        assert_eq!(voices.next, 0);
        voices.start(true, None, || create(44_100, 0.5));
        assert_eq!(voices.next, 2);
        assert!(voices.slots[1].as_ref().unwrap().priority);

        // Rodio's sink initially feeds the mixer a block of idle silence.
        for _ in 0..2048 {
            output.next();
        }
        voices.start(true, None, || create(44_100, 0.5));
        assert_eq!(voices.next, 4);
        assert!(!voices.slots[2].as_ref().unwrap().priority);
        voices.start(true, None, || create(44_100, 0.5));
        assert_eq!(voices.next, 3);
        assert!(voices.slots[2].as_ref().unwrap().priority);
        voices.start(true, None, || {
            panic!("all 28 playing channels have priority")
        });
        let (mx, _output) = mixer(1, 44_100);
        let mut voices = Voices::default();
        voices.start(
            false,
            Some(PositionalGain {
                position: [8., 4., 2.],
                gain: 0.8,
                range: 16.0,
            }),
            || {
                let sink = Sink::connect_new(&mx);
                sink.append(Zero::new_samples(1, 44_100, 44_100));
                Some(Playing { sink, pan: None })
            },
        );
        for (distance, expected) in [(8., 0.4), (17., 0.0), (4., 0.6)] {
            voices.update_listener(Listener {
                position: [8. + distance, 4., 2.],
                yaw: 0.,
            });
            assert_eq!(
                voices.slots[0].as_ref().unwrap().playing.sink.volume(),
                expected
            );
        }
        let index = SoundIndex {
            events: parse_sounds_json(r#"{
                "record.relay": {"sounds": [{"name": "record.cat", "type": "event", "volume": 0.1, "pitch": 2}]},
                "record.cat": {"sounds": [{"name": "record/cat.mus", "volume": 0.5, "attenuation_distance": 64}]}
            }"#).unwrap(),
            ..SoundIndex::default()
        };
        let request = RecordRequest {
            event: "record.relay".into(),
            position: [6.0, 8.0, 10.0],
            master_gain: 0.8,
        };
        let sound = resolve_record(&index, &request, &mut JavaRandom::new(0)).unwrap();
        assert_eq!(sound.file, "record/cat.mus");
        assert_eq!(sound.gain, 0.4);
        assert_eq!(sound.pitch, 1.0);
        assert_eq!(sound.attenuation_distance, 64.0);
        for (distance, expected) in [(0.0, 0.4), (32.0, 0.2), (64.0, 0.0), (80.0, 0.0)] {
            assert_eq!(
                PositionalGain {
                    position: request.position,
                    gain: sound.gain,
                    range: sound.attenuation_distance,
                }
                .at([6.0 + distance, 8.0, 10.0]),
                expected
            );
        }
    }

    #[test]
    #[ignore = "local prepared cache decode; run with --ignored or gate.py --parity"]
    fn decodes_prepared_bta_sounds_and_records() {
        if !paths::version_root().join(paths::CURRENT_POINTER).exists() {
            println!("SKIP: no prepared BTA cache");
            return;
        }
        let assets = PreparedAssets::load_default().expect("load prepared BTA cache");
        {
            let (mx, mut out) = mixer(2, 48000);
            let sound = resolve(
                &assets.sounds,
                &PlayRequest {
                    volume: 1.,
                    placement: Placement::Global,
                    ..request("random.click")
                },
                &mut JavaRandom::new(1),
            )
            .unwrap();
            let src = load_sound(&assets.sounds, &mut HashMap::new(), sound.file).unwrap();
            let _playing = start_sink(
                Output {
                    listener: Listener::default(),
                    mixer: &mx,
                    stereo: true,
                },
                src,
                &sound,
            );
            // Full-scale GUI request, measured with OpenAL Soft HRTF at 48 kHz.
            // Check both the energy and the stereo image of the default click.
            let mut energy = [0.0_f64; 2];
            let mut cross = 0.;
            for _ in 0..16_000 {
                let l = f64::from(out.next().unwrap());
                let r = f64::from(out.next().unwrap());
                energy[0] += l * l;
                energy[1] += r * r;
                cross += l * r;
            }
            for (actual, reference) in energy.into_iter().zip([0.74945, 0.80855]) {
                assert!((10. * (actual / reference).log10()).abs() < 0.25);
            }
            let correlation = cross / (energy[0] * energy[1]).sqrt();
            assert!(correlation > 0.288 && correlation < 0.348);
        }
        // PlayerLocal's two global cues continue across a listener jump in either direction.
        let mut voices = Voices::default();
        let (mx, mut output) = mixer(2, 44_100);
        let mut rng = JavaRandom::new(42);
        let mut cache = HashMap::new();
        for event in ["portal.trigger", "portal.travel"] {
            let sound = resolve(
                &assets.sounds,
                &PlayRequest {
                    volume: 1.0,
                    placement: Placement::Global,
                    ..request(event)
                },
                &mut rng,
            )
            .unwrap();
            assert!(sound.position.is_none());
            voices.start(sound.priority, sound.position, || {
                let decoder = load_sound(&assets.sounds, &mut cache, sound.file)?;
                Some(start_sink(
                    Output {
                        listener: Listener::default(),
                        mixer: &mx,
                        stereo: true,
                    },
                    decoder,
                    &sound,
                ))
            });
        }
        for head in [[392., 136., 292.], [63., 163., 25.], [392., 136., 292.]] {
            voices.update_listener(Listener {
                position: head,
                yaw: 0.,
            });
            assert_eq!(voices.slots.iter().flatten().count(), 2);
            let peak = output
                .by_ref()
                .take(17_640)
                .map(f32::abs)
                .fold(0., f32::max);
            assert!(peak > 0.0, "silent portal mix at {head:?}");
        }
        let (mixer, _output) = mixer(2, 44_100);
        let mut cache = HashMap::new();
        for (name, event) in &assets.sounds.events {
            if !name.starts_with("record.") {
                continue;
            }
            for entry in &event.sounds {
                if assets.sounds.find_file(&entry.name).is_none() {
                    continue;
                }
                let decoder = load_sound(&assets.sounds, &mut cache, &entry.name)
                    .unwrap_or_else(|| panic!("failed to decode {}", entry.name));
                let rate = decoder.sample_rate();
                let count = decoder.take(rate as usize).count();
                assert!(count > 0, "record is empty: {}", entry.name);
                let sound = ResolvedSound {
                    file: &entry.name,
                    gain: 0.5,
                    pitch: 1.0,
                    priority: true,
                    attenuation_distance: entry.attenuation_distance(),
                    position: None,
                    credit: None,
                };
                let voice = RecordVoice::start(
                    &assets.sounds,
                    Output {
                        listener: Listener::default(),
                        mixer: &mixer,
                        stereo: true,
                    },
                    sound,
                    [0.0; 3],
                    Listener {
                        position: [80.0, 0.0, 0.0],
                        yaw: 0.,
                    },
                )
                .unwrap_or_else(|| panic!("failed to stream {}", entry.name));
                assert!(!voice.playing.sink.empty());
                assert_eq!(voice.playing.sink.volume(), 0.0);
                voice.update_listener(Listener {
                    position: [32.0, 0.0, 0.0],
                    yaw: 0.,
                });
                assert_eq!(voice.playing.sink.volume(), 0.25);
            }
        }
        let engine = crate::AudioEngine::new(&assets, true);
        assert!(!engine.is_available());
        assert_eq!(engine.controls.master(), 1.0);
        engine.set_master_volume(2.0);
        assert_eq!(engine.controls.master(), 1.0);
        engine.set_master_volume(0.4);
        engine.set_master_volume(f32::NAN);
        assert_eq!(engine.controls.master(), 0.4);

        let mut rng = JavaRandom::new(42);
        let mut cache = HashMap::new();
        for event in [
            "ui.button.click",
            "step.grass",
            "step.stone",
            "step.sand",
            "step.wood",
            "dig.stone",
            "dig.grass",
            "dig.wood",
            "dig.sand",
            "dig.glass",
            "dig.cloth",
            "dig.snow",
            "random.pop",
            "random.splash",
            "item.pickup",
        ] {
            engine.play_sound(event, crate::SoundCategory::Gui, 1.0, 1.0);
            let sound = resolve(&assets.sounds, &request(event), &mut rng)
                .unwrap_or_else(|| panic!("{event} did not resolve"));
            let decoder = load_sound(&assets.sounds, &mut cache, sound.file)
                .unwrap_or_else(|| panic!("{} did not decode", sound.file));
            let samples = decoder.count();
            assert!(samples > 0, "{} decoded no samples", sound.file);
            println!("BTA {event} -> {} ({samples} decoded samples)", sound.file);
        }
        // Music streams from disk.
        for event in [
            "music.bta.overworld",
            "music.bta.nether",
            "music.bta.underground",
            "music.original.overworld",
        ] {
            let sound = resolve(&assets.sounds, &request(event), &mut rng)
                .unwrap_or_else(|| panic!("{event} did not resolve"));
            assert!(
                assets.sounds.find_file(sound.file).is_some(),
                "{} missing",
                sound.file
            );
        }
        engine.set_category_volume(crate::SoundCategory::Music, 0.25);
        assert!((engine.effective_volume(crate::SoundCategory::Music) - 0.1).abs() < 1e-6);
        assert!((engine.effective_volume(crate::SoundCategory::World) - 0.4).abs() < 1e-6);
        engine.play_music("music.bta.overworld");
        assert!(!engine.is_music_playing());
        engine.play_sound("missing.event", crate::SoundCategory::World, 1.0, 1.0);
    }
}
