#!/usr/bin/env python3
"""Run the repository's public-tree, Rust, and optional Java parity checks."""

import argparse
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def parity_checks():
    from parity import run_parity as oracle

    jar = Path(os.environ.get("BTA_JAR") or oracle.DEFAULT_JAR).expanduser().resolve()
    try:
        oracle.verify_jar(jar)
        saves = oracle.PRISM / "instances/bta.v8.0.1.mmc/minecraft/saves"
        for fixture in (oracle.DEFAULT_REGION, saves / "flat test/level.dat", saves / "New World/level.dat"):
            if not fixture.is_file():
                raise FileNotFoundError(f"Missing required save fixture {fixture}")
        command = ["cargo", "build", "--locked", "-p", "bta-game", "--bin", "bta-rust",
                   "--message-format=json-render-diagnostics"]
        print(f"\n{shlex.join(command)}", flush=True)
        build = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, text=True, check=True)
        artifacts = [json.loads(line) for line in build.stdout.splitlines()]
        probe = next((a["executable"] for a in artifacts if a.get("executable")
                      and a.get("target", {}).get("name") == "bta-rust"), None)
        if not probe:
            raise RuntimeError("Cargo did not report the bta-rust executable")
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"FAIL parity prerequisites: {error}", file=sys.stderr)
        return [("Parity prerequisites", 1)]
    results = []
    for name, script, args in [
        ("Full Java parity", "run_parity.py", ["--suite", "full"]),
        ("Gameplay + HUD", "run_replay.py", []),
    ]:
        command = [sys.executable, f"tools/parity/{script}", "--jar", str(jar), "--probe-bin", probe, *args]
        print(f"\n{shlex.join(command)}", flush=True)
        results.append((name, subprocess.run(command, cwd=ROOT).returncode))
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fix", action="store_true", help="apply cargo fmt before checking")
    parser.add_argument("--parity", action="store_true", help="also run Java/Rust differential parity")
    args = parser.parse_args()
    checks = [
        ("Public tree", [sys.executable, "tools/check_public_tree.py"]),
        ("Rust format", ["cargo", "fmt", "--all", "--", "--check"]),
        ("Clippy", ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]),
        ("Rust tests", ["cargo", "test", "--workspace"]),
    ]
    if args.fix:
        checks.insert(1, ("Format fix", ["cargo", "fmt", "--all"]))

    results = []
    for name, command in checks:
        print(f"\n{shlex.join(command)}", flush=True)
        try:
            status = subprocess.run(command, cwd=ROOT).returncode
        except OSError as error:
            print(error, file=sys.stderr, flush=True)
            status = 1
        results.append((name, status))
    if args.parity:
        results.extend(parity_checks())
    else:
        results.append(("Parity", None))

    print(f"\n{'Check':<16} Result")
    print(f"{'-----':<16} ------")
    for name, status in results:
        result = "SKIP" if status is None else "PASS" if status == 0 else f"FAIL ({status})"
        print(f"{name:<16} {result}")
    return int(any(status for _, status in results))


if __name__ == "__main__":
    sys.exit(main())
