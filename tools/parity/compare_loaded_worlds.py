#!/usr/bin/env python3
"""Compare streamed, populated Overworld interiors against the pinned JAR in the same load order."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import random
import struct
import subprocess
import tempfile

from oracle_compile import compile_classes
from run_parity import DEFAULT_JAR, DEFAULT_PROBE, OUTPUT, ROOT, compile_oracle, verify_jar


def cases(count):
    yield -3370000659557309914, 2, 48, 4  # Truncated tree near (42, 73, 769).
    rng = random.Random(801)
    for _ in range(count - 1):
        yield rng.randrange(-2**63, 2**63), rng.randrange(-32, 32), rng.randrange(-32, 32), 3


def run(command, cwd):
    proc = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
    if proc.returncode:
        raise RuntimeError(f"{command}: {proc.stderr}")
    return json.loads(proc.stdout)


def compare(case, root, binary, java, details=0, world_type="overworld.default"):
    seed, cx, cz, radius = case
    args = [world_type, str(seed), str(cx), str(cz), str(radius)]
    native, oracle, arrivals = [root / name for name in ("native.bin", "java.bin", "arrivals.txt")]
    order = run([binary, "probe", "loaded-region", *args, native], root)["order"]
    arrivals.write_text("".join(f"{x} {z}\n" for x, z in order))
    loaded = run([*java, "loaded-region", *args, arrivals, oracle], root)["loaded"]
    assert loaded == len(order) == (2 * radius + 1) ** 2
    width = 2 * (radius - 2) + 1
    chunks = width * width
    size = 3 * 65536
    actual, expected = native.read_bytes(), oracle.read_bytes()
    assert len(actual) == len(expected) == chunks * size
    differences = []
    for i in range(chunks):
        a, b = (v[i * size:(i + 1) * size] for v in (actual, expected))
        if a == b:
            continue
        x, z = cx - radius + 2 + i % width, cz - radius + 2 + i // width
        ids = Counter()
        metadata = 0
        first = None
        listed = []
        for j, ((native_id, nm), (java_id, jm)) in enumerate(zip(struct.iter_unpack("<HB", a),
                                                                  struct.iter_unpack("<HB", b))):
            if native_id != java_id:
                ids[java_id, native_id] += 1
            metadata += nm != jm
            if (native_id, nm) != (java_id, jm):
                where = [x*16+j%16, j//256, z*16+(j//16)%16, [java_id,jm], [native_id,nm]]
                first = first or where
                if len(listed) < details:
                    listed.append(where)
        differences.append(dict(x=x, z=z, ids=sum(ids.values()), metadata=metadata, first=first,
                                common=[[j, r, n] for (j, r), n in ids.most_common(8)],
                                **({"listed": listed} if details else {})))
    return dict(seed=seed, center=[cx,cz], radius=radius, loaded=loaded, order=order, chunks=chunks,
                differences=differences)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--world-type", default="overworld.default", help="world type understood by both generators")
    parser.add_argument("--worlds", type=int, default=49)
    parser.add_argument("--binary", type=Path, default=DEFAULT_PROBE)
    parser.add_argument("--jar", type=Path, default=DEFAULT_JAR)
    parser.add_argument("--report", type=Path)
    parser.add_argument("--details", type=int, default=0, help="list up to N differing blocks per chunk")
    parser.add_argument("--only", type=int, action="append", metavar="INDEX",
                        help="compare only this zero-based case index (repeatable)")
    parser.add_argument("--seed-swamp-trees", action="store_true",
                        help="diagnostic only: seed the Java swamp tree's otherwise unseeded RNG")
    args = parser.parse_args()
    if args.worlds < 1:
        parser.error("--worlds must be positive")
    jar = args.jar.resolve()
    verify_jar(jar)
    classes = compile_oracle(jar)
    java = ["java", "-cp", os.pathsep.join(map(str, (classes, jar))), "BtaOracle"]
    if args.seed_swamp_trees:
        injector = compile_classes(root=ROOT, output=OUTPUT, jar=jar, classpath=[jar],
                                   sources=[ROOT / "tools/parity/java/SwampSeedInjector.java"])
        java = ["java", "-cp", os.pathsep.join(map(str, (classes, injector, jar))), "SwampSeedInjector"]
    results = []
    with tempfile.TemporaryDirectory() as tmp:
        for index, case in enumerate(cases(args.worlds)):
            if args.only and index not in args.only:
                continue
            result = compare(case, Path(tmp), args.binary.resolve(), java, args.details, args.world_type)
            results.append(result)
            print(f"seed {case[0]}: {len(result['differences'])}/{result['chunks']} differing chunks", flush=True)
    diffs = [d for r in results for d in r["differences"]]
    summary = dict(worlds=len(results), loaded=sum(r["loaded"] for r in results),
                   chunks=sum(r["chunks"] for r in results), differing_chunks=len(diffs),
                   different_ids=sum(d["ids"] for d in diffs), different_metadata=sum(d["metadata"] for d in diffs))
    print(json.dumps(summary))
    if args.report:
        args.report.write_text(json.dumps(dict(summary=summary, world_type=args.world_type, seeded_swamp_trees=args.seed_swamp_trees, worlds=results), indent=2) + "\n")
    return bool(diffs)


if __name__ == "__main__":
    raise SystemExit(main())
