use crate::ids::*;
use bta_core::registry::RegistryBundle;
use std::sync::Arc;
const CORE: &[(u16, f32)] = &[
    (STONE, 1.5),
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
    (GRASS, 0.6),
    (GRASS_SCORCHED, 0.6),
    (DIRT, 0.5),
    (DIRT_SCORCHED, 0.5),
    (MUD, 0.6),
    (MUD_BAKED, 1.5),
    (SAND, 0.5),
    (GRAVEL, 0.6),
    (BEDROCK, -1.0),
    (FLUID_WATER_FLOWING, 100.0),
    (FLUID_WATER_STILL, 100.0),
    (FLUID_LAVA_FLOWING, 0.0),
    (FLUID_LAVA_STILL, 100.0),
    (LOG_OAK, 2.0),
    (LOG_PINE, 2.0),
    (LOG_BIRCH, 2.0),
    (LEAVES_OAK, 0.2),
    (LEAVES_PINE, 0.2),
    (LEAVES_BIRCH, 0.2),
    (TALLGRASS, 0.0),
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
    (ORE_DIAMOND_STONE, 3.0),
    (ORE_DIAMOND_BASALT, 3.0),
    (ORE_DIAMOND_LIMESTONE, 3.0),
    (ORE_DIAMOND_GRANITE, 3.0),
    (ORE_DIAMOND_PERMAFROST, 3.0),
    (LEVER_COBBLE_STONE, 0.5),
    (DOOR_PLANKS_OAK_BOTTOM, 3.0),
    (DOOR_PLANKS_OAK_TOP, 3.0),
    (WORKBENCH, 2.5),
    (FURNACE_STONE_IDLE, 3.5),
    (FURNACE_STONE_ACTIVE, 3.5),
    (CHEST_PLANKS_OAK, 2.5),
    (LAYER_SNOW, 0.1),
    (ICE, 0.5),
    (PERMAICE, 1.5),
    (BLOCK_SNOW, 0.2),
    (BLOCK_CLAY, 0.6),
];
#[derive(Debug, Clone, Copy)]
struct Properties {
    solid: bool,
    opaque: bool,
    collidable: bool,
    liquid: bool,
    replace: bool,
    absorption: u8,
    emission: u8,
    hardness: f32,
    friction: f32,
    bounds: [f32; 6],
}
const CUBE: Properties = Properties {
    solid: true,
    opaque: true,
    collidable: true,
    liquid: false,
    replace: false,
    absorption: 255,
    emission: 0,
    hardness: 1.0,
    friction: 0.6,
    bounds: [0., 0., 0., 1., 1., 1.],
};
#[derive(Clone, Debug)]
pub struct BlockTable {
    entries: Arc<[Properties]>,
    pub palette: Vec<u16>,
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
            opaque: false,
            collidable: false,
            replace: true,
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
                TORCH_COAL | TALLGRASS | FLOWER_RED | FLOWER_YELLOW | LEVER_COBBLE_STONE => {
                    *p = Properties {
                        hardness,
                        replace: matches!(id, TALLGRASS | FLOWER_RED | FLOWER_YELLOW),
                        ..air
                    };
                    if id == TORCH_COAL {
                        p.emission = 14;
                        p.bounds = [0.4, 0., 0.4, 0.6, 0.6, 0.6];
                    } else if id == TALLGRASS {
                        p.bounds = [0.1, 0., 0.1, 0.9, 0.8, 0.9];
                    } else if matches!(id, FLOWER_RED | FLOWER_YELLOW) {
                        p.bounds = [0.3, 0., 0.3, 0.7, 0.6, 0.7];
                    }
                }
                ICE | GLASS | LEAVES_BIRCH | LEAVES_PINE | LEAVES_OAK => {
                    p.opaque = false;
                    p.absorption = match id {
                        GLASS => 0,
                        ICE | PERMAICE => 3,
                        _ => 1,
                    };
                    if matches!(id, ICE | PERMAICE) {
                        p.friction = 0.98;
                    }
                }
                LAYER_SNOW | SLAB_COBBLE_STONE => {
                    p.opaque = false;
                    p.absorption = 0;
                    p.bounds[4] = if id == LAYER_SNOW { 0.125 } else { 0.5 };
                    p.replace = id == LAYER_SNOW;
                    p.absorption = u8::from(id == SLAB_COBBLE_STONE);
                }
                DOOR_PLANKS_OAK_BOTTOM | DOOR_PLANKS_OAK_TOP => {
                    p.opaque = false;
                    p.absorption = 0;
                    p.bounds[5] = 0.1875;
                }
                PERMAICE => p.friction = 0.98,
                FURNACE_STONE_ACTIVE => p.emission = 13,
                _ => {}
            }
        }
        for b in &reg.blocks {
            // BTA isCollidable includes selectable fluids and nonblocking decorations.
            let collidable = b.is_collidable
                && !b.is_liquid
                && !matches!(
                    b.id,
                    AIR | TORCH_COAL | LEVER_COBBLE_STONE | FLOWER_RED | FLOWER_YELLOW | TALLGRASS
                )
                && !matches!(
                    b.material.to_ascii_lowercase().as_str(),
                    "plant" | "plants" | "fire" | "decoration"
                );
            entries[b.id as usize] = Properties {
                solid: collidable && !b.is_replaceable,
                opaque: b.is_solid_render,
                collidable,
                liquid: b.is_liquid,
                replace: b.is_replaceable,
                absorption: b.light_block,
                emission: b.light_emission.min(15),
                hardness: b.hardness,
                friction: b.friction,
                bounds: b.bounds,
            };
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
            palette,
        }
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
    pub fn is_opaque(&self, id: u16) -> bool {
        self.props(id).opaque
    }
    pub fn is_collidable(&self, id: u16) -> bool {
        self.props(id).collidable
    }
    pub fn is_liquid(&self, id: u16) -> bool {
        self.props(id).liquid
    }
    pub fn is_replaceable(&self, id: u16) -> bool {
        self.props(id).replace
    }
    pub fn light_block(&self, id: u16) -> u8 {
        self.props(id).absorption
    }
    pub fn light_emission(&self, id: u16) -> u8 {
        self.props(id).emission
    }
    pub fn hardness(&self, id: u16) -> f32 {
        self.props(id).hardness
    }
    pub fn friction(&self, id: u16) -> f32 {
        self.props(id).friction
    }
    pub fn bounds(&self, id: u16) -> [f32; 6] {
        self.props(id).bounds
    }
}
