#!/usr/bin/env python3
"""Run Java BTA 8.0.1 (hidden GLFW/OpenGL) vs Rust bta-rust (headless Vulkan) visual parity.

Captures matched 1280x720 screenshots from both engines on identical saves/seeds and camera
poses, computes MAE / RMSE / PSNR / SSIM / mean-color bias, and writes side-by-side
comparison PNGs, amplified diff heatmaps, JSON metrics, and an HTML visual report under
target/visual-parity/.
"""

import argparse
import html
import json
import math
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

if __package__:
    from . import debug_blocks
    from .run_parity import verify_jar
    from .oracle_compile import compile_classes
else:
    import debug_blocks
    from run_parity import verify_jar
    from oracle_compile import compile_classes

from PIL import Image, ImageChops, ImageDraw, ImageStat

ROOT = Path(__file__).resolve().parents[2]
ORACLE_SRC = ROOT / "tools/parity/java/BtaVisualOracle.java"
OUT_ROOT = ROOT / "target/visual-parity"
if sys.platform == "win32":
    PRISM = Path(os.environ.get("APPDATA", Path.home() / "AppData/Roaming")) / "PrismLauncher"
elif sys.platform == "darwin":
    PRISM = Path.home() / "Library/Application Support/PrismLauncher"
else:
    PRISM = Path.home() / ".local/share/PrismLauncher"
DEFAULT_JAR = PRISM / "libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar"
DEFAULT_INSTANCE = PRISM / "instances/bta.v8.0.1.mmc"
DEFAULT_RUST_BIN = ROOT / "target/debug/bta-rust"

JSON_BEGIN = "__BTA_VISUAL_ORACLE_JSON_BEGIN__"
JSON_END = "__BTA_VISUAL_ORACLE_JSON_END__"


def collect_prism_classpath(jar: Path, prism_root: Path, instance_dir: Path) -> tuple[list[Path], Path | None]:
    """Build the runtime classpath from Prism's libraries matching the BTA 8.0.1 instance."""
    libs_root = prism_root / "libraries"
    host_os = {"win32": "windows", "darwin": "osx"}.get(sys.platform, "linux")
    jars: list[Path] = [jar]
    seen = {jar.resolve()}

    def add_jar(p: Path):
        rp = p.resolve()
        if rp.is_file() and rp not in seen:
            seen.add(rp)
            jars.append(rp)

    # Parse Maven coordinates from Prism patch JSONs when present.
    patches_dir = instance_dir / "patches"
    if patches_dir.is_dir():
        for patch_name in ("net.minecraft.json", "org.lwjgl.json"):
            patch_path = patches_dir / patch_name
            if not patch_path.is_file():
                continue
            data = json.loads(patch_path.read_text(encoding="utf-8"))
            for lib in data.get("libraries", []):
                # Filter OS rules if present
                rules = lib.get("rules")
                if rules:
                    allowed = False
                    for rule in rules:
                        action = rule.get("action") == "allow"
                        os_rule = rule.get("os", {})
                        os_name = os_rule.get("name")
                        if os_name is None or os_name == host_os:
                            allowed = action
                    if not allowed:
                        continue
                downloads = lib.get("downloads", {})
                artifact = downloads.get("artifact", {})
                if artifact.get("path"):
                    add_jar(libs_root / artifact["path"])
                else:
                    name = lib.get("name", "")
                    parts = name.split(":")
                    if len(parts) >= 3:
                        group, art, ver = parts[0], parts[1], parts[2]
                        classifier = f"-{parts[3]}" if len(parts) >= 4 else ""
                        rel = Path(*group.split(".")) / art / ver / f"{art}-{ver}{classifier}.jar"
                        add_jar(libs_root / rel)
                classifiers = downloads.get("classifiers", {})
                for key in (f"natives-{host_os}", f"natives-{host_os}-x86_64"):
                    nat = classifiers.get(key, {})
                    if nat.get("path"):
                        add_jar(libs_root / nat["path"])

    # Fill gaps from the shared LWJGL 3.3.3 libraries and host natives.
    lwjgl_dir = libs_root / "org/lwjgl"
    if lwjgl_dir.is_dir():
        for p in sorted(lwjgl_dir.rglob("*.jar")):
            n = p.name
            if "3.3.3" not in str(p):
                continue
            if "natives-" in n and not (
                n.endswith(f"natives-{host_os}.jar") or n.endswith(f"natives-{host_os}-x86_64.jar")
                or n.endswith(f"natives-{host_os}-3.3.3.jar")
            ):
                continue
            add_jar(p)

    natives_dir = instance_dir / "natives"
    return jars, (natives_dir if natives_dir.is_dir() else None)


def compile_visual_oracle(jar: Path, classpath: list[Path], extra_sources=()) -> Path:
    return compile_classes(
        root=ROOT, output=OUT_ROOT / "classes", jar=jar, sources=(ORACLE_SRC, *extra_sources),
        classpath=classpath, visual=True,
    )


def debug_world_shots() -> list[dict]:
    """Java ChunkDecoratorDebug puts ID i, metadata m at (2*i, 0, 2*m)."""
    shots = [{
        "name": "debug_grid", "kind": "world", "world_type": "debug", "create_seed": 801,
        "camera": [8.5, 9, -3.5, 0, 48], "time": 6000,
    }]
    return shots + block_shots([
        ("stone", 1, 0), ("painted_fence", 81, 7), ("wool", 110, 14),
        ("slab", 140, 0), ("stairs", 160, 0), ("glass", 190, 0),
        ("fern", 321, 0), ("rail", 540, 0), ("chest", 682, 0),
    ])


def block_shots(targets):
    shots = []
    for label, block, meta in targets:
        # Look down the diagonal gap between neighboring rows at the block center.
        shots.append({
            "name": f"debug_{label}", "kind": "world", "world_type": "debug", "create_seed": 801,
            "block_id": block, "metadata": meta,
            "camera": [2 * block + 2, 2, 2 * meta - 1, 45, 35.2644],
            "time": 6000, "fov": 44,
        })
    return shots


def default_shots(saves_dir: Path) -> list[dict]:
    """Built-in parity shot list covering Prism saves and deterministic generated scenes."""
    shots: list[dict] = []

    if (saves_dir / "flat test").is_dir():
        shots.append({
            "name": "flat_daylight",
            "kind": "world",
            "save": "flat test",
            "camera": [0.5, 11.0, 0.5, 45.0, 18.0],
            "time": 6000,
            "hud": False,
        })
        shots.append({
            "name": "flat_hud",
            "kind": "world",
            "save": "flat test",
            "camera": [0.5, 11.0, 0.5, 45.0, 18.0],
            "time": 6000,
            "hud": True,
        })

    if (saves_dir / "New World").is_dir():
        # Chunk (11, 68) is the populated region used by tools/parity/run_parity.py (surface y=128)
        shots.append({
            "name": "prism_newworld_day",
            "kind": "world",
            "save": "New World",
            "camera": [184.5, 138.0, 1096.5, 135.0, 18.0],
            "time": 6000,
            "hud": False,
        })
        shots.append({
            "name": "prism_newworld_sunset",
            "kind": "world",
            "save": "New World",
            "camera": [184.5, 138.0, 1096.5, -100.0, 5.0],
            "time": 12800,
            "hud": False,
        })
        shots.append({
            "name": "prism_newworld_land",
            "kind": "world",
            "save": "New World",
            "camera": [2344.0, 153.0, 2123.0, 35.0, 18.0],
            "time": 6000,
            "hud": False,
        })

    # Deterministic Overworld seed 12345: birch forest shoreline, outback, sunset glow, autumn foliage
    shots.append({
        "name": "overworld_12345_day",
        "kind": "world",
        "create_seed": 12345,
        "world_type": "overworld",
        "camera": [104.0, 82.0, -597.0, 170.0, 15.0],
        "time": 6000,
        "hud": False,
    })
    shots.append({
        "name": "overworld_12345_outback",
        "kind": "world",
        "create_seed": 12345,
        "world_type": "overworld",
        "camera": [0.5, 100.0, 0.5, 45.0, 20.0],
        "time": 6000,
        "hud": False,
    })
    shots.append({
        "name": "overworld_12345_sunset",
        "kind": "world",
        "create_seed": 12345,
        "world_type": "overworld",
        "camera": [104.0, 86.0, -597.0, 90.0, 5.0],
        "time": 12100,
        "hud": False,
    })
    shots.append({
        "name": "overworld_12345_autumn",
        "kind": "world",
        "create_seed": 12345,
        "world_type": "overworld",
        "camera": [104.0, 82.0, -597.0, 170.0, 15.0],
        "time": 678000,
        "hud": False,
    })

    return shots


def extended_shots(saves_dir: Path) -> list[dict]:
    """Additional BTA 8.0.1 parity shots covering Nether, Rain/Snow weather, and GUI screens."""
    shots: list[dict] = []
    if (saves_dir / "flat test").is_dir():
        shots.append({
            "name": "flat_pause",
            "kind": "world",
            "save": "flat test",
            "camera": [0.5, 11.0, 0.5, 45.0, 18.0],
            "time": 6000,
            "hud": True,
            "screen": "pause",
        })
        shots.append({
            "name": "flat_inventory",
            "kind": "world",
            "save": "flat test",
            "camera": [0.5, 11.0, 0.5, 45.0, 18.0],
            "time": 6000,
            "hud": True,
            "screen": "inventory",
        })
    shots.append({
        "name": "overworld_12345_rain",
        "kind": "world",
        "create_seed": 12345,
        "world_type": "overworld",
        "weather": "rain",
        "camera": [104.0, 82.0, -597.0, 170.0, 15.0],
        "time": 6000,
        "hud": False,
    })
    shots.append({
        "name": "overworld_12345_winter",
        "kind": "world",
        "create_seed": 12345,
        "world_type": "winter",
        "weather": "snow",
        "camera": [0.5, 92.0, 0.5, 45.0, 18.0],
        "time": 6000,
        "hud": False,
    })
    shots.append({
        "name": "nether_12345_day",
        "kind": "world",
        "create_seed": 12345,
        "world_type": "overworld",
        "dimension": 1,
        "camera": [0.5, 112.0, 0.5, 45.0, 15.0],
        "time": 6000,
        "hud": False,
    })
    return shots


def full_ui_shots(saves_dir: Path) -> list[dict]:
    """Capture the stock client menus and first-person video settings."""
    save = saves_dir / "flat test"
    # Keep required shots in the manifest even if the save is missing. The runner
    # then reports which fixture is needed instead of passing an incomplete group.
    flat = {"kind": "world", "save": save.name, "camera": [0.5, 11.0, 0.5, 45.0, 18.0],
            "time": 6000, "hud": True}
    shots = [dict(flat, name="fov_103_hand", fov=103.0),
             dict(flat, name="achievements", screen="achievements")]
    for name, value in [("moody", 0.0), ("bright", 1.0)]:
        shots.append(dict(flat, name=f"brightness_{name}", brightness=value, gamma=0.5,
                          time=14000, hud=False))
    for name, screen in [
        ("flat_creative", "creative"), ("options_general", "options_general"),
        ("options_video", "options_video"), ("options_controls", "options_controls"),
        ("guidebook_cover", "guidebook"), ("photo_mode_flat", "photo_mode"),
    ]:
        shots.append(dict(flat, name=name, screen=screen))
    shots.append({"name": "create_world", "kind": "screen", "screen": "create_world"})
    shots.append(dict(flat, name="stats_screen", screen="stats"))
    debug_flat = {"create_seed": 12345, "world_type": "flat", "time": 6000, "f3": True}
    shots.append(dict(debug_flat, name="f3_target", camera=[0.5, 11.0, 0.5, 45.0, 65.0]))
    shots.append(dict(debug_flat, name="f3_sky_scale_2",
                      camera=[0.5, 11.0, 0.5, 45.0, -55.0], gui_scale=2))
    return shots


def compute_metrics(java_img: Image.Image, rust_img: Image.Image) -> tuple[dict, Image.Image]:
    """Compute MAE, RMSE, PSNR, SSIM, and mean RGB bias; return (metrics, diff_heatmap)."""
    a = java_img.convert("RGB")
    b = rust_img.convert("RGB")
    if a.size != b.size:
        b = b.resize(a.size, Image.Resampling.NEAREST)

    diff = ImageChops.difference(a, b)
    stat_diff = ImageStat.Stat(diff)
    mae_rgb = stat_diff.mean
    mae = sum(mae_rgb) / 3.0
    rms_rgb = stat_diff.rms
    mse = sum(r * r for r in rms_rgb) / 3.0
    rmse = math.sqrt(mse)
    psnr = float("inf") if mse <= 1e-12 else 20.0 * math.log10(255.0 / rmse)

    stat_a = ImageStat.Stat(a)
    stat_b = ImageStat.Stat(b)
    bias_rgb = [stat_b.mean[i] - stat_a.mean[i] for i in range(3)]

    # Fast structural similarity (SSIM) on luminance using 11x11 box-blur windows (Wang et al. 2004).
    la = a.convert("L")
    lb = b.convert("L")
    # Downsample 2x for quick, stable perceptual SSIM while preserving structure.
    sw, sh = max(16, a.width // 2), max(16, a.height // 2)
    la_s = la.resize((sw, sh), Image.Resampling.BILINEAR)
    lb_s = lb.resize((sw, sh), Image.Resampling.BILINEAR)

    pa = la_s.tobytes()
    pb = lb_s.tobytes()
    # Blockwise 8x8 SSIM (fast in pure Python, ~10 ms for 640x360)
    c1 = (0.01 * 255.0) ** 2
    c2 = (0.03 * 255.0) ** 2
    bs = 8
    ssim_sum = 0.0
    blocks = 0
    for by in range(0, sh - bs + 1, bs):
        for bx in range(0, sw - bs + 1, bs):
            sa = sb = saa = sbb = sab = 0.0
            for dy in range(bs):
                row = (by + dy) * sw + bx
                for dx in range(bs):
                    va = pa[row + dx]
                    vb = pb[row + dx]
                    sa += va
                    sb += vb
                    saa += va * va
                    sbb += vb * vb
                    sab += va * vb
            n = float(bs * bs)
            ma = sa / n
            mb = sb / n
            va = max(0.0, saa / n - ma * ma)
            vb = max(0.0, sbb / n - mb * mb)
            cov = sab / n - ma * mb
            num = (2.0 * ma * mb + c1) * (2.0 * cov + c2)
            den = (ma * ma + mb * mb + c1) * (va + vb + c2)
            ssim_sum += num / den
            blocks += 1
    ssim = ssim_sum / max(1, blocks)

    # Amplified diff heatmap (4x gain, mapped to dark-blue -> red -> yellow -> white)
    gray_diff = diff.convert("L")
    lut_r, lut_g, lut_b = [], [], []
    for i in range(256):
        v = min(255, i * 4)
        if v < 64:
            lut_r.append(0)
            lut_g.append(0)
            lut_b.append(v * 3)
        elif v < 128:
            t = v - 64
            lut_r.append(t * 4)
            lut_g.append(0)
            lut_b.append(max(0, 192 - t * 3))
        elif v < 192:
            t = v - 128
            lut_r.append(255)
            lut_g.append(t * 4)
            lut_b.append(0)
        else:
            t = v - 192
            lut_r.append(255)
            lut_g.append(255)
            lut_b.append(min(255, t * 4))
    heatmap = Image.merge("RGB", (
        gray_diff.point(lut_r),
        gray_diff.point(lut_g),
        gray_diff.point(lut_b),
    ))

    # Percent of pixels with max channel delta > 16
    diff_bytes = diff.tobytes()
    total_px = a.width * a.height
    over16 = 0
    for i in range(0, len(diff_bytes), 3):
        if diff_bytes[i] > 16 or diff_bytes[i + 1] > 16 or diff_bytes[i + 2] > 16:
            over16 += 1

    metrics = {
        "mae": round(mae, 3),
        "mae_rgb": [round(x, 3) for x in mae_rgb],
        "rmse": round(rmse, 3),
        "psnr_db": round(psnr, 2) if math.isfinite(psnr) else 999.0,
        "ssim": round(ssim, 4),
        "pct_px_delta_gt_16": round(100.0 * over16 / max(1, total_px), 2),
        "java_mean_rgb": [round(x, 2) for x in stat_a.mean],
        "rust_mean_rgb": [round(x, 2) for x in stat_b.mean],
        "rust_minus_java_rgb": [round(x, 2) for x in bias_rgb],
    }
    return metrics, heatmap


def make_side_by_side(name: str, java_img: Image.Image, rust_img: Image.Image, heatmap: Image.Image, metrics: dict) -> Image.Image:
    """Create a 3-panel comparison image: Java BTA 8.0.1 | Rust Vulkan | 4x Diff Heatmap."""
    # Scale panels to 640x360 so the 3-up strip is 1920x396 (easy to inspect).
    pw, ph = 640, 360
    bar = 36
    canvas = Image.new("RGB", (pw * 3, ph + bar), (24, 24, 28))
    canvas.paste(java_img.convert("RGB").resize((pw, ph), Image.Resampling.BILINEAR), (0, bar))
    canvas.paste(rust_img.convert("RGB").resize((pw, ph), Image.Resampling.BILINEAR), (pw, bar))
    canvas.paste(heatmap.resize((pw, ph), Image.Resampling.BILINEAR), (pw * 2, bar))

    draw = ImageDraw.Draw(canvas)
    draw.text((10, 10), f"{name}  |  Java BTA 8.0.1 (OpenGL)", fill=(235, 235, 240))
    draw.text((pw + 10, 10), "Rust bta-rust (Vulkan)", fill=(160, 235, 180))
    draw.text(
        (pw * 2 + 10, 10),
        f"4x Diff  |  SSIM={metrics['ssim']:.4f}  PSNR={metrics['psnr_db']:.1f}dB  MAE={metrics['mae']:.1f}",
        fill=(255, 210, 140),
    )
    return canvas


def write_html_report(report: dict, out_path: Path):
    rows = []
    for s in report["shots"]:
        m = s.get("metrics") or {}
        rel_java = os.path.relpath(s["java_png"], out_path.parent) if s.get("java_png") else ""
        rel_rust = os.path.relpath(s["rust_png"], out_path.parent) if s.get("rust_png") else ""
        rel_diff = os.path.relpath(s["diff_png"], out_path.parent) if s.get("diff_png") else ""
        rows.append(f"""
        <section class="shot">
          <h2>{html.escape(s['name'])}</h2>
          <p class="meta">
            SSIM: <b>{m.get('ssim', 'n/a')}</b> |
            PSNR: <b>{m.get('psnr_db', 'n/a')} dB</b> |
            MAE: <b>{m.get('mae', 'n/a')}</b> |
            &gt;16px: <b>{m.get('pct_px_delta_gt_16', 'n/a')}%</b> |
            Rust&minus;Java RGB bias: <code>{m.get('rust_minus_java_rgb', 'n/a')}</code>
          </p>
          <div class="grid">
            <figure><img src="{html.escape(rel_java)}"><figcaption>Java BTA 8.0.1 (OpenGL)</figcaption></figure>
            <figure><img src="{html.escape(rel_rust)}"><figcaption>Rust bta-rust (Vulkan)</figcaption></figure>
            <figure><img src="{html.escape(rel_diff)}"><figcaption>4&times; Diff Heatmap</figcaption></figure>
          </div>
        </section>
        """)
    doc = f"""<!doctype html>
<html><head><meta charset="utf-8"><title>BTA 8.0.1 Visual Parity: Java OpenGL vs Rust Vulkan</title>
<style>
  body {{ font-family: system-ui, sans-serif; background: #121316; color: #e6e8ec; margin: 24px; }}
  h1 {{ margin-top: 0; }}
  .shot {{ margin: 28px 0; padding: 16px; background: #1b1d22; border-radius: 8px; }}
  .meta {{ color: #b6bcc8; font-size: 14px; }}
  .grid {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; }}
  figure {{ margin: 0; }}
  img {{ width: 100%; border-radius: 4px; border: 1px solid #2e323c; }}
  figcaption {{ text-align: center; font-size: 12px; color: #9aa3b2; margin-top: 4px; }}
</style></head>
<body>
  <h1>BTA 8.0.1 Visual Parity — Java OpenGL vs Rust Vulkan</h1>
  <p class="meta">Java GL: <code>{html.escape(str(report.get('java_gl_renderer')))}</code> | Resolution: {report['width']}&times;{report['height']} | Render distance: {report['render_distance']} chunks</p>
  {''.join(rows)}
</body></html>
"""
    out_path.write_text(doc, encoding="utf-8")


def run_rust_shot(rust_bin: Path, shot: dict, saves_dir: Path, width: int, height: int, rd: int, out_png: Path) -> None:
    cmd = [
        str(rust_bin), "play",
        "--headless",
        "--resolution", f"{width}x{height}",
        "--render-distance", str(rd),
        "--frames", "6",
        "--screenshot", str(out_png),
    ]
    if shot.get("save"):
        cmd += ["--world", str(saves_dir / shot["save"])]
    elif shot.get("create_seed") is not None:
        cmd += ["--seed", str(shot["create_seed"])]
        wt = shot.get("world_type", "overworld")
        cmd += ["--world-type", wt]
    if shot.get("camera"):
        cam_str = ",".join(str(v) for v in shot["camera"])
        cmd += ["--camera", cam_str]
    if shot.get("time") is not None:
        cmd += ["--time", str(shot["time"])]
    if shot.get("hud"):
        cmd += ["--hud"]
    if shot.get("f3"):
        cmd += ["--f3"]
    if shot.get("dimension") is not None:
        cmd += ["--dimension", str(shot["dimension"])]
    if shot.get("weather"):
        cmd += ["--weather", str(shot["weather"])]
    for option in ("fov", "brightness", "gamma", "gui_scale", "screen"):
        if shot.get(option) is not None:
            cmd += ["--" + option.replace("_", "-"), str(shot[option])]

    # Isolate from the user's live ~/.config/bta-rust/config.json (matching BtaVisualOracle's
    # clean temp game directory) while preserving XDG_CACHE_HOME for the warm prepared cache.
    with tempfile.TemporaryDirectory(dir=OUT_ROOT, prefix="rust-config-") as cfg_dir:
        env = dict(os.environ, XDG_CONFIG_HOME=cfg_dir)
        proc = subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True, timeout=180)
    if proc.returncode != 0:
        raise RuntimeError(f"Rust shot {shot['name']} failed ({proc.returncode}):\n{shlex.join(cmd)}\n{proc.stderr}\n{proc.stdout}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", type=Path, default=Path(os.environ.get("BTA_JAR") or DEFAULT_JAR))
    parser.add_argument("--prism-root", type=Path, default=PRISM)
    parser.add_argument("--instance", type=Path, default=DEFAULT_INSTANCE)
    parser.add_argument("--saves-dir", type=Path, help="read saves from this directory instead of the Prism instance")
    parser.add_argument("--rust-bin", type=Path, default=DEFAULT_RUST_BIN)
    parser.add_argument("--width", type=int, default=1280)
    parser.add_argument("--height", type=int, default=720)
    parser.add_argument("--render-distance", type=int, default=8)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--debug-world", action="store_true", help="Run only the generated Debug world shots")
    source.add_argument("--changed-blocks", nargs="?", const="HEAD", metavar="BASE",
                        help="Compare blocks inferred from working tree changes against BASE (default HEAD)")
    parser.add_argument("--block", action="append", default=[], metavar="KEY[:META]",
                        help="Target a generated Debug block by name or ID, optionally with byte metadata (repeatable)")
    parser.add_argument("--list-shots", action="store_true", help="Print selected cameras without rendering")
    source.add_argument("--shots-file", type=Path, help="Optional JSON file overriding the default shot list")
    parser.add_argument("--full-ui", action="store_true", help="Include creative and settings screens, FOV and lighting shots")
    parser.add_argument("--extended", action="store_true", help="Include extended Nether, weather, and GUI shots")
    parser.add_argument("--only", nargs="+", help="Run only named shots")
    parser.add_argument("--java-only", action="store_true", help="Only capture Java BTA reference PNGs")
    parser.add_argument("--rust-only", action="store_true", help="Reuse existing Java reference PNGs and run Rust + diff")
    parser.add_argument("--min-ssim", type=float, default=None, help="Fail with exit 1 if any shot SSIM is below threshold")
    args = parser.parse_args()

    jar = args.jar.expanduser().resolve()
    prism_root = args.prism_root.expanduser().resolve()
    instance_dir = args.instance.expanduser().resolve()
    saves_dir = args.saves_dir.expanduser().resolve() if args.saves_dir else instance_dir / "minecraft/saves"
    rust_bin = args.rust_bin.expanduser().resolve()

    if args.block and (args.shots_file or args.debug_world):
        parser.error("--block can be used alone or with --changed-blocks")
    if args.changed_blocks or args.block:
        try:
            changes = debug_blocks.changed_lines(ROOT, args.changed_blocks) if args.changed_blocks else ()
            targets, fallback = debug_blocks.targets(ROOT, debug_blocks.registry(), args.block, changes)
        except (OSError, ValueError, subprocess.CalledProcessError) as exc:
            parser.error(str(exc))
        if not targets and not fallback:
            print("No changed Debug blocks identified. Use --block KEY[:META] for indirect changes.")
            return 77  # Tell the parity gate that no comparisons ran.
        shots = block_shots(targets)
        if fallback:
            print("Shared rendering changes detected. Including the Debug world sample.")
            cameras = {tuple(s["camera"]) for s in shots}
            shots.extend(s for s in debug_world_shots() if tuple(s["camera"]) not in cameras)
    elif args.debug_world:
        shots = debug_world_shots()
    elif args.shots_file:
        shots = json.loads(args.shots_file.read_text(encoding="utf-8"))
    else:
        shots = default_shots(saves_dir) + debug_world_shots()
        if args.extended:
            shots += extended_shots(saves_dir)
        if args.full_ui:
            shots += full_ui_shots(saves_dir)
    if args.only:
        wanted = set(args.only)
        shots = [s for s in shots if s["name"] in wanted]
    if not shots:
        print("No shots selected.", file=sys.stderr)
        return 1

    if args.list_shots:
        for shot in shots:
            print(shot["name"], shot.get("camera", ""))
        return 0
    if (args.changed_blocks or args.block or args.debug_world) and not args.rust_only:
        verify_jar(jar)

    java_dir = OUT_ROOT / "java"
    rust_dir = OUT_ROOT / "rust"
    diff_dir = OUT_ROOT / "diff"
    cmp_dir = OUT_ROOT / "compare"
    for d in (java_dir, rust_dir, diff_dir, cmp_dir):
        d.mkdir(parents=True, exist_ok=True)

    java_meta = {}
    if not args.rust_only:
        if not jar.is_file():
            print(f"FAIL BTA JAR not found: {jar}", file=sys.stderr)
            return 1
        classpath, natives_dir = collect_prism_classpath(jar, prism_root, instance_dir)
        classes_dir = compile_visual_oracle(jar, classpath)

        with tempfile.TemporaryDirectory(dir=OUT_ROOT, prefix="java-gamedir-") as tmp_dir:
            game_dir = Path(tmp_dir)
            tmp_saves = game_dir / "saves"
            tmp_saves.mkdir()
            copied_saves = set()
            java_shots = []
            for s in shots:
                out_png = java_dir / f"{s['name']}.png"
                if s.get("save") and s["save"] not in copied_saves:
                    src = saves_dir / s["save"]
                    if not src.is_dir():
                        print(f"FAIL save directory not found: {src}", file=sys.stderr)
                        return 1
                    shutil.copytree(src, tmp_saves / s["save"])
                    copied_saves.add(s["save"])
                js = dict(s)
                js["out"] = str(out_png)
                java_shots.append(js)

            manifest_path = game_dir / "manifest.json"
            manifest_path.write_text(json.dumps({
                "width": args.width,
                "height": args.height,
                "render_distance": args.render_distance,
                "shots": java_shots,
            }, indent=2), encoding="utf-8")

            java_report_path = game_dir / "java_report.json"
            full_cp = os.pathsep.join([str(classes_dir), *(str(p) for p in classpath)])
            cmd = ["java"]
            if natives_dir:
                cmd.append(f"-Djava.library.path={natives_dir}")
            cmd += [
                "-cp", full_cp, "BtaVisualOracle",
                "--game-dir", str(game_dir),
                "--manifest", str(manifest_path),
                "--report", str(java_report_path),
            ]
            print(f"Running Java BTA 8.0.1 hidden-GLFW oracle ({len(java_shots)} shots)...", flush=True)
            proc = subprocess.run(cmd, cwd=game_dir, capture_output=True, text=True, timeout=max(300, 75 * len(java_shots)))
            if proc.returncode != 0:
                print(f"FAIL Java visual oracle exited {proc.returncode}", file=sys.stderr)
                print(proc.stdout[-2000:], file=sys.stderr)
                print(proc.stderr[-2000:], file=sys.stderr)
                return 1
            if not java_report_path.is_file():
                print("FAIL Java visual oracle did not write report JSON", file=sys.stderr)
                print(proc.stdout[-2000:], file=sys.stderr)
                return 1
            java_meta = json.loads(java_report_path.read_text(encoding="utf-8"))
            shutil.copyfile(java_report_path, OUT_ROOT / "java_report.json")
            print(f"Java GL: {java_meta.get('gl_renderer')} ({java_meta.get('gl_version')})", flush=True)

    report = {
        "width": args.width,
        "height": args.height,
        "render_distance": args.render_distance,
        "java_gl_renderer": java_meta.get("gl_renderer", "cached"),
        "shots": [],
    }

    if args.java_only:
        for s in shots:
            p = java_dir / f"{s['name']}.png"
            with Image.open(p) as image:
                image.load()
                if image.size != (args.width, args.height):
                    raise ValueError(f"{p}: unexpected framebuffer size {image.size}")
            print(f"JAVA  {s['name']:<24} -> {p}")
        return 0

    if not (rust_bin.is_file() and os.access(rust_bin, os.X_OK)):
        print(f"FAIL Rust binary not found or not executable: {rust_bin}. Build with `cargo build -p bta-game`.", file=sys.stderr)
        return 1

    failed_threshold = False
    print(f"\n{'Shot':<24} {'SSIM':>7} {'PSNR':>8} {'MAE':>6} {'>16px':>7}  Rust-Java RGB bias")
    print(f"{'-'*24} {'-'*7} {'-'*8} {'-'*6} {'-'*7}  {'-'*24}")

    for s in shots:
        name = s["name"]
        java_png = java_dir / f"{name}.png"
        rust_png = rust_dir / f"{name}.png"
        diff_png = diff_dir / f"{name}_diff.png"
        cmp_png = cmp_dir / f"{name}_side_by_side.png"

        if not java_png.is_file():
            print(f"FAIL missing Java reference {java_png} (run without --rust-only first)", file=sys.stderr)
            return 1

        # Skip title screen for Rust CLI if not supported via `play --headless`
        if s.get("kind") == "title":
            continue

        run_rust_shot(rust_bin, s, saves_dir, args.width, args.height, args.render_distance, rust_png)

        java_img = Image.open(java_png)
        rust_img = Image.open(rust_png)
        metrics, heatmap = compute_metrics(java_img, rust_img)
        heatmap.save(diff_png)
        side = make_side_by_side(name, java_img, rust_img, heatmap, metrics)
        side.save(cmp_png)

        bias = metrics["rust_minus_java_rgb"]
        print(
            f"{name:<24} {metrics['ssim']:7.4f} {metrics['psnr_db']:6.2f}dB {metrics['mae']:6.2f} "
            f"{metrics['pct_px_delta_gt_16']:6.2f}%  [{bias[0]:+6.1f}, {bias[1]:+6.1f}, {bias[2]:+6.1f}]",
            flush=True,
        )
        if args.min_ssim is not None and metrics["ssim"] < args.min_ssim:
            print(f"FAIL {name}: SSIM below {args.min_ssim}", file=sys.stderr)
            failed_threshold = True

        report["shots"].append({
            "name": name,
            **{k: s[k] for k in ("world_type", "block_id", "metadata") if k in s},
            "camera": s.get("camera"),
            "time": s.get("time"),
            "hud": bool(s.get("hud") or s.get("f3")),
            "java_png": str(java_png),
            "rust_png": str(rust_png),
            "diff_png": str(diff_png),
            "side_by_side_png": str(cmp_png),
            "metrics": metrics,
        })

    report_json = OUT_ROOT / "report.json"
    report_html = OUT_ROOT / "report.html"
    report_json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    write_html_report(report, report_html)
    print(f"\nWrote visual parity report:\n  JSON: {report_json}\n  HTML: {report_html}\n  Side-by-side PNGs: {cmp_dir}")
    return 1 if failed_threshold else 0


if __name__ == "__main__":
    sys.exit(main())
