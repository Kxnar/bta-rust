#!/usr/bin/env python3
"""Public tree hygiene check: ensures no proprietary Mojang/BTA artifacts leak into git."""
import subprocess
import sys
from pathlib import Path

FORBIDDEN_EXTS = {
    ".jar", ".mcr", ".mca", ".dat", ".dat_old", ".ogg", ".wav", ".mus",
    ".zip", ".class", ".png", ".jpg", ".jpeg", ".tga",
}
# Rendered screenshots in the README and launcher gallery.
ALLOWED_PATHS = {
    "previews/forest.png",
    "previews/outback.png",
    "previews/winter.png",
    "previews/sunset.png",
    "previews/taiga.png",
    "previews/desert.png",
    "previews/marsh.png",
    "previews/highlands.png",
    "previews/canopy.png",
}

def main() -> int:
    root = Path(__file__).resolve().parent.parent
    out = subprocess.check_output(["git", "ls-files"], cwd=root, text=True)
    violations = []
    for rel in out.splitlines():
        p = Path(rel)
        if rel in ALLOWED_PATHS:
            continue
        if p.suffix.lower() in FORBIDDEN_EXTS:
            violations.append(f"Forbidden binary/asset extension tracked in git: {rel}")
        if "assets/minecraft" in rel or "jarmods/" in rel:
            violations.append(f"Forbidden game asset path tracked in git: {rel}")
    if violations:
        for v in violations:
            print(f"ERROR: {v}", file=sys.stderr)
        return 1
    print(f"OK: {len(out.splitlines())} tracked files checked, 0 proprietary asset leaks.")
    return 0

if __name__ == "__main__":
    sys.exit(main())
