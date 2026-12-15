# bta-rust

Better than Adventure! 8.0.1 rewritten in Rust.

<img src="previews/forest.png" alt="Birch forest" width="32%"> <img src="previews/outback.png" alt="Outback" width="32%"> <img src="previews/winter.png" alt="Winter" width="32%">

## Windows

**[Download BTA-Rust-Launcher.exe for Windows (64-bit)](https://github.com/Kxnar/bta-rust/releases/latest/download/BTA-Rust-Launcher.exe)**

1. Run your own copy of [Better than Adventure! 8.0.1](https://www.betterthanadventure.net/installation-guide/) once in Prism Launcher or MultiMC.
2. Open **BTA-Rust-Launcher.exe** and click **Play**. The first launch takes a little longer.

## Linux

1. Run your own copy of [Better than Adventure! 8.0.1](https://www.betterthanadventure.net/installation-guide/) once in Prism Launcher or MultiMC.
2. Download **[BTA-Rust-Launcher.AppImage](https://github.com/Kxnar/bta-rust/releases/latest/download/BTA-Rust-Launcher.AppImage)** for x86-64 Linux. Save it somewhere you can keep it, such as **Home → Applications**.
3. Right-click the file, open **Properties → Permissions** and allow it to run as a program. Double-click it and select **Play**. Java is included.

For a shortcut, open **Help → Add to applications menu**. If you move the AppImage, repeat that step from its new location.

If the window stays black, update your Vulkan graphics driver through your distribution’s software updater. In a Linux VM, the launcher drew correctly with Mesa 25.0.7 but showed a black window with Mesa 22.3.6 software rendering.

### CLI

I actually prefer just using a CLI, so for this follow steps 1 and 2 above, then open a terminal in the folder where you saved the AppImage. If you use MultiMC or Flatpak Prism, [set the launcher folder](docs/cli.md#launcher-folder) first.

```sh
chmod +x BTA-Rust-Launcher.AppImage
./BTA-Rust-Launcher.AppImage --appimage-extract
JAVA_HOME="$PWD/squashfs-root/runtime" ./squashfs-root/bta-rust prepare
./squashfs-root/bta-rust play
```

Next time, run just the last command from the same folder. The [CLI guide](docs/cli.md) covers updates, opening a world directly and importing Prism or MultiMC saves.

## Launcher help

If BTA Rust can't find the game or picks the wrong installation, open **Help → Choose launcher folder**. Select the MultiMC or Prism folder containing `instances` and `libraries`. In Prism, **Folders → Launcher Root** opens that folder.

Click either side of the screenshot or use the left and right arrow keys to browse the gallery.

Already have the launcher? Click **Check for updates**, then **Update now**.
