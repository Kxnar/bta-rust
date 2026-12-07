//! `bta-rust` game shell: CLI, parity probes, scripted scenarios, config, launcher.
//!
//! Rendering lives behind [`app`]; everything else runs headless today.

pub mod app;
pub mod bench;
pub mod cli;
pub mod config;
pub mod desktop;
pub mod launcher;
pub mod probe;
pub mod scenario;
