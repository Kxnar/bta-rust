"""Compare native bytes on stdin with a fresh run of the repository's Java oracle."""
import hashlib
import os
from pathlib import Path
import struct
import sys
import tempfile

root = Path(__file__).resolve().parents[3]
sys.dont_write_bytecode = True
sys.path.insert(0, str(root / "tools/parity"))
import run_parity as parity

jar = Path(os.environ.get("BTA_JAR") or parity.DEFAULT_JAR).resolve()
parity.OUTPUT.mkdir(parents=True, exist_ok=True)
classes = parity.compile_oracle(jar)
args = sys.argv[1:]
natural = args[0] == "natural-chunk"
if natural:
    args[0] = "chunk-gen"
with tempfile.TemporaryDirectory() as cwd:
    result = parity.read_json(["java", "-cp", os.pathsep.join(map(str, (classes, jar))),
                               "BtaOracle", *args], cwd, env={k: v for k, v in os.environ.items()
                                                              if k not in ("DISPLAY", "WAYLAND_DISPLAY")})
    if natural:
        unloaded = parity.read_json(
            ["java", "-cp", str(jar), str(Path(__file__).with_name("NaturalChunk.java").resolve()),
             *args[2:]], cwd,
        )
        print("Unloaded glacier provider", unloaded["blocks_sha256"],
              "seed-viewer placeholder provider", result["blocks_sha256"], flush=True)
        block_reference = unloaded
    else:
        block_reference = result
raw = sys.stdin.buffer.read()
if args[0] == "chunk-gen":
    blocks, heights = raw[:131072], raw[131072:131584]
    climate = struct.unpack_from("<32d", raw, 131584)
    keys = raw[131840:].decode().splitlines()
    assert keys == [result["biomes_sample"][f"{v},{v}"] for v in (0, 8, 15)], keys
    for actual, expected in zip(climate, result["temperature_map"] + result["humidity_map"]):
        assert abs(actual-expected) < 1e-13, (actual, expected)
    digest = hashlib.sha256(blocks).hexdigest()
    expected = block_reference["blocks_sha256"]
    actual_heights = struct.unpack("<256h", heights)
    mismatches = sum(a != b for a, b in zip(actual_heights, block_reference["height_map"]))
    print(*args, digest, f"height differences {mismatches}", flush=True)
    if digest != expected and not natural:
        for key, column in result["sample_columns"].items():
            x, z = map(int, key.split(","))
            diff = [(y, struct.unpack_from("<H", blocks, 2*(x+16*z+256*y))[0], block)
                    for y, block in enumerate(column)
                    if struct.unpack_from("<H", blocks, 2*(x+16*z+256*y))[0] != block]
            print(key, "first native/Java differences", diff[:12])
    assert digest == expected and mismatches == 0, (digest, expected, mismatches)
else:
    target = [c for row in result["rgb"] for pixel in row for c in pixel]
    actual = [c for i, c in enumerate(raw) if i % 4 != 3]
    assert len(actual) == len(target)
    error = max(abs(a-b) for a, b in zip(actual, target))
    print(*args, f"max channel error {error}", flush=True)
    assert error <= 1
