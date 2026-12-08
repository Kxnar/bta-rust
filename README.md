# bta-rust

An unofficial Rust client for Better than Adventure! 8.0.1, a Minecraft Beta
1.7.3 mod. The goal is to match the Java client. The current build is for
Linux singleplayer and is ready for playtesting. Expect bugs and use a new
world or a copy of a save you want to try.

## Build and play

You’ll need Rust 1.90 or newer, a Vulkan driver, `pkg-config`, ALSA
development headers (`libasound2-dev` on Debian/Ubuntu, `alsa-lib` on Arch),
and a JDK 17 or newer. Install and run BTA 8.0.1 in Prism Launcher first so
the client files and sounds are available locally.
[Official BTA installation guide](https://www.betterthanadventure.net/installation-guide/)

```sh
git clone https://github.com/Kxnar/bta-rust.git
cd bta-rust
cargo build --release --locked -p bta-game --bin bta-rust
./target/release/bta-rust prepare
./target/release/bta-rust launcher
```

`prepare` looks for your Prism installation and builds a local asset cache.
If discovery fails, run `./target/release/bta-rust prepare --source PATH`
with the 8.0.1 client JAR, a compatible `.mmc.zip`, or a Prism instance
directory. The repository contains the Rust client and tooling. Game assets
come from your local BTA copy.

Open **Singleplayer → Create New World** to start fresh. **Import Prism
World** copies a selected Prism save into the Rust client’s save directory.

## Playtest and report bugs

Play the way you normally play BTA. For a shorter test, create a survival
world, craft a few items, then quit and reopen the world. Importing and
reopening a copy of an existing world is also useful.

If something crashes, looks wrong, or behaves differently from Java 8.0.1,
[open a bug report](https://github.com/Kxnar/bta-rust/issues/new?template=bug_report.yml).
Include the commit from `git rev-parse --short HEAD`, steps to reproduce,
what you expected, and what happened. A screenshot, seed and coordinates,
or terminal output can help reproduce the issue.

## Development

See [Contributing](CONTRIBUTING.md) for checks and debugging commands,
[Architecture](ARCHITECTURE.md) for the crate layout, and
[Parity with BTA 8.0.1](docs/parity.md) for comparisons and known differences.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

Minecraft is a trademark of Mojang Studios. Better than Adventure! is developed
by its own team. This project is not affiliated with either.
