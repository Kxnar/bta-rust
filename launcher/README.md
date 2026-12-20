# Building the desktop launcher

The launcher has its own GPUI workspace. Build on the target OS with stable
Rust, Python 3 and a JDK 21 with JAVA_HOME set. Windows x64 requires MSVC and
the Windows SDK with fxc.exe. On Ubuntu x86-64 install the build dependencies
listed in the [Linux job](../.github/workflows/windows.yml).

From the repository root, run

```powershell
cargo test --manifest-path launcher/Cargo.toml --release --locked
python launcher/package.py
```

Use `python3` on Linux and macOS. Distribute `target/windows/BTA-Rust-Launcher.exe`,
`target/linux/BTA-Rust-Launcher.AppImage` or the matching ZIP under `target/macos/`. A plain Cargo build is for UI work
and tests. The package script includes the game and uses jlink to bundle the Java
tools, modules and legal notices. The Linux build verifies the pinned AppImage
runtime and includes the X11 keyboard bridge. All launchers embed nine landscapes.
On first use the launcher loads the original header logo
from the BTA website and caches it locally after checking the file's SHA-256.
If unavailable, the landscape alone is displayed.

## Player files

The launcher checks the saved location, Prism and MultiMC data folders and nearby portable
copies. Linux also checks the [Flatpak data folder](https://prismlauncher.org/wiki/getting-started/data-location/).
Windows checks common installation paths and registry entries. If those fail,
it checks Prism shortcuts on the desktop and Start menu, running Prism processes
(including `-d` and `--dir`), then the client file in Downloads. It skips whole-drive
searches and never reads Prism account files.

The launcher checks the SHA-256 of the 8.0.1 shared client or the MultiMC
pack's `instances/<name>/jarmods/bta.jar`. The latter needs the instance's
`patches` and the launcher's downloaded libraries.

**Help → Choose launcher folder** accepts the data folder, its libraries or instances
folder, or a Prism or MultiMC instance. **Choose file** still accepts a standalone client JAR.
After setup succeeds, the choice is saved in `client.txt`. A missing or outdated
choice triggers discovery again. The launcher passes the selected data directory
to both child processes through `BTA_PRISM_ROOT` so sounds and worlds come from
the same installation. Each nonstandard root gets a separate prepared cache.

On Windows, extracted binaries, preparation cache and logs live under %LOCALAPPDATA%\BTA Rust.
The Windows client continues to use %APPDATA%\bta-rust for saves and configuration.
On Linux the launcher stores logs, cache and the saved choice under
`$XDG_DATA_HOME/BTA Rust` (normally `~/.local/share/BTA Rust`). The game and
Java run from the AppImage. Closing the launcher during play minimises it so the
mount stays available. The optional applications menu entry points to the current
AppImage. Run **Help → Add to applications menu** again after moving it.

When testing, start the packaged executable from a writable folder with spaces,
check Help, switch backgrounds, check updates and use Play twice. On a clean
profile check the missing installation prompt before adding Prism. Verify the
game reaches its title screen without a system JDK. Never use a player's world
for smoke tests.

## Releases

Public releases use **`v<target>-b<n>`** (for example `v8.0.1-b12`) as both the
Git tag and the GitHub release tag. The target comes from `BTA_TARGET_VERSION`
in bta-core, and both Cargo manifests (`Cargo.toml` and `launcher/Cargo.toml`)
and lockfiles use the matching SemVer version (`8.0.1-b12`). For the next beta,
bump `-b12` to `-b13` in both manifests and lockfiles. Keep the newest beta on
GitHub Latest so existing launchers can see it.

In GitHub Actions, open **Desktop downloads → Run workflow** on main. Enter a short
release title and player-facing changes in Markdown. Pushes run CI only. The
read-only build jobs test the Windows, Linux and macOS packages. The publish job requires
successful push CI for the selected commit and skips it if main has moved on.

On macOS, build natively with Xcode and a matching JDK 21 using `python3 launcher/package.py`. The launcher reveals verified updates in Finder for manual replacement.

The launcher checks the public GitHub latest release when opened. Play works
offline. Only a newer `vX.Y.Z-bN` tag with the matching platform asset,
byte count and GitHub SHA-256 digest can be installed. The download uses
that exact tag, even if a later version ships during the download. GitHub and
the release workflow are trusted. A checksum isn't an independent publisher
signature. The current build is unsigned. To roll back a bad release, revert the
change on main and publish a higher `-bN` version.

To verify a live update, put an older release in a writable test directory,
click Update now, compare the new file's SHA-256 with the latest GitHub asset
and check that the reopened launcher no longer offers that update.
