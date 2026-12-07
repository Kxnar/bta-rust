pub mod chunk;
pub mod level;
pub mod nbt;
pub mod noise;
pub mod pos;
pub mod region;
pub mod registry;
pub mod rng;

pub const BTA_TARGET_VERSION: &str = "8.0.1";
pub(crate) const BTA_SAVE_VERSION: i32 = 19135;

#[cfg(test)]
mod tests;
