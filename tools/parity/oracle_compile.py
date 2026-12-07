"""Compile a Java parity oracle into its content-addressed class directory."""

import hashlib
import os
from pathlib import Path
import subprocess
import tempfile


def compile_classes(*, root, output, jar, sources, classpath, visual=False):
    """Compile Java oracle sources into a content-addressed directory under `output`.

    When `visual=True`, each source is pre-hashed individually and the directory
    name is truncated to 16 hex chars to match the historical visual-oracle cache layout.
    """
    fingerprint = hashlib.sha256()
    for source in sources:
        data = source.read_bytes()
        # The visual cache hashes each source separately, including auxiliary classes.
        fingerprint.update(hashlib.sha256(data).digest() if visual else data)
    with jar.open("rb") as contents:
        fingerprint.update(hashlib.file_digest(contents, "sha256").digest())
    digest = fingerprint.hexdigest()
    classes = output / (digest[:16] if visual else digest)
    if not classes.is_dir():
        output.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=output, prefix="compile-") as temporary:
            staged = Path(temporary) / "classes"
            staged.mkdir()
            subprocess.run(
                ["javac", "--release", "17", "-cp", os.pathsep.join(map(str, classpath)),
                 "-d", str(staged), *map(str, sources)],
                cwd=root, check=True,
            )
            try:
                staged.rename(classes)
            except OSError:
                # Another invocation may already have published this compilation.
                if not classes.is_dir():
                    raise
    return classes
