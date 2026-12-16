#!/usr/bin/env python3
"""Exercise creative placement and inventory persistence in the prepared game."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from debug_blocks import registry
from run_parity import DEFAULT_PROBE


def scenario():
    reg = registry()
    blocks = {b["id"]: b["namespace_id"].split("/")[-1] for b in reg["blocks"]}
    ids = sorted({c["id"] for c in reg["creative_catalog"] if c and c["id"] in blocks})
    if len(ids) != 357:
        raise ValueError(f"Expected the 8.0.1 creative palette, found {len(ids)} block IDs")

    def use(pitch):
        return {"tick": {"count": 1, "input": {"yaw": 0, "pitch": pitch, "use_pressed": True}}}

    def check(pos, block):
        return {"assert": {"block_at": {"pos": pos, "block_id": block}}}

    def command(line, expect):
        return {"game_command": {"line": line, "expect": expect}}

    # Keep wandering animals out of the ray and placement volume.
    steps = [command("/gamerule doMobSpawning false", "Set game rule doMobSpawning to false")]
    for index, block in enumerate(ids):
        x, z = index % 19 * 4, index // 19 * 4
        # Ladders, algae and cacti require a wall, water and suitable soil.
        # A Motion Sensor faces its placer and immediately detects them.
        expected = {70: 0, 324: 0, 500: 501, 750: 0}.get(block, block)
        steps.extend([
            {"command": {"teleport": [x + .5, 7, z + .5]}},
            {"command": {"pick_creative": block}},
            {"assert": {"inventory_contains": {"item_id": block, "min_count": 64}}},
            use(40),
            check([x, 7, z + 2], expected),
            {"assert": {"inventory_contains": {"item_id": block, "min_count": 64}}},
        ])
        if block in (1, 50, 140, 180, 500, 520, 720, 850):
            name = blocks[block]
            steps.append({"screenshot": {"name": name, "path": name + ".png"}})

    # Also demonstrate successful placement on the supports described by the wiki.
    for x, support, block, pitch, target in [
        (0, 1, 70, 30, [0, 7, 81]),
        (4, 250, 750, 15, [4, 8, 82]),
        (8, 271, 324, 15, [8, 8, 82]),
    ]:
        steps.extend([
            {"command": {"teleport": [x + .5, 7, 80.5]}},
            {"command": {"pick_creative": support}},
            use(40),
            check([x, 7, 82], support),
            {"command": {"pick_creative": block}},
            use(pitch),
            check(target, block),
        ])
    steps.extend(["save_and_reopen", {"command": {"teleport": [.5, 7, .5]}}, check([0, 7, 2], 1)])
    # Include technical IDs and items absent from Creative. Air is a sentinel
    # and the give command rejects it. Check a full inventory after each reload.
    items = [item for item in reg["items"] if item["id"]]
    if len(items) != 646:
        raise ValueError(f"Expected 646 non-air item IDs, found {len(items)}")
    for start in range(0, len(items), 36):
        batch = items[start:start + 36]
        steps.append(command("/clear", "Inventory cleared"))
        for item in batch:
            count = item["max_stack_size"]
            steps.append(command(f"/give {item['namespace_id']} {count}", f"Added {count} items"))
        steps.append("save_and_reopen")
        # Legacy chest items migrate to their current counterparts on read.
        totals = {}
        for item in batch:
            saved_id = {680: 682, 681: 683}.get(item["id"], item["id"])
            totals[saved_id] = totals.get(saved_id, 0) + item["max_stack_size"]
        for item_id, count in totals.items():
            steps.append({"assert": {"inventory_contains": {"item_id": item_id, "min_count": count}}})
    return {
        "name": "creative_catalog_placement",
        "world": {"kind": "flat", "seed": 2},
        "initial_player": {"pos": [.5, 7, .5], "yaw": 0, "pitch": 40, "creative": True},
        "steps": steps,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe-bin", type=Path, default=DEFAULT_PROBE)
    parser.add_argument("--output", type=Path, default=Path("target/catalog"))
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "catalog.json"
        path.write_text(json.dumps(scenario()), encoding="utf-8")
        run = subprocess.run([
            args.probe_bin, "play", "--headless", "--scenario", path, "--render-distance", "3",
            "--screenshot-dir", args.output, "--report", args.output / "report.json",
        ], stdout=subprocess.PIPE, text=True)
        for line in run.stdout.splitlines():
            if "FAIL" in line or line.startswith("PASS:"):
                print(line)
        raise SystemExit(run.returncode)


if __name__ == "__main__":
    main()
