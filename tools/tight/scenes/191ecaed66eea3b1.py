# SPDX-License-Identifier: GPL-3.0-or-later
"""Made-up inputs for 191ecaed66eea3b1 (the sun's shadow): a small town (ground, houses, poles, sky) seen by a camera,
four cascades drawn of it by marching the light, and "noise" scenes where every input is random. All constants are ours."""
import os
import numpy as np, hx
OLD = "fast-cs/191ecaed66eea3b1.compute.hlsl"
ALLOW, SHARE = {}, 0.0
FAULTS = [
    ("barrier behind the marks left out", "        if (far_hit)\n            InterlockedOr(wave_marks[(path_b ? 4u : 0u) + (gi >> 6u)], 1u);\n    }\n    GroupMemoryBarrierWithGroupSync();\n", "        if (far_hit)\n            InterlockedOr(wave_marks[(path_b ? 4u : 0u) + (gi >> 6u)], 1u);\n    }\n"),
    ("marks of the wrong 64 threads", "InterlockedOr(wave_marks[(path_b ? 4u : 0u) + (gi >> 6u)], 1u);", "InterlockedOr(wave_marks[(path_b ? 4u : 0u) + (gi >> 7u)], 1u);"),
    ("marks of path A read for path B", "go_on = wave_marks[(path_b ? 4u : 0u) + (gi >> 6u)] != 0u;", "go_on = wave_marks[gi >> 6u] != 0u;"),
    ("material 4 no longer on path B", "MAT_SUB_MARKS = 0x101c189cu", "MAT_SUB_MARKS = 0x101c188cu"),
    ("material 23 without its depth", "MAT_ALT_DEPTH = 0x01800010u", "MAT_ALT_DEPTH = 0x01000010u"),
    ("rings skipped a little too early", "pen > 0.031250f", "pen > 0.0625f"),
    ("one tap 1 % further out", "0.1575180000f", "0.1591180000f"),
    ("tail skipped in spite of a signed sample", " && (signs >> 31u) == 0u", ""),
    ("full light before the fade is full", "fade_add >= 1.0f", "fade_add >= 0.9f"),
    ("blocker search dropped too soon", "< 1.99f", "< 4.0f"),
    ("entity flags of the wrong stencil", "turned && has_sub && (stencil_lo == 0u)", "turned && has_sub && (stencil_lo == 2u)"),
    ("neighbours' normal for the wrong bit", "(stencil_y & 64u) != 0u", "(stencil_y & 32u) != 0u"),
    ("depth scale of the next cascade", "cas_z_scale = sc1.z", "cas_z_scale = sc2.z"),
    ("mist without the cloud's part", "soft_att = vmax(soft_att, att);", "soft_att = att;"),
    ("cloud not on dim pixels", "if (cloudy && 0.0001f < csm_vis)", "if (cloudy && 0.01f < csm_vis)"),
    ("mask read with stencil bit 3", "if (!is_c3 && (stencil_y & 8u) == 0u)", "if (!is_c3)"),
    ("tile mark of turned pixels lost", "used_pcss = true;", "used_pcss = !turned;"),
    ("normal decoded 1 of 1,000,000 off", "float ox = fmad(0.000488400517f", "float ox = fmad(0.0004884f"),
    ("place past 1,023 cut", "float(w_jit.x + p.x)", "float(w_jit.x + (p.x & 1023u))"),
    ("last step of the tail missing", "EIGHT(GO_SLAB)", "FOUR(GO_SLAB) GO_SLAB(4) GO_SLAB(5) GO_SLAB(6)"),
    ("widest sun taken although a constant is negative", "pen_a.x >= 0.0f && pen_a.y >= 0.0f && pen_z_s >= 0.0f", "true"),
    ("mist flag 0x20 without 8", "(flags & 0x28u) == 0x28u", "(flags & 0x20u) != 0u"),
    ("plain product with a normal that is NaN", "mul_legacy(ndotv, rough_bias)", "mul_fin(ndotv, rough_bias)"),
    ("half of -0 is -0", "rcp_(half_of(hi.w))", "rcp_(mul_legacy(hi.w, 0.5f))"),
]
# No scene shows this one: a ray part of exactly 0 at an infinite distance whose other parts do not hide it. The old rule is kept there by
# reasoning alone. NOT_SEEN=1 runs it too.
NOT_SEEN = [("old multiply lost where the place is infinite", "float3 pos_v = float3(mul_legacy(lin_z, ray_x)", "float3 pos_v = float3(mul_fin(lin_z, ray_x)")]
FAULTS += [("two normals that cancel", "return float3(mul_legacy(inv, x), mul_legacy(inv, y), mul_legacy(inv, z));", "return float3(mul_fin(inv, x), mul_fin(inv, y), mul_fin(inv, z));")]   # seen by "normals-cancel"
if os.environ.get("NOT_SEEN"): FAULTS += NOT_SEEN
FAULTS = [f for f in FAULTS if os.environ.get("FAULT", "") in f[0]]                      # FAULT=<part of a name>: only those
def EDITS(t):
    """The heap's far slots as the runner has them (4,093 is the title's end). DEAL=1: the threads dealt to the lanes in another order."""
    t = t.replace('#include "view_heap_layout.hlsli"', "static const uint NULL_SLOT = 4095u, TITLE_LIMIT = 4093u, HEAP_VIEW_SLOT = 4094u;")
    a = "uint gi : SV_GroupIndex)\n{\n"; assert t.count(a) == 1
    return t.replace(a, "uint gi_in : SV_GroupIndex)\n{\n    uint gi = (gi_in * 37u + 11u) & 255u;\n") if os.environ.get("DEAL") else t
def unit(v): v = np.asarray(v, "f8"); return v / np.linalg.norm(v, axis=-1, keepdims=True)
L = unit([.45, .35, -.62]); LR = unit(np.cross(L, [0, 0, 1.])); LU = np.cross(LR, L)      # the way the light goes, and its picture's axes
CAM = np.array([3., -40., 9.]); HALF = np.array([9., 30., 90., 260.]); DEEP = 700.; SM = 160
FWD = unit([.08, 1., -.12]); RIGHT = unit(np.cross(FWD, [0, 0, 1.])); UP = np.cross(RIGHT, FWD)
def town():
    r = np.random.default_rng(5); n = 512; h = np.zeros((n, n))                            # 1 m cells from (-256, -100)
    for _ in range(90):
        x, y, a, b = r.integers(0, n - 30), r.integers(20, n - 30), r.integers(6, 26), r.integers(6, 26); h[y:y + b, x:x + a] = r.uniform(3, 45)
    for _ in range(260): h[r.integers(40, n), r.integers(120, 400)] = r.uniform(2, 9)
    h[:, 246:270] = 0; h[70:72, 258:260] = 4; h[95:97, 250:252] = 7; return h
H = town()
def height(p):
    i = np.floor(p[..., 0] + 256).astype(int); j = np.floor(p[..., 1] + 100).astype(int); ok = (i >= 0) & (i < 512) & (j >= 0) & (j < 512)
    return np.where(ok, H[np.clip(j, 0, 511), np.clip(i, 0, 511)], 0.)
_cas = None
def cascades():
    """Depth of the first thing the light meets, 0..1 over DEEP metres around the camera; one picture per cascade, top to bottom."""
    global _cas
    if _cas is None:
        out = []
        for r in HALF:
            g = (np.arange(SM) + .5) / SM - .5; x, y = np.meshgrid(g, g); o = CAM + (x[..., None] * LR + y[..., None] * LU) * 2 * r
            o = o + L * ((60. - o[..., 2]) / L[2])[..., None]; t = np.zeros(x.shape); live = np.ones(x.shape, bool)
            for _ in range(230):
                p = o + L * t[..., None]; live &= p[..., 2] > height(p); t = np.where(live, t + .45, t)
            p = o + L * t[..., None]; out.append(((p - CAM) @ L) / DEEP + .5)
        _cas = np.concatenate(out).astype("f4")
    return _cas
def see(w, h, ys=None, xs=None, tan=(.95, .55)):
    """Distance along the view, normal and a surface number for each pixel; ys, xs: only this part of a larger picture."""
    ys = np.arange(h) if ys is None else ys; xs = np.arange(w) if xs is None else xs
    nx = (xs + .5) * 2 / w - 1; ny = 1 - (ys + .5) * 2 / h; X, Y = np.meshgrid(nx, ny); d = X[..., None] * RIGHT * tan[0] + Y[..., None] * UP * tan[1] + FWD
    z = np.full(X.shape, .6); live = np.ones(X.shape, bool); last = z.copy()
    for _ in range(420):
        p = CAM + d * z[..., None]; live &= (p[..., 2] > height(p)) & (z < 1500); last = np.where(live, z, last); z = np.where(live, z * 1.018 + .01, z)
    sky = z >= 1500; lo, hi = last, z
    for _ in range(14): m = (lo + hi) / 2; p = CAM + d * m[..., None]; free = p[..., 2] > height(p); lo, hi = np.where(free, m, lo), np.where(free, hi, m)
    p = CAM + d * hi[..., None]; q = CAM + d * lo[..., None]; top = height(q) == height(p); ax = np.floor(p[..., 0]) != np.floor(q[..., 0])
    n = np.where(top[..., None], [0, 0, 1.], np.where(ax[..., None], -np.sign(d[..., :1]) * [1., 0, 0], -np.sign(d[..., 1:2]) * [0, 1., 0]))
    s = (np.floor(p[..., 0] / 9) * 7 + np.floor(p[..., 1] / 9) * 13 + np.where(top, 0, 5)).astype(int); return np.where(sky, np.inf, hi), n, s, sky
def oct12(n):
    a = np.abs(n).sum(-1, keepdims=True); m = n / a; o = m[..., :2]; f = (1 - np.abs(o[..., ::-1])) * np.where(o >= 0, 1, -1); o = np.where(m[..., 2:] < 0, f, o)
    q = np.clip(np.round((o + 1) * 2047.5), 0, 4095).astype(int); v = q[..., 0] | q[..., 1] << 12; return np.stack([v & 255, v >> 8 & 255, v >> 16], -1).astype("u1")
def bits(x): return np.asarray(x, "u4").view("f4")
T0 = [0x60, 0xa0, 0x120, 0x140, 0x1e0, 0x220, 0x260, 0x2c0, 0x320, 0x340, 0x360, 0x380, 0x3c0, 0x3e0, 0x420, 0x440, 0x480, 0x4a0, 0x4c0, 0x4e0, 0x520, 0x540, 0x560, 0x5e0, 0x680, 0x6a0, 0x6e0, 0x720, 0x740, 0x760, 0x780, 0x7c0, 0x7e0, 0x840, 0x860, 0x880, 0x8a0]
T1 = [0x0, 0x20, 0x80, 0xc0, 0xe0, 0x100, 0x120]
def scene(name, w, h, noise=False, part=None, cflags=0, near=.15, real=False, **o):
    """part: (x0, y0, w, h) in tiles of a w x h picture (the rest stays empty); o: changes to the constants and the switches below."""
    r = np.random.default_rng(len(name) * 97 + w); j = hx.Job(hx.CACHE / f"191-{name}"); g = dict(mode1=False, b9=False, b2=False, csm=1, fade=1, count=4., zmetric=0, coarse=1, s89=0, cloud=.3, ao=.5, atm=0, mask324=1., pen=(5., 7., 4., 3.), op=.8, lift=.0, dither=.04, ids=None, lod=0, zero=None, light=L, step2=0, flat=False, zscale=(1, 1, 1, 1), hole=False, swap=0, marks=False, bare=False, texels={}); g.update(o)
    nw, nh = (w + 15) // 16, (h + 15) // 16; X0, Y0, PW, PH = [16 * v for v in (part or (0, 0, nw, nh))]; X1, Y1 = min(w, X0 + PW), min(h, Y0 + PH); xs, ys = np.arange(X0, X1), np.arange(Y0, Y1); S = (Y1 - Y0, X1 - X0)
    def full(a, t):
        b = np.zeros((h, w) + a.shape[2:], t); b[Y0:Y1, X0:X1] = a; return b
    z, n, s, sky = see(w, h, ys, xs)
    if noise:
        b = np.kron(r.integers(0, 1 << 30, (S[0] // 8 + 1, S[1] // 8 + 1)), np.ones((8, 8), int))[:S[0], :S[1]]; n = unit(r.normal(size=S + (3,))); n[b % 3 == 0] = [0, 0, 1]; z = np.where(b % 5 == 0, r.uniform(.3, 400, S), z); z = np.where(np.isfinite(z), z, 2000.); sky = (b % 11 == 0) & (r.random(S) < .8); s = b
    if g["flat"]: n[...] = [0, 0, 1]
    if g["hole"]: z = np.where(r.random(S) < .2, np.inf, z)                                 # depth where the distance is infinite, on things that are not sky
    soft = r.normal(size=S + (3,)) * (.35 if noise else .02); gn = unit(n + soft)
    ids = np.array(g["ids"] if g["ids"] is not None else [0, 9, 10, 0, 13, 0, 4, 2, 8, 0])[s % (len(g["ids"]) if g["ids"] is not None else 10)]
    if noise: ids = np.where(r.random(S) < .15, r.integers(0, 32, S), (s >> 7) % 32)
    sten = np.where(sky, 7, np.array([0, 0, 0, 1, 2, 3, 0, 5, 4, 6, 0])[s % 11]) | np.where(s % 7 == 3, 8, 0) | np.where(s % 13 == 5, 64, 0)
    u8 = lambda *c: full(np.stack([np.broadcast_to(x, S) for x in c], -1).astype("u1"), "u1")
    rough = np.where(s % 9 == 2, 255, r.integers(20, 250, S)); bias = np.where(s % 4 == 1, 128, r.integers(0, 256, S)); q = oct12(gn) * (0 if g["bare"] else 1)   # no normal written: (0, 0, -1)
    j.image("gb680", u8(rough, q[..., 0], q[..., 1], q[..., 2]), hx.RGBA8U); j.image("gb3c0", u8(1, 2, 3, ids | (s % 8 << 5)), hx.RGBA8U); j.image("gb560", u8(bias, 9, s % 13, s % 3), hx.RGBA8U)
    sub = np.where(s % 3 == 0, r.integers(0, 256, S), np.where(s % 3 == 1, 0, 200)); j.image("gb440", u8(r.integers(0, 256, S), r.integers(0, 256, S), r.integers(0, 256, S), sub), hx.RGBA8U)
    o2 = oct12(unit(n + r.normal(size=S + (3,)) * .3)); ow = np.where(s % 5 == 0, 255, r.integers(0, 256, S)); j.image("gb480", u8(o2[..., 0], o2[..., 1], o2[..., 2], ow), hx.RGBA8U)
    j.image("gb740", u8(np.where(s % 6 == 1, 255, r.integers(0, 256, S)), np.where(s % 6 == 1, 7 + 8 * (s % 2), r.integers(0, 16, S)), np.where(s % 7 == 1, 255, r.integers(0, 256, S)), np.where(r.random(S) < .4, 0, r.integers(0, 256, S))), hx.RGBA8U)
    flag = np.where((s % 6 == 2) & (r.random(S) < .7), -1., 1.); d = np.where(np.isfinite(z), near / z, 0.).astype("f4") * flag; d = np.abs(d) * np.where(r.random(S) < .012, -1, 1) if g["marks"] else d; j.image("depth", full(d.astype("f4"), "f4"), hx.R32F); j.image("alt", full(np.abs(d * r.uniform(.9, 1, S)).astype("f4"), "f4"), hx.R32F)
    if g["marks"]: d = -np.abs(d) * r.choice([1, 1.01], S)                                   # few marks in the depth (1.2 %), so often half a console wave alone has one; the far depths nearly all have the sign
    elif noise: d = np.where(r.random(S) < .1, -np.abs(d), d)
    j.image("contact", full(np.where((r.random(S) < .06) & (noise or g["ids"] is not None), d * 1.02, d).astype("f4"), "f4"), hx.R32F)
    j.image("stencil", full(np.stack([np.zeros(S, "f4"), bits(sten | (s % 2 << 4))], -1), "f4"), hx.RG32F)
    hh, hw = (h + 1) // 2, (w + 1) // 2; zh = np.zeros((hh, hw), "f4"); big = full(np.where(np.isfinite(z), z, 9999.).astype("f4"), "f4"); t = big[::2, ::2]; zh[:t.shape[0], :t.shape[1]] = t; zh *= r.choice([1, 1, 1.03, 1.3], zh.shape).astype("f4"); j.image("halfz", zh, hx.R32F)
    if g["s89"]: zh = np.zeros((h, w), "f4"); hh, hw = h, w
    hv = np.where(r.random(zh.shape) < .5, 0, r.integers(0, 256, zh.shape)) | np.where(np.kron(r.random((hh // 8 + 1, hw // 8 + 1)) < .25, np.ones((8, 8), bool))[:hh, :hw], 1 << 13, 0) | 0x4100; j.image("halfao", bits(hv), hx.R32F)
    j.image("blue", r.integers(0, 65536, (1, 64, 64)), hx.R16U); pm = np.where(s % 5 == 0, 0, np.where(s % 5 == 1, 255, r.integers(0, 256, S))); j.image("penmask", full(pm.astype("u1"), "u1"), hx.R8U)
    c = cascades().copy() if not noise else np.clip(cascades() + np.kron(r.normal(size=(SM // 2, SM // 8)) * .01, np.ones((8, 8))), 0, 1).astype("f4"); j.image("shadow", c, hx.R32F)
    e = np.pad(c.reshape(4, SM, SM), ((0, 0), (8, 8), (8, 8)), "edge"); lo = np.full((4, SM // 4, SM // 4), 9., "f4"); hi = -lo
    for a in range(0, 20, 1):
        for b in range(0, 20, 1): v = e[:, a:a + SM:4, b:b + SM:4]; lo, hi = np.minimum(lo, v), np.maximum(hi, v)
    j.image("coarse", np.stack([lo, hi], -1).reshape(SM, SM // 4, 2), hx.RG32F)
    col = np.where(np.kron(r.random((SM // 8, SM // 16)) < .3, np.ones((32, 16), bool)), c - .01, 1.).astype("f4"); j.image("colz", col, hx.R32F); j.image("tint", r.integers(0, 256, (64, 64, 4)), hx.RGBA8U)
    for k in ("cloud", "detail", "a340", "a380", "a4c0", "a720"): v = r.random((32, 32, 4)).astype("f4"); v[r.random((32, 32, 4)) < (.02 if k in g["texels"] else 0)] = g["texels"].get(k, 0); j.image(k, v, hx.RGBA16F)
    j.image("outv", np.full((h, w), .3) if real else np.full((h, w, 4), .3), hx.R8U if real else hx.RGBA32F); j.image("outc", np.full((h, w, 4), 77 if real else .7), hx.RGBA8U if real else hx.RGBA32F)
    nt = [(x, y) for y in range(Y0 // 16, (Y0 + PH) // 16) for x in range(X0 // 16, (X0 + PW) // 16)]; r.shuffle(nt) if noise else None
    fl = lambda x, y: (8 if r.random() < g["cloud"] else 0) | (r.choice([4, 0x2000, 0x2004]) if r.random() < g["ao"] else 0) | 0x10
    tiles = np.zeros(3 * nw * nh + 64 + len(nt), "u4"); base = 3 * nw * nh + 16; tiles[:base] = r.integers(0, 1 << 30, base) & ~0x4000; tiles[base + 3:base + 3 + len(nt)] = [x | y << 8 | int(fl(x, y)) << 16 for x, y in nt]; j.buffer("tiles", tiles)
    f = lambda k: np.zeros(k, "f4"); R = r.normal
    light = f(96); light[68:71] = g["light"]; lst = np.zeros(80, "u4"); lst[8] = 12345; lst[2 * 3] = base
    vw = f(40); vw[2:13] = [-near, -1, *np.stack([RIGHT * .95, UP * .55, FWD], -1).ravel()]; vw[17:21] = [w, h, 1 / np.float32(w), 1 / np.float32(h)]
    cs = f(160); li = np.stack([LR, LU, L]); cs[[0, 4, 8]] = li[0]; cs[[1, 5, 9]] = li[1]; cs[[2, 6, 10]] = li[2]; cs[11] = g["dither"]; cs.view("u4")[[15, 34, 113]] = [g["csm"], g["fade"], g["zmetric"]]; cs[35] = g["count"]; cs[19] = .05
    cs[20:28] = [1., 1.5, .5, 0, *g["pen"]]; cs[28:32] = [300, 280, 260, 240]; off = np.array([[.02, -.03, .5], [.1, .05, .5], [-.12, .2, .5], [.1, .15, .5]])
    for i in range(4): cs[36 + 4 * i:39 + 4 * i] = [.5 / HALF[i], .5 / HALF[i], g["zscale"][i] / DEEP]; cs[52 + 4 * i:55 + 4 * i] = off[i] * [0, 0, 1]
    cs[68:80] = [.0002, .0004, .0008, .0016, .0006, .001, .002, .004, .002, .003, .006, .012]; cs[84:88] = [1.2, 0, 1 / SM, 1 / SM]; cs[132:144] = [.004, .001, .0005, .5, -.001, .005, .0002, .5, .0003, .0001, .004, 2.]
    atm = f(140); atm[48:51] = [4, -30, 1]; atm[90:92] = [0, FWD[0]]; atm[94:96] = [0, FWD[1]]; atm[98:100] = [0, FWD[2]]; atm[102:104] = [near, 0]
    vc = f(160); vc[[0, 1, 2]] = RIGHT; vc[3] = .95; vc[[4, 5, 6]] = UP; vc[7] = .55; vc[8:11] = -FWD; vc[12:15] = CAM; vc[15] = -1; vc[16:18] = [.3 / w, -.2 / h]; vc[22] = g["lift"]
    vc[24:28] = [.02, .96, g["op"] ** 2, .004]; vc[28:32] = [.01, .01, -.1, 0]; vc[38], vc[39], vc[45], vc[46] = .7, .0125, .05, .97; vc[60:63] = [.95, .01, .9]; vc.view("u4")[63] = cflags | (32 if g["mode1"] else 0) | (512 if g["b9"] else 0) | (4 if g["b2"] else 0)
    vc[64:70] = [30, 200, .93, .03, .5, .6]; vc.view("u4")[[70, 73, 74]] = [g["s89"] | 1, g["coarse"], g["step2"]]
    vc[124:140] = [RIGHT[0] / .95, UP[0] / .55, 0, FWD[0], RIGHT[1] / .95, UP[1] / .55, 0, FWD[1], RIGHT[2] / .95, UP[2] / .55, 0, FWD[2], 0, 0, near, 0]
    mist = f(480); mist.view("u4")[463] = g["atm"]; mist[464:468] = [.02, .03, .05, 40.]; mist[460:463] = [.03, .02, .01]; mist[448:456] = [.1, .2, .3, .4, .5, .6, .7, 0]; sky8 = f(8); sky8[:] = [-200, -150, 500, 400, -120, -100, 250, 200]
    hair = f(32); hair[14:22] = [.4, 7.3, .35, 0, 0, 0, 1.3, .6]; hair[22] = 2.5; heap = np.zeros(160, "u4"); heap[134] = 60; cl = f(160); cl[145:147] = [.2, .1]
    mi = f(400); mi[77] = .6 / 4; mi[331] = g["mask324"]; mi.view("u4")[[380, 383, 384]] = [r.integers(0, 1 << 20), 5, 11]
    pick = np.zeros(16, "u4"); pick[0] = 3 | 64; frames = R(size=(2048, 8)).astype("f4"); frames[:, :3] = unit(frames[:, :3]); frames[:, 3:6] = unit(frames[:, 3:6]); ent = r.integers(0, 1 << 31, (1024, 12)).astype("u4"); ent[:, 3] = r.integers(0, 64, 1024) << 16 | 77
    ent2 = np.zeros((64, 8), "u4"); ent2[:, 6] = r.integers(0, 4, 64) << 20 | 0xfff; bm = r.integers(0, 1 << 32, w * h // 32 + 4, dtype="u8").astype("u4")
    if g["zero"]:   # constants of a strange scene
        for name2, k, v in g["zero"]: locals()[name2][k] = v
    sh = np.zeros(4096, "u4"); t0, t1 = 640, 3200; t = hx.Table(); slot = {}; at = [10]
    def put(base, byte, res, *kind, shift=0):
        k = at[0]; at[0] += 1; j.view(k, res, *kind); sh[k] = shift; t.put(base, byte, k); return k
    heapb = [np.zeros(0, "u1")]                                                            # constant views in place in the heap view, and as views of their own
    def cbv(base, byte, nm, a, place):
        a = np.ascontiguousarray(a)
        if place ^ g["swap"]: o0 = sum(len(b) for b in heapb); heapb.append(np.pad(a.view("u1").ravel(), (0, -a.nbytes % 16))); t.put(base, byte, 0x80000000 | o0 >> 4)
        else: j.buffer(nm, a); put(base, byte, nm, "raw")
    def raw(base, byte, nm, a, shift): j.buffer(nm, np.concatenate([np.full(shift // 4, 0x7fc00000, "u4"), np.ascontiguousarray(a).view("u4").ravel()])); put(base, byte, nm, "raw", shift=shift)
    raw(t0, 0x60, "ent2", ent2, 8); raw(t0, 0x120, "cl", cl, 4); raw(t0, 0x140, "mi", mi, 12); raw(t0, 0x1e0, "frames", frames, 0); raw(t0, 0x220, "bm", bm, 8); raw(t0, 0x260, "ent", ent, 4); raw(t1, 0, "light", light, 4); raw(t1, 0x20, "lst", lst, 0); raw(t1, 0x80, "vw", vw, 8)
    j.buffer("bits", bm); put(t0, 0xa0, "bits", "typed", hx.R32UI); put(t0, 0x780, "tiles", "rwtyped", hx.R32UI)
    for b, nm in {0x2c0: "detail", 0x320: "stencil", 0x340: "a340", 0x360: "shadow", 0x380: "a380", 0x3c0: "gb3c0", 0x3e0: "tint", 0x420: "colz", 0x440: "gb440", 0x480: "gb480", 0x4a0: "alt", 0x4c0: "a4c0", 0x4e0: "cloud", 0x520: "coarse", 0x540: "depth", 0x560: "gb560", 0x680: "gb680", 0x6a0: "halfz", 0x6e0: "halfao", 0x720: "a720", 0x740: "gb740", 0x760: "penmask"}.items(): put(t0, b, nm, "srv", "2d")
    put(t0, 0x5e0, "blue", "srv", "2da"); put(t0, 0x7c0, "outc", "uav", "2d"); put(t0, 0x7e0, "outv", "uav", "2d"); j.view(60, "contact", "srv", "2d")
    cbv(t0, 0x840, "hair", hair, 0); cbv(t0, 0x860, "mist", mist, 1); cbv(t0, 0x880, "heapc", heap, 0); cbv(t0, 0x8a0, "sky8", sky8, 1); cbv(t1, 0xc0, "pick", pick, 0); cbv(t1, 0xe0, "cs", cs, 1); cbv(t1, 0x100, "atmo", atm, 0); cbv(t1, 0x120, "vc", vc, 1)
    j.buffer("heapb", np.concatenate(heapb)); j.view(hx.HEAP, "heapb", "raw"); ud = np.zeros(8, "u4"); ud[4], ud[5], ud[7] = t0, t1, 3
    j.buffer("ud", ud); j.buffer("t252", t.mem); j.buffer("t253", sh); j.root(0, 0, "ud"); j.root(1, 252, "t252"); j.root(1, 253, "t253")
    j.root_sampler(0, 1, 0); j.root_sampler(1, 1, 2); j.root_sampler(2, 0, 2); j.root_sampler(3, 1, 2, 3); j.root_sampler(4, 0, 3)
    return name, j, (len(nt), 1, 1), ["outv", "outc", "tiles"]
def scenes():
    yield scene("town", 320, 176)
    yield scene("town-probe", 320, 176, mode1=True, lift=.1)
    yield scene("edge-odd", 251, 133, ao=1., s89=0, b9=True, step2=1, op=1., count=3.)
    yield scene("s89-b2", 240, 135, ao=1., s89=2, b2=True, cflags=16, cloud=1., zmetric=1)
    yield scene("noise", 256, 144, noise=True, mode1=True, b2=True, mask324=.5, zmetric=1, ao=.7, atm=0x3b)
    yield scene("noise-mist", 200, 120, noise=True, atm=0x0b, mask324=.5, coarse=0, cflags=16, ao=1., lift=.2)
    yield scene("noise-far", 200, 120, noise=True, atm=0x11, count=3., b9=True, mode1=True, fade=1, pen=(9., 9., 9., 9.))
    yield scene("no-cascades", 160, 90, csm=0, mode1=True, ao=1.)
    yield scene("no-fade", 160, 90, fade=0, noise=True, atm=1, dither=.3, zscale=(.8, 1.1, .9, 1.2))
    yield scene("hair", 192, 96, ids=[21, 22, 29, 21, 22], mode1=True, atm=3)
    yield scene("ids", 256, 128, ids=list(range(32)), ao=1., mask324=.2, swap=1)
    yield scene("lit", 128, 64, flat=True, cloud=0., ao=0., ids=[0], light=unit([.05, .02, -1.]))
    yield scene("zeros", 160, 90, noise=True, ao=1., zero=[("light", slice(68, 70), [0, -0.]), ("vc", slice(12, 15), -0.), ("vc", 9, 0.), ("cs", slice(0, 3), [-0., 0., 0.]), ("cs", slice(52, 54), -0.), ("vw", 5, -0.), ("vc", 24, 0.), ("vc", 27, 0.)])
    yield scene("infinite", 161, 91, noise=True, mode1=True, hole=True, zero=[("vc", slice(0, 3), [1, 0, 0]), ("vc", slice(4, 7), [0, 0, 1]), ("vc", slice(8, 11), [0, -1, 0]), ("vc", slice(16, 18), 0.), ("vc", 12, 0.), ("vc", 27, 0.)])
    yield scene("odd-numbers", 160, 90, noise=True, zero=[("vw", 3, -1 + .15 / 50), ("cs", 28, np.inf), ("vc", 28, np.inf), ("cs", 84, 0.)])
    odd = dict(noise=True, ao=.5, cloud=1.)                                                 # numbers the title is not known to have, and edges of the program's rules
    yield scene("endless-sun", 96, 64, noise=True, bare=True, zero=[("light", slice(69, 71), np.inf)])
    yield scene("negative-sun", 96, 64, **odd, atm=3, zero=[("cs", 21, -.9)])
    yield scene("negative-sun-x", 96, 64, **dict(odd, cloud=0.), zero=[("cs", 20, -2.)])
    yield scene("mist-20", 96, 64, **odd, atm=0x21)
    yield scene("mist-minus-0", 96, 64, **odd, atm=0x0b, zero=[("sky8", 7, -0.)])
    yield scene("empty-frames", 128, 96, noise=True, ao=1., cloud=1., atm=3, mask324=.5, cflags=16, b2=True, b9=True, s89=2, ids=[21, 22, 29, 4, 3], zero=[("frames", slice(None), 0.)])
    yield scene("empty-frames-probe", 128, 96, noise=True, mode1=True, ao=1., cloud=1., atm=0x3b, mask324=.5, cflags=16, b2=True, zero=[("frames", slice(None), 0.)])
    yield scene("detail-infinite", 128, 64, noise=True, ids=[21, 22], ao=1., texels=dict(detail=np.inf))
    yield scene("normals-cancel", 96, 64, noise=True, ao=.5, cloud=.5, ids=[21, 22, 21, 29], zero=[("hair", 14, 1e25)])   # a detail so strong that the normal's length overflows
    yield scene("marks", 96, 64, noise=True, mode1=True, marks=True, ao=0., cloud=0.)
    yield scene("corner-1440p", 2560, 1440, part=(150, 82, 10, 8), real=True, mode1=True)
    yield scene("corner-2160p", 3840, 2160, part=(229, 128, 11, 7), real=True, atm=3)
