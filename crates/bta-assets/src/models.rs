//! Dragonfly / Mojang-style JSON block model resolver and the mesher-facing
//! [`BlockVisualLookup`].

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bta_core::registry::{
    BlockModelBinding, ModelElementRotation, RegistryBundle, ResolvedBlockModel,
    ResolvedModelElement, ResolvedModelFace,
};
use rustc_hash::FxHashMap;
use serde::Deserialize;

use crate::atlas::{BlockTextureArray, MISSING_LAYER, MISSING_NAME};
use crate::paths::namespaced;

/// Face order shared with `bta-core`: down, up, north, south, west, east.
pub const FACE_NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
const MAX_PARENT_DEPTH: usize = 32;
const MAX_ALIAS_DEPTH: usize = 16;

pub fn face_index(name: &str) -> Option<u8> {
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

// ------------------------------------------------------------------ raw JSON

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawModel {
    pub parent: Option<String>,
    #[serde(default)]
    pub textures: BTreeMap<String, serde_json::Value>,
    pub elements: Option<Vec<RawElement>>,
    pub ambientocclusion: Option<bool>,
    pub renderlayer: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawElement {
    pub from: [f32; 3],
    pub to: [f32; 3],
    #[serde(default = "yes")]
    pub shade: bool,
    pub rotation: Option<RawRotation>,
    #[serde(default)]
    pub faces: BTreeMap<String, RawFace>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawRotation {
    #[serde(default = "center")]
    pub origin: [f32; 3],
    pub axis: String,
    #[serde(default)]
    pub angle: f32,
    #[serde(default)]
    pub rescale: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawFace {
    pub uv: Option<[f32; 4]>,
    pub texture: String,
    pub cullface: Option<String>,
    #[serde(default)]
    pub rotation: i32,
    pub tintindex: Option<i32>,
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
    pub raw: HashMap<String, RawModel>,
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

    pub fn insert_json(&mut self, id: String, json: &[u8]) {
        match serde_json::from_slice::<RawModel>(json) {
            Ok(m) => {
                self.raw.insert(id, m);
            }
            Err(e) => self.errors.push((id, e.to_string())),
        }
    }

    /// Parent chain starting with `id` itself (leaf first).
    pub fn chain(&self, id: &str) -> Vec<(&str, &RawModel)> {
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
    pub fn resolve(&self, id: &str) -> Option<ResolvedBlockModel> {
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
pub fn resolve_texture_ref(reference: &str, textures: &BTreeMap<String, String>) -> Option<String> {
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

// ------------------------------------------------------------ visual lookup

/// Geometry archetype for the mesher.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Archetype {
    #[default]
    Empty = 0,
    Cube,
    Cross,
    Fluid,
    Stairs,
    Slab,
    Torch,
    Fence,
    Door,
    Trapdoor,
    Rail,
    Fire,
    Wire,
    Layer,
    Custom,
}

impl Archetype {
    pub fn parse(s: &str) -> Self {
        match s {
            "empty" => Self::Empty,
            "cube" => Self::Cube,
            "cross" => Self::Cross,
            "fluid" => Self::Fluid,
            "stairs" => Self::Stairs,
            "slab" => Self::Slab,
            "torch" => Self::Torch,
            "fence" => Self::Fence,
            "door" => Self::Door,
            "trapdoor" => Self::Trapdoor,
            "rail" => Self::Rail,
            "fire" => Self::Fire,
            "wire" => Self::Wire,
            "layer" => Self::Layer,
            _ => Self::Custom,
        }
    }
}

/// Biome/colormap tint applied to tinted faces.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TintSource {
    #[default]
    None = 0,
    Grass,
    Foliage,
    Pine,
    Birch,
    Water,
    Redstone,
    Cherry,
    Shrub,
    Eucalyptus,
    Cacao,
    Thorn,
    Palm,
    Other,
}

impl TintSource {
    pub fn parse(s: &str) -> Self {
        match s {
            "none" | "" => Self::None,
            "grass" => Self::Grass,
            "foliage" | "oak" => Self::Foliage,
            "pine" => Self::Pine,
            "birch" => Self::Birch,
            "water" => Self::Water,
            "redstone" => Self::Redstone,
            "cherry" => Self::Cherry,
            "shrub" => Self::Shrub,
            "eucalyptus" => Self::Eucalyptus,
            "cacao" => Self::Cacao,
            "thorn" => Self::Thorn,
            "palm" => Self::Palm,
            _ => Self::Other,
        }
    }

    /// Colormap directory name under `textures/colormap/`.
    pub fn colormap_name(self) -> Option<&'static str> {
        Some(match self {
            Self::Grass => "grass",
            Self::Foliage => "oak",
            Self::Pine => "pine",
            Self::Birch => "birch",
            Self::Water => "water",
            Self::Cherry => "cherry",
            Self::Shrub => "shrub",
            Self::Eucalyptus => "eucalyptus",
            Self::Cacao => "cacao",
            Self::Thorn => "thorn",
            Self::Palm => "palm",
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BakedFace {
    pub layer: u16,
    pub uv: [f32; 4],
    pub cull_face: Option<u8>,
    pub rotation: u16,
    pub tint_index: i32,
}

#[derive(Debug, Clone)]
pub struct BakedElement {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub shade: bool,
    pub rotation: Option<ModelElementRotation>,
    pub faces: [Option<BakedFace>; 6],
}

/// A resolved JSON model whose texture names are replaced by atlas layers.
#[derive(Debug, Clone)]
pub struct BakedModel {
    pub id: String,
    pub ambient_occlusion: bool,
    pub render_layer: u8,
    pub particle_layer: u16,
    pub elements: Vec<BakedElement>,
}

impl BakedModel {
    pub fn bake(id: &str, m: &ResolvedBlockModel, atlas: &BlockTextureArray) -> Self {
        let elements = m
            .elements
            .iter()
            .map(|e| BakedElement {
                from: e.from,
                to: e.to,
                shade: e.shade,
                rotation: e.rotation.clone(),
                faces: std::array::from_fn(|i| {
                    e.faces[i].as_ref().map(|f| BakedFace {
                        layer: atlas.layer(&f.texture),
                        uv: f.uv,
                        cull_face: f.cull_face,
                        rotation: f.rotation,
                        tint_index: f.tint_index,
                    })
                }),
            })
            .collect();
        BakedModel {
            id: id.to_string(),
            ambient_occlusion: m.ambient_occlusion,
            render_layer: m.render_layer,
            particle_layer: m
                .particle
                .as_deref()
                .map(|p| atlas.layer(p))
                .unwrap_or(MISSING_LAYER),
            elements,
        }
    }
}

pub const NO_MODEL: u32 = u32::MAX;

/// Per `(block_id, meta)` visual description. `Copy` and 20 bytes: cheap in the hot loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BlockVisual {
    /// Per-face layers `[down, up, north, south, west, east]` (0 = missing texture).
    pub side_layers: [u16; 6],
    /// Index into [`BlockVisualLookup::models`], or [`NO_MODEL`].
    pub model: u32,
    pub archetype: Archetype,
    pub render_layer: u8,
    pub tint: TintSource,
}

impl BlockVisual {
    pub const EMPTY: BlockVisual = BlockVisual {
        side_layers: [0; 6],
        model: NO_MODEL,
        archetype: Archetype::Empty,
        render_layer: 0,
        tint: TintSource::None,
    };
}

/// O(1) `(block_id, meta) -> BlockVisual` table: `table[(block_id << 4) | meta]`.
#[derive(Debug, Clone, Default)]
pub struct BlockVisualLookup {
    table: Vec<BlockVisual>,
    meta_masks: Vec<u8>,
    extended: FxHashMap<(usize, u8), BlockVisual>,
    pub models: Vec<BakedModel>,
    pub model_index: FxHashMap<String, u32>,
}

impl BlockVisualLookup {
    pub fn build(
        registry: &RegistryBundle,
        models: &BTreeMap<String, ResolvedBlockModel>,
        atlas: &BlockTextureArray,
    ) -> Self {
        let max_id = registry
            .blocks
            .iter()
            .map(|b| b.id as usize)
            .chain(registry.block_models.iter().map(|b| b.block_id as usize))
            .max()
            .unwrap_or(0);
        let mut lookup = BlockVisualLookup {
            meta_masks: vec![u8::MAX; max_id + 1],
            table: vec![BlockVisual::EMPTY; (max_id + 1) << 4],
            ..Default::default()
        };
        let defs: FxHashMap<u16, &bta_core::registry::BlockDef> =
            registry.blocks.iter().map(|b| (b.id, b)).collect();

        for binding in &registry.block_models {
            let def = defs.get(&binding.block_id);
            let tint = def
                .map(|d| TintSource::parse(&d.tint_source))
                .unwrap_or_default();
            let fallback = def.and_then(|d| d.particle_texture.as_deref());
            let archetype = Archetype::parse(&binding.archetype);
            let base_model = lookup.intern_model(binding.json_model.as_deref(), models, atlas);
            let base_layers = side_layers(
                &binding.side_textures,
                fallback,
                base_model,
                &lookup.models,
                atlas,
            );
            let base = BlockVisual {
                side_layers: base_layers,
                model: base_model,
                archetype,
                render_layer: binding.render_layer,
                tint,
            };
            let row = (binding.block_id as usize) << 4;
            for meta in 0..16u8 {
                lookup.table[row | meta as usize] = base;
            }
            apply_variants(&mut lookup, binding, base, row, models, atlas, fallback);
            lookup.meta_masks[binding.block_id as usize] = binding.meta_mask;
            for meta in 0..16 {
                lookup.table[row | meta] = lookup.table[row | (meta & binding.meta_mask as usize)];
            }
        }
        lookup
    }

    fn intern_model(
        &mut self,
        id: Option<&str>,
        models: &BTreeMap<String, ResolvedBlockModel>,
        atlas: &BlockTextureArray,
    ) -> u32 {
        let Some(id) = id else { return NO_MODEL };
        if let Some(&i) = self.model_index.get(id) {
            return i;
        }
        let Some(m) = models.get(id) else {
            return NO_MODEL;
        };
        let i = self.models.len() as u32;
        self.models.push(BakedModel::bake(id, m, atlas));
        self.model_index.insert(id.to_string(), i);
        i
    }

    #[inline(always)]
    pub fn get(&self, block_id: usize, meta: u8) -> &BlockVisual {
        if meta >= 16 {
            let Some(&mask) = self.meta_masks.get(block_id) else {
                return &BlockVisual::EMPTY;
            };
            let key = meta & mask;
            if key >= 16 {
                return self
                    .extended
                    .get(&(block_id, key))
                    .unwrap_or(&self.table[block_id << 4]);
            }
        }
        self.table
            .get((block_id << 4) | (meta & 15) as usize)
            .unwrap_or(&BlockVisual::EMPTY)
    }

    #[inline]
    pub fn model(&self, v: &BlockVisual) -> Option<&BakedModel> {
        if v.model == NO_MODEL {
            None
        } else {
            self.models.get(v.model as usize)
        }
    }

    pub fn block_capacity(&self) -> usize {
        self.table.len() >> 4
    }
}

fn apply_variants(
    lookup: &mut BlockVisualLookup,
    binding: &BlockModelBinding,
    base: BlockVisual,
    row: usize,
    models: &BTreeMap<String, ResolvedBlockModel>,
    atlas: &BlockTextureArray,
    fallback: Option<&str>,
) {
    for (&meta, v) in &binding.meta_variants {
        let model = match v.json_model.as_deref() {
            Some(id) => lookup.intern_model(Some(id), models, atlas),
            None => base.model,
        };
        let layers = side_layers(&v.side_textures, fallback, model, &lookup.models, atlas);
        let visual = BlockVisual {
            side_layers: layers,
            model,
            ..base
        };
        if meta < 16 {
            lookup.table[row | meta as usize] = visual;
        } else {
            lookup
                .extended
                .insert((binding.block_id as usize, meta), visual);
        }
    }
}

fn side_layers(
    names: &[Option<String>; 6],
    fallback: Option<&str>,
    model: u32,
    baked: &[BakedModel],
    atlas: &BlockTextureArray,
) -> [u16; 6] {
    let model = (model != NO_MODEL).then(|| &baked[model as usize]);
    std::array::from_fn(|i| {
        if let Some(l) = names[i]
            .as_deref()
            .map(|n| atlas.layer(n))
            .filter(|&l| l != MISSING_LAYER)
        {
            return l;
        }
        if let Some(m) = model {
            if let Some(l) = m
                .elements
                .iter()
                .find_map(|e| e.faces[i].map(|f| f.layer))
                .filter(|&l| l != MISSING_LAYER)
            {
                return l;
            }
            if m.particle_layer != MISSING_LAYER {
                return m.particle_layer;
            }
        }
        fallback.map(|n| atlas.layer(n)).unwrap_or(MISSING_LAYER)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(entries: &[(&str, &str)]) -> ModelLibrary {
        let mut l = ModelLibrary::default();
        for (id, json) in entries {
            l.insert_json(id.to_string(), json.as_bytes());
        }
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        l
    }

    const BLOCK: &str = r##"{ "textures": { "particle": "#up" } }"##;
    const CUBE: &str = r##"{
        "parent": "block/block",
        "textures": { "particle_up": "#up" },
        "elements": [{ "from": [0,0,0], "to": [16,16,16], "faces": {
            "down":  { "texture": "#down", "cullface": "down" },
            "up":    { "texture": "#up", "cullface": "up" },
            "north": { "texture": "#north", "cullface": "north" },
            "south": { "texture": "#south", "cullface": "south" },
            "west":  { "texture": "#west", "cullface": "west" },
            "east":  { "texture": "#east", "cullface": "east", "tintindex": 0 }
        }}]
    }"##;
    const CUBE_ALL: &str = r##"{ "parent": "block/cube", "textures": {
        "down": "#all", "up": "#all", "north": "#all", "east": "#all", "south": "#all", "west": "#all" } }"##;
    const CUBE_BT: &str = r##"{ "parent": "minecraft:block/cube", "textures": {
        "down": "#bottom", "up": "#top", "north": "#side", "east": "#side", "south": "#side", "west": "#side" } }"##;

    #[test]
    fn parent_chain_and_alias_resolution() {
        let l = lib(&[
            ("minecraft:block/block", BLOCK),
            ("minecraft:block/cube", CUBE),
            ("minecraft:block/cube_all", CUBE_ALL),
            (
                "minecraft:block/stone",
                r#"{ "parent": "minecraft:block/cube_all", "textures": { "all": "minecraft:block/stone" } }"#,
            ),
        ]);
        let chain: Vec<&str> = l
            .chain("minecraft:block/stone")
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(
            chain,
            [
                "minecraft:block/stone",
                "minecraft:block/cube_all",
                "minecraft:block/cube",
                "minecraft:block/block"
            ]
        );
        let m = l.resolve("minecraft:block/stone").unwrap();
        assert_eq!(m.elements.len(), 1);
        for f in m.elements[0].faces.iter() {
            assert_eq!(f.as_ref().unwrap().texture, "minecraft:block/stone");
        }
        assert_eq!(m.elements[0].faces[5].as_ref().unwrap().tint_index, 0);
        assert_eq!(m.elements[0].faces[1].as_ref().unwrap().cull_face, Some(1));
        assert_eq!(m.particle.as_deref(), Some("minecraft:block/stone"));
        assert!(m.ambient_occlusion);
    }

    #[test]
    fn unnamespaced_textures_and_child_override() {
        let l = lib(&[
            ("minecraft:block/block", BLOCK),
            ("minecraft:block/cube", CUBE),
            ("minecraft:block/cube_bottom_top", CUBE_BT),
            (
                "minecraft:block/grass",
                r#"{ "parent": "block/cube_bottom_top", "textures": {
                "top": "block/grass/top", "bottom": "minecraft:block/dirt", "side": "minecraft:block/grass/side" } }"#,
            ),
        ]);
        let m = l.resolve("minecraft:block/grass").unwrap();
        let tex: Vec<&str> = m.elements[0]
            .faces
            .iter()
            .map(|f| f.as_ref().unwrap().texture.as_str())
            .collect();
        assert_eq!(
            tex,
            [
                "minecraft:block/dirt",
                "minecraft:block/grass/top",
                "minecraft:block/grass/side",
                "minecraft:block/grass/side",
                "minecraft:block/grass/side",
                "minecraft:block/grass/side"
            ]
        );
    }

    #[test]
    fn default_uvs_rotation_and_missing_alias() {
        let l = lib(&[(
            "minecraft:block/thing",
            r##"{ "ambientocclusion": false, "renderlayer": 1, "textures": { "a": "#b", "b": "#a" },
                "elements": [{ "from": [2,0,4], "to": [14,8,12], "shade": false,
                  "rotation": { "origin": [8,8,8], "axis": "y", "angle": 45, "rescale": true },
                  "faces": { "north": { "texture": "#a", "rotation": 90 }, "up": { "texture": "#missing" } } }] }"##,
        )]);
        let m = l.resolve("minecraft:block/thing").unwrap();
        assert!(!m.ambient_occlusion);
        assert_eq!(m.render_layer, 1);
        let e = &m.elements[0];
        assert!(!e.shade);
        let r = e.rotation.as_ref().unwrap();
        assert_eq!((r.axis, r.angle, r.rescale), (1, 45.0, true));
        let north = e.faces[2].as_ref().unwrap();
        assert_eq!(north.uv, [2.0, 8.0, 14.0, 16.0]);
        assert_eq!(north.rotation, 90);
        // Cyclic alias and missing alias both fall back to the missing texture.
        assert_eq!(north.texture, MISSING_NAME);
        assert_eq!(e.faces[1].as_ref().unwrap().texture, MISSING_NAME);
        assert_eq!(e.faces[1].as_ref().unwrap().uv, [2.0, 4.0, 14.0, 12.0]);
        assert!(e.faces[0].is_none());
    }

    #[test]
    fn parent_cycle_terminates() {
        let l = lib(&[
            ("minecraft:block/a", r#"{"parent":"block/b"}"#),
            ("minecraft:block/b", r#"{"parent":"block/a"}"#),
        ]);
        assert_eq!(l.chain("minecraft:block/a").len(), 2);
        assert!(l.resolve("minecraft:block/a").unwrap().elements.is_empty());
    }

    #[test]
    fn lookup_is_indexed_by_block_and_meta() {
        use bta_core::registry::{BlockModelBinding, BlockVariantVisual};
        let l = lib(&[
            ("minecraft:block/block", BLOCK),
            ("minecraft:block/cube", CUBE),
            ("minecraft:block/cube_all", CUBE_ALL),
            (
                "minecraft:block/wool/white",
                r#"{ "parent": "block/cube_all", "textures": { "all": "block/wool/white" } }"#,
            ),
            (
                "minecraft:block/wool/red",
                r#"{ "parent": "block/cube_all", "textures": { "all": "block/wool/red" } }"#,
            ),
        ]);
        let models = l.resolve_all();
        let mut atlas = BlockTextureArray::default();
        for (i, n) in [
            MISSING_NAME,
            "minecraft:block/wool/white",
            "minecraft:block/wool/red",
        ]
        .iter()
        .enumerate()
        {
            atlas.name_to_layer.insert(n.to_string(), i as u16);
        }
        let none: [Option<String>; 6] = Default::default();
        let mut variants = BTreeMap::new();
        variants.insert(
            14u8,
            BlockVariantVisual {
                json_model: Some("minecraft:block/wool/red".into()),
                side_textures: none.clone(),
                rot_x: 0,
                rot_y: 0,
            },
        );
        let reg = RegistryBundle {
            block_models: vec![BlockModelBinding {
                block_id: 110,
                model_class: "BlockModelGenericWool".into(),
                render_layer: 0,
                side_textures: none,
                json_model: Some("minecraft:block/wool/white".into()),
                meta_mask: 15,
                meta_variants: variants,
                archetype: "cube".into(),
            }],
            ..Default::default()
        };
        let lk = BlockVisualLookup::build(&reg, &models, &atlas);
        assert_eq!(lk.get(110, 0).side_layers, [1; 6]);
        assert_eq!(lk.get(110, 14).side_layers, [2; 6]);
        assert_eq!(lk.get(110, 30).side_layers, [2; 6]);
        assert_eq!(lk.get(110, 0).archetype, Archetype::Cube);
        assert_eq!(
            lk.model(lk.get(110, 14)).unwrap().id,
            "minecraft:block/wool/red"
        );
        assert_eq!(*lk.get(5000, 0), BlockVisual::EMPTY);
        assert_eq!(*lk.get(3, 0), BlockVisual::EMPTY);
    }
}
