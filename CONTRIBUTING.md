# Contributing

For setup and bug reports, start with the [README](README.md). Use this guide
when working on a fix or comparing the Rust and Java clients.

## Before you change behavior

- Use the pinned BTA 8.0.1 Java client as the reference for gameplay and
  presentation. Run the relevant [parity checks](docs/parity.md) and describe
  any differences you find.
- Keep BTA and Mojang assets, JARs, saves and decompiled code out of commits.
  `bta-rust prepare` extracts assets locally.
- Use disposable copies of saves when testing load, save or import.

## Development build

Build with the dependencies listed in the README. Install Python 3.11 or newer
and Pillow to run parity checks.

```sh
cargo build --locked -p bta-game --bin bta-rust
target/debug/bta-rust prepare
target/debug/bta-rust launcher
```

## Checks

Before opening a pull request, run:

```sh
python3 tools/gate.py
```

It runs the public tree check, `cargo fmt --check`,
`cargo clippy --workspace --all-targets` and `cargo test --workspace`. CI also
checks the minimum supported Rust version. Some tests skip when prepared
assets, a GPU, the BTA JAR or Prism saves are unavailable.

If your change touches world generation, simulation, rendering or UI, also run
the local parity gate:

```sh
python3 tools/gate.py --parity
```

This builds the probe, runs the full Java/Rust differential suite and the
gameplay replay. For rendering or UI work, compare screenshots too:

```sh
cargo build --release -p bta-game
python3 tools/parity/run_visual_parity.py --extended --full-ui --rust-bin target/release/bta-rust
```

Open `target/visual-parity/report.html` and include the before/after scores for
the shots you affected in the pull request. A drop in a score needs an
explanation.

## Debugging from the command line

Run these from the checkout after building and preparing assets.

```sh
target/debug/bta-rust launcher --status
target/debug/bta-rust play --headless --seed 12345 --world-type overworld --screenshot shot.png
target/debug/bta-rust play --headless --scenario scenarios/visual_overworld_play.json --screenshot-dir out/
target/debug/bta-rust bench --sim-only --seed 12345 --render-distance 8 --frames 600
```

For crash or startup reports, capture the terminal output with
`RUST_BACKTRACE=1 target/debug/bta-rust launcher 2>&1 | tee bta-rust.log`.
Check the log for private details before attaching it.

## Where things live

[ARCHITECTURE.md](ARCHITECTURE.md) describes the crates and how a frame flows
through them. The notes below point at the places you usually need to change.

### Blocks

Block definitions (names, hardness, light, models, textures) come from the
registry that `bta-prepare` exports from the JAR (`java/BtaExporter.java`,
`exporter.rs`), so most blocks need no Rust code. Behavior lives in
`bta-world`:

- `ids.rs` holds the numeric IDs used by code.
- `block_props.rs` builds the `BlockTable` from the registry and adds the
  properties the simulation needs.
- Placement and right-click handling are in `sim/interaction.rs` (`use_block`,
  `use_held_item`); random ticks, farming and other mechanics are under `sim/`.
- Meshing for non-cube shapes is in `bta-render/src/mesher/`.

### Items

Items are also registry-driven. Use behavior goes in `bta-world/src/sim/interaction.rs`
(`use_held_item`) or a focused module next to it (`bucket.rs`, `inventory.rs`).
Inventory icons are drawn by `bta-game/src/gui/widgets.rs` (`draw_item_icon`).

### Tile entities

1. Add the state to `Container` in `bta-world/src/containers.rs` with its NBT
   load and save.
2. Tick it in `bta-world/src/sim/tiles.rs`.
3. If it has a model, add a `TileEntityKind` in `bta-render/src/effects.rs` and
   produce it from `bta-game/src/present/tile_entities.rs`.
4. If it has a GUI, see the GUI section below. Machine screens share code in
   `bta-game/src/gui/machines.rs`.

### Mobs

Species and AI are in `bta-world/src/entities/` (`extended/` holds
`MobSpecies` and behavior modules, `combat.rs` targeting and combat). Spawning rules are in
`bta-world/src/sim/spawning.rs`. `bta-game/src/present/entities.rs`
(`appearance`) maps an entity to the `.geo.json` model and texture that the
renderer draws.

### World types

Add a variant to `WorldType` in `bta-world/src/worldgen/world_type.rs` with its
registry key, then wire the terrain and decoration in `worldgen/` (see
`overworld.rs`, `flat.rs`, `nether.rs` and `decorator/`). Add a
`chunk-gen-real` case to the full suite in `tools/parity/run_parity.py` so the
new type is compared against Java.

### GUI screens

1. Add a variant to `Screen` in `bta-game/src/gui/mod.rs`.
2. Put the screen in its own `gui/<name>.rs` as a `GuiState` method that takes
   a `Ui` and a `GuiContext`, and keep its state in a struct owned by
   `GuiState`.
3. Dispatch it from `GuiState::draw`, and return an `Action` for anything the
   game loop must do (`bta-game/src/live/actions.rs` applies them).
4. If it should be captured headlessly, add it to `StartScreen` in `app.rs`
   (the `--screen` option) and add a shot to
   `tools/parity/run_visual_parity.py`.

Lay out widgets in Java's scaled GUI coordinates so `ScaledResolution` math
carries over unchanged.

### Render passes

Pipelines are declared in `bta-render/src/pipelines.rs` from a small
`PipelineSpec` (blend, cull, depth test, depth write, color writes). Passes are
recorded in `BtaRenderer::render_frame` (`renderer/mod.rs`), and shaders are in
`bta-render/src/shaders/`. Keep the existing order in mind: opaque geometry is
drawn before the sky so the sky can use early depth rejection, translucent
geometry follows, then the hand, the display correction pass and the UI.
Any new per-frame input belongs in `Frame` (`FrameCamera`, `FrameWorld` or
`FrameEffects`), not in renderer globals.

## Pull requests

- Keep each pull request to one topic. Refactors and behavior changes go in
  separate commits.
- Describe what changed in BTA terms and how you checked it: which parity
  suites you ran, and screenshots or scores for visual work.
- Mention anything you could not verify locally (no GPU, no JAR).

## License

By contributing you agree that your contributions are dual licensed under the
MIT and Apache 2.0 licenses, as described in the README.
