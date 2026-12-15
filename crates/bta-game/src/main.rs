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
#[cfg(target_os = "linux")]
mod desktop;
mod gui;
mod headless;
mod launcher;
mod live;
mod logging;
mod packs;
mod present;
mod probe;
mod scenario;
mod streaming;

use clap::Parser;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = cli::Cli::parse();
    let logs = logging::init(cli.windowed());
    match cli::run(cli) {
        Ok(code) => {
            if logs.is_some() {
                tracing::info!(?code, "client stopped");
            }
            code
        }
        Err(e) => {
            if logs.is_some() {
                tracing::error!(target: logging::STDERR, "client failed: {e:#}");
            }
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
