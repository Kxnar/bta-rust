# bta-rust

Native **Rust + Vulkan** rewrite of **Minecraft Beta 1.7.3 + Better than Adventure! (BTA) v8.0.1**, targeting Linux first (AMD RADV / Vulkan 1.4+, Wayland/Hyprland & X11).

Designed for **1:1 BTA 8.0.1 look, worldgen, saves, and gameplay parity** with Horizon-inspired GPU-driven Vulkan rendering and sub-second startup.

> **Legal / Asset Boundary:** No Mojang or BTA proprietary assets, JARs, textures, sounds, saves, or decompiled code are committed to this repository (enforced by `tools/check_public_tree.py`). Run `bta-rust prepare` once to extract assets and authoritative runtime registries from your own local BTA 8.0.1 installation into `$XDG_CACHE_HOME/bta-rust/v8.0.1/`.

---

## Measured Performance (AMD Ryzen 7 5700U / Radeon Graphics RADV Renoir, Mesa 26.3.1, Arch Linux)

| Metric | Java BTA 8.0.1 (Baseline) | `bta-rust` (Release, Vulkan) | Speedup / Savings |
| --- | ---: | ---: | ---: |
| Warm startup (process to ready) | ~28,070 ms | **95 – 135 ms** (assets ~16 ms) | **~250× faster** |
| Overworld RD 12, 1280×720 stationary | — | **579 FPS** (1.51 ms median, 226 MiB RSS) | 625 chunks ready in 778 ms |
| Overworld RD 12, 1280×720 flythrough (297 blocks, 625 streamed chunks) | — | **186 FPS** render / **161 FPS** full loop (11.8 ms loop p99, 250 MiB RSS) | 0.86 ms mean CPU submit |
| Overworld RD 16, 1920×1080 stationary | — | **267 FPS** (3.49 ms median, 3.96 ms p99, 310 MiB RSS) | 1,089 chunks ready in 1.50 s |
| Overworld RD 24, 1280×720 stationary (541k drawn quads) | — | **256 FPS** (3.57 ms median, 4.20 ms p99, 535 MiB RSS) | 2,401 chunks ready in 4.38 s |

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

# Jump directly into a generated world or an existing save
./target/release/bta-rust play --seed 12345 --world-type overworld --render-distance 12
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
# Deterministic offscreen Vulkan screenshot (no window / no focus stealing)
./target/release/bta-rust play --headless \
  --seed 12345 --world-type overworld --render-distance 12 \
  --resolution 1280x720 --camera 104,82,-597,170,15 --time 6000 \
  --hud --screenshot /tmp/bta_shot.png

# Replay a deterministic scripted gameplay scenario (with GPU checkpoint PNGs & assertions)
./target/release/bta-rust play --headless \
  --scenario scenarios/visual_overworld_play.json \
  --screenshot-dir /tmp/bta_scenario

# GPU & worldgen benchmarks
./target/release/bta-rust bench --seed 12345 --world-type overworld --render-distance 12 --frames 120
./target/release/bta-rust bench --seed 12345 --world-type overworld --render-distance 12 --frames 300 --flythrough
./target/release/bta-rust bench --sim-only --seed 12345 --render-distance 8 --ticks 400
```

---

## Parity & Quality Gates

```sh
# Full repository gate: public-tree leak check, rustfmt, clippy, workspace tests, Java differential parity (14/14)
python3 tools/gate.py --parity

# Side-by-side Java BTA 8.0.1 OpenGL (hidden GLFW) vs Rust Vulkan visual parity
python3 tools/parity/run_visual_parity.py --rust-bin target/release/bta-rust
```

---

## Workspace Layout

See [ARCHITECTURE.md](ARCHITECTURE.md) for full architecture details:

- `crates/bta-core` — Zero-GPU BTA 8.0.1 mixed-endian NBT (`0..=13`), McRegion 19135 `.mcr`, Chunk v3/v2/v1/legacy codecs, `LevelData`/`DimensionData`, `JavaRandom`, `ImprovedPerlinNoise`, `SimplexNoise`, `FractalNoise2D`, and registry schemas.
- `crates/bta-prepare` — Auto-discovers local BTA 8.0.1 sources, extracts assets + sound symlinks, runs `BtaExporter.java` (455 blocks, 647 items, 41 biomes, 690 recipes, 22 world types, 1,419 Dragonfly models, 43 entity `.geo.json` models), and writes the fast binary cache.
- `crates/bta-assets` — Warm binary cache loader (~16 ms), 16×16 `Texture2DArray` baker with `.cmask`/`.emiss` masks, proportional `FontMetrics`, native GUI sprites + 33 title backdrops, colormaps, and entity `.geo.json` library.
- `crates/bta-world` — Authoritative 20 Hz simulation, bit-exact base Overworld/Flat worldgen, cross-chunk BTA decoration, BFS sky/block lighting, BTA seasons/atmosphere, Survival/Creative gameplay, physics, mobs, and McRegion persistence with background eviction saves.
- `crates/bta-render` — Vulkan-first `wgpu` 30 renderer with 16-byte `PackedQuad`, reversed-Z, Early-Z sky-after-terrain, GPU compute frustum/face-bucket culling + counted `multi_draw_indirect_count`, per-layer mask flags, dynamic 16×16 BTA lightmap, extruded clouds/items, animated `.geo.json` mobs, and BTA UI/HUD renderer.
- `crates/bta-audio` — Native Linux PipeWire/ALSA non-blocking OGG audio via `rodio`.
- `crates/bta-game` — Native `winit` client, off-thread chunk streamer, BTA menus/HUD/launcher, CLI, headless screenshot/scenario runner, benchmarks, and `probe` oracle CLI.
- `tools/parity/` — Java `BtaOracle` (RNG, noise, base chunk SHA-256, lightmap, real Prism `.mcr` saves) and `BtaVisualOracle` (hidden-GLFW OpenGL vs Rust Vulkan side-by-side image diff).
