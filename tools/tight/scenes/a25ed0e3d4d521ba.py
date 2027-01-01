# SPDX-License-Identifier: GPL-3.0-or-later
"""CS_ProjectionIteration: volumes with and without solid cells (NaN), real and wide formats, edges, odd values, steps one after another.

The tight text ends a group of 64 solid cells by a count over one wave of 64 lanes. lavapipe has 8 lanes a wave, so EDITS puts a count
over the group's shared memory in its place: that runs the early end. With HX_PLAIN=1 the count stays as it is: then it never reaches
64 and the same text must be right without the early end (so it does not hang on how a driver packs its waves)."""
import os, re
import hx, numpy as np
from pathlib import Path

ROOT = Path(os.environ.get("HX_SHADERS") or hx.HERE.parents[1] / "wt/shaders/replace")
OLD = "fast-cs/a25ed0e3d4d521ba.compute.hlsl"
COUNT = """groupshared uint hx_n;
uint hx_group(bool b, bool first) { GroupMemoryBarrierWithGroupSync(); if (first) hx_n = 0u; GroupMemoryBarrierWithGroupSync(); if (b) InterlockedAdd(hx_n, 1u); GroupMemoryBarrierWithGroupSync(); return hx_n; }
"""
def EDITS(t):
    if not os.environ.get("HX_PLAIN") and (m := re.search(r"WaveActiveCountBits\((.*?)\)(?= ==| >=)", t)):
        t = t.replace(m[0], f"hx_group({m[1]}, all(gtid == 0u))").replace("groupshared float g_tile[216];", COUNT + "groupshared float g_tile[216];")
    return t

QUIET = ("all-solid", "null-target")   # solid cells only, and no target: nothing may be written
FAULTS = [
    ("the sixth two steps larger", "0.166666672f", "0.16666670f"),
    ("wrong neighbour in x", "centerIdx - 36u", "centerIdx - 35u"),
    ("group ends with one open cell", "== 64u", ">= 63u"),
    ("second channel from the source, not the target", "dstY = dstTex[p].y", "dstY = centerVal.y"),
    ("rim at the far side in z one cell short", "(gtid.z == 0u) ? -1 : 4", "(gtid.z == 0u) ? -1 : 3"),
    ("rim in x and y kept in each other's place", "uint(hx + 1) * 36u + uint(hy + 1) * 6u", "uint(hy + 1) * 36u + uint(hx + 1) * 6u"),
    ("rim in z only for the near side", "if (gtid.z < 2u)", "if (gtid.z < 1u)"),
    ("sum in another order", "(isnan(nXp) ? centerP : nXp) +\n        (isnan(nYm) ? centerP : nYm) +", "(isnan(nYm) ? centerP : nYm) +\n        (isnan(nXp) ? centerP : nXp) +"),
    ("a solid neighbour counts as nothing", "(isnan(nZp) ? centerP : nZp)", "(isnan(nZp) ? 0.0f : nZp)"),
    ("a solid cell is written", "if (solid)\n", "if (false)\n"),
    ("h from the word beside it", "168u", "164u"),
    ("the raw view's shift is lost", "uint sum = base_off + off;", "uint sum = off;"),
    ("h not squared", "-(h * h)", "-h"),
    ("group ends when only its first half is solid", "WaveActiveCountBits(solid)", "WaveActiveCountBits(solid || gtid.z > 1u)"),
    ("a null source is read one slot short", "min(table_word(tab1, 64u), NULL_SLOT)", "min(table_word(tab1, 64u), 12u)"),
    ("a null target is written one slot short", "min(table_word(tab1, 32u), NULL_SLOT)", "min(table_word(tab1, 32u), 11u)"),
    ("a shift past 2^32 wraps", "(sum < base_off) ? off : sum", "sum"),
]

NANS = np.array([0x7fc00000, 0xffc00000, 0x7f800001, 0xff812345, 0x7fffffff], "u4")
NANS16 = np.array([0x7e00, 0xfe00, 0x7c01, 0xfd23, 0x7fff], "u2")
FMT = {"rgba32f": (hx.RGBA32F, 4, "f4"), "rg32f": (hx.RG32F, 2, "f4"), "rg16f": (hx.RG16F, 2, "f2"), "rgba16f": (hx.RGBA16F, 4, "f2")}

def solids(src, where, rng):
    """NaN of every kind where `where` is set."""
    wide = src.dtype == np.float32; bits = src.view("u4" if wide else "u2"); kinds = NANS if wide else NANS16
    bits[..., 0][where] = kinds[rng.integers(0, len(kinds), where.sum())]
    return src

def job(name, src, dst, fmt, h=.5, groups=None, path="raw", base=64, same=False, null=None):
    f, _, _ = FMT[fmt]; j = hx.Job(hx.CACHE / f"a25-{name}"); j.image("src", src, f, "3d")
    if not same: j.image("dst", dst, f, "3d")
    ud = np.zeros(8, "u4"); ud[5] = base; ud[[0, 1, 2, 3, 4, 6, 7]] = 0xdead
    t = hx.Table(); t.put(base, 32, 0xffffff if null == "target" else 11); t.put(base, 64, 0xffffff if null == "source" else 12);   # a word past the heap is taken as its null slot
    shifts = np.zeros(8192, "u4"); p = np.full(1024, 7.25, "f4"); p[40:44] = (3.5, 2.5, h, 9.5)   # h at byte 168
    at = {"raw": 0, "shift": 12, "heap": 1024, "null": 0, "far": 0}[path]
    if path in ("shift", "heap"): p[:] = 7.25; p[(at + 168) // 4] = h; p[(at + 168) // 4 - 1] = 3.5
    t.put(base, 0, {"raw": 10, "shift": 10, "far": 10, "heap": 0x80000000 | (at >> 4), "null": hx.NULL}[path]); shifts[10] = {"shift": at, "far": 0xfffffff0}.get(path, 0)   # far: 168 more passes 2^32, and then byte 168 itself is read, not 152
    j.buffer("ud", ud); j.buffer("t252", t.mem); j.buffer("t253", shifts); j.buffer("param", p)
    j.view(10, "param", "raw"); j.view(hx.HEAP, "param", "raw"); j.view(11, "src" if same else "dst", "uav", "3d"); j.view(12, "src", "uav", "3d")
    j.root(0, 0, "ud"); j.root(1, 252, "t252"); j.root(1, 253, "t253")
    d, hh, w = src.shape[:3]; g = groups or tuple(max(1, (n - 2 + 3) // 4) for n in (w, hh, d))
    return name, j, tuple(int(x) for x in g), ["src" if same else "dst"]

def noise(rng, shape, fmt, scale=1.0):
    _, c, t = FMT[fmt]; return (rng.normal(size=(*shape, c)) * scale).astype(t)

def scenes():
    R = np.random.default_rng
    # 1. today's example, then every real format, with sizes that are no multiple of four
    for k, fmt in enumerate(FMT):
        for holes in (.1, .9):
            r = R(k); s = (11, 15, 22); src = solids(noise(r, s, fmt), r.random(s) < holes, r); yield job(f"{fmt}-{int(holes * 100)}", src, noise(r, s, fmt), fmt, h=.75)
    # 2. no solid cell, and nothing but solid cells
    r = R(10); s = (18, 18, 18); yield job("open", noise(r, s, "rg32f"), noise(r, s, "rg32f"), "rg32f")
    yield job("all-solid", solids(noise(r, s, "rg32f"), np.ones(s, bool), r), noise(r, s, "rg32f"), "rg32f")
    # 3. groups of every kind side by side: solid; one open cell; one solid cell; half solid in z, y, x; only the rim solid; only the rim open
    r = R(11); n = 6; s = (4 * n + 2,) * 3; w = r.random(s) < .1
    for z in range(n):
        for y in range(n):
            for x in range(n):
                c = w[4 * z + 1:4 * z + 5, 4 * y + 1:4 * y + 5, 4 * x + 1:4 * x + 5]; k = r.integers(0, 9); one = tuple(r.integers(0, 4, 3))
                if k == 0: c[:] = True
                elif k == 1: c[:] = True; c[one] = False
                elif k == 2: c[:] = False; c[one] = True
                elif k == 3: c[:] = False; c[2 * r.integers(0, 2):][:2] = True
                elif k == 4: c[:] = False; c[:, 2 * r.integers(0, 2):][:, :2] = True
                elif k == 5: c[:] = False; c[:, :, 2 * r.integers(0, 2):][:, :, :2] = True
                elif k == 6: c[:] = True; c[1:3, 1:3, 1:3] = False
                elif k == 7: c[:] = False; c[1:3, 1:3, 1:3] = True
    for fmt in ("rgba32f", "rg16f"): yield job(f"groups-{fmt}", solids(noise(r, s, fmt), w, r), noise(r, s, fmt), fmt, h=1.25)
    # 4. a dispatch far over the volume's edge: cells, rims and whole groups outside read zero
    r = R(12); s = (7, 9, 13); yield job("over-edge", solids(noise(r, s, "rg32f"), r.random(s) < .3, r), noise(r, s, "rg32f"), "rg32f", groups=(5, 4, 3))
    # 5. the longest volume there is, so the last cells lie at 2,047
    r = R(13); s = (6, 10, 2048); yield job("long", solids(noise(r, s, "rg16f"), r.random(s) < .2, r), noise(r, s, "rg16f"), "rg16f")
    # 6. odd values: both zeros, infinities, the smallest and the largest numbers, NaN divergence; with many sizes of h
    odd = np.array([0., -0., np.inf, -np.inf, 1e-45, -1e-45, 1.17549435e-38, 3.4028235e38, -3.4028235e38, 1e-20, 1., -1., 6., np.nan], "f4")
    for k, h in enumerate((0., -0., 1e-30, 1e20, np.inf, np.nan, -3.)):
        r = R(20 + k); s = (14, 14, 14); src = noise(r, s, "rgba32f"); m = r.random((*s, 4)) < .5; src[m] = odd[r.integers(0, len(odd), m.sum())]; src = solids(src, r.random(s) < .1, r)
        dst = noise(r, s, "rgba32f"); m = r.random((*s, 4)) < .5; dst[m] = odd[r.integers(0, len(odd), m.sum())]; yield job(f"odd-h{k}", src, dst, "rgba32f", h=h)
    # 7. the ways h is handed over, and a table that does not begin at a multiple of 32
    for path in ("shift", "heap", "null"):
        r = R(30); s = (10, 10, 14); yield job(f"h-{path}", solids(noise(r, s, "rg32f"), r.random(s) < .2, r), noise(r, s, "rg32f"), "rg32f", h=1.5, path=path, base=32 * 77 + 9)
    r = R(33); s = (10, 14, 10); yield job("h-far-shift", solids(noise(r, s, "rg32f"), r.random(s) < .2, r), noise(r, s, "rg32f"), "rg32f", h=1.5, path="far")
    for null in ("source", "target"):   # reads give zero, writes are dropped
        r = R(34); s = (10, 14, 10); yield job(f"null-{null}", solids(noise(r, s, "rg32f"), r.random(s) < .2, r), noise(r, s, "rg32f"), "rg32f", null=null)
    # 8. one group whose target is its source: every read comes before the first write
    r = R(31); s = (6, 6, 6); src = solids(noise(r, s, "rg32f"), r.random(s) < .2, r); yield job("in-place", src, src, "rg32f", same=True)
    # 9. steps one after another: each takes the one before it as source (by today's text) and writes over the one before that
    r = R(32); s = (18, 22, 14); w = r.random(s) < .15; w[:6] = True; a = solids(noise(r, s, "rg16f"), w, r); b = a.copy(); b[..., 0][~w] = 0
    spv = hx.compile((ROOT / OLD).read_text() + "\n")
    for k in range(4):
        x = job(f"step{k}", a, b, "rg16f", h=.9); yield x
        a, b = x[1].run(spv, x[2], ["dst"], tag="gen")["dst"].copy(), a
