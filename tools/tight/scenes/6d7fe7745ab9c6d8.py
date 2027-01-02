# SPDX-License-Identifier: GPL-3.0-or-later
"""CS_RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar (reflection rays) with a stand-in for its ray queries.

lavapipe traces nothing, so EDITS puts a struct with the methods of RayQuery in both texts alike. Its candidates and hits come from a hash of
every bit of the ray (origin, t min, direction, t max), the flags, the mask and the structure: a ray that differs in one bit meets other triangles.
A candidate is given only when it is nearer than the committed hit, Abort() ends the walk with its state as it stands, and an opaque hit is taken at
the end of a walk that was not ended. o_rays counts the walks and sums their hashes: the same rays, no more and no fewer. So all seven sites, the alpha tests, the caps and the code after the hits run. What this cannot show: how a
card's own query behaves. The texts hold the same TraceRayInline lines (the comparison of the texts shows that).
lavapipe has 8 lanes a wave: the ray's number in the group (_165) is the thread's index in the group here, as it is on a card with 32 lanes.
HX_CARD=1 (default): the flags of an RX 9070 XT (RDNA4_RAY_LIMIT, BUNT_RAY_BINNING_GUARD); HX_CARD=0: neither; limit / guard: one of them."""
import os, re
import hx, numpy as np

OLD = "6d7fe7745ab9c6d8.compute.hlsl"
W, H = 400, 240
STAND = """
uint hx_mix(uint h, uint v) { h ^= v; h *= 0x9E3779B1u; h ^= h >> 15u; h *= 0x85EBCA77u; h ^= h >> 13u; return h; }
RWByteAddressBuffer hx_log : register(u240, space1);   // for each structure: the walks, the sum of their hashes, the calls of Proceed, the sum over the triangles taken
ByteAddressBuffer hx_inst : register(t241, space1);   // for each of 16 instances: its id, its first record, and a geometry and a primitive that stand for every hit's (0: none)
float hx_f(uint h) { return float(hx_mix(h, 77u) >> 8u) / 16777216.0f; }
struct HX_Query
{
    uint at; uint h; uint n; uint i; uint flags; float tmax; bool done; bool com;
    uint kI; uint kG; uint kP; float kT; float2 kB; bool kF;
    uint cI; uint cG; uint cP; float cT; float2 cB; bool cF;
    void TraceRayInline(uint scene, uint fl, uint mask, RayDesc r)
    {
        h = hx_mix(hx_mix(hx_mix(1234u, scene), fl), mask);
        h = hx_mix(hx_mix(hx_mix(h, asuint(r.Origin.x)), asuint(r.Origin.y)), asuint(r.Origin.z));
        h = hx_mix(hx_mix(hx_mix(h, asuint(r.Direction.x)), asuint(r.Direction.y)), asuint(r.Direction.z));
        h = hx_mix(hx_mix(h, asuint(r.TMin)), asuint(r.TMax));
        at = scene * 16u; hx_log.InterlockedAdd(at, 1u); hx_log.InterlockedAdd(at + 4u, h);
        flags = fl; tmax = r.TMax; i = 0u; done = false; com = false; cT = r.TMax; cI = 0u; cG = 0u; cP = 0u; cB = 0.0f.xx; cF = false;
        kI = 0u; kG = 0u; kP = 0u; kT = 0.0f; kB = 0.0f.xx; kF = false;
        n = h % 7u; if ((h >> 8u) % 29u == 0u) n = 40u; if ((h >> 13u) % 3u == 0u) n = 0u;
    }
    void hx_pick(uint q)
    {
        float u = hx_f(hx_mix(q, 1u)); kT = (hx_mix(q, 2u) % 31u == 0u) ? 0.0f : 300.0f * u * u; kI = hx_mix(q, 3u) % 16u; kG = hx_mix(q, 4u) % 3u; kP = hx_mix(q, 5u) % 64u;
        float a = hx_f(hx_mix(q, 6u)), b = hx_f(hx_mix(q, 7u)); kB = (a + b > 1.0f) ? float2(1.0f - a, 1.0f - b) : float2(a, b); kF = (hx_mix(q, 8u) & 3u) != 0u;
    }
    bool Proceed()
    {
        hx_log.InterlockedAdd(at + 8u, 1u); if (done) return false;
        [loop] while (i < n) { i++; hx_pick(hx_mix(h, i)); if (kT < cT) return true; }
        done = true;
        if ((flags & 2u) == 0u && (h & 0x100000u) != 0u) { hx_pick(hx_mix(h, 99u)); if (kT < cT) CommitNonOpaqueTriangleHit(); }   // 2: RAY_FLAG_FORCE_NON_OPAQUE
        return false;
    }
    void CommitNonOpaqueTriangleHit() { hx_log.InterlockedAdd(at + 12u, hx_mix(hx_mix(h, asuint(kT)), kI * 64u + kP)); com = true; cI = kI; cG = kG; cP = kP; cT = kT; cB = kB; cF = kF; }
    void Abort() { done = true; }
    uint hx_id(uint k) { return hx_inst.Load(16u * k); }
    uint hx_contrib(uint k) { return hx_inst.Load(16u * k + 4u); }
    uint hx_geom(uint k, uint g) { uint w = hx_inst.Load(16u * k + 8u); return w != 0u ? w : g; }
    uint hx_prim(uint k, uint p) { uint w = hx_inst.Load(16u * k + 12u); return w != 0u ? w : p; }
    float CandidateTriangleRayT() { return kT; }
    float2 CandidateTriangleBarycentrics() { return kB; }
    bool CandidateTriangleFrontFace() { return kF; }
    uint CandidateInstanceID() { return hx_id(kI); }
    uint CandidateInstanceContributionToHitGroupIndex() { return hx_contrib(kI); }
    uint CandidateGeometryIndex() { return hx_geom(kI, kG); }
    uint CandidatePrimitiveIndex() { return hx_prim(kI, kP); }
    uint CommittedStatus() { return com ? uint(COMMITTED_TRIANGLE_HIT) : uint(COMMITTED_NOTHING); }
    float CommittedRayT() { return cT; }
    float2 CommittedTriangleBarycentrics() { return cB; }
    bool CommittedTriangleFrontFace() { return cF; }
    uint CommittedInstanceID() { return hx_id(cI); }
    uint CommittedInstanceContributionToHitGroupIndex() { return hx_contrib(cI); }
    uint CommittedInstanceIndex() { return cI; }
    uint CommittedGeometryIndex() { return hx_geom(cI, cG); }
    uint CommittedPrimitiveIndex() { return hx_prim(cI, cP); }
    float3x4 CommittedObjectToWorld3x4()
    {
        float3x4 m; for (uint r = 0u; r < 3u; r++) for (uint c = 0u; c < 4u; c++) m[r][c] = hx_f(hx_mix(hx_mix(cI, 600u + r), c)) * 4.0f - 2.0f; return m;
    }
};
"""
def EDITS(t):
    card = os.environ.get("HX_CARD", "1"); d = ""
    if card in ("1", "limit"): d += "#define RDNA4_RAY_LIMIT 1\n"
    if card in ("1", "guard"): d += "#define BUNT_RAY_BINNING_GUARD 1\n"
    t, a = re.subn(r"RaytracingAccelerationStructure scene(\d) : register\(t\d+, space1\);", r"#define scene\1 \1u", t)
    t, b = re.subn(r"RayQuery<[^>]*> rq;", "HX_Query rq;", t)
    t, c = re.subn(r"uint _165 = .*;", "uint _165 = gl_LocalInvocationIndex;", t)
    assert (a, b, c) == (3, 7, 1), (a, b, c)
    k = t.index("struct BindlessCBV_1_1_1")
    return d + t[:k] + STAND + t[k:]

FAULTS = [
    ("far walk after the near one looks up the near structure's copies", "rq25_copy = rt_instances0.Load", "rq25_copy = rt_instances1.Load"),
    ("far walk's hit keeps the near walk's empty primitive", "rq46_copy = rt_instances0.Load(4u * rq.CommittedInstanceIndex());", "rq46_copy = rt_instances0.Load(4u * rq.CommittedInstanceIndex()); rq46_prim = 0u;"),
    ("the near walk starts at another place", "precise float _17042 = asfloat(_911);", "precise float _17042 = asfloat(_909);"),
    ("a record's words +12 and +16 in each other's place", "rec_14901.z", "rec_14901.w"),
    ("third corner takes the second's place", "_15299 = asuint(_15264.x);", "_15299 = asuint(_15215.x);"),
    ("the places' scale from the word beside it", "(124u >> 2u) * 4 + 0", "(120u >> 2u) * 4 + 0"),
    ("wrong side of the hit triangle", "(front ? 1.0f : -1.0f) * w4", "(front ? -1.0f : 1.0f) * w4"),
    ("the normal's last turn with the matrix's rows for its columns", "float3(o2w[0][2], o2w[1][2], o2w[2][2])", "float3(o2w[2][0], o2w[2][1], o2w[2][2])"),
    ("geometry of the normal's triangle forgotten (sites 2 and 5)", "late_geom = rq25_geom;", "late_geom = 0u;"),
    ("the shift of a lane's own view is lost", "uint shifted(uint slot, uint off) { return off + view_shifts.Load<uint>(min(slot, 2097151u) * 4); }", "uint shifted(uint slot, uint off) { return off; }"),
    ("an index past the buffer keeps no bound: its sum with the shift wraps to the view's first words", "(min(((_10689 << 2u) + _10711), 2147483584u) >> 2u)", "(((_10689 << 2u) + _10711) >> 2u)"),
    ("the same in the far walk's test (site 3)", "(min(((_3355 << 2u) + _3378), 2147483584u) >> 2u)", "(((_3355 << 2u) + _3378) >> 2u)"),
    ("bit 26 for bit 27 of the ray's word", "(_266 >> 18u)) & 512u", "(_266 >> 17u)) & 512u"),
    ("the hit's record: word +28 for +32", "asfloat(rec_b.zw)", "asfloat(rec_b.zz)"),
    ("each bin counted as one lane", "_352, (min((bin * 4u), 2147483584u) >> 2u) * 4 + 0), lanes);", "_352, (min((bin * 4u), 2147483584u) >> 2u) * 4 + 0), 1u);"),
    ("lanes without a bin are counted", "if (_29450 != 65535u)", "if (true)"),
    ("one candidate more before the cap", "if (!(_1013 > _17110))", "if (!(_1013 >= _17110))"),
    ("the near walk's tests are counted against another number", "if (_17129 < _832)", "if (_17129 < 1u)"),
]

if os.environ.get("HX_CARD") == "0": FAULTS.append(("an infinity counts as a number", "((a & 2139095040u) == 2139095040u)", "((a & 2147483647u) > 2139095040u)"))   # the card's guard stops such a ray by itself

def each_lane(spv):
    """DXC marks only the index of a heap view that differs from lane to lane (NonUniform on a copy of it); Mesa looks at the pointer and the image. Without the mark
    there lavapipe and ACO read the first lane's view in every lane. This marks all that is made from a marked index, and returns the new module."""
    out = hx.CACHE / (hx.hashlib.sha1(hx.Path(spv).read_bytes()).hexdigest()[:20] + ".lanes.spv")
    if not out.exists():
        t = hx.dis(spv); have = set(re.findall(r"OpDecorate (%\S+) NonUniform", t)); new = []
        for m in re.finditer(r"(%\S+) = Op(?:InBounds)?(AccessChain|Load|SampledImage|Image|CopyObject) (%\S+) (.*)", t):
            if m[1] not in have and any(x in have for x in m[4].split()) and not (m[2] == "Load" and re.fullmatch(r"%(uint|float|int|v\dfloat|v\duint)", m[3])): have.add(m[1]); new.append(f"OpDecorate {m[1]} NonUniform")
        i = t.index("OpDecorate "); more = "".join(f"OpCapability {c}ArrayNonUniformIndexing\n" for c in ("StorageBuffer", "SampledImage", "UniformTexelBuffer", "StorageImage")); t = t[:i] + "\n".join(new) + "\n" + t[i:]; i = t.index("OpCapability "); t = t[:i] + more + t[i:]
        part = f"{out}.{os.getpid()}"; hx.subprocess.run(["spirv-as", "--preserve-numeric-ids", "--target-env", "vulkan1.3", "-", "-o", part], input=t, text=True, check=True); os.replace(part, out)
    return str(out)

class Job(hx.Job):
    def run(s, spv, *a, **k):
        try: return super().run(each_lane(spv), *a, **k)
        finally: hx._types.pop(str(spv), None)

def f32(x): return np.asarray(x, "f4")
def half(x): return np.asarray(x, "f2").view("u2").astype("u4")

def job(name, mode, seed, **o):
    """mode: the title's ray kind 0, 1 or 2 (2: path A, sites 1, 2, 5; else path B, sites 3, 4, 6, and site 7)"""
    r = np.random.default_rng(seed); j = Job(hx.CACHE / f"6d7-{name}"); w, h = o.get("size", (W, H)); G = o.get("groups", 192)
    A, B = 32 * 200, 32 * 20; T = hx.Table(); shifts = np.zeros(8192, "u4"); slot = [20]
    mem = {}
    def put(base, byte, buf, kind, *a):
        slot[0] += 1; T.put(base, byte, slot[0]); j.view(slot[0], buf, kind, *a); return slot[0]
    def raw(base, byte, nm, data, shift=0):
        """a raw view that begins `shift` bytes before the title's view"""
        shift = o.get("shift", shift)
        d = np.concatenate([np.full(shift // 4, 0xABCDEF01, "u4"), np.ascontiguousarray(data).view("u4").ravel()]); j.buffer(nm, d); s = put(base, byte, nm, "raw"); shifts[s] = shift; return s
    def out(nm, shape, fmt, view):
        """an output whose bits are compared as whole numbers"""
        t, c = hx.dtype_of(fmt); a = np.full((*shape, c) if c > 1 else shape, .7103, t)
        j.image(nm, a, fmt); j.res[nm] = (j.res[nm][0], np.dtype("u%d" % np.dtype(t).itemsize))
    def typed(base, byte, nm, n, fmt=hx.R32F):
        j.buffer(nm, np.full(n, 0x12345678, "u4")); put(base, byte, nm, "rwtyped", fmt)
    # --- user data, rays
    ud = np.zeros(20, "u4"); ud[4:8] = (A, B, mode, 0); ud[8:12] = (o.get("marks", 1), o.get("reuse", 1), 0, 0); ud[12:20] = (o.get("first", 3), 0x1234, 1, 0x5678, 2, 77, 0x9abc, 3); j.buffer("ud", ud)
    n = 32 * (G + 4); px = r.permutation(w * h)[:n]; xy = (px % w) | ((px // w) << 16);
    if o.get("far_corner"): k = r.permutation(300 * 200)[:n]; xy = (w - 1 - k % 300) | ((h - 1 - k // 300) << 16)
    j.buffer("rays", xy.astype("u4")); put(B, 96, "rays", "typed", hx.R32F)
    lanes = np.where(r.random(G + 4) < .6, 32, r.integers(1, 33, G + 4)); start = 32 * np.arange(G + 4); j.buffer("bins", (start | ((lanes & 31) << 27)).astype("u4")); put(B, 64, "bins", "typed", hx.R32F)
    ray = r.integers(0, 1 << 24, (h, w)).astype("u4") | (r.integers(0, 2, (h, w)) << 26).astype("u4") | 0x80000000
    ray |= ((r.random((h, w)) < o.get("tested", .5)).astype("u4") << 27) | ((r.random((h, w)) < .5).astype("u4") << 28) | ((r.random((h, w)) < .5).astype("u4") << 30)
    bad = r.random((h, w)); ray[bad < .03] |= 1 << 29; ray[(bad > .03) & (bad < .05)] &= 0x7FFFFFFF; ray[(bad > .05) & (bad < .09)] = 0xFFFFFFFF
    if o.get("none"): ray[r.random((h, w)) < .985] = 0xFFFFFFFF   # waves without a ray, and with one or two
    j.image("ray", ray.view("f4"), hx.R32F); put(B, 640, "ray", "uav")
    z = f32(10 ** r.uniform(-1, 3.2, (h, w))); k = r.random((h, w)); z[k < .01] = 0; z[(k > .01) & (k < .01 + o.get("odd", .01))] = np.inf; z[(k > .05) & (k < .05 + o.get("odd", .01))] = np.nan
    if o.get("near"): z = f32(r.uniform(.1, 8, (h, w)))
    j.image("depth", z, hx.R32F); put(B, 320, "depth", "srv")
    # --- view constants (table B +192): size, rays of the view, depth
    v = f32(r.normal(size=64)); v[2:4] = (.1, .0); v[4:13] = r.normal(size=9) * 1.0; v[13:17] = (0, 0, 0, 0); v[17:19] = (w, h); v[19:21] = (1 / w, 1 / h)
    if "view" in o: v[4:13] = o["view"]
    if o.get("far_rays"): v[4:13] *= 1e18   # the squares of a place pass what a float holds
    raw(B, 192, "view", v, 4)
    # --- constants (table A +4128)
    cb = f32(r.uniform(.01, 1, (256, 4))); cu = cb.view("u4"); q = o.get("ratio", 1)
    cb[0] = (w, h, 1 / w, 1 / h); cb[1:3] = cb[0]; cb[3:6] = (w * q, h * q, 1 / (w * q), 1 / (h * q))
    cu[32:35] = r.integers(0, 2, (3, 4)); cu[44] = [r.integers(0, 8), *((o.get("tests", (1, 3, 4))[i] | (o.get("tests_far", 1) << 8) | (int(half(30.)) << 16)) for i in range(3))]
    cu[38] = (1, 2, 7 if o.get("alpha", 1) else 0, 3); cb[10, 3] = cb[23, 0] = cb[39, 2] = .002; cu[39, 0] = 0x1111; cu[26] = (1, 2, 3, o.get("cap", 9)); cu[24, 0] = 0x35; cb[47] = (.25, 1, 2, .7)
    cu[42, 2] = o.get("trust", 0); cb[48] = (1, .01, 2, 3); cb[45] = (.5, .25, 1, 1)
    if o.get("cb") == "heap": j.buffer("cb", np.concatenate([np.zeros((3, 4), "f4"), cb])); T.put(A, 4128, 0x80000000 | 3); j.view(hx.HEAP, "cb", "raw")
    else: j.buffer("cb", cb); put(A, 4128, "cb", "raw")
    c2 = f32(r.normal(size=(64, 4))); c2[12, 2] = .5; c2[22:26] = (np.eye(4) * 1. + r.normal(size=(4, 4)) * .2); c2[22:26, 3] = (0.002, .003, .004, 1.)
    if o.get("screen"): c2[22:26] = r.normal(size=(4, 4)) * .004; c2[25] = (.5, -.4, .5, 10.); c2[22:25, 3] = (1e-4, 2e-4, -1e-4)   # hits lie in the picture, ten units deep
    j.buffer("cb2", c2); put(B, 672, "cb2", "raw")
    # --- cells (table A +800)
    ce = f32(r.normal(size=600)); cu8 = ce.view("u4"); cu8[355], cu8[356] = 16, 8; cu8[460] = 4; ce[498] = o.get("radius", 20.)
    for i in range(8): ce[397 + 4 * i:401 + 4 * i] = (*r.normal(size=3) * .2, .04 * .4 ** i); ce[420 + 4 * i] = .05 * .4 ** i;
    raw(A, 800, "cells", ce, 8)
    # --- records (table A +576), 116 bytes each, and what they name: index, place and texture slots
    N = 64; rec = r.integers(0, 2**32, (N, 29), dtype="u4"); R0 = rec[:, 0]; R0[:] &= ~np.uint32(4096 | 2048 | 245760 | 512 | 0xC0000000)
    p = r.random(N); R0[p < .1] |= 4096; R0[(p > .1) & (p < .2)] |= 2048; R0[(p > .2) & (p < .35)] |= (1 << 13) * r.integers(1, 32, ((p > .2) & (p < .35)).sum()).astype("u4"); R0[r.random(N) < .2] |= 512; R0[r.random(N) < .05] |= 0xFFC00000; R0[(r.random(N) < .8)] &= ~np.uint32(4)
    s0 = slot[0] + 1; slot[0] += 24
    for i in range(6):   # index buffers: two words of a head, words of clusters, 16-bit indices below 1,024
        d = (r.integers(0, 1024, 1 << 17) | (r.integers(0, 1024, 1 << 17) << 16)).astype("u4"); d[0] = r.integers(0, 64); d[1] = r.integers(0, 64); d[3:300] = r.integers(0, 2**32, 297); sh = o.get("shift", int(r.integers(0, 4)) * 4)
        if o.get("broken"): d[:3] = (0, 5, 0x3F7F01); d[:2] |= (0xFFFF0000 if i % 2 else 0)   # the head's words: none, or bits that the masks must take
        if o.get("broken") and i % 3 == 2: d[:] = 0xFFFFFFFF   # an index buffer of ones alone
        j.buffer(f"ix{i}", np.concatenate([r.integers(1, 2**32, sh // 4).astype("u4"), d])); j.view(s0 + i, f"ix{i}", "raw"); shifts[s0 + i] = sh
    for i in range(6):   # texture places: pairs of floats (kind 2) or pairs of 16-bit numbers times a scale
        d = f32(r.normal(size=1 << 14)).view("u4") if i % 2 == 0 else r.integers(0, 2**32, 1 << 14, dtype="u4"); st = int(r.choice([8, 12, 24] if i % 2 == 0 else [4, 8, 20])); d = d.copy()
        d[:3] = f32([.25, -.5, .125]).view("u4"); d[3] = (2 if i % 2 == 0 else int(r.integers(3, 15))) | ((st // 4) << 5) | (int(r.integers(8, 60) * 4) << 7); d[31] = f32([1.5]).view("u4")[0]; sh = o.get("shift", int(r.integers(0, 4)) * 4)
        j.buffer(f"uv{i}", np.concatenate([r.integers(1, 2**32, sh // 4).astype("u4"), d])); j.view(s0 + 6 + i, f"uv{i}", "raw"); shifts[s0 + 6 + i] = sh
    for i in range(6):
        a, b = ((64, 64), (128, 32), (16, 256), (8, 8), (256, 128), (1, 1))[i]; mips = []; im = r.integers(0, 256, (b, a, 4)).astype("u1"); im[..., 3] = np.where(r.random((b, a)) < .6, 0, im[..., 3]); x, y = a, b
        while max(x, y) > 1: x, y = max(1, x // 2), max(1, y // 2); m = r.integers(0, 256, (y, x, 4)).astype("u1"); m[..., 3] = np.where(r.random((y, x)) < .6, 0, m[..., 3]); mips.append(m)
        j.image(f"tx{i}", im, hx.RGBA8U, mips=mips); j.view(s0 + 12 + i, f"tx{i}", "srv")
    for i in range(6): j.buffer(f"nm{i}", r.integers(0, 2**32, 4096, dtype="u4") if i < 3 else r.integers(0, 900, 4096).astype("u4")); j.view(s0 + 18 + i, f"nm{i}", "typed", hx.R32F)
    hi = (r.integers(0, 32, N) << 27).astype("u4"); rec[:, 3] = s0 + r.integers(0, 6, N) | hi; rec[:, 4] = s0 + 6 + r.integers(0, 6, N) | hi; rec[:, 13] = s0 + 12 + r.integers(0, 6, N) | hi
    rec[:, 5] = np.where(r.random(N) < .7, s0 + 18 + r.integers(0, 3, N), 0); neg = r.random(N) < .7; rec[:, 6] = np.where(neg, 0x80000000 | r.integers(0, 50, N), r.integers(0, 50, N)); rec[~neg, 3] = s0 + 21 + r.integers(0, 3, (~neg).sum())
    rec[neg, 3] = s0 + r.integers(0, 6, neg.sum()); rec[:, 7] = r.integers(0, 40, N); rec[:, 8] = r.integers(1, 4, N); rec[:, 17:21] = f32(r.normal(size=(N, 4)) * (1, 1, .5, .5)).view("u4"); rec[:, 21] = f32(r.uniform(0, 1, N)).view("u4")
    few = ~neg; R0[few] &= ~np.uint32(4096 | 2048 | 245760); R0[few] |= r.choice([4096, 2048, 8192, 1 << 15], few.sum()).astype("u4")   # typed index buffers: never alpha tested
    rec[:, 1] &= ~np.uint32(304 | 272 | 8); rec[r.random(N) < .25, 1] |= 32; rec[r.random(N) < .2, 1] |= 256; rec[r.random(N) < .5, 1] |= 8; rec[:, 22] = np.where(r.random(N) < .2, r.integers(0, 2**32, N), (r.integers(20, 28, N) << 27) | r.integers(0, 1 << 27, N)).astype("u4")
    if o.get("only27"): rec[:, 1] &= ~np.uint32(512 | 272); rec[:, 0] |= 1   # no record asks for a mark by itself: the ray's bit 27 alone decides
    raw(A, 576, "records", np.concatenate([rec, np.zeros((16383 - N, 29), "u4"), rec[:16]]) if o.get("broken") else rec, 12)
    # --- picture and history
    m = o.get("hist", (w, h)); W2, H2 = m
    f = lambda nm, a, fmt, base, byte: (j.image(nm, a, fmt), put(base, byte, nm, "srv"))
    f("hdepth", f32(1 - .1 / r.uniform(9.4, 10.6, (H2, W2))) if o.get("screen") else f32(.1 / 10 ** r.uniform(-1, 2, (H2, W2))), hx.R32F, A, 3008); f("normals", r.integers(0, 256, (H2, W2, 4)).astype("u1"), hx.RGBA8U, B, 288)
    f("motion", np.asarray(r.normal(size=(H2, W2, 2)) * 3, "f2"), hx.RG16F, A, 2112); f("pdepth", f32(r.uniform(8.5, 11.5, (H2, W2))) if o.get("screen") else f32(10 ** r.uniform(-1, 2, (H2, W2))), hx.R32F, B, 256)
    planes = np.zeros(64, "f4"); planes.view("u4")[:] = half(r.uniform(-50, 50, 64)) | (half(r.normal(size=64)) << 16); raw(A, 640, "planes", planes, 4)
    c3 = f32(r.normal(size=(200, 4))); c3[177, 1] = o.get("sky", -1. if seed % 2 else 2.); j.buffer("cb3", c3); put(A, 4224, "cb3", "raw"); d1 = f32(r.uniform(-.5, 1, (h, w))); d2 = f32(r.uniform(-.5, 1, (h, w)))
    f("sky0", d1, hx.R32F, A, 4000); f("sky1", d2, hx.R32F, A, 2432); raw(A, 896, "fog", f32(r.normal(size=256)), 0)
    raw(B, 160, "objA", r.integers(0, 2**32, 1 << 14, dtype="u4"), 4); raw(B, 0, "objB", r.integers(0, 2**32, 1 << 14, dtype="u4"), 8); raw(A, 32, "objC", r.integers(0, 2**32, 1 << 15, dtype="u4"), 12)
    # --- the copies of the triangles and the instances' places in them
    pool = [0]; at = []
    for i in range(6):
        geo = int(r.integers(2, 5)); cnt = r.integers(40, 70, geo); first = np.concatenate([[0], np.cumsum(cnt)]); at.append(4 * len(pool)); pool += [geo, *first.tolist(), *f32(r.normal(size=int(first[-1]) * 9) * 5).view("u4").tolist()]
    pv = np.array(pool, "u4"); flat = r.integers(0, len(pv) - 40, 20)   # a few triangles with two equal corners
    for a in flat: pv[a + 3:a + 6] = pv[a:a + 3] if a > 40 else pv[a + 3:a + 6]
    for i, a in enumerate(at): g = pool[a // 4]; pv[a // 4:a // 4 + g + 2] = pool[a // 4:a // 4 + g + 2]
    j.buffer("pool", pv)
    for k in range(2): j.buffer(f"inst{k}", np.where(r.random(16) < .2, 0xFFFFFFFF, np.array(at)[r.integers(0, 6, 16)]).astype("u4"))
    q = np.zeros((16, 4), "u4"); q[:, 0] = r.integers(0, 1024, 16) | np.where(r.random(16) < .8, 0x800000, 0); q[:, 1] = r.integers(0, 48, 16)
    if o.get("broken"):   # primitives whose index times 4 lies just below 2^32 (with the head's 12 it is 0xFFFFFFF8), or wraps; the largest record number (its 14 low bits name a record, the whole lies past the buffer) and a geometry that the copy has not
        q[:, 0] |= 0x800000; q[1::4, 3] = 0x3FFFFFFB; q[2::8, 3] = 0xFFFFFFFF; q[3::8, 1] = 0xFFFFFF; q[7::8, 2] = 5; q[6::8, 1:3] = (0xFFFFFF, 3)
    j.buffer("inst_words", q); j.root(1, 241, "inst_words")
    # --- outputs
    f2 = o.get("wide", False); names = ["o_normal", "o_t", "o_id", "o_hit", "o_aux", "o_cells", "o_bin0", "o_bin1", "o_mark"]
    for nm, byte in (("o_normal", 544), ("o_id", 608)): out(nm, (h, w), hx.R32F, "uav"); put(B, byte, nm, "uav")
    fm = hx.RGBA32F if f2 else hx.R32F; out("o_t", (h, w), fm, "uav"); put(B, 576, "o_t", "uav")
    typed(B, 512, "o_hit", 3 * w * h); typed(B, 448, "o_aux", w * h); typed(B, 384, "o_cells", 1 << 16)
    for nm, byte, sz in (("o_bin0", 352, 1 << 17), ("o_bin1", 480, 1 << 17), ("o_mark", 416, 1 << 15)): j.buffer(nm, np.full(sz, 1000, "u4")); s = put(B, byte, nm, "raw"); shifts[s] = o.get("shift", 4)
    j.buffer("o_rays", np.zeros(16, "u4")); j.root(1, 3240, "o_rays"); names.append("o_rays")
    j.buffer("t252", T.mem); j.buffer("t253", shifts)
    j.root(0, 0, "ud"); j.root(1, 252, "t252"); j.root(1, 253, "t253"); j.root(1, 3248, "inst0"); j.root(1, 3249, "inst1"); j.root(1, 3254, "pool")
    j.root_sampler(0, 1, 0); j.root_sampler(1, 1, 2)
    return name, j, (G, 1, 1), names

def scenes():
    """A + in the name: the small set that finds every planted fault (compare.py --only + --faults)."""
    # most rays start far enough away to trace once (sites 1, 3), then all near (sites 2 and 5, 4 and 6); site 7 after them
    yield job("mode0", 0, 1); yield job("mode1", 1, 2); yield job("mode2", 2, 3)
    yield job("near0", 0, 11, near=1, radius=1e4, tests=(4, 4, 4)); yield job("near2", 2, 13, near=1, radius=1e4, tests=(4, 4, 4))
    # another grid for the rays than for the picture; the constants in the heap view; a wide target whose other channels must stay
    yield job("grid1", 1, 21, ratio=2, cb="heap", wide=1); yield job("grid2", 2, 22, ratio=.5, cb="heap", wide=1)
    # hits taken from the picture (the sky and depth reads behind them), with the history tested and trusted; no marks
    yield job("screen0+", 0, 31, screen=1); yield job("screen1", 1, 32, screen=1, near=1, radius=1e4); yield job("screen2+", 2, 33, screen=1)
    yield job("bit27+", 0, 34, only27=1, tested=.004)   # few rays have bit 27, half have bit 26
    yield job("trust", 0, 35, screen=1, trust=1, marks=0)
    # the caps: every walk ends at its first candidate, at its second; no alpha test left, and many
    yield job("cap1", 0, 41, cap=1, screen=1); yield job("cap2", 2, 42, cap=2, near=1, radius=1e4, screen=1); yield job("cap3", 1, 43, cap=3, tests=(9, 9, 9), tested=1, near=1, radius=1e4); yield job("notests", 2, 44, tests=(0, 0, 0), tests_far=0)
    # places and directions that are no numbers or pass what a float holds; no direction; hardly a ray
    yield job("odd0+", 0, 51, odd=.04, far_rays=1, radius=1e18, screen=1); yield job("odd2", 2, 53, odd=.04, far_rays=1, radius=1e18, screen=1)
    yield job("view0", 1, 55, view=(0, 0, 0, 0, 0, 0, 0, 0, 0)); yield job("few", 0, 56, none=1)
    # indices that are broken: a product or a sum that wraps or ends just below 2^32, words of ones, with each shift a raw view can have
    for k, sh in enumerate((4, 8, 12)): yield job(f"broken{sh}" + "+" * (sh == 12), (2, 1, 0)[k], 71 + k, broken=1, shift=sh, near=k != 2, radius=(1e4, 1e4, 20.)[k], tested=1, tests=(6, 6, 6), tests_far=4, screen=1)
    # 3840 x 2160, the rays in its far corner (places past 2,048)
    yield job("uhd0", 0, 61, size=(3840, 2160), far_corner=1, screen=1, hist=(320, 180), groups=96); yield job("uhd2", 2, 63, size=(3840, 2160), far_corner=1, screen=1, hist=(320, 180), groups=96)
