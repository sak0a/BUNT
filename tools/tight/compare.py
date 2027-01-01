# SPDX-License-Identifier: GPL-3.0-or-later
"""Today's text of a program against the tight one, on the made-up scenes of scenes/<hash>.py.

  python3 tools/tight/compare.py <hash> [--old FILE] [--new FILE] [--faults] [--counts] [--save DIR] [--only PART] [--tag T]

scenes/<hash>.py has:  def scenes(): yields (name, hx.Job, (gx, gy, gz), [names to compare])
  OLD = "fast-cs/<hash>.compute.hlsl" (below shaders/replace), and optionally
  FAULTS = [(what, text in the new file, text in its place)]: every one must be found
  QUIET = (scenes in which nothing may be written,)
  ALLOW = {name: steps} (default 0) and SHARE = 1e-4: outputs that may differ by so many steps in so few values
  EDITS(text) -> text: the same change made to both texts (a stand-in for ray queries, for example)
Each scene runs twice: with the device's f32tof16, and with one that cuts off, as a Radeon's does.
--save only writes the scenes, for tools/compare_tight_shaders.cpp. It needs no compiler and no device, but for a scene
file that runs the program to make its inputs.
Without a hash it lists the programs that have scenes.
Ends with 1 if a value is out of bounds, a fault is not found, no scene fits, or today's program wrote nothing that is compared.
Warns of what a scene binds for writing and does not compare."""
import argparse, importlib.util, os, re, shutil, sys
from pathlib import Path
HERE = Path(__file__).resolve().parent; sys.path.insert(0, str(HERE))
import hx, dyn
import numpy as np
ROOT = Path(os.environ["HX_SHADERS"])
CUT = """uint hx_cut1(float x) { uint b = asuint(x), s = (b >> 16) & 0x8000u, a = b & 0x7fffffffu; if (a > 0x7f800000u) return s | 0x7e00u; if (a == 0x7f800000u) return s | 0x7c00u; if (a >= 0x477fe000u) return s | 0x7bffu;
  if (a < 0x38800000u) { uint e = a >> 23; return e < 103u ? s : s | (((a & 0x7fffffu) | 0x800000u) >> (126u - e)); } return s | ((a - 0x38000000u) >> 13); }
uint hx_cut(float x) { return hx_cut1(x); } uint2 hx_cut(float2 x) { return uint2(hx_cut1(x.x), hx_cut1(x.y)); } uint3 hx_cut(float3 x) { return uint3(hx_cut(x.xy), hx_cut1(x.z)); } uint4 hx_cut(float4 x) { return uint4(hx_cut(x.xy), hx_cut(x.zw)); }
"""
def build(path, cut, edits=None, change=None):
    p = Path(path); t = p.read_text()
    if change:
        if t.count(change[0]) < 1: raise SystemExit(f"fault does not match the text: {change[0][:80]!r}")
        t = t.replace(change[0], change[1], 1)
    if edits: t = edits(t)
    if cut: t = CUT + re.sub(r"\bf32tof16\(", "hx_cut(", t)
    return hx.compile(t + "\n", include=[p.parent, ROOT, ROOT / "fast-cs"])
def unseen(job, dump):
    words = [l.split() for l in job.lines]; w = {l[2] for l in words if l[0] == "view" and l[3] in ("uav", "rwtyped")} | {l[3] for l in words if l[0] == "root" and int(l[2]) >= 3000}
    return sorted(w - set(dump) - {"null"})
def main():
    a = argparse.ArgumentParser(); a.add_argument("hash", nargs="?"); a.add_argument("--old"); a.add_argument("--new"); a.add_argument("--faults", action="store_true"); a.add_argument("--counts", action="store_true"); a.add_argument("--save"); a.add_argument("--only"); a.add_argument("--tag", default="c"); o = a.parse_args()
    there = sorted(p.stem for p in HERE.glob("scenes/????????????????.py"))
    if not o.hash: print("programs with scenes:", *(there or ["none yet, they come with the tight texts"])); return 0
    if o.hash not in there: print(f"no tools/tight/scenes/{o.hash}.py: the scenes come with the tight text"); return 1
    f = HERE / f"scenes/{o.hash}.py"; sp = importlib.util.spec_from_file_location("scene", f); m = importlib.util.module_from_spec(sp); sp.loader.exec_module(m)
    old = Path(o.old or ROOT / m.OLD); new = Path(o.new or ROOT / f"tight/{o.hash}.compute.hlsl"); edits = getattr(m, "EDITS", None); allow = getattr(m, "ALLOW", {}); share = getattr(m, "SHARE", 1e-4); bad = 0
    sc = [s for s in m.scenes() if not o.only or o.only in s[0]]
    if not sc: print("no scene fits"); return 1
    for name, job, groups, dump in sc:
        rest = unseen(job, dump)
        if rest: print(f"WARNING {name}: bound for writing and not compared: {' '.join(rest)}")
    if o.save:
        for name, job, groups, dump in sc:
            d = Path(o.save) / o.hash / name; shutil.rmtree(d, ignore_errors=True); d.mkdir(parents=True)
            lines = []
            for l in job.lines:
                if l.startswith(("img ", "buf ")):   # the last word is the file, by its whole path
                    f = job.file(l.split()[1]); shutil.copy(f, d / f.name); l = l.removesuffix(str(f)) + f.name
                lines.append(l)
            (d / "scene.job").write_text("\n".join(lines) + "\ndispatch %d %d %d\n" % tuple(groups) + "".join(f"dump {x} {x}.out\n" for x in dump) + ("quiet\n" if name in getattr(m, "QUIET", ()) else ""), newline="\n")
        print(f"{len(sc)} scenes saved"); return 0
    base = {}
    for cut in (False, True):
        so, sn = build(old, cut, edits), build(new, cut, edits)
        for name, job, groups, dump in sc:
            x = job.run(so, groups, dump, tag=o.tag + "o"); y = job.run(sn, groups, dump, tag=o.tag + "n"); base[(cut, name)] = x
            # two programs that do nothing are not "equal": today's must have changed something, or the scene says that it writes nothing
            moved = 0
            for d in dump:
                shapes, kind = job.res[d]; was = np.frombuffer(job.file(d).read_bytes(), np.uint8); now = np.concatenate([np.ascontiguousarray(q).ravel().view(np.uint8) for q in (x[d] if isinstance(x[d], list) else [x[d]])])
                moved += int((was[:len(now)] != now[:len(was)]).sum())
            if not dump or not moved:
                quiet = name in getattr(m, "QUIET", ()); bad += not quiet; print(f"{'ok ' if quiet else 'BAD'} {name:28} today's program writes nothing that is compared here")
            for d in dump:
                l = [(x[d], y[d])] if not isinstance(x[d], list) else list(zip(x[d], y[d])); v = n = s = 0
                for p, q in l: r = hx.diff(p, q); v += r[0]; n += r[1]; s = max(s, r[2])
                ok = n == 0 or (s <= allow.get(d, 0) and n <= share * v); bad += not ok
                print(f"{'ok ' if ok else 'BAD'} {name:28} {d:14} {'cut' if cut else 'near'} values {v:9} differ {n:7} most steps {s}")
    if o.counts:
        for name, job, groups, dump in sc:
            for w, p in (("old", old), ("new", new)): print(w, name, dyn.count(job, build(p, False, edits), groups, tag=o.tag + "d"))
    if o.faults:
        for what, x, y in getattr(m, "FAULTS", []):
            s = build(new, True, edits, (x, y)); hit = []
            for name, job, groups, dump in sc:
                r = job.run(s, groups, dump, tag=o.tag + "f"); b = base[(True, name)]
                for d in dump:
                    l = [(b[d], r[d])] if not isinstance(r[d], list) else list(zip(b[d], r[d]))
                    n = sum(hx.diff(p, q)[1] for p, q in l)
                    if n: hit.append(f"{name}/{d}:{n}")
                if hit: break   # one scene that finds it is enough
            bad += not hit; print(f"{'found' if hit else 'MISSED'} fault: {what}: {' '.join(hit[:4])}")
    print("all within bounds" if not bad else f"{bad} out of bounds"); return bool(bad)
if __name__ == "__main__": sys.exit(main())
