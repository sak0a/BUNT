# SPDX-License-Identifier: GPL-3.0-or-later
"""f22a76fcb967ee59 (probe rays): made-up probes, rays and records, with a stand-in for the host's ray queries.

What a ray query answers is not what is compared, so EDITS puts the same stand-in in both texts: FakeQuery, a struct with the
methods of a RayQuery, whose Proceed() walks a few spheres made up from the structure view's number, skips faces and masks as
the flags say, commits opaque ones itself, hands the others out as candidates in no order of distance, and shortens the ray at
each commit. It writes every ray it is given (view, flags, mask, origin, direction, t) and how many Proceed() and commits
followed, or an Abort(), into the buffer "log": so the rays themselves are compared, bit for bit.
A wave has 8 lanes here, so the thread's index in its group of 32 is taken from the group index (one place in each text).
PROBE_DEFINES chooses the build's variant: "finite,limit" (what an RX 9070 XT runs, the default), "", "finite", "limit"; "finite,limit,multiply" for the tight text's second form.
The program adds counts by InterlockedAdd and writes one constant from several lanes: the order of lanes does not show."""
import os, re
import hx, numpy as np

OLD = "f22a76fcb967ee59.compute.hlsl"
NAMES = {"finite": "RDNA4_PROBE_FINITE", "limit": "RDNA4_RAY_LIMIT", "multiply": "TIGHT_OLD_MULTIPLY"}
SIZE = float(os.environ.get("PROBE_SIZE", "1"))

FAKE = """
RWByteAddressBuffer hx_log : register(u9, space1);
static uint hx_rays = 0;
uint hx_mix(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; x ^= x >> 16; return x; }
float hx_unit(uint x) { return float(hx_mix(x) >> 8) * 5.9604644775390625e-08f; }
struct FakeHit { float t; uint front, id, index, contribution, geometry, primitive; float2 bary; };
struct FakeQuery
{
    uint view, flags, mask, at, over, status, log, steps, commits, many; float3 o, d; float tmin, tmax; FakeHit c, k;
    void TraceRayInline(uint v, uint f, uint m, RayDesc r)
    {
        view = v; flags = f; mask = m; o = r.Origin; d = r.Direction; tmin = r.TMin; tmax = r.TMax; at = 0; over = 0; status = 0; steps = 0; commits = 0;
        k.t = tmax; k.front = 1; k.id = 0xabcdefu; k.index = 0xfedcbau; k.contribution = 0x123456u; k.geometry = 0x654321u; k.primitive = 0x777777u; k.bary = float2(0.123f, 0.456f); c = k;
        uint bytes; hx_log.GetDimensions(bytes); many = hx_log.Load(bytes - 4u); if (many != 0u) many += (gl_LocalInvocationIndex + hx_rays) % 10u;     // the scene's word at the log's end: so many candidates and up to 9 more
        log = ((gl_WorkGroupID.x * 32u + gl_LocalInvocationIndex) * 4u + hx_rays) * 48u; hx_rays += 1u;
        hx_log.Store4(log, uint4(1u + v | f << 8u | m << 16u, asuint(o))); hx_log.Store4(log + 16u, uint4(asuint(d), asuint(tmin))); hx_log.Store(log + 32u, asuint(tmax));
    }
    void Note() { hx_log.Store(log + 36u, steps); hx_log.Store(log + 40u, commits); hx_log.Store(log + 44u, over); }
    void Take() { k = c; tmax = c.t; status = 1; }
    bool Proceed()
    {
        steps += 1u;
        if (many != 0u && over == 0u)
        {
            if (at >= many) { Note(); return false; }
            uint w = hx_mix(at * 977u + view); at += 1u; c.t = k.t; if (status == 0u) c.t = min(k.t, 100.0f); c.t *= 0.9999f; c.front = w & 1u; c.id = w >> 8u; c.index = w & 0xffffu; c.contribution = (w >> 4u) & 255u; c.geometry = (w >> 12u) & 7u; c.primitive = at; c.bary = float2(0.25f, 0.5f);
            return true;
        }
        while (over == 0u && at < HX_THINGS * 2u)
        {
            uint n = at >> 1u, far = at & 1u, s = hx_mix((view == 2u ? 7000u : view * 1000u) + (n < 12u ? n & ~1u : n) * 16u + 77u); at += 1u;     // of the first 12 things, pairs share a place: equal t
            float3 m = float3(hx_unit(s), hx_unit(s + 1u), hx_unit(s + 2u)) * 2.0f - 1.0f; m *= HX_SPREAD; float radius = 0.4f + hx_unit(s + 3u) * HX_SPREAD * 0.25f;
            if (n == 23u) { m = 0.0f.xxx; radius = HX_SPREAD * 2.5f; if (d.y > 0.4f) continue; }   // walls around most of it
            float3 q = o - m; float a = dot(d, d), b = dot(q, d), e = b * b - a * (dot(q, q) - radius * radius);
            if (!(e > 0.0f) || !(a > 0.0f)) continue;
            float t = (-b + (far != 0u ? sqrt(e) : -sqrt(e))) / a;
            if (!(t >= tmin) || !(t < tmax)) continue;
            uint h = hx_mix(s + 9u + (n < 12u ? n & 1u : 0u)), front = n == 23u ? far : far ^ 1u ^ (h & 1u);
            if ((flags & 16u) != 0u && front == 0u) continue;
            if ((hx_mix(s + 4u) & mask) == 0u) continue;
            c.t = t; c.front = front; c.id = (h >> 1u) & 0xffffffu; c.index = n * 7u + (h >> 30u) * 65536u; uint g = hx_mix(h + (asuint(t) >> 19u)); c.contribution = (g >> 26u) == 3u ? 0xfffff0u + (g & 15u) : (g >> 4u) & 255u; c.geometry = ((g >> 20u) & 15u) == 7u ? 1023u : (g >> 12u) & 7u;
            c.primitive = hx_mix(asuint(t) & 0xffff0000u) & 0xfffffu; c.bary = float2(hx_unit(asuint(t)), hx_unit(asuint(t) + 5u)) * 0.5f;
            if ((h & 0x3000000u) == 0u && (flags & 2u) == 0u) { Take(); continue; }
            return true;
        }
        Note(); return false;
    }
    void CommitNonOpaqueTriangleHit() { commits += 1u; Take(); }
    void Abort() { over = 1u; Note(); }
    uint CommittedStatus() { return status; }
    float CommittedRayT() { return k.t; } float2 CommittedTriangleBarycentrics() { return k.bary; } bool CommittedTriangleFrontFace() { return k.front != 0u; }
    uint CommittedInstanceContributionToHitGroupIndex() { return k.contribution; } uint CommittedInstanceIndex() { return k.index; } uint CommittedGeometryIndex() { return k.geometry; } uint CommittedPrimitiveIndex() { return k.primitive; }
    float CandidateTriangleRayT() { return c.t; } uint CandidateInstanceID() { return c.id; } uint CandidateInstanceContributionToHitGroupIndex() { return c.contribution; }
    uint CandidateGeometryIndex() { return c.geometry; } uint CandidatePrimitiveIndex() { return c.primitive; } bool CandidateTriangleFrontFace() { return c.front != 0u; }
};
"""
def EDITS(t):
    def sub(rx, to, n=None):
        nonlocal t
        t, k = re.subn(rx, to, t, flags=re.M)
        assert k == n if n else k > 0, (rx, k)
    sub(r"^(?:uniform )?RaytracingAccelerationStructure (\w+) : register\(t(\d+), space1\);", lambda m: f"static const uint {m[1]} = {int(m[2]) - 248}u;", 3)
    sub(r"\bRayQuery<[^>]*>", "FakeQuery")
    sub(r"^(\s*)uint (\w+) = WaveGetLaneIndex\(\);", r"\1uint \2 = gl_LocalInvocationIndex;", 1)
    t = t.replace('#include "view_heap_layout.hlsli"', "static const uint NULL_SLOT = 999999u;\nstatic const uint HEAP_VIEW_SLOT = 606783u;")
    at = re.search(r"^static FakeQuery", t, re.M).start(); assert "static uint3 gl_WorkGroupID;" in t[:at]
    on = [NAMES[x] for x in os.environ.get("PROBE_DEFINES", "finite,limit").split(",") if x]
    return "".join(f"#define {x} 1\n" for x in on) + "#define HX_THINGS 24u\n#define HX_SPREAD 14.0f\n" + t[:at] + FAKE + t[at:]

def scenes():
    for name, k in (("mixed", {}), ("outside", dict(radius=0.0)), ("inside", dict(radius=60.0)), ("negative-radius", dict(radius=-25.0)), ("cap3", dict(cap=3)), ("cap1", dict(cap=1, radius=9.0)),
                    ("cap2-inside", dict(cap=2, radius=60.0)), ("bad-places", dict(bad=True)), ("bad-places-inside", dict(bad=True, radius=1e30)), ("4k", dict(w=3840, h=2160, full=True)), ("short-groups", dict(short=True)),
                    ("far", dict(depth=200.0)), ("close", dict(depth=3.0, reach=50.0)), ("near-all", dict(flags=0, depth=12.0)), ("runaway-first", dict(run=1)), ("runaway-second", dict(run=2)), ("runaway-third", dict(run=3)),
                    ("in-place", dict(inplace=True, ray=1000.0)), ("shifted", dict(shift=True)), ("zero-dirs", dict(axis=True)), ("on-the-edge", dict(edge=True, reach=40.0)), ("last-edge", dict(edge=True, last=1, reach=40.0)), ("thick", dict(thick=True)), ("tiny-t", dict(tiny=True, cap=2, flags=0)), ("cap0", dict(cap=0)), ("huge-grid", dict(huge=True, last=1, reach=40.0)), ("at-the-limit", dict(many=4090)), ("at-the-limit-inside", dict(many=4090, radius=60.0, flags=0))):
        yield scene(name, **k)

def hash_(s):
    h = 5381
    for ch in s: h = (h * 33 + ord(ch)) & 0xffffffff
    return h

def scene(name, radius=14.0, cap=0xffff, bad=False, w=2560, h=1440, full=False, short=False, depth=30.0, reach=6.0, flags=None, run=0, inplace=False, ray=-1.0, shift=False, axis=False, edge=False, last=5, thick=False, tiny=False, huge=False, many=0):
    rng = np.random.default_rng(hash_(name)); f4 = np.float32; bits = lambda x: np.asarray(x, f4).view("u4")
    probes, groups = max(int(40 * SIZE), 16), int((8 if many else 96) * SIZE) or 1; base = 700 if full else 3     # the first probe's number
    total = base + probes; nrays = total * 128
    # the probes: place on the screen 13 + 13 bits, 6 bits of flags; depth; material word
    px, py = rng.integers(0, w, probes), rng.integers(0, h, probes)
    if full: px[:4], py[:4] = [w - 1, w - 1, 0, 8191], [h - 1, 0, h - 1, 8191]
    fl = rng.integers(0, 64, probes) if flags is None else np.full(probes, flags); z = (rng.random(probes) ** 2 * depth + .2).astype(f4)
    if flags is None: fl = np.where(rng.random(probes) < .6, fl & ~4, fl)
    if bad: z[:14] = [np.inf, np.nan, -1, 0.0, -0.0, 1e-42, 3e38, 1e38, 3.4e38, 1e-30, 2e38, 1.7e38, 1e20, 5e37]
    rec = np.zeros((total, 3), "u4"); rec[base:, 0] = (px | py << 13 | fl << 26).astype("u4"); rec[base:, 1] = bits(z); rec[base:, 2] = np.where(rng.random(probes) < .4, 3 << 24, rng.integers(0, 2**32, probes)).astype("u4")
    dirs = rng.integers(0, 2**26, nrays).astype("u4"); pick = rng.random(nrays); dirs[pick < .03] |= np.uint32(0x40000000); octa = np.array([0, 4095, 4096, 8191, 4095 | 4095 << 13, 4096 | 4096 << 13, 8191 | 8191 << 13, 4095 << 13, 8191 << 13, 4096 | 4095 << 13], "u4")
    k = pick > (.3 if axis else .97); dirs[k] = rng.choice(octa, k.sum())
    # the list of rays (ray << 16 | probe): neighbours are alike, as after the ray binning; a ray that is in twice gives the same twice
    rays = (rng.integers(0, 128, groups * 32) << 16 | rng.integers(base, total, groups * 32)).astype("u4")
    if name != "mixed": rays = np.sort(rays)
    n = rng.integers(0, 32, groups) if short else np.where(rng.random(groups) < .85, 0, rng.integers(1, 32, groups)); gl = np.concatenate([np.zeros(5, "u4"), n.astype("u4") << 27 | np.arange(groups, dtype="u4") * 32])
    a0 = np.zeros(32, f4); a0[19], a0[20] = 1 / w, 1 / h; a0[4:13] = [1.6, .1, .05, .02, .9, -.1, -.03, .04, 1.0]                                 # the camera
    c = np.zeros(128, "u4")
    def put(at, *v): c[at // 4:at // 4 + len(v)] = [x if isinstance(x, int) else int(bits(x)) for x in v]
    put(76, 5); put(96, 0.0, 0.02); put(112, 9, 2.5, cap); put(160, reach, ray); put(272, 0.01, 0.2, 0.8, -0.05); put(460, 0.05 if name != "near-all" else 1.5); put(492, 0.3 if name != "near-all" else 4.0)
    if name == "near-all": put(76, 0)
    if thick: put(460, 8.0); put(492, -6.0); put(272, 0.0, 0.3, 1.0, -0.1)
    if tiny: put(272, 2.0, 2.0, 0.0, 0.0)
    T = np.zeros(18000 if run else 600, "u4"); tf = T.view(f4); levels = last
    if run: tf[1200 // 4:] = 1e7
    for i in range(1 if run else levels):
        e = 7.0 * 2 ** i * (1.6 if not run else .9); o = rng.normal(size=3) * .02
        tf[(1200 + 16 * i) // 4:(1216 + 16 * i) // 4] = [*o, 1 / e]; tf[(1292 + 16 * i) // 4] = 1.3 / e; tf[(1588 + 16 * i) // 4:(1604 + 16 * i) // 4] = [*o, 1.1 / e]; tf[(1680 + 16 * i) // 4] = 1.2 / e; tf[(1052 + 16 * i) // 4] = .25 * 2 ** i
    if run > 1:   # so that the first search ends, and the second or the third does not
        tf[1212 // 4] = tf[1292 // 4] = 1 / 60. if run == 2 else 1 / 9.
        if run == 3: tf[1600 // 4] = tf[1680 // 4] = 1e-5; put(160, 1000.0)
    if edge: T[1200 // 4:1212 // 4] = bits([0, 1, 0]); T[1212 // 4] = T[1292 // 4] = 0; T[1588 // 4:1600 // 4] = bits([1, 0, 0]); T[1600 // 4] = T[1680 // 4] = 0     # a level in which every place is exactly on the edge
    T[1032 // 4], T[1036 // 4], T[1420 // 4], T[1424 // 4] = 16, 9, 12, 7; T[1836 // 4] = 0 if run in (1, 3) else levels; T[1840 // 4] = 0 if run == 2 else levels; tf[1992 // 4] = radius
    if huge: T[1036 // 4] = T[1424 // 4] = 0x80000010; tf[1208 // 4] = tf[1596 // 4] = 1; tf[1292 // 4] = tf[1680 // 4] = 0     # 2^31 + 16 cells in z, every place at the upper edge of them
    R = rng.integers(0, 2**32, (270, 29)).astype("u4"); k = rng.random((270, 8)); R[:, 0] = (k[:, 0] < .12) * 4096 | (k[:, 1] < .15) * 2048 | (k[:, 2] < .1) * 0x20000 | (k[:, 3] < .1) * 0x8000 | (k[:, 4] < .35) * 512 | (k[:, 5] < .8) * 0xffc00000 | (k[:, 6] < .5) * 0x3f00ff
    if radius == 60.0: R[:, 0] &= np.where(rng.random(270) < .5, 0xffc00000, 0xffffffff).astype("u4")
    prev = np.where(rng.random(nrays) < .25, 0, rng.random(nrays) * .3).astype(f4)
    if tiny: prev = rng.choice(np.array([1.0, 1.0000001, 1.00001, 1.00002, 1.00003, 1.00005, 1.00006103, 1.000062, 1.0001, 0.9999, -0.0, 1e-5], f4), nrays); rec[:, 2] = 3 << 24     # with a capped hit's -1: a t too small for a 16-bit float
    j = hx.Job(hx.CACHE / f"f22-{name}-{SIZE:g}"); ud = np.zeros(16, "u4"); ud[4], ud[5], ud[8], ud[9] = 2048 * 32, 64 * 32, 5, 0x1234ff; t = hx.Table(); sh = np.zeros(4096, "u4"); slot = 20
    def bind(tab, byte, nm, arr, kind, *a):
        nonlocal slot
        slot += 1; s = 4 * ((slot % 3) + 1) if shift and kind == "raw" else 0
        if s: arr = np.concatenate([np.full(s // 4, 0x7fc12345, "u4"), np.ascontiguousarray(arr).view("u4").ravel()]); sh[slot] = s
        j.buffer(nm, arr); j.view(slot, nm, kind, *a); t.put(int(ud[tab]), byte, slot)
    T5, T4, F = 5, 4, hx.R32F
    bind(T5, 0x0, "rays", rays, "typed", F); bind(T5, 0x40, "groups", gl, "typed", F); bind(T5, 0xe0, "probes", rec, "raw"); bind(T4, 0xe0, "dirs", dirs, "typed", F); bind(T5, 0xa0, "camera", a0, "raw")
    bind(T5, 0x80, "prev", prev, "typed", F); bind(T4, 0x380, "levels", T, "raw"); bind(T4, 0x260, "records", R, "raw")
    if inplace: heap = np.zeros(1024, "u4"); heap[256:384] = c; j.buffer("heap", heap); j.view(hx.HEAP, "heap", "raw"); t.put(int(ud[T5]), 0x1c0, 0x80000000 | 1024 >> 4)
    else: j.buffer("consts", c); j.view(19, "consts", "raw"); t.put(int(ud[T5]), 0x1c0, 19)
    bind(T5, 0x160, "hits", np.full(nrays * 3, 0x11111111, "u4"), "rwtyped", F); bind(T5, 0x180, "t", np.full(nrays, 0x22222222, "u4"), "rwtyped", F); bind(T5, 0x140, "bin", np.full(nrays, 0x33333333, "u4"), "rwtyped", F)
    bind(T5, 0x100, "counts", np.zeros(20000, "u4"), "raw"); bind(T5, 0x120, "marks", np.zeros(12 * 12 * 7 * 6, "u4"), "rwtyped", F); bind(T4, 0xec0, "cells", np.zeros(16 * 16 * 9 * 6, "u4"), "rwtyped", F)
    j.buffer("ud", ud); j.buffer("t252", t.mem); j.buffer("t253", sh); log = np.zeros(groups * 32 * 48 + 12, "u4"); log[-1] = many; j.buffer("log", log); j.root(0, 0, "ud"); j.root(1, 252, "t252"); j.root(1, 253, "t253"); j.root(1, 3009, "log")
    return name, j, (groups, 1, 1), ["hits", "t", "bin", "counts", "marks", "cells", "log"]

FAULTS = [("the limit of candidates is gone", "cap = min(cap, 4095u);", "cap = min(cap, 65535u);"), ("the limit of candidates is one higher", "cap = min(cap, 4095u);", "cap = min(cap, 4096u);"),
    ("a grid above 2^31 cells is taken as it is", "uint2 end = min(size, 2147483648u.xx);\n        float best", "uint2 end = size;\n        float best"), ("a true hit of geometry 1023 counts as a record", "result.geometry == GEOMETRY_NONE;", "(result.geometry == GEOMETRY_NONE && result.primitive == 4294967295u);"),
    ("infinity goes to sites 4 and 5", "bool from_place = plausible && (", "bool from_place = most <= 0x7f800000u && ("), ("a cap of 0 is no cap", "bool capped = cap <= count;", "bool capped = cap != 0u && cap <= count;"),
    ("the first search stops by the other grid's count", "level_last = level_word(1836u)", "level_last = level_word(1840u)"), ("the ray begins one step further", "mad(9.9999997473787516355514526367188e-05f, _476, _664)", "mad(9.9999997473787516355514526367188e-05f, _476, asfloat(asuint(_664) + 1u))"),
    ("rays from infinity count as plausible", "bool plausible = most < 0x7f800000u;", "bool plausible = most <= 0x7f800000u;"), ("the cap at one more candidate", "if (cap <= count) { site1.Abort(); capped = true; break; }", "if (cap < count) { site1.Abort(); capped = true; break; }"),
    ("a capped walk keeps its geometry", "if (capped) result.geometry = GEOMETRY_NONE;", "if (false) result.geometry = GEOMETRY_NONE;"), ("the mark loses its top bit", "if (top) mark |= 2147483648u;", "if (top) mark |= 0u;"),
    ("a class at the hit's own distance is left out (site 1)", "result.class_ = (class_t <= t) ? class_ : 31u;", "result.class_ = (class_t < t) ? class_ : 31u;"), ("a mark at the hit's own distance is taken", "(mark_t < t) ? mark : 0u", "(mark_t <= t) ? mark : 0u"),
    ("site 3 forgets the instance's t", "instance_t = ct; number = 1u + (1023u & site3", "number = 1u + (1023u & site3"), ("a sphere of no size still moves the ray", "if (!(sphere <= 0.0f))", "if (!(sphere <= -1e30f))"),
    ("site 3's ray is a step longer", "RayDesc r = {leave, 0.0f, direction, left};", "RayDesc r = {leave, 0.0f, direction, asfloat(asuint(left) + 1u)};"), ("site 4 takes the nearest of both faces", "if (site4.CandidateTriangleFrontFace()) front_t", "if (true) front_t"),
    ("site 4's test without its second half", "(_2098 || (_2096 && _2097))", "(_2096 && _2097)"), ("site 5 on hits of both structures", "if (!result.near_scene && !no_far)", "if (!no_far)"), ("the wrong record's width", "record &= 16383u;", "record &= 127u;"),
    ("the second grid's edge is inside", "abs(in_level.y) >= 1.0f || abs(in_level.z) >= 1.0f;", "abs(in_level.y) >= 1.0f || abs(in_level.z) >= 2.0f;"), ("the last level's edge is outside", "if (!(1.0f < abs(in_level.x) ||", "if (!(1.0f <= abs(in_level.x) ||"), ("the last of equal cells", "if (v > best) { best = v;", "if (v >= best) { best = v;"),
    ("y and z of a cell change places", "uint y = c.low.y + (k >> 1u), z = c.low.z + (k & 1u);", "uint y = c.low.y + (k & 1u), z = c.low.z + (k >> 1u);"), ("the search gives up too late", "if (level == 4095u) { lost = true; break; }", "if (level == 9000u) { lost = true; break; }"),
    ("a bin counts one for a wave", "uint lanes = WaveActiveCountBits(counted);", "uint lanes = 1u;"), ("the 16-bit t rounds down", "((_3519 + 4095u)", "((_3519 + 0u)"), ("the records without their view's shift", "min((moved < shift_records) ? at : moved", "min((moved < shift_records) ? at : at"),
    ("constants in place read from the heap's start", "base_constants = in_place ? (row3[2] << 4u) : 0u;", "base_constants = 0u;"), ("the wrong entry of a table", "view_cells = view_of(cells);", "view_cells = view_of(row2[1]);"), ("the near test at 31", "if (!(32.0f > _196)", "if (!(10.0f > _196)"),
    ("t stored without the bias", "result.t = from_start;", "result.t = result.t;"), ("no far structure for bit 3", "bool no_far = !_448;", "bool no_far = (_234 & 8u) != 0u;")]
