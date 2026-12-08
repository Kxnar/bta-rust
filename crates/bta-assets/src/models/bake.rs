//! Baking resolved block models into O(1) runtime lookup tables.

use crate::atlas::{BlockTextureArray, MISSING_LAYER};
use bta_core::registry::{
    BlockModelBinding, ModelElementRotation, RegistryBundle, ResolvedBlockModel,
};
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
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
    pub(crate) fn parse(s: &str) -> Self {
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
    pub(crate) fn parse(s: &str) -> Self {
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
    pub(crate) particle_layer: u16,
    pub elements: Vec<BakedElement>,
}

impl BakedModel {
    pub(crate) fn bake(id: &str, m: &ResolvedBlockModel, atlas: &BlockTextureArray) -> Self {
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
    pub(crate) const EMPTY: BlockVisual = BlockVisual {
        side_layers: [0; 6],
        model: NO_MODEL,
        archetype: Archetype::Empty,
        render_layer: 0,
        tint: TintSource::None,
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeavesQuality {
    Fast,
    Smart,
    #[default]
    Fancy,
}

/// O(1) `(block_id, meta) -> BlockVisual` table: `table[(block_id << 4) | meta]`.
#[derive(Debug, Clone, Default)]
pub struct BlockVisualLookup {
    table: Vec<BlockVisual>,
    meta_masks: Vec<u8>,
    extended: FxHashMap<(usize, u8), BlockVisual>,
    pub models: Vec<BakedModel>,
    leaf_models: FxHashMap<u16, [BlockVisual; 2]>,
    pub(crate) model_index: FxHashMap<String, u32>,
}

impl BlockVisualLookup {
    pub(crate) fn build(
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
            if binding.model_class.contains("BlockModelGenericLeaves")
                && let Some(prefix) = binding
                    .json_model
                    .as_deref()
                    .and_then(|s| s.strip_suffix("_fancy"))
            {
                let alternatives = ["fast", "smart"].map(|variant| {
                    let model =
                        lookup.intern_model(Some(&format!("{prefix}_{variant}")), models, atlas);
                    if model == NO_MODEL {
                        return base;
                    }
                    let layer = lookup.models[model as usize].particle_layer;
                    BlockVisual {
                        model,
                        side_layers: [layer; 6],
                        ..base
                    }
                });
                lookup.leaf_models.insert(binding.block_id, alternatives);
            }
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

    /// BlockModelGenericLeaves uses the fancy model for standalone Smart items.
    pub fn for_quality(
        &self,
        id: u16,
        meta: u8,
        quality: LeavesQuality,
        standalone: bool,
    ) -> &BlockVisual {
        if quality != LeavesQuality::Fancy
            && !(standalone && quality == LeavesQuality::Smart)
            && let Some(models) = self.leaf_models.get(&id)
        {
            return &models[usize::from(quality == LeavesQuality::Smart)];
        }
        self.get(usize::from(id), meta)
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
