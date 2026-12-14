"""Build the single Windows download from locked Rust sources and a JDK 21."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "windows"
LAUNCHER = ROOT / "launcher"


def run(*args, **kwargs):
    subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    jdk = Path(os.environ["JAVA_HOME"])
    # Rust embeds paths in diagnostic strings, including the builder's username.
    flags = os.environ.get("CARGO_ENCODED_RUSTFLAGS", "").split("\x1f")
    flags = [flag for flag in flags if flag]
    for path, alias in [(Path.home(), "home"), (ROOT, "bta-rust")]:
        flags.append(f"--remap-path-prefix={path}={alias}")
    os.environ["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    run("cargo", "build", "--release", "--locked", "--bin", "bta-rust")
    payload = OUT / "game.zip"
    with tempfile.TemporaryDirectory(dir=OUT) as work:
        java = Path(work) / "runtime"
        run(jdk / "bin/jlink.exe", "--add-modules",
            "jdk.compiler,jdk.zipfs,jdk.unsupported,java.desktop,java.management,"
            "java.naming,java.sql,java.instrument,jdk.crypto.ec,jdk.management",
            "--strip-debug", "--no-header-files", "--no-man-pages", "--output", java)
        with zipfile.ZipFile(payload, "w", zipfile.ZIP_DEFLATED) as archive:
            archive.write(ROOT / "target/release/bta-rust.exe", "bta-rust.exe")
            # The client also needs the VC runtime on a clean Windows installation.
            archive.write(java / "bin/vcruntime140.dll", "vcruntime140.dll")
            for name in ("LICENSE-MIT", "LICENSE-APACHE"):
                archive.write(ROOT / name, name)
            for path in sorted(java.rglob("*")):
                if path.is_file():
                    archive.write(path, path.relative_to(work))
    env = dict(os.environ, BTA_PAYLOAD=str(payload))
    run("cargo", "build", "--manifest-path", LAUNCHER / "Cargo.toml", "--release",
        "--locked", env=env)
    exe = OUT / "BTA-Rust-Launcher.exe"
    shutil.copyfile(LAUNCHER / "target/release/bta-launcher.exe", exe)
    print(f"{exe} ({exe.stat().st_size / 1024 ** 2:.1f} MiB)")


if __name__ == "__main__":
    main()
