# bta-rust

Native **Rust + Vulkan** rewrite of **Minecraft Beta 1.7.3 + Better than Adventure! (BTA) v8.0.1**, targeting Linux first (AMD RADV / Vulkan 1.4+, Wayland/Hyprland & X11).

Designed for **1:1 BTA 8.0.1 look, worldgen, saves, audio, UI, and gameplay parity** — verified continuously against the **actual running Java BTA 8.0.1 JVM and OpenGL client** — with Horizon-inspired GPU-driven Vulkan rendering and sub-200 ms warm startup.

> **Legal / Asset Boundary:** No Mojang or BTA proprietary assets, JARs, textures, sounds, saves, or decompiled code are committed to this repository (enforced by `tools/check_public_tree.py`, 0 leaks across 181 tracked files). Run `bta-rust prepare` once to extract assets and authoritative runtime registries from your own local BTA 8.0.1 installation into `$XDG_CACHE_HOME/bta-rust/v8.0.1/`.

---

## Measured Performance (AMD Ryzen 7 5700U / Radeon Graphics RADV Renoir, Mesa 26.3.1, Arch Linux)

Measured on the full BTA 8.0.1 port (`cargo build --release --bin bta-rust`, MDI + `multi_draw_indirect_count` + GPU compute culling enabled):

| Workload | `bta-rust` (Release, Vulkan) | Notes |
| --- | ---: | --- |
| Warm startup (process to ready) | **147 – 174 ms** (assets **15.4 – 17.4 ms**) | vs ~28,070 ms Java BTA 8.0.1 (~170× faster) |
| Overworld RD 12, 1280×720 stationary | **814.6 FPS** (1.13 ms median, 1.96 ms p99) | 625 chunks ready in 820 ms, 84k quads, **241 MiB RSS**, 0.22 ms CPU submit |
| Overworld RD 12, 1280×720 flythrough | **145.5 FPS** render / **107.9 FPS** full loop | 297 blocks flown, 631 chunks streamed live, **259 MiB RSS** |
| Overworld RD 16, 1920×1080 stationary | **317.7 FPS** (3.09 ms median, 3.78 ms p99) | 1,089 chunks ready in 1.55 s, 188k quads, **325 MiB RSS**, 0.47 ms CPU submit |
| Overworld RD 24, 1280×720 stationary | **313.8 FPS** (3.04 ms median, 3.99 ms p99) | 2,401 chunks ready in 4.62 s, 427k quads, **548 MiB RSS**, 0.66 ms CPU submit |
| Simulation-only (`--sim-only`, RD 8, 2,000 ticks) | **0.564 ms/tick** mean (0.677 ms p99) | **1.1%** of 50 ms tick budget; **1,044 chunks/s** parallel load (16 threads) |

---

## Live Java BTA 8.0.1 Parity Verification

### 1. Visual Parity — Actual Java BTA 8.0.1 OpenGL vs Rust Vulkan (1280×720, RD 8)

Captured side-by-side via `python3 tools/parity/run_visual_parity.py --extended` against the live BTA 8.0.1 client (`AMD Radeon Graphics (radeonsi, renoir, ACO) OpenGL 4.6` vs `RADV RENOIR Vulkan`):

| Scene | SSIM | PSNR | MAE | Rust−Java RGB bias | Category |
| --- | ---: | ---: | ---: | ---: | --- |
| `prism_newworld_sunset` | **0.9898** | **45.52 dB** | **0.32** | `[-0.1, -0.1, -0.1]` | Real Prism save (sunset / sky / water) |
| `flat_pause` | **0.9856** *(0.9808 live)* | **29.87 dB** | **1.74** | `[-1.3, -1.5, -0.9]` | `ScreenPause` GUI + Score + buttons |
| `nether_12345_day` | **0.9846** | **35.39 dB** | **0.58** | `[-0.4, -0.2, -0.1]` | Nether dimension, lava/fire light, sulfuric fog |
| `prism_newworld_land` | **0.9705** | **31.68 dB** | **2.42** | `[-0.3, -0.2, -0.3]` | Real Prism save (terrain / foliage / lighting) |
| `flat_hud` | **0.9689** *(0.9683 live)* | **34.21 dB** | **1.79** | `[+0.3, +0.1, +0.2]` | Full HUD (hotbar, hearts, vignette, F3/coords, hand) |
| `flat_daylight` | **0.9681** | **34.80 dB** | **1.88** | `[+0.2, +0.4, +0.2]` | Flat world, sky/fog, clouds, grass tint |
| `prism_newworld_day` | **0.9613** | **28.34 dB** | **2.24** | `[-0.8, -0.4, -0.4]` | Real Prism save (ocean / coastline / clouds) |
| `flat_inventory` | **0.9450** *(0.9410 live)* | **25.68 dB** | **4.81** | `[-1.0, -1.5, -1.2]` | `ScreenInventory` + 3D Steve preview + creative palette |
| `overworld_12345_sunset` | **0.9428** | **36.97 dB** | **1.49** | `[+0.2, -0.1, -0.1]` | Generated Overworld sunrise/sunset glow |
| `overworld_12345_outback` | **0.8656** | **19.72 dB** | **9.43** | `[-2.4, -3.0, -4.2]` | Generated Outback biome |
| `overworld_12345_winter` | **0.8536** | **18.31 dB** | **11.09** | `[-6.3, -7.0, -9.8]` | `overworld.winter` snow terrain + weather fog |
| `overworld_12345_autumn` | **0.7772** | **19.40 dB** | **11.82** | `[-3.9, -2.8, -0.4]` | Seasonal autumn foliage colormap shift |
| `overworld_12345_day` | **0.7389** | **18.67 dB** | **14.29** | `[+1.3, +3.8, +3.9]` | Generated Birch forest shoreline |
| `overworld_12345_rain` | **0.7270** | **24.42 dB** | **9.32** | `[+0.5, +1.3, +1.9]` | Overworld rain curtains, sky darkening & weather fog |

*(On fresh generated Overworld views, terrain elevation, sky/fog, water, and biome colors match Java directly; the residual delta on `day`/`autumn`/`rain`/`winter` comes primarily from Java's live multi-chunk decoration order vs independent parallel 4-corner chunk population and rain curtain UV phase.)*

### 2. Behavioral, Worldgen, Registry & Gameplay Parity — Live BTA 8.0.1 JVM

- **`python3 tools/parity/run_parity.py --suite full`: 39/39 PASS (0 FAIL)** against the live BTA 8.0.1 JAR:
  - 14 core cases: `JavaRandom`, Perlin/Simplex/Fractal noise, base `overworld.default`/`overworld.extended`/`flat` chunk SHA-256, colorized & uncolorized lightmaps, real Prism `.mcr` save chunk `(11, 68)`.
  - 5 decorated chunks: Overworld birch/sugarcane + `nether.default` + `nether.beta_173` full block & metadata SHA-256.
  - 11 world types: `nether.default`, `nether.beta_173`, `overworld.floating`, `overworld.hell`, `overworld.winter`, `overworld.woods`, `overworld.paradise`, `overworld.inland`, `overworld.amplified`, `overworld.retro`, `empty`.
  - 8 atmosphere probes: Overworld day/sunset, Flat, Extended, Floating, Hell, Winter, Nether.
  - 1 full registry summary: exact match on all 455 blocks, 647 items, 41 biomes, 22 world types, 9 weathers, 690 recipes (594 workbench, 27 furnace, 60 blast furnace, 9 trommel), 57 achievements, and 39 entities.
- **`cargo test --workspace`: 192/192 PASS (0 failed, 0 ignored)**, including 13 live-JVM integration tests in `crates/bta-world/tests/parity.rs` verifying:
  - 55 mining block/tool combinations (exact BTA obsidian hardness = 10, golden-tool Silk Touch, harvest tiers/speeds).
  - All 96 machine recipes (27 furnace, 60 blast furnace in either slot order, 576 seeded rolls across all 9 trommel recipes, fuel values for all 647 items).
  - Redstone circuits (wire 15→0, torch switching, all 4 repeater 2/4/6/8-tick delays, 10-tick wooden buttons, sticky pistons including BTA chest/furnace pushing and fixed spawners, dispensers, note blocks).
  - Explosions, 24 armor pieces, 20 mob species, wolf taming/sit/follow/assist/retaliation, steel bucket 3-charge vs iron bucket 1-charge, Nether cross-chunk blocklight propagation from lava/fire/glowstone, and full `.mcr` + multi-dimension portal persistence.

---

## Implemented BTA 8.0.1 Features

- **Worldgen & Dimensions:** All Overworld & Nether world types (`overworld.default`, `extended`, `flat`, `winter`, `woods`, `paradise`, `hell`, `floating`, `amplified`, `inland`, `retro`, `beta_173`, `islands`, `skyblock`, `empty`, `nether.default`, `nether.beta_173`), cross-chunk 4-corner decoration (trees, dungeons, labyrinths, ores, caves, lakes, clay/sand/gravel, Nether lava/glowstone/fire/fortress features), BTA seasons & 9 weathers, and Nether portal travel (`Dimension.NETHER = +1`, `0.125` scale).
- **Gameplay & Simulation:** Survival & Creative modes, 690 recipes, Sim-authoritative tile entities persisted in `.mcr` NBT (Furnace, Blast Furnace, Trommel, Chest/Double Chest, Dispenser, 4-line Signs, Jukebox, Mob Spawner), redstone & pistons, farming/crops/bonemeal, passive/hostile/BTA mobs & vehicles (boats, minecarts, mounted riding/dismount), combat/armor/explosions, achievements/stats with toasts, and singleplayer `/` commands (`/gamemode`, `/time`, `/weather`, `/tp`, `/give`, `/setblock`, `/seed`, `/summon`, `/kill`, `/clear`, `/gamerule`, `/spawn`, `/help`) with Tab completion.
- **Vulkan Renderer & Audio:** 16-byte `PackedQuad`, reversed-Z, GPU compute culling + counted MDI, dynamic procedural textures (water/lava/fire/portal + `.mcmeta`), connected blocks & sloped fluids, rain/lightning/particles, breaking cracks, screen overlays (hurt/fire/portal/lava/pumpkin/vignette), 3-mode F5 third-person camera, animated `.geo.json` mobs/vehicles/tile entities, complete 25-screen BTA GUI suite (Title, World Select/Create, Pause, Survival/Creative Inventory with 3D mouse-tracking Steve, Workbench, Chest, Furnace, Blast Furnace, Trommel, Dispenser, Sign Editor, Guidebook, Achievements, Chat, Options, Controls), and non-blocking Linux PipeWire/ALSA OGG SFX + music playlists via `rodio`.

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
# Full repository gate: public-tree leak check, rustfmt, clippy, workspace tests (192), core Java parity (14/14)
python3 tools/gate.py --parity

# Full 39-case live Java BTA 8.0.1 JVM parity suite (core + decorated + 11 world types + 8 atmosphere + registry)
python3 tools/parity/run_parity.py --suite full --probe-bin target/debug/bta-rust

# Side-by-side Java BTA 8.0.1 OpenGL (hidden GLFW) vs Rust Vulkan visual parity (9 core + 5 extended = 14 shots)
python3 tools/parity/run_visual_parity.py --extended --rust-bin target/release/bta-rust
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
