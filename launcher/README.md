# Building the Windows launcher

The Windows x64 launcher is a separate GPUI workspace. The main game workspace and
its Linux builds don't need GPUI. Build on Windows with stable Rust (MSVC), the
Windows SDK including fxc.exe, Python 3 and a JDK 21 with JAVA_HOME set.

From the repository root, run

```powershell
cargo test --manifest-path launcher/Cargo.toml --release --locked
python launcher/package.py
```

Give players only `target/windows/BTA-Rust.exe`. A plain Cargo launcher build
is for UI work and tests and has no game embedded. The package script uses jlink
to include the Java tools, modules and legal notices. It packages only that runtime,
the Rust client and the repository licenses. The launcher embeds the same three
screenshots as the project README. On first use it loads the original header logo
from the BTA website and caches it locally after checking the file's SHA-256.
If unavailable, the landscape alone is displayed.

## Player files

The launcher checks the saved location, Prism's usual data folder, nearby portable
copies, common installation paths and Windows registry entries. If those fail,
it checks Prism shortcuts on the desktop and Start menu, running Prism processes
(including `-d` and `--dir`), then the client file in Downloads. It skips whole-drive
searches and never reads Prism account files. Only the pinned 8.0.1 SHA-256 is accepted.

**Help → Choose Prism folder** accepts the data folder, its libraries or instances
folder, or a Prism instance. **Choose file** still accepts a standalone client JAR.
After setup succeeds, the choice is saved in `client.txt`. A missing or outdated
choice triggers discovery again. The launcher passes the selected data directory
to both child processes through `BTA_PRISM_ROOT` so sounds and worlds come from
the same installation. Each nonstandard root gets a separate prepared cache.

Extracted binaries, preparation cache and logs live under %LOCALAPPDATA%\BTA Rust.
The client continues to use %APPDATA%\bta-rust for saves and configuration.
When testing, start the packaged executable from a writable folder with spaces,
check Help, switch backgrounds, check updates and use Play twice. On a clean
profile check the missing installation prompt before adding Prism. Verify the
game reaches its title screen without a system JDK. Never use a player's world
for smoke tests.

## Releases

The Windows download workflow runs after CI succeeds for a push to main. A manual
run on main also builds a release. A job skips publication if main has moved on.
The Windows job has read-only permissions. A separate release job publishes
the executable under windows-<run number>. Keep the workflow identity, tag
format, repository and asset name stable. Local packages use build zero.

The launcher checks the public GitHub latest release when opened. Play works
offline. Only a newer numbered build with the expected asset, byte count and
GitHub SHA-256 digest can be installed. The download uses that exact tag, even
if a later version ships during the download. GitHub and the release workflow
are trusted. A checksum isn't an independent publisher signature. The current
build is unsigned. To roll back a bad release, revert the change on main and
publish a higher build number.

To verify a live update, put an older release in a writable test directory,
click Update now, compare the new file's SHA-256 with the latest GitHub asset
and check that the reopened launcher no longer offers that update.
