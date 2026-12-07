#!/usr/bin/env python3
"""Run the repository's public-tree, Rust, and optional Java parity checks."""

import argparse
from pathlib import Path
import shlex
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fix", action="store_true", help="apply cargo fmt before checking")
    parser.add_argument("--parity", action="store_true", help="also run Java/Rust differential parity")
    args = parser.parse_args()
    checks = [
        ("Public tree", [sys.executable, "tools/check_public_tree.py"]),
        ("Rust format", ["cargo", "fmt", "--all", "--", "--check"]),
        ("Clippy", ["cargo", "clippy", "--workspace", "--all-targets"]),
        ("Rust tests", ["cargo", "test", "--workspace"]),
    ]
    if args.fix:
        checks.insert(1, ("Format fix", ["cargo", "fmt", "--all"]))
    if args.parity:
        checks.append(("Parity", [sys.executable, "tools/parity/run_parity.py"]))

    results = []
    for name, command in checks:
        print(f"\n{shlex.join(command)}", flush=True)
        try:
            status = subprocess.run(command, cwd=ROOT).returncode
        except OSError as error:
            print(error, file=sys.stderr, flush=True)
            status = 1
        results.append((name, status))
    if not args.parity:
        results.append(("Parity", None))

    print(f"\n{'Check':<16} Result")
    print(f"{'-----':<16} ------")
    for name, status in results:
        result = "SKIP" if status is None else "PASS" if status == 0 else f"FAIL ({status})"
        print(f"{name:<16} {result}")
    return int(any(status for _, status in results))


if __name__ == "__main__":
    sys.exit(main())
