"""Scenes for f0c91b4d2578f5bf (material masks): made-up picture layers, buffers and tables."""
import atexit, os, shutil
import hx, numpy as np
WORK = hx.CACHE / f"f0c-{os.getpid()}"; atexit.register(shutil.rmtree, WORK, True)   # a folder of its own for each process, as several may run at once
OLD = "fast-cs/f0c91b4d2578f5bf.compute.hlsl"
OUT = ["half", "class_", "specnr", "clr128", "diffnr", "gi", "clr224"]
TAB0, TAB1 = 0x2000, 0x8000
# byte places in table 0 (views) and what stands there
T0 = dict(b1=64, bits=416, b2=480, mat=704, env=768, eye=992, b0=1344, micro=1472, tilemask=1664, meta=1728, water=1952, gb0=2336, wd1=2656, spec=3008, gb1=3488,
          depth=3520, alt=3968, aux=4000, water2=4064, norm=4672, ext=5056, wd0=5248, cb5504=5504, cb5568=5568, cbtile=5664, cb5696=5696)
T1 = dict(cam=0, half=32, class_=64, specnr=96, clr128=128, diffnr=160, gi=192, clr224=224, cbcam=256)
RAW = ("mat", "env", "eye", "b0", "b1", "b2", "cam"); CBV = ("cb5504", "cb5568", "cbtile", "cb5696", "cbcam")
PLAIN = (0, 2, 3, 4, 5, 8, 9); COAT = (1, 13, 14, 15, 16, 17); SPECIAL = (6, 7, 10, 11, 12, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31)

def EDITS(text):   # the tight text names the far slots of the heap in an include: the same numbers as in today's text, which hx.py then moves
    return text.replace('#include "view_heap_layout.hlsli"', "static const uint NULL_SLOT = 999999u; static const uint HEAP_VIEW_SLOT = 606783u;")

def half(x): return int(np.array([x], "f2").view("u2")[0])
def oct_encode(n):
    n = n / np.abs(n).sum(-1, keepdims=True); p = n[..., :2].copy(); t = np.clip(-n[..., 2:], 0, 1); p = p + np.where(p >= 0, t, -t)
    u = np.clip((p * .5 + .5) * 4095, 0, 4095).astype("u4"); v = u[..., 0] | (u[..., 1] << 12); return np.stack([v & 255, v >> 8 & 255, v >> 16 & 255], -1).astype("u1")

def scene(name, w, h, *, cam=None, seed=1, mats=range(32), group=8, mix=.3, sky=.3, skyedge=.1, tile=0., tile_on=1, flags5696=2, alt=1, rt=1, filt=1, wet=.4, wetval=None, water=.3,
          mask=None, types=(0, 1, 2, 3, 4, 5, 6, 7), planar=1., env1608=1., env1612=.5, thresh=.1, bias=0., rough=None, hi=False, shift=0, wide=True, root=0, lohi=(.1, .6), plane_z=-1., surf=3.5,
          extreme=False, raw_normals=.1, aux16=40, pix_bits=.5, aux_y=None, spec_w=None, curves=None, groups=None, frame=7, aniso=None, shared=.0):
    r = np.random.default_rng(seed); cw, ch = cam or (w, h); f = lambda a: np.asarray(a, "f4")
    def blocks(n, size, choices):   # one choice a block, as a picture has them
        a = r.choice(choices, ((h + size - 1) // size, (w + size - 1) // size)); return np.repeat(np.repeat(a, size, 0), size, 1)[:h, :w]
    def some(p, size=1): return blocks(0, size, [1, 0] if p == .5 else np.r_[np.ones(max(0, round(p * 100)), int), np.zeros(round(100 - p * 100), int)]).astype(bool)
    mats = np.asarray(list(mats)); m = blocks(0, group, mats); m = np.where(some(mix, group) & some(.5), r.choice(mats, (h, w)), m).astype("u1")
    near, far = .05, 8000.; z = np.exp(r.uniform(np.log(.4), np.log(4000), (h, w)))
    ca, sa = np.cos(.7), np.sin(.7); tx, ty = .9, .9 * ch / cw; rows = np.array([[tx * ca, 0, -sa, ], [tx * sa, 0, ca], [0, ty, -.15]])   # ray = rows * (x, y, 1)
    cb = np.zeros(64, "f4"); cb[4:13] = rows.ravel(); cb[13], cb[14] = near, far; cb[17:21] = cw, ch, 1 / cw, 1 / ch
    y, x = np.mgrid[:h, :w]; nx, ny = 2 * (x + .5) / cw - 1, 1 - 2 * (y + .5) / ch; ray = np.stack([nx, ny, np.ones_like(nx)], -1) @ rows.T
    meta = blocks(0, 4, types).astype("u4"); meta = np.where(some(.15), r.choice(types, (h, w)), meta).astype("u4") | (r.integers(0, 32, (h, w)).astype("u4") << 3)
    # the flat mirror: z = -1.5 below the camera, seen by type 6; its four sides let about half of it through
    pn, pd = np.array([0, 0, 1.]), 1.5; d = ray @ pn; zp = np.where(d < -1e-3, -pd / np.where(d < -1e-3, d, 1), z); flat = ((meta & 7) == 6) & some(.8); z = np.where(flat, np.clip(zp, .2, 4000) * np.where(some(.9), 1, 1.3), z)
    depth = (far * near / z - near) / (far - near); none = some(sky, 8) | some(skyedge, 1) | some(.05, 3); depth = np.where(none, 0, depth)
    env = np.zeros(512, "f4"); e32 = env.view("u4"); mw, mh = mask or (w, (h + 15) // 16); env[88] = planar; env[131:134] = pn; env[135] = pd; env[220] = surf; e32[225:227] = mw, mh
    for i, p in enumerate(([1, .1, 0, 6], [-1, .1, 0, 9], [.1, 1, 0, 6], [.1, -1, 0, 30])): env[189 + 4 * i:193 + 4 * i] = p
    e32[380] = frame; env[397:400] = .05, .9, .2; env[402], env[403] = env1608, env1612
    mat = np.zeros(256, "f4"); m32 = mat.view("u4"); mat[78:81] = .45, .62, .35; mat[107] = .7; m32[112] = half(lohi[0]) | half(lohi[1]) << 16; m32[126] = half(thresh) << 16 | 0x1234
    c5 = np.zeros(256, "f4"); u5 = c5.view("u4"); c = curves if curves is not None else dict(a=(-2, 1.9, -1.5, 1.7), b=(-3, 1.2, -2, 1.0), c=(-2.5, 2., -1.2, 1.5), d=(-3, 2.2, -4, 2.))
    c5[48:52] = c["a"]; c5[64:68] = c["b"]; c5[76:80] = c["c"]; c5[184:188] = c["d"]; u5[96], u5[98] = frame * 3 + 2, alt; c5[104] = bias; u5[127] = rt; u5[174] = filt
    c55 = np.zeros(64, "f4"); c55[7], c55[8] = .3, 1.4; c55[12:16] = .15, .8, .35, 6.; c55[16:20] = .2, .6, .7, 0; c55[20:23] = 1.3, .8, 2.2
    ct = np.zeros(1024, "f4"); ct.view("u4")[630] = tile_on; ct[588] = plane_z; ct[467] = 2.25
    c56 = np.zeros(64, "u4"); c56[15] = flags5696; cc = np.zeros(128, "f4"); cc[50] = -1.7
    rgb = lambda hi=255: r.integers(0, hi + 1, (h, w, 4)).astype("u1")
    n = r.normal(size=(h, w, 3)); n += np.repeat(np.repeat(r.normal(size=((h + 3) // 4, (w + 3) // 4, 3)) * 2, 4, 0), 4, 1)[:h, :w]; n8 = oct_encode(n); n8 = np.where(some(raw_normals)[..., None], rgb()[..., :3], n8)
    n2 = np.where(some(.3)[..., None], n8, oct_encode(n + r.normal(size=(h, w, 3)) * .4))
    gb0 = rgb(); gb0[..., 3] = m | (r.integers(0, 8, (h, w)) << 5).astype("u1")
    wv = some(wet, 8) & some(.8); gb1 = np.dstack([n2, np.where(wv, r.integers(0, 256, (h, w)) if wetval is None else wetval, 255).astype("u1")])
    nr = np.dstack([r.choice([0, 30, 128, 200, 238, 245, 250, 255], (h, w)).astype("u1") if rough is None else r.integers(rough[0], rough[1] + 1, (h, w)).astype("u1"), n8])
    spec = rgb(); spec[..., 3] = np.where(some(.3, 2), 0, spec[..., 3]) if spec_w is None else spec_w
    aux = rgb(); aux[..., 1] = np.where(some(.5, 4), 0, aux[..., 1]) if aux_y is None else aux_y; a16 = r.integers(0, aux16, (h, w)); a16 = np.where(some(.1), 65535, a16); aux[..., 2], aux[..., 3] = a16 & 255, a16 >> 8
    ext = rgb(); ext[..., 0] = np.where(some(.1), 255, ext[..., 0]); ext[..., 1] = np.where(some(.3), ext[..., 1] | 7, ext[..., 1]); ext[..., 2] = np.where(some(.2), r.choice([0, 3, 5, 255], (h, w)), ext[..., 2])
    wm = (r.integers(0, 65536, (mh, mw)).astype("u4") & r.integers(0, 65536, (mh, mw)).astype("u4")) * (r.random((mh, mw)) < water * 2); wm = np.where(r.random((mh, mw)) < water / 2, 65535, wm).astype("u4"); wm2 = r.integers(0, 65536, (mh, mw)).astype("u4")
    bits = np.where(r.random((cw * ch + 31) // 32 + 4) < pix_bits, r.integers(0, 2 ** 32, (cw * ch + 31) // 32 + 4, dtype="u4"), 0).astype("u4")
    b0 = np.zeros((aux16 + 8) * 12, "u4"); b0[7::12] = r.integers(0, 24, len(b0[7::12])).astype("u4") << 16 | 77; b1 = np.zeros(25 * 104, "u4"); b1[89::104] = r.integers(0, 30, 25); b2 = np.zeros(40 * 15, "f4"); b2[13::15] = r.random(40)
    ey = r.normal(size=(2048 if not hi else 64, 8)).astype("f4"); ey[::7] = 0; ey[3::11, :3] = ey[3::11, 3:6]
    micro = r.integers(0, 256, (16, 16, 4)).astype("u1"); tm = (r.random(((h + 15) // 16, (w + 15) // 16)) < tile).astype("u4") * 5
    alt_ = np.where(some(.2), -depth, depth * r.uniform(.5, 1, (h, w))); w0 = np.where(some(.5, 4), depth * r.uniform(1, 3, (h, w)), 0); w1 = np.where(some(.4, 4), depth * r.uniform(1, 3, (h, w)), 0)
    if extreme:
        bad = f([np.nan, np.inf, -np.inf, -0., 1e-40, 3e38, -1.]); depth = np.where(some(.1), r.choice(bad, (h, w)), depth); alt_ = np.where(some(.1), r.choice(bad, (h, w)), alt_); w0 = np.where(some(.1), r.choice(bad, (h, w)), w0); w1 = np.where(some(.1), r.choice(bad, (h, w)), w1)
    j = hx.Job(WORK / name); B = lambda a: np.ascontiguousarray(a).view("f4")   # whole numbers are carried as bits in a float layer, as the program reads them
    for k, a, fm in (("depth", f(depth), hx.R32F), ("alt", f(alt_), hx.R32F), ("wd0", f(w0), hx.R32F), ("wd1", f(w1), hx.R32F), ("tilemask", B(tm), hx.R32F), ("water", B(wm), hx.R32F), ("water2", B(wm2), hx.R32F),
                     ("meta", np.dstack([f(r.random((h, w))), B(meta)]), hx.RG32F), ("micro", micro, hx.RGBA8U)): j.image(k, a, fm)
    for k, a in (("gb0", gb0), ("gb1", gb1), ("norm", nr), ("spec", spec), ("aux", aux), ("ext", ext)):
        if extreme: a = a.astype("f4") / f(255); a = np.where((r.random(a.shape) < .03), r.choice(f([np.nan, np.inf, -np.inf, -0., 1e-40, 7., -2., .5]), a.shape), a); j.image(k, a, hx.RGBA32F)
        else: j.image(k, a, hx.RGBA8U)
    for k in OUT:
        sh = ((h + 1) // 2, (w + 1) // 2) if k == "half" else (h, w)
        if wide: j.image(k, np.broadcast_to(f([3.25, -1.5, 9., 77.]), sh + (4,)).copy(), hx.RGBA32F)
        else:
            fm = dict(half=hx.R32F, gi=hx.R32F, class_=hx.R16U).get(k, hx.RGBA8U if k in ("specnr", "diffnr") else hx.R32F); t, c = hx.dtype_of(fm); j.image(k, np.full(sh + ((c,) if c > 1 else ()), 7, t), fm)
    bufs = dict(cam=cb, mat=mat, env=env, eye=ey, b0=b0, b1=b1, b2=b2, cb5504=c5, cb5568=c55, cbtile=ct, cb5696=c56, cbcam=cc); slot = 10; tab = hx.Table(4096); t253 = np.zeros(4096, "u4"); big = [np.zeros(64, "u1")]; at = 64
    place = {}
    for k, a in bufs.items():
        if hi:   # as the engine hands over a buffer without a view of its own: an address in the one view of everything
            b = np.frombuffer(a.tobytes(), "u1"); b = np.r_[b, np.zeros(-len(b) % 64, "u1")]; big.append(b); place[k] = 0x80000000 | at >> 4; at += len(b)
        else:
            s = shift if k in RAW else 0; j.buffer(k, np.r_[np.full(s // 4, 0x7fc01234, "u4"), np.frombuffer(a.tobytes(), "u4")]); j.view(slot, k, "raw"); t253[slot] = s; place[k] = slot; slot += 1
    if hi: j.buffer("big", np.concatenate(big)); j.view(hx.HEAP, "big", "raw")
    for k in ("depth", "alt", "wd0", "wd1", "tilemask", "water", "water2", "meta", "micro", "gb0", "gb1", "norm", "spec", "aux", "ext"): j.view(slot, k, "srv"); place[k] = slot; slot += 1
    j.buffer("bits", bits); j.view(slot, "bits", "typed", hx.R32F); place["bits"] = slot; slot += 1
    for k in OUT: j.view(slot, k, "uav"); place[k] = slot; slot += 1
    for k, b in T0.items(): tab.put(TAB0, b, place[k])
    for k, b in T1.items(): tab.put(TAB1, b, place[k])
    j.buffer("ud", np.array([0, 0, 0, 0, TAB0, TAB1, root, 0], "u4")); j.buffer("t252", tab.mem); j.buffer("t253", t253); j.root(0, 0, "ud"); j.root(1, 252, "t252"); j.root(1, 253, "t253"); j.root_sampler(0, 1, 0)
    return name, j, groups or ((w + 7) // 8, (h + 7) // 8, 1), OUT

MIRROR = dict(a=(-.2, .05, -.3, .1), b=(-3, .1, -2, .05), c=(-.4, .1, -.1, .05), d=(-3, 1.2, -4, 1.))   # curves that turn most texels away from traced reflections
def scenes():
    yield scene("mixed", 256, 128, tile=.1)
    yield scene("kinds", 264, 136, seed=2, mix=0, sky=.05, skyedge=.02, group=4)
    yield scene("plain-dry", 128, 64, seed=3, mats=[0], wet=0, water=0, sky=0, skyedge=0, types=(1,), filt=0)
    yield scene("plain-wet", 128, 64, seed=33, mats=[0, 3, 5], wet=.9, water=.2, sky=.1, skyedge=0)
    yield scene("all-sky", 64, 32, seed=4, sky=1, tile=.5)
    yield scene("tiles-skipped", 64, 32, seed=5, tile=1, sky=.2)
    yield scene("odd-size", 133, 67, seed=6)
    yield scene("smaller-view", 160, 96, seed=7, cam=(149, 91), mask=(140, 5), tile_on=0, tile=.5, alt=0)
    yield scene("far-right", 3840, 24, seed=8, cam=(3840, 2160), sky=.1, mask=(3840, 135))
    yield scene("far-down", 24, 2160, seed=9, cam=(3840, 2160), sky=.1, mask=(3840, 135), aux16=12)
    yield scene("wide-1440", 2560, 16, seed=10, cam=(2560, 1440), sky=.1, flags5696=0, frame=61)
    yield scene("heap-words", 128, 128, seed=11, hi=True, aux16=12)
    yield scene("shifts-rt-off", 128, 128, seed=12, shift=12, rt=0, root=1)
    yield scene("no-filter", 128, 128, seed=13, filt=0, planar=0., root=1, env1608=.5)
    yield scene("mirror", 256, 128, seed=14, rough=(215, 255), curves=MIRROR, sky=.05, bias=-.01, env1608=1.2, env1612=0.)
    yield scene("mirror-wet", 256, 128, seed=15, rough=(235, 255), curves=MIRROR, sky=.05, wet=.9, water=.6, types=(1, 2, 4, 6), bias=-.05, thresh=.45)
    yield scene("mirror-unfiltered", 128, 128, seed=16, rough=(215, 255), curves=MIRROR, sky=.05, filt=0, wet=.5, root=1, mats=(0, 2, 3, 10, 13, 18, 19, 20, 21, 22, 29), bias=-.03)
    yield scene("same-steps", 128, 128, seed=17, lohi=(.25, .25), mats=(7, 18, 19, 20), wet=.7, thresh=.5039, water=.1)
    yield scene("type-two-wet-coat", 128, 128, seed=18, types=(2,), wet=.8, mats=COAT + (0, 7, 20))
    yield scene("foliage-eyes-cars", 192, 128, seed=19, mats=(6, 21, 22, 29), group=2, types=(1, 5, 2, 4), wet=.6)
    yield scene("single-texels", 128, 128, seed=20, mix=1, sky=.02, skyedge=.4)
    yield scene("extreme", 192, 128, seed=21, extreme=True, bias=.03)
    yield scene("real-formats", 320, 184, seed=22, wide=False, tile=.05)
    if os.environ.get("HX_BIG"): yield scene("whole-4k", 3840, 2160, seed=23, wide=False, tile=.05, aux16=12)

FAULTS = [   # (what, text, in its place): one a part of the program
    ("kind 2 taken for one without layers", "0x207fe086u", "0x207fe082u"),
    ("kind 12 loses flag 16", "0x10001818u", "0x10000818u"),
    ("kind 27 loses flag 16", "0x08000020u", "0x00000020u"),
    ("eye kinds one off", "(matId - 21u) < 2u", "(matId - 21u) < 1u"),
    ("quad asks only to the side", "q |= QuadReadAcrossY(q);", ""),
    ("quad asks up and down twice", "q |= QuadReadAcrossX(q);", "q |= QuadReadAcrossY(q);"),
    ("texels without depth join the half-size mask", "uint q = active ? ", "uint q = true ? "),
    ("one tile for 8x8", "int3(gid.xy >> 1u, 0)", "int3(gid.xy, 0)"),
    ("water's own flag ignored in the transparent kinds", "if (!waterMaskBit && hasBit3)", "if (hasBit3)"),
    ("water's own flag ignored in the mirror", "((flags2 & 128u) == 0u) & waterMaskBit", "((flags2 & 128u) == 0u) & false"),
    ("edge of the class flag", "env1608.y > 0.00100000005f", "env1608.y > 0.6f"),
    ("one normal although the lobe is the coat", "            oneNormal = false;\n        }\n    }", "        }\n    }"),
    ("one normal although the base is bent", "        specN = normalize(lerp(specN, bent, bendW));\n        oneNormal = false;", "        specN = normalize(lerp(specN, bent, bendW));"),
    ("kind 10 gets roughness", "(matId == 10u) ? 0.0f : rough0Env", "rough0Env"),
    ("foliage gets the adjusted roughness", "rMainOrCar   = rough0Sat;", "rMainOrCar   = rough0Env;"),
    ("foliage's wet layer a little off", "mad(-0.399999976f, wetEff, 1.0f)", "mad(-0.41f, wetEff, 1.0f)"),
    ("wet curve not taken", "sc = gbufBit3 ? wetCurve.xy : wetCurve.zw;", "sc = gbufBit3 ? wetCurve.xy : sc;"),
    ("light from behind does not ask for a lobe", "if (hasWet | hasCoat | hasSss)", "if (hasWet | hasCoat)"),
    ("coat does not ask for a lobe", "if (hasWet | hasCoat | hasSss)", "if (hasWet | hasSss)"),
    ("wet roughness with the wrong sign", "-(wetEff * wetEff), rMainOrCar)", "(wetEff * wetEff), rMainOrCar)"),
    ("mirror without layer 3008", "if (!layered)\n", "if (false)\n"),
    ("eye's wet normal from the plain layer", "if ((lobe0 == 3u) & ((flags2 & 9216u) == 0u))", "if (lobe0 == 3u)"),
    ("root constant ignored", "(ud[1].z == 1u) ? 30u : matId", "matId"),
    ("base held too low", "0x7fff0000u; //", "0x00000008u; //"),
]
