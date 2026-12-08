# Parity with BTA 8.0.1

bta-rust is checked against the real Java client, not against screenshots or
notes. The harnesses under `tools/parity/` compile small oracle classes
(`BtaOracle`, `BtaReplayOracle`, `BtaVisualOracle`) against your local
`bta-client-v8.0.1-client.jar` and compare their output with `bta-rust probe`,
`bta-rust play --headless` and the scenario runner. `tools/parity/README.md`
documents the probe protocol and the comparison rules.

None of these checks run in hosted CI because they need the proprietary JAR,
Prism save fixtures, a JDK and a GPU. Run them locally before sending changes
that touch world generation, simulation, rendering or UI.

The parity results below were recorded at commit `2eee016` on a Ryzen 7 5700U
laptop with integrated Radeon graphics, Mesa 26.3.1 and Linux 7.3.6. Rerun the
commands to get numbers for your own tree.

## Differential suite

```sh
cargo build --locked -p bta-game --bin bta-rust
python3 tools/parity/run_parity.py --suite full
```

41 of 41 comparisons pass. Each comparison runs the same query through the JVM
and through `bta-rust probe` and requires the JSON fields to match exactly.

| Probe | Cases | What is compared |
| --- | ---: | --- |
| `rng` | 3 | `java.util.Random` sequences |
| `noise` | 2 | Perlin and Simplex octave stacks, Overworld climate values |
| `chunk-gen` | 6 | Base terrain: heightmap, block counts, SHA-256 of block IDs |
| `chunk-gen-real` | 11 | Base terrain for 11 world types through the regular chunk provider |
| `chunk-decorated` | 7 | Terrain after four-corner decoration: block and metadata hashes, features |
| `lightmap` | 2 | Gray and colorized 16x16 lightmaps |
| `chunk-read` | 1 | A chunk read from a real Prism `.mcr` save |
| `atmosphere` | 8 | Celestial angle, sky, fog and sunrise colors, climate, season |
| `registry-summary` | 1 | Counts and sorted keys of blocks, items, biomes, world types, weathers, recipes, achievements and entities |

`cargo test -p bta-world --test parity` adds integration tests that call the
JVM directly for lightmaps, mining, machine recipes, foods, redstone and other
gameplay rules. They skip when the JAR is not found.

## Gameplay replay

```sh
cargo build --locked -p bta-game --bin bta-rust
python3 tools/parity/run_replay.py
```

`scenarios/flat_build_and_reopen.json` is expanded to single ticks and played by
both engines from the same saved world. The run passes 78 per-tick samples
(position, velocity, grounded state, target block, selected slot and the watched
blocks' IDs, metadata and light) plus a save/reopen checkpoint. Motion may
differ by at most 1e-6 blocks; every other field must be equal. The same run
renders HUD and torch-lighting screenshots on both engines and scores 7 local
crops. Results go to a fresh directory under `target/replay-parity/`.

## Visual comparison

```sh
cargo build --release -p bta-game
python3 tools/parity/run_visual_parity.py --extended --full-ui --rust-bin target/release/bta-rust
```

Java renders through OpenGL in a hidden GLFW window. Rust renders the same save,
seed, camera pose and time with `bta-rust play --headless`. Both capture at
1280x720 with render distance 8.

| | Java | Rust |
| --- | --- | --- |
| API | OpenGL 4.6 Compatibility | Vulkan (wgpu) |
| Driver | radeonsi (ACO), Mesa 26.3.1 | RADV, Mesa 26.3.1 |

`>16px` is the share of pixels where some channel differs by more than 16 out of
255. Bias is the mean Rust minus Java difference per RGB channel.

| Shot | SSIM | PSNR (dB) | MAE | >16px | Bias (R, G, B) |
| --- | ---: | ---: | ---: | ---: | --- |
| `flat_daylight` | 0.9968 | 42.66 | 0.40 | 0.23% | +0.3, +0.5, +0.3 |
| `flat_hud` | 0.9885 | 30.32 | 0.63 | 0.55% | +0.3, +0.2, +0.2 |
| `prism_newworld_day` | 0.9561 | 28.22 | 2.55 | 3.94% | -0.3, -0.7, -1.2 |
| `prism_newworld_sunset` | 0.9899 | 45.49 | 0.32 | 0.02% | -0.1, -0.1, -0.2 |
| `prism_newworld_land` | 0.9872 | 35.88 | 0.87 | 1.55% | -0.2, -0.1, -0.2 |
| `overworld_12345_day` | 0.7605 | 18.81 | 13.12 | 28.13% | +2.3, +4.4, +4.6 |
| `overworld_12345_outback` | 0.8879 | 20.16 | 7.90 | 15.11% | -2.0, -2.6, -3.3 |
| `overworld_12345_sunset` | 0.9660 | 39.45 | 1.04 | 1.18% | +0.3, +0.0, -0.0 |
| `overworld_12345_autumn` | 0.7998 | 19.66 | 10.43 | 23.14% | -2.9, -2.0, +0.5 |
| `flat_pause` | 0.9876 | 32.35 | 1.62 | 0.27% | -1.2, -1.8, -1.2 |
| `flat_inventory` | 0.9784 | 30.80 | 1.72 | 1.24% | -0.7, -1.2, -0.6 |
| `overworld_12345_rain` | 0.7364 | 24.47 | 9.02 | 34.78% | +0.9, +1.6, +2.2 |
| `overworld_12345_winter` | 0.8602 | 18.36 | 10.53 | 13.27% | -6.2, -6.9, -9.8 |
| `nether_12345_day` | 0.9846 | 34.35 | 0.43 | 1.17% | -0.3, -0.2, -0.1 |
| `fov_103_hand` | 0.9845 | 28.89 | 3.75 | 0.60% | +3.2, +4.0, +2.8 |
| `brightness_moody` | 0.9991 | 48.79 | 0.03 | 0.07% | +0.0, +0.0, +0.0 |
| `brightness_bright` | 0.9984 | 50.32 | 0.08 | 0.07% | +0.1, +0.1, +0.1 |
| `flat_creative` | 0.9858 | 32.56 | 1.32 | 0.90% | -0.5, -1.0, -0.6 |
| `options_general` | 0.9812 | 29.98 | 1.75 | 0.56% | -0.9, -1.3, -0.7 |
| `options_video` | 0.9832 | 29.69 | 1.75 | 0.51% | -0.7, -1.1, -0.5 |
| `options_controls` | 0.9876 | 35.66 | 1.45 | 0.29% | -0.9, -1.3, -0.7 |
| `guidebook_cover` | 0.9854 | 35.01 | 1.32 | 0.53% | -0.7, -1.2, -0.7 |
| `photo_mode_flat` | 0.9593 | 20.27 | 4.99 | 6.12% | -0.1, -0.0, -0.8 |
| `create_world` | 0.9883 | 32.39 | 0.65 | 0.55% | +0.2, +0.0, +0.5 |
| `stats_screen` | 0.9957 | 33.95 | 0.69 | 0.36% | +0.4, +0.6, +0.3 |

### Known gaps

The generated Overworld shots (`day`, `autumn`, `rain`, `winter`, `outback`)
score lowest. The base terrain matches (see `chunk-gen-real` above). Most of
the remaining difference is decoration, which is placed differently in the two
engines: Java decorates chunks in its live load order, while bta-rust populates
the four corner owners of each chunk independently and in parallel. Rain
curtains also start at a different UV phase. The winter shot is consistently
darker in Rust (bias around -7 per channel).

## Performance reference

These are not parity checks. They were measured on the same machine during the
same week, a few commits before `2eee016`.

```sh
cargo build --release -p bta-game
target/release/bta-rust bench --seed 12345 --render-distance 12 --frames 120
target/release/bta-rust bench --sim-only --seed 12345 --render-distance 8 --frames 600
```

| Measurement | Result |
| --- | --- |
| Warm startup (assets + renderer) | 156 ms (assets 15.4 ms) |
| World ready, RD 12 (625 chunks generated and meshed) | 854 ms |
| Frame time, RD 12, 1280x720, stationary | 1.24 ms median, 2.33 ms p99 (729 FPS mean) |
| Resident memory | 241 MiB |
| Simulation tick, RD 8, 600 ticks | 0.61 ms mean, 0.89 ms p99 |
| Parallel chunk loading, 16 threads | 1029 chunks/s |
