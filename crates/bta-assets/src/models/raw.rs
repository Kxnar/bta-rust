//! Raw Dragonfly JSON model loading and parent/alias resolution.

use crate::{atlas::MISSING_NAME, paths::namespaced};
use anyhow::{Context, Result};
use bta_core::registry::{
    ModelElementRotation, ResolvedBlockModel, ResolvedModelElement, ResolvedModelFace,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
const MAX_PARENT_DEPTH: usize = 32;
const MAX_ALIAS_DEPTH: usize = 16;

pub(crate) fn face_index(name: &str) -> Option<u8> {
    Some(match name {
        "down" | "bottom" => 0,
        "up" | "top" => 1,
        "north" => 2,
        "south" => 3,
        "west" => 4,
        "east" => 5,
        _ => return None,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct RawModel {
    pub(crate) parent: Option<String>,
    #[serde(default)]
    pub(crate) textures: BTreeMap<String, serde_json::Value>,
    pub(crate) elements: Option<Vec<RawElement>>,
    pub(crate) ambientocclusion: Option<bool>,
    pub(crate) renderlayer: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct RawElement {
    pub(crate) from: [f32; 3],
    pub(crate) to: [f32; 3],
    #[serde(default = "yes")]
    pub(crate) shade: bool,
    pub(crate) rotation: Option<RawRotation>,
    #[serde(default)]
    pub(crate) faces: BTreeMap<String, RawFace>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct RawRotation {
    #[serde(default = "center")]
    pub origin: [f32; 3],
    pub axis: String,
    #[serde(default)]
    pub angle: f32,
    #[serde(default)]
    pub rescale: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct RawFace {
    pub(crate) uv: Option<[f32; 4]>,
    pub(crate) texture: String,
    pub(crate) cullface: Option<String>,
    #[serde(default)]
    pub(crate) rotation: i32,
    pub(crate) tintindex: Option<i32>,
}

fn yes() -> bool {
    true
}
fn center() -> [f32; 3] {
    [8.0, 8.0, 8.0]
}

/// All raw models keyed by namespaced id (`minecraft:block/stone`).
#[derive(Debug, Default, Clone)]
pub struct ModelLibrary {
    pub(crate) raw: HashMap<String, RawModel>,
    /// Files that failed to parse: `(id, error)`.
    pub errors: Vec<(String, String)>,
}

impl ModelLibrary {
    /// Load every `*.json` below `<models_root>/block` where `models_root` is
    /// `.../assets/minecraft/models`. Ids are `minecraft:block/<rel path>`.
    pub fn load_dir(models_root: &Path) -> Result<Self> {
        let mut files = Vec::new();
        collect_json(&models_root.join("block"), &mut files)?;
        let mut lib = ModelLibrary::default();
        for p in files {
            let Ok(rel) = p.strip_prefix(models_root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            let Some(stem) = rel.strip_suffix(".json") else {
                continue;
            };
            let id = format!("minecraft:{stem}");
            let text = std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?;
            lib.insert_json(id, &text);
        }
        Ok(lib)
    }

    pub(crate) fn insert_json(&mut self, id: String, json: &[u8]) {
        match serde_json::from_slice::<RawModel>(json) {
            Ok(m) => {
                self.raw.insert(id, m);
            }
            Err(e) => self.errors.push((id, e.to_string())),
        }
    }

    /// Parent chain starting with `id` itself (leaf first).
    pub(crate) fn chain(&self, id: &str) -> Vec<(&str, &RawModel)> {
        let mut out: Vec<(&str, &RawModel)> = Vec::new();
        let mut cur = namespaced(id);
        while out.len() < MAX_PARENT_DEPTH {
            let Some((k, m)) = self.raw.get_key_value(cur.as_str()) else {
                break;
            };
            if out.iter().any(|(seen, _)| *seen == k.as_str()) {
                break;
            }
            out.push((k.as_str(), m));
            match &m.parent {
                Some(p) => cur = namespaced(p),
                None => break,
            }
        }
        out
    }

    /// Resolve a model: inherited textures, `#alias` references, elements and UVs.
    pub(crate) fn resolve(&self, id: &str) -> Option<ResolvedBlockModel> {
        let chain = self.chain(id);
        if chain.is_empty() {
            return None;
        }
        let mut textures: BTreeMap<String, String> = BTreeMap::new();
        for (_, m) in chain.iter().rev() {
            for (k, v) in &m.textures {
                if let Some(s) = texture_value(v) {
                    textures.insert(k.clone(), s);
                }
            }
        }
        let ambient_occlusion = chain
            .iter()
            .find_map(|(_, m)| m.ambientocclusion)
            .unwrap_or(true);
        let render_layer = chain
            .iter()
            .find_map(|(_, m)| m.renderlayer.as_ref().and_then(|v| v.as_u64()))
            .unwrap_or(0)
            .min(255) as u8;
        let elements_src = chain.iter().find_map(|(_, m)| m.elements.as_ref());
        let elements: Vec<ResolvedModelElement> = elements_src
            .map(|els| els.iter().map(|e| resolve_element(e, &textures)).collect())
            .unwrap_or_default();
        let particle = [
            "particle",
            "particle_up",
            "particle_north",
            "all",
            "side",
            "texture",
        ]
        .iter()
        .find_map(|k| {
            textures
                .get(*k)
                .and_then(|_| resolve_texture_ref(&format!("#{k}"), &textures))
        })
        .or_else(|| {
            elements
                .iter()
                .flat_map(|e| e.faces.iter().flatten())
                .map(|f| f.texture.clone())
                .find(|t| t != MISSING_NAME)
        });
        Some(ResolvedBlockModel {
            ambient_occlusion,
            render_layer,
            particle,
            elements,
        })
    }

    pub fn resolve_all(&self) -> BTreeMap<String, ResolvedBlockModel> {
        let mut ids: Vec<&String> = self.raw.keys().collect();
        ids.sort();
        ids.into_iter()
            .filter_map(|id| self.resolve(id).map(|m| (id.clone(), m)))
            .collect()
    }
}

fn texture_value(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(o) => {
            o.get("sprite").and_then(|s| s.as_str()).map(str::to_string)
        }
        _ => None,
    }
}

/// Follow `#alias` references through the merged texture map.
pub(crate) fn resolve_texture_ref(
    reference: &str,
    textures: &BTreeMap<String, String>,
) -> Option<String> {
    let mut cur = reference.to_string();
    for _ in 0..MAX_ALIAS_DEPTH {
        match cur.strip_prefix('#') {
            Some(alias) => cur = textures.get(alias)?.clone(),
            None => return Some(namespaced(&cur)),
        }
    }
    None
}

fn resolve_element(e: &RawElement, textures: &BTreeMap<String, String>) -> ResolvedModelElement {
    let mut faces: [Option<ResolvedModelFace>; 6] = Default::default();
    for (name, f) in &e.faces {
        let Some(idx) = face_index(name) else {
            continue;
        };
        let texture =
            resolve_texture_ref(&f.texture, textures).unwrap_or_else(|| MISSING_NAME.to_string());
        faces[idx as usize] = Some(ResolvedModelFace {
            texture,
            uv: f.uv.unwrap_or_else(|| default_uv(idx, e.from, e.to)),
            cull_face: f.cullface.as_deref().and_then(face_index),
            rotation: f.rotation.rem_euclid(360) as u16,
            tint_index: f.tintindex.unwrap_or(-1),
        });
    }
    let rotation = e.rotation.as_ref().map(|r| ModelElementRotation {
        origin: r.origin,
        axis: match r.axis.as_str() {
            "x" | "X" => 0,
            "z" | "Z" => 2,
            _ => 1,
        },
        angle: r.angle,
        rescale: r.rescale,
    });
    ResolvedModelElement {
        from: e.from,
        to: e.to,
        shade: e.shade,
        rotation,
        faces,
    }
}

/// Mojang default UVs when a face omits `uv`, derived from the element box.
pub fn default_uv(face: u8, from: [f32; 3], to: [f32; 3]) -> [f32; 4] {
    let (x1, y1, z1) = (from[0].min(to[0]), from[1].min(to[1]), from[2].min(to[2]));
    let (x2, y2, z2) = (from[0].max(to[0]), from[1].max(to[1]), from[2].max(to[2]));
    match face {
        0 => [x1, 16.0 - z2, x2, 16.0 - z1],
        1 => [x1, z1, x2, z2],
        2 => [16.0 - x2, 16.0 - y2, 16.0 - x1, 16.0 - y1],
        3 => [x1, 16.0 - y2, x2, 16.0 - y1],
        4 => [z1, 16.0 - y2, z2, 16.0 - y1],
        _ => [16.0 - z2, 16.0 - y2, 16.0 - z1, 16.0 - y1],
    }
}

fn collect_json(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if entry.file_type()?.is_dir() {
            collect_json(&p, out)?;
        } else if p.extension().is_some_and(|e| e == "json") {
            out.push(p);
        }
    }
    Ok(())
}
