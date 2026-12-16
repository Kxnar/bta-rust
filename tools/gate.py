#!/usr/bin/env python3
"""Run repository checks, with optional Java parity and Debug World checks."""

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
    slow_tests = [
        "cargo", "test", "--workspace", "--",
        "--ignored", "--skip", "every_java_fixture_matches",
        "--skip", "overlay_of_real_cache_loads",
    ]
    print(f"\n{shlex.join(slow_tests)}", flush=True)
    results.append(("Slow Rust parity", subprocess.run(slow_tests, cwd=ROOT).returncode))
    for name, script, args in [
        ("Full Java parity", "run_parity.py", ["--suite", "full"]),
        ("Gameplay + HUD", "run_replay.py", []),
    ]:
        command = [sys.executable, f"tools/parity/{script}", "--jar", str(jar), "--probe-bin", probe, *args]
        print(f"\n{shlex.join(command)}", flush=True)
        results.append((name, subprocess.run(command, cwd=ROOT).returncode))
    command = [sys.executable, "tools/parity/run_catalog.py", "--probe-bin", probe]
    print(f"\n{shlex.join(command)}", flush=True)
    results.append(("Block and item catalog", subprocess.run(command, cwd=ROOT).returncode))
    command = [
        sys.executable, "tools/parity/run_visual_parity.py", "--jar", str(jar),
        "--rust-bin", probe, "--changed-blocks", "--render-distance", "3", "--min-ssim", "0.99",
    ]
    print(f"\n{shlex.join(command)}", flush=True)
    status = subprocess.run(command, cwd=ROOT).returncode
    results.append(("Block visuals", None if status == 77 else status))
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fix", action="store_true", help="apply cargo fmt before checking")
    parser.add_argument("--parity", action="store_true", help="also run Java/Rust differential parity")
    parser.add_argument("--debug-fixture", type=Path, help="run the BTA Debug World checks with this fixture directory")
    parser.add_argument("--debug-only", action="store_true", help="run only the Debug World checks")
    args = parser.parse_args()
    if args.debug_only and (args.debug_fixture is None or args.fix or args.parity):
        parser.error("--debug-only requires --debug-fixture and cannot be combined with --fix or --parity")

    checks = []
    if not args.debug_only:
        checks.extend([
            ("Public tree", [sys.executable, "tools/check_public_tree.py"]),
            ("Rust format", ["cargo", "fmt", "--all", "--", "--check"]),
            ("Clippy", ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]),
            ("Rust tests", ["cargo", "test", "--workspace"]),
        ])
        if args.fix:
            checks.insert(1, ("Format fix", ["cargo", "fmt", "--all"]))

    if args.debug_fixture is not None:
        fixture = args.debug_fixture.expanduser().resolve()
        if not fixture.is_dir():
            parser.error(f"Debug World fixture directory does not exist: {fixture}")
        checks.extend([
            ("Debug save", [
                "cargo", "run", "-p", "bta-world", "--example", "check_debug_world", "--", str(fixture),
            ]),
            ("Debug replay", [
                "cargo", "run", "-p", "bta-game", "--bin", "bta-rust", "--", "play",
                "--scenario", "scenarios/debug_gallery_roundtrip.json",
                "--world", str(fixture / "BTA Debug Gallery"), "--fallback-registry",
            ]),
        ])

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
    elif not args.debug_only:
        results.append(("Parity", None))
    if args.debug_fixture is None:
        results.append(("Debug World", None))

    print(f"\n{'Check':<16} Result")
    print(f"{'-----':<16} ------")
    for name, status in results:
        result = "SKIP" if status is None else "PASS" if status == 0 else f"FAIL ({status})"
        print(f"{name:<16} {result}")
    return int(any(status for _, status in results))


if __name__ == "__main__":
    sys.exit(main())
