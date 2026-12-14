#!/usr/bin/env python3
"""Print the pinned client's entity pose matrices, one `case bone m00..m33` row per line.

Runs the renderers' own preRenderTransform/setupAnimations code over a no-op GL41.
Refresh the bta-render `java_pose_matrices` test data with
`pose_oracle.py > crates/bta-render/src/entities_gpu/java_poses.txt`.
"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from run_visual_parity import DEFAULT_INSTANCE, DEFAULT_JAR, PRISM, collect_prism_classpath

JAVA = Path(__file__).resolve().parent / "java"


def main():
    jar = Path(os.environ.get("BTA_JAR") or DEFAULT_JAR).resolve()
    classpath = os.pathsep.join(map(str, collect_prism_classpath(jar, PRISM, DEFAULT_INSTANCE)[0]))
    with tempfile.TemporaryDirectory(prefix="bta-pose-") as tmp:
        stub, classes = Path(tmp, "stub"), Path(tmp, "classes")
        for target, source in ((stub, JAVA / "stubs/GL41.java"),
                               (classes, JAVA / "BtaPoseOracle.java")):
            subprocess.run(["javac", "-nowarn", "-cp", classpath, "-d", str(target), str(source)],
                           check=True, stdout=sys.stderr)
        rows = subprocess.run(["java", "-cp", os.pathsep.join((str(stub), str(classes), classpath)),
                               "BtaPoseOracle"], check=True, cwd=tmp, stdout=subprocess.PIPE,
                              text=True).stdout
    for row in rows.splitlines():
        case, bone, *matrix = row.split()
        if len(matrix) == 16:  # log4j also writes a warning to stdout
            print(case, bone, *(f"{float(v):.7g}" for v in matrix))


if __name__ == "__main__":
    main()
