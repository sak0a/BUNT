"""Scenes for 34fb51b8a0312e82 (screen probes over time): a made-up picture, its last frame, all targets filled with noise first."""
import hx, numpy as np
OLD = "fast-cs/34fb51b8a0312e82.compute.hlsl"
OUT = ["diffP", "diffU", "specP", "specU", "spec2P", "spec2U", "specA", "outZ", "outMeta", "outNorm", "outHalf"]
TAB0, TAB1 = 0x2000, 0x6000
T0 = dict(exp=736, prevexp=1216, tilemask=1792, mat=1856, mv=2080, explut=2560, depth=2752, cbtone=3840, cbtile=3936)
T1 = dict(cam=0, prevZ=32, norm=64, curTrans=96, prevMeta=128, prevSpec=160, rough=192, halfAo=224, giflags=256, prevDiff=288, prevHalf=320, curSpec=352, curHalf=384, prevTrans=416, prevNorm=448, curDiff=480,
          outZ=512, outMeta=544, outNorm=576, spec2P=608, specP=640, specU=672, diffU=704, diffP=736, specA=768, spec2U=800, outHalf=832, cbprev=864, cbmain=896)
RAW = ("exp", "prevexp", "cam"); CBV = ("cbtone", "cbtile", "cbmain", "cbprev")

def EDITS(text):   # a text that takes the heap's far slots from the include: the numbers of today's text, which hx.py then moves
    return text.replace('#include "view_heap_layout.hlsli"', "static const uint NULL_SLOT = 999999u; static const uint HEAP_VIEW_SLOT = 606783u;")
def oct01(n):
    n = n / np.abs(n).sum(-1, keepdims=True); p = n[..., :2].copy(); t = np.clip(-n[..., 2:], 0, 1); p = p + np.where(p >= 0, t, -t); return np.clip(p * .5 + .5, 0, 1)
def e9(rgb):
    c = np.clip(rgb, 0, 65408.); m = np.maximum(c.max(-1), 1e-5); e = np.maximum(np.floor(np.log2(m)), -16) + 1 + 15; d = np.exp2(e - 15 - 9); e = np.where(np.rint(m / d) >= 512, e + 1, e); d = np.exp2(e - 24)
    q = np.minimum(np.rint(c / d[..., None]), 511).astype("u4"); return q[..., 0] | q[..., 1] << 9 | q[..., 2] << 18 | e.astype("u4") << 27
def bits(u): return np.asarray(u, "u4").view("f4")

def scene(name, w, h, *, seed=1, enable=1, pack=1, packspec=1, tile_on=0, tile=.3, sky=.15, spec=.6, trans=.15, move=0., turn=0., shake=0., wildmv=0., parallax=0., disocc=.1, disblock=0., odd_class=.06, ao=1, norm_rej=2.,
          ramp=(.45, .1), c400=(1., .5), c512z=.6, maxhist=(12, 7), histscale=1.1, rough0=.1, wide=False, extreme=0., hist=(1, 16), heap=False, nullprev=False, bad7=.1, mats=(0, 0, 0, 0, 1, 2, 3, 5, 64, 16, 19, 7, 23), zero=.05, exposure=(.5, 2.), even16=True, groups=None, lut=.8, open_=0., soft=8, roughs=range(128), wildnorm=.06):
    r = np.random.default_rng(seed); W, H = w, h; y, x = np.mgrid[:h, :w]; nx, ny = 2 * (x + .5) / W - 1, 1 - 2 * (y + .5) / H
    def blocks(size, choices): a = r.choice(choices, ((h + size - 1) // size, (w + size - 1) // size)); return np.repeat(np.repeat(a, size, 0), size, 1)[:h, :w]
    def some(p, size=1): a = r.random(((h + size - 1) // size, (w + size - 1) // size)) < p; return np.repeat(np.repeat(a, size, 0), size, 1)[:h, :w]
    def smooth(lo, hi, n=8):   # a soft field with a few values
        a = r.uniform(lo, hi, (h // n + 3, w // n + 3)); fy, fx = y / n, x / n; i, j = fy.astype(int), fx.astype(int); u, v = fx - j, fy - i; return (a[i, j] * (1 - u) + a[i, j + 1] * u) * (1 - v) + (a[i + 1, j] * (1 - u) + a[i + 1, j + 1] * u) * v
    # depth is turned around: near is large, 0 is the sky. z = -n / (0 - depth) -> cam8.x / ((cam8.y + 1) - depth)
    near = .1; z = np.exp(np.where(some(.5, 16), smooth(0, 3, soft), smooth(2, 6.5, soft))); depth = (near / z + 1e-6).astype("f4"); none = some(sky, 16) | some(sky * .3, 1); depth[none] = 0; cam8x, cam8y = -near, -1 + 1e-6; zz = np.float32(cam8x) / (np.float32(np.float32(cam8y) + np.float32(1)) - np.where(none, 1e-5, depth).astype("f4"))
    tx, ty = .9, .9 * H / W; ca, sa = np.cos(.6), np.sin(.6); R = np.array([[tx * ca, 0, -sa], [tx * sa, 0, ca], [0, ty, -.1]])   # ray = R (nx, ny, 1)
    cam = np.zeros(64, "f4"); q = cam[2:]; q[0], q[1] = cam8x, cam8y; q[2:11] = R.ravel(); cam[14] = -77.5; cam[19:21] = 1., 1.
    inv = np.linalg.inv(R); vp = np.zeros((4, 4), "f4"); vp[:3, 0], vp[:3, 1], vp[:3, 3] = inv[0], inv[1], inv[2]; vp[3] = [parallax, -parallax * .7, 0, parallax * .2]; cbprev = np.zeros(160, "f4"); cbprev[104:120] = vp.ravel()
    c = np.zeros(160, "f4"); u = c.view("u4"); c[4:8] = W, H, 1 / W, 1 / H; u[8], u[11] = enable, pack; c[31] = 9.; u[33], u[34] = maxhist; c[35] = norm_rej; c[46:48] = ramp; c[55] = ao; c[66:68] = 20., .02
    pr = R @ np.array([[np.cos(turn), 0, np.sin(turn)], [0, 1, 0], [-np.sin(turn), 0, np.cos(turn)]]); c[84:87], c[88:91], c[92:95] = pr[0], pr[1], pr[2]; c[100:102] = c400; c[122] = histscale; c[128:131] = (W + 1) // 2, (H + 1) // 2, c512z
    ct = np.zeros(256, "f4"); ct[36] = .7; ct.view("u4")[168] = packspec; tl = np.zeros(1024, "u4"); tl[630:632] = tile_on, tile_on
    # motion in parts of the picture
    mvx = np.full((h, w), move) + (r.normal(size=(h, w)) * shake) + np.where(some(wildmv, 8), r.normal(size=(h, w)) * 60, 0) + np.where(some(.3, 16), 0, smooth(-.5, .5) * (move != 0)); mvy = np.full((h, w), move * -.37) + np.where(some(.4, 16), 0, smooth(-.5, .5) * (move != 0)) + np.where(some(wildmv, 8), r.normal(size=(h, w)) * 40, 0)
    mv = np.dstack([mvx / W, mvy / H]).astype("f4")
    n = np.dstack([smooth(-1, 1, soft), smooth(-1, 1, soft), smooth(-.4, 1, soft)]) + 1e-3; n /= np.linalg.norm(n, axis=-1, keepdims=True); p = oct01(n); v = np.clip(p * 4095, 0, 4095).astype("u4"); v = v[..., 0] | v[..., 1] << 12; n8 = np.dstack([v & 255, v >> 8 & 255, v >> 16 & 255, v * 0 + 255]).astype("u1")
    mat = np.where(some(.08), r.choice(mats, (h, w)), blocks(8, mats)).astype("u4"); isa, isb = (mat & 3) == 1, (mat & 7) == 2; cl = np.where(isa, 1, np.where(isb, 2, np.where(((mat & 7) == 3) | (mat & 64 != 0), 3, 0)))
    ro = blocks(4, np.array(list(roughs))).astype("u4"); ro = np.where(some(rough0, 4), ro & 0x70, ro) | np.where(some(bad7, 8), 128, 0).astype("u4"); gi = (np.where(some(spec, 8) ^ some(.03), 4, 0) | np.where(some(trans, 8) ^ some(.03 if trans else 0), 8, 0)).astype("u4") | (r.integers(0, 4, (h, w)).astype("u4") << 4)
    if spec in (0, 1): gi = (gi & np.uint32(0xfffffffb)) | (4 if spec else 0)
    gone = some(disocc, 4) | some(disocc * .2) | some(disblock, 16); pz = (zz * np.where(gone, r.uniform(.2, 3, (h, w)), r.uniform(.995, 1.005, (h, w)))).astype("f4"); pz = np.where(some(.03), 0, pz) * np.where(some(.5, 8), 1, -1).astype("f4")
    pn = np.where(some(wildnorm)[..., None], r.random((h, w, 2)), oct01(n + r.normal(size=n.shape) * .02)); pcl = np.where(some(odd_class), r.integers(0, 4, (h, w)), cl).astype("u4"); pm = (pcl << 6) | (r.integers(0, 4, (h, w)).astype("u4") << 4) | r.integers(hist[0], hist[1], (h, w)).astype("u4")
    def light(k): a = np.exp(np.dstack([smooth(-3, 3)] * 3) + r.normal(size=(h, w, 3)) * .5) * k; a[some(zero, 2)] = 0; return a
    L = {k: light(s) for k, s in (("curDiff", 1), ("prevDiff", 1), ("curSpec", .7), ("prevSpec", .7), ("curTrans", .4), ("prevTrans", .4))}; L["prevTrans"][some(.3, 4)] = 0
    hh, hw = (h + 1) // 2, (w + 1) // 2; ha = np.dstack([r.uniform(open_, 1, (hh, hw)), np.repeat(np.repeat(zz, 1, 0), 1, 1)[::2, ::2] * r.uniform(.97, 1.03, (hh, hw)) * np.where(r.random((hh, hw)) < .1, 3, 1)]).astype("f4")
    if extreme:
        bad = np.array([np.nan, np.inf, -np.inf, -0., 1e-40, 3e38, -5., 65504., 1e-30, 7e4], "f4")
        for k in L: m = r.random((h, w, 3)) < extreme; L[k] = np.where(m, r.choice(bad, (h, w, 3)), L[k])
        m = r.random((h, w)) < extreme; pz = np.where(m, r.choice(bad, (h, w)), pz); mv = np.where((r.random((h, w)) < extreme)[..., None], r.choice(bad, (h, w, 2)), mv); ha = np.where(r.random((hh, hw, 2)) < extreme, r.choice(bad, (hh, hw, 2)), ha); pn = np.where(r.random((h, w, 2)) < extreme, r.choice(bad, (h, w, 2)), pn)
        depth = np.where((r.random((h, w)) < extreme * .3) & (depth != 0), r.choice(np.array([1e-6, 1., -0., 1e-41, .5], "f4"), (h, w)), depth)
    j = hx.Job(hx.CACHE / f"34f-{name}"); im = lambda n, a, f: j.image(n, a, f); four = lambda a: np.dstack([a, np.ones((h, w))]).astype("f4")
    im("depth", depth, hx.R32F); im("mv", mv, hx.RG32F if wide else hx.RG16F); im("norm", n8, hx.RGBA8U); im("mat", np.dstack([bits(r.integers(0, 256, (h, w))), bits(mat)]), hx.RG32F); im("rough", bits(ro), hx.R32F); im("giflags", np.dstack([bits(r.integers(0, 256, (h, w))), bits(gi)]), hx.RG32F)
    for k, a in L.items(): im(k, *((four(a), hx.RGBA32F) if wide else (e9(a), hx.E5B9G9R9F)))
    im("prevZ", pz, hx.R32F); im("prevNorm", *((pn.astype("f4"), hx.RG32F) if wide else (np.rint(pn * 65535).astype("u2"), hx.RG16U))); im("prevMeta", bits(pm), hx.R32F); im("halfAo", ha, hx.RG32F); im("explut", np.array([[lut, 9.], [5., 5.]]), hx.R32F)
    im("curHalf", bits(r.integers(0, 65536, (hh, hw))), hx.R32F); im("prevHalf", bits(r.integers(0, 65536, (hh, hw))), hx.R32F); im("tilemask", bits((r.random(((h + 15) // 16, (w + 15) // 16)) < tile) * 3), hx.R32F)
    for k in OUT:
        sh = (hh, hw) if k == "outHalf" else (h, w); f = {"diffU": 4, "specU": 4, "spec2U": 4, "specA": 4, "outNorm": 2}.get(k, 1); im(k, r.random(sh + ((f,) if f > 1 else ())), {1: hx.R32F, 2: hx.RG32F, 4: hx.RGBA32F}[f])
    t = hx.Table(); sh = np.zeros(4096, "u4"); slot = 10; big = np.zeros(4096, "f4"); at = 64
    buf = dict(cam=cam, cbmain=c, cbprev=cbprev, cbtone=ct, cbtile=tl.view("f4"), exp=np.array([*exposure, 0, 0], "f4"), prevexp=np.array([.45, 0, 0, 0], "f4"))
    for base, T in ((TAB0, T0), (TAB1, T1)):
        for k, b in T.items():
            if k in buf:
                a = buf[k]
                if heap and k != "exp": big[at // 4:at // 4 + len(a)] = a; t.put(base, b, 0x80000000 | at >> 4); at += (len(a) * 4 + 255) // 256 * 256; continue
                if k in RAW: sh[slot] = 32; a = np.r_[np.full(8, 1e9, "f4"), a]
                j.buffer("b_" + k, a); j.view(slot, "b_" + k, "raw")
            elif nullprev and k.startswith("prev") and k != "prevHalf": t.put(base, b, hx.NULL); continue
            else: j.view(slot, k, "uav" if k in OUT else "srv")
            t.put(base, b, slot); slot += 1
    j.buffer("big", big); j.view(hx.HEAP, "big", "raw"); ud = np.zeros(8, "u4"); ud[4], ud[5] = TAB0, TAB1
    j.buffer("ud", ud); j.buffer("t252", t.mem); j.buffer("t253", sh); j.root(0, 0, "ud"); j.root(1, 252, "t252"); j.root(1, 253, "t253"); j.root_sampler(0, 1, 2); j.root_sampler(1, 1, 2)
    return name, j, groups or ((w + 7) // 8, (h + 3) // 4, 1), OUT

LIST = [("still", 96, 64, dict()), ("still-wide", 96, 64, dict(seed=2, wide=True, pack=0, packspec=0, trans=.4)), ("moving", 96, 64, dict(seed=3, move=3.3, parallax=.01, wide=True)), ("moving-packed-diffuse", 96, 64, dict(seed=4, move=-7.6, parallax=.0004, pack=1, packspec=0)),
        ("moving-packed-specular", 64, 64, dict(seed=5, move=1.5, shake=.4, pack=0, packspec=1, wide=True, trans=.5)), ("out-of-picture", 96, 64, dict(seed=6, move=41., wildmv=.5, wide=True)), ("sky", 64, 32, dict(seed=7, sky=1.)), ("half-sky", 96, 64, dict(seed=8, sky=.5, pack=0, wide=True)),
        ("tiles", 96, 64, dict(seed=9, tile_on=1, move=.6, wide=True)), ("first-frame", 64, 48, dict(seed=10, enable=0, trans=.4)), ("first-frame-no-views", 64, 48, dict(seed=11, enable=0, nullprev=True, pack=0, wide=True, trans=.4)), ("no-history", 64, 48, dict(seed=12, disocc=1., wide=True, trans=.3)),
        ("blocks-without-history", 96, 64, dict(seed=13, disblock=.5, move=2.2, trans=.3)), ("odd-size", 77, 45, dict(seed=14, move=1.1, tile_on=1, wide=True)), ("no-specular", 64, 48, dict(seed=15, spec=0, trans=0)), ("all-specular", 64, 48, dict(seed=16, spec=1, trans=1, wide=True, rough0=0)),
        ("no-normals", 64, 48, dict(seed=17, norm_rej=0., wide=True, wildnorm=.95, disocc=0., pack=0)), ("negative-normals", 64, 48, dict(seed=18, norm_rej=-1., wide=True)), ("no-occlusion", 64, 48, dict(seed=19, ao=0, wide=True, move=.3)), ("ramp-without-width", 64, 48, dict(seed=20, ramp=(.2, .2), wide=True)), ("ramp-down", 64, 48, dict(seed=21, ramp=(-.1, .6), wide=True, hist=(0, 16))),
        ("turning", 64, 48, dict(seed=22, turn=.07, move=4., wide=True, trans=.4)), ("extreme", 96, 96, dict(seed=23, extreme=.04, wide=True, trans=.5, move=.5, disocc=0.)), ("extreme-packed", 96, 64, dict(seed=24, extreme=.01, wide=True, trans=.4, move=.5, disocc=0., pack=1)), ("title-normals", 96, 64, dict(seed=32, norm_rej=50., move=.4, parallax=.0003, soft=64, open_=.8, wide=True)), ("nan-depth-history", 64, 48, dict(seed=33, extreme=.15, wide=True, move=.2, disocc=0., soft=64)), ("roughness-scale-below-zero", 96, 64, dict(seed=34, c512z=-.5, wide=True, trans=.3, move=.3, sky=.05, soft=64, open_=.9, ramp=(.3, .9), disocc=.02, mats=(0, 0, 0, 1, 2, 3, 19), hist=(3, 16))), ("heap-constants", 64, 48, dict(seed=25, heap=True, move=.7, wide=True)),
        ("caps-of-one", 64, 48, dict(seed=26, maxhist=(1, 1), wide=True, trans=.4)), ("cap-of-zero", 64, 48, dict(seed=27, maxhist=(0, 2), wide=True, trans=.4)), ("far-right", 3840, 24, dict(seed=28, move=2.7, parallax=.002, wide=True)), ("far-down", 24, 2160, dict(seed=29, move=2.7, parallax=.002, wide=True)), ("black", 64, 48, dict(seed=30, zero=1., wide=True, trans=.5)), ("dark-curve", 64, 48, dict(seed=31, lut=0., exposure=(0., 1.), trans=.5))]
def scenes():
    for name, w, h, k in LIST: yield scene(name, w, h, **k)
def likely(w=96, h=64, **k):   # nearer to a picture of the game: open half-resolution occlusion, settled history, a fifth sky
    return scene("likely", w, h, **{**dict(seed=60, sky=.2, disocc=.04, odd_class=.02, move=1.7, parallax=.0002, norm_rej=50., spec=.6, trans=.04, open_=.9, bad7=.05, mats=(0, 0, 0, 1, 2, 3, 19), rough0=.02, soft=96, roughs=[a << 4 | b for a in (4, 5, 6, 7) for b in (8, 10, 12, 14, 15)], histscale=1.5, ramp=(.25, .6), c512z=.3, hist=(4, 16), tile_on=1, tile=0.), **k})
def full(w=3840, h=2160): return scene(f"full-{w}", w, h, seed=40, move=5.3, parallax=.003, disblock=.1, tile_on=1)
FAULTS = [
    ("one tap past the right edge is taken", "(uint)(basePos.x + 1) < (uint)maxCoordI.x", "(uint)(basePos.x + 1) <= (uint)maxCoordI.x"),
    ("tile mask forgotten", "clears = tileMask != 0u;", "clears = false;"),
    ("fold of an octahedral normal the wrong way", "float4 ox = ex - with_sign_of(t, ex);", "float4 ox = ex + with_sign_of(t, ex);"),
    ("surface class of a tap not asked", "bool4 tapKept = tapClass == surfaceClass;", "bool4 tapKept = tapClass != 77u;"),
    ("a NaN normal throws a tap out (today it stays)", "!and(ndot < 0.75f, useNormals)", "or(ndot >= 0.75f, !useNormals)"),
    ("normals asked although the title switched them off", "!and(ndot < 0.75f, useNormals)", "!(ndot < 0.75f)"),
    ("confidence although the title switched the normals off", "select(any(tapValid), 1.0f, 0.0f)), 0.0f);", "select(any(tapValid), 1.0f, 0.0f)), 1.0f);"),
    ("no guard of a tap with weight 0 against infinity", "bool4 pos = (w > 0.0f);", "bool4 pos = true;"),
    ("occlusion 0 and not 1 where no half-resolution tap passes", "(hw.x + hw.y + hw.z + hw.w), 1.0f);", "(hw.x + hw.y + hw.z + hw.w), 0.0f);"),
    ("a tap without specular light counts for the history of it", "prevHadSpec = gPrevDepth < 0.0f;", "prevHadSpec = gPrevDepth < 1e30f;"),
    ("the taps that are left do not add up to one", "select(any(specW != reprojW), 1.0f / specWSum, 1.0f)", "1.0f"),
    ("history of specular light read only when all lanes want it", "WaveActiveAnyTrue(hasSpec & mayBlend)", "WaveActiveAllTrue(hasSpec & mayBlend)"),
    ("history of translucent light read only when all lanes want it", "WaveActiveAnyTrue(hasTrans & (blendFactor > 0.0f))", "WaveActiveAllTrue(hasTrans & (blendFactor > 0.0f))"),
    ("occlusion read only when all lanes want it", "WaveActiveAnyTrue(useAo & mayBlend)", "WaveActiveAllTrue(useAo & mayBlend)"),
    ("the bound of the history count a little too high", "* specHistFactor < 1.99f", "* specHistFactor < 2.5f"),
    ("the bound without a roughness scale below 0", "(reprojConf * max(1.0f, 1.0f - cbMain512.z))", "(reprojConf)"),
    ("slots of the packed and the plain specular target swapped", "tab1_512.w, tab1_768.y", "tab1_768.y, tab1_512.w"),
    ("a lane without translucent light writes a one", "uint   transPacked = 0u;", "uint   transPacked = 1u;"),
    ("last frame's half-resolution word one place off", "round(prevPixF * 0.5f)", "floor(prevPixF * 0.5f)"),
    ("direction of last frame's ray without its sign", "prevRay * (-maxPrevDepth)", "prevRay * maxPrevDepth"),
    ("exposure of last frame taken from this one", "gDiffG, gDiffB) * prevExp", "gDiffG, gDiffB) * expCur.x"),
    ("curve scale without the texel", "float tonemapScale = curveScale * curveTexel;\n        float3 curSpec", "float tonemapScale = curveScale;\n        float3 curSpec")]
