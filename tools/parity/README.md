# BTA 8.0.1 differential parity

Run with Python 3.11+ and a Java 17 JDK. The default JAR is the Prism Launcher
BTA 8.0.1 client under `~/.local/share/PrismLauncher/libraries`. Use `--jar`
or set `BTA_JAR` to point at another copy. The runner fingerprints the JAR and
Java source and caches the compiled classes under `target/oracle/`. It removes
both display environment variables before starting Java.

```sh
python3 tools/parity/run_parity.py --oracle-only
python3 tools/parity/run_parity.py --suite rng --probe-bin /path/to/bta-rust
python3 tools/parity/run_parity.py --suite save --region /path/to/r.0.2.mcr --save-chunk 11 68
python3 tools/gate.py --parity
```

To compare streamed worlds, build the release client and run the following command.

```sh
python3 tools/parity/compare_loaded_worlds.py --binary target/release/bta-rust --worlds 49 --report target/loaded-worlds.json
```

The client loads the chunks, records their arrival order, and dumps block IDs and metadata
from fully populated interiors. The pinned Java generator replays that order. The first
case covers the tundra tree at (42, 73, 769) in seed -3370000659557309914. Other cases
use deterministic random seeds and include negative coordinates. Use `--only 0` to rerun
the tree or `--world-type` to select a different generator. The default Java run preserves
its unseeded swamp-tree randomness. `--seed-swamp-trees` is a separate diagnostic that
deliberately controls that randomness.

The default suite is `all`. Individual suites are `rng`, `noise`,
`chunk-gen`, `lightmap`, and `save`. Java-only runs write complete results
to `target/oracle/smoke.json`, replacing it after a successful run. The default
save case reads chunk `(11, 68)` from the local Prism **New World** fixture.
The runner gives both executables a temporary snapshot of the input region.
The Java oracle also makes its own copy for direct calls because BTA's
`RegionFile` constructor opens the file in read/write mode.

Differential runs invoke `bta-rust probe` with the command and positional
arguments below. The default binary is `target/debug/bta-rust`. A probe must
return one JSON object on stdout. The comparator matches fields and array
positions exactly and reports the first mismatched field in each case.
A current Java-only result can serve as a reference for implementing a Rust
probe.

| Command after `probe` | Response |
| --- | --- |
| `rng <seed> <count>` | `seed` and `samples`. Each row consumes one call each to `nextInt()`, `nextInt(256)`, `nextLong()`, `nextDouble()`, and `nextFloat()`, in that order, from a single Java RNG. |
| `noise <seed>` | `seed` and coordinate-tagged `samples` with three Perlin octave stacks, a raw Simplex sample, and temperature, humidity and variety from the Overworld provider's Simplex fractals. |
| `chunk-gen <world_type> <seed> <cx> <cz>` | Base generation including BTA's heightmap calculation. Supports all 22 BTA 8.0.1 world types (`overworld.default`, `overworld.extended`, `flat`, `nether.default`, `nether.beta_173`, `overworld.retro`, `overworld.winter`, `overworld.hell`, `overworld.woods`, `overworld.floating`, `overworld.paradise`, `overworld.inland`, `overworld.amplified`, etc.). Reports heightmap in `x + 16*z` order, block counts, and a SHA-256 over little-endian u16 IDs in section order with index `x + 16*z + 256*local_y`. Absent sections are air. Columns use keys `"x,z"` and contain 256 IDs in ascending Y order. Biome keys are sampled at the surface. Climate arrays contain the first 16 values in BTA's `16*x + z` order. |
| `chunk-gen-real <world_type> <seed> <cx> <cz>` | Same schema as `chunk-gen`, backed by an in-memory `ChunkProvider` (`isChunkLoaded == false` for unloaded chunks) matching live BTA 8.0.1 runtime biome lookups instead of the seed-viewer `ChunkLoaderEmpty` placeholder. |
| `chunk-decorated <world_type> <seed> <cx> <cz>` | Generates a 4×4 neighbor grid and invokes real 4-corner Java `ChunkGenerator.decorate` for owners `(cx-1,cz-1)`, `(cx,cz-1)`, `(cx-1,cz)`, `(cx,cz)`. Reports `blocks_sha256`, `meta_sha256`, `height_map`, terrain & Nether counts, categorized `feature_counts`, exact `log_columns`, `sugarcane_columns`, and `tile_entity_count`. |
| `atmosphere <world_type> <seed> <time> <x> <y> <z>` | Queries live BTA 8.0.1 `WorldType`, `WorldTypeFX`, `WorldClient`, and `SeasonManager` for exact `celestial_angle`, `sky_darken`, `star_brightness`, `sky_color`, `fog_color`, `sunrise_color`, `cloud_height`, `biome`, `temperature`, `humidity`, `season`, `season_progress`, `default_weather`, and Y/ocean bounds. |
| `registry-summary` | Queries live BTA 8.0.1 JVM counts and sorted registry keys for blocks, items, biomes, world types, weathers, workbench/furnace/blast-furnace/trommel recipes, achievements, and entities. |
| `lightmap <sky_darken> <ambient> <gamma> <colorized>` | Parameters and `rgb[sky][block][channel]` with channels in RGB order. `gamma` is BTA's gamma adjustment after subtracting 0.5 from the brightness setting. Gray uses integer sky darkening, while colorized receives the supplied ambient brightness. |
| `chunk-read <mcr_path> <cx> <cz>` | Global chunk coordinates, NBT version (`-1` when absent), the first 16 heights, 16 block IDs in `blocks_0_0`, the saved biome ID-to-key registry, and the full non-air count. |

The gate runs the public tree check, Rust formatting, Clippy, and workspace
tests. Use `--fix` to apply formatting before checking it, and `--parity` to
build the checkout's probe with Cargo, run the full live suite, then run the
gameplay and visual replay. The strict gate requires the pinned JAR, Prism
fixtures, prepared assets, a JDK, Python with Pillow, and working GLFW/OpenGL
and Vulkan. Each stage has its own exit status.

### Gameplay and HUD replay

```sh
cargo build --locked -p bta-game --bin bta-rust
python3 tools/parity/run_replay.py
```

The runner expands `scenarios/flat_build_and_reopen.json` to single ticks. Java
creates a flat world in a temporary directory and closes it. Each engine starts
from the same saved bytes. The Java driver seeds its random-tick coordinates and
callback RNG explicitly on open and reopen. Java receives the slot key through its keyboard
input, movement through PlayerInput, and clicks through the client. Rust uses
the live digit mapping and the normal simulation and save/reopen paths.

Each tick and the reopen checkpoint record feet position, velocity, grounded
state, target block/face, selected slot/stack and the watched blocks' IDs,
metadata, settled sky light and settled block light. Discrete fields require equality. Motion
allows an absolute error of 0.000001 blocks (or blocks/tick). Java must exercise
the slot change, place/break/replace sequence, persistence and torch lighting.
The runner renders the same screenshot steps with the HUD enabled on both
engines and scores local crops at fixed resolution. Each invocation prints its
seed, reproduction command, and a unique directory under `target/replay-parity`
containing both transcripts, screenshots, crops, heatmaps, logs and verdict.
A missing oracle, invalid fixture, mismatched state or failed crop exits nonzero.

## BTA Debug Gallery

In Rust, choose **Create New World → World Settings → World Type → Debug Gallery**,
then return to **Create New World** to open a
fresh save from the prepared BTA 8.0.1 JAR. The terminal equivalent for creating
the save is `bta-rust launcher --create-debug-gallery`. Each run creates a
separate native save, adding a number if the default name is taken.

`BtaDebugWorld.java` uses a local BTA 8.0.1 client JAR to create two McRegion
saves with the `minecraft:debug` world type. Generate them from a scratch working
directory, since Java BTA writes its own logs to the working directory. Give the
generator an absolute path to a new output directory under the repo's ignored
`fixtures/local/` tree.

```sh
java -Djava.awt.headless=true -cp "$BTA_JAR" /path/to/repo/crates/bta-prepare/java/BtaDebugWorld.java /path/to/repo/fixtures/local/bta-debug-8.0.1
python3 tools/gate.py --debug-only --debug-fixture fixtures/local/bta-debug-8.0.1
bta-rust play --world "fixtures/local/bta-debug-8.0.1/BTA Debug Gallery"
```

On PowerShell, quote `'-Djava.awt.headless=true'` and use `$env:BTA_JAR`.
For Java BTA, copy the generated `BTA Debug Gallery` folder into a BTA 8.0.1
instance's `minecraft/saves/` directory. The player starts at `(-64, 64, 2)`.
The open mob rows start at Z 14 and the block rows at Z 56. The TSV files
list exhibit coordinates.

The gallery has samples for every non-air block ID and its creative inventory
metadata variants, with all concrete mobs placed on an open grid. Sheep fleece
and butterfly colours each get their own exhibits. Java uses BTA's saved
`noAI` flag. Rust keeps world simulation paused in Debug while accepting
player movement and interactions. The legacy Human mob is present in the Java
save and Rust preserves its NBT. It has no native actor.

The `BTA Raw Metadata` save is for save-codec checks. It holds the full byte
range for every non-air block, including redstone wire. A sample's Y coordinate
is its metadata value. These combinations include invalid and unused values.
States that need neighbours or extra tile data require a separate scene for
visual or behavioural parity.

Pass `--debug-fixture` to include the save verifier and the gallery replay in
the full gate. The verifier checks the pinned BTA 8.0.1 exhibit counts,
coordinates, metadata and mob records. The replay edits a temporary copy,
reopens it, and checks that the edit and neighboring metadata survived. These
checks run without a GPU or a prepared asset cache.

The gallery camera list covers red and white sheep, a chicken, a skeleton, a
spider, the exhibit floor, a fern, sugarcane and wet sponge. The visual runner
captures the same poses in Java and Rust. It needs a prepared asset cache and
Pillow.

```sh
python3 tools/parity/run_visual_parity.py --shots-file tools/parity/debug_gallery_shots.json --saves-dir fixtures/local/bta-debug-8.0.1 --render-distance 3
```

On Windows pass `--rust-bin target/debug/bta-rust.exe` and use `--instance`
when the local Prism instance has a different folder name. For each shot, inspect the subject in the side-by-side PNG as well as the
full-frame score. The gallery floor and sky occupy much of most frames.

## Visual Parity (Java OpenGL vs. Rust Vulkan)

`tools/parity/run_visual_parity.py` runs real BTA 8.0.1 OpenGL in a hidden GLFW
window (`BtaVisualOracle.java`, `GLFW_VISIBLE=false`, no focus stealing) side by
side with `bta-rust play --headless` on the exact same saves, seeds, resolution,
render distance, and camera poses:

```sh
python3 tools/parity/run_visual_parity.py                     # full Java + Rust + diff
python3 tools/parity/run_visual_parity.py --rust-only         # fast iteration reusing cached Java PNGs
python3 tools/parity/run_visual_parity.py --only flat_daylight overworld_12345_day
python3 tools/parity/run_visual_parity.py --min-ssim 0.85     # optional CI/regression gate
```

Outputs are written under `target/visual-parity/` (gitignored):
- `java/<shot>.png`, `rust/<shot>.png`, `diff/<shot>_diff.png` (4× amplified error heatmap)
- `compare/<shot>_side_by_side.png` (3-panel Java | Rust | 4× Diff strip)
- `report.json` (SSIM, PSNR, MAE, `>16px` %, and Rust−Java RGB bias) and `report.html`
