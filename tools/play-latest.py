#!/usr/bin/env python3
"""Download the latest BTA Rust Linux release and open the title screen."""
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
from urllib.request import urlopen

LATEST = "https://api.github.com/repos/Kxnar/bta-rust/releases/latest"
IMAGE = "BTA-Rust-Launcher.AppImage"


def main():
    if sys.platform != "linux" or platform.machine() != "x86_64":
        sys.exit("This release requires x86-64 Linux.")

    with urlopen(LATEST, timeout=20) as response:
        release = json.load(response)
    asset = next((a for a in release["assets"] if a["name"] == IMAGE), None)
    if not asset or not asset.get("digest"):
        sys.exit("The latest release is missing the Linux AppImage or its checksum.")

    cache = Path(os.getenv("XDG_CACHE_HOME") or Path.home() / ".cache").resolve()
    releases = cache / "bta-rust" / "releases"
    releases.mkdir(parents=True, exist_ok=True)
    root = releases / str(int(asset["id"]))
    game = root / "bta-rust"
    print("BTA Rust", release["tag_name"], flush=True)
    if not root.exists():
        print("Downloading and verifying", IMAGE, flush=True)
        with tempfile.TemporaryDirectory(dir=releases) as tmp:
            image = Path(tmp) / IMAGE
            digest = hashlib.sha256()
            with urlopen(asset["browser_download_url"], timeout=60) as src, image.open("wb") as dst:
                while chunk := src.read(1024 * 1024):
                    digest.update(chunk)
                    dst.write(chunk)
            if "sha256:" + digest.hexdigest() != asset["digest"]:
                sys.exit("AppImage checksum mismatch. Download discarded.")
            image.chmod(0o700)
            subprocess.run([image, "--appimage-extract"], cwd=tmp,
                           stdout=subprocess.DEVNULL, check=True)
            (Path(tmp) / "squashfs-root").rename(root)

    os.environ["JAVA_HOME"] = str(root / "runtime")
    subprocess.run([game, "prepare"], check=True)
    os.execl(str(game), "bta-rust", "play")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"Could not launch BTA Rust. {error}")
