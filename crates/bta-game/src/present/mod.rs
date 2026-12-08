//! Client-side presentation: everything that turns simulation state into what the
//! renderer draws but never feeds back into `Sim`.
//!
//! [`effects`] keeps the per-session client state (particles, hurt flash, portal
//! overlay, player model animation), [`entities`] and [`tile_entities`] project world
//! entities and tile entities, and [`camera`]/[`zoom`] shape the view.

pub(crate) mod camera;
pub(crate) mod debug;
pub(crate) mod effects;
pub(crate) mod entities;
pub(crate) mod particles;
pub(crate) mod tile_entities;
pub(crate) mod zoom;
