//! Bedrock-style `.geo.json` entity model parser (as used by BTA's Dragonfly).
//!
//! Supports both encodings found in BTA 8.0.1:
//! * legacy (`format_version` 1.8/1.10): `{"geometry.pig": {"texturewidth": .., "bones": [..]}}`,
//!   optionally `"geometry.child:geometry.parent"`;
//! * 1.12+: `{"minecraft:geometry": [{"description": {"identifier": ..}, "bones": [..]}]}`.
//!
//! Units are model pixels (1/16 block), Y up, as in the source files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::RgbaImage;
use crate::json_util::parse_lenient;

/// Primary textures eagerly loaded: `(key, path relative to textures/entity/)`.
pub const ENTITY_TEXTURES: &[(&str, &str)] = &[
    ("player", "char/0.png"),
    ("pig", "pig/0.png"),
    ("sheep", "sheep/0.png"),
    ("sheep_wool", "sheep/wool_overlay.png"),
    ("cow", "cow/0.png"),
    ("chicken", "chicken/0.png"),
    ("zombie", "zombie/0.png"),
    ("skeleton", "skeleton/0.png"),
    ("creeper", "creeper/0.png"),
    ("spider", "spider/0.png"),
];

/// Short names whose primary geometry is not simply `geometry.<name>`.
pub(crate) const MODEL_ALIASES: &[(&str, &str)] = &[
    ("player", "player.base.steve"),
    ("player_slim", "player.base.alex"),
    ("sheep", "sheep.sheared"),
];

/// Entities the game needs at minimum (checked by tests).
pub const CORE_ENTITIES: &[&str] = &[
    "player", "pig", "sheep", "cow", "chicken", "zombie", "skeleton", "creeper", "spider",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceUv {
    pub uv: [f32; 2],
    pub uv_size: [f32; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CubeUv {
    /// Classic box UV: the texture-space top-left corner of the unwrapped cube.
    Box([f32; 2]),
    /// Per-face UVs keyed by face name (`north`, `south`, `east`, `west`, `up`, `down`).
    PerFace(BTreeMap<String, FaceUv>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityCube {
    pub origin: [f32; 3],
    pub size: [f32; 3],
    pub uv: CubeUv,
    pub inflate: f32,
    pub pivot: Option<[f32; 3]>,
    pub rotation: Option<[f32; 3]>,
    pub mirror: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityBone {
    pub name: String,
    pub parent: Option<String>,
    pub pivot: [f32; 3],
    /// Degrees, XYZ.
    pub rotation: [f32; 3],
    pub mirror: bool,
    pub inflate: f32,
    pub cubes: Vec<EntityCube>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityModel {
    /// Identifier without the `geometry.` prefix (e.g. `"pig"`, `"player.base.steve"`).
    pub(crate) identifier: String,
    /// Legacy `geometry.a:geometry.b` parent, without prefix.
    pub(crate) parent_geometry: Option<String>,
    pub texture_width: u32,
    pub texture_height: u32,
    pub(crate) visible_bounds_width: f32,
    pub(crate) visible_bounds_height: f32,
    pub(crate) visible_bounds_offset: [f32; 3],
    pub bones: Vec<EntityBone>,
}

impl EntityModel {
    pub fn bone(&self, name: &str) -> Option<&EntityBone> {
        self.bones.iter().find(|b| b.name == name)
    }

    pub fn cube_count(&self) -> usize {
        self.bones.iter().map(|b| b.cubes.len()).sum()
    }
}

/// All entity geometries plus the primary textures of the core mobs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntityGeoLibrary {
    /// Keyed by identifier without the `geometry.` prefix.
    pub models: BTreeMap<String, EntityModel>,
    /// Keyed by [`ENTITY_TEXTURES`] key.
    pub textures: BTreeMap<String, RgbaImage>,
    /// `(file or texture, error)` for anything that failed to load.
    pub errors: Vec<(String, String)>,
}

impl EntityGeoLibrary {
    /// Load every `*.geo.json` under `models_dir` (normally `models/entity`) and the
    /// [`ENTITY_TEXTURES`] under `textures_dir` (normally `textures/entity`).
    pub fn load(models_dir: &Path, textures_dir: &Path) -> Self {
        let mut files = Vec::new();
        collect_geo(models_dir, &mut files);
        files.sort();
        let parsed: Vec<(PathBuf, Result<Vec<EntityModel>>)> = files
            .into_par_iter()
            .map(|p| {
                let r = std::fs::read(&p)
                    .with_context(|| format!("reading {}", p.display()))
                    .and_then(|b| parse_geo_file(&b));
                (p, r)
            })
            .collect();
        let textures: Vec<(&str, Result<RgbaImage>)> = ENTITY_TEXTURES
            .par_iter()
            .map(|(k, rel)| (*k, RgbaImage::load(&textures_dir.join(rel))))
            .collect();

        let mut lib = Self::default();
        for (p, r) in parsed {
            match r {
                Ok(models) => {
                    for m in models {
                        lib.models.insert(m.identifier.clone(), m);
                    }
                }
                Err(e) => lib.errors.push((p.display().to_string(), format!("{e:#}"))),
            }
        }
        for (k, r) in textures {
            match r {
                Ok(img) => {
                    lib.textures.insert(k.to_string(), img);
                }
                Err(e) => lib.errors.push((format!("texture {k}"), format!("{e:#}"))),
            }
        }
        for (what, err) in &lib.errors {
            tracing::warn!("entity geo {what}: {err}");
        }
        lib
    }

    /// Model by identifier (`"pig"`, `"geometry.pig"`) or short alias (`"player"`).
    pub fn model(&self, name: &str) -> Option<&EntityModel> {
        let name = name.strip_prefix("geometry.").unwrap_or(name);
        if let Some(m) = self.models.get(name) {
            return Some(m);
        }
        MODEL_ALIASES
            .iter()
            .find(|(a, _)| *a == name)
            .and_then(|(_, id)| self.models.get(*id))
    }

    /// Primary texture by [`ENTITY_TEXTURES`] key.
    pub fn texture(&self, key: &str) -> Option<&RgbaImage> {
        self.textures.get(key)
    }
}

fn collect_geo(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            collect_geo(&p, out);
        } else if p.to_str().is_some_and(|s| s.ends_with(".geo.json")) {
            out.push(p);
        }
    }
}

/// Parse all geometries in one `.geo.json` document.
pub(crate) fn parse_geo_file(bytes: &[u8]) -> Result<Vec<EntityModel>> {
    let root: Value = parse_lenient(bytes)?;
    let obj = root.as_object().context("geo file is not a JSON object")?;
    let mut out = Vec::new();
    for (key, v) in obj {
        if key == "minecraft:geometry" {
            for g in v.as_array().context("minecraft:geometry is not an array")? {
                let desc = g.get("description");
                let id = desc
                    .and_then(|d| d.get("identifier"))
                    .and_then(Value::as_str)
                    .context("geometry without description.identifier")?;
                out.push(parse_geometry(id, None, g, desc)?);
            }
        } else if key.starts_with("geometry.") {
            let (id, parent) = match key.split_once(':') {
                Some((a, b)) => (a, Some(b)),
                None => (key.as_str(), None),
            };
            out.push(parse_geometry(id, parent, v, None)?);
        }
    }
    Ok(out)
}

fn strip_geo(id: &str) -> String {
    id.strip_prefix("geometry.").unwrap_or(id).to_string()
}

fn parse_geometry(
    id: &str,
    parent: Option<&str>,
    g: &Value,
    desc: Option<&Value>,
) -> Result<EntityModel> {
    // 1.12 keeps metadata in `description`; legacy keeps it on the geometry itself.
    let meta = desc.unwrap_or(g);
    let num = |a: &str, b: &str| {
        meta.get(a)
            .or_else(|| meta.get(b))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    };
    let bones = match g.get("bones") {
        Some(Value::Array(a)) => a
            .iter()
            .map(parse_bone)
            .collect::<Result<Vec<_>>>()
            .with_context(|| format!("geometry {id}"))?,
        _ => Vec::new(),
    };
    Ok(EntityModel {
        identifier: strip_geo(id),
        parent_geometry: parent.map(strip_geo),
        texture_width: num("texture_width", "texturewidth").max(0.0) as u32,
        texture_height: num("texture_height", "textureheight").max(0.0) as u32,
        visible_bounds_width: num("visible_bounds_width", "visible_bounds_width") as f32,
        visible_bounds_height: num("visible_bounds_height", "visible_bounds_height") as f32,
        visible_bounds_offset: vec3(meta.get("visible_bounds_offset")).unwrap_or([0.0; 3]),
        bones,
    })
}

fn parse_bone(b: &Value) -> Result<EntityBone> {
    let name = b
        .get("name")
        .and_then(Value::as_str)
        .context("bone without name")?
        .to_string();
    let cubes = match b.get("cubes") {
        Some(Value::Array(a)) => a
            .iter()
            .map(parse_cube)
            .collect::<Result<Vec<_>>>()
            .with_context(|| format!("bone {name}"))?,
        _ => Vec::new(),
    };
    Ok(EntityBone {
        parent: b.get("parent").and_then(Value::as_str).map(str::to_string),
        pivot: vec3(b.get("pivot")).unwrap_or([0.0; 3]),
        rotation: vec3(b.get("rotation")).unwrap_or([0.0; 3]),
        mirror: b.get("mirror").and_then(Value::as_bool).unwrap_or(false),
        inflate: b.get("inflate").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        name,
        cubes,
    })
}

fn parse_cube(c: &Value) -> Result<EntityCube> {
    let uv = match c.get("uv") {
        Some(Value::Object(faces)) => CubeUv::PerFace(
            faces
                .iter()
                .filter_map(|(face, f)| {
                    Some((
                        face.clone(),
                        FaceUv {
                            uv: vec2(f.get("uv"))?,
                            uv_size: vec2(f.get("uv_size")).unwrap_or([0.0; 2]),
                        },
                    ))
                })
                .collect(),
        ),
        other => CubeUv::Box(vec2(other).unwrap_or([0.0; 2])),
    };
    Ok(EntityCube {
        origin: vec3(c.get("origin")).context("cube without origin")?,
        size: vec3(c.get("size")).context("cube without size")?,
        uv,
        inflate: c.get("inflate").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        pivot: vec3(c.get("pivot")),
        rotation: vec3(c.get("rotation")),
        mirror: c.get("mirror").and_then(Value::as_bool),
    })
}

fn vec_n<const N: usize>(v: Option<&Value>) -> Option<[f32; N]> {
    let a = v?.as_array()?;
    if a.len() != N {
        return None;
    }
    let mut out = [0.0f32; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64()? as f32;
    }
    Some(out)
}

fn vec2(v: Option<&Value>) -> Option<[f32; 2]> {
    vec_n(v)
}

fn vec3(v: Option<&Value>) -> Option<[f32; 3]> {
    vec_n(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_format() {
        let src = br#"{"format_version": "1.8.0",
            "geometry.pig": {"texturewidth": 64, "textureheight": 32,
              "visible_bounds_offset": [0, 0.875, 0],
              "bones": [{"name": "body", "pivot": [0, 13, 2], "rotation": [90, 0, 0],
                         "cubes": [{"origin": [-5, 7, -5], "size": [10, 16, 8], "uv": [28, 8]}]},
                        {"name": "leg1", "pivot": [3, 6, 7], "mirror": true,
                         "cubes": [{"origin": [1, 0, 5], "size": [4, 6, 4], "uv": [0, 16], "inflate": 0.5}]}]},
            "geometry.zombie:geometry.humanoid": {"bones": []}}"#;
        let models = parse_geo_file(src).unwrap();
        assert_eq!(models.len(), 2);
        let pig = &models[0];
        assert_eq!(pig.identifier, "pig");
        assert_eq!((pig.texture_width, pig.texture_height), (64, 32));
        assert_eq!(pig.bones[0].rotation, [90.0, 0.0, 0.0]);
        assert_eq!(pig.bones[0].cubes[0].uv, CubeUv::Box([28.0, 8.0]));
        assert!(pig.bones[1].mirror);
        assert_eq!(pig.bones[1].cubes[0].inflate, 0.5);
        assert_eq!(pig.cube_count(), 2);
        assert_eq!(models[1].identifier, "zombie");
        assert_eq!(models[1].parent_geometry.as_deref(), Some("humanoid"));
    }

    #[test]
    fn modern_format_with_per_face_uv() {
        let src = br#"{"format_version": "1.12.0", "minecraft:geometry": [{
            "description": {"identifier": "geometry.cow", "texture_width": 64, "texture_height": 32},
            "bones": [{"name": "head", "parent": "body", "pivot": [0, 20, -8],
              "cubes": [{"origin": [-4, 16, -14], "size": [8, 8, 6], "pivot": [0, 0, 0],
                         "rotation": [0, 0, 45],
                         "uv": {"north": {"uv": [6, 6], "uv_size": [8, 8]}}}]}]}]}"#;
        let m = &parse_geo_file(src).unwrap()[0];
        assert_eq!(m.identifier, "cow");
        assert_eq!(m.texture_width, 64);
        let head = m.bone("head").unwrap();
        assert_eq!(head.parent.as_deref(), Some("body"));
        let c = &head.cubes[0];
        assert_eq!(c.rotation, Some([0.0, 0.0, 45.0]));
        match &c.uv {
            CubeUv::PerFace(f) => assert_eq!(f["north"].uv_size, [8.0, 8.0]),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn aliases_resolve() {
        let mut lib = EntityGeoLibrary::default();
        let m = parse_geo_file(
            br#"{"minecraft:geometry": [{"description": {"identifier": "geometry.player.base.steve"}, "bones": []}]}"#,
        )
        .unwrap()
        .remove(0);
        lib.models.insert(m.identifier.clone(), m);
        assert!(lib.model("player").is_some());
        assert!(lib.model("geometry.player.base.steve").is_some());
        assert!(lib.model("pig").is_none());
    }
}
