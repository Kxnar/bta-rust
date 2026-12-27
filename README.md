# bta-rust

Better than Adventure! 8.0.1 rewritten in Rust.

<img src="previews/forest.png" alt="Birch forest" width="32%"> <img src="previews/outback.png" alt="Outback" width="32%"> <img src="previews/winter.png" alt="Winter" width="32%">

## Why did flying stutter on Windows?

Chunk sections were just over 16 KB, right where the default Windows heap got slow at freeing them. [Switching to the segment heap](https://github.com/Kxnar/bta-rust/pull/44) accounted for most of the improvement.

Flying with a render distance of 24 chunks, **p99 frame time fell from 30.3 ms to 11.5 ms**. Those are medians of five runs per build, alternating two Rust release builds on an i9-10900K and RTX 2080 Super. Java wasn’t part of this comparison. Standing still at 12 chunks, peak memory went up by 24 MiB (335 to 359 MiB).

[Architecture](ARCHITECTURE.md) · [How I check parity with Java](docs/parity.md)

## Windows

**[Download BTA-Rust-Launcher.exe for Windows (64-bit)](https://github.com/Kxnar/bta-rust/releases/latest/download/BTA-Rust-Launcher.exe)**

1. Run your own copy of [Better than Adventure! 8.0.1](https://www.betterthanadventure.net/installation-guide/) once in Prism Launcher/MultiMC.
2. Open **BTA-Rust-Launcher.exe** and click **Play**. the first launch will take a little longer

## macOS

[Apple Silicon](https://github.com/Kxnar/bta-rust/releases/latest/download/BTA-Rust-Launcher-macOS-arm64.zip) · [Intel](https://github.com/Kxnar/bta-rust/releases/latest/download/BTA-Rust-Launcher-macOS-x86_64.zip)

1. Run your own copy of [Better than Adventure! 8.0.1](https://www.betterthanadventure.net/installation-guide/) once in Prism Launcher or MultiMC.
2. Unzip the download and drag **BTA Rust** to Applications. Java is included.
3. Open **BTA Rust** and click **Play**. The app is ad hoc signed and has no Apple notarization. macOS may block the first launch.

For updates, choose **Download update**, unzip the file shown in Finder and replace the app in Applications.

## Linux

1. Run your own copy of [Better than Adventure! 8.0.1](https://www.betterthanadventure.net/installation-guide/) once in Prism Launcher/MultiMC.
2. Download **[BTA-Rust-Launcher.AppImage](https://github.com/Kxnar/bta-rust/releases/latest/download/BTA-Rust-Launcher.AppImage)** for x86-64 Linux. 
3. Right-click the file, open **Properties → Permissions** and allow it to run as a program. Double-click it and select **Play**. Java included.

If the window stays black, update your Vulkan graphics driver through your distro’s software updater. 

### CLI

If you prefer to play this via CLI, follow steps 1 and 2 above, then open a terminal in the folder where you saved the AppImage. If you use MultiMC or Flatpak Prism, [set the launcher folder](docs/cli.md#launcher-folder) first.

this is my personal preference

```sh
chmod +x BTA-Rust-Launcher.AppImage
./BTA-Rust-Launcher.AppImage --appimage-extract
JAVA_HOME="$PWD/squashfs-root/runtime" ./squashfs-root/bta-rust prepare
./squashfs-root/bta-rust play
```

Next time, run just the last command from the same folder. The [CLI guide](docs/cli.md) covers updates, opening a world directly and importing Prism or MultiMC saves.

## Launcher help

If BTA Rust can't find the game or picks the wrong installation, click **Help → Choose launcher folder**. Select the MultiMC/Prism folder containing `instances` and `libraries`. In Prism, **Folders → Launcher Root** opens that folder.

Already have the launcher? Click **Check for updates**, then **Update now**.
