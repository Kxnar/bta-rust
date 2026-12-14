# Architecture

[`bta-game`](crates/bta-game/src) builds the `bta-rust` executable. It owns
the window, the active session and the main loop. The simulation lives in
[`bta-world`](crates/bta-world/src). Its only dependency within the workspace
is [`bta-core`](crates/bta-core/src), so world generation, saves and gameplay
tests can run without a window, GPU or audio device.

The [Windows launcher](launcher/README.md) has its own Cargo workspace under
`launcher/`. It installs and updates the game. The similarly named
[`bta-game/src/launcher.rs`](crates/bta-game/src/launcher.rs) handles world
selection, imports and asset preparation for the game menus and CLI.

## Crate dependencies

Each arrow points to a dependency.

```mermaid
graph TD
    game[bta-game] --> render[bta-render]
    game --> audio[bta-audio]
    game --> prepare[bta-prepare]
    game --> world[bta-world]
    game --> assets[bta-assets]
    game --> core[bta-core]
    render --> world
    render --> assets
    render --> core
    audio --> assets
    audio --> core
    prepare --> assets
    prepare --> core
    world --> core
    assets --> core
```

## Assets and registries

[`bta-prepare`](crates/bta-prepare/src/lib.rs) extracts textures, models,
language files and sound indexes from the BTA 8.0.1 client JAR. It links
downloaded sound files from the local installation when available.
[BtaExporter.java](crates/bta-prepare/java/BtaExporter.java) reads the
registries from the running JVM and exports them as JSON. Rust converts
that JSON to a binary cache.

On subsequent launches, [`bta-assets`](crates/bta-assets/src) loads the
prepared data. [`paths.rs`](crates/bta-assets/src/paths.rs) defines the cache
location, layout and format version. The registry types live in
[`bta-core`](crates/bta-core/src/registry.rs) so the simulation can use block
properties and recipes without depending on the asset loader.

## Main loop

During play, [`live/frame.rs`](crates/bta-game/src/live/frame.rs) advances
the simulation, processes completed chunks and submits a frame. Simulation
and rendering share the main thread but run at different rates.

### Simulation

`run_ticks` accumulates elapsed time and runs one tick per 50 ms. After five
ticks in a single frame it clears the accumulator, dropping any remaining
backlog. The fraction left between ticks drives camera interpolation.

[`live/session.rs`](crates/bta-game/src/live/session.rs) builds an `InputFrame`
from player movement, view angles, button state and queued `InputCommand`s.
[`Sim::step`](crates/bta-world/src/sim.rs) updates the world in place and
returns a list of `SimEvent`s. The session uses those events for client effects
and sound playback. [`bta-audio`](crates/bta-audio/src/lib.rs) handles sound
and music on the `bta-audio` thread.

The [scenario runner](crates/bta-game/src/scenario.rs) supplies scripted
input to the same `Sim::step`. A replay therefore covers the simulation but
bypasses [window input handling](crates/bta-game/src/live/input.rs).

### Chunk streaming and meshing

The [chunk streamer](crates/bta-game/src/streaming.rs) schedules nearby chunks
first. Its Rayon pool loads chunks from disk or generates base terrain.
Workers return `ChunkData` over a channel. The main thread limits how many
chunks it inserts per frame. For world types with streamed population,
[`World::insert_chunk`](crates/bta-world/src/world/residency.rs) triggers
decoration on the main thread once the chunk and all eight neighbours
are loaded. [Flat, Empty and Debug](crates/bta-world/src/worldgen/world_type.rs)
run decoration on the worker instead. Headless runs can call
`ChunkStreamer::flush` to wait for the requested chunks before rendering.

[`World`](crates/bta-world/src/world/mod.rs) marks affected sections dirty
and increments their revision numbers. `BtaRenderer::sync_world` queues
dirty sections for the [meshing pool](crates/bta-render/src/mesher/mod.rs)
and uploads completed meshes to the GPU. Each job reads a snapshot of the
section and its neighbours. [`scene.rs`](crates/bta-render/src/scene.rs)
checks the section revision before accepting a result, so an older mesh
can't overwrite a more recent block change.

### Rendering

[`present/`](crates/bta-game/src/present) translates simulation state into
camera, entity and effect data. [`BtaRenderer::render_frame`](crates/bta-render/src/renderer/mod.rs)
takes a `Frame` containing `FrameCamera`, `FrameWorld` and `FrameEffects`.
[`GuiState::draw`](crates/bta-game/src/gui/mod.rs) reads the simulation
without mutating it. It writes the HUD and menus to a separate `UiDrawList`
and returns `Action` values that [the client](crates/bta-game/src/live/actions.rs)
applies after rendering.

The renderer uses reversed depth (1 near, 0 far). Most terrain faces fit
in a 16-byte [`PackedQuad`](crates/bta-render/src/mesh.rs). Geometry that
can't be represented that way uses `CustomVertex`. On supported hardware
the renderer uses compute culling and indirect draws.

[`render_frame`](crates/bta-render/src/renderer/mod.rs) calls the
[draw routines](crates/bta-render/src/renderer/passes.rs) in this order.

1. Opaque terrain and entities write depth so the GPU can skip hidden sky pixels.
2. The sky, clouds and charged entity effects draw before the selection outline
   and block-breaking cracks.
3. Water and other translucent terrain draw before translucent entity parts,
   weather, particles and the first-person hand.
4. The optional world pass scales the scene and applies effects such as
   bloom, heat haze and colour grading.
5. The renderer draws the HUD and menus, then the 3D previews.
6. When enabled, [`final_color_fs`](crates/bta-render/src/shaders/display.wgsl)
   applies colourblind correction and gamma to the entire image, including the UI.

Windowed play and offscreen captures both use `render_frame`. The
[headless client](crates/bta-game/src/headless) renders to a texture for
screenshots and visual comparisons.

## Saves

[`bta-core`](crates/bta-core/src) implements BTA's NBT and McRegion formats.
[`WorldStorage`](crates/bta-world/src/storage.rs) manages the save directory,
session lock and asynchronous writes. The `bta-save` thread processes queued
chunk and metadata writes.

A chunk can unload and reload before its last write reaches disk. Reads
check the pending snapshot for that dimension and chunk first. When a
write completes, it only clears the snapshot if no newer save has replaced
it. Failed writes leave the snapshot available to readers.

## Java comparisons

[`tools/parity/`](tools/parity) compiles Java probes against the pinned
8.0.1 JAR. The tests compare their output with [`bta-rust probe`](crates/bta-game/src/probe.rs),
replay input tick by tick and compare Java OpenGL screenshots with Rust
offscreen renders. See [Parity](docs/parity.md) for the commands and
[Contributing](CONTRIBUTING.md) for setup.
