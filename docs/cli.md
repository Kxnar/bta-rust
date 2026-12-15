# Command line

## Linux setup

Run your copy of [Better than Adventure! 8.0.1](https://www.betterthanadventure.net/installation-guide/) once in Prism Launcher or MultiMC.
From the folder where you want to keep the game, download and extract the Linux x86-64 release.
If you already have the AppImage, skip the download.

```sh
curl -fLO https://github.com/Kxnar/bta-rust/releases/latest/download/BTA-Rust-Launcher.AppImage
chmod +x BTA-Rust-Launcher.AppImage
./BTA-Rust-Launcher.AppImage --appimage-extract
```

This creates a folder called `squashfs-root` containing the game and Java.
To update, extract the new AppImage in a fresh folder. The launcher's updater
leaves extracted copies alone.

### Launcher folder

The CLI checks Prism first, then common MultiMC locations such as
`~/.local/share/multimc` and `~/MultiMC`. To choose a specific installation,
set its folder before running `prepare` and in each new terminal you use to play.

**MultiMC** — use the folder containing `instances` and `libraries`.
Replace `$HOME/MultiMC` with your path. Use `BTA_MULTIMC_ROOT` on new builds
or the following command, which also works on older releases.

```sh
export BTA_PRISM_ROOT="$HOME/MultiMC"
```

**Prism Flatpak**

```sh
export BTA_PRISM_ROOT="$HOME/.var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher"
```

For a custom installation, use the full path shown by **Folders → Launcher Root** in Prism.

### First launch

Run these commands from the folder containing the AppImage. The first two lines
make the bundled game and Java available in this terminal.

```sh
export PATH="$PWD/squashfs-root:$PATH"
export JAVA_HOME="$PWD/squashfs-root/runtime"
bta-rust prepare
bta-rust play
```

`prepare` builds the asset cache. Run it once, even if you've played through
the graphical launcher. The two share saves and settings but keep separate caches.
`play` opens the title screen.

Next time, run `./squashfs-root/bta-rust play` from the same folder.
To use the shorter `bta-rust` commands below, repeat the `PATH` line in a new
terminal or run `bta-rust install-desktop` once. This adds a menu entry and
links the game into `~/.local/bin`, which needs to be on your `PATH`.

### Other launch options

To open the graphical launcher from a terminal, run `./BTA-Rust-Launcher.AppImage`.
If FUSE is unavailable, run `./BTA-Rust-Launcher.AppImage --appimage-extract-and-run`.

To build from source, see the [Linux build instructions](../CONTRIBUTING.md#linux).

### Asset sources and directories

You can also pass a specific client `.jar`, `.mmc.zip`, or Prism/MultiMC instance
directory directly, or save it in config:

```sh
bta-rust prepare --source /path/to/bta-client-v8.0.1-client.jar
bta-rust launcher --set-source /path/to/bta-client-v8.0.1-client.jar
```

Add `--force` to rebuild the prepared cache.

Saves (`~/.local/share/bta-rust/saves/`) and config
(`~/.config/bta-rust/config.json`) are shared with the graphical launcher.
Prepared assets live under `$XDG_CACHE_HOME/bta-rust/v8.0.1` (default
`~/.cache/bta-rust/v8.0.1`), separate from the launcher's
`~/.local/share/BTA Rust/cache`.

## Playing and managing worlds

Use `bta-rust launcher --list-worlds` to find the instance and world names.
Importing creates a copy and leaves the original save in place.

```sh
bta-rust launcher --import-multimc "Adventure/New World" --as "My World"
bta-rust play --world "My World"
```

`--import-multimc` and `--multimc-root` are aliases for `--import-prism` and
`--prism-root`. The older flag names also work with MultiMC.

```sh
# Generated world or existing save
bta-rust play --seed 12345 --world-type overworld --render-distance 12
bta-rust play --seed 12345 --world-type winter --weather snow
bta-rust play --world "My World"

# Worlds and assets from the command line
bta-rust launcher --status
bta-rust launcher --list-worlds
bta-rust launcher --import-prism "bta.v8.0.1.mmc/New World" --as "My World"
bta-rust launcher --create "My World" --seed 12345 --world-type overworld

# Desktop entry and ~/.local/bin symlink
bta-rust install-desktop --dry-run
```

`bta-rust play --world-type` accepts short names (`flat`, `overworld`,
`winter`, `woods`, `paradise`, `nether`, ...) or full registry keys such as
`overworld.amplified`. Pass `--prism-root <dir>` to `bta-rust launcher` to
override the launcher folder for a single command, or `--json` for
machine-readable status output.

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
