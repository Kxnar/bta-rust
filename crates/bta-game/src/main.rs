//! `bta-rust` game shell: CLI, parity probes, scripted scenarios, config, launcher.
//!
//! Rendering: [`app`] dispatches to the windowed client ([`live`], [`gui`]) or the
//! headless Vulkan runner ([`headless`]); [`streaming`] loads chunks off-thread.

mod actors;
mod app;
mod bench;
mod camera;
mod cli;
mod commands;
mod config;
mod desktop;
mod effects;
mod gui;
mod headless;
mod launcher;
mod live;
mod particles;
mod probe;
mod scenario;
mod streaming;
mod tiles;
mod zoom;

use clap::Parser;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Logs go to stderr: `probe` reserves stdout for a single JSON object.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();
    match cli::run(cli::Cli::parse()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
