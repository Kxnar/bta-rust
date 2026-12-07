#!/usr/bin/env python3
"""Replay flat_build_and_reopen against the installed Java client and native game."""
import argparse
import json
import math
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

from PIL import Image

import run_parity as parity
import run_visual_parity as visual

SCENARIO = parity.ROOT / "scenarios/flat_build_and_reopen.json"
OUTPUT = parity.ROOT / "target/replay-parity"
# Pinned 1280x720 capture, auto GUI scale 3. Pixel rectangles are half-open.
CROPS = {
    "selected_slot": ((490, 643, 566, 718), 0.85),
    "crosshair": ((626, 346, 654, 374), 0.80),
}


def write(path, data):
    path.write_text(json.dumps(data, indent=2, allow_nan=False) + "\n")


def compile_steps(scenario):
    actions, steps, watches, proofs = [], [], [], []
    for step in scenario["steps"]:
        if step == "save_and_reopen":
            actions.append({"phase": "reopen"})
            steps.append(step)
        elif "tick" in step:
            spec = step["tick"]
            frame = spec.get("input", {})
            if set(frame) - {"forward", "yaw", "pitch", "attack_held", "use_pressed"}:
                raise ValueError(f"unsupported Java replay input {frame}")
            for _ in range(spec["count"]):
                actions.append({"phase": "tick", "input": frame})
                steps.append({"tick": {"count": 1, "input": frame}})
        elif "key_press" in step:
            actions.append({"phase": "tick", "input": step})
            steps.append(step)
        elif "command" in step:
            actions.append({"phase": "tick", "input": {"commands": [step["command"]]}})
            steps.append(step)
        elif "screenshot" in step:
            actions.append({"phase": "screenshot", "name": step["screenshot"]["name"]})
            steps.append(step)
        elif "assert" in step:
            for key in ("block_at", "light_at"):
                if key in step["assert"]:
                    spec = step["assert"][key]
                    if spec["pos"] not in watches:
                        watches.append(spec["pos"])
                    proofs.append((sum(a["phase"] != "screenshot" for a in actions) - 1, key, spec))
        else:
            raise ValueError(f"unsupported replay step {step!r}")
    return actions, steps, watches, proofs


def prove_fixture(rows, actions, watch, proofs):
    timeline = [a for a in actions if a["phase"] != "screenshot"]
    if len(timeline) != len(rows) or not rows:
        raise ValueError("incomplete Java transcript")
    required_shots = {"placed_cobble", "after_reopen", "torch_at_night"}
    if {a["name"] for a in actions if a["phase"] == "screenshot"} != required_shots:
        raise ValueError("fixture must capture placement, reopen and torch lighting")
    block_index = watch.index([0, 7, 2])
    changes = [row["blocks"][block_index][0] for row in rows]
    transitions = [b for i, b in enumerate(changes) if i == 0 or changes[i-1] != b]
    if transitions != [0, 10, 0, 50] or not any(r["phase"] == "reopen" and b == 50 for r, b in zip(rows, changes)):
        raise ValueError(f"Java fixture did not place, break, replace and persist the block: {transitions}")
    for index, key, spec in proofs:
        row = rows[index]
        block, meta, sky, light = row["blocks"][watch.index(spec["pos"])]
        ok = (block == spec["block_id"] and meta == spec.get("meta", meta)) if key == "block_at" else (
            sky >= spec.get("min_sky", 0) and light >= spec.get("min_block", 0))
        if not ok:
            raise ValueError(f"Java fixture tick {row['tick']} did not exercise {spec}")
    key_ticks = [i for i, a in enumerate(timeline) if a.get("input", {}).get("key_press") == "Digit3"]
    if len(key_ticks) != 1:
        raise ValueError("fixture must exercise the Digit3 hotbar binding")
    i = key_ticks[0]
    if i == 0 or rows[i - 1]["slot"] == 2 or rows[i]["slot"] != 2:
        raise ValueError(f"Java did not select the third hotbar slot at tick {rows[i]['tick']}")
    if max(r["position"][2] for r in rows) <= rows[0]["position"][2] + 1:
        raise ValueError("Java fixture did not move forward")
    torch = watch.index([4, 7, 2])
    neighbor = watch.index([5, 7, 2])
    if rows[0]["blocks"][neighbor][3] != 0 or rows[-1]["blocks"][torch][0] != 60 or rows[-1]["blocks"][neighbor][3] < 12:
        raise ValueError("Java fixture did not light the block beside the newly placed torch")


def compare_rows(expected, actual, watch):
    if len(expected) != len(actual):
        raise ValueError(f"transcript length differs: Java {len(expected)}, Rust {len(actual)}")
    for java, rust in zip(expected, actual):
        if java.keys() != rust.keys():
            raise ValueError(f"tick {java['tick']}: transcript fields differ: Java {list(java)}, Rust {list(rust)}")
        for field, value in java.items():
            native = rust[field]
            if field in ("position", "velocity"):
                if len(native) != len(value):
                    return f"tick {java['tick']}, {field}: expected {len(value)} coordinates, got {len(native)}"
                for axis, a, b in zip("xyz", value, native, strict=True):
                    if not math.isclose(a, b, abs_tol=1e-6, rel_tol=0):
                        return f"tick {java['tick']} ({java['phase']}), {field}.{axis}: Java {a}, Rust {b}"
                continue
            difference = parity.first_difference(value, native)
            if difference:
                path, detail = difference
                label = field
                if field == "blocks" and len(path) == 2:
                    index, channel = path
                    label = f"block {watch[index]} {('id', 'metadata', 'sky light', 'block light')[channel]}"
                else:
                    label += "".join(f"[{i}]" for i in path)
                return f"tick {java['tick']} ({java['phase']}), {label}: {detail}"
    return None


def run(args, out, tmp):
    jar = args.jar.expanduser().resolve()
    parity.verify_jar(jar)
    rust = args.probe_bin.resolve()
    scenario = json.loads(SCENARIO.read_text())
    actions, steps, watch, proofs = compile_steps(scenario)
    seed = scenario["world"]["seed"]
    print(f"Replay {scenario['name']}, seed {seed}; artifacts {out}", flush=True)
    write(out / "script.json", {"seed": seed, "initial_player": scenario["initial_player"],
                                 "actions": actions, "watch": watch})
    write(out / "watch.json", watch)
    cp, natives = visual.collect_prism_classpath(jar, visual.PRISM, visual.DEFAULT_INSTANCE)
    classes = visual.compile_visual_oracle(jar, cp, [visual.ORACLE_SRC.with_name("BtaReplayOracle.java")])
    # The stock client tries to fetch optional music and skins on startup.
    # Keep this offline fixture independent of those services.
    java = ["java", "-Xmx1G", "-XX:ActiveProcessorCount=2", "-Dhttp.proxyHost=127.0.0.1", "-Dhttp.proxyPort=9",
            "-Dhttps.proxyHost=127.0.0.1", "-Dhttps.proxyPort=9"]
    if natives:
        java.append(f"-Djava.library.path={natives}")
    java += ["-cp", os.pathsep.join(map(str, [classes, *cp])), "BtaReplayOracle",
             str(tmp), str(out / "script.json"), str(out)]
    with (out / "java.log").open("w") as log:
        subprocess.run(java, cwd=tmp, stdout=log, stderr=subprocess.STDOUT, timeout=180, check=True)

    rows = json.loads((out / "java.json").read_text())["frames"]
    fixture = {**scenario, "world": {"kind": "copy_save", "path": str(tmp / "fixture")}}
    trace = []
    for step, action in zip(steps, actions, strict=True):
        if action["phase"] != "screenshot":
            trace.extend([step, {"screenshot": {"name": action["phase"], "path": ""}}])
    write(tmp / "trace.json", {**fixture, "steps": trace})
    actual = parity.read_json([str(rust), "probe", "replay", str(tmp / "trace.json"), str(out / "watch.json")], tmp)
    write(out / "rust.json", actual)
    if actual["jar_sha256"] != parity.PINNED_JAR_SHA256:
        raise ValueError("prepared Rust assets came from a different JAR; rerun prepare")
    prove_fixture(rows, actions, watch, proofs)
    print(f"Java verified movement, slot change, placement, breaking, reopen and lighting ({len(rows)} samples).", flush=True)
    error = compare_rows(rows, actual["frames"], watch)
    failures = [error] if error else []

    write(tmp / "render.json", {**fixture, "steps": steps})
    with (out / "rust-render.log").open("w") as log:
        subprocess.run([str(rust), "play", "--headless", "--scenario", str(tmp / "render.json"),
                        "--resolution", "1280x720", "--render-distance", "4", "--screenshot-dir", str(out / "rust")],
                       cwd=tmp, env=dict(os.environ, XDG_CONFIG_HOME=str(tmp / "config")),
                       stdout=log, stderr=subprocess.STDOUT, check=True, timeout=180)
    metrics = {}
    for step in steps:
        if not isinstance(step, dict) or "screenshot" not in step:
            continue
        shot = step["screenshot"]
        with Image.open(out / (shot["name"] + ".png")) as j, Image.open(out / "rust" / Path(shot["path"]).name) as r:
            if j.size != (1280, 720) or r.size != j.size:
                raise ValueError("unexpected framebuffer resolution")
            crops = dict(CROPS)
            if shot["name"] == "torch_at_night":
                crops["torch_and_ground"] = ((552, 172, 728, 480), 0.85)
            for name, (box, floor) in crops.items():
                key = f"{shot['name']}_{name}"
                a, b = j.crop(box), r.crop(box)
                stats, heat = visual.compute_metrics(a, b)
                score = stats["ssim"]
                metrics[key] = {"box": box, "ssim": score, "minimum": floor}
                a.save(out / (key + "_java.png"))
                b.save(out / (key + "_rust.png"))
                heat.save(out / (key + "_diff.png"))
                print(f"{key}: SSIM {score:.4f} (minimum {floor})")
                if score < floor:
                    failures.append(f"{key}: SSIM {score:.4f} < {floor}")
    write(out / "result.json", {"seed": seed, "samples": len(rows), "crops": metrics, "failures": failures})
    for failure in failures:
        print(f"FAIL {failure}", file=sys.stderr)
    if not failures:
        print(f"PASS {len(rows)} live Java/Rust replay samples and {len(metrics)} visual crops")
    return int(bool(failures))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", type=Path, default=Path(os.environ.get("BTA_JAR") or parity.DEFAULT_JAR))
    parser.add_argument("--probe-bin", type=Path, default=parity.DEFAULT_PROBE)
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(dir=OUTPUT, prefix="run-"))
    print("Reproduce:", shlex.join(["python3", "tools/parity/run_replay.py", *sys.argv[1:]]), flush=True)
    try:
        with tempfile.TemporaryDirectory(prefix="bta-replay-") as tmp:
            return run(args, out, Path(tmp))
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
        print(f"FAIL replay: {exc}\nArtifacts: {out}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
