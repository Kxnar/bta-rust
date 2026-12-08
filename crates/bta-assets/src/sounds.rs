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
    let v: Value = serde_json::from_str(text).context("sounds.json is not valid JSON")?;
    let obj = v.as_object().context("sounds.json root is not an object")?;
    let mut out = BTreeMap::new();
    for (event, def) in obj {
        let subtitle = def
            .get("subtitle")
            .and_then(Value::as_str)
            .map(str::to_string);
        let sounds = def
            .get("sounds")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(parse_entry).collect())
            .unwrap_or_default();
        out.insert(event.clone(), SoundEvent { subtitle, sounds });
    }
    Ok(out)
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
        let legacy_files = mojang_sounds_json
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.get("sounds").and_then(Value::as_array).cloned())
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            events,
            legacy_files,
            roots,
        })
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
        self.roots.iter().map(|r| r.join(rel)).find(|p| p.is_file())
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
    }

    #[test]
    fn resolves_event_links() {
        let idx = SoundIndex {
            events: parse_sounds_json(JSON).unwrap(),
            ..Default::default()
        };
        let r = idx.resolve_event("mob.player.death");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "mob/player/hurt.ogg");
        assert!(idx.resolve_event("nope").is_empty());
    }
}
