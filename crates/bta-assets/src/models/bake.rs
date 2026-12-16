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
    pub light_emission: u8,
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
                light_emission: e.light_emission,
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
    attachment: Attachment,
    rotation: [i16; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Attachment {
    #[default]
    Static,
    Portal,
    Axis,
    Bed,
    Furnace,
    Matcher,
    Spikes,
    Stairs,
    Door,
    Trapdoor,
    FenceGate,
    Chest,
    Workbench,
    Rotatable,
    FullyRotatable,
    RubyglassGrowth,
    VeryRotatable,
    PistonHead,
    PressurePlate,
    Button,
    Lever,
    Repeater,
    ActiveRepeater,
    Conduit,
    Timer,
}

impl Attachment {
    fn from_dispatcher(class: &str) -> Self {
        match class.rsplit('.').next().unwrap_or(class) {
            "BlockModelGenericLever" => Self::Lever,
            "BlockModelGenericPortal" => Self::Portal,
            "BlockModelGenericButton" | "BlockModelGenericButtonPainted" => Self::Button,
            "BlockModelGenericRepeater" => Self::Repeater,
            "BlockModelConduit" => Self::Conduit,
            "BlockModelGenericTimer" => Self::Timer,
            "BlockModelGenericAxis" => Self::Axis,
            "BlockModelGenericBed" => Self::Bed,
            "BlockModelGenericFurnace" => Self::Furnace,
            "BlockModelGenericMatcher" => Self::Matcher,
            "BlockModelGenericSpikes" => Self::Spikes,
            "BlockModelGenericStairs" | "BlockModelGenericStairsPainted" => Self::Stairs,
            "BlockModelGenericActivator" => Self::VeryRotatable,
            "BlockModelGenericDoor" | "BlockModelGenericDoorPainted" => Self::Door,
            "BlockModelGenericTrapdoor" | "BlockModelGenericTrapdoorPainted" => Self::Trapdoor,
            "BlockModelGenericFenceGate" | "BlockModelGenericFenceGatePainted" => Self::FenceGate,
            "BlockModelGenericChest" | "BlockModelGenericChestPainted" => Self::Chest,
            "BlockModelGenericWorkbench" => Self::Workbench,
            "BlockModelGenericRotatable" => Self::Rotatable,
            "BlockModelGenericRubyglassGrowth" => Self::RubyglassGrowth,
            "BlockModelGenericFullyRotatable" => Self::FullyRotatable,
            "BlockModelGenericVeryRotatable" | "BlockModelGenericPiston" => Self::VeryRotatable,
            "BlockModelGenericPistonHead" => Self::PistonHead,
            "BlockModelGenericPressurePlate" | "BlockModelGenericPressurePlatePainted" => {
                Self::PressurePlate
            }
            _ => Self::Static,
        }
    }

    fn rotation(self, meta: u8) -> Option<[i8; 3]> {
        use Attachment::*;
        let side = usize::from(meta & 7);
        let axes = match self {
            Static => [0; 3],
            Portal => [0, (meta & 1) as i8, 0],
            // renderAttached uses the raw block data, independently of the
            // mask selecting the JSON variant (e.g. only bit 3 for beds).
            Bed => [0, 3 - (meta & 3) as i8, 0],
            Furnace => [
                [-1, 2, 0],
                [1, 2, 0],
                [0, 0, 0],
                [0, 2, 0],
                [0, 1, 0],
                [0, 3, 0],
                [0, 2, 0],
                [0, 2, 0],
            ][side],
            Stairs => [
                ((meta & 8) >> 2) as i8,
                [0, 2, 3, 1][usize::from(meta & 3)],
                0,
            ],
            Matcher if meta == 2 => [0, 1, 3],
            Axis | Matcher => match meta {
                1 => [1, 0, 0],
                2 => [0, 1, 1],
                _ => [0; 3],
            },
            Door => [0, ((4 - (meta & 3) - u8::from(meta & 4 != 0)) & 3) as i8, 0],
            Trapdoor => [0, [0, 2, 1, 3][usize::from(meta & 3)], 0],
            FenceGate | Chest => [0, -((meta & 3) as i8), 0],
            Workbench => [0, i8::from(matches!(side, 4 | 5)), 0],
            Rotatable => [
                [-1, 0, 0],
                [1, 0, 0],
                [0, 2, 0],
                [0, 0, 0],
                [0, 3, 0],
                [0, 1, 0],
                [0; 3],
                [0; 3],
            ][side],
            FullyRotatable | RubyglassGrowth => *[
                [2, 0, 0],
                [0, 0, 0],
                [-1, 0, 0],
                [1, 0, 0],
                [0, 0, 1],
                [0, 0, -1],
            ]
            .get(side)?,
            VeryRotatable | PistonHead => *[
                [-1, 0, 0],
                [1, 0, 0],
                [0, 0, 0],
                [0, 2, 0],
                [0, 1, 0],
                [0, 3, 0],
            ]
            .get(side)?,
            Lever | Button => match if self == Button { meta & 7 } else { meta & 15 } {
                1 => [1, 1, 0],
                2 => [1, 3, 0],
                3 => [1, 0, 0],
                4 => [1, 2, 0],
                5 if self == Button => [2, 0, 0],
                6 if self == Lever => [0, 1, 0],
                7 if self == Lever => [2, 0, 0],
                8 => [2, 1, 0],
                _ => [0; 3],
            },
            Repeater | ActiveRepeater => [0, (4 - (meta & 3)) as i8, 0],
            // BlockModelConduit.populateCapStateMap and populateStateMap.
            Conduit if meta & 15 == 0 => match (meta >> 4) & 7 {
                2 => [2, 0, 0],
                3 => [1, 0, 0],
                4 => [3, 0, 0],
                5 => [0, 0, 3],
                6 => [0, 0, 1],
                _ => [0; 3],
            },
            Conduit => [
                [0; 3],
                [0; 3],
                [1, 0, 0],
                [0, 0, 1],
                [0; 3],
                [0, 2, 0],
                [0, 1, 0],
                [0, 3, 0],
                [2, 2, 0],
                [2, 0, 0],
                [2, 3, 0],
                [2, 1, 0],
                [0, 0, 3],
                [0, 0, 1],
                [0, 2, 3],
                [0, 2, 1],
            ][usize::from(meta & 15)],
            Timer => [0, (1 - (meta & 1)) as i8, 0],
            Spikes if (meta >> 1) & 7 >= 6 => [1, 0, 0],
            PressurePlate | Spikes => [
                [0, 0, 0],
                [2, 0, 0],
                [1, 0, 0],
                [1, 2, 0],
                [1, 1, 0],
                [1, 3, 0],
                [0; 3],
                [0; 3],
            ][usize::from((meta >> 1) & 7)],
        };
        Some(axes)
    }
}

impl BlockVisual {
    pub(crate) const EMPTY: BlockVisual = BlockVisual {
        side_layers: [0; 6],
        model: NO_MODEL,
        archetype: Archetype::Empty,
        render_layer: 0,
        tint: TintSource::None,
        attachment: Attachment::Static,
        rotation: [0; 2],
    };

    /// Quarter turns around the block center and whether the UVs stay world-aligned.
    pub fn attached_rotation(&self, meta: u8) -> Option<([i8; 3], bool)> {
        let [x, y] = self.rotation;
        let rotation = if x != 0 || y != 0 {
            [(x / 90) as i8, (y / 90) as i8, 0]
        } else {
            self.attachment.rotation(meta)?
        };
        Some((
            rotation,
            matches!(
                self.attachment,
                Attachment::PressurePlate | Attachment::Button | Attachment::Stairs
            ),
        ))
    }

    pub fn is_portal(&self) -> bool {
        self.attachment == Attachment::Portal
    }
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
    cherry_overlays: Option<[u32; 2]>,
    cacao_overlays: Option<[u32; 4]>,
    pumpkin_stages: Option<[u32; 4]>,
    leaf_models: FxHashMap<u16, [BlockVisual; 2]>,
    attached_pairs: FxHashMap<u32, [u32; 2]>,
    lever_active: Option<u32>,
    repeaters: Option<[[u32; 4]; 2]>,
    timers: Option<[[u32; 4]; 2]>,
    piston_heads: Option<[[u32; 3]; 2]>,
    thin_fences: [[Option<u32>; 3]; 3],
    spikes: Option<u32>,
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

        lookup.thin_fences = ["chain", "paper", "steel"].map(|material| {
            ["post", "side", "side_top"].map(|part| {
                let key = format!("minecraft:block/fence_thin/{material}/{part}");
                models
                    .contains_key(&key)
                    .then(|| lookup.intern_model(Some(&key), models, atlas))
            })
        });
        for binding in &registry.block_models {
            let def = defs.get(&binding.block_id);
            let tint = def
                .map(|d| TintSource::parse(&d.tint_source))
                .unwrap_or_default();
            let fallback = def.and_then(|d| d.particle_texture.as_deref());
            // BlockModelSignPainted extends BlockModelEmpty. Older exports call
            // it "custom", which would mesh a plank column through the tile entity.
            let archetype = if binding.model_class.ends_with("BlockModelSignPainted") {
                Archetype::Empty
            } else {
                Archetype::parse(&binding.archetype)
            };
            // RubyglassGrowth wraps three FullyRotatable models. Its standalone
            // model is always the bud, even when the world shape bits are set.
            let base_model = if binding
                .model_class
                .ends_with("BlockModelGenericRubyglassGrowth")
            {
                let [bud, bottom, top] = ["bud", "bottom", "top"].map(|shape| {
                    let path = format!("minecraft:block/rubyglass/growth/{shape}");
                    lookup.intern_model(Some(&path), models, atlas)
                });
                if bud != NO_MODEL {
                    lookup.attached_pairs.insert(bud, [bottom, top]);
                }
                bud
            } else {
                lookup.intern_model(binding.json_model.as_deref(), models, atlas)
            };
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
                attachment: if binding.block_id == 511 {
                    Attachment::ActiveRepeater
                } else {
                    Attachment::from_dispatcher(&binding.model_class)
                },
                rotation: [0; 2],
            };
            match base.attachment {
                Attachment::Spikes => {
                    lookup.spikes =
                        Some(lookup.intern_model(Some("minecraft:block/spikes"), models, atlas));
                }
                Attachment::Lever => {
                    lookup.lever_active = Some(lookup.intern_model(
                        Some("minecraft:block/lever_active"),
                        models,
                        atlas,
                    ))
                }
                Attachment::Repeater | Attachment::ActiveRepeater if lookup.repeaters.is_none() => {
                    lookup.repeaters = Some(["", "active"].map(|prefix| {
                        std::array::from_fn(|delay| {
                            lookup.intern_model(
                                Some(&format!("minecraft:block/repeater/{prefix}{delay}")),
                                models,
                                atlas,
                            )
                        })
                    }));
                }
                Attachment::Timer => {
                    lookup.timers = Some(["b", "a"].map(|phase| {
                        std::array::from_fn(|delay| {
                            lookup.intern_model(
                                Some(&format!("minecraft:block/timer/{delay}_{phase}")),
                                models,
                                atlas,
                            )
                        })
                    }));
                }
                _ => {}
            }
            if matches!(
                base.attachment,
                Attachment::PressurePlate | Attachment::Button | Attachment::Chest
            ) {
                for inventory in binding.json_model.iter().chain(
                    binding
                        .meta_variants
                        .values()
                        .filter_map(|variant| variant.json_model.as_ref()),
                ) {
                    // Java's getModelFromData returns the inventory model. Only
                    // getModel(world, pos) selects the half, preserving the paint.
                    let paths = if base.attachment == Attachment::Chest {
                        let Some((prefix, material)) = inventory.split_once("/single/") else {
                            continue;
                        };
                        ["left", "right"].map(|half| format!("{prefix}/{half}/{material}"))
                    } else {
                        let Some(prefix) = inventory.strip_suffix("/inventory") else {
                            continue;
                        };
                        ["idle", "active"].map(|state| format!("{prefix}/{state}"))
                    };
                    let id = lookup.intern_model(Some(inventory), models, atlas);
                    let attached =
                        paths.map(|path| lookup.intern_model(Some(&path), models, atlas));
                    if id != NO_MODEL {
                        lookup.attached_pairs.insert(id, attached);
                    }
                }
            }
            if base.attachment == Attachment::PistonHead && lookup.piston_heads.is_none() {
                lookup.piston_heads = Some(["head", "head_half"].map(|part| {
                    ["piston", "piston_sticky", "piston_steel"].map(|kind| {
                        lookup.intern_model(
                            Some(&format!("minecraft:block/{kind}/{part}")),
                            models,
                            atlas,
                        )
                    })
                }));
            }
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
            // The exporter samples only the unpowered low nibble. resolveState
            // uses the high nibble for power, or a cap side when shape is zero.
            if base.attachment == Attachment::Conduit {
                lookup.meta_masks[binding.block_id as usize] = 0xff;
                let [core, straight, corner, cap_off, cap] =
                    ["core", "straight", "corner", "cap_off", "cap"].map(|part| {
                        let path = format!("minecraft:block/rubyglass/conduit/conduit_{part}");
                        lookup.intern_model(Some(&path), models, atlas)
                    });
                for meta in 16..=255u8 {
                    let model = match meta & 15 {
                        0 => match meta >> 4 {
                            1..=6 => cap_off,
                            9..=14 => cap,
                            15 => core,
                            _ => base.model,
                        },
                        1..=3 => straight,
                        _ => corner,
                    };
                    lookup.extended.insert(
                        (binding.block_id as usize, meta),
                        BlockVisual { model, ..base },
                    );
                }
            }
            // These dispatchers use metadata outside the exporter's four-bit
            // sample or draw a second model on top of the sampled base.
            match binding.block_id {
                297 => {
                    lookup.cherry_overlays =
                        Some(["cherry_overlay_flowering", "cherry_overlay"].map(|name| {
                            lookup.intern_model(
                                Some(&format!("minecraft:block/leaves/{name}")),
                                models,
                                atlas,
                            )
                        }));
                }
                298 => {
                    lookup.cacao_overlays = Some(std::array::from_fn(|i| {
                        lookup.intern_model(
                            Some(&format!("minecraft:block/leaves/cacao_overlay_stage{i}")),
                            models,
                            atlas,
                        )
                    }));
                }
                691 => {
                    lookup.pumpkin_stages = Some(std::array::from_fn(|i| {
                        lookup.intern_model(
                            Some(&format!("minecraft:block/crops_pumpkin/stage{}", i + 1)),
                            models,
                            atlas,
                        )
                    }));
                }
                330..=335 => {
                    let Some(prefix) = binding
                        .json_model
                        .as_deref()
                        .and_then(|s| s.strip_suffix("/0"))
                    else {
                        continue;
                    };
                    lookup.meta_masks[binding.block_id as usize] = 0x60;
                    for count in 1..=3 {
                        let id = format!("{prefix}/{count}");
                        let model = lookup.intern_model(Some(&id), models, atlas);
                        lookup.extended.insert(
                            (binding.block_id as usize, count << 5),
                            BlockVisual {
                                model,
                                side_layers: [atlas.layer(&id); 6],
                                ..base
                            },
                        );
                    }
                }
                _ => {}
            }
            // BlockModelGenericPortal indexes all 16 models by DyeColor.blockMeta.
            // The four-bit table above already covers uncoloured and white.
            // Bit 3 enables the dye in bits 4..7. Axis and source are independent.
            if base.is_portal()
                && let Some((prefix, _)) = binding
                    .json_model
                    .as_deref()
                    .and_then(|s| s.rsplit_once('/'))
            {
                lookup.meta_masks[binding.block_id as usize] = 0xf8;
                for (color, name) in crate::SIGN_BOARD_COLORS.into_iter().enumerate().skip(1) {
                    let id = format!("{prefix}/{name}");
                    let model = lookup.intern_model(Some(&id), models, atlas);
                    let visual = BlockVisual {
                        model,
                        side_layers: [atlas.layer(&id); 6],
                        ..base
                    };
                    lookup
                        .extended
                        .insert((binding.block_id as usize, (color as u8) << 4 | 8), visual);
                }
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
        // The exporter samples legacy bit 3. PistonCommon uses bit 6
        // for extended state when bit 7 marks the new metadata format.
        let meta = if meta & 128 != 0 && matches!(block_id, 520 | 521 | 524) {
            (meta & 7) | ((meta & 64) >> 3)
        } else {
            meta
        };
        if meta >= 16 {
            // BlockModelGenericPebbles uses the full byte modulo three.
            if block_id == 880 {
                return self.get(block_id, meta % 3);
            }
            // BlockModelGenericCake indexes six models with the full data byte.
            if block_id == 840 {
                return self
                    .table
                    .get((block_id << 4) | usize::from(meta % 6))
                    .unwrap_or(&BlockVisual::EMPTY);
            }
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

    pub fn thin_fence_models(&self, id: u16) -> [Option<&BakedModel>; 3] {
        self.thin_fences[usize::from(id - 890)].map(|index| index.map(|i| &self.models[i as usize]))
    }

    pub fn raised_spikes(&self, v: &BlockVisual, meta: u8) -> Option<&BakedModel> {
        if v.attachment != Attachment::Spikes || meta & 1 != 0 {
            return None;
        }
        self.models.get(self.spikes? as usize)
    }

    pub fn plant_overlay(&self, id: u16, meta: u8, item: bool) -> Option<&BakedModel> {
        let growth = meta >> 4;
        let index = match id {
            297 => self.cherry_overlays?[usize::from(item || growth > 0)],
            298 if item => self.cacao_overlays?[3],
            298 if growth > 0 => self.cacao_overlays?[usize::from((growth - 1).min(3))],
            691 if !item && meta > 0 => self.pumpkin_stages?[usize::from((meta - 1) & 3)],
            _ => return None,
        };
        self.models.get(index as usize)
    }

    pub fn piston_head(&self, meta: u8, half: bool) -> Option<&BakedModel> {
        let models = &self.piston_heads.as_ref()?[usize::from(half)];
        self.models
            .get(models[usize::from((meta >> 3) & 3) % models.len()] as usize)
    }

    pub fn attached_model(&self, v: &BlockVisual, meta: u8) -> Option<&BakedModel> {
        use Attachment::*;
        let state = usize::from((meta >> 2) & 3);
        let index = match v.attachment {
            RubyglassGrowth if matches!(meta & 24, 8 | 16) => self
                .attached_pairs
                .get(&v.model)
                .map(|pair| pair[usize::from(meta & 16 != 0)]),
            Chest if matches!(state, 1 | 2) => self
                .attached_pairs
                .get(&v.model)
                .map(|pair| pair[state - 1]),
            PressurePlate | Button => {
                let bit = if v.attachment == Button { 8 } else { 1 };
                self.attached_pairs
                    .get(&v.model)
                    .map(|pair| pair[usize::from(meta & bit != 0)])
            }
            Lever if meta & 16 != 0 => self.lever_active,
            Repeater | ActiveRepeater => self
                .repeaters
                .as_ref()
                .map(|pair| pair[usize::from(v.attachment == ActiveRepeater)][state]),
            Timer => self
                .timers
                .as_ref()
                .map(|pair| pair[usize::from(meta & 2 != 0)][state]),
            PistonHead => return self.piston_head(meta, false).or_else(|| self.model(v)),
            _ => None,
        };
        index
            .and_then(|id| self.models.get(id as usize))
            .or_else(|| self.model(v))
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
            rotation: [v.rot_x, v.rot_y],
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
