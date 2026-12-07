# bta-rust Architecture

Native Rust + Vulkan rewrite of **Minecraft Beta 1.7.3 + Better than Adventure! (BTA) v8.0.1**, targeting Linux first (AMD RADV / Vulkan 1.4+) and inspired by [Horizon](https://gitlab.com/horizon-rust/horizon).

## Clean Layering Rules (Strictly Acyclic)

```
bta-core        (Zero GPU/window/audio deps: NBT, McRegion 19135, Chunk v3, Java RNG/Noise, Registry schemas)
  ├── bta-prepare  (Prism/MMC/ZIP/JAR discovery, CRC extraction, Java BtaExporter, binary cache builder)
  ├── bta-assets   (Fast warm binary cache loader, Texture2DArray atlas baker, Dragonfly models, lang, sounds)
  ├── bta-world    (20 Hz authoritative Sim, Overworld/Flat worldgen, BFS lighting, seasons, physics, gameplay)
  ├── bta-audio    (Native Linux PipeWire/ALSA audio via rodio)
  └── bta-render   (Vulkan-first wgpu 30 renderer, 16B PackedQuad, MDI + compute culling, 16x16 lightmap, UI/HUD)
        └── bta-game (CLI, native Linux launcher, winit window loop, benchmark & parity probe subcommands)
```

## Legal & Asset Boundary

No Mojang or BTA proprietary assets, JARs, textures, sounds, decompiled code, or saves are ever committed to this repository. `tools/check_public_tree.py` enforces this gate. At prepare time (`bta-rust prepare`), assets and authoritative runtime registries (455 blocks, 647 items, 41 biomes, 690 recipes, Dragonfly block models) are extracted locally from the user's installed BTA 8.0.1 JAR into `$XDG_CACHE_HOME/bta-rust/v8.0.1/`.

## Vulkan Performance Architecture (AMD RADV Renoir Target)

1. **Sub-second warm startup** vs Java's ~28 s: pre-baked binary registry & texture array cache loaded straight from disk.
2. **Hardware Vulkan device selection**: explicitly prioritizes integrated/discrete Vulkan GPU (e.g. AMD RADV Renoir) over `llvmpipe`.
3. **16-byte `PackedQuad` GPU representation**: sub-block 1/16th coordinates, face normal, greedy width/height, `Texture2DArray` layer, 4-corner BTA sky/block light nibbles, 4-corner AO, and 24-bit biome/season tint — 6x less memory bandwidth than uncompressed 96 B/quad vertex buffers. Secondary `CustomVertex` path handles rotated/non-axis-aligned faces.
4. **Reversed-Z depth buffer** (`GreaterEqual`) for zero Z-fighting across long render distances.
5. **Async rayon chunk meshing** over immutable `Arc` 3x3x3 neighbor snapshots with monotonic revision tags and zero-alloc scratch reuse.
6. **GPU chunk arena + bounded ring staging + Vulkan Multi-Draw Indexed Indirect (`multi_draw_indexed_indirect_count`) + compute frustum culling**.
7. **Dynamic 16x16 BTA lightmap** matching `LightmapHelper` colorized/gray formulas and BTA seasonal tinting (`SeasonManagerCycle`).

## Differential Parity & Headless Visual/Replay Verification

- `tools/parity/` runs Java `BtaOracle` classes compiled directly against the user's pinned `bta-client-v8.0.1-client.jar` alongside `bta-rust probe` to verify NBT/McRegion saves, Java RNG/noise, chunk generation, lighting, and registries differentially.
- **Headless Vulkan screenshot pipeline (`bta-render`)**: Render pipeline is completely decoupled from `winit` swapchains (`RenderTarget::Surface` vs `RenderTarget::OffscreenTexture`) so it renders identically on the real Vulkan GPU (AMD RADV) to an offscreen texture, reads back PNG screenshots (`--headless --screenshot`), and reports frame-time percentiles without Wayland window focus-stealing.
- **Deterministic scripted input/replay harness (`bta-game` / `bta-world`)**: All input flows through an abstract `InputEvent`/`InputCommand` queue decoupled from `winit`, drivable via JSON scenarios (`--scenario`) with tick stepping, movement, look, break/place, inventory/crafting, state assertions, checkpoint screenshots, and frame-time stats.

