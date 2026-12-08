# bta-rust

A native reimplementation of the Better than Adventure! 8.0.1 client (a
Minecraft Beta 1.7.3 mod) in Rust, rendering through Vulkan with wgpu. It reads
and writes the same saves as the Java client and is tested against it: world
generation, lighting, registries and a gameplay replay are compared with the
running JVM, and screenshots are compared with its OpenGL renderer.

Linux only for now. Singleplayer only; there is no networking.

## What works

- World generation for the BTA world types, Overworld and Nether, with seasons,
  weather and portal travel.
- Loading and saving BTA McRegion worlds, including importing worlds from a
  Prism Launcher instance without modifying them.
- Survival and creative play: mining, crafting, machines, redstone and pistons,
  farming, mobs and vehicles, combat, achievements and singleplayer commands.
- BTA's GUI: title screen and world list, world creation, pause, options,
  inventories and containers, the creative catalog, guidebook, photo mode,
  statistics, achievements and chat.
- Sound effects and music.
- Headless rendering to PNG, scripted scenarios and benchmarks.

Visual differences remain, mostly on generated Overworld terrain. See
[docs/parity.md](docs/parity.md) for the current numbers and known gaps.

## Game assets

This repository contains no Mojang or BTA assets, JARs or decompiled code, and
`tools/check_public_tree.py` keeps it that way. You need your own copy of the
BTA 8.0.1 client. `bta-rust prepare` reads textures, sounds, models and
language files from it, runs a small exporter against the JAR to dump the
block, item, biome and recipe registries, and writes the result to
`$XDG_CACHE_HOME/bta-rust/v8.0.1/`.

## Building

Requirements:

- Rust 1.90 or newer
- A Vulkan driver
- `pkg-config` and the ALSA development headers
- A JDK 17 or newer (used once by `prepare`)
- A BTA 8.0.1 client, e.g. a Prism Launcher instance

```sh
cargo build --release -p bta-game
./target/release/bta-rust prepare
./target/release/bta-rust launcher
```

`prepare` finds a Prism Launcher install by itself. Otherwise pass `--source`
with a client `.jar`, an exported `.mmc.zip` or an instance directory.

## Usage

`bta-rust launcher`, or `bta-rust play` without a world, opens the title screen.
The desktop entry from `install-desktop` runs `bta-rust launcher`.

```sh
# Generated world or existing save
bta-rust play --seed 12345 --world-type overworld --render-distance 12
bta-rust play --seed 12345 --world-type winter --weather snow
bta-rust play --world "My World"

# Worlds and assets from the command line
bta-rust launcher --status
bta-rust launcher --list-worlds
bta-rust launcher --import-prism "bta.v8.0.1.mmc/New World" --as "My World"

# Desktop entry and ~/.local/bin symlink
bta-rust install-desktop --dry-run
```

`bta-rust play --world-type` accepts short names (`flat`, `overworld`,
`winter`, `woods`, `paradise`, `nether`, ...) or full registry keys such as
`overworld.amplified`.

### Headless rendering and scenarios

```sh
# Render one frame offscreen and save it
bta-rust play --headless --seed 12345 --world-type overworld \
  --resolution 1280x720 --camera 104,82,-597,170,15 --time 6000 \
  --hud --screenshot shot.png

# Open a screen over the world: pause, inventory, creative, guidebook, ...
bta-rust play --headless --world "My World" --screen options_video --screenshot options.png

# Play a scripted scenario, check its assertions and save its checkpoints
bta-rust play --headless --scenario scenarios/visual_overworld_play.json \
  --screenshot-dir out/
```

Scenarios are JSON files listing ticks of input, commands, assertions and
screenshot checkpoints; see `scenarios/` for examples.

### Benchmarks

```sh
bta-rust bench --seed 12345 --render-distance 12 --frames 300
bta-rust bench --seed 12345 --render-distance 12 --frames 300 --flythrough
bta-rust bench --sim-only --seed 12345 --render-distance 8 --frames 600
```

Add `--output report.json` to save the results.

## Testing

```sh
python3 tools/gate.py           # format, clippy, tests, public tree check
python3 tools/gate.py --parity  # plus the Java comparison suites
python3 tools/gate.py --debug-only --debug-fixture fixtures/local/bta-debug-8.0.1
```

The parity gate needs the BTA JAR, a JDK, Prism save fixtures and a GPU, so it
runs locally rather than in CI. [docs/parity.md](docs/parity.md) explains each
suite and lists the latest results.

## Project layout

| Crate | Purpose |
| --- | --- |
| `bta-core` | NBT, McRegion, chunk and level formats, Java RNG and noise, registry schema |
| `bta-prepare` | Finds the BTA client, extracts assets and builds the asset cache |
| `bta-assets` | Loads the asset cache: texture arrays, models, fonts, GUI sprites, sounds |
| `bta-world` | Simulation, world generation, lighting, gameplay and saves |
| `bta-render` | wgpu renderer for terrain, entities, sky, weather, particles and UI |
| `bta-audio` | Sound effects and music |
| `bta-game` | The `bta-rust` binary: window, GUI, launcher, CLI, headless runner, probes |

[ARCHITECTURE.md](ARCHITECTURE.md) describes how they fit together.
[CONTRIBUTING.md](CONTRIBUTING.md) covers setup, checks and where to add new
content.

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
