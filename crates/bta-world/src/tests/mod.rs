mod audio_pack;
mod entities;
mod feedback;
mod imports;
mod interaction;
mod inventory;
mod machines;
mod mob_interaction;
mod player;
mod portals;
mod redstone;
mod simulation;
mod terrain;

use super::*;
use crate::{
    containers::Container,
    entities::EntityKind,
    ids::*,
    inventory::{Furnace, craft_grid},
};
use bta_core::registry::*;
use glam::DVec3;
use std::sync::Arc;
fn p(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos { x, y, z }
}
/// A flat world of one chunk, where entities do not tick.
fn flat() -> World {
    let mut w = World::new(12345, WorldType::Flat);
    w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
    w
}
/// Chunk (0, 0) and the two rings around it, which its entities need to tick.
fn flat_area() -> World {
    let mut w = flat();
    load_rings(&mut w);
    w
}
pub(crate) fn load_rings(w: &mut World) {
    for x in -2..=2 {
        for z in -2..=2 {
            w.ensure_chunk(ChunkPos { x, z }).unwrap();
        }
    }
}
fn item(id: u16, name: &str) -> ItemDef {
    ItemDef {
        id,
        namespace_id: name.into(),
        translation_key: String::new(),
        max_stack_size: 64,
        max_damage: 0,
        has_subtypes: false,
        is_block_item: true,
        block_id: Some(id),
        icon_texture: None,
    }
}
fn spec(id: &str, count: u16) -> ItemStackSpec {
    ItemStackSpec {
        id: id.into(),
        meta: 0,
        amount: count,
    }
}
fn exact(id: &str) -> RecipeIngredient {
    RecipeIngredient {
        stack: Some(spec(id, 1)),
        group: None,
    }
}
fn registry() -> RegistryBundle {
    let mut r = RegistryBundle {
        items: vec![
            item(LOG_OAK, "log"),
            item(PLANKS_OAK, "plank"),
            item(WORKBENCH, "bench"),
            item(1, "minecraft:item/coal"),
        ],
        ..Default::default()
    };
    r.item_groups
        .insert("wood".into(), vec![spec("log", 1), spec("plank", 1)]);
    let group = RecipeIngredient {
        stack: None,
        group: Some("wood".into()),
    };
    let shaped = RecipeDef {
        name: "bench".into(),
        recipe_type: "minecraft:crafting/shaped".into(),
        pattern: vec!["LP".into(), " P".into()],
        symbols: [("L".into(), exact("log")), ("P".into(), exact("plank"))].into(),
        inputs: vec![],
        output: Some(spec("bench", 1)),
        weighted_outputs: vec![],
    };
    let shapeless = RecipeDef {
        name: "bundle".into(),
        recipe_type: "minecraft:crafting/shapeless".into(),
        pattern: vec![],
        symbols: Default::default(),
        inputs: vec![group, exact("log")],
        output: Some(spec("plank", 4)),
        weighted_outputs: vec![],
    };
    let furnace = RecipeDef {
        name: "smelt".into(),
        recipe_type: "minecraft:smelting".into(),
        inputs: vec![exact("log")],
        output: Some(spec("plank", 1)),
        ..shapeless.clone()
    };
    r.recipes = vec![shaped, shapeless, furnace];
    r
}
