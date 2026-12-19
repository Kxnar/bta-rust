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
score lowest. The base terrain matches (see `chunk-gen-real` above). Those
captures predate shared chunk population in Rust. Current streamed Overworld
chunks are decorated once their eight neighbors arrive. To compare the resulting
block IDs and metadata, run `tools/parity/compare_loaded_worlds.py` with a built client. Rain
curtains also start at a different UV phase. The winter shot is consistently
darker in Rust (bias around -7 per channel).

## World generation and gameplay checks

The pinned 8.0.1 client generates wet sponge on submerged ground. A comparison
across 49 regions found 38 wet sponge blocks in three regions, with every sponge
coordinate matching Rust. The new-world spawn regression checks five Java seeds,
including ground at (-7, 63, 125) for seed -3370000659557309914. The saved
ground coordinate and the player's starting feet differ by one block vertically.

World population now commits features across chunk borders. The streamed-region
test records native arrivals, gives Java the same order, and compares every ID
and metadata value in each interior column. With the lake and plant callback
fixes, the 25 interior chunks around (42, 73, 769) matched a pinned Java run on
that seed (81 arrivals, 4,915,200 bytes compared). A 49-world release-client
run loaded 2,433 chunks and compared 457 interiors. All 48 non-swamp cases
matched byte for byte. Two untouched Java runs at the swamp seed differed in
592 block IDs. Giving only the swamp tree a controlled random seed in the
comparison also matched the default swamp interior after checking its two
remaining algae and water blocks. Four Extended cases matched all 52 interiors
under the same controlled comparison. An unseeded random generator in Java's swamp tree can produce
different placements even with the same world seed and load order.

The standalone decoration fixture still differs on seed 12345, chunk
(33, 38), at local block (11, 66, 0), where Rust produced grass and Java
produced dirt. A separate client run around those coordinates loaded 49 chunks
and matched Java across all nine interior chunks.

The player bow and butterfly test checks all four cardinal directions. Footstep
tests use distance traveled and test silent crouching. The sugarcane tests check
both the supported lower segment and the item drops from the upper segments.
BTA's default flat dropped item faces the camera and bobs. Enabling 3D Items
makes it rotate, as do dropped block models.

## Menus, settings and music

Checked against the pinned 8.0.1 client JAR (sha256 `389f042b…`), decompiled with
CFR: `ScreenPause`, `ScreenOptions`, `OptionsPages`, `OptionsPageDebug`,
`ShortcutComponent`, `GameSettings`, `SoundEngine`, `MusicFrequency`,
`SelectedSoundtrack`, `MusicCategoryManager`, `TooltipElement` and
`ItemDragHandler`, plus `en_US` `options.lang`/`gui.lang`.

| Area | Status |
| --- | --- |
| Pause screen | Saves world data and up to seven dirty chunks on open. Later screen ticks finish the chunk batches while the bottom-left “Saving...” label pulses. Button 10 opens `https://bugs.betterthanadventure.net/`. The invisible 8x8 button 9 at bottom right opens the Debug Menu. |
| Debug Menu | Developer Mode, debug text, the frame-interval graph, chunk borders, collision boxes, advanced item info, available debug keybinds, Open Achievements, Force Ambient Music, and Enable Cheats work. The menu opens the native sound, texture, font and model tools, the pinned Seed Viewer, and the achievement screen. Some profiler, data-export and developer tools remain incomplete. |
| Options sidebar | Pages drawn from `top`, centered when the list fits (`top + (bottom - top - 20n) / 2`). Hover color overrides selected. Idle color is `#7F7F7F`. Debug is listed only with Developer Mode on. |
| Page topology | Categories are collapsible headers. Page-level `ShortcutComponent`s render as a 200x20 button centered in the full row (Audio "Reload Sound Engine"). |
| Labels, defaults, ranges | Master Volume defaults to 1.0. Connected Glass defaults off. Render Distance is 2..32. FPS Limit is 0..300 in steps of 5 (below 15 is "Unlimited"). Autosave shows `n*5 seconds` or "Off". Cloud Height shows 50..200% ("Default" at 100). Render Scale has 7 steps. FOV ends show "Binoculars"/"Quake Pro"; Sensitivity ends show "\*yawn\*"/"PLAID". Controls keybinds use Java's categories. |
| Music | Java scheduler. Countdown starts at `nextInt(f)`; after a track it is `nextInt(f) + f` for Frequency Continuous/Frequent/Default/Unusual/Rare (10/3000/6000/12000/24000). The countdown is frozen while paused and while music volume is 0. Title music only plays with "Play Music on Title Screen" (default off), and then immediately. Changing world stops the track. Soundtrack Mixed/Minecraft/BTA! is honored. Category: Nether, sky = Overworld, else Underground at or below the ocean Y, otherwise none. Mute on Lost Focus and Reload Sound Engine are wired. |
| Container tooltips | `TooltipElement` text with default options: the name, then the `LCONTROL: Show more...` prompt, or the wrapped `<item key>.desc` while Ctrl is held (light gray `§8`, wraps after more than 16 characters). Result slots show Craft Stack/Once/All hints. All 767 creative stacks resolve a description. |
| Drag | `ItemDragHandler` preview/commit (`drag_plan`, shared). |

The Audio and Accessibility pages share the Subtitles switch. The six category
volumes feed the live mixer. The background scheduler also checks the exact
`ambient.cave` event used by Java. The base 8.0.1 assets define
`ambient.cave.cave`, so that background lookup only succeeds with a pack that
provides the requested event. The separate positional cave sampler plays the stock cave event when the local light, distance and cooldown tests pass.

General supports Item Descriptions and Show Food Regen. Crafting hints follow
Swap Crafting Buttons. The creative palette includes tagged filled buckets.
The HUD editor moves 11 components, including the hotbar, health, chat, and
subtitles. Native controller tests use a virtual SDL gamepad. Optional local cape
art follows the Cape setting. Arbitrary custom item data and specialized HUD
and Debug tools still have coverage gaps beyond the stock catalog.

### Discord Rich Presence (#16)

Java 8.0.1 offers a default-off switch under General → Miscellaneous. Rust
keeps it out of Options and search, removes old opt-ins on load and skips
the entire update call in the live frame loop.

On Linux x86-64, a local Java 17 fixture ran the pinned JAR's unmodified
`RichPresenceHandlerThread.run` with synthetic game objects, a no-op download
and a recording SDK substitute. A separate optimized Rust harness drove the
presence worker against a private Unix socket. Both produced these fields
with the same start time throughout each run and the large image `bta-logo`.

| Scene | Details | State | Party size |
| --- | --- | --- | --- |
| Menu before and after play | omitted | In the main menu | omitted |
| Playing | Singleplayer | In the Overworld, exploring a forest in the rain | omitted |
| Pause screen | Singleplayer (paused) | In the Overworld, exploring a forest in the rain | omitted |
| Three synthetic players, pause open | Multiplayer | In the Overworld, exploring a forest in the rain | 3 / 100 |

Java reads `sendQueue.players.size()` and fixes the maximum at 100. The
activity reveals dimension, biome, weather and party count. It omits world
name, seed, coordinates, player names, server name and address. The Rust IPC
envelope also carries the process ID and a nonce. The live Rust session has
no multiplayer roster, so only the serializer and worker exercised party data.

Java published immediately, then after 256 sleeps of 16 ms (4143–4180 ms
observed). Rust checks a 4096 ms deadline on updates (4095.5–4097.5 ms
between received packets with 1 ms polling). Across 14,262 calls the longest
caller time was 0.207 ms. These are fixture measurements, not frame rates.
Java closed its core on the next disabled poll. Rust requests cleanup on
disable and waits up to 250 ms on drop (0.083 ms with a responsive peer,
250.096 ms with READY withheld).

`cargo test --locked -p bta-game --bin bta-rust -- presence config_defaults_roundtrip options_screen_shortcuts`
covers the saved preference, search, simulated deadlines and isolated IPC.
The child redirects all four socket search roots and unsets SNAP. Tests
exercise absence followed by startup, an existing listener, delayed READY,
disconnect and restart during play, pause and world exit. A parent observes
the exiting child's activity, null `SET_ACTIVITY` and close (opcode 2) in order.
In a separate alternating test with immediate process exit after dropping
`Presence`, the listener received both cleanup packets in 2 of 10 runs at
`556ee2a` and 10 of 10 with the bounded wait.

Keep unavailable pending live roster support, native SDK and Discord UI
verification (including quit), and Windows and macOS testing. A peer that
never replies can block the IPC worker and prevent clear or reconnect.
The quit timeout bounds the caller's wait and cannot guarantee delivery.
Java starts its clock after SDK initialization, Rust on first enabled use.
No public activity or real account was used.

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
