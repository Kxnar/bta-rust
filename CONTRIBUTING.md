# Contributing to BTA Rust

You can help just by playing. If something feels off, tell us what you were
doing when it happened. You don't need to figure out the cause.

- [Playtest and report a bug](#playtest-and-report-a-bug)
- [Build the client on Windows or Linux](#build-the-client)
- [Find the relevant code](ARCHITECTURE.md)
- [Run checks](#checks) and [open a pull request](#pull-requests)

## Playtest and report a bug

Follow the setup instructions for [Windows](README.md#windows) or [Linux](README.md#linux).
Start a fresh world or use a disposable copy of a save. To be safe, keep a separate backup
of any world you care about. However, it should not be possible for any of your worlds to be affected in the first place.

**Please report Rust client bugs on [GitHub](https://github.com/Kxnar/bta-rust/issues).**

This can be done by clicking the bug icon in the menu.

Search for the problem first. If someone has already reported it, add any new
details there. Otherwise, [open an issue](https://github.com/Kxnar/bta-rust/issues/new)
for each separate problem. A title like "Furnace loses its contents after I
save and reopen the world" gives someone a specific test to try, reproduce, and diagnose the issue to be able to write a patch.

Copy whatever parts of this template you're bothered to fill in. Honestly, most bugs here are things that are very easy to reproduce, and won't require much description. More obscure bugs will need this template.

```text
BTA Rust version or commit:
Operating system:
What I did, step by step:
Expected outcome:
What happened instead:
How often it happens:
```

- **World bugs** — Include the seed, world type, coordinates and whether you
  created the world in Rust or imported it. If you tried the same steps in
  Java BTA! 8.0.1, tell us what happened there.
- **Low FPS or stutters** — Include your CPU, GPU, RAM, resolution, render
  distance, VSync and FPS limit. Does it happen while standing still, exploring
  new terrain or both? For a Java comparison, use the same location, camera
  direction and settings in both clients. (If youre bothered lol)
- **Crashes or visual glitches** — A screenshot, short clip or relevant error
  message helps. Remove personal information from logs and screenshots before
  posting.

If you want to fix a bug, try reproducing it first. A comment with shorter
steps to reproduce it is useful even if you don't end up submitting code.

## RULES, MUST FOLLOW

- **No proprietary files.** Do not commit Mojang or BTA! assets, JARs, saves,
  sounds, textures or decompiled source. Everything the game needs at runtime is
  extracted from the user's own copy by `bta-rust prepare`.
  `tools/check_public_tree.py` rejects the obvious file types, but it cannot
  catch pasted code, so this is on reviewers too.
- **Match Java BTA 8.0.1.** Check the implementation in your own
  `bta-client-v8.0.1-client.jar` and observe what the Java client does before
  changing behavior or presentation. The pinned build takes precedence over
  documentation. Discuss approximations, new features or UI changes before
  implementing them. See the [parity guide](docs/parity.md).
- **No lint suppressions.** The workspace builds with `-D warnings` and has
  `unreachable_pub` enabled. Remove dead code and narrow visibility
  instead of adding `#[allow(...)]`.

## Build the client

For either platform, install Rust 1.90 or newer, a Vulkan driver and a JDK
17 or newer with both `java` and `javac` on your PATH. You'll need your own
copy of BTA 8.0.1. Run it once in Prism Launcher before preparing assets.
Run the commands below from the repository root.

### Windows

Use the Rust MSVC toolchain and Visual Studio Build Tools with **Desktop
development with C++** and a Windows SDK. In PowerShell, replace the example
path with your client JAR, Prism instance directory or `.mmc.zip` file.

```powershell
cargo build --locked -p bta-game
.\target\debug\bta-rust.exe prepare --source 'C:\path\to\bta-client-v8.0.1-client.jar'
.\target\debug\bta-rust.exe play
```

### Linux

Install `pkg-config` and the ALSA development headers (`libasound2-dev` on
Debian/Ubuntu or `alsa-lib` on Arch). If automatic Prism discovery fails,
pass `--source` to `prepare` with the path to your client JAR or instance.

```sh
cargo build --locked -p bta-game
target/debug/bta-rust prepare
target/debug/bta-rust play
```

See the [command line guide](docs/cli.md) for world imports, headless runs,
scenarios and benchmarks.

## Checks

Use Python 3.11 or newer. On Windows, substitute `python` for `python3` and
add `.exe` to the Rust binary paths below.

```sh
python3 tools/gate.py
```

This checks the public tree, formatting, Clippy with warnings denied and
workspace tests. Use `--fix` to format first. CI runs these checks, but a
passing CI run doesn't establish that the client matches Java.

For world generation, simulation, rendering or UI changes, run
`python3 tools/gate.py --parity` with the pinned JAR and disposable copies of
the required Prism saves. If you lack the fixtures, run the relevant individual
comparisons and mention any gaps in your pull request. See the
[parity guide](docs/parity.md) for commands and screenshot comparisons.

## Code style

- Run `cargo fmt`, keep visibility narrow and explain any non-obvious Java behavior.
- Extend existing tests where possible and avoid duplicating Java parity probes.
- Mark slow JVM, headless Vulkan, cold JAR preparation and local Prism save
  tests with `#[ignore]` so the parity gate runs them separately.

## Pull requests

- Link the issue if there is one. Describe how to reproduce the bug, what Java
  8.0.1 does and what changed in Rust.
- Keep each pull request to one topic. Separate refactors from behavior fixes.
- List the checks you ran, their results and anything you couldn't verify.
  Include before and after screenshots or scores for visual work. For speed
  improvements, give the hardware, settings and repeatable steps you used.
- Review and test the whole diff, including any code generated with AI tools.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

Minecraft is a trademark of Mojang Studios. Better than Adventure! is developed
by its own team. This project is not affiliated with either.
