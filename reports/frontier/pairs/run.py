"""Reproduce the linked mesh export screen. CPU Vulkan plus optional RADV compilation."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess as sp
import sys

import compile_pairs

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "link"))
from scan import scan_pair


def require(ok, message):
    if not ok:
        raise ValueError(message)


def verify_pairs(out):
    def shader(name):
        return (out / (name + ".dxil")).read_bytes()

    for mesh in ("full", "lean", "wrong"):
        for pixel in ("color", "water"):
            pair = mesh + "/" + pixel
            result = scan_pair(shader(mesh), shader(pixel))
            print(pair, json.dumps(result, sort_keys=True))
            if pair == "lean/water":
                require(result["status"] == "refused" and "unlinked" in result["reason"], pair)
                continue
            can_drop = pixel == "color" and mesh != "lean"
            expected = [dict(semantic="TEXCOORD", index=1, row=2)] if can_drop else []
            require(result["status"] == "ok" and result["candidates"] == expected, pair)
            require(result["declared_bytes_upper_bound"] == 2048 * can_drop, pair)
            require(result["declared_vertex_bytes"] == (4096 if mesh == "lean" else 6144), pair)
    for mesh, count in (("full", 12), ("lean", 8)):
        asm = (out / (mesh + ".asm")).read_text()
        require(asm.count("call void @dx.op.storeVertexOutput") == count, mesh + " exports")


def pixels(out):
    for name in ("full", "lean", "water", "wrong"):
        color = (out / (name + ".rgba")).read_bytes()
        depth = (out / (name + ".d32")).read_bytes()
        require(len(color) == len(depth) == 64 * 64 * 4, name)
        for i, rgba in enumerate(struct.iter_unpack("4B", color)):
            y, x = divmod(i, 64)
            u, v = (x + .5) / 64, (y + .5) / 64
            keep = (x + 3 * y) % 5 != 0
            target = (u, v, .25, 1)
            if name == "water":
                target = ((u + v) / 2, (u + v) / 2, .5, 1)
            if name == "wrong":
                target = (u / 2, v / 2, .125, 1)
            if not keep:
                target = (0, 0, 0, 0)
            require(all(abs(a - 255 * b) <= 1 for a, b in zip(rgba, target)), (name, x, y))
            z, = struct.unpack_from("=f", depth, 4 * i)
            require(z == (.375 if keep else 1), (name, x, y, z))
        print(name, "reference OK", hashlib.sha256(color).hexdigest())


def parse(log):
    stages = {}
    for stage in ("Mesh Shader as NGG", "Pixel Shader"):
        require(log.count(stage + "\ndisasm:\n") == 1, "missing or ambiguous stage")
        block = log.split(stage + "\ndisasm:\n")[1].split("\n\n")[0]
        words = re.findall(r"; ([0-9a-f]{8}(?: [0-9a-f]{8})*)\s*$", block, re.M)
        code = b"".join(struct.pack("<I", int(w, 16)) for row in words for w in row.split())
        stats = log.split("\n" + stage + ":\n*** SHADER STATS ***\n")[1].split("***")[0]
        size = int(re.search(r"^Code size: (\d+)$", stats, re.M)[1])
        require(size == len(code) > 0, f"{stage} parsed {len(code)} of {size} bytes")
        stages[stage] = code
    return stages


def compare(out, icd):
    for family in ("navi21", "navi31", "gfx1201"):
        env = dict(os.environ, VK_DRIVER_FILES=str(icd), RADV_FORCE_FAMILY=family,
                   RADV_DEBUG="shaders,shaderstats", MESA_SHADER_CACHE_DISABLE="true")
        pair = []
        for mesh in ("full", "lean"):
            log = out / f"{family}-{mesh}.log"
            with log.open("w") as stream:
                result = sp.run(["./raster", "--compile-only", mesh, "color"], cwd=out,
                                env=env, stdout=sp.PIPE, text=True, stderr=stream, check=True)
            require(f"Null hardware (RADV {family.upper()})" in result.stdout, result.stdout)
            print(result.stdout.strip())
            pair.append(parse(log.read_text()))
        for stage, code in pair[0].items():
            print(family, stage, len(code), len(pair[1][stage]), "bytes, identical",
                  code == pair[1][stage], hashlib.sha256(code).hexdigest())
            require(code == pair[1][stage], f"{family} {stage} differs, inspect compiler logs")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path, help="new directory outside the checkout")
    cli.add_argument("--radv", type=Path, help="optional Mesa RADV ICD manifest for null targets")
    args = cli.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(HERE.parents[2]), "choose external scratch")
    out.mkdir()
    sp.run([sys.executable, "-B", "-m", "unittest", "discover", "-s", HERE.parent / "link"], check=True)
    compile_pairs.build(out)
    verify_pairs(out)
    sp.run(["g++", "-std=c++17", "-O2", "-Wall", "-Wextra", "-Werror",
            HERE.parent / "raster/raster.cpp", "-l:libvulkan.so.1", "-o", out / "raster"], check=True)
    sp.run(["./raster"], check=True, cwd=out)
    pixels(out)
    if args.radv:
        compare(out, args.radv.resolve(strict=True))


if __name__ == "__main__":
    main()
