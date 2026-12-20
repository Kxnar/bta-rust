"""Build the Windows executable, macOS app or Linux AppImage from locked Rust sources and a JDK 21."""
import hashlib
import os
import platform
import plistlib
import re
import sys
import urllib.request
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
LINUX = sys.platform == "linux"
MAC = sys.platform == "darwin"
OUT = ROOT / "target" / ("macos" if MAC else "linux" if LINUX else "windows")
LAUNCHER = ROOT / "launcher"


def run(*args, **kwargs):
    subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def build_launcher(**env):
    run("cargo", "build", "--manifest-path", LAUNCHER / "Cargo.toml", "--release",
        "--locked", env=dict(os.environ, **env))


def appimage(app):
    # A type 2 AppImage is the runtime followed by a SquashFS filesystem.
    # Pin the static runtime so users don't need a separate libfuse2 install.
    url = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64"
    digest = "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"
    with urllib.request.urlopen(url, timeout=60) as response:
        runtime = response.read()
    if hashlib.sha256(runtime).hexdigest() != digest:
        raise RuntimeError("Unexpected AppImage runtime checksum")
    build_launcher(BTA_LINUX_ICON=str(app / "bta-rust.png"))
    shutil.copy2(LAUNCHER / "target/release/bta-launcher", app / "AppRun")
    shutil.copy2(ROOT / "target/release/bta-rust", app / "bta-rust")
    shutil.copy2(LAUNCHER / "bta-rust.desktop", app)
    (app / ".DirIcon").symlink_to("bta-rust.png")
    for name in ("LICENSE-MIT", "LICENSE-APACHE"):
        shutil.copy2(ROOT / name, app)
    run("desktop-file-validate", app / "bta-rust.desktop")
    # The keyboard bridge isn't installed on every Wayland desktop.
    lib = app / "lib"
    lib.mkdir()
    for soname, package in [("libxkbcommon-x11.so.0", "libxkbcommon-x11-0"),
                            ("libxcb-xkb.so.1", "libxcb-xkb1")]:
        shutil.copy2(Path("/usr/lib/x86_64-linux-gnu") / soname, lib)
        shutil.copy2(Path("/usr/share/doc") / package / "copyright", lib / (package + ".copyright"))
    output = OUT / "BTA-Rust-Launcher.AppImage"
    with tempfile.TemporaryDirectory(dir=OUT) as work:
        image = Path(work) / output.name
        run("mksquashfs", app, image, "-noappend", "-all-root", "-comp", "zstd",
            "-offset", str(len(runtime)), "-no-progress")
        with image.open("r+b") as stream:
            stream.write(runtime)
        image.chmod(0o755)
        image.replace(output)
    return output


def macos(java):
    app = java.parent / "BTA Rust.app"
    binaries = app / "Contents/MacOS"
    resources = app / "Contents/Resources"
    binaries.mkdir(parents=True)
    resources.mkdir()
    java.rename(resources / "runtime")
    build_launcher()
    shutil.copy2(LAUNCHER / "target/release/bta-launcher", binaries)
    shutil.copy2(ROOT / "target/release/bta-rust", binaries)
    for name in ("LICENSE-MIT", "LICENSE-APACHE"):
        shutil.copy2(ROOT / name, resources)
    version = re.search(r'^version = "(.*)"', (LAUNCHER / "Cargo.toml").read_text(), re.M)[1]
    target, beta = version.split("-b")
    info = dict(CFBundleName="BTA Rust", CFBundleExecutable="bta-launcher",
                CFBundleIdentifier="io.github.kxnar.bta-rust", CFBundlePackageType="APPL",
                CFBundleShortVersionString=target, CFBundleVersion=beta,
                NSHighResolutionCapable=True)
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
    run("codesign", "--force", "--sign", "-", binaries / "bta-rust")
    run("codesign", "--force", "--sign", "-", app)
    output = OUT / f"BTA-Rust-Launcher-macOS-{platform.machine()}.zip"
    run("ditto", "-c", "-k", "--keepParent", app, output)
    return output


def main():
    if MAC:
        if platform.machine() not in ("arm64", "x86_64"):
            raise SystemExit("Build on Apple Silicon or Intel macOS")
    elif sys.platform not in ("linux", "win32") or platform.machine().lower() not in ("amd64", "x86_64"):
        raise SystemExit("Build on x86-64 Linux or Windows")
    OUT.mkdir(parents=True, exist_ok=True)
    jdk = Path(os.environ["JAVA_HOME"])
    # Rust embeds paths in diagnostic strings, including the builder's username.
    flags = os.environ.get("CARGO_ENCODED_RUSTFLAGS", "").split("\x1f")
    flags = [flag for flag in flags if flag]
    for path, alias in [(Path.home(), "home"), (ROOT, "bta-rust")]:
        flags.append(f"--remap-path-prefix={path}={alias}")
    os.environ["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    if MAC:
        # Use the same path remapping for tests and packaging to reuse compiled dependencies.
        run("cargo", "test", "--release", "--locked", "--manifest-path", LAUNCHER / "Cargo.toml")
    run("cargo", "build", "--release", "--locked", "--bin", "bta-rust")
    payload = OUT / "game.zip"
    with tempfile.TemporaryDirectory(dir=OUT) as work:
        java = Path(work) / "runtime"
        run(jdk / ("bin/jlink" if os.name != "nt" else "bin/jlink.exe"), "--add-modules",
            "jdk.compiler,jdk.zipfs,jdk.unsupported,java.desktop,java.management,"
            "java.naming,java.sql,java.instrument,jdk.crypto.ec,jdk.management",
            "--strip-debug", "--no-header-files", "--no-man-pages", "--output", java)
        if LINUX or MAC:
            image = macos(java) if MAC else appimage(Path(work))
            print(f"{image} ({image.stat().st_size / 1024 ** 2:.1f} MiB)")
            return
        with zipfile.ZipFile(payload, "w", zipfile.ZIP_DEFLATED) as archive:
            archive.write(ROOT / "target/release/bta-rust.exe", "bta-rust.exe")
            # The client also needs the VC runtime on a clean Windows installation.
            archive.write(java / "bin/vcruntime140.dll", "vcruntime140.dll")
            for name in ("LICENSE-MIT", "LICENSE-APACHE"):
                archive.write(ROOT / name, name)
            for path in sorted(java.rglob("*")):
                if path.is_file():
                    archive.write(path, path.relative_to(work))
    build_launcher(BTA_PAYLOAD=str(payload))
    exe = OUT / "BTA-Rust-Launcher.exe"
    shutil.copyfile(LAUNCHER / "target/release/bta-launcher.exe", exe)
    print(f"{exe} ({exe.stat().st_size / 1024 ** 2:.1f} MiB)")


if __name__ == "__main__":
    main()
