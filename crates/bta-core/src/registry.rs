use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PREPARED_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparedManifest {
    pub schema_version: u32,
    pub bta_version: String,
    pub jar_sha256: String,
    pub jar_path: String,
    pub resources_dir: Option<String>,
    pub block_count: usize,
    pub item_count: usize,
    pub biome_count: usize,
    pub recipe_count: usize,
    pub texture_count: usize,
    pub model_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RegistryBundle {
    pub blocks: Vec<BlockDef>,
    pub items: Vec<ItemDef>,
    pub biomes: Vec<BiomeDef>,
    pub recipes: Vec<RecipeDef>,
    pub item_groups: BTreeMap<String, Vec<ItemStackSpec>>,
    pub block_models: Vec<BlockModelBinding>,
    pub item_models: Vec<ItemModelBinding>,
    pub world_types: Vec<WorldTypeDef>,
    #[serde(default)]
    pub blast_furnace_recipes: Vec<RecipeDef>,
    #[serde(default)]
    pub trommel_recipes: Vec<RecipeDef>,
    #[serde(default)]
    pub achievements: Vec<AchievementDef>,
    #[serde(default)]
    pub stats: Vec<StatDef>,
    #[serde(default)]
    pub entities: Vec<EntityDef>,
    #[serde(default)]
    pub block_properties: BTreeMap<u16, BlockProperties>,
    #[serde(default)]
    pub item_properties: BTreeMap<u16, ItemProperties>,
    /// Native page order, including empty slots (36 positions per page).
    #[serde(default)]
    pub creative_catalog: Vec<Option<CreativeItemDef>>,
    #[serde(default)]
    pub subtype_keys: BTreeMap<u16, ItemSubtypeNames>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreativeItemDef {
    pub id: u16,
    pub count: u8,
    pub meta: i16,
    pub item_key: String,
    pub display_name: String,
    /// Uncompressed, named root CompoundTag (empty for untagged stacks).
    pub nbt: Vec<u8>,
    /// Sprite selected by the item model with this exact stack, including NBT.
    pub icon_texture: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtypeNameDef {
    pub item_key: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemSubtypeNames {
    /// Bits BTA uses for naming. -1 preserves an exact metadata value.
    pub(crate) meta_mask: i16,
    pub(crate) default: SubtypeNameDef,
    pub(crate) variants: BTreeMap<i16, SubtypeNameDef>,
}

impl RegistryBundle {
    /// Name of an untagged stack. Tagged creative variants carry their own name.
    pub fn subtype_name(&self, id: u16, meta: i16) -> Option<&SubtypeNameDef> {
        let names = self.subtype_keys.get(&id)?;
        Some(
            names
                .variants
                .get(&(meta & names.meta_mask))
                .unwrap_or(&names.default),
        )
    }

    pub fn display_name(&self, id: u16, meta: i16) -> Option<&str> {
        Some(&self.subtype_name(id, meta)?.display_name)
    }

    pub fn block_props(&self, id: u16) -> Option<&BlockProperties> {
        self.block_properties.get(&id)
    }

    pub fn item_props(&self, id: u16) -> Option<&ItemProperties> {
        self.item_properties.get(&id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockDef {
    pub id: u16,
    pub namespace_id: String,
    pub translation_key: String,
    pub hardness: f32,
    pub blast_resistance: f32,
    pub light_block: u8,
    pub light_emission: u8,
    pub material: String,
    pub material_color: u32,
    pub is_solid_render: bool,
    pub is_cube_shaped: bool,
    pub is_collidable: bool,
    pub is_translucent: bool,
    pub is_liquid: bool,
    pub is_replaceable: bool,
    pub friction: f32,
    pub render_layer: u8,
    /// Default AABB `[min_x, min_y, min_z, max_x, max_y, max_z]`.
    pub bounds: [f32; 6],
    /// Primary particle/fallback texture namespace ID, e.g. `"minecraft:block/stone"`.
    pub particle_texture: Option<String>,
    /// Optional colorizer hint: `"none"`, `"grass"`, `"foliage"`, `"pine"`, `"birch"`, `"water"`, `"redstone"`.
    pub tint_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemDef {
    pub id: u16,
    pub namespace_id: String,
    pub translation_key: String,
    pub max_stack_size: u16,
    pub max_damage: u16,
    pub has_subtypes: bool,
    pub is_block_item: bool,
    pub block_id: Option<u16>,
    pub icon_texture: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockProperties {
    /// The block's configured blast resistance, also available on `BlockDef`.
    #[serde(default)]
    pub blast_resistance: f32,
    #[serde(default)]
    pub flammability: u16,
    #[serde(default)]
    pub burn_chance: u16,
    #[serde(default)]
    pub slipperiness: f32,
    #[serde(default)]
    pub is_solid: bool,
    #[serde(default)]
    pub blocks_motion: bool,
    /// Whether the native light lookup samples surrounding blocks at this surface.
    #[serde(default)]
    pub lit_interior_surface: Option<bool>,
    #[serde(default)]
    pub tool_tier: Option<String>,
    #[serde(default)]
    pub mining_level: Option<i32>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub step_sound: Option<String>,
    /// `BlockSound.getBreakSoundName` (`random.glass` for glass, `random.fizz` for fire).
    #[serde(default)]
    pub break_sound: Option<String>,
    /// `BlockSound.getVolume` and `getPitch` (metal 1.5 pitch, fire 0.5 volume).
    #[serde(default = "one")]
    pub sound_volume: f32,
    #[serde(default = "one")]
    pub sound_pitch: f32,
}

fn one() -> f32 {
    1.0
}

impl Default for BlockProperties {
    fn default() -> Self {
        Self {
            blast_resistance: 0.0,
            flammability: 0,
            burn_chance: 0,
            slipperiness: 0.0,
            is_solid: false,
            blocks_motion: false,
            lit_interior_surface: None,
            tool_tier: None,
            mining_level: None,
            tags: Vec::new(),
            step_sound: None,
            break_sound: None,
            sound_volume: 1.0,
            sound_pitch: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ItemProperties {
    /// Original signed value returned by the Java item accessor.
    #[serde(default)]
    pub max_damage: i32,
    #[serde(default)]
    pub tool_material: Option<String>,
    /// Base mining speed on an effective block at default metadata.
    #[serde(default)]
    pub mining_speed: f32,
    #[serde(default)]
    pub attack_damage: i32,
    #[serde(default)]
    pub(crate) armor_material: Option<String>,
    #[serde(default)]
    pub armor_slot: Option<u8>,
    #[serde(default)]
    pub heal_amount: i32,
    #[serde(default)]
    pub(crate) ticks_per_heal: i32,
    /// Regular furnace fuel yield for the default stack.
    #[serde(default)]
    pub fuel_ticks: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiomeDef {
    pub(crate) numeric_id: i32,
    pub registry_key: String,
    pub translation_key: String,
    pub color: u32,
    pub(crate) sky_color: u32,
    pub(crate) default_temperature: f64,
    pub(crate) default_humidity: f64,
    pub(crate) default_variety: f64,
    pub(crate) top_block: u16,
    pub(crate) filler_block: u16,
    pub(crate) has_rain: bool,
    pub(crate) has_snow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemStackSpec {
    pub id: String,
    #[serde(default = "default_one")]
    pub amount: u16,
    #[serde(default)]
    pub meta: i16,
}

fn default_one() -> u16 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeDef {
    pub name: String,
    pub recipe_type: String,
    /// Shaped pattern rows (if shaped crafting).
    #[serde(default)]
    pub pattern: Vec<String>,
    /// Symbol -> stack or item group name (prefixed with `"#"` for group).
    #[serde(default)]
    pub symbols: BTreeMap<String, RecipeIngredient>,
    /// Shapeless or single-input ingredients (furnace, blast furnace, trommel, shapeless).
    #[serde(default)]
    pub inputs: Vec<RecipeIngredient>,
    /// Primary output stack (if single output).
    pub output: Option<ItemStackSpec>,
    /// Weighted/ranged outputs (for trommel etc.).
    #[serde(default)]
    pub weighted_outputs: Vec<WeightedOutputSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeIngredient {
    pub stack: Option<ItemStackSpec>,
    pub group: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeightedOutputSpec {
    pub stack: ItemStackSpec,
    pub weight: f64,
    pub min_yield: u16,
    pub max_yield: u16,
    /// Inclusive metadata range, when the loot randomizes metadata.
    #[serde(default)]
    pub meta_range: Option<[i16; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockModelBinding {
    pub block_id: u16,
    pub model_class: String,
    pub render_layer: u8,
    /// Per-face fallback textures `[bottom(-Y), top(+Y), north(-Z), south(+Z), west(-X), east(+X)]`.
    pub side_textures: [Option<String>; 6],
    /// Dragonfly JSON model path if backed by a Mojang/Dragonfly JSON model (e.g. `"minecraft:block/stone"`).
    pub json_model: Option<String>,
    /// Bits that change standalone geometry or face textures in the local dispatcher.
    #[serde(default = "legacy_metadata_mask")]
    pub meta_mask: u8,
    /// Optional metadata-specific JSON models or texture overrides.
    #[serde(default)]
    pub meta_variants: BTreeMap<u8, BlockVariantVisual>,
    /// Geometry archetype hint for procedural BTA models when JSON is absent:
    /// `"cube"`, `"cross"`, `"fluid"`, `"stairs"`, `"slab"`, `"torch"`, `"fence"`, `"door"`, `"trapdoor"`, `"rail"`, `"fire"`, `"wire"`, `"layer"`, `"custom"`.
    pub archetype: String,
}

fn legacy_metadata_mask() -> u8 {
    15
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockVariantVisual {
    pub json_model: Option<String>,
    pub side_textures: [Option<String>; 6],
    pub rot_x: i16,
    pub rot_y: i16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemModelBinding {
    pub item_id: u16,
    pub icon_texture: Option<String>,
    pub(crate) is_block_model: bool,
    #[serde(default)]
    pub should_render_3d: bool,
    /// BTA item dispatcher class. Block items link to BlockModelBinding via ItemDef.block_id.
    #[serde(default)]
    pub(crate) model_class: String,
    #[serde(default)]
    pub gui_transform: Option<GuiModelTransform>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuiModelTransform {
    pub translation: [f32; 3],
    pub rotation: [f32; 3],
    pub(crate) scale: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldTypeDef {
    pub key: String,
    pub translation_key: String,
    pub min_y: i32,
    pub max_y: i32,
    pub ocean_y: i32,
    pub(crate) default_season: Option<String>,
    #[serde(default)]
    pub season_config: Option<SeasonConfig>,
    /// Runtime weather language key, such as `weather.overworld.clear`.
    #[serde(default)]
    pub default_weather: Option<String>,
    #[serde(default)]
    pub sea_level: i32,
    /// Default dimension for this world type. Untagged types use the world-type groups.
    #[serde(default)]
    pub dimension_id: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeasonConfig {
    #[serde(default)]
    pub is_cycle: bool,
    #[serde(default)]
    pub seasons: Vec<SeasonDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeasonDef {
    #[serde(default)]
    pub(crate) key: String,
    #[serde(default)]
    pub name_key: String,
    /// Length in world days. A single season has no finite duration.
    #[serde(default)]
    pub length_days: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AchievementDef {
    /// The runtime stat uses a namespaced string ID.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name_key: String,
    #[serde(default)]
    pub desc_key: String,
    #[serde(default)]
    pub parent_key: Option<String>,
    #[serde(default)]
    pub icon_item_id: u16,
    #[serde(default)]
    pub icon_meta: i16,
    /// Index into the ordered achievement pages. Hidden or unplaced achievements can omit it.
    #[serde(default)]
    pub page: Option<usize>,
    #[serde(default)]
    pub x: Option<i32>,
    #[serde(default)]
    pub y: Option<i32>,
    #[serde(default)]
    pub is_special: bool,
    #[serde(default)]
    pub is_secret: bool,
    #[serde(default)]
    pub clientside: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatDef {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name_key: String,
    #[serde(default)]
    pub(crate) kind: String,
    #[serde(default)]
    pub clientside: bool,
    #[serde(default)]
    pub item_id: Option<u16>,
    #[serde(default)]
    pub entity_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityDef {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub numeric_id: i32,
    #[serde(default)]
    pub name_key: Option<String>,
    #[serde(default)]
    pub max_health: Option<i32>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    /// `hostile`, `passive`, `neutral`, or `non_mob`.
    #[serde(default)]
    pub classification: String,
    /// BTA's independent spawn category, if the class participates in natural spawning.
    #[serde(default)]
    pub(crate) spawn_category: Option<String>,
}

/// Resolved Dragonfly / Mojang-style JSON block model.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResolvedBlockModel {
    pub ambient_occlusion: bool,
    pub render_layer: u8,
    pub particle: Option<String>,
    pub elements: Vec<ResolvedModelElement>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedModelElement {
    /// `[x, y, z]` in 0..=16 block-space units.
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub shade: bool,
    #[serde(default)]
    pub light_emission: u8,
    pub rotation: Option<ModelElementRotation>,
    /// Faces indexed by `[down(-Y), up(+Y), north(-Z), south(+Z), west(-X), east(+X)]`.
    pub faces: [Option<ResolvedModelFace>; 6],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelElementRotation {
    pub origin: [f32; 3],
    /// 0 = X, 1 = Y, 2 = Z.
    pub axis: u8,
    pub angle: f32,
    pub rescale: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedModelFace {
    pub texture: String,
    /// `[u1, v1, u2, v2]` in 0..=16 texture-space units.
    pub uv: [f32; 4],
    /// Optional cull face index `0..6` (`down, up, north, south, west, east`).
    pub cull_face: Option<u8>,
    /// UV rotation in degrees (0, 90, 180, 270).
    pub rotation: u16,
    pub tint_index: i32,
}
