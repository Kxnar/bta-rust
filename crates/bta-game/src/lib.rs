//! `bta-rust` game shell: CLI, parity probes, scripted scenarios, config, launcher.
//!
//! Rendering: [`app`] dispatches to the windowed client ([`live`], [`gui`]) or the
//! headless Vulkan runner ([`headless`]); [`streaming`] loads chunks off-thread.

pub mod app;
pub mod bench;
pub mod cli;
pub mod config;
pub mod desktop;
pub mod gui;
pub mod headless;
pub mod launcher;
pub mod live;
pub mod probe;
pub mod scenario;
pub mod streaming;
