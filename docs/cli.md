# Command line

`bta-rust launcher`, or `bta-rust play` without a world, opens the title screen.
The desktop entry from `install-desktop` runs `bta-rust launcher`.

```sh
# Generated world or existing save
bta-rust play --seed 12345 --world-type overworld --render-distance 12
bta-rust play --seed 12345 --world-type winter --weather snow
bta-rust play --world "My World"

# Worlds and assets from the command line
bta-rust launcher --status
bta-rust launcher --list-worlds
bta-rust launcher --import-prism "bta.v8.0.1.mmc/New World" --as "My World"

# Desktop entry and ~/.local/bin symlink
bta-rust install-desktop --dry-run
```

`bta-rust play --world-type` accepts short names (`flat`, `overworld`,
`winter`, `woods`, `paradise`, `nether`, ...) or full registry keys such as
`overworld.amplified`.

## Headless rendering and scenarios

```sh
# Render one frame offscreen and save it
bta-rust play --headless --seed 12345 --world-type overworld \
  --resolution 1280x720 --camera 104,82,-597,170,15 --time 6000 \
  --hud --screenshot shot.png

# Open a screen over the world: pause, inventory, creative, guidebook, ...
bta-rust play --headless --world "My World" --screen options_video --screenshot options.png

# Play a scripted scenario, check its assertions and save its checkpoints
bta-rust play --headless --scenario scenarios/visual_overworld_play.json \
  --screenshot-dir out/
```

Scenarios are JSON files listing ticks of input, commands, assertions and
screenshot checkpoints; see `scenarios/` for examples.

## Benchmarks

```sh
bta-rust bench --seed 12345 --render-distance 12 --frames 300
bta-rust bench --seed 12345 --render-distance 12 --frames 300 --flythrough
bta-rust bench --sim-only --seed 12345 --render-distance 8 --frames 600
```

Add `--output report.json` to save the results.
