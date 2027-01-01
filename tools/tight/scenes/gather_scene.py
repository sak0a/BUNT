# SPDX-License-Identifier: GPL-3.0-or-later
"""Made-up scenes for the two final gathers (2dc364df5d3278b8, 940c2635dc1312f4): a street with ground, houses, boxes,
poles and sky seen by a turned camera; screen probes on its surfaces in a grid with more layers at edges; light in them
that is smooth with noise. make(name, ...) -> (name, hx.Job, groups, dump). Everything is drawn from a fixed seed."""
import numpy as np
import hx
F, U = np.float32, np.uint32
def bits(a): return np.ascontiguousarray(a, U).view(F)
def unorm(a): return np.clip(np.floor(np.nan_to_num(a) * 255 + .5), 0, 255).astype("u1")
def norm(v): return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-20)

def oct24(n):
    """A normal in three bytes, 12 bits an axis, as the title packs it."""
    n = norm(n); s = np.abs(n).sum(-1, keepdims=True); p = n[..., :2] / s
    f = (1 - np.abs(p[..., ::-1])) * np.where(p >= 0, 1, -1); p = np.where(n[..., 2:] < 0, f, p)
    q = np.clip(np.round((p * .5 + .5) * 4095), 0, 4095).astype(U); w = q[..., 0] | q[..., 1] << 12
    return np.stack([w & 255, w >> 8 & 255, w >> 16 & 255], -1).astype("u1")

def camera(w, h, yaw=.6, pitch=-.12, roll=.03, fov=1.2):
    c, s = np.cos, np.sin; f = np.array([c(pitch) * c(yaw), c(pitch) * s(yaw), s(pitch)]); r = norm(np.cross(f, [0, 0, 1.])); u = np.cross(r, f)
    r, u = r * c(roll) + u * s(roll), u * c(roll) - r * s(roll); t = np.tan(fov / 2); return f, r * t, u * t * h / w

def street(px, py, w, h, cam, eye):
    """View depth (inf = sky) and normal of what the pixel sees."""
    f, r, u = cam; nx = (px + .5) * 2 / w - 1; ny = 1 - (py + .5) * 2 / h
    d = f + nx[..., None] * r + ny[..., None] * u; z = np.full(px.shape, np.inf); n = np.zeros(px.shape + (3,)); n[..., 2] = 1
    def hit(t, normal, ok):
        ok = ok & (t > .05) & (t < z); z[ok] = t[ok]; n[ok] = normal if np.ndim(normal) == 1 else normal[ok]
    with np.errstate(all="ignore"):
        hit(-eye[2] / d[..., 2], np.array([0, 0, 1.]), np.ones(px.shape, bool))
        boxes = [(18, 6, 0, 8, 12, 14), (30, 30, 0, 12, 8, 30), (9, 9, 0, 1.2, .8, 1.5), (6, 1.5, 0, .6, .6, 1), (12, 2, 0, 2, 4, 1.4), (55, 20, 0, 10, 60, 45), (7, 5.5, 2.2, 3, .1, .05)]
        boxes += [(5 + k * 3, 3.2 + k * 1.1, 0, .06, .06, 4) for k in range(7)]
        for x, y, b, dx, dy, dz in boxes:
            lo, hi = np.array([x - dx / 2, y - dy / 2, b]), np.array([x + dx / 2, y + dy / 2, b + dz]); a, c = (lo - eye) / d, (hi - eye) / d
            e, l = np.minimum(a, c), np.maximum(a, c); k = e.argmax(-1); t = e.max(-1); nn = np.zeros(px.shape + (3,)); np.put_along_axis(nn, k[..., None], -np.sign(np.take_along_axis(d, k[..., None], -1)), -1)
            hit(t, nn, t < l.min(-1))
        o = eye - np.array([8, 3.5, 1.]); aa = (d * d).sum(-1); bb = (d * o).sum(-1); cc = (o * o).sum() - 1; q = bb * bb - aa * cc; t = (-bb - np.sqrt(q)) / aa
        hit(t, norm(o + d * t[..., None]), q > 0)
    return z, n

def half27(rng, n, hot):
    c = np.zeros((n, 3, 9)); c[..., 0] = rng.gamma(1.2, .5, (n, 3)) * np.where(rng.random(n) < hot, 20, 1)[:, None]; c[..., 1:4] = rng.normal(size=(n, 3, 3)) * c[..., :1] * .5; c[..., 4:] = rng.normal(size=(n, 3, 5)) * c[..., :1] * .2
    h = np.zeros((n, 28), "f2"); h[:, :27] = c.transpose(0, 2, 1).reshape(n, 27); return h

class Job(hx.Job):
    """Keeps no outputs on the disk once they are read: the scenes are large."""
    def run(self, spv, groups, dump, tag="a", lanes=None):
        r = super().run(spv, groups, dump, tag)
        for d in dump: (self.work / f"{d}.{tag}.out").unlink()
        return r

def make(name, w=2560, h=1440, seed=1, cell=16, layers=3, extra=.2, jitter=.5, checker=0, packed=1, full=None, alt=0, mask=0, sky=1., fade=(-1/40, .02), circle=-1., hi=0, probes="street",
         tiles=300, where=None, frame=5, base=0, mipscale=1., wide=1, chaos=0., spec=(.6, .3), cb=(), gi_=(), tile_=(), maxlayers=None, second=0, trans=.5, bent=1., hf=1., cam_=(), rough=None, nodepth=0.):
    """full: the size the depth has when the pass runs at another; where: tiles as (x, y) in pixels; second: tile list 1."""
    rng = np.random.default_rng(seed); W, H = full or (w, h); job = Job(hx.CACHE / f"gather-{'b' if second else 'a'}-{name}"); cam = camera(W, H, yaw=.6 + .01 * seed); eye = np.array([-1200.5, 830.25, 12.7]); local = np.array([0, 0, 1.7]); near, far = .05, 16000.
    gx, gy = (W + cell - 1) // cell, (H + cell - 1) // cell
    # the tiles of this run, and what their pixels (and those their jitter can reach) see
    tw, th = (w + 15) // 16, (h + 15) // 16
    if where is None:
        # most at the horizon, where edges, sky and ground meet; the rest anywhere, the picture's four corners always
        y = np.where(rng.random(tiles) < .6, np.clip(rng.normal(.42, .1, tiles), 0, .999), rng.random(tiles)); where = np.stack([rng.integers(0, tw, tiles), (y * th).astype(int)], -1) * 16
        where[:4] = (np.array([(0, 0), (tw - 1, 0), (0, th - 1), (tw - 1, th - 1)]) * 16)[:tiles]
    where = np.asarray(where, int); tiles = len(where)
    yy, xx = np.mgrid[0:H, 0:W]; z, n = np.full((H, W), np.inf, F), np.zeros((H, W, 3), F); n[..., 2] = 1
    need = np.zeros((H, W), bool); sx, sy = W / w, H / h
    if full and not alt:
        for x, y in where: need[y:y + 16, x:x + 16] = True
    for x, y in where: need[max(0, int(y * sy) - 2 * cell - 2):int((y + 16) * sy) + 2 * cell + 2, max(0, int(x * sx) - 2 * cell - 2):int((x + 16) * sx) + 2 * cell + 2] = True
    a, b = street(xx[need], yy[need], W, H, cam, local); z[need] = a; n[need] = b
    bump = norm(n + rng.standard_normal(n.shape, F) * .05 * (rng.random((H, W, 1), F) < .3)); A, B = -near, -1 - near / far
    depth = np.where(np.isfinite(z), (B + 1) - A / np.where(np.isfinite(z), z, 1), 0).astype(F); depth[depth < 0] = 0
    if chaos: depth[rng.random((H, W), F) < chaos * .2] = 0
    if nodepth: depth[rng.random((H, W), F) < nodepth] = np.nan
    flag = rng.random((H // 8 + 1, W // 8 + 1), F); flag = np.kron(flag, np.ones((8, 8), F))[:H, :W]   # materials come in patches
    mat = np.where(flag < .15, 8, 0).astype(U) | np.select([flag < .05, flag < .5, flag < .6, flag < .8], [3, 0, 4, 2], 1).astype(U)
    ys, xs = np.clip((np.arange(h) + .5) * sy, 0, H - 1).astype(int), np.clip((np.arange(w) + .5) * sx, 0, W - 1).astype(int)
    job.image("depth", np.ascontiguousarray(depth[np.ix_(ys, xs)] if alt and full else depth), hx.R32F)
    job.image("alt", np.where(rng.random((H, W), F) < .5, -1, 1).astype(F) * depth, hx.R32F); job.image("mat", np.stack([bits(mat * 7), bits(mat)], -1), hx.RG32F)
    # a pass at another size reads the depth at its own pixels for "is there anything", and at the full ones for the rest
    N = bump[np.ix_(ys, xs)]; rg = np.clip(np.kron(rng.random((h // 16 + 1, w // 16 + 1), F), np.ones((16, 16), F))[:h, :w] + rng.standard_normal((h, w), F) * .04, 0, 1) if rough is None else np.full((h, w), rough)
    nr = np.concatenate([oct24(N), (np.floor(rg * 127).astype("u1") | (rng.random((h, w), F) < .5).astype("u1") << 7)[..., None]], -1); job.image("norm", nr, hx.RGBA8U)
    cn = norm(N + rng.standard_normal(N.shape, F) * .1); job.image("specn", np.concatenate([oct24(cn), unorm(np.clip(rg * .7, 0, 1))[..., None]], -1), hx.RGBA8U)
    ao = np.clip(1.15 - rng.gamma(1, .25, (h, w)) * np.kron(rng.random((h // 8 + 1, w // 8 + 1), F), np.ones((8, 8), F))[:h, :w], 0, 1) * bent; bn = norm(N + rng.standard_normal(N.shape, F) * .25) * np.minimum(ao, 1)[..., None]
    if chaos: bn[rng.random((h, w), F) < chaos] = 0
    job.image("bent", np.concatenate([unorm(bn * .5 + .5), np.full((h, w, 1), 255, "u1")], -1), hx.RGBA8U)
    f1 = np.kron(rng.random((h // 12 + 1, w // 12 + 1), F), np.ones((12, 12), F))[:h, :w] < spec[0]; f2 = np.kron(rng.random((h // 20 + 1, w // 20 + 1), F), np.ones((20, 20), F))[:h, :w] < spec[1]
    fl = f1.astype(U) * 4 | f2.astype(U) * 8 | (rng.random((h, w), F) < .5).astype(U); job.image("flags", np.stack([bits(fl * 0), bits(fl)], -1), hx.RG32F)
    job.image("mask", bits((rng.random((h // 16 + 1, w // 16 + 1), F) < .3).astype(U)), hx.R32F)
    job.image("hfa", rng.random((64, 64)).astype(F), hx.R32F); job.image("hfb", (np.clip(rng.random((64, 64)) * 1.6 - .6, 0, 1) * hf).astype(F), hx.R32F)
    sm = [rng.gamma(1, .6, (128 >> m, 128 >> m, 4)) for m in range(6)]; job.image("sky", sm[0], hx.RGBA16F, "2d", sm[1:])
    # probes: layer 0 on what the cell shows, more layers where it shows several depths
    cells = gx * gy; L = layers; pr = np.zeros((cells * L, 3), U); pz = np.full((L, cells), -1., F); cyy, cxx = np.mgrid[0:gy, 0:gx]; words = np.zeros((L, cells), U); nz = np.zeros((L, cells), U)
    for l in range(L):
        px = np.minimum(cxx * cell + rng.integers(0, cell, (gy, gx)), W - 1).ravel(); py = np.minimum(cyy * cell + rng.integers(0, cell, (gy, gx)), H - 1).ravel()
        zz, q = z[py, px], n[py, px]; good = np.isfinite(zz) & (rng.random(cells) < (1 if l == 0 else extra)); good &= (pz[l - 1] >= 0) if l else True
        pz[l] = np.where(good, zz, -1); words[l] = px | py << 13; e = unorm(q * .5 + .5).astype(U); nz[l] = e[:, 0] | e[:, 1] << 8 | e[:, 2] << 16
        if l: words[l - 1] |= np.where(good, U(0x80000000), U(0))
    if probes == "none": pz[:] = -1
    if probes == "holes": pz[:, rng.random(cells) < .55] = -1
    if probes == "wrong": pz[pz >= 0] *= rng.choice([.2, 3., 40.], int((pz >= 0).sum())).astype(F)   # none fits: only the nearest counts
    if chaos:
        k = rng.random((L, cells)); pz[k < chaos] = np.inf; pz[(k >= chaos) & (k < 2 * chaos)] = np.nan; nz[rng.random((L, cells)) < chaos] = 0x7f7f7f
    pr[:, 0], pr[:, 1], pr[:, 2] = words.ravel(), pz.ravel().view(U), nz.ravel(); total = cells * L
    sh = half27(rng, total, .15)
    if chaos: sh[rng.random(sh.shape) < chaos * .2] = np.inf; sh[rng.random(sh.shape) < chaos * .2] = np.nan; sh[:, 27] = 0
    shift = 0 if hi else 8
    def raw(name_, arr):
        a = np.ascontiguousarray(arr).view("u1").ravel(); job.buffer(name_, np.concatenate([rng.integers(0, 255, shift, "u1"), a, np.zeros(-(a.size + shift) % 16, "u1")]))
    raw("probes", pr); raw("sh", sh)
    job.buffer("age", bits(np.stack([rng.integers(0, 256, total), np.where(rng.random(total) < .1, 255, rng.integers(0, 256, total))], -1))); job.buffer("col", bits(rng.integers(0, 65536, total)))
    e9 = rng.integers(0, 2**27, total) | rng.integers(8, 20, total) << 27; job.buffer("trans", bits(np.where(rng.random(total) < .1, 0, e9)))
    job.buffer("noise", bits(rng.integers(0, 2**32, 128 * 128 * 8, dtype=U)))
    rows = (total - 1 >> 8) + 1; at = [rng.gamma(1, .7, (rows * 8 >> m, 2048 >> m, 4)) for m in range(4)]; job.image("atlas", at[0], hx.RGBA16F, "2d", at[1:])
    # constants
    def block(size, put, dt=F):
        m = np.zeros(size // 4, U)
        for o, v in put: v = np.atleast_1d(v); m[o // 4:o // 4 + len(v)] = v.astype(U) if v.dtype.kind in "iu" else v.astype(F).view(U)
        return m
    f, r, u = cam
    camb = block(128, [(8, [A, B]), (16, [r[0], u[0], f[0], r[1], u[1], f[1], r[2], u[2], f[2]]), (68, [W, H, 1 / W, 1 / H]), *cam_])
    main = block(640, [(16, [w, h, 1 / w, 1 / h]), (40, np.array([frame, packed])), (104, jitter), (128, .7), (220, [.9, 1.3, 2.2, .6, 2.5, .4, 1.7, .5]), (260, mipscale), (324, np.array([alt])),
                       (416, [fade[1], -.4, fade[1] / 2, -.2]), (432, [.02, .1]), (472, .3), (500, np.array([L if maxlayers is None else maxlayers, checker])), (508, 1.6), *cb])
    tile = block(3072, [(2220, 4.), (2224, [.5, .5, .004, .003]), (2256, [-1180., 850., circle, .2]), (2520, np.array([mask, mask])), (2764, 30.), (2884, [.01, .02, .015]), *tile_])
    cc = block(256, [(84, 1.4), (192, -eye)])
    env = block(2048, [(1276, [.8, .9, 1.1]), (1504, np.array([3, 5])), (1744, 0.), (1756, [24., .008, .008]), (1772, [10.1, -6.14])])
    gi = block(2064, [(1796, np.array([gx, gy, cell])), (1812, [1 / 2048, 1 / (rows * 8)]), (1860, sky), (1868, 1.5), (1944, [fade[0], .9, 2., .8, .9, .7, .5, .6, .8, .4, 0, .5]), (2016, [.01, .02, .03]), *gi_])
    prof = np.zeros((8, 12), F); prof[:, 4:7] = rng.random((8, 3)) * 30 * (rng.random((8, 1)) < .8); prof[:, 9:12] = rng.random((8, 3)) * [2, .01, .02]
    # view tables: constants in the title's heap (top bit of the word) or as views of their own
    t0, t1, SL = 64 * 32, 300 * 32, iter(range(20, 400)); T = hx.Table(); sh_ = np.zeros(hx.NULL + 1, U); mem = []; at_ = [4096]
    def place(t, byte, arr, name_, cbv):
        if hi or (cbv and seed % 2):
            o = at_[0]; a = np.ascontiguousarray(arr).view(U).ravel(); mem.append((o, a)); at_[0] = (o + a.nbytes + 255) & ~255; T.put(t, byte, 0x80000000 | o >> 4)
        else: s = next(SL); raw(name_, arr) if not cbv else job.buffer(name_, arr); job.view(s, name_, "raw"); T.put(t, byte, s); sh_[s] = 0 if cbv else shift
    def see(t, byte, res, *k): s = next(SL); job.view(s, res, *k); T.put(t, byte, s); return s
    place(t1, 576, main, "main", 1); place(t1, 544, cc, "cc", 1); place(t0, 3936, tile, "tile", 1); place(t1, 96, camb, "camb", 0); place(t0, 992, env, "env", 0); place(t0, 896, gi, "gi", 0); place(t0, 736, np.array([1.3, .8], F), "exp", 0); place(t0, 1632, prof, "prof", 0)
    for b_, r_ in ((1120, "probes"), (1056, "sh")): sh_[see(t0, b_, r_, "raw")] = shift
    for t, b_, r_, fm in ((t0, 1472, "age", hx.RG32F), (t0, 1536, "noise", hx.R32F), (t1, 0, "col", hx.R32F), (t1, 32, "list", hx.R32F), (t1, 128, "trans", hx.R32F)): see(t, b_, r_, "typed", fm)
    for t, b_, r_ in ((t0, 1664, "hfa"), (t0, 3424, "hfb"), (t0, 1792, "mask"), (t0, 1856, "mat"), (t0, 2528, "atlas"), (t0, 2752, "depth"), (t0, 2944, "sky"), (t0, 3008, "alt"), (t0, 3200, "bent"), (t1, 160, "norm"), (t1, 256, "flags"), (t1, 320, "specn")): see(t, b_, r_, "srv")
    if second:
        ids = np.array([19, 5, 7, 18, 20, 27, 28, 2, 3, 4, 11, 12, 0, 1, 21, 31]); k = np.kron(rng.integers(0, 16, (H // 8 + 1, W // 8 + 1)), np.ones((8, 8), int))[:H, :W]
        g = rng.integers(0, 256, (H, W, 4)).astype("u1"); g[..., 3] = ids[k] | (g[..., 3] & 0xe0); job.image("gc", g, hx.RGBA8U); g = rng.integers(0, 256, (H, W, 4)).astype("u1"); g[..., 3] *= rng.random((H, W), F) < trans; job.image("gd", g, hx.RGBA8U)
        g = rng.integers(0, 256, (H, W, 4)).astype("u1"); g[rng.random((H, W), F) < .1, 1] = 255; job.image("ge", g, hx.RGBA8U); job.image("gx", rng.integers(0, 256, (H, W, 4)).astype("u1"), hx.RGBA8U)
        for b_, r_ in ((2240, "gc"), (2496, "gd"), (3040, "ge"), (3616, "gx")): see(t0, b_, r_, "srv")
    lst = (where[:, 0] | where[:, 1] << 16).astype(U); skip = base // (4 if checker else 8); pre = (((W + 15) // 16) * ((H + 15) // 16) if second else 0) + skip; job.buffer("list", bits(np.concatenate([np.full(pre, 0x00100010, U), lst])))
    fill = lambda c, hh=h, ww=w: np.full((hh, ww, c) if c > 1 else (hh, ww), 7.25, F); c4, cs = hx.RGBA32F if wide else hx.RGBA16F, hx.RGBA32F if wide == 1 else hx.RGBA16F
    for b_, r_, im in ((352, "meta", (fill(1).astype(U), hx.R32UI)), (384, "spec1", (fill(4), cs)), (416, "spec2", (fill(4), cs)), (448, "diffu", (fill(4), c4)), (480, "diffp", (fill(1).astype(U), hx.R32UI)), (512, "half", (fill(1, h + 1 >> 1, w + 1 >> 1).astype(U), hx.R32UI))):
        job.image(r_, *im); see(t1, b_, r_, "uav", "2d", 0, hx.R32F if im[1] == hx.R32UI else im[1])   # words written as floats: shown as words, so that no pattern counts as a NaN
    m = np.zeros(at_[0] // 4 + 1024, U)
    for o, a in mem: m[o // 4:o // 4 + a.size] = a
    job.buffer("heapmem", m); job.view(hx.HEAP, "heapmem", "raw"); ud = np.zeros(8, U); ud[4:7] = t0, t1, base; job.buffer("ud", ud); job.buffer("t252", T.mem); job.buffer("t253", sh_)
    job.root(0, 0, "ud"); job.root(1, 252, "t252"); job.root(1, 253, "t253"); job.root_sampler(0); job.root_sampler(1, addr=0)
    return name, job, (tiles * (4 if checker else 8), 1, 1), ["diffp", "diffu", "meta", "spec1", "spec2", "half"]   # every target, the one it must not write too

def all_scenes(second):
    """The scenes of both programs. Those with a + between them find every planted fault (compare.py --faults --only +)."""
    k = dict(second=second)
    yield make("street-cb+", tiles=60, checker=1, circle=.02, frame=6, maxlayers=2, wide=0, **k)                                     # native 1440p, every other pixel; more layers in the data than allowed
    yield make("street-full", w=1280, h=720, tiles=40, seed=2, cell=8, layers=2, jitter=1., packed=0, wide=2, **k)                                # every pixel, light in wide floats
    yield make("odd+", w=1000, h=563, tiles=40, seed=3, alt=1, mask=1, hi=1, packed=0, circle=.05, base=16, **k)            # odd size, the other depth, tiles left out, constants in the title's heap
    yield make("half", w=960, h=540, full=(1920, 1080), tiles=40, seed=4, cell=8, alt=1, mask=1, checker=1, **k)                  # the pass at half the depth's size (540 / 8 = 67.5)
    yield make("half-high+", w=960, h=540, full=(960, 1080), tiles=30, seed=5, packed=0, **k)                               # the same column, another row
    # the far ends of 3840 x 2160, past 2,048, in strips
    yield make("far-x", w=3840, h=48, tiles=24, seed=6, checker=1, wide=0, layers=2, where=[(3840 - 16 * (i // 3 + 1), 16 * (i % 3)) for i in range(12)] + [(2032 + 16 * (i // 3), 16 * (i % 3)) for i in range(12)], **k)
    yield make("far-y", w=64, h=2160, tiles=24, seed=19, packed=0, layers=2, where=[(16 * (i % 4), 2160 - 16 * (i // 4 + 1)) for i in range(12)] + [(16 * (i % 4), 2032 + 16 * (i // 4)) for i in range(12)], **k)
    yield make("none", w=800, h=450, tiles=24, seed=7, probes="none", packed=0, **k)                                      # no probe anywhere
    yield make("holes", w=800, h=450, tiles=40, seed=8, probes="holes", packed=0, base=8, **k)                            # cells without one: the neighbours to the side
    yield make("wrong", w=800, h=450, tiles=40, seed=9, probes="wrong", packed=0, fade=(-1 / 40, .2), **k)                # none at the pixel's depth: the nearest counts
    yield make("no-layers", w=800, h=450, tiles=12, seed=10, maxlayers=0, **k)
    yield make("chaos+", w=800, h=450, tiles=60, seed=11, chaos=.1, packed=0, bent=.9, fade=(-1 / 40, .05), **k)           # NaN, infinity, zero vectors, depth with holes
    nan = float("nan"); few = dict(w=800, h=450, tiles=16, packed=0, fade=(-1 / 40, .05), **k)                             # constants that are no number: the weight of the sky, the level of the atlas, the jitter, the height field
    yield make("nan-weights", seed=15, cb=[(472, nan), (260, nan)], **few)
    yield make("nan-depth", seed=18, nodepth=.05, sky=0., **few)   # (no sky: today's text samples it at a place that is no number and multiplies by 0, which lavapipe makes NaN)
    yield make("nan-sky", seed=16, gi_=[(1860, 1.), (1868, nan), (1944, nan)], cb=[(220, nan)], **few)
    yield make("nan-jitter", seed=17, cb=[(104, nan), (128, nan)], **few)
    yield make("sky", w=800, h=450, tiles=30, seed=12, where=[(16 * i, 16 * (i % 3)) for i in range(24)] + [(200 + 16 * i, 192) for i in range(6)], **k)
    yield make("rough", w=800, h=450, tiles=24, seed=13, rough=.95, spec=(.9, .9), sky=0., packed=0, **k)                 # the coarsest level everywhere, no sky
    yield make("smooth", w=800, h=450, tiles=24, seed=14, rough=.2, spec=(.9, .9), packed=0, mipscale=1.5, cb=[(508, 0.), (224, [0., 0.])], **k)   # level 0 alone; a power of 0
    yield make("share+", w=800, h=450, tiles=24, seed=20, rough=.5, spec=(.9, .9), packed=0, mipscale=.125 / (63 * 0.00787401572) ** 2 * (1 + 4e-6), **k)   # a level of the atlas with a share of a few millionths

def street_sample(second):
    """More of the street in the packed light a card writes, to count last steps: isa_compare.py --more."""
    for seed in (31, 32, 33): yield make(f"sample-{seed}", tiles=130, seed=seed, checker=1, wide=0, second=second)
