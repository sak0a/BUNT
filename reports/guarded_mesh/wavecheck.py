"""Compare #58 and this worktree using the same synthetic shader inputs."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import struct
import subprocess as sp

import positions
import run
from run import MODES, SHAPES, SIZES, require

PARENT = "74b87626e4cd850ec44844b7b89e472264fdf710"
ERROR = "WaveSize only allowed on compute or node shaders"
GUEST_STORAGE = {"shared", "two_barriers", "full", "existing"}


VALIDATED = {}
ALL_SHAPES = positions.EXTRA | set(SHAPES) | GUEST_STORAGE | set("""
alias bad_shift branch_nz duplicate early main missing missing_position multi_writer
no_writer other_word p_hole readfirst repeat request_export uniform v_hole wave_shift
wide wrong_lane row_alias zero_triangle zero_reverse zero_far zero_culled zero_dynamic zero_earlier zero_wide
""".split())
EXPECTED = {f"{s}-{n}.dxil" for s in ALL_SHAPES for n in SIZES} | {
    "compute-32.dxil", "compute-64.dxil"}


def psv(file):
    """Check the actual PSV0 part, not just the printed entry metadata."""
    data = file.read_bytes()
    require(data[:4] == b"DXBC" and len(data) == struct.unpack_from("<I", data, 24)[0], file)
    count, = struct.unpack_from("<I", data, 28)
    offsets = struct.unpack_from(f"<{count}I", data, 32)
    parts = [n for n in offsets if data[n:n+4] == b"PSV0"]
    require(len(parts) == 1, file)
    start = parts[0] + 8
    require(struct.unpack_from("<I", data, start)[0] == 48, file)
    return data[start+28], struct.unpack_from("<II", data, start+20)


def validate(file, *, pinned=False, malformed=False):
    data = file.read_bytes()
    if data not in VALIDATED:
        r = sp.run(["dxv", file], stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
        VALIDATED[data] = (r.returncode, r.stdout)
    code, msg = VALIDATED[data]
    require(code >= 0 and (code > 0) == (pinned or malformed)
            and (ERROR in msg) == pinned
            and ("Not all elements of output SV_Position" in msg) == malformed, (file, msg))

def check_one(paths, mode, name, mask):
    old, legacy, portable, trial = files = [d / name for d in paths]
    shape, number = old.stem.split("-")
    n = int(number)
    if shape == "compute":
        require(len({p.read_bytes() for p in files}) == 1, name)
        require(psv(trial) == (5, (n, n)), name)
        validate(trial)
        return "compute_unchanged"

    pinned = (shape in GUEST_STORAGE | {"readfirst"}
              or (mode == "exact" and shape not in (*SHAPES, "missing", "uniform")))
    malformed = shape == "missing_position"
    changed = shape in positions.SINGLE and mode != "exact"
    for before, after in ((old, portable), (legacy, trial)):
        require((before.read_bytes() != after.read_bytes()) == changed,
                ("unexpected shader change", mode, before, after))
    for unforced, forced in ((old, legacy), (portable, trial)):
        require(n in SIZES and psv(unforced) == (13, (0, 0xffffffff)), unforced)
        require(psv(forced) == (13, (32, 32) if pinned else (0, 0xffffffff)), forced)
        require((forced.read_bytes() != unforced.read_bytes()) == pinned, forced)
        validate(unforced, malformed=malformed)
        validate(forced, pinned=pinned, malformed=malformed)
    if shape == "readfirst":
        asm = sp.check_output(["dxc", "-dumpbin", trial], text=True)
        require(re.search(
            r"(%\d+) = call i32 @dx\.op\.waveReadLaneFirst\.i32\(i32 118, i32 %\d+\)"
            r".*?(%\d+) = uitofp i32 \1 to float"
            r".*?call void @dx\.op\.storeVertexOutput\.f32\(i32 171, i32 0, i32 0, "
            r"i8 2, float \2,", asm, re.S), ("missing lane-to-depth path", name))
    if malformed:
        return "invalid_position"
    return "still_rejected" if pinned else "valid"


def measure(out, mask):
    rows = {}
    for mode in MODES:
        paths = [out / version / f"{mask}-{mode}-{flag}"
                 for version in ("reference", "candidate") for flag in ("absent", "on")]
        names = {p.name for p in paths[0].glob("*.dxil")}
        require(len(names) == 140 and names == EXPECTED and all(
            {p.name for p in d.glob("*.dxil")} == names for d in paths), "incomplete comparison")
        fixed = out / "candidate" / f"{mask}-base-absent"
        for name in names:
            shape = name.split("-")[0]
            differs = (mode == "guarded" and shape in SHAPES) or (
                mode == "exact" and shape not in {"compute", "full", "missing", "uniform"})
            require(((fixed / name).read_bytes() != (paths[2] / name).read_bytes()) == differs,
                    ("count mode mismatch", mode, name))
        result = {name: check_one(paths, mode, name, mask) for name in sorted(names)}
        counts = dict(Counter(result.values()))
        print(mask, mode, counts, flush=True)
        require(counts == dict(valid=21 if mode == "exact" else 120,
                               still_rejected=114 if mode == "exact" else 15,
                               invalid_position=3, compute_unchanged=2), counts)
        rows[mode] = result
        if mode == "base" and mask == 16716287:
            for n in SIZES:
                positions.alias_control(paths[2] / f"row_alias-{n}.dxil", n)
            totals = Counter()
            for shape in sorted(positions.MASKED - {"readfirst", "shared"}):
                for n in SIZES:
                    name = f"{shape}-{n}.dxil"
                    totals.update(positions.compare(paths[0] / name, paths[2] / name, shape, n))
            require(totals["groups"] == 2592 and totals["lanes"] == 193536
                    and totals["zero"] == 26290 and totals["live"] == 71293, totals)
            visible = Counter()
            for shape in ("zero_triangle", "zero_reverse"):
                for n in SIZES:
                    name = f"{shape}-{n}.dxil"
                    visible.update(positions.compare(paths[0] / name, paths[2] / name, shape, n))
            require(visible["groups"] == 192 and visible["lanes"] == 14336
                    and visible["live"] > 0 and visible["saved_writes"] > 0, visible)
            rows["visible"] = dict(visible)
            print("Visible triangles", visible, flush=True)
            print("Differential geometry", totals, flush=True)
            rows["geometry"] = dict(totals)
    (out / f"wave-{mask}.json").write_text(json.dumps(rows, indent=2) + "\n")
    print("Regression checks passed. HOLD for shaders still rejected by dxv.")


def generate(out, mask):
    for version in ("reference", "candidate"):
        folder = out / version
        for mode in MODES:
            for flag in ("absent", "on"):
                run.emit(folder, mode, mask, wave32=flag == "on",
                         dest=folder / f"{mask}-{mode}-{flag}", controls=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("parent", type=Path, help="clean worktree of BUNT #58")
    parser.add_argument("out", type=Path, help="new external scratch location")
    parser.add_argument("--mask", type=lambda s: None if s == "unset" else int(s),
                        default=16716287, help="decimal shader mask or unset")
    args = parser.parse_args()
    require(args.mask in (16716287, 0, None), "use 16716287, 0 or unset")
    base, out = args.parent.resolve(), args.out.resolve()
    require(sp.check_output(["git", "rev-parse", "HEAD"], cwd=base, text=True).strip() == PARENT,
            "wrong parent")
    require(not sp.check_output(["git", "status", "--porcelain"], cwd=base), "dirty parent")
    require(not out.is_relative_to(base) and not out.is_relative_to(run.ROOT), "use external scratch")
    out.mkdir(mode=0o700)
    run.prepare(out / "reference", source=base)
    run.prepare(out / "candidate")
    generate(out, args.mask)
    measure(out, args.mask)


if __name__ == "__main__":
    main()
