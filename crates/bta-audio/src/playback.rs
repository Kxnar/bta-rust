use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bta_assets::SoundIndex;
use bta_core::rng::JavaRandom;
use rodio::mixer::Mixer;
use rodio::{Decoder, OutputStreamBuilder, Sink, Source};

use crate::{Controls, MAX_VOICES, PlayRequest, Request};

const UPDATE_INTERVAL: Duration = Duration::from_millis(10);
type SoundBytes = Arc<[u8]>;

pub(super) fn run(sounds: &SoundIndex, controls: &Controls, requests: &Receiver<Request>) {
    let failed = Arc::new(AtomicBool::new(false));
    let stream_failed = Arc::clone(&failed);
    let stream = OutputStreamBuilder::from_default_device().and_then(|builder| {
        builder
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

    let mut voices = Vec::with_capacity(MAX_VOICES);
    let mut cache = HashMap::new();
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as i64);
    let mut rng = JavaRandom::new(seed);
    let mut gain = controls.gain();
    let mut music_gain = controls.music_gain();
    let mut music: Option<Voice> = None;
    controls.available.store(!failed.load(Relaxed), Relaxed);

    while !failed.load(Relaxed) {
        let request = requests.recv_timeout(UPDATE_INTERVAL);
        voices.retain(|voice: &Voice| !voice.sink.empty());
        if music.as_ref().is_some_and(|m| m.sink.empty()) {
            music = None;
            controls.music_playing.store(false, Relaxed);
        }
        let new_gain = controls.gain();
        if new_gain != gain {
            gain = new_gain;
            for voice in &voices {
                voice.sink.set_volume((voice.volume * gain).min(1.0));
            }
        }
        let new_music_gain = controls.music_gain();
        if new_music_gain != music_gain {
            music_gain = new_music_gain;
            if let Some(m) = &music {
                m.sink.set_volume((m.volume * music_gain).min(1.0));
            }
        }
        match request {
            Ok(Request::Play(request)) if gain > 0.0 => {
                start_voice(&mut voices, || {
                    let sound = resolve(sounds, &request, &mut rng)?;
                    let decoder = load_sound(sounds, &mut cache, sound.file)?;
                    Some(Voice::new(stream.mixer(), decoder, sound, gain))
                });
            }
            Ok(Request::Music(event)) => {
                if let Some(m) = music.take() {
                    m.sink.stop();
                }
                let track = event.and_then(|event| {
                    let request = PlayRequest {
                        event,
                        volume: 1.0,
                        pitch: 1.0,
                    };
                    let sound = resolve(sounds, &request, &mut rng)?;
                    // Music streams from disk: tracks are minutes long.
                    let path = sounds.find_file(sound.file)?;
                    let file = std::fs::File::open(path).ok()?;
                    let decoder = Decoder::new_vorbis(std::io::BufReader::new(file)).ok()?;
                    if let Some((title, artist)) = sound.credit
                        && let Ok(mut now) = controls.now_playing.lock()
                    {
                        *now = Some((title.to_owned(), artist.to_owned()));
                    }
                    Some(Voice::new(stream.mixer(), decoder, sound, music_gain))
                });
                controls.music_playing.store(track.is_some(), Relaxed);
                music = track;
            }
            Ok(Request::Play(_)) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        controls.active_voices.store(voices.len(), Relaxed);
    }

    controls.available.store(false, Relaxed);
    controls.active_voices.store(0, Relaxed);
    controls.music_playing.store(false, Relaxed);
}

fn start_voice(voices: &mut Vec<Voice>, create: impl FnOnce() -> Option<Voice>) {
    if voices.len() < MAX_VOICES
        && let Some(voice) = create()
    {
        voices.push(voice);
    }
}

struct Voice {
    sink: Sink,
    volume: f32,
}

impl Voice {
    fn new(
        mixer: &Mixer,
        source: impl Source + Send + 'static,
        sound: ResolvedSound<'_>,
        gain: f32,
    ) -> Self {
        let sink = Sink::connect_new(mixer);
        sink.set_volume((sound.volume * gain).min(1.0));
        sink.append(source.speed(sound.pitch));
        Self {
            sink,
            volume: sound.volume,
        }
    }
}

struct ResolvedSound<'a> {
    file: &'a str,
    volume: f32,
    pitch: f32,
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
        let definition = index.events.get(event).or_else(|| {
            index.events.get(match event {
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
        })?;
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
        volume *= entry.volume;
        pitch *= entry.pitch;
        if !volume.is_finite() || volume <= 0.0 || !pitch.is_finite() || pitch <= 0.0 {
            return None;
        }
        if !entry.is_event {
            return Some(ResolvedSound {
                file: &entry.name,
                volume,
                // Keep Rodio's resampling rate and duration in a practical range.
                pitch: pitch.clamp(0.125, 8.0),
                credit: entry
                    .title
                    .as_deref()
                    .map(|t| (t, entry.artist.as_deref().unwrap_or(""))),
            });
        }
        event = &entry.name;
    }
    None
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
        std::fs::read(path).ok().map(Arc::from)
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
            volume: 0.5,
            pitch: 1.0,
        }
    }

    #[test]
    fn resolves_weighted_variants_and_combines_link_multipliers() {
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
                ]}
            }"#,
            )
            .unwrap(),
            ..SoundIndex::default()
        };
        let mut rng = JavaRandom::new(42);
        let mut second_variant_count = 0;
        for _ in 0..1000 {
            let sound = resolve(&sounds, &request("ui.button.click"), &mut rng).unwrap();
            assert_eq!(sound.volume, 0.125);
            assert_eq!(sound.pitch, 1.5);
            match sound.file {
                "click1.ogg" => {}
                "click2.ogg" => second_variant_count += 1,
                other => panic!("unexpected variant: {other}"),
            }
        }
        assert!((700..800).contains(&second_variant_count));
    }

    #[test]
    fn skips_missing_events_files_and_cyclic_links() {
        let sounds = SoundIndex {
            events: parse_sounds_json(
                r#"{
                "missing_file": {"sounds": ["missing.ogg"]},
                "cycle": {"sounds": [{"name": "cycle", "type": "event"}]},
                "empty": {"sounds": []}
            }"#,
            )
            .unwrap(),
            ..SoundIndex::default()
        };
        let mut rng = JavaRandom::new(0);
        for name in ["missing_event", "cycle", "empty"] {
            assert!(resolve(&sounds, &request(name), &mut rng).is_none());
        }
        let sound = resolve(&sounds, &request("missing_file"), &mut rng).unwrap();
        assert!(load_sound(&sounds, &mut HashMap::new(), sound.file).is_none());

        let mut invalid_cache = HashMap::from([("bad.ogg", Some(Arc::from(&b"invalid OGG"[..])))]);
        assert!(load_sound(&sounds, &mut invalid_cache, "bad.ogg").is_none());
        assert!(invalid_cache["bad.ogg"].is_none());
    }

    #[test]
    fn limits_voices_and_admits_more_after_completion_without_output() {
        let (mixer, mut output) = mixer(1, 44_100);
        let mut voices = Vec::new();
        let create = || {
            Some(Voice::new(
                &mixer,
                Zero::new_samples(1, 44_100, 32),
                ResolvedSound {
                    file: "",
                    volume: 1.0,
                    pitch: 1.0,
                    credit: None,
                },
                1.0,
            ))
        };
        for _ in 0..MAX_VOICES {
            start_voice(&mut voices, create);
        }
        assert_eq!(voices.len(), 32);
        start_voice(&mut voices, || {
            panic!("saturated mixer attempted to create a voice")
        });
        // Rodio's sink initially feeds the mixer a block of idle silence.
        for _ in 0..2048 {
            output.next();
        }
        voices.retain(|voice| !voice.sink.empty());
        assert!(voices.is_empty());
        start_voice(&mut voices, create);
        assert_eq!(voices.len(), 1);
    }

    #[test]
    fn resolves_and_decodes_prepared_bta_sounds_without_output() {
        let root = paths::version_root();
        if !root.join(paths::CURRENT_POINTER).exists() {
            println!("SKIP: no active BTA cache under {}", root.display());
            return;
        }
        let assets = PreparedAssets::load_default().expect("load prepared BTA cache");
        let engine = crate::AudioEngine::new(&assets, true);
        assert!(!engine.is_available());
        assert_eq!(engine.master_volume(), 1.0);
        engine.set_master_volume(2.0);
        assert_eq!(engine.master_volume(), 1.0);
        engine.set_master_volume(0.4);
        engine.set_master_volume(f32::NAN);
        engine.set_muted(true);
        assert_eq!(engine.master_volume(), 0.4);
        engine.set_muted(false);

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
            engine.play_event(event, 1.0, 1.0);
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
        engine.set_category_volume(crate::Category::Music, 0.25);
        assert_eq!(engine.category_volume(crate::Category::Music), 0.25);
        engine.play_music("music.bta.overworld");
        assert!(!engine.is_music_playing());
        engine.play_event("missing.event", 1.0, 1.0);
        engine.play_block_sound("glass", true, Some([0.0; 3]), [0.0; 3]);
        assert_eq!(engine.active_voice_count(), 0);
    }
}
