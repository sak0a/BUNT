"""Offline masked depth test on Mesa llvmpipe with a byte-exact image oracle."""
import argparse
from collections import Counter
import csv
from itertools import product
import json
import os
from pathlib import Path
import re
import struct
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
SIDE = 64
PIXELS = SIDE * SIDE
ARMS = ("late", "early", "late_w", "early_w", "tag_w", "only_w", "wrong_w", "bad",
        "cutlate", "cutearly", "cutlate_w", "cuttag_w")
VIEWS = ("open", "mixed", "hidden", "equal")
OPS = ("lt", "gt")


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


def build(out, env):
    def run(*args):
        sp.run(args, cwd=out, env=env, check=True, stdout=sp.DEVNULL)

    modules = {"mesh": [], "early": ["EARLY"], "late": [], "bad": ["EARLY", "BAD"],
               "only": ["EARLY", "TAG_ONLY"], "cutlate": ["CUTOUT"], "cutearly": ["CUTOUT", "EARLY"]}
    code = {}
    for name, flags in modules.items():
        stage = "ms" if name == "mesh" else "ps"
        src = HERE / ("mesh.hlsl" if stage == "ms" else "pixel.hlsl")
        args = ["dxc", "-O3", "-T", stage + "_6_6", "-HV", "2021", "-E", "main", src]
        args.extend("-D" + flag for flag in flags)
        run(*args, "-Fo", name + ".dxil", "-Fc", name + ".asm")
        run("dxv", name + ".dxil")
        run(*args, "-spirv", "-fspv-target-env=vulkan1.3", "-Fo", name + ".spv")
        run("spirv-val", "--target-env", "vulkan1.3", name + ".spv")
        run("spirv-dis", name + ".spv", "-o", name + ".spvasm")
        if stage == "ms":
            continue
        dx = (out / (name + ".asm")).read_text()
        vk = (out / (name + ".spvasm")).read_text()
        early = "EARLY" in flags
        cuts = 0 if "TAG_ONLY" in flags else 1 + ("CUTOUT" in flags)
        if "TAG_ONLY" in flags:
            require("PushConstant" not in vk and "@dx.op.cbufferLoad" not in dx, "mask read remained")
        bits = re.findall(r"!\{i32 0, i64 (\d+)\}", dx)
        require(any(int(f) & 8 for f in bits) == early, name + " forced DXIL depth flag")
        require(vk.count("EarlyFragmentTests") == early, name + " early SPIR-V mode")
        require(vk.count("OpDemoteToHelperInvocation") == dx.count("call void @dx.op.discard")
                == cuts and "OpKill" not in vk and "OpTerminateInvocation" not in vk,
                name + " wrong discard form")
        for axis in "XY":
            require(dx.count("DerivFine" + axis + "(") == 1 and
                    vk.count("OpDPd" + axis.lower() + "Fine") == 1, name + " derivative")
        code[name] = [line for line in vk.splitlines() if "EarlyFragmentTests" not in line]
    for prefix in ("", "cut"):
        require(code[prefix + "late"] == code[prefix + "early"], "unexpected SPIR-V changes")
    run("g++", "-std=c++17", "-O2", "-Wall", "-Wextra", "-Werror", HERE / "raster.cpp",
        "-l:libvulkan.so.1", "-o", "raster")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path, help="fresh external output directory")
    cli.add_argument("--icd", type=Path, default=Path("/usr/share/vulkan/icd.d/lvp_icd.json"))
    cli.add_argument("--check-only", action="store_true", help="recheck existing readbacks")
    args = cli.parse_args()
    out = args.out.resolve()
    require(sys.platform == "linux" and not out.is_relative_to(HERE.parents[2]),
            "select an external output directory on Linux")
    if not args.check_only:
        driver = args.icd.resolve(strict=True)
        require(driver.name.startswith("lvp_icd") and driver.suffix == ".json", "select Lavapipe")
        out.mkdir(mode=0o700)
        env = dict(os.environ, TMPDIR=str(out), VK_DRIVER_FILES=str(driver),
                   VK_ICD_FILENAMES=str(driver), MESA_SHADER_CACHE_DISABLE="true", LP_NUM_THREADS="2",
                   VK_KHRONOS_VALIDATION_SYNCVAL_SHADER_ACCESSES_HEURISTIC="true")
        for key in ("VK_INSTANCE_LAYERS", "VK_ADD_DRIVER_FILES", "VK_LOADER_LAYERS_DISABLE",
                    "RADV_FORCE_FAMILY", "RADV_DEBUG"):
            env.pop(key, None)
        build(out, env)
        proc = sp.run(["./raster"], cwd=out, env=env, capture_output=True, text=True, timeout=600)
        (out / "validation.log").write_text(proc.stdout + proc.stderr)
        print(proc.stdout, end="")
        require(not proc.returncode and not proc.stderr and "llvmpipe" in proc.stdout,
                "validation failed " + proc.stderr[:1200])
    result = check_outputs(out)
    if not args.check_only:
        (out / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f'{result["renders"]} images checked, {result["changed_gradients"]} gradient controls changed')
    print(json.dumps(result["totals"], indent=2))


def reference(op, view, mask, colors):
    # All bounds here are exact dyadics. The diagonal never crosses a centre.
    background, blocker = ((1., .125) if op == "lt" else (0., .75))
    sample = .375
    clear = bytes(4)
    passed, kept, cut, wrong = [bytearray(4 * PIXELS) for _ in range(4)]
    depth = bytearray(4 * PIXELS)
    for y in range(SIDE):
        for x in range(SIDE):
            i = 4 * (y * SIDE + x)
            blocked = view == 2 or (view == 1 and 9 <= x < 31 and 7 <= y < 27)
            z = sample if view == 3 else blocker if blocked else background
            struct.pack_into("<f", depth, i, z)
            if x < 1 or y < 1 or x + y > 63 or not (sample < z if op == "lt" else sample > z):
                continue
            pixel = colors[x, y]
            passed[i:i+4] = pixel
            bit = ((1, 2), (4, 8))[y % 2][x % 2]
            if bit & mask:
                kept[i:i+4] = pixel
                if (x + 3 * y) % 5:
                    cut[i:i+4] = pixel
            if bit & (mask ^ 1):
                wrong[i:i+4] = pixel

    def writes(plane):
        result = bytearray(depth)
        for i, alive in enumerate(plane[3::4]):
            if alive:
                struct.pack_into("<f", result, 4*i, sample)
        return result

    # Coverage tested early determines both writes and precise occlusion.
    standard, faded = writes(kept), writes(cut)
    wrong_color = bytearray(kept)
    for i, alive in enumerate(wrong[3::4]):
        if not alive:
            wrong_color[4*i:4*i+4] = clear
    return {
        "late": (kept, depth, kept),
        "early": (kept, depth, passed),
        "late_w": (kept, standard, kept),
        "early_w": (kept, writes(passed), passed),
        "tag_w": (kept, standard, kept),
        "only_w": (kept, standard, kept),
        "wrong_w": (wrong_color, writes(wrong), wrong),
        "bad": (kept, depth, passed),
        "cutlate": (cut, depth, cut),
        "cutearly": (cut, depth, passed),
        "cutlate_w": (cut, faded, cut),
        "cuttag_w": (cut, standard, kept),
    }


def changed(a, b):
    if a == b:
        return 0
    return sum(x != y for x, y in zip(memoryview(a).cast("I"), memoryview(b).cast("I")))


def read(out):
    # All three planes are stored tightly packed in CSV row order.
    results = {}
    tags = bytes((x & 1) | ((y & 1) << 1) | (((x ^ y) & 1) << 2)
                 for y in range(SIDE) for x in range(SIDE))
    with (out / "queries.csv").open() as log, (out / "planes.bin").open("rb") as planes:
        for row in csv.DictReader(log):
            op, view, mask = row["op"], int(row["view"]), int(row["mask"])
            arm, measured = row["arm"], int(row["queried"])
            fields = struct.unpack("<4H", int(row["raw"]).to_bytes(8, "little"))
            expected = sum(1 << i for i, value in enumerate(fields) if value % 2)
            require(mask == expected and all((v & 0xfffe) == 0xfffe for v in fields),
                    "quad sample mask decoding")
            key = op, view, mask, arm, measured
            require(key not in results, "duplicate record")
            color, depth = planes.read(4 * PIXELS), planes.read(4 * PIXELS)
            require(len(depth) == 4 * PIXELS, "short readback")
            if arm.endswith("_w"):
                require(planes.read(PIXELS) == tags, "changed stencil plane")
            if measured:
                counts = int(row["samples"]), int(row["invocations"])
                require(all(0 <= count < (1 << 64)-1 for count in counts), "invalid query")
                require(counts[1] > 0 or not any(color[3::4]), "missing fragment invocations")
            else:
                require(row["samples"] == row["invocations"] == "", "unexpected query")
                counts = None
            results[key] = color, depth, counts
        require(planes.read(1) == b"", "extra image data")
    return results


def check_outputs(out):
    results = read(out)
    n = len(results)
    colors = {(x, y): paint(x, y) for y in range(SIDE) for x in range(SIDE)}
    pairs = dict(early="late", cutearly="cutlate", tag_w="late_w", only_w="late_w",
                 early_w="late_w", cuttag_w="cutlate_w", wrong_w="late_w")
    totals = {candidate: Counter() for candidate in pairs}
    gradients = 0
    rows = []
    for op, view, mask in product(OPS, range(4), range(16)):
        data = {}
        expected = reference(op, view, mask, colors)
        for arm in ARMS:
            key = op, view, mask, arm
            c, z, query = data[arm] = results.pop(key + (1,))
            color, depth, coverage = expected[arm]
            require(z == depth, f"{key} depth")
            require(query[0] == coverage[3::4].count(255), f"{key} precise occlusion")
            if arm == "bad":
                require(c[3::4] == color[3::4] and
                        all(c[i:i+4] == bytes(4) for i in range(0, len(c), 4) if not c[i+3]),
                        f"{key} gradient control coverage")
                errors = sum(c[i:i+2] != color[i:i+2] for i in range(0, len(c), 4) if c[i+3])
                require(bool(errors) == bool(color[3::4].count(255)), f"{key} gradient sensitivity")
                gradients += errors
            else:
                require(c == color, f"{key} color")
                require(results.pop(key + (0,)) == (c, z, None), f"{key} query affected images")
        for arm, base in pairs.items():
            c0, z0, (s0, p0) = data[base]
            c1, z1, (s1, p1) = data[arm]
            changes = changed(z0, z1)
            if arm in ("early", "cutearly", "tag_w", "only_w"):
                require(c0 == c1 and z0 == z1, f"{arm} changed a plane")
            if arm in ("tag_w", "only_w"):
                require(s0 == s1, "tagged occlusion")
            if arm in ("early_w", "cuttag_w", "wrong_w"):
                require(changes == abs(s1-s0), "writable corruption control")
            numbers = dict(cases=1, samples_before=s0, samples_after=s1,
                           invocations_before=p0, invocations_after=p1,
                           changed_occlusion=int(s0 != s1), changed_invocations=int(p0 != p1),
                           changed_depth_texels=changes, changed_color_texels=changed(c0, c1))
            totals[arm].update(numbers)
            rows.append(dict(op=op, view=VIEWS[view], mask=mask, base=base, arm=arm, **numbers))
    require(not results and gradients, "unexpected results or insensitive gradients")
    for arm in ("early_w", "cuttag_w", "wrong_w"):
        require(totals[arm]["changed_depth_texels"], "insensitive " + arm)
    for arm in ("early", "cutearly"):
        require(totals[arm]["changed_occlusion"], "insensitive occlusion query")
    return dict(renders=n, changed_gradients=gradients, totals=totals, rows=rows)


if __name__ == "__main__":
    main()
