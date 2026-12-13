//! BTA terrain, persistence, and tick-based gameplay, independent of a graphics backend.
//!
//! Use [WorldGenerator::generate] for the Java base-generation stage and
//! [WorldGenerator::decorate] for population. [World::ensure_chunk] reads an existing
//! chunk or generates and populates a missing one. Block queries on unloaded chunks
//! return air. [Sim::step] loads the player neighborhood and advances one 50 ms tick.
//! Call [Sim::save_dirty_chunks] to checkpoint the player, entities, and terrain.
//! Consumers can move a [SectionNeighborhood] to a worker thread and compare its
//! revision to a fresh snapshot before publishing a mesh.

pub mod art;
pub mod atmosphere;
pub(crate) mod block_props;
pub(crate) mod bucket;
pub mod containers;
pub mod entities;
pub mod explosion;
pub mod ids;
pub(crate) mod input;
pub mod inventory;
mod item_data;
mod legacy_items;
pub mod lighting;
pub mod machines;
mod math;
pub(crate) mod pathfinding;
pub mod physics;
pub(crate) mod player;
pub mod portal;
pub mod redstone;
mod save_state;
pub mod seasons;
pub mod sim;
pub(crate) mod storage;
pub mod world;
pub mod worldgen;

pub use atmosphere::AtmosphereState;
pub use block_props::BlockTable;
pub use bta_core::{
    chunk::{ChunkData, ChunkSection},
    pos::{Aabb, BlockPos, ChunkPos, Direction, SectionPos},
};
pub use input::{AttackClick, InputCommand, InputFrame};
pub use inventory::{Inventory, ItemStack};
pub use item_data::ItemData;
pub use player::{Gamemode, HeldObject, Player};
pub use seasons::SeasonState;
pub use sim::{FillMode, PlacementMode, Sim, SimEvent};
pub use storage::{CreationSettings, WorldStorage};
pub use world::{SectionNeighborhood, World};
pub use worldgen::{WorldGenerator, WorldType};

#[cfg(test)]
mod tests;

pub mod weather;
pub use weather::{Weather, WeatherManager, WeatherSnapshot};
