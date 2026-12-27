"""Build, run and measure the lighting-reuse kit.  python3 -B reports/lighting-reuse/run.py [part ...]

Parts (default: all): execute, audit, compile, class4. Needs dxc 1.8 or later, g++, the Vulkan headers and loader, and
Mesa's lavapipe and RADV. No GPU is used: lavapipe runs shaders on the CPU, RADV compiles them for a named chip
without one. Exit status 1 if a check fails, and a seeded defect that goes unnoticed is a failed check.
"""
import argparse
import json
import os
import random
import re
import shutil
import struct
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import audit
import class4
import isa
import reference

HERE = Path(__file__).resolve().parent
FORMS = "ORDINARY REGISTER ALL ONE SOME WAVE VALUE SCALAR".split()
LOCAL = "ORDINARY REGISTER WAVE VALUE SCALAR".split()          # those without groupshared memory
CHIPS = {"navi21": 10, "navi31": 11, "gfx1201": 12}
ICD = "/usr/share/vulkan/icd.d"
COLUMNS = {"waves": "waves", "vgprs": "VGPR", "vgpr_pressure": "VGPR need", "sgpr_pressure": "SGPR need",
           "sgpr_spills": "SGPR spill", "vgpr_spills": "VGPR spill", "scratch": "scratch B", "lds": "LDS", "code": "code B",
           "barrier": "barrier", "smem": "SMEM", "vmem": "VMEM", "lds_load": "LDS ld", "loop_smem": "loop SMEM",
           "loop_vmem": "loop VMEM", "loop_lds_load": "loop LDS ld", "loop_scratch_op": "loop scratch",
           "loop_lane_spill": "loop lane spill"}
# Mistakes in the loop that the inputs must reach, as edits of loop.hlsl.
MUTANTS = {
    "one pass fewer": ("limit = min(lights, self & 31)", "limit = max(min(lights, self & 31), 1u) - 1"),
    "at most 30 passes": ("limit = min(lights, self & 31)", "limit = min(min(lights, self & 31), 30u)"),
    "right edge forgotten": ("pixel.x >= ud[0].x || ", ""),
    "bottom edge forgotten": (" || pixel.y >= ud[0].y", ""),
    "skipped pixels shaded": ("if (self & 32) return;", ""),
    "view not clamped": ("load_at(min(w, LAST_VIEW)", "load_at(w"),
    "constant view not clamped": ("load_at(min(raw ? RAW_VIEW : w, LAST_VIEW)", "load_at(raw ? RAW_VIEW : w"),
    "raw view flag wrong": ("(w >> 31) != 0;", "(w >> 30) != 0;"),
    "offset wraps around": ("o < s ? byte : o", "o"),
    "shift word not clamped enough": ("min(w, 2097151u)", "min(w, 1023u)"),
    "leaving lane stores": ("(live[0] & 1) != 0) return;", "(live[0] & 1) != 0) break;"),
    "one shadow step fewer": ("j < shadows", "j + 1 < shadows")}


class Kit:
    def __init__(self, work, jobs):
        self.work, self.pool, self.failed, self.checks, self.rows = work, ThreadPoolExecutor(jobs), 0, 0, []
        self.built = {}
        self.vk = work / "vk"
        subprocess.run(["g++", "-std=c++17", "-O1", "-Wall", "-Wextra", "-Wno-missing-field-initializers",
                        str(HERE / "vk.cpp"), "-lvulkan", "-o", str(self.vk)], check=True)

    def check(self, name, ok, detail=""):
        self.checks += 1
        self.failed += not ok
        print(f"{'ok    ' if ok else 'FAILED'} {name}{': ' + str(detail) if detail != '' else ''}", flush=True)

    def compile(self, source, spirv=True, **defines):
        """Start one DXC run (or find it). The result of the future is the output path. DXC validates its own DXIL."""
        name = "_".join([source.stem, *(f"{k}{v}" for k, v in sorted(defines.items()))])
        out = self.work / f"{name}.{'spv' if spirv else 'dxil'}"

        def go():
            command = ["dxc", "-T", "cs_6_6", "-E", "main", "-O3", *(f"-D{k}={v}" for k, v in defines.items()),
                       str(source), "-Fo", str(out)]
            if spirv:
                command += ["-spirv", "-fspv-target-env=vulkan1.3", "-fvk-s-shift", "10", "0",
                            "-fvk-bind-resource-heap", "0", "2"]
            done = subprocess.run(command, capture_output=True, text=True)
            if done.returncode:
                raise RuntimeError(f"{source.name} {defines}: {done.stderr[-2000:]}")
            if spirv and shutil.which("spirv-val"):
                subprocess.run(["spirv-val", "--target-env", "vulkan1.3", str(out)], check=True)
            return out
        if out not in self.built:
            self.built[out] = self.pool.submit(go)
        return self.built[out]

    def loop(self, form, **defines):
        return self.compile(HERE / "loop.hlsl", FORM=FORMS.index(form), **defines)

    def run(self, shader, cases, threads=None):
        """0, or the negative signal number, of one lavapipe process."""
        env = dict(os.environ, VK_DRIVER_FILES=f"{ICD}/lvp_icd.json")
        if threads:
            env["LP_NUM_THREADS"] = str(threads)
        p = subprocess.run([str(self.vk), "run", str(shader), *map(str, cases)], cwd=self.work, text=True,
                           capture_output=True, env=env)
        if p.returncode > 0:
            raise RuntimeError(p.stderr[-2000:])
        return p.returncode

    def verdict(self, shader, case, name, wrong=0, threads=None):
        """match, differs, or fault if the shader touched the unreadable guard region."""
        folder = self.work / name
        folder.mkdir()
        code = self.run(shader, [case.write(folder, "case")], threads)
        if code:
            return "fault" if code == -11 else f"signal {-code}"
        return "match" if (folder / "case.out").read_bytes() == case.expected(wrong)[0] else "differs"

    def table(self, chip, backend, shaders, title):
        """RADV's own statistics and a census of its listing, for each (label, path)."""
        env = {k: v for k, v in os.environ.items() if not k.startswith("RADV_")}
        env |= {"VK_DRIVER_FILES": f"{ICD}/radeon_icd.json", "RADV_FORCE_FAMILY": chip,
                "MESA_SHADER_CACHE_DISABLE": "true"}
        folder = Path(tempfile.mkdtemp(dir=self.work))
        (folder / "listed").mkdir()
        paths = [str(p) for _, p in shaders]
        llvm = ["llvm"] if backend == "llvm" else []
        if llvm:        # its listing lacks the branch targets. They come from the machine code, saved by a second run
            subprocess.run([str(self.vk), "compile", str(folder), *paths], env=env | {"RADV_DEBUG": "llvm"}, check=True,
                           capture_output=True)
        p = subprocess.run([str(self.vk), "compile", str(folder / "listed"), *paths], check=True, text=True,
                           capture_output=True, env=env | {"RADV_DEBUG": ",".join(["shaders", "shaderstats", *llvm])})
        sections, rows = isa.split(p.stderr), []
        for i, (label, path) in enumerate(shaders):
            blob = (folder / f"{i}.cache").read_bytes() if llvm else None
            rows.append({"table": title, "chip": chip, "backend": backend, "shader": label,
                         **isa.measure(sections[str(path)], CHIPS[chip], blob)})
        return rows

    def tables(self, shaders, title):
        jobs = {(c, b): self.pool.submit(self.table, c, b, shaders, title) for c in CHIPS for b in ("aco", "llvm")}
        rows = [r for j in jobs.values() for r in j.result()]
        self.rows += rows
        return rows


def show(rows):
    keep = [c for c in COLUMNS if any(r[c] for r in rows)]
    print("\n| chip | backend | shader | " + " | ".join(COLUMNS[c] for c in keep) + " |")
    print("|---" * (len(keep) + 3) + "|")
    for r in rows:
        blind = r["backend"] == "llvm"      # this backend prints 0 where it has no pressure figure
        cells = ["-" if blind and c.endswith("pressure") else str(r[c]) for c in keep]
        print(f"| {r['chip']} | {r['backend']} | {r['shader']} | " + " | ".join(cells) + " |")
    print()


def execute(kit):
    """Every form against the reference, bit for bit. Then defects that must show, each beside a clean twin."""
    def key(d):
        return d["N"], d["LIVE"], d.get("STEP", 0), d.get("PAIR", 0)
    sets = [(d | dict(LANE=lane), f) for d in (dict(N=32, LIVE=16), dict(N=32, LIVE=48, LOOP=1)) for lane in (0, 1)
            for f in FORMS if lane or f != "WAVE"]
    sets += [(dict(N=16, LIVE=8, STEP=1, LOOP=loop), f) for loop in (0, 1) for f in ("ORDINARY", "ALL", "ONE", "SOME")]
    sets += [(dict(N=32, LIVE=16, PAIR=1, LOOP=loop), f) for loop in (0, 1) for f in FORMS[:5]]
    sets += [(dict(N=247, LIVE=8, LANE=1), f) for f in ("ORDINARY", "REGISTER", "ALL", "WAVE")]
    built = [(d, f, kit.loop(f, **d)) for d, f in sets]
    bad = {"offset": kit.loop("ALL", N=32, LIVE=16, LANE=0, BAD=1), "stale": kit.loop("ALL", N=8, LIVE=8, STEP=1, BAD=3),
           "barrier": kit.loop("ONE", N=32, LIVE=16, LANE=0, BAD=2)}
    made, reached = {}, {}
    for d, _ in sets:
        if key(d) not in made:
            folder = kit.work / ("inputs_" + "_".join(map(str, key(d))))
            folder.mkdir()
            made[key(d)] = folder, {}
            for name, case in reference.cases(*key(d)).items():
                expected, tally = case.expected()
                made[key(d)][1][name] = expected, case.write(folder, name)
                for what, n in tally.items():
                    reached[what] = reached.get(what, 0) + n
    kit.check("inputs reach every outcome and shadow count",
              all(reached.get(k) for k in (*reference.OUTCOMES, *(("shadow", i) for i in range(8)))),
              " ".join(f"{k if isinstance(k, str) else f'shadow{k[1]}'}={v}"
                       for k, v in sorted(reached.items(), key=str)))

    def compare(d, form, shader):
        folder, cases = made[key(d)]
        out = Path(tempfile.mkdtemp(dir=kit.work))
        shutil.copytree(folder, out, dirs_exist_ok=True)
        code = kit.run(shader, [out / f"{n}.case" for n in cases])
        return [f"signal {-code}"] if code else [n for n, (want, _) in cases.items()
                                                 if (out / f"{n}.out").read_bytes() != want]
    with ThreadPoolExecutor(3) as pool:
        ready = [(d, f, s.result()) for d, f, s in built]
        for (d, f, _), wrong in zip(ready, pool.map(lambda x: compare(*x), ready)):
            label = " ".join(f"{k}={v}" for k, v in d.items())
            count = len(made[key(d)][1])
            kit.check(f"{f} {label} equals the reference", not wrong, wrong or f"{count} inputs")

    text, folder = (HERE / "loop.hlsl").read_text(), kit.work / "mutants"
    folder.mkdir()
    changed = {}
    for i, (name, (old, new)) in enumerate(MUTANTS.items()):
        if text.count(old) != 1:
            raise RuntimeError(f"mutant {name}: its text occurs {text.count(old)} times")
        (folder / f"m{i}.hlsl").write_text(text.replace(old, new))
        changed[name] = [(loop, kit.compile(folder / f"m{i}.hlsl", FORM=2, **sets[0][0], LOOP=loop))
                         for loop in (0, 1)]
    for name, builds in changed.items():
        wrong = [compare(sets[0][0], "ALL", b.result()) for _, b in builds]
        kit.check(f"control: {name} must differ from the reference", all(wrong), " and ".join(map(", ".join, wrong)))

    def case(n=32, live=16, step=0, **fields):
        c = reference.Case("control", n, live, step)
        for k, v in fields.items():
            setattr(c, k, v)
        return c.build()
    base, moving = dict(N=32, LIVE=16, LANE=0), dict(N=8, LIVE=8, STEP=1)
    # On a lavapipe thread groupshared memory survives from one group to the next, and every group stores the same.
    # So a missing barrier shows only in the first group of a thread: every tile must be lit in every lane.
    bits = random.Random(1).getrandbits
    lit = dict(light_count=lambda: 31, pixel=lambda: bits(32) & ~0x60 | 31,
               light=lambda: [bits(32), bits(32), bits(32), 255])
    some = dict(step=1, n=8, live=8, valid_passes=9, guard=True, light_count=lambda: 9)
    none = dict(valid_passes=0, guard=True, light_count=lambda: 0)
    full = dict(guard=True)
    lanes = base | dict(LANE=1)
    plan = [("clean twin", "ALL", base, {}, "match"), ("wrong staged offset", bad["offset"], 0, {}, "differs"),
            ("mutated reference", "ALL", base, {}, "differs", dict(wrong=2)),
            ("clean twin", "ALL", moving, dict(n=8, live=8, step=1), "match"),
            ("stale staged value", bad["stale"], 0, dict(n=8, live=8, step=1), "differs"),
            *(x for n in (1, 2, 4, None) for x in (
                (f"clean twin, {n or 'default'} threads", "ONE", base, lit, "match", dict(threads=n)),
                (f"missing barrier, one storing lane, {n or 'default'} threads", bad["barrier"], 0, lit, "differs",
                 dict(threads=n)))),
            *(("guard page, constants there", f, base, full, "match") for f in FORMS if f != "WAVE"),
            ("guard page, no constants, no lights", "ORDINARY", base, none, "match"),
            *(("guard page, no constants, no lights", f, base, none, "fault")
              for f in ("REGISTER", "ALL", "ONE", "SOME", "SCALAR")),
            ("guard page, constants of 9 lights", "ORDINARY", moving, some, "match"),
            ("guard page, constants of 9 lights", "ALL", moving, some, "fault"),
            *(("address differs in lanes 3-31", f, lanes, dict(split=3),
               "match" if f in ("ORDINARY", "REGISTER") else "differs") for f in FORMS)]
    jobs = []
    for i, (name, form, defines, fields, want, *options) in enumerate(plan):
        shader = kit.loop(form, **defines).result() if isinstance(form, str) else form.result()
        jobs.append((f"control: {name} [{form if isinstance(form, str) else 'defect'}] must give {want}", want,
                     kit.pool.submit(kit.verdict, shader, case(**fields), f"control{i}", **dict(*options))))
    for name, want, job in jobs:
        kit.check(name, job.result() == want, job.result())


def audits(kit):
    """audit.py on the fixture and on shapes that it must refuse."""
    def census(source, **defines):
        return kit.pool.submit(lambda f: audit.census(audit.listing(f.result(), "dxc")),
                               kit.compile(source, spirv=False, **defines))
    shapes = HERE / "audit_cases.hlsl"
    alias, early = "a buffer write or atomic may alias the constants", "a lane can leave without reaching the barrier"
    refused = {1: alias, 2: early, 3: early, 4: "the barrier is in a loop", 5: "a groupshared write behind the barrier",
               8: "lanes may store different values or places", 9: alias,
               10: "a groupshared read is not behind the barrier", 11: early,
               17: "groupshared memory without exactly one group barrier",
               19: "a groupshared read of a dword that is not proved to be stored"}
    once = {"fixed": 1, "fixed_every_pass_dwords": 1}
    counted = {0: {}, 6: {"unproved": 1}, 7: {"moving": 1}, 12: {"fixed": 2}, 13: {"unproved": 1}, 14: once, 15: once,
               16: once, 18: {}, 20: once, 21: once | {"fixed_host_tables": 1}, 22: once | {"fixed_constant_rows": 1},
               23: {"writable_view": 1}, 24: once | {"fixed_typed": 1}}
    shown = {k for c in counted.values() for k in c}
    for n, job in {n: census(shapes, CASE=n) for n in (*refused, *counted)}.items():
        r = job.result()
        if n in refused:
            kit.check(f"audit shape {n} is refused", refused[n] in r["refused"], "; ".join(r["refused"]))
        else:
            got = {k: v for k, v in r["loop"][0].items() if v and k in shown}
            want = "open" if "fixed" in counted[n] else "empty"
            kit.check(f"audit shape {n} is {want} {counted[n]}", (r["verdict"], got) == (want, counted[n]),
                      f"{r['verdict']} {got}")
    # Distinct repeated dwords, counted by hand from loop.hlsl: 32 constants, 4 table words and 2 shifts for them, and
    # a table word and a shift for each of the two light lists. The second count is of those that every pass reads
    # before a lane can leave: the light lists' alone with LOOP=0, all of them with LOOP=1.
    loop, idle, every = HERE / "loop.hlsl", 4, 32 + 6 + 4
    for form, defines, want in (
            ("ORDINARY", dict(LANE=0), ("open", every, idle)), ("ORDINARY", dict(LANE=1), ("open", idle, idle)),
            ("ORDINARY", dict(LANE=0, LOOP=1), ("open", every, every)),
            ("ORDINARY", dict(LANE=0, N=8, STEP=1), ("open", 3 + idle, idle)),
            ("REGISTER", dict(LANE=0), ("open", idle, idle)), ("ALL", dict(LANE=0), ("open", idle, idle)),
            ("ALL", dict(LANE=0, LOOP=1), ("open", idle, idle)), ("ALL", dict(LANE=1), ("refused", idle, idle)),
            ("ONE", dict(LANE=0), ("refused", idle, idle)), ("ALL", dict(LANE=0, BAD=2), ("refused", idle, idle)),
            ("ONE", dict(LANE=0, BAD=2), ("refused", idle, idle))):
        r = census(loop, FORM=FORMS.index(form), **defines).result()
        got = r["verdict"], r["loop"][0]["fixed_distinct_dwords"], r["loop"][0]["fixed_every_pass_dwords"]
        kit.check(f"audit {form} {' '.join(f'{k}={v}' for k, v in defines.items())} is {want}", got == want,
                  "; ".join([f"{got}", *r["refused"]]))


FULL = 16         # waves per SIMD that RADV reports at most for wave32 on these chips


def pairs(rows):
    """For each kind of loop and compiler: how often is one form better than another, and could it be?

    BEST is the best form without groupshared memory: most waves, then fewest spilled VGPRs, then fewest VGPRs needed.
    """
    found = {}
    for r in rows:
        d = dict(x.split("=") for x in r["shader"].split()[1:])
        size = r["chip"], d.pop("N"), d.pop("LIVE")
        kind = r["backend"], " ".join(f"{k}={v}" for k, v in d.items())
        found.setdefault(kind, {}).setdefault(size, {})[r["shader"].split()[0]] = r
    for sizes in found.values():
        for forms in sizes.values():
            forms["BEST"] = max((forms[f] for f in LOCAL if f in forms),
                                key=lambda r: (r["waves"], -r["vgpr_spills"], -r["vgpr_pressure"] or -r["vgprs"]))
    print(f"\nOver all chips and sizes. `room` counts the pairs in which the second form has fewer than {FULL} waves.")
    heads = "backend", "loop", "form", "against", "pairs", "room", "more waves", "fewer waves", "waves", "VGPR need", \
        "fewer VGPR spills", "more VGPR spills", "fewer SGPR spills", "more SGPR spills"
    print("| " + " | ".join(heads) + " |\n" + "|---" * len(heads) + "|")
    for (backend, kind), sizes in sorted(found.items()):
        for form, base in (*((f, "ORDINARY") for f in FORMS[1:]), *((f, "BEST") for f in ("ALL", "SOME"))):
            both = [(s[base], s[form]) for s in sizes.values() if base in s and form in s]
            if both:
                def delta(field):
                    return [b[field] - a[field] for a, b in both]
                waves, need, *spills = map(delta, ("waves", "vgpr_pressure", "vgpr_spills", "sgpr_spills"))
                cells = [backend, kind, form, base, len(both), sum(a["waves"] < FULL for a, _ in both),
                         sum(x > 0 for x in waves), sum(x < 0 for x in waves), f"{min(waves):+} to {max(waves):+}",
                         "-" if backend == "llvm" else f"{min(need):+} to {max(need):+}"]
                for x in spills:
                    cells += sum(y < 0 for y in x), sum(y > 0 for y in x)
                print("| " + " | ".join(map(str, cells)) + " |")
    print()


def compiles(kit, sweep):
    """RADV's result for the forms. Nothing here is a check: the numbers are the result."""
    def fitting(names, lane):           # WAVE changes nothing where every lane has the address from the start
        return [f for f in names if lane or f != "WAVE"]
    grid = [(dict(LOOP=loop, LANE=lane), fitting([f for f in FORMS if f != "ONE"], lane))
            for loop in (0, 1) for lane in (0, 1)]
    grid += [(dict(LOOP=loop, LANE=lane, **{kind: 1}), fitting(("ORDINARY", "ALL", "WAVE", "VALUE", "SCALAR"), lane))
             for kind in ("PAIR", "TYPED") for loop in ((0, 1) if sweep else (1,)) for lane in (0, 1)]
    sizes = [(n, live) for n in sweep for live in (16, 64, 112)] if sweep else [(64, 112)]
    jobs = [(f, dict(N=n, LIVE=live) | kind) for kind, forms in grid for n, live in sizes for f in forms]
    jobs += [(f, dict(N=8, LIVE=112, LOOP=loop, STEP=1)) for loop in (0, 1) for f in ("ORDINARY", "ALL")]
    shaders = [(" ".join([f, *(f"{k}={v}" for k, v in d.items())]), kit.loop(f, **d)) for f, d in jobs]
    rows = kit.tables([(label, s.result()) for label, s in shaders], "synthetic")
    show(rows)
    pairs(rows)


def replacement(kit):
    """The public class 4 file: does each derived form still compute the same, and what does RADV make of it?"""
    text = (HERE.parents[1] / class4.FILE).read_text()
    sources = {}
    for form in class4.FORMS:
        sources[form] = kit.work / f"class4_{form}.hlsl"
        sources[form].write_text(class4.derive(text, form))
        sources[f"{form} counted"] = kit.work / f"class4_{form}_counted.hlsl"
        sources[f"{form} counted"].write_text(class4.counted(class4.derive(text, form)))
    sources["corrupt"] = kit.work / "class4_corrupt.hlsl"
    sources["corrupt"].write_text(class4.corruptible(class4.counted(class4.derive(text, "shipped"))))
    spirv = {k: kit.compile(s) for k, s in sources.items()}
    dxil = {k: kit.compile(sources[k], spirv=False) for k in class4.FORMS}

    flips = class4.corruptions(text)

    def scene(seed):
        folder = kit.work / f"scene{seed}"
        folder.mkdir()
        path, outs = class4.write_case(text, seed, folder, "s")
        record, results = path.read_text(), {}

        def outputs(tag):
            return [(folder / o.replace(".out", f".{tag}.out")).read_bytes() for o in outs]
        for form in class4.FORMS:
            one = folder / f"{form}.case"
            one.write_text(record.replace(".out", f".{form}.out"))
            code = kit.run(spirv[f"{form} counted"].result(), [one])
            results[form] = outputs(form) if code == 0 else f"signal {-code}"
        cases = []
        for n in (-1, *flips):
            cases.append(folder / f"{n}.case")
            cases[-1].write_text(record.replace(".out", f".{n}.out").replace("push 0 0 ", f"push {n + 1} {flips.get(n, 0)} "))
        if kit.run(spirv["corrupt"].result(), cases):
            raise RuntimeError("a corrupted dword crashed the run")
        seen = {n for n in flips if outputs(n) != outputs(-1)}
        # The counting target is the one whose texels are (passes, steps, 0, 1).
        for data in results["shipped"]:
            texels = list(struct.iter_unpack("<4f", data))
            if all(t[2:] == (0.0, 1.0) and t[0] == int(t[0]) for t in texels):
                counts = [int(t[0]) for t in texels], sum(int(t[1]) for t in texels)
        return seed, results, seen, outputs(-1) == results["shipped"], counts
    seen = set()
    for seed, results, hit, same, (passes, steps) in kit.pool.map(scene, class4.SCENES):
        seen |= hit
        kit.check(f"class 4 scene {seed}: all forms store the same bits",
                  same and all(r == results["shipped"] for r in results.values()),
                  f"{sum(passes)} march passes, {min(passes)} to {max(passes)} per lane, {steps} shadow line steps, "
                  f"{len(hit)} dwords matter")
    kit.check("control: class 4 outputs react to corrupted staged dwords", len(seen) >= 170, f"{len(seen)} of {len(flips)}")

    names = {f: kit.pool.submit(lambda f: audit.census(audit.listing(f.result(), "dxc")), d) for f, d in dxil.items()}
    for form, job in names.items():
        r = job.result()
        print(f"audit class 4 {form}: {r['verdict']} {'; '.join(r['refused'])} loop reads that every lane repeats: "
              f"{sum(x['fixed'] for x in r['loop'])}, {r['distinct_dwords']} distinct dwords")
    show(kit.tables([(f, spirv[f].result()) for f in class4.FORMS], "class 4"))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("parts", nargs="*", help="execute, audit, compile, class4")
    p.add_argument("--sweep", type=int, nargs="+", metavar="N", help="compile the grid for these numbers of constants")
    p.add_argument("--jobs", type=int, default=3)
    p.add_argument("--rows", type=Path, help="also write every compiler row to this JSON file")
    a = p.parse_args()
    parts = dict(execute=execute, audit=audits, compile=lambda k: compiles(k, a.sweep), class4=replacement)
    if unknown := set(a.parts) - set(parts):
        p.error(f"unknown part {', '.join(unknown)}")
    version = subprocess.run(["dxc", "--version"], capture_output=True, text=True, check=True).stdout
    print(re.sub(r"\s+", " ", version).strip())
    with tempfile.TemporaryDirectory() as folder:
        kit = Kit(Path(folder), a.jobs)
        for name in a.parts or parts:
            parts[name](kit)
        kit.pool.shutdown()
    if a.rows:
        a.rows.write_text(json.dumps(kit.rows, indent=1) + "\n")
    print(f"{kit.checks} checks, {kit.failed} failed")
    raise SystemExit(kit.failed > 0)


if __name__ == "__main__":
    main()
