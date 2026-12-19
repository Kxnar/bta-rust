//! BTA `sounds.json` event map (plus the legacy `mojangSounds.json` file list).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundEntry {
    /// File path relative to `sounds/` (e.g. `mob/sheep1.ogg`) or, if `is_event`, another event name.
    pub name: String,
    pub is_event: bool,
    pub title: Option<String>,
    /// MusicToast artist (the `author` field in BTA sounds.json).
    pub artist: Option<String>,
    pub volume: f32,
    pub pitch: f32,
    pub weight: u32,
    pub(crate) stream: bool,
    pub(crate) attenuation_distance: Option<f32>,
}

impl SoundEntry {
    pub fn attenuation_distance(&self) -> f32 {
        self.attenuation_distance.unwrap_or(16.0)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SoundEvent {
    pub(crate) subtitle: Option<String>,
    pub sounds: Vec<SoundEntry>,
}

impl SoundEvent {
    /// `SoundEvent.subtitleKey` (`subtitles.*` in `subtitles.lang`), if any.
    pub fn subtitle(&self) -> Option<&str> {
        self.subtitle.as_deref()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SoundIndex {
    pub events: BTreeMap<String, SoundEvent>,
    /// Paths from `mojangSounds.json` (relative to the legacy resources root).
    pub legacy_files: Vec<String>,
    /// Directories searched (in order) when resolving files.
    #[serde(skip)]
    pub roots: Vec<PathBuf>,
}

pub fn parse_sounds_json(text: &str) -> Result<BTreeMap<String, SoundEvent>> {
    let mut events = BTreeMap::new();
    merge_sounds_json(&mut events, text)?;
    Ok(events)
}

pub(crate) fn merge_sounds_json(
    events: &mut BTreeMap<String, SoundEvent>,
    text: &str,
) -> Result<()> {
    let v: Value = serde_json::from_str(text).context("sounds.json is not valid JSON")?;
    let obj = v.as_object().context("sounds.json root is not an object")?;
    for (name, def) in obj {
        let event = events.entry(name.clone()).or_default();
        let replace = &def["replace"];
        if replace.as_bool() == Some(true)
            || replace
                .as_str()
                .is_some_and(|value| value.eq_ignore_ascii_case("true"))
        {
            *event = SoundEvent::default();
        }
        if let Some(subtitle) = def["subtitle"].as_str() {
            event.subtitle = Some(subtitle.to_owned());
        }
        if let Some(sounds) = def["sounds"].as_array() {
            event.sounds.extend(sounds.iter().filter_map(parse_entry));
        }
    }
    Ok(())
}

fn parse_entry(v: &Value) -> Option<SoundEntry> {
    let base = SoundEntry {
        name: String::new(),
        is_event: false,
        title: None,
        artist: None,
        volume: 1.0,
        pitch: 1.0,
        weight: 1,
        stream: false,
        attenuation_distance: None,
    };
    match v {
        Value::String(s) => Some(SoundEntry {
            name: s.clone(),
            ..base
        }),
        Value::Object(o) => {
            let f = |k: &str| o.get(k).and_then(Value::as_f64);
            Some(SoundEntry {
                name: o.get("name")?.as_str()?.to_string(),
                is_event: o.get("type").and_then(Value::as_str) == Some("event"),
                title: o.get("title").and_then(Value::as_str).map(str::to_owned),
                artist: o.get("author").and_then(Value::as_str).map(str::to_owned),
                volume: f("volume").unwrap_or(1.0) as f32,
                pitch: f("pitch").unwrap_or(1.0) as f32,
                weight: f("weight").unwrap_or(1.0).max(0.0) as u32,
                stream: o.get("stream").and_then(Value::as_bool).unwrap_or(false),
                attenuation_distance: f("attenuation_distance").map(|d| d as f32),
            })
        }
        _ => None,
    }
}

impl SoundIndex {
    pub fn load(
        sounds_json: &Path,
        mojang_sounds_json: Option<&Path>,
        roots: Vec<PathBuf>,
    ) -> Result<Self> {
        let text = std::fs::read_to_string(sounds_json)
            .with_context(|| format!("reading {}", sounds_json.display()))?;
        let events = parse_sounds_json(&text)?;
        let legacy_files = mojang_sounds_json.map_or_else(Vec::new, Self::read_legacy_files);
        Ok(Self {
            events,
            legacy_files,
            roots,
        })
    }

    pub(crate) fn read_legacy_files(path: &Path) -> Vec<String> {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|json| {
                Some(
                    json["sounds"]
                        .as_array()?
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                )
            })
            .unwrap_or_default()
    }

    /// Expand an event into concrete file entries, following `type: event` links.
    pub fn resolve_event(&self, event: &str) -> Vec<&SoundEntry> {
        let mut out = Vec::new();
        self.resolve_into(event, &mut out, 0);
        out
    }

    fn resolve_into<'a>(&'a self, event: &str, out: &mut Vec<&'a SoundEntry>, depth: usize) {
        if depth > 8 {
            return;
        }
        let Some(ev) = self.events.get(event) else {
            return;
        };
        for s in &ev.sounds {
            if s.is_event {
                self.resolve_into(&s.name, out, depth + 1);
            } else {
                out.push(s);
            }
        }
    }

    /// Locate a sound file on disk across [`Self::roots`].
    pub fn find_file(&self, rel: &str) -> Option<PathBuf> {
        if rel.contains("..") {
            return None;
        }
        self.roots.iter().map(|r| r.join(rel)).find(|p| {
            p.metadata()
                .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{
      "mob.player.hurt": { "subtitle": "subtitles.mob.player.hurt", "sounds": ["mob/player/hurt.ogg"] },
      "mob.player.death": { "sounds": [ { "name": "mob.player.hurt", "type": "event" } ] },
      "music.calm": { "sounds": [ { "name": "music/calm1.ogg", "stream": true, "title": "x", "author": "y" },
                                  { "name": "music/calm2.ogg", "volume": 0.5, "pitch": 1.2, "attenuation_distance": 32 } ] }
    }"#;

    #[test]
    fn parses_strings_objects_and_events() {
        let ev = parse_sounds_json(JSON).unwrap();
        assert_eq!(ev.len(), 3);
        assert_eq!(
            ev["mob.player.hurt"].subtitle.as_deref(),
            Some("subtitles.mob.player.hurt")
        );
        assert_eq!(ev["mob.player.hurt"].sounds[0].name, "mob/player/hurt.ogg");
        assert!(ev["mob.player.death"].sounds[0].is_event);
        let calm = &ev["music.calm"].sounds;
        assert!(calm[0].stream);
        assert_eq!(calm[0].title.as_deref(), Some("x"));
        assert_eq!(calm[0].artist.as_deref(), Some("y"));
        assert_eq!(calm[1].volume, 0.5);
        assert_eq!(calm[1].pitch, 1.2);
        assert_eq!(calm[1].attenuation_distance, Some(32.0));
        let idx = SoundIndex {
            events: ev,
            ..Default::default()
        };
        let r = idx.resolve_event("mob.player.death");
        assert_eq!((r.len(), r[0].name.as_str()), (1, "mob/player/hurt.ogg"));
        assert!(idx.resolve_event("nope").is_empty());
    }

    #[test]
    fn find_file_skips_empty_placeholders() {
        let dir = std::env::temp_dir().join(format!(
            "bta-sounds-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let empty_root = dir.join("empty");
        let real_root = dir.join("real");
        std::fs::create_dir_all(empty_root.join("tile")).unwrap();
        std::fs::create_dir_all(real_root.join("tile")).unwrap();
        std::fs::write(empty_root.join("tile/scrape.ogg"), []).unwrap();
        std::fs::write(real_root.join("tile/scrape.ogg"), b"OggSreal").unwrap();
        let mut idx = SoundIndex {
            roots: vec![empty_root, real_root.clone()],
            ..Default::default()
        };
        assert_eq!(
            idx.find_file("tile/scrape.ogg").as_deref(),
            Some(real_root.join("tile/scrape.ogg").as_path())
        );
        idx.roots = vec![dir.join("empty")];
        assert!(idx.find_file("tile/scrape.ogg").is_none());
        assert!(idx.find_file("tile/missing.ogg").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
