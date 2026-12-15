"""Select generated Debug world cameras using the pinned client's exported registry."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys

if __package__:
    from .run_parity import PINNED_JAR_SHA256
else:
    from run_parity import PINNED_JAR_SHA256


def registry():
    cache = os.getenv("XDG_CACHE_HOME") or (os.getenv("LOCALAPPDATA") if sys.platform == "win32" else None)
    root = Path(cache or Path.home() / ".cache") / "bta-rust/v8.0.1"
    folder = root / PINNED_JAR_SHA256[:16]
    if not (folder / "registry.json").is_file():
        raise ValueError(f"Run bta-rust prepare first. Missing {folder / 'registry.json'}")
    manifest = json.loads((folder / "manifest.json").read_text(encoding="utf-8"))
    if manifest["jar_sha256"] != PINNED_JAR_SHA256:
        raise ValueError("Debug block registry is not from the pinned 8.0.1 JAR")
    return json.loads((folder / "registry.json").read_text(encoding="utf-8"))


def changed_lines(root, base):
    """Read both sides of changed hunks, including enclosing Rust match arms."""
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=root, encoding="utf-8")

    rev = git("rev-parse", "--verify", "--end-of-options", f"{base}^{{commit}}").strip()
    paths = ["crates/**/*.rs", "crates/**/*.wgsl", "crates/**/*.java"]
    tracked = git("diff", "--no-renames", "--name-only", "-z", rev, "--", *paths)
    untracked = git("ls-files", "--others", "--exclude-standard", "-z", "--", *paths)
    new_files = set(untracked.split("\0"))
    for path in sorted((set(tracked.split("\0")) | new_files) - {""}):
        if "/tests/" in path or path.endswith("/tests.rs"):
            continue
        if path in new_files:
            yield path, (root / path).read_text(encoding="utf-8")
            continue
        diff = git("diff", "--no-renames", "-U0", rev, "--", path)
        hunks = re.findall(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@", diff, re.M)
        for side in (0, 2):
            spans = [(int(h[side]) - 1, int(h[side + 1] or 1)) for h in hunks if h[side + 1] != "0"]
            if not spans:
                continue
            source = git("show", f"{rev}:{path}") if not side else (root / path).read_text(encoding="utf-8")
            lines = source.splitlines()
            for start, count in spans:
                context = lines[start:start + count]
                # Walk out through successively smaller indentation levels. A change
                # inside Rail => { ... } may itself only mention UV coordinates.
                indent = len(lines[start]) - len(lines[start].lstrip())
                for i in range(start - 1, -1, -1):
                    if not indent:
                        break
                    line = lines[i]
                    if line.strip() and len(line) - len(line.lstrip()) < indent:
                        indent = len(line) - len(line.lstrip())
                        if any(key in line for key in ("=>", "fn ", "if ", "match ")):
                            context.append(line)
                yield path, "\n".join(context)


def targets(root, data, selectors, changes):
    names = {b["namespace_id"].removeprefix("minecraft:block/"): b["id"] for b in data["blocks"]}
    by_id = {v: k for k, v in names.items()}
    families = {}
    variants = {}
    for model in data["block_models"]:
        block = model["block_id"]
        families.setdefault(model["archetype"], set()).add(block)
        variants[block] = {0, *map(int, model["meta_variants"])}
    constants = (root / "crates/bta-world/src/ids.rs").read_text(encoding="utf-8")
    aliases = {k: int(v) for k, v in re.findall(r"const (\w+): u16 = (\d+);", constants)}
    selected = set()
    excluded = set()
    fallback = False
    for path, text in changes:
        ids = set()
        text = re.sub(r"//.*", "", text)
        for token in re.findall(r"\b[A-Za-z_]\w*\b", text):
            if token in aliases:
                ids.add(aliases[token])
            if token.lower() in names:
                ids.add(names[token.lower()])
        for family in re.findall(r"Archetype::(\w+)|^\s*(\w+)(?: if .*?)? =>", text, re.M):
            ids.update(families.get((family[0] or family[1]).lower(), ()))
        expressions = re.findall(r"\b(?:id|block_id)\s*(?:==|!=|,)\s*([\d |. =]+)", text)
        if re.search(r"\bmatch (?:self\.)?(?:id|block_id)\b", text):
            expressions.extend(re.findall(r"^\s*([0-9][\d |. =]*)=>", text, re.M))
        for expr in expressions:
            for lo, hi in re.findall(r"(\d+)(?:\.\.=(\d+))?", expr):
                ids.update(i for i in by_id if int(lo) <= i <= int(hi or lo))
        for helper in re.findall(r"\bfn (\w+)", text):
            for word in helper.split("_"):
                if word in families:
                    ids.update(families[word])
                elif word in names:
                    ids.add(names[word])
        if path.endswith("/mesher/fluids.rs"):
            ids.update(families["fluid"])
        if path.endswith("/mesher/tint.rs"):
            sources = {s.lower() for s in re.findall(r"TintSource::(\w+)", text)}
            ids.update(b["id"] for b in data["blocks"] if b["tint_source"] != "none"
                       and (not sources or b["tint_source"] in sources))
        if not ids and ("/mesher/" in path or "/models/" in path or path.endswith((".wgsl", "/mesh.rs"))):
            fallback = True
        for block in ids & by_id.keys():
            if by_id[block] in ("air", "wire_redstone"):
                excluded.add(by_id[block])
                continue
            selected.update((block, m) for m in variants.get(block, {0}))
    if excluded:
        print(f"No visible Debug grid entry for {sorted(excluded)}", file=sys.stderr)
    for selector in selectors:
        key, sep, meta = selector.removeprefix("minecraft:block/").partition(":")
        block = int(key) if key.isdecimal() else names.get(key)
        if block not in by_id or by_id[block] in ("air", "wire_redstone"):
            raise ValueError(f"No visible Debug grid entry for {key}")
        if sep and (not meta.isdecimal() or int(meta) > 255):
            raise ValueError(f"Expected metadata 0..255 in {selector}")
        selected.update((block, m) for m in ({int(meta)} if meta else variants.get(block, {0})))
    return [(f"{by_id[b]}_{m}", b, m) for b, m in sorted(selected)], fallback
