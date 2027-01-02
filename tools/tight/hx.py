# SPDX-License-Identifier: GPL-3.0-or-later
"""Compile a replacement shader, run it on made-up inputs (lavapipe) and count it (RADV/ACO as gfx1201).

  import hx
  spv  = hx.compile(path_or_text, run=True, defines=["X=1"], edits=[("old","new")])
  j    = hx.Job(workdir); j.image("depth", arr, hx.R32F); j.view(slot, "depth", "srv"); ...
  outs = j.run(spv, groups=(w,h,1), dump=["out"])     # dict name -> numpy array
  hx.stats(spv) / hx.asm(spv)                          # needs run=False (keeps WaveSize(32))

run=True takes [WaveSize(..)] out (lavapipe has 8 lanes a wave) and moves the heap's far slots (606,783 the heap
view, 999,999 the null view) to 4,094 and 4,095, in both texts alike. Slot 4,095 is bound as a null view.
Environment: DXC (else dxc on the path), HX_SHADERS (shaders/replace), HX_RUNNER and HX_CACHE (in target/tight),
RGA (else rga on the path). How to build the runner: README.md.
"""
import hashlib, os, re, shutil, subprocess, sys
from pathlib import Path
import numpy as np

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
RUNNER = Path(os.environ.get("HX_RUNNER") or REPO / "target/tight/runner")
DXC = os.environ.get("DXC") or shutil.which("dxc") or "dxc"
ICD = "/usr/share/vulkan/icd.d/"
CACHE = Path(os.environ.get("HX_CACHE") or REPO / "target/tight/cache"); CACHE.mkdir(parents=True, exist_ok=True)
os.environ.setdefault("HX_SHADERS", str(REPO / "shaders/replace"))   # the scenes read it too
# VkFormat numbers
R8U, RG8U, RGBA8U = 9, 16, 37
R8UI, R16UI, R32UI, RG32UI, RGBA32UI = 13, 74, 98, 101, 107
R16F, RG16F, RGBA16F = 76, 83, 97
R16U, RG16U, RGBA16U, RGBA16UI, RG16UI = 70, 77, 91, 95, 81
R32F, RG32F, RGB32F, RGBA32F = 100, 103, 106, 109
A2B10G10R10U, B10G11R11F, E5B9G9R9F = 64, 122, 123
NULL, HEAP = 4095, 4094

RUN_SLOTS = "#ifndef BUNT_VIEW_HEAP_LAYOUT_INCLUDED\n#define BUNT_VIEW_HEAP_LAYOUT_INCLUDED\nstatic const uint NULL_SLOT = 4095u;\nstatic const uint TITLE_LIMIT = 4093u;\nstatic const uint HEAP_VIEW_SLOT = 4094u;\n#endif"
def _hash(*a): return hashlib.sha1(repr(a).encode()).hexdigest()[:20]

def compile(src, run=True, defines=(), edits=(), include=(), entry="main", extra=()):
    """HLSL (a path, or the text with base= its folder in include) to SPIR-V; returns the .spv path."""
    p = Path(src) if "\n" not in str(src) else None
    text = p.read_text() if p else src
    inc = [str(p.parent), str(p.parent.parent)] if p else []
    inc += [str(i) for i in include]
    for old, new in edits:
        if old not in text: raise ValueError(f"edit does not match: {old[:60]!r}")
        text = text.replace(old, new)
    if run:
        # the far slots also come from this include: take its text in, so that they are moved below with the others
        for d in inc:
            h = Path(d, "view_heap_layout.hlsli")
            if h.exists(): text = re.sub(r'(?m)^[ \t]*#include[ \t]+"(\.\./)?view_heap_layout\.hlsli"[^\n]*$', lambda _: RUN_SLOTS, text); break
        text = re.sub(r"\[WaveSize\([^)]*\)\]", "", text)
        text = text.replace('#include "view_heap_layout.hlsli"', "static const uint NULL_SLOT = 999999u, TITLE_LIMIT = 606782u, HEAP_VIEW_SLOT = 606783u;")
        text = re.sub(r"\b999999u\b", "4095u", text); text = re.sub(r"\b606783u\b", "4094u", text)
        text = re.sub(r"\b999999\b", "4095", text); text = re.sub(r"\b606783\b", "4094", text)
    incs = "".join(Path(d, f).read_text() for d in inc for f in os.listdir(d) if f.endswith((".hlsli", ".h")))
    out = CACHE / (_hash("nan as in DXIL", text, run, tuple(defines), tuple(extra), entry, hashlib.sha1(incs.encode()).hexdigest()) + ".spv")
    if not out.exists():
        f = CACHE / (out.stem + f".{os.getpid()}.hlsl"); f.write_text(text)
        cmd = [DXC, "-nologo", "-spirv", "-T", "cs_6_6", "-E", entry, "-HV", "2021", "-O3", "-fspv-target-env=vulkan1.3",
               "-fvk-bind-resource-heap", "0", "2", "-fvk-bind-sampler-heap", "1", "2", "-fvk-bind-counter-heap", "2", "2",
               "-fvk-s-shift", "1000", "all", "-fvk-b-shift", "2000", "1", "-fvk-u-shift", "3000", "all",
               "-fspv-use-unknown-image-format", "-fvk-use-dx-layout", "-Vd", *extra]
        for d in defines: cmd += ["-D", d]
        for i in inc: cmd += ["-I", i]
        r = subprocess.run(cmd + [str(f), "-Fo", str(out) + f".{os.getpid()}"], capture_output=True, text=True)
        if r.returncode: raise RuntimeError(r.stderr[-6000:])
        part = str(out) + f".{os.getpid()}"
        # Made to say what the card's DXIL says. DXC writes `x != y` as an ordered test here and as an unordered one in DXIL
        # (NaN != y is true there), and clamp and saturate as FClamp, which says nothing of NaN (DXIL: the lower bound).
        s = was = dis(part); s = s.replace("OpFOrdNotEqual", "OpFUnordNotEqual"); s = re.sub(r"(OpExtInst %\S+ %\S+) FClamp\b", r"\1 NClamp", s)
        if "OpImageTexelPointer" in s:   # atomics on a texture or typed buffer want its format named: R32_UINT is the only one they use
            s = re.sub(r"(OpTypeImage %uint (?:2D|Buffer) \d \d \d 2 )Unknown", r"\1R32ui", s)
        if s != was: subprocess.run(["spirv-as", "--preserve-numeric-ids", "--target-env", "vulkan1.3", "-", "-o", part], input=s, text=True, check=True)
        v = subprocess.run(["spirv-val", "--target-env", "vulkan1.3", "--scalar-block-layout", part], capture_output=True, text=True)
        if v.returncode: raise RuntimeError("spirv-val: " + v.stderr[-2000:] + v.stdout[-2000:])
        os.replace(part, out); f.unlink()
    return str(out)

def dxil(src, defines=(), include=()):
    """The DXIL container with the build script's flags (to see that it validates and what it holds)."""
    p = Path(src); out = CACHE / (_hash(p.read_text(), tuple(defines), "dxil") + ".dxil")
    cmd = [DXC, "-nologo", "-T", "cs_6_6", "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect"]
    for d in defines: cmd += ["-D", d]
    for i in [p.parent, p.parent.parent, *include]: cmd += ["-I", str(i)]
    r = subprocess.run(cmd + [str(p), "-Fo", str(out)], capture_output=True, text=True)
    if r.returncode: raise RuntimeError(r.stderr[-6000:])
    return str(out)

def dis(spv): return subprocess.run(["spirv-dis", "--no-color", spv], capture_output=True, text=True, check=True).stdout

_types = {}
def layout(spv):
    """What the program binds: [(set, binding, kind, count)]."""
    if spv in _types: return _types[spv]
    t = dis(spv); sets, binds = {}, {}
    for v, s in re.findall(r"OpDecorate (%\S+) DescriptorSet (\d+)", t): sets[v] = int(s)
    for v, b in re.findall(r"OpDecorate (%\S+) Binding (\d+)", t): binds[v] = int(b)
    ptr = dict(re.findall(r"(%\S+) = OpVariable (%\S+) ", t)); target = {a: (c, b) for a, c, b in re.findall(r"(%\S+) = OpTypePointer (\S+) (%\S+)", t)}
    ty = {a: (o, r.split()) for a, o, r in re.findall(r"(%\S+) = (OpType\w+)(.*)", t)}
    block = set(re.findall(r"OpDecorate (%\S+) Block", t)); out = {}
    for v in sets:
        cls, inner = target[ptr[v]]; o, r = ty[inner]; array = o in ("OpTypeRuntimeArray", "OpTypeArray")
        if array: inner = r[0]; o, r = ty[inner]
        if sets[v] == 2:
            k = ("sampler", 64) if binds[v] == 1 else ("heap", 4096) if binds[v] == 0 else ("ssbo", 1)
        elif cls == "Uniform": k = ("ubo", 1)
        elif cls == "StorageBuffer": k = ("ssbo", 1)
        elif o == "OpTypeSampler": k = ("sampler", 1)
        elif o == "OpTypeAccelerationStructureKHR": k = ("as", 1)
        else: k = ("rwtex" if r and r[5] == "2" else "tex", 1)
        out[(sets[v], binds[v])] = k
    _types[spv] = [(s, b, k, c) for (s, b), (k, c) in sorted(out.items())]
    return _types[spv]

def _spawn(mode, job, icd, env=()):
    e = dict(os.environ, VK_ICD_FILENAMES=ICD + icd, VK_DRIVER_FILES=ICD + icd, MESA_SHADER_CACHE_DISABLE="true", **dict(env))
    r = subprocess.run([str(RUNNER), mode, str(job)], capture_output=True, text=True, env=e)
    if r.returncode: raise RuntimeError(f"runner {mode}: {r.returncode}\n{r.stderr[-3000:]}")
    return r.stdout

def _count(spv, mode, wave, chip):
    job = CACHE / f"stat{os.getpid()}.job"
    job.write_text(f"spv {spv}\nwave {wave}\n" + "".join("layout %d %d %s %d\n" % l for l in layout(spv)))
    return _spawn(mode, job, "radeon_icd.json", {"RADV_FORCE_FAMILY": chip}.items())

def stats(spv, wave=32, chip="gfx1201"):
    o = _count(spv, "stats", wave, chip); return {a: float(b) for a, b in re.findall(r"^(.*?) = ([\d.e+-]+)$", o, re.M)}

def asm(spv, wave=32, chip="gfx1201"): return _count(spv, "asm", wave, chip)

OPS = [("image_sample/gather", r"image_(sample|gather)"), ("image_load", r"image_load"), ("image_store", r"image_store"), ("bvh", r"image_bvh|ds_bvh"),
       ("buffer", r"buffer_(load|store|atomic)\w*"), ("s_load/s_buffer", r"s_(buffer_)?load"), ("lds", r"ds_(load|store|read|write|[a-z]+_rtn|or|and|add)"),
       ("valu", r"v_"), ("salu", r"s_(?!load|buffer|waitcnt|wait_|delay|clause|code_end|nop)"), ("branch", r"s_c?branch"), ("waits", r"s_wait"),
       ("trans", r"v_(rcp|rsq|sqrt|exp|log|sin|cos)_"), ("f16/i16/packed", r"v_\w*(_[fbiu]16|_pk_)")]
def ops(spv, **k):
    """Instructions of the listing by kind (static, not weighed by how often they run)."""
    lines = [l.strip() for l in asm(spv, **k).splitlines()]; return {n: sum(bool(re.match(r, l)) for l in lines) for n, r in OPS}

def dtype_of(fmt):
    return {R8U: ("u1", 1), RG8U: ("u1", 2), RGBA8U: ("u1", 4), R8UI: ("u1", 1), R16UI: ("u2", 1), R32UI: ("u4", 1), RG32UI: ("u4", 2), RGBA32UI: ("u4", 4), R16F: ("f2", 1),
            RG16F: ("f2", 2), RGBA16F: ("f2", 4), R16U: ("u2", 1), RG16U: ("u2", 2), RGBA16U: ("u2", 4), RGBA16UI: ("u2", 4), RG16UI: ("u2", 2), R32F: ("f4", 1), RG32F: ("f4", 2),
            RGB32F: ("f4", 3), RGBA32F: ("f4", 4), A2B10G10R10U: ("u4", 1), B10G11R11F: ("u4", 1), E5B9G9R9F: ("u4", 1)}[fmt]

class Job:
    def __init__(self, work):
        self.work = Path(work); self.work.mkdir(parents=True, exist_ok=True); self.lines = []; self.res = {}
        self.view(NULL, "null", "srv")
    def file(self, name): return self.work / f"{name}_.in"   # Windows takes aux.in, con.in and a few more for devices
    def image(self, name, arr, fmt, kind="2d", mips=()):
        """arr: [d or layers,] h, w[, channels], the format's type; mips: the smaller levels, same order."""
        t, c = dtype_of(fmt); lev = [np.ascontiguousarray(a, dtype=t) for a in (arr, *mips)]; a = lev[0]
        sh = a.shape[:-1] if c > 1 else a.shape
        if c > 1: assert a.shape[-1] == c, (name, a.shape, c)
        h, w = sh[-2:]; n = sh[0] if len(sh) == 3 else 1
        d, l = (n, 1) if kind == "3d" else (1, n)
        f = self.file(name); f.write_bytes(b"".join(x.tobytes() for x in lev))
        self.lines.append(f"img {name} {2 if kind == '3d' else 1} {fmt} {w} {h} {d} {l} {len(lev)} {np.dtype(t).itemsize * c} {f}")
        self.res[name] = ([x.shape for x in lev], t)
    def buffer(self, name, arr):
        a = np.ascontiguousarray(arr); f = self.file(name); f.write_bytes(a.tobytes())
        self.lines.append(f"buf {name} {max(a.nbytes, 16)} {f}"); self.res[name] = ([a.shape], a.dtype)
    def view(self, slot, name, kind, *args):
        """kind: srv|uav [2d|2da|3d|cube|cubea [mip [format]]], raw [byte offset], typed|rwtyped format."""
        self.lines.append(" ".join(map(str, ("view", slot, name, kind, *args))))
    def root(self, set_, binding, name):
        """b<n> space0: (0, n); b<n> space1: (1, 2000+n); t<n> space1: (1, n); u<n>: (space, 3000+n)."""
        self.lines.append(f"root {set_} {binding} {name}")
    def heap_sampler(self, slot, linear=1, addr=2, cmp=-1): self.lines.append(f"heapsampler {slot} {linear} {addr} {cmp}")   # addr: 0 wrap, 2 clamp, 3 border (black)
    def root_sampler(self, n, linear=1, addr=2, cmp=-1, space=0): self.lines.append(f"rootsampler {space} {1000 + n} {linear} {addr} {cmp}")
    def run(self, spv, groups, dump, tag="a", lanes=None):
        """groups: one (x,y,z) or a list of them, run one after another; dump: names to read back."""
        g = [groups] if isinstance(groups[0], int) else groups
        job = self.work / f"{tag}.job"; outs = {d: self.work / f"{d}.{tag}.out" for d in dump}
        job.write_text(f"spv {spv}\n" + "".join("layout %d %d %s %d\n" % l for l in layout(spv)) + "\n".join(self.lines) + "\n"
                       + "".join("dispatch %d %d %d\n" % tuple(x) for x in g) + "".join(f"dump {d} {p}\n" for d, p in outs.items()))
        _spawn("run", job, "lvp_icd.json", (("LP_NUM_THREADS", os.environ.get("LP_NUM_THREADS", "2")),))
        r = {}
        for d, p in outs.items():
            shapes, t = self.res[d]; raw = np.fromfile(p, dtype=t); o = 0; lev = []
            for s in shapes: n = int(np.prod(s)); lev.append(raw[o:o + n].reshape(s)); o += n
            r[d] = lev[0] if len(lev) == 1 else lev
        return r

class Table:
    """A view table as the engine hands it over: word(byte offset) = heap slot, read at ((base + b) >> 5) << 2 of t252."""
    def __init__(self, words=4096): self.mem = np.full(words, NULL, np.uint32)
    def put(self, base, byte, slot): self.mem[(base + byte) >> 5] = slot

def diff(a, b):
    """Compare two outputs by their bits; returns (values, values that differ, largest step between them)."""
    a, b = np.asarray(a), np.asarray(b); u = {1: np.uint8, 2: np.uint16, 4: np.uint32}[a.dtype.itemsize]
    x, y = a.ravel().view(u), b.ravel().view(u); ne = x != y
    if a.dtype.kind == "f":   # NaNs are one value; +0 and -0 are not
        ne &= ~(np.isnan(a.ravel()) & np.isnan(b.ravel())); top = 1 << (a.dtype.itemsize * 8 - 1)
        def order(v): v = v.astype(np.int64); return np.where(v & top, top - v, v)
        s = np.abs(order(x) - order(y))
    else: s = np.abs(x.astype(np.int64) - y.astype(np.int64))
    return x.size, int(ne.sum()), int(s[ne].max()) if ne.any() else 0

RGA = os.environ.get("RGA") or "rga"
def rga(spv, chip="gfx1201"):
    """AMD's own offline compiler (Radeon GPU Analyzer, LLPC, Linux): (numbers, listing). It picks the wave size itself."""
    d = CACHE / f"rga{os.getpid()}"; d.mkdir(exist_ok=True)
    r = subprocess.run([RGA, "-s", "vk-spv-offline", "-c", chip, "--isa", str(d / "i.txt"), "-a", str(d / "a.csv"), "--comp", str(spv)], capture_output=True, text=True)
    isa = next(d.glob("*i*comp*.txt"), None)
    if not isa: raise RuntimeError(r.stdout[-1500:] + r.stderr[-1500:])
    a = next(d.glob("*a_comp.csv")).read_text().splitlines(); n = dict(zip(a[0].split(","), a[1].split(","))); t = isa.read_text(); isa.unlink()
    lines = [l.strip() for l in t.splitlines()]
    k = {n2: sum(bool(re.match(rx, l)) for l in lines) for n2, rx in OPS}; k["all"] = sum(bool(re.match(r"(v_|s_|image_|buffer_|ds_|tbuffer_|global_)", l)) for l in lines)
    k["wave"] = 32 if t.count("exec_lo") > t.count("exec,") else 64
    k["vgprs"], k["sgprs"], k["bytes"] = (int(n[x]) for x in ("USED_VGPRs", "USED_SGPRs", "ISA_SIZE")); return k, t
