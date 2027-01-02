#!/usr/bin/env python3
"""Turn a `pipeline-recipes.bin` of Mandy or Leonida (GPL-3.0-or-later) into a list in this layer's own form.

    python3 -I tools/pipeline_recipes.py pipeline-recipes.bin created-pipelines.bin [--drawn KEYS.txt ...]

Such a file describes pipelines: for each one a key, its stages, the BLAKE3 of each shader's container and the numbers
of its graphics state. It has no shader. Every byte is read as one of these fields, or the whole file is refused:
another length, a number that is no value of its field, or a semantic name other than D3D's common ones.

The list that is written is what `bunt-engine.exe pack-pipelines` takes. Of a container's hash the first eight bytes are kept,
which is what this layer knows a shader by. Left out are the variants a draw asks for (they come with the keys in
`known-drawn.txt`), and with `--drawn` the shadow passes of a depth bias that none of these keys has: each step of the
title's sun shadow quality has 1,250 of its own, and the title creates only those of the one it runs with.
"""
import argparse
import struct
import sys
from pathlib import Path

MAGIC, LIST = b"LNPRCP01", b"VICPSOS1"
STAGES = 8
MASKED = 0x80
NAMES = {b"POSITION", b"COLOR", b"TEXCOORD", b"NORMAL", b"TANGENT", b"BLENDWEIGHT", b"BLENDINDICES"}
# After the byte for depth bounds and the two numbers of the bias: blend (2 + 8 targets of 10), sample mask,
# rasterizer (9 without those two), depth and stencil (6 + 2 faces of 4), strip cut, topology, target count, 8 target
# formats, depth format, sample count and quality.
NUMBERS = 2 + 8 * 10 + 1 + 9 + 6 + 2 * 4 + 2 + 1 + 8 + 1 + 2


class Refused(ValueError):
    pass


class Bytes:
    def __init__(self, data):
        self.data, self.at = data, 0

    def take(self, count):
        end = self.at + count
        if end > len(self.data):
            raise Refused(f"cut short at {self.at}")
        taken, self.at = self.data[self.at:end], end
        return taken

    def numbers(self, form):
        return struct.unpack(form, self.take(struct.calcsize(form)))

    def left(self):
        return len(self.data) - self.at


def subobject(kind, data):
    return struct.pack("<II", kind, len(data)) + data


def state(at):
    """A graphics state as the subobjects the title would have given, and its depth bias."""
    bounds, clamp, slope = at.numbers("<Bff")
    v = at.numbers(f"<{NUMBERS}I")
    blend, v = v[:82], v[82:]
    mask, raster, v = v[0], v[1:10], v[10:]
    depth, (strip, topology, count), v = v[:14], v[14:17], v[17:]
    formats, depth_format, samples = v[:8], v[8], v[9:]
    if bounds > 1 or count > 8 or max(depth[4:6]) > 0xFF or max(blend[11::10]) > 0xF:
        raise Refused(f"no graphics state at {at.at}")
    layout = [b""]
    for _ in range(at.numbers("<B")[0]):
        name = at.take(at.numbers("<B")[0])
        if name not in NAMES:
            raise Refused(f"semantic {name[:64]!r}")
        layout.append(struct.pack("<I", len(name)) + name + at.take(24))
    targets = b"".join(struct.pack("<9IB3x", *blend[i:i + 10]) for i in range(2, 82, 10))
    fill, cull, ccw, bias, *rest = raster
    subobjects = [
        (8, struct.pack("<2I", *blend[:2]) + targets),
        (9, struct.pack("<I", mask)),
        (10, struct.pack("<4I2f5I", fill, cull, ccw, bias, clamp, slope, *rest)),
        (21, struct.pack("<4I2B2x8I", *depth[:4], *depth[4:6], *depth[6:]) + struct.pack("<I", bounds)),
        (13, struct.pack("<I", strip)),
        (14, struct.pack("<I", topology)),
        (15, struct.pack("<9I", *formats, count)),
        (16, struct.pack("<I", depth_format)),
        (17, struct.pack("<2I", *samples)),
        (12, struct.pack("<I", len(layout) - 1) + b"".join(layout)),
    ]
    return b"".join(subobject(*s) for s in subobjects), (bias, clamp, slope)


def recipes(data):
    """Key, shaders (stage and hash), graphics state and depth bias of each; `None` for a draw's variant."""
    at = Bytes(data)
    if at.take(8) != MAGIC:
        raise Refused("no pipeline recipes")
    last = b""
    while at.left():
        body = Bytes(at.take(at.numbers("<I")[0]))
        origin, _tags = body.numbers("<BH")
        key, count = body.take(16), body.numbers("<B")[0]
        if origin > 1 or key <= last or not 1 <= count <= STAGES:
            raise Refused(f"no recipe at {at.at}")
        last, shaders, masked = key, [], False
        for _ in range(count):
            stage, container = body.numbers("<B")[0], body.take(32)
            if stage & MASKED:
                masked = True
                body.take(4)
            if stage & ~MASKED >= STAGES:
                raise Refused(f"stage {stage}")
            shaders.append((stage & ~MASKED, container))
        flag = body.numbers("<B")[0]
        if flag > 1:
            raise Refused(f"no recipe at {at.at}")
        graphics = state(body) if flag else None
        if body.left():
            raise Refused(f"{body.left()} bytes more at {at.at}")
        yield key.hex(), None if masked else (shaders, graphics)


def convert(data, drawn=None):
    """The list, and how many were read, were variants, and have a depth bias nothing in `drawn` has."""
    kept, variants = [], 0
    for key, recipe in recipes(data):
        if recipe is None:
            variants += 1
        else:
            kept.append((key, *recipe))
    read = len(kept) + variants
    biases = {g[1] for key, _, g in kept if g and key in drawn} if drawn else None

    def wanted(graphics):
        return biases is None or not graphics or graphics[1][2] == 0 or graphics[1] in biases

    out, left = [LIST], 0
    for _, shaders, graphics in kept:
        if not wanted(graphics):
            left += 1
            continue
        body = bytes([len(shaders)])
        body += b"".join(struct.pack("<BQ", s, int.from_bytes(h[:8], "big")) for s, h in shaders)
        body += b"\1" + graphics[0] if graphics else b"\0"
        out.append(struct.pack("<I", len(body)) + body)
    return b"".join(out), (read, variants, left)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("recipes", type=Path)
    parser.add_argument("list", type=Path)
    parser.add_argument("--drawn", type=Path, nargs="*", default=[])
    args = parser.parse_args()
    drawn = {key for file in args.drawn for key in file.read_text(encoding="ascii").split()}
    try:
        data, (read, variants, left) = convert(args.recipes.read_bytes(), drawn)
    except Refused as error:
        return f"{args.recipes}: refused, {error}"
    args.list.write_bytes(data)
    print(f"{read} read, {variants} variants and {left} of a depth bias nothing drew with left out, {len(data)} bytes")
    return None


if __name__ == "__main__":
    sys.exit(main())
