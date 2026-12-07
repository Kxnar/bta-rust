#!/usr/bin/env python3
"""Run BTA 8.0.1's headless Java oracle and compare it against a Rust probe."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "tools/parity/java/BtaOracle.java"
OUTPUT = ROOT / "target/oracle"
PRISM = Path.home() / ".local/share/PrismLauncher"
DEFAULT_JAR = PRISM / "libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar"
DEFAULT_REGION = PRISM / "instances/bta.v8.0.1.mmc/minecraft/saves/New World/dimensions/0/region/r.0.2.mcr"
DEFAULT_PROBE = ROOT / "target/debug/bta-rust"
CORE_SUITES = ("rng", "noise", "chunk-gen", "lightmap", "save")
EXTENDED_SUITES = ("decorated", "world-types", "atmosphere", "registry")
SUITES = (*CORE_SUITES, *EXTENDED_SUITES)


class ParityError(RuntimeError):
    pass


PINNED_JAR_SHA256 = "389f042bfd5c02f2bb282303a679a2371e6d6d8c80c6d7afec0a9f48c749b982"


def verify_jar(jar):
    with jar.open("rb") as f:
        actual = hashlib.file_digest(f, "sha256").hexdigest()
    if actual != PINNED_JAR_SHA256:
        raise ParityError(f"{jar}: expected BTA 8.0.1 SHA-256 {PINNED_JAR_SHA256}, got {actual}")


def compile_oracle(jar):
    fingerprint = hashlib.sha256(SOURCE.read_bytes())
    with jar.open("rb") as contents:
        fingerprint.update(hashlib.file_digest(contents, "sha256").digest())
    classes = OUTPUT / fingerprint.hexdigest()
    if not classes.is_dir():
        with tempfile.TemporaryDirectory(dir=OUTPUT, prefix="compile-") as temporary:
            staged = Path(temporary) / "classes"
            staged.mkdir()
            subprocess.run(
                ["javac", "--release", "17", "-cp", str(jar), "-d", str(staged), str(SOURCE)],
                cwd=ROOT, check=True,
            )
            try:
                staged.rename(classes)
            except OSError:
                # Another invocation can publish the same completed compilation.
                if not classes.is_dir():
                    raise
    return classes


def fixtures(suite, region, coords):
    cases = {
        "rng": [
            ("rng", "0", "16"),
            ("rng", "-123456789", "16"),
            ("rng", "9223372036854775807", "16"),
        ],
        "noise": [("noise", "0"), ("noise", "-123456789")],
        "chunk-gen": [
            ("chunk-gen", world, "0", cx, cz)
            for world in ("overworld.default", "overworld.extended", "flat")
            for cx, cz in (("0", "0"), ("-1", "-1"))
        ],
        "lightmap": [
            ("lightmap", "4", "0.65", "0.25", colorized)
            for colorized in ("false", "true")
        ],
        "save": [("chunk-read", str(region), *map(str, coords))],
        "decorated": [
            # Gravel collapses open a shore cave, sand falls under a shallow lake.
            ("chunk-decorated", "overworld.default", "-3466288933364392451", "-5", "2"),
            ("chunk-decorated", "overworld.default", "-3466288933364392451", "0", "2"),
            ("chunk-decorated", "overworld.default", "12345", "6", "-38"),
            ("chunk-decorated", "overworld.default", "12345", "6", "-37"),
            ("chunk-decorated", "overworld.default", "12345", "7", "-38"),
            ("chunk-decorated", "nether.default", "12345", "0", "0"),
            ("chunk-decorated", "nether.beta_173", "12345", "0", "0"),
        ],
        "world-types": [
            ("chunk-gen-real", world, "12345", "0", "0")
            for world in (
                "nether.default",
                "nether.beta_173",
                "overworld.floating",
                "overworld.hell",
                "overworld.winter",
                "overworld.woods",
                "overworld.paradise",
                "overworld.inland",
                "overworld.amplified",
                "overworld.retro",
                "empty",
            )
        ],
        "atmosphere": [
            ("atmosphere", "overworld.default", "12345", "6000", "100.5", "72.0", "-600.5"),
            ("atmosphere", "overworld.default", "12345", "12100", "100.5", "72.0", "-600.5"),
            ("atmosphere", "flat", "0", "6000", "0.5", "11.0", "0.5"),
            ("atmosphere", "overworld.extended", "12345", "6000", "0.5", "80.0", "0.5"),
            ("atmosphere", "overworld.floating", "12345", "6000", "0.5", "80.0", "0.5"),
            ("atmosphere", "overworld.hell", "12345", "6000", "0.5", "80.0", "0.5"),
            ("atmosphere", "overworld.winter", "12345", "6000", "0.5", "80.0", "0.5"),
            ("atmosphere", "nether.default", "12345", "6000", "0.5", "100.0", "0.5"),
        ],
        "registry": [("registry-summary",)],
    }
    if suite == "all":
        groups = CORE_SUITES
    elif suite == "full":
        groups = SUITES
    elif suite == "extended":
        groups = EXTENDED_SUITES
    else:
        groups = (suite,)
    for group in groups:
        yield from cases[group]


def parse_number(value):
    number = float(value)
    if not math.isfinite(number):
        raise ValueError(f"non-finite JSON number {value}")
    return number


def reject_constant(value):
    raise ValueError(f"invalid JSON constant {value}")


def unique_fields(pairs):
    fields = {}
    for name, value in pairs:
        if name in fields:
            raise ValueError(f"duplicate JSON field {name!r}")
        fields[name] = value
    return fields


def read_json(command, cwd, env=None):
    try:
        run = subprocess.run(
            command, cwd=cwd, env=env, capture_output=True, text=True, timeout=120,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise ParityError(f"{shlex.join(command)}: {error}") from error
    if run.returncode:
        detail = run.stderr.strip() or run.stdout.strip()
        raise ParityError(f"{shlex.join(command)} exited {run.returncode}\n{detail}")
    try:
        result = json.loads(run.stdout, parse_constant=reject_constant,
                            parse_float=parse_number, object_pairs_hook=unique_fields)
        if not isinstance(result, dict):
            raise ValueError("expected a JSON object")
        return result
    except ValueError as error:
        raise ParityError(
            f"{shlex.join(command)} returned invalid JSON: {error}\n"
            f"stdout: {run.stdout[:500]!r}\nstderr: {run.stderr[:1000]}"
        ) from error


def location(path, oracle):
    label = "$"
    for part in path:
        if isinstance(part, int):
            label += f"[{part}]"
        elif part.isidentifier():
            label += f".{part}"
        else:
            label += f"[{part!r}]"

    if len(path) < 2:
        return label
    field, index = path[0], path[1]
    if field == "sample_columns" and len(path) == 3:
        return f"{label} (x,z={index}, y={path[2]})"
    if not isinstance(index, int):
        return label
    if field == "height_map":
        return f"{label} (x={index % 16}, z={index // 16})"
    if field in ("temperature_map", "humidity_map"):
        return f"{label} (x={index // 16}, z={index % 16})"
    if field == "blocks_0_0":
        return f"{label} (x=0, y={index}, z=0)"
    if field == "rgb":
        cell = f"sky={index}"
        if len(path) >= 3:
            cell += f", block={path[2]}"
        if len(path) == 4:
            cell += f", channel={'RGB'[path[3]]}"
        return f"{label} ({cell})"
    if field == "samples" and 0 <= index < len(oracle["samples"]):
        sample = oracle["samples"][index]
        if all(axis in sample for axis in "xyz"):
            coords = ", ".join(f"{axis}={sample[axis]}" for axis in "xyz")
            return f"{label} ({coords})"
    return label


def first_difference(java, rust, path=()):
    # JSON numbers share a type. Keep bool distinct and preserve integer precision.
    if type(java) is not type(rust) and not (
        type(java) in (int, float) and type(rust) in (int, float)
    ):
        return path, f"Java {java!r}, Rust {rust!r} (different JSON types)"
    if isinstance(java, dict):
        for key, expected in java.items():
            if key not in rust:
                return (*path, key), f"Java {expected!r}, Rust field missing"
            difference = first_difference(expected, rust[key], (*path, key))
            if difference is not None:
                return difference
        for key in sorted(rust.keys() - java.keys()):
            return (*path, key), f"Java field missing, Rust {rust[key]!r}"
    elif isinstance(java, list):
        for index, (expected, actual) in enumerate(zip(java, rust)):
            difference = first_difference(expected, actual, (*path, index))
            if difference is not None:
                return difference
        if len(java) != len(rust):
            return path, f"Java length {len(java)}, Rust length {len(rust)}"
    elif java != rust:
        return path, f"Java {java!r}, Rust {rust!r}"
    return None


def run_suite(args):
    jar = args.jar.expanduser().resolve()
    if not jar.is_file():
        raise ParityError(f"BTA JAR not found: {jar}. Set --jar or BTA_JAR.")
    verify_jar(jar)
    probe = args.probe_bin.expanduser().resolve()
    if not args.oracle_only and not (probe.is_file() and os.access(probe, os.X_OK)):
        raise ParityError(f"Rust probe executable unavailable: {probe}. Set --probe-bin.")

    OUTPUT.mkdir(parents=True, exist_ok=True)
    classes = compile_oracle(jar)
    java = ["java", "-Djava.awt.headless=true", "-cp", os.pathsep.join(map(str, (classes, jar))), "BtaOracle"]
    env = dict(os.environ)
    env.pop("DISPLAY", None)
    env.pop("WAYLAND_DISPLAY", None)
    region = args.region.expanduser().resolve()
    smoke = []

    # BTA can emit logs in its working directory. Keep those artifacts and the save copy isolated.
    with tempfile.TemporaryDirectory(dir=OUTPUT, prefix="run-") as temporary:
        cwd = Path(temporary)
        cases = list(fixtures(args.suite, region, args.save_chunk))
        passed = compared = 0
        for case in cases:
            label = shlex.join(case)
            try:
                if case[0] == "chunk-read":
                    snapshot = cwd / region.name
                    shutil.copyfile(region, snapshot)
                    case = (case[0], str(snapshot), *case[2:])
                expected = read_json([*java, *case], cwd, env)
                if args.oracle_only:
                    smoke.append({"command": label, "result": expected})
                    print(f"PASS Java  {label}", flush=True)
                    continue
                actual = read_json([str(probe), "probe", *case], ROOT)
            except (ParityError, OSError) as exc:
                raise ParityError(f"{label}: {compared}/{len(cases)} comparisons executed before error: {exc}") from exc
            compared += 1
            difference = first_difference(expected, actual)
            if difference is not None:
                path, values = difference
                print(f"FAIL {label}: {location(path, expected)}: {values}", file=sys.stderr)
                continue
            passed += 1
            print(f"PASS Match {label}", flush=True)

        if not args.oracle_only:
            print(f"{compared}/{len(cases)} live Java/Rust comparisons executed ({args.suite}): {passed} passed, {compared - passed} failed")
            return int(passed != len(cases))
        if args.oracle_only:
            staged = cwd / "smoke.json"
            staged.write_text(json.dumps(smoke, indent=2, sort_keys=True) + "\n", encoding="utf-8")
            staged.replace(OUTPUT / "smoke.json")
            print(f"Saved {len(smoke)} oracle results to {OUTPUT / 'smoke.json'}")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", type=Path, default=Path(os.environ.get("BTA_JAR") or DEFAULT_JAR))
    parser.add_argument("--suite", choices=(*SUITES, "all", "extended", "full"), default="all")
    parser.add_argument("--oracle-only", action="store_true", help="write Java results to target/oracle/smoke.json")
    parser.add_argument("--probe-bin", type=Path, default=DEFAULT_PROBE, help="Rust probe executable (target/debug/bta-rust)")
    parser.add_argument("--region", type=Path, default=DEFAULT_REGION, help="McRegion fixture")
    parser.add_argument("--save-chunk", type=int, nargs=2, default=(11, 68), metavar=("CX", "CZ"))
    args = parser.parse_args()
    try:
        return run_suite(args)
    except (ParityError, OSError, subprocess.CalledProcessError) as error:
        print(f"FAIL {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
