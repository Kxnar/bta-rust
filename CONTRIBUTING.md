# Contributing

Thanks for taking an interest. This file covers the setup, the checks a change
has to pass, and where to start when adding common kinds of content.

## Ground rules

- **No proprietary files.** Do not commit Mojang or BTA assets, JARs, saves,
  sounds, textures or decompiled source. Everything the game needs at runtime is
  extracted from the user's own copy by `bta-rust prepare`.
  `tools/check_public_tree.py` rejects the obvious file types, but it cannot
  catch pasted code, so this is on reviewers too.
- **Match the Java client.** The goal is BTA 8.0.1 behavior, not an
  interpretation of it. When the two disagree, the JVM is right. Back a
  behavior change with a parity check where one exists (see
  [docs/parity.md](docs/parity.md)).
- **No lint suppressions.** The workspace builds with `-D warnings` and has
  `unreachable_pub` enabled. Do not add `#[allow(...)]`; remove the dead code or
  narrow the visibility instead.

## Setup

You need:

- Linux. Other platforms may build but are not tested.
- Rust 1.90 or newer (the workspace `rust-version`).
- A Vulkan driver (Mesa RADV, ANV or NVIDIA). `--software` falls back to a CPU
  adapter for headless runs.
- `pkg-config` and the ALSA headers (`libasound2-dev` on Debian/Ubuntu,
  `alsa-lib` on Arch).
- A JDK 17 or newer and a Better than Adventure! 8.0.1 client, normally a Prism
  Launcher instance. `prepare` runs a small exporter against the JAR, and the
  parity tools use it as the reference.
- For the parity tools: Python 3.11+ with Pillow.

```sh
cargo build -p bta-game
target/debug/bta-rust prepare
target/debug/bta-rust launcher
```

`prepare` finds the client under `$XDG_DATA_HOME/PrismLauncher` on its own; pass
`--source` with a `.jar`, `.mmc.zip` or instance directory otherwise.

See the [command line guide](docs/cli.md) for world imports, headless runs,
scenarios and benchmarks.

Linking is the slowest part of an incremental build. If you have
[mold](https://github.com/rui314/mold) installed you can opt in without touching
the repository:

```sh
export RUSTFLAGS="-C link-arg=-fuse-ld=mold"
```

or put the equivalent `[target.x86_64-unknown-linux-gnu]` section in your own
`~/.cargo/config.toml`.

## Checks

Before opening a pull request, run:

```sh
python3 tools/gate.py
```

It runs the public tree check, `cargo fmt --check`,
`cargo clippy --workspace --all-targets` and `cargo test --workspace`. CI runs
the same steps with warnings denied, so treat any warning as a failure. Use
`--fix` to run `cargo fmt` first. Tests that need prepared assets, a GPU, the
BTA JAR or Prism saves print a "skipping" line and pass when those are absent,
so a green CI run does not cover them.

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

## Code style

- Format with `cargo fmt`. Keep functions short enough to read and modules
  focused on one thing; split a file before it turns into a grab bag.
- Use the narrowest visibility that works: private, then `pub(super)`, then
  `pub(crate)`. Library crates export only what other crates use.
- Write comments for what the code cannot say: the BTA rule being reproduced
  (name the Java class or method), a formula, a timing constant, a geometry
  convention or an invariant. Do not narrate the code or leave section banners.
- Prefer `let ... else` and `if let` over `unwrap` outside tests.
- Tests that need external fixtures must skip, not fail, when the fixture is
  missing.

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

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

Minecraft is a trademark of Mojang Studios. Better than Adventure! is developed
by its own team. This project is not affiliated with either.
