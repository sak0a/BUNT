"""Compare a quad-uniform branch with ordinary shading on Mesa llvmpipe."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
SIDE = 64
CASES = ("nofade", "low", "high", "edge")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def f32(x):
    return struct.unpack("=f", struct.pack("=f", x))[0]


def paint(x, y):
    """The UV plane spans the 64-pixel viewport. Its gradients are constant."""
    u = (x + .5) / SIDE + .25
    v = (y + .5) / SIDE + .5

    def step(a, b, scale):
        cross = f32(b * f32(scale))
        square = f32(f32(a * a) * f32(.21))
        return f32(f32(cross + square) + f32(.07)) % 1

    for _ in range(7):
        u, v = step(u, v, 1.71), step(v, u, 1.93)
    return bytes((64, 128, round(255 * f32(u * v)), 255))


def visible(case, x, y):
    # Barycentric half spaces evaluated at pixel centres.
    if x + .5 < 1 or y + .5 < 1 or x + y + 1 >= 64.5:
        return False
    if case == "nofade":
        return True
    if case == "low":
        return (x + 3*y) % 11 != 0
    lane = x % 2 + 2 * (y % 2)
    if (x + 3*y) % 5 == 0:
        return False
    if case == "high":
        return lane in (0, 2) and ((x >> 3) + (y >> 3)) % 4 == 0
    require(case == "edge", "unknown case")
    return lane in (0, 3)


def reference(case, occluded, colors):
    rgba, depth = bytearray(), bytearray()
    for y in range(SIDE):
        for x in range(SIDE):
            front = occluded and 9 <= x < 31 and 7 <= y < 27
            live = not front and visible(case, x, y)
            rgba.extend(colors[x, y] if live else bytes(4))
            depth.extend(struct.pack("=f", .125 if front else .375 if live else 1))
    return bytes(rgba), bytes(depth)


def check_outputs(out):
    colors = {(x, y): paint(x, y) for y in range(SIDE) for x in range(SIDE)}
    rows = []
    for case in CASES:
        for view in ("open", "occluded"):
            rgba, depth = reference(case, view == "occluded", colors)
            images = {}
            for variant in ("base", "vote", "bad"):
                stem = f"{case}_{variant}_{view}"
                color = (out / (stem + ".rgba")).read_bytes()
                z = (out / (stem + ".d32")).read_bytes()
                require(z == depth, stem + " depth")
                require(len(color) == len(rgba) and color[3::4] == rgba[3::4], stem + " alpha")
                if variant != "bad":
                    require(color == rgba, stem + " reference color")
                images[variant] = color
            changed = 0
            for i in range(0, len(rgba), 4):
                if rgba[i + 3]:
                    changed += images["bad"][i:i+2] != rgba[i:i+2]
                else:
                    require(images["bad"][i:i+4] == bytes(4), "negative control wrote clear texels")
            require(changed, f"{case} {view} insensitive gradient control")
            rows.append(dict(case=case, view=view, live=rgba[3::4].count(255),
                             changed_gradients=changed, pixels=SIDE * SIDE,
                             rgba_sha256=hashlib.sha256(rgba).hexdigest(),
                             d32_sha256=hashlib.sha256(depth).hexdigest()))
    return rows


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path, help="new external output directory")
    cli.add_argument("--icd", type=Path, default=Path("/usr/share/vulkan/icd.d/lvp_icd.json"))
    args = cli.parse_args()
    out, driver = args.out.resolve(), args.icd.resolve(strict=True)
    require(sys.platform == "linux" and not out.is_relative_to(HERE.parents[2]),
            "select a new external output directory on Linux")
    require(driver.name.startswith("lvp_icd") and driver.suffix == ".json", "use Mesa Lavapipe")
    env = dict(os.environ, VK_DRIVER_FILES=str(driver), VK_ICD_FILENAMES=str(driver),
               VK_KHRONOS_VALIDATION_SYNCVAL_SHADER_ACCESSES_HEURISTIC="true",
               MESA_SHADER_CACHE_DISABLE="true")
    for key in ("VK_INSTANCE_LAYERS", "VK_ADD_DRIVER_FILES", "VK_LOADER_LAYERS_DISABLE",
                "RADV_FORCE_FAMILY", "RADV_DEBUG"):
        env.pop(key, None)
    sp.run([sys.executable, "-B", HERE.parent / "quad/run.py", out, "--build-only"],
           env=env, check=True)
    env["TMPDIR"] = str(out)
    sp.run(["g++", "-std=c++17", "-O2", "-Wall", "-Wextra", "-Werror", HERE / "raster.cpp",
            "-l:libvulkan.so.1", "-o", "raster"], cwd=out, env=env, check=True)
    run = sp.run(["./raster"], cwd=out, env=env, capture_output=True, text=True, timeout=90)
    (out / "validation.log").write_text(run.stdout + run.stderr)
    print(run.stdout, end="")
    require(not run.returncode and not run.stderr and "llvmpipe" in run.stdout and
            run.stdout.count("exact=4096") == 8, f"raster validation failed {run.stderr[:1200]}")
    results = check_outputs(out)
    (out / "readback.json").write_text(json.dumps(results, indent=2) + "\n")
    print("Matched RGBA8 and D32 references for all eight pairs and detected eight gradient controls.")


if __name__ == "__main__":
    main()
