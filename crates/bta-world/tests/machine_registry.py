"""Project the production export into line records consumed by parity.rs."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[3]
with tempfile.TemporaryDirectory() as tmp:
    output = Path(tmp) / "registry.json"
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    subprocess.run(["java", "-cp", sys.argv[1], root / "crates/bta-prepare/java/BtaExporter.java",
                    tmp, output], cwd=tmp, env=env, stdout=sys.stderr, check=True)
    if "--full" in sys.argv:
        sys.stdout.buffer.write(output.read_bytes())
        sys.exit(0)
    registry = json.loads(output.read_text())

def stack(s):
    return f"{s['id']},{s.get('amount', 1)},{s.get('meta', 0)}"

for i in registry["items"]:
    props = registry["item_properties"][str(i["id"])]
    print("I", i["id"], i["namespace_id"], i["max_stack_size"], props["fuel_ticks"], props["mining_speed"])
for b in registry["blocks"]:
    if b["id"] in (1, 180, 220, 280, 360):
        props = registry["block_properties"][str(b["id"])]
        print("P", b["id"], b["namespace_id"], b["material"], b["hardness"], props["blast_resistance"],
              props.get("mining_level") or 0, *props["tags"])
for key, items in registry["item_groups"].items():
    print("G", key, *(stack(s) for s in items))
for r in registry["recipes"]:
    if r["recipe_type"] not in ("minecraft:smelting", "minecraft:smelting/blast", "minecraft:trommeling"):
        continue
    print("D", r["recipe_type"], r["name"], stack(r["output"]) if r["output"] else "-",
          *(stack(i["stack"]) if i["stack"] else "#" + i["group"].lstrip("#") for i in r["inputs"]))
    for entry in r["weighted_outputs"]:
        print("W", stack(entry["stack"]), entry["weight"], entry["min_yield"], entry["max_yield"],
              *entry.get("meta_range", []))
