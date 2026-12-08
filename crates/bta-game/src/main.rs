//! `bta-rust`: the game binary. CLI, launcher, config, parity probes and scripted
//! scenarios around the windowed and headless clients.
//!
//! [`app`] dispatches to the windowed client ([`live`], drawing [`gui`]) or the
//! headless Vulkan runner ([`headless`]). [`present`] turns simulation state into
//! renderer frames, [`streaming`] loads chunks off-thread and [`chat`] runs `/`
//! commands.

mod app;
mod bench;
mod chat;
mod cli;
mod config;
mod desktop;
mod gui;
mod headless;
mod launcher;
mod live;
mod present;
mod probe;
mod scenario;
mod streaming;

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
