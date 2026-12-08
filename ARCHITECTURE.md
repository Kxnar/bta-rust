# Architecture

This document describes how bta-rust is put together: the crates, how a tick
and a frame move through them, and which threads exist. For build and
contribution instructions see [CONTRIBUTING.md](CONTRIBUTING.md).

## Crates

Arrows point from a crate to the crates it depends on.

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

As a list:

| Crate | Depends on |
| --- | --- |
| `bta-core` | nothing internal |
| `bta-assets` | `bta-core` |
| `bta-prepare` | `bta-core`, `bta-assets` |
| `bta-audio` | `bta-core`, `bta-assets` |
| `bta-world` | `bta-core` |
| `bta-render` | `bta-core`, `bta-assets`, `bta-world` |
| `bta-game` | all of the above |

`bta-core` and `bta-world` have no GPU, window or audio dependencies, so world
generation, simulation and saves can be tested and benchmarked without a
display. `bta-world` does not know about assets either; it works from the
`RegistryBundle` schema in `bta-core`.

- **bta-core**: BTA's NBT dialect, McRegion files, chunk and level formats,
  `JavaRandom` and the Perlin/Simplex noise generators, and the registry schema
  (blocks, items, biomes, recipes, world types and so on).
- **bta-prepare**: finds a BTA 8.0.1 client (Prism instance, `.mmc.zip` or
  bare JAR), extracts textures, sounds, models and language files, runs
  `java/BtaExporter.java` against the JAR to dump the registries as JSON, and
  writes the binary cache.
- **bta-assets**: loads the prepared cache from
  `$XDG_CACHE_HOME/bta-rust/v8.0.1/` (cache format version 4, checked on load)
  and builds the block texture array, block models, entity `.geo.json` models,
  fonts, GUI sprites, colormaps and the sound index.
- **bta-world**: the authoritative simulation (`Sim`) at 20 ticks per second,
  world generation for every world type, sky and block light, weather and
  seasons, player physics, inventories and machines, redstone, entities and
  persistence (`WorldStorage`).
- **bta-render**: the renderer (`BtaRenderer`): section meshing, a GPU chunk
  arena, compute culling with multi-draw-indirect where supported, sky,
  clouds, weather, particles, entities, the first-person hand and the UI.
- **bta-audio**: sound effects and the music playlists through rodio.
- **bta-game**: the `bta-rust` binary: CLI, window and event loop, GUI,
  launcher, chunk streaming, headless rendering, scenarios, benchmarks and the
  parity probes.

## A tick

The simulation runs at a fixed 50 ms step. Input never reaches `bta-world` as
window events; it is translated into an `InputFrame` first:

```
winit events ──► live::input ──► InputFrame { movement, look, buttons,
                                             commands: Vec<InputCommand> }
                                       │
scenario JSON ──► scenario runner ─────┤
                                       ▼
                               Sim::step(InputFrame) ──► Vec<SimEvent>
                                       │
                         ClientEffects::tick (particles, sound cues,
                         screen effects) and audio
```

`InputCommand` covers discrete actions such as selecting a hotbar slot,
crafting, teleporting or toggling flight. Because live play and the scenario
runner build the same `InputFrame`, scripted runs exercise the same simulation
path as a player does, and `bta-rust probe replay` can sample a scenario
without a GPU.

The live loop accumulates real time and runs up to five ticks per frame. If it
falls further behind, the remainder is dropped rather than replayed.

## A frame

Rendering samples the simulation at a partial tick so motion is interpolated
between ticks:

```
Sim ──► app::sample_view ──────► FrameCamera (position, look, FOV, underwater)
  │                              + selection, held item
  ├──► app::SampledEffects ────► FrameEffects (sky overrides, weather, particles,
  │      ClientEffects,           tile entities, overlays, display settings)
  │      present::entities ────► entity render states and models
  ▼
FrameWorld (partial tick, season, atmosphere, hand animation, entities, &World)
  │
  ▼
Frame { camera, world, effects }  +  UiDrawList from GuiState::draw
  │
  ▼
BtaRenderer::render_frame
```

`Frame` is the whole per-frame contract between the game and the renderer.
The renderer keeps GPU resources and caches but no game state of its own;
anything a pass needs comes in through `Frame` or the `UiDrawList`. Inside the
renderer a `FrameCtx` bundles the frame with the target size, view distance and
assets for the individual passes.

Before rendering, `BtaRenderer::sync_world` takes the sections the simulation
marked dirty, queues them for meshing and uploads finished meshes into the
chunk arena.

Pass order within `render_frame`:

1. Opaque terrain and entities, with depth.
2. Sky, sunrise, celestial bodies, stars and clouds. Drawing these after opaque
   geometry lets the GPU reject most sky fragments by depth.
3. The selection outline and block-breaking cracks.
4. Water and other translucent terrain, then translucent entity parts.
5. Blended and additive overlays: rain and snow, particles, lightning.
6. The first-person hand and held item, with its own fixed 70 degree
   projection.
7. A display correction pass for BTA's gamma setting and the colorblind modes,
   skipped when it would be a no-op.
8. The UI.

Depth is reversed (1 at the near plane, 0 at the far plane) for precision at
long view distances. Terrain quads are packed into 16 bytes (`PackedQuad`);
shapes that do not fit, such as rotated or non-axis-aligned faces, go through a
separate `CustomVertex` path.

The renderer draws into either a window surface or an offscreen texture
(`RenderTarget`, internal to `bta-render`). Headless screenshots, scenario
checkpoints, benchmarks and the visual parity tool all use the offscreen path
with the same passes as the window.

## Threads

| Thread | Owner | Work |
| --- | --- | --- |
| Main | `bta-game` | winit event loop, simulation ticks, GUI, frame submission |
| Chunk streaming pool (rayon) | `bta-game::streaming` | Load, generate and decorate chunks near the player |
| Mesher pool (rayon) | `bta-render::mesher` | Mesh dirty sections from immutable neighborhood snapshots |
| `bta-save` | `bta-world::storage` | Write region files off the main thread |
| `bta-audio` | `bta-audio` | Decode and play sounds and music |
| Prepare (short-lived) | `bta-game::live::actions` | Run asset preparation started from the GUI |

Asset loading in `bta-assets` also uses scoped threads to read the registry,
models, textures and GUI assets in parallel at startup.

Worker results come back over channels and are applied on the main thread: the
streamer hands over finished `ChunkData` for `World::insert_chunk`, and mesh
jobs are tagged with the section revision so stale results are discarded. The
simulation itself is single-threaded.

## bta-game modules

| Module | Contents |
| --- | --- |
| `cli` | Command-line parsing and subcommand dispatch |
| `app` | Shared startup: options, opening worlds, renderer config, frame sampling |
| `live/` | The windowed client: `session` (world session and tick), `input`, `actions` (apply GUI actions), `frame` (per-frame update and render) |
| `gui/` | All screens and the HUD, drawn immediate-mode into a `UiDrawList`; `GuiState` owns per-screen state |
| `present/` | Turns simulation state into renderer input: camera, entity models, tile entities, particles and client effects |
| `streaming` | Background chunk loading around the player |
| `headless/` | Offscreen rendering for `play --headless` |
| `scenario` | JSON scenario runner with assertions and screenshot checkpoints |
| `bench` | GPU and simulation benchmarks |
| `launcher`, `config`, `desktop` | Launcher backend, persisted settings, desktop entry installation |
| `chat` | Singleplayer chat commands and completion |
| `probe` | JSON probes used by the parity tools |

## Parity tooling

`tools/parity/` drives the Java client as a reference. It compiles oracle
classes against the user's BTA JAR and compares their JSON output with
`bta-rust probe`, replays a scenario tick by tick in both engines, and renders
matching screenshots through Java's OpenGL renderer and bta-rust's offscreen
path. [docs/parity.md](docs/parity.md) lists the suites and the latest results.
