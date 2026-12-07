# bta-rust

Native **Rust + Vulkan** rewrite of **Minecraft Beta 1.7.3 + Better than Adventure! (BTA) v8.0.1**, targeting Linux first (AMD RADV / Vulkan 1.4+, Wayland/Hyprland & X11).

Designed for **1:1 BTA 8.0.1 look, worldgen, saves, audio, UI, and gameplay parity** — verified continuously against the **actual running Java BTA 8.0.1 JVM and OpenGL client** — with Horizon-inspired GPU-driven Vulkan rendering and sub-200 ms warm startup.

> **Legal / Asset Boundary:** No Mojang or BTA proprietary assets, JARs, textures, sounds, saves, or decompiled code are committed to this repository (enforced by `tools/check_public_tree.py`, 0 leaks across 190 tracked files). Run `bta-rust prepare` once to extract assets and authoritative runtime registries from your own local BTA 8.0.1 installation into `$XDG_CACHE_HOME/bta-rust/v8.0.1/`.

---

## Measured Performance (AMD Ryzen 7 5700U / Radeon Graphics RADV Renoir, Mesa 26.3.1, Arch Linux)

Measured on the full BTA 8.0.1 port (`cargo build --release --bin bta-rust`, MDI + `multi_draw_indirect_count` + GPU compute culling + batched culling atomics + fast-path display post enabled):

| Workload | `bta-rust` (Release, Vulkan) | Notes |
| --- | ---: | --- |
| Warm startup (process to ready) | **172 – 186 ms** (assets **15.0 – 16.6 ms**) | vs ~28,070 ms Java BTA 8.0.1 (~160× faster) |
| Overworld RD 12, 1280×720 stationary | **895.6 FPS** (1.07 ms median, 1.82 ms p99, **481.2 FPS 1% low**) | 625 chunks ready in 853 ms, 88k quads, **244 MiB RSS**, 0.20 ms CPU submit |
| Overworld RD 12, 1280×720 flythrough | **146.2 FPS** render / **106.6 FPS** full loop | 177 blocks flown, 375 chunks streamed live, **258 MiB RSS** |
| Overworld RD 16, 1920×1080 stationary | **431.3 FPS** (2.29 ms median, 2.82 ms p99, **351.3 FPS 1% low**) | 1,089 chunks ready in 1.60 s, 191k quads, **320 MiB RSS**, 0.34 ms CPU submit |
| Overworld RD 24, 1280×720 stationary | **355.7 FPS** (2.79 ms median, 3.66 ms p99, **268.5 FPS 1% low**) | 2,401 chunks ready in 4.72 s, 430k quads, **548 MiB RSS**, 0.54 ms CPU submit |
| Simulation-only (`--sim-only`, RD 8, 600 ticks) | **0.600 ms/tick** mean (0.863 ms p99) | **1.2%** of 50 ms tick budget; **986.6 chunks/s** parallel load (16 threads) |

---

## Live Java BTA 8.0.1 Parity Verification

### 1. Visual Parity — Actual Java BTA 8.0.1 OpenGL vs Rust Vulkan (25 Shots, 1280×720, RD 8)

Captured side-by-side via `python3 tools/parity/run_visual_parity.py --extended --full-ui --rust-bin target/release/bta-rust` against the live PrismLauncher `bta.v8.0.1.mmc` client (`AMD Radeon Graphics (radeonsi, renoir, ACO) OpenGL 4.6` vs `RADV RENOIR Vulkan`):

| Scene | SSIM | PSNR | MAE | Rust−Java RGB bias | Category |
| --- | ---: | ---: | ---: | ---: | --- |
| `brightness_moody` | **0.9991** | **48.79 dB** | **0.03** | `[+0.0, +0.0, +0.0]` | Night Moody brightness (`BRIGHTNESS=0.0`) |
| `stats_screen` | **0.9957** | **33.95 dB** | **0.69** | `[+0.4, +0.6, +0.3]` | `ScreenStats` (General/Blocks/Items list) |
| `brightness_bright` | **0.9948** | **45.14 dB** | **0.50** | `[+0.1, +0.0, +0.1]` | Night Bright brightness (`BRIGHTNESS=1.0`) |
| `prism_newworld_sunset` | **0.9900** | **45.64 dB** | **0.31** | `[-0.1, -0.1, -0.1]` | Real Prism save (sunset / sky / water) |
| `create_world` | **0.9892** | **32.83 dB** | **0.61** | `[+0.2, +0.0, +0.5]` | `ScreenCreateWorld` (placeholders, shuffle, World Settings) |
| `options_controls` | **0.9863** | **35.48 dB** | **1.57** | `[-0.9, -1.3, -0.8]` | `ScreenOptions` — Controls page |
| `flat_pause` | **0.9861** | **32.28 dB** | **1.72** | `[-1.2, -1.8, -1.2]` | `ScreenPause` GUI + Score + bug-report icon |
| `flat_creative` | **0.9852** | **32.52 dB** | **1.36** | `[-0.5, -1.0, -0.6]` | Dual-panel 28-page `ScreenInventoryCreative` (1,008 slots, 3D icons) |
| `guidebook_cover` | **0.9839** | **34.89 dB** | **1.41** | `[-0.7, -1.2, -0.7]` | Red-and-gold `ScreenGuidebook` cover (`R`/`U`) + 8 ribbon tabs |
| `nether_12345_day` | **0.9835** | **34.72 dB** | **0.59** | `[-0.3, -0.2, -0.0]` | Nether dimension, lava/fire light, sulfuric fog |
| `options_video` | **0.9818** | **29.65 dB** | **1.87** | `[-0.7, -1.1, -0.5]` | `ScreenOptions` — Video page (Gamma, Brightness, GUI Scale, Colorblind) |
| `options_general` | **0.9799** | **29.93 dB** | **1.87** | `[-0.9, -1.3, -0.7]` | `ScreenOptions` — General page (9-tab sidebar, switches, sliders, reset) |
| `flat_inventory` | **0.9774** | **30.86 dB** | **1.75** | `[-0.8, -1.2, -0.7]` | `ScreenInventory` + 3D mouse-tracking Steve + HUD overlays |
| `prism_newworld_land` | **0.9702** | **31.64 dB** | **2.43** | `[-0.3, -0.2, -0.3]` | Real Prism save (terrain / foliage / lighting) |
| `fov_103_hand` | **0.9691** | **28.37 dB** | **4.16** | `[+3.2, +4.0, +2.7]` | 103° world FOV with fixed 70° hand projection & exact held-item pose |
| `flat_daylight` | **0.9684** | **34.83 dB** | **1.87** | `[+0.2, +0.4, +0.2]` | Flat world, sky/fog, clouds, grass tint |
| `flat_hud` | **0.9635** | **29.29 dB** | **1.98** | `[+0.2, +0.1, +0.2]` | Full HUD (hotbar, dynamic tooltip, info overlays, crosshair, hand) |
| `photo_mode_flat` | **0.9618** | **20.28 dB** | **4.94** | `[-0.1, -0.1, -0.8]` | `ScreenPhotoMode` (`EntityCameraIsometric` ortho camera & controls) |
| `prism_newworld_day` | **0.9555** | **28.22 dB** | **2.44** | `[-0.7, -0.6, -0.8]` | Real Prism save (ocean / coastline / clouds) |
| `overworld_12345_sunset` | **0.9427** | **36.97 dB** | **1.49** | `[+0.2, -0.1, -0.1]` | Generated Overworld sunrise/sunset glow |
| `overworld_12345_outback` | **0.8693** | **19.77 dB** | **9.29** | `[-2.2, -2.9, -4.0]` | Generated Outback biome |
| `overworld_12345_winter` | **0.8532** | **18.30 dB** | **11.10** | `[-6.3, -7.0, -9.8]` | `overworld.winter` snow terrain + weather fog |
| `overworld_12345_autumn` | **0.7772** | **19.40 dB** | **11.83** | `[-3.9, -2.8, -0.5]` | Seasonal autumn foliage colormap shift |
| `overworld_12345_day` | **0.7392** | **18.67 dB** | **14.22** | `[+1.3, +3.5, +3.8]` | Generated Birch forest shoreline |
| `overworld_12345_rain` | **0.7270** | **24.42 dB** | **9.32** | `[+0.5, +1.3, +1.9]` | Overworld rain curtains, sky darkening & weather fog |

*(On fresh generated Overworld views, terrain elevation, sky/fog, water, and biome colors match Java directly; the residual delta on `day`/`autumn`/`rain`/`winter` comes primarily from Java's live multi-chunk decoration order vs independent parallel 4-corner chunk population and rain curtain UV phase.)*

### 2. Behavioral, Worldgen, Registry & Gameplay Parity — Live BTA 8.0.1 JVM

- **`python3 tools/parity/run_parity.py --suite full`: 41/41 PASS (0 FAIL)** against the live BTA 8.0.1 JAR:
  - 14 core cases: `JavaRandom`, Perlin/Simplex/Fractal noise, base `overworld.default`/`overworld.extended`/`flat` chunk SHA-256, colorized & uncolorized lightmaps, real Prism `.mcr` save chunk `(11, 68)`.
  - 7 decorated chunks: Overworld shore gravel/sand and birch/sugarcane + `nether.default` + `nether.beta_173` full block & metadata SHA-256.
  - 11 world types: `nether.default`, `nether.beta_173`, `overworld.floating`, `overworld.hell`, `overworld.winter`, `overworld.woods`, `overworld.paradise`, `overworld.inland`, `overworld.amplified`, `overworld.retro`, `empty`.
  - 8 atmosphere probes: Overworld day/sunset, Flat, Extended, Floating, Hell, Winter, Nether.
  - 1 full registry summary: exact match on all 455 blocks, 647 items, 41 biomes, 22 world types, 9 weathers, 690 recipes (594 workbench, 27 furnace, 60 blast furnace, 9 trommel), 57 achievements, 39 entities, and all 1,008 ordered creative catalog positions (767 stacks, 241 gaps, 10 NBT-bearing bucket variants across 28 pages).
- **`cargo test --workspace`** includes **19 live-JVM integration tests** in `crates/bta-world/tests/parity.rs` covering:
  - 24 complete byte-exact live-JVM lightmaps (`k = BRIGHTNESS - 0.5`, Gray & Colorized, Overworld & Nether), 55 mining block/tool combinations (obsidian hardness = 10, golden-tool Silk Touch), and all 96 machine recipes (27 furnace, 60 blast furnace, 576 seeded trommel rolls, fuel values for all 647 items).
  - All 14 BTA foods (including Golden Apple, Cherry, Raw/Cooked Venison, Pumpkin Pie) + queued healing preview, native `HotbarOffset` row swapping + NBT roundtrip, configurable Ctrl flight/noclip, ladder/rope climbing, cobwebs, retractable spikes, quivers, hand cannons, 25 paintbrush dye cases, 10 BTA tile entities (`Basket`, `Flag`, `Activator`, `Sensor`, `Seat`, `Timer`, `FlowerJar`, `JarButterfly`, `MeshGold`, `NoteBlock`), bed sleep timing, all 20 mob kill scores, and item clumping.
  - Redstone circuits (wire 15→0, torch switching, all 4 repeater delays, 10-tick wooden buttons, sticky pistons including BTA chest/furnace pushing and fixed spawners, dispensers, note blocks), explosions, 24 armor pieces, wolf taming, steel vs iron buckets, Nether cross-chunk blocklight, and full `.mcr` + multi-dimension portal persistence.

---

## Implemented BTA 8.0.1 Features

- **Worldgen & Dimensions:** All Overworld & Nether world types (`overworld.default`, `extended`, `flat`, `winter`, `woods`, `paradise`, `hell`, `floating`, `amplified`, `inland`, `retro`, `beta_173`, `islands`, `skyblock`, `empty`, `nether.default`, `nether.beta_173`), cross-chunk 4-corner decoration, BTA seasons & 9 weathers, and Nether portal travel (`Dimension.NETHER = +1`, `0.125` scale).
- **BTA Controls, Gameplay & Simulation:**
  - `Tab` / `Shift+Tab` native `HotbarOffset` row swapping (`hotbar_selector{3,0,1,2}`), `Left Ctrl` (<400 ms tap) creative fly/noclip toggle + `Ctrl+wheel` flight speed, hold-`C` logistic zoom (`0.45×` base FOV + wheel curve + `0.25×` sensitivity), `R` / `U` Guidebook recipe & usage lookup, `P` Photo Mode, `F1` 3-mode Immersive Mode, `F5` 3-mode camera, Placement Mode, Easy Bridge + wireframe outline, Auto Hit, Item Clumping.
  - Survival & Creative modes, all 1,008 ordered creative catalog positions with Java-localized metadata names, 690 recipes, all 14 BTA foods with queued healing preview hearts, real bed sleep state machine (`ScreenSleepSP`), Hand Cannon, Quivers, Paintbrush, full BTA Carry system (`HeldObject` pickup/placement/drop/NBT persistence across all 7 pickup-capable tile classes, live carried-Basket item collection up to 1,728 units, bidirectional Storage Minecart ↔ carried Chest 27-slot transfer), Redstone Activator rising-edge 2-tick firing & Basket discharge, 36-art Painting Picker & placement, Storage Minecart 27-slot container, and 18 typed tile entities persisted in `.mcr` NBT.
  - Redstone & pistons, farming/crops/bonemeal, passive/hostile/BTA mobs (including 4-color butterflies) & vehicles, combat/armor/explosions, achievements/stats with toasts, and singleplayer `/` commands with Tab completion.
- **Vulkan Renderer, UI & Audio:**
  - 16-byte `PackedQuad`, reversed-Z, GPU compute culling with batched per-section atomics + counted MDI, fast-path `display_color` (`pow(rgb, 1.5 - GAMMA)` + 4 Daltonization colorblind modes), exact `k = BRIGHTNESS - 0.5` lightmap, fixed 70° first-person hand projection + exact `ItemModelStandard` held pose & directional lighting, `EntityCameraIsometric` orthographic Photo Mode, exact `Rx(30°) * Ry(225°/135°) * S(0.625)` 3D inventory block icons (`Lighting.enableInventoryLight`), dynamic procedural textures, connected blocks, sloped fluids, rain/lightning/particles, FishingBobber/Butterfly/Cannonball/Flag rendering.
  - Complete BTA 8.0.1 GUI suite with real `ScaledResolution` GUI Scale (`Auto`, `1x..Nx`): Title, World Select & auto-deduplicating `ScreenCreateWorld` + `ScreenWorldSettings`, `ScreenPause` with Score & bug icon, full 9-page `ScreenOptions` with Search & reset icons, dual-panel 28-page `ScreenInventoryCreative`, red-and-gold `ScreenGuidebook` with 8 colored ribbons, `ScreenPhotoMode` (11 shaders), `ScreenStats`, `ScreenSleepSP`, `ScreenGameOver` with Score, `ScreenFlagEditor` (24×16 canvas, 7 tools, 3 dye slots, flip), `ScreenPaintingPicker` (36-art carousel), Storage Minecart `ScreenContainer`, Activator/Workbench/Chest/Furnace/Blast Furnace/Trommel/Dispenser/Sign Editor, `MusicToast`, and 6 clickable HUD Info Overlays.
  - Non-blocking Linux PipeWire/ALSA OGG SFX + 38 credited music tracks via `rodio`.

---

## Quick Start (Linux)

### Requirements
- Rust toolchain (edition 2024) + Vulkan-capable GPU driver (e.g., Mesa RADV)
- Java 17+ (`java` / `javac`, used once during `prepare` to run the clean-room registry exporter against your local BTA 8.0.1 JAR)
- A local Better than Adventure! v8.0.1 client JAR (auto-discovered from PrismLauncher, `.mmc.zip`, or passed with `--source`)

### Build & Prepare Assets
```sh
cargo build --release -p bta-game
./target/release/bta-rust prepare
```

### Launch & Play
```sh
# Open the native BTA title screen / standalone launcher (Wayland / X11)
./target/release/bta-rust

# Jump directly into a generated world (any BTA world type) or an existing save
./target/release/bta-rust play --seed 12345 --world-type overworld --render-distance 12
./target/release/bta-rust play --seed 12345 --world-type winter --weather snow
./target/release/bta-rust play --world "My World"

# Standalone launcher CLI (list/import Prism worlds read-only, create/delete native saves)
./target/release/bta-rust launcher --status
./target/release/bta-rust launcher --import-prism "bta.v8.0.1.mmc/New World" --as "My BTA World"

# Optional: install desktop menu entry & ~/.local/bin/bta-rust symlink
./target/release/bta-rust install-desktop --dry-run
```

---

## Headless Vulkan Screenshots, Scripted Scenarios & Benchmarks

The Vulkan renderer is decoupled from `winit` swapchains (`RenderTarget::Surface` vs `RenderTarget::Offscreen`), and all simulation input flows through a decoupled `InputFrame` / `InputCommand` queue:

```sh
# Deterministic offscreen Vulkan screenshot (supports --dimension, --weather, --screen, --hud, --f3)
./target/release/bta-rust play --headless \
  --seed 12345 --world-type overworld --render-distance 12 \
  --resolution 1280x720 --camera 104,82,-597,170,15 --time 6000 \
  --hud --screenshot /tmp/bta_shot.png

# Replay a deterministic scripted gameplay scenario (with GPU checkpoint PNGs & assertions)
./target/release/bta-rust play --headless \
  --scenario scenarios/visual_overworld_play.json \
  --screenshot-dir /tmp/bta_scenario

# GPU & simulation benchmarks
./target/release/bta-rust bench --seed 12345 --world-type overworld --render-distance 12 --frames 300
./target/release/bta-rust bench --seed 12345 --world-type overworld --render-distance 12 --frames 300 --flythrough
./target/release/bta-rust bench --sim-only --seed 12345 --render-distance 8 --frames 2000
```

---

## Parity & Quality Gates

```sh
# Strict gate: workspace checks, a freshly built probe, all Java comparisons, gameplay replay and HUD/lighting crops
python3 tools/gate.py --parity

# Full live Java BTA 8.0.1 JVM parity suite (core + decorated + 11 world types + 8 atmosphere + registry)
python3 tools/parity/run_parity.py --suite full --probe-bin target/release/bta-rust

# Focused Java vs Rust gameplay replay (uses the current debug binary)
cargo build --locked -p bta-game --bin bta-rust
python3 tools/parity/run_replay.py

# Side-by-side Java BTA 8.0.1 OpenGL (hidden GLFW) vs Rust Vulkan visual parity (9 core + 5 extended + 11 full-UI = 25 shots)
python3 tools/parity/run_visual_parity.py --extended --full-ui --rust-bin target/release/bta-rust
```

---

## Workspace Layout

See [ARCHITECTURE.md](ARCHITECTURE.md) for full architecture details:

- `crates/bta-core` — Zero-GPU BTA 8.0.1 mixed-endian NBT (`0..=13`), McRegion 19135 `.mcr`, Chunk v3/v2/v1/legacy codecs, `LevelData`/`DimensionData`, `JavaRandom`, `ImprovedPerlinNoise`, `SimplexNoise`, `FractalNoise2D`, and registry schemas.
- `crates/bta-prepare` — Auto-discovers local BTA 8.0.1 sources, extracts assets + sound symlinks, runs `BtaExporter.java` (455 blocks, 647 items, 41 biomes, 690 recipes, 22 world types, 57 achievements, 39 entities, 218 splashes, 1,419 Dragonfly models, 43 entity `.geo.json` models), and writes the format-3 binary cache.
- `crates/bta-assets` — Warm binary cache loader (~16 ms), 16×16 `Texture2DArray` baker with `.cmask`/`.emiss` masks, proportional `FontMetrics`, 144 native GUI sprites + 33 title backdrops, colormaps, and entity `.geo.json` library.
- `crates/bta-world` — Authoritative 20 Hz simulation, bit-exact Overworld/Nether/world-type generation & 4-corner decoration, cross-chunk BFS sky/block lighting, seasons/weather/atmosphere, Survival/Creative gameplay, machines, redstone, farming, mobs, vehicles, commands, achievements, and McRegion persistence.
- `crates/bta-render` — Vulkan-first `wgpu` 30 renderer with 16-byte `PackedQuad`, reversed-Z, Early-Z sky-after-terrain, GPU compute frustum/face-bucket culling + counted MDI, dynamic procedural textures, weather/lightning, GPU particles, animated `.geo.json` mobs/tile entities/3D Steve, and BTA UI/HUD renderer.
- `crates/bta-audio` — Native Linux PipeWire/ALSA non-blocking OGG SFX, step/weather/portal/note sounds, volume channels, and menu/overworld/underground/nether music playlists via `rodio`.
- `crates/bta-game` — Native `winit` client, off-thread chunk streamer, full 25-screen BTA GUI/HUD/Guidebook/Achievements/Chat/Launcher suite, CLI, headless screenshot/scenario runner, benchmarks, and 39-case `probe` oracle CLI.
- `tools/parity/` — Live Java `BtaOracle` (RNG, noise, base/decorated chunks, 22 world types, atmosphere, lightmap, registry, real Prism `.mcr` saves) and `BtaVisualOracle` (hidden-GLFW OpenGL vs Rust Vulkan 14-shot side-by-side image diff).
