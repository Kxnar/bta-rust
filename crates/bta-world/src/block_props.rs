use crate::ids::*;
use bta_core::registry::RegistryBundle;
use std::sync::Arc;
const CORE: &[(u16, f32)] = &[
    (STONE, 1.5),
    (ALGAE, 0.),
    (70, 0.4),
    (111, 0.8),
    (550, 1.5),
    (crate::redstone::CONDUIT, 1.5),
    (THERMAL_VENT, 1.5),
    (COBWEB, 4.),
    (90, 2.00),
    (91, 2.00),
    (230, 0.60),
    (231, 1.00),
    (434, 5.00),
    (450, 0.00),
    (460, 0.00),
    (461, 0.00),
    (490, 0.50),
    (491, 0.50),
    (492, 0.50),
    (493, 0.50),
    (500, 1.50),
    (501, 1.50),
    (510, 0.00),
    (511, 0.00),
    (520, 0.50),
    (521, 0.50),
    (522, 0.50),
    (523, -1.00),
    (530, 0.80),
    (540, 0.70),
    (541, 0.70),
    (542, 0.70),
    (560, 1.50),
    (580, 0.00),
    (610, 0.20),
    (640, 5.00),
    (670, 3.50),
    (671, 3.50),
    (690, 0.00),
    (691, 0.00),
    (700, 0.60),
    (710, 1.00),
    (711, 1.00),
    (713, 1.00),
    (714, 1.00),
    (780, 2.00),
    (1100, 0.50),
    (1101, 0.50),
    (1102, 0.50),
    (1103, 0.50),
    (1104, 0.10),
    (1105, 0.50),
    (1110, 0.50),
    (1111, 0.50),
    (1112, 0.50),
    (1113, 0.50),
    (1114, 0.10),
    (1115, 0.50),
    (1116, 0.40),
    (1117, 0.90),
    (1118, 0.50),
    (1119, 0.50),
    (OBSIDIAN, 10.),
    (FIRE, 0.),
    (PORTAL_NETHER, -1.),
    (BASALT, 1.5),
    (LIMESTONE, 1.5),
    (GRANITE, 1.5),
    (PERMAFROST, 1.5),
    (COBBLE_STONE, 2.0),
    (SANDSTONE, 0.8),
    (PLANKS_OAK, 2.0),
    (TORCH_COAL, 0.0),
    (SLAB_COBBLE_STONE, 2.0),
    (GLASS, 0.3),
    (GLASS_STEEL, 0.3),
    (GRASS, 0.6),
    (GRASS_SCORCHED, 0.6),
    (DIRT, 0.5),
    (DIRT_SCORCHED, 0.5),
    (MUD, 0.6),
    (MUD_BAKED, 1.5),
    (232, 0.6),
    (233, 1.0),
    (SAND, 0.5),
    (GRAVEL, 0.6),
    (BEDROCK, -1.0),
    (BONESHALE, 16.0),
    (FLUID_WATER_FLOWING, 100.0),
    (FLUID_WATER_STILL, 100.0),
    (FLUID_ACID_FLOWING, 100.0),
    (FLUID_ACID_STILL, 100.0),
    (FLUID_LAVA_FLOWING, 0.0),
    (FLUID_LAVA_STILL, 100.0),
    (LOG_OAK, 2.0),
    (LOG_PINE, 2.0),
    (LOG_BIRCH, 2.0),
    (LEAVES_OAK, 0.2),
    (LEAVES_PINE, 0.2),
    (LEAVES_BIRCH, 0.2),
    (TALLGRASS, 0.0),
    (TALLGRASS_FERN, 0.0),
    (FLOWER_YELLOW, 0.0),
    (FLOWER_RED, 0.0),
    (ORE_COAL_STONE, 3.0),
    (ORE_COAL_BASALT, 3.0),
    (ORE_COAL_LIMESTONE, 3.0),
    (ORE_COAL_GRANITE, 3.0),
    (ORE_COAL_PERMAFROST, 3.0),
    (ORE_IRON_STONE, 3.0),
    (ORE_IRON_BASALT, 3.0),
    (ORE_IRON_LIMESTONE, 3.0),
    (ORE_IRON_GRANITE, 3.0),
    (ORE_IRON_PERMAFROST, 3.0),
    (ORE_GOLD_STONE, 3.0),
    (ORE_GOLD_BASALT, 3.0),
    (ORE_GOLD_LIMESTONE, 3.0),
    (ORE_GOLD_GRANITE, 3.0),
    (ORE_GOLD_PERMAFROST, 3.0),
    (ORE_REDSTONE_STONE, 3.0),
    (ORE_REDSTONE_BASALT, 3.0),
    (ORE_REDSTONE_LIMESTONE, 3.0),
    (ORE_REDSTONE_GRANITE, 3.0),
    (ORE_REDSTONE_PERMAFROST, 3.0),
    (400, 3.0),
    (401, 3.0),
    (402, 3.0),
    (403, 3.0),
    (404, 3.0),
    (ORE_DIAMOND_STONE, 3.0),
    (ORE_DIAMOND_BASALT, 3.0),
    (ORE_DIAMOND_LIMESTONE, 3.0),
    (ORE_DIAMOND_GRANITE, 3.0),
    (ORE_DIAMOND_PERMAFROST, 3.0),
    (LEVER_COBBLE_STONE, 0.5),
    (DOOR_PLANKS_OAK_BOTTOM, 3.0),
    (DOOR_PLANKS_OAK_TOP, 3.0),
    (592, 5.),
    (593, 5.),
    (594, 3.),
    (595, 3.),
    (596, 1.),
    (597, 1.),
    (598, 6.),
    (599, 6.),
    (662, 7.),
    (663, 7.),
    (680, 2.5),
    (681, 2.5),
    (683, 2.5),
    (WORKBENCH, 2.5),
    (FURNACE_STONE_IDLE, 3.5),
    (FURNACE_STONE_ACTIVE, 3.5),
    (CHEST_PLANKS_OAK, 2.5),
    (LAYER_SNOW, 0.1),
    (721, 0.),
    (722, 1.5),
    (723, 0.1),
    (ICE, 0.5),
    (PERMAICE, 1.5),
    (BLOCK_SNOW, 0.2),
    (870, 0.1),
    (871, 0.1),
    (872, 0.1),
    (873, 0.1),
    (920, 0.1),
    (921, 0.1),
    (922, 0.1),
    (923, 0.1),
    (BLOCK_CLAY, 0.6),
    (OVERLAY_PEBBLES, 0.),
    (MUSHROOM_RED, 0.),
    (MUSHROOM_BROWN, 0.),
    (240, 1.5),
    (241, 1.5),
    (242, 1.5),
    (243, 1.5),
    (140, 2.0),
    (142, 2.0),
    (143, 2.0),
    (144, 2.0),
    (145, 2.0),
    (146, 2.0),
    (147, 2.0),
    (148, 2.0),
    (149, 2.0),
    (150, 2.0),
    (151, 2.0),
    (152, 2.0),
    (153, 2.0),
    (154, 2.0),
    (155, 2.0),
    (156, 2.0),
    (157, 2.0),
    (158, 2.0),
    (159, 2.0),
    (160, 2.0),
    (STAIRS_COBBLE_STONE, 2.0),
    (162, 2.0),
    (163, 2.0),
    (164, 2.0),
    (165, 2.0),
    (166, 2.0),
    (167, 2.0),
    (168, 2.0),
    (169, 2.0),
    (170, 2.0),
    (171, 2.0),
    (172, 2.0),
    (173, 2.0),
    (174, 2.0),
    (175, 2.0),
    (176, 2.0),
    (177, 2.0),
    (DIRT_SCORCHED_RICH, 0.6),
    (LOG_CHERRY, 2.0),
    (LOG_EUCALYPTUS, 2.0),
    (LOG_OAK_MOSSY, 2.0),
    (LOG_THORN, 2.0),
    (LOG_PALM, 2.0),
    (291, 0.2),
    (LEAVES_CHERRY, 0.2),
    (LEAVES_EUCALYPTUS, 0.2),
    (LEAVES_SHRUB, 0.2),
    (297, 0.2),
    (LEAVES_CACAO, 0.2),
    (LEAVES_THORN, 0.2),
    (LEAVES_PALM, 0.2),
    (310, 0.0),
    (311, 0.0),
    (312, 0.0),
    (313, 0.0),
    (314, 0.0),
    (315, 0.0),
    (316, 0.0),
    (317, 0.0),
    (318, 0.0),
    (319, 0.0),
    (TALLGRASS_FERN, 0.0),
    (DEADBUSH, 0.0),
    (SPINIFEX, 0.0),
    (FLOWER_PINK, 0.0),
    (FLOWER_PURPLE, 0.0),
    (FLOWER_LIGHT_BLUE, 0.0),
    (FLOWER_ORANGE, 0.0),
    (ORE_LAPIS_STONE, 3.0),
    (381, 3.0),
    (382, 3.0),
    (383, 3.0),
    (384, 3.0),
    (BUTTON_STONE, 0.5),
    (471, 0.5),
    (472, 0.5),
    (TRAPDOOR_PLANKS_OAK, 3.0),
    (571, 5.0),
    (572, 0.3),
    (573, 3.0),
    (574, 5.0),
    (CACTUS, 0.4),
    (SUGARCANE, 0.0),
    (PUMPKIN, 1.0),
    (791, 1.0),
    (792, 1.0),
    (793, 1.0),
    (805, 0.4),
    (806, 0.4),
    (807, 0.4),
    (808, 0.4),
    (809, 0.4),
    (CAKE, 0.5),
    (841, 0.5),
    (998, 2.0),
    (999, 2.0),
    (1000, 2.0),
    (1001, 2.0),
    (1002, 2.0),
    (1003, 2.0),
    (1004, 2.0),
    (1005, 2.0),
    (1006, 2.0),
    (1007, 2.0),
    (1008, 2.0),
    (1009, 2.0),
    (1035, 2.0),
    (1036, 2.0),
    (1037, 2.0),
    (1038, 1.5),
    (1039, 1.5),
    (1048, 2.0),
    (1049, 2.0),
    (1050, 2.0),
    (1051, 2.0),
    (1052, 2.0),
    (1053, 2.0),
    (1054, 2.0),
    (1055, 2.0),
    (1071, 2.0),
    (1087, 2.0),
    (1088, 2.0),
    (1090, 2.0),
    (1091, 2.0),
    (1120, 0.5),
    (1121, 0.5),
    (1122, 0.5),
    (1123, 0.5),
    (1124, 0.1),
    (1125, 0.5),
    (1126, 0.4),
    (1127, 0.9),
    (1128, 0.5),
    (1129, 0.5),
];
#[derive(Debug, Clone, Copy)]
struct Properties {
    solid: bool,
    material_solid: bool,
    material_blocks_motion: bool,
    normal_cube: bool,
    opaque: bool,
    collidable: bool,
    liquid: bool,
    fluid_blocks: bool,
    replace: bool,
    absorption: u8,
    emission: u8,
    hardness: f32,
    friction: f32,
    bounds: [f32; 6],
    fence_connections: Option<u8>,
    catches_fire: Option<bool>,
    lit_interior_surface: Option<bool>,
}
const WOOD_FENCE_CONNECTION: u8 = 1;
const METAL_FENCE_CONNECTION: u8 = 2;

const CUBE: Properties = Properties {
    solid: true,
    material_solid: true,
    material_blocks_motion: true,
    normal_cube: true,
    opaque: true,
    collidable: true,
    liquid: false,
    fluid_blocks: true,
    replace: false,
    absorption: 255,
    emission: 0,
    hardness: 1.0,
    friction: 0.6,
    bounds: [0., 0., 0., 1., 1., 1.],
    fence_connections: None,
    catches_fire: None,
    lit_interior_surface: None,
};
#[derive(Clone, Debug)]
pub struct BlockTable {
    entries: Arc<[Properties]>,
    fuels: Arc<rustc_hash::FxHashMap<u16, u16>>,
    item_limits: Arc<rustc_hash::FxHashMap<u16, u16>>,
    pub(crate) palette: Vec<u16>,
}
impl Default for BlockTable {
    fn default() -> Self {
        Self::from_registry(&RegistryBundle::default())
    }
}
impl BlockTable {
    pub fn from_registry(reg: &RegistryBundle) -> Self {
        let max = reg
            .blocks
            .iter()
            .map(|b| b.id)
            .chain(CORE.iter().map(|v| v.0))
            .max()
            .unwrap_or(0);
        let mut entries = vec![CUBE; max as usize + 1];
        let air = Properties {
            solid: false,
            material_solid: false,
            material_blocks_motion: false,
            opaque: false,
            collidable: false,
            fluid_blocks: false,
            replace: true,
            normal_cube: false,
            absorption: 0,
            hardness: 0.,
            ..CUBE
        };
        entries[0] = air;
        for &(id, hardness) in CORE {
            let p = &mut entries[id as usize];
            p.hardness = hardness;
            match id {
                FLUID_WATER_STILL | FLUID_WATER_FLOWING | FLUID_LAVA_STILL | FLUID_LAVA_FLOWING => {
                    *p = Properties {
                        liquid: true,
                        hardness,
                        absorption: 3,
                        ..air
                    };
                    if matches!(id, FLUID_LAVA_STILL | FLUID_LAVA_FLOWING) {
                        p.emission = 15;
                        p.absorption = 255;
                    }
                }
                70
                | 111
                | 620
                | FIRE
                | PORTAL_NETHER
                | MUSHROOM_RED
                | MUSHROOM_BROWN
                | OVERLAY_PEBBLES
                | TORCH_COAL
                | 310..=324
                | 330..=335
                | LEVER_COBBLE_STONE
                | SUGARCANE
                | 470..=472
                | 1120..=1129 => {
                    *p = Properties {
                        hardness,
                        replace: matches!(id, 320..=324 | 330..=335|MUSHROOM_RED|MUSHROOM_BROWN),
                        ..air
                    };
                    if id == OVERLAY_PEBBLES {
                        p.bounds[4] = 0.0625;
                    }
                    if id == FIRE {
                        p.emission = 15;
                    }
                    if id == PORTAL_NETHER {
                        p.emission = 11;
                    }
                    if id == MUSHROOM_BROWN {
                        p.emission = 1;
                    }
                    if id == TORCH_COAL {
                        p.emission = 14;
                        p.bounds = [0.4, 0., 0.4, 0.6, 0.6, 0.6];
                    } else if id == TALLGRASS {
                        p.bounds = [0.1, 0., 0.1, 0.9, 0.8, 0.9];
                    } else if matches!(id, FLOWER_RED | FLOWER_YELLOW) {
                        p.bounds = [0.3, 0., 0.3, 0.7, 0.6, 0.7];
                    }
                }
                FLUID_ACID_FLOWING | FLUID_ACID_STILL => {
                    *p = Properties {
                        liquid: true,
                        hardness,
                        ..air
                    };
                }
                ICE | GLASS | GLASS_STEEL | 290..=300 => {
                    p.opaque = false;
                    p.absorption = match id {
                        GLASS | GLASS_STEEL => 0,
                        ICE | PERMAICE => 3,
                        _ => 1,
                    };
                    if matches!(id, ICE | PERMAICE) {
                        p.friction = 0.98;
                    }
                }
                720..=723 => {
                    p.opaque = false;
                    p.absorption = 0;
                    p.bounds[4] = 0.125;
                    p.replace = matches!(id, 720 | 723);
                    p.solid = matches!(id, 721 | 722);
                    p.material_solid = p.solid;
                    p.material_blocks_motion = p.solid;
                }
                id if is_slab(id) => {
                    p.opaque = false;
                    p.absorption = 1;
                    p.bounds[4] = 0.5;
                    p.replace = false;
                }
                590..=599 => {
                    p.opaque = false;
                    p.absorption = 0;
                    p.bounds[5] = 0.1875;
                }
                PERMAICE => p.friction = 0.98,
                870..=873 | 920..=923 => {
                    p.opaque = false;
                    p.absorption = 0;
                    p.emission = if id < 900 { 14 } else { 0 };
                    p.bounds = [0.3125, 0., 0.3125, 0.6875, 0.5, 0.6875];
                }
                CACTUS => {
                    p.opaque = false;
                    p.absorption = 0;
                    p.bounds = [0.0625, 0., 0.0625, 0.9375, 1., 0.9375];
                }
                233 => p.emission = 9,
                FURNACE_STONE_ACTIVE => p.emission = 13,
                _ => {}
            }
        }
        for id in [
            450, 460, 461, 490, 491, 492, 493, 510, 511, 512, 540, 541, 542, 690, 691, 710, 711,
            713, 714,
        ] {
            let p = &mut entries[id];
            p.opaque = false;
            p.solid = false;
            p.material_solid = matches!(id, 490..=493 | 710..=711 | 713..=714);
            p.material_blocks_motion = p.material_solid;
            p.collidable = false;
            p.absorption = 0;
        }
        entries[450].bounds[4] = 0.0625;
        for id in [510, 511, 512, 540, 541, 542] {
            entries[id].bounds[4] = 0.125;
        }
        // Without registry data, approximate normal cubes by opaque solids.
        for p in entries.iter_mut() {
            p.normal_cube = p.opaque && p.solid;
        }
        entries[820].emission = 15;
        entries[461].emission = 7;
        entries[610].bounds[4] = 0.5625;
        entries[700].bounds[4] = 0.9375;
        entries[700].opaque = false;
        // Materials.CACTUS is notSolidBlocking, even without a prepared registry.
        entries[CACTUS as usize].opaque = false;
        entries[550].opaque = false; // BlockLogicSpikes.isCubeShaped()
        for (id, p) in entries.iter_mut().enumerate() {
            // BlockLogicConduit is solid-rendered but never a normal cube.
            let id_u16 = id as u16;
            p.normal_cube = p.opaque
                && p.solid
                && !is_stairs(id_u16)
                && !matches!(id, 80 | 81 | 890..=892)
                && id != usize::from(crate::redstone::CONDUIT);
            if crate::redstone::plate(id_u16) || is_button(id_u16) {
                p.normal_cube = false;
                p.opaque = false;
                p.collidable = false;
                p.solid = false;
                p.absorption = 0;
            }
            p.fluid_blocks = id_u16 != AIR
                && !matches!(
                    id_u16,
                    FLUID_WATER_FLOWING
                        | FLUID_WATER_STILL
                        | FLUID_LAVA_FLOWING
                        | FLUID_LAVA_STILL
                        | FLUID_ACID_FLOWING
                        | FLUID_ACID_STILL
                        | 60
                        | 111
                        | 310..=324
                        | 330..=335
                        | 340..=341
                        | 450
                        | 460..=461
                        | 470..=472
                        | 480
                        | 510..=512
                        | 540..=542
                        | 630
                        | 633..=634
                        | 690..=691
                        | 720..=721
                        | 723
                        | 750
                        | 770
                        | 830..=831
                        | 840..=841
                        | 870..=874
                        | 880
                        | 920..=923
                        | 1030..=1031
                        | 1060..=1061
                        | 1120..=1129
                );
        }
        for b in &reg.blocks {
            // BTA isCollidable includes selectable fluids and nonblocking decorations.
            let collidable = b.is_collidable
                && !crate::redstone::plate(b.id)
                && !matches!(b.id, 710 | 711 | 713 | 714)
                && !b.is_liquid
                && !matches!(
                    b.id,
                    AIR | TORCH_COAL | LEVER_COBBLE_STONE | FLOWER_RED | FLOWER_YELLOW | TALLGRASS
                )
                && !matches!(
                    b.material.to_ascii_lowercase().as_str(),
                    "plant" | "plants" | "fire" | "decoration"
                );
            let solid = collidable && !b.is_replaceable;
            let material = reg.block_props(b.id);
            entries[b.id as usize] = Properties {
                solid,
                material_solid: material.map_or(solid, |p| p.is_solid),
                material_blocks_motion: material.map_or(solid, |p| p.blocks_motion),
                normal_cube: b.is_cube_shaped
                    && b.is_solid_render
                    && material.is_none_or(|p| p.blocks_motion)
                    && !matches!(
                        b.material.as_str(),
                        "leaves"
                            | "glass"
                            | "explosive"
                            | "ice"
                            | "top_snow"
                            | "top_ash"
                            | "cactus"
                    ),
                opaque: b.is_solid_render,
                collidable,
                liquid: b.is_liquid,
                fluid_blocks: b.id != AIR
                    && !matches!(
                        b.id,
                        FLUID_WATER_FLOWING
                            | FLUID_WATER_STILL
                            | FLUID_LAVA_FLOWING
                            | FLUID_LAVA_STILL
                            | FLUID_ACID_FLOWING
                            | FLUID_ACID_STILL
                    )
                    && !material.map_or_else(
                        || {
                            matches!(
                                b.id,
                                60 | 111
                                    | 310..=324
                                    | 330..=335
                                    | 340..=341
                                    | 450
                                    | 460..=461
                                    | 470..=472
                                    | 480
                                    | 510..=512
                                    | 540..=542
                                    | 630
                                    | 633..=634
                                    | 690..=691
                                    | 720..=721
                                    | 723
                                    | 750
                                    | 770
                                    | 830..=831
                                    | 840..=841
                                    | 870..=874
                                    | 880
                                    | 920..=923
                                    | 1030..=1031
                                    | 1060..=1061
                                    | 1120..=1129
                            )
                        },
                        |props| {
                            props.tags.iter().any(|tag| {
                                matches!(tag.as_str(), "BROKEN_BY_FLUIDS" | "PLACE_OVERWRITES")
                            })
                        },
                    ),
                replace: b.is_replaceable,
                absorption: b.light_block,
                emission: b.light_emission.min(15),
                hardness: b.hardness,
                friction: b.friction,
                bounds: b.bounds,
                fence_connections: material.map(|p| {
                    p.tags.iter().fold(0, |mask, tag| {
                        mask | match tag.as_str() {
                            "FENCES_CONNECT" => WOOD_FENCE_CONNECTION,
                            "CHAINLINK_FENCES_CONNECT" => METAL_FENCE_CONNECTION,
                            _ => 0,
                        }
                    })
                }),
                catches_fire: material.map(|p| p.flammability > 0),
                lit_interior_surface: material.and_then(|p| p.lit_interior_surface),
            };
        }
        // The prepared registry reports selection eligibility. Both portals
        // return null collision boxes, while circuit plates support a body
        // despite their decoration material.
        for id in [830, 831] {
            entries[id].collidable = false;
            entries[id].solid = false;
            entries[id].normal_cube = false;
        }
        for id in [510, 511, 512] {
            entries[id].collidable = true;
        }
        let mut palette: Vec<_> = CORE
            .iter()
            .map(|v| v.0)
            .chain(reg.blocks.iter().map(|b| b.id))
            .filter(|&id| id != 0)
            .collect();
        palette.sort_unstable();
        palette.dedup();
        Self {
            entries: entries.into(),
            fuels: Arc::new(
                reg.items
                    .iter()
                    .filter_map(|item| {
                        let ticks = crate::inventory::fuel_ticks(reg, item.id);
                        (ticks > 0).then_some((item.id, ticks))
                    })
                    .collect(),
            ),
            item_limits: Arc::new(reg.items.iter().map(|i| (i.id, i.max_stack_size)).collect()),
            palette,
        }
    }
    pub(crate) fn load_trommel(&self, tile: &mut bta_core::nbt::NbtTag) {
        use bta_core::nbt::NbtTag as Tag;
        if !matches!(tile.get_string("id"), Some("minecraft:trommel" | "Trommel")) {
            return;
        }
        crate::containers::strip_tile_state(tile);
        let slots = crate::containers::decode_slots::<5>(tile);
        let ticks = slots[4].map_or(0, |s| match s.bucket_contents() {
            Some((crate::bucket::BucketContent::Lava, _)) => 12800,
            _ => self.fuels.get(&s.id).copied().unwrap_or(0),
        });
        if let Tag::Compound(fields) = tile {
            fields.insert("MaxBurnTime".into(), Tag::Short(ticks as i16));
        }
    }
    pub(crate) fn basket_unit_cost(&self, id: u16) -> u16 {
        let limit = self
            .item_limits
            .get(&id)
            .copied()
            .unwrap_or_else(|| crate::inventory::default_maximum(id));
        64 / limit.clamp(1, 64)
    }
    fn props(&self, id: u16) -> &Properties {
        self.entries.get(id as usize).unwrap_or(&CUBE)
    }
    pub(crate) fn lighting_matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.entries, &other.entries)
            || (0..self.entries.len().max(other.entries.len())).all(|id| {
                let a = self.props(id as u16);
                let b = other.props(id as u16);
                (a.absorption, a.emission) == (b.absorption, b.emission)
            })
    }
    pub fn is_solid(&self, id: u16) -> bool {
        self.props(id).solid
    }
    pub(crate) fn material_is_solid(&self, id: u16) -> bool {
        self.props(id).material_solid
    }

    pub(crate) fn catches_fire(&self, id: u16) -> bool {
        self.props(id).catches_fire.unwrap_or({
            matches!(id, 50..=51 | 80..=81 | 100 | 110 | 140 | 154 | 160 | 240..=243 | 280..=287 | 290..=300 | 580)
        })
    }
    pub(crate) fn material_blocks_motion(&self, id: u16) -> bool {
        self.props(id).material_blocks_motion
    }
    pub(crate) fn is_normal_cube(&self, id: u16, meta: u8) -> bool {
        if is_slab(id) {
            meta & 3 == 1
        } else {
            self.props(id).normal_cube
        }
    }
    pub fn is_opaque(&self, id: u16) -> bool {
        self.props(id).opaque
    }
    #[inline]
    pub(crate) fn fluid_blocks(&self, id: u16) -> bool {
        self.props(id).fluid_blocks
    }
    pub(crate) fn is_lit_interior_surface(&self, id: u16) -> bool {
        // Pinned block flags for callers with an older or built-in registry.
        self.props(id).lit_interior_surface.unwrap_or({
            matches!(
                id,
                140..=177 | 210 | 270..=273 | 324 | 610 | 691 | 700 | 720..=723
                    | 808..=809 | 998..=1009 | 1038..=1039 | 1048..=1055 | 1060..=1063
                    | 1087..=1088 | 1090..=1091
            )
        })
    }
    pub fn is_collidable(&self, id: u16) -> bool {
        self.props(id).collidable
    }
    pub(crate) fn fence_connects_to(&self, id: u16, metal: bool) -> bool {
        if let Some(connections) = self.props(id).fence_connections {
            let mask = if metal {
                METAL_FENCE_CONNECTION
            } else {
                WOOD_FENCE_CONNECTION
            };
            return connections & mask != 0;
        }
        // Bare worlds without a prepared registry still use the pinned block IDs and tags.
        if metal {
            matches!(
                id,
                1..=7 | 10..=18 | 20..=21 | 30 | 40..=46 | 120..=137 | 180 | 240..=243
                    | 260..=261 | 430..=440 | 500..=501 | 560..=561 | 600..=601 | 800 | 802..=803
                    | 811 | 824 | 860..=867 | 890 | 892 | 1032..=1034 | 1040..=1041 | 1070 | 1086 | 1089
            )
        } else {
            matches!(id, 50..=51 | 80..=81 | 90..=91 | 100 | 280..=287 | 650 | 682..=683 | 771..=772 | 891 | 910 | 1072)
        }
    }
    pub fn is_liquid(&self, id: u16) -> bool {
        self.props(id).liquid
    }
    pub(crate) fn is_replaceable(&self, id: u16) -> bool {
        self.props(id).replace
    }
    pub(crate) fn light_block(&self, id: u16) -> u8 {
        self.props(id).absorption
    }
    pub fn light_emission(&self, id: u16) -> u8 {
        self.props(id).emission
    }
    pub fn hardness(&self, id: u16) -> f32 {
        self.props(id).hardness
    }
    pub(crate) fn friction(&self, id: u16) -> f32 {
        self.props(id).friction
    }
    pub fn bounds(&self, id: u16) -> [f32; 6] {
        self.props(id).bounds
    }
}

// Registered numeric IDs and mining tags from Blocks in BTA 8.0.1.
pub(crate) fn is_slab(id: u16) -> bool {
    matches!(id,140..=159 | 805..=807 | 998..=1009 | 1035..=1037 | 1071 | 1087 | 1090)
}
/// The two statue ranges start on different parities.
pub(crate) fn statue_bottom(id: u16) -> Option<bool> {
    match id {
        1010..=1021 => Some(id.is_multiple_of(2)),
        1075..=1082 => Some(!id.is_multiple_of(2)),
        _ => None,
    }
}

pub(crate) fn is_stairs(id: u16) -> bool {
    matches!(id,160..=177 | 808..=809 | 1038..=1039 | 1048..=1055 | 1088 | 1091)
}
pub(crate) fn is_button(id: u16) -> bool {
    matches!(id,470..=472 | 1120..=1129)
}
pub(crate) fn effective_tool(id: u16) -> Option<crate::inventory::ToolKind> {
    use crate::inventory::ToolKind::*;
    match id {
        1..=7
        | 10..=18
        | 20..=21
        | 30
        | 40..=46
        | 120..=137
        | 141..=153
        | 155..=159
        | 161..=170
        | 172..=177
        | 180
        | 190..=192
        | 226
        | 232..=233
        | 240..=243
        | 261
        | 350..=354
        | 360..=364
        | 370..=374
        | 380..=384
        | 390..=394
        | 400..=404
        | 410..=414
        | 420..=422
        | 430..=440
        | 470
        | 480
        | 490
        | 492
        | 500..=501
        | 510..=512
        | 520..=522
        | 524..=525
        | 540..=542
        | 550
        | 560..=561
        | 571..=572
        | 574
        | 592..=593
        | 596..=601
        | 631..=632
        | 640..=641
        | 660..=663
        | 670..=671
        | 722
        | 730..=731
        | 800..=809
        | 811
        | 820..=827
        | 850..=853
        | 860..=867
        | 870..=874
        | 890
        | 892
        | 920..=923
        | 998..=1021
        | 1025
        | 1030
        | 1032..=1041
        | 1048..=1055
        | 1060..=1061
        | 1065
        | 1070..=1071
        | 1075..=1082
        | 1086..=1092
        | 1100..=1105
        | 1110..=1129 => Some(Pickaxe),
        200..=202
        | 210
        | 220..=222
        | 225
        | 250..=251
        | 700
        | 720
        | 723
        | 740..=741
        | 760
        | 810
        | 1031
        | 1085
        | 1098 => Some(Shovel),
        50..=51
        | 70
        | 80..=81
        | 90..=91
        | 100
        | 140
        | 154
        | 160
        | 171
        | 280..=287
        | 290..=300
        | 471..=472
        | 491
        | 493
        | 530
        | 570
        | 573
        | 590..=591
        | 594..=595
        | 610..=611
        | 650
        | 680..=683
        | 710..=714
        | 721
        | 771..=772
        | 780
        | 790..=793
        | 891
        | 910
        | 1072 => Some(Axe),
        _ => None,
    }
}
