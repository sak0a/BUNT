"""Compare #50 and this worktree using the same synthetic shader inputs."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import struct
import subprocess as sp

import run
from run import MODES, SHAPES, SIZES, require

PARENT = "53b83c7e7e6cd0e1904a77ca795af31a6a155422"
ERROR = "WaveSize only allowed on compute or node shaders"
GUEST_STORAGE = {"shared", "two_barriers", "full", "existing"}


ALL_SHAPES = set(SHAPES) | GUEST_STORAGE | set("""
alias bad_shift branch_nz duplicate early main missing missing_position multi_writer
no_writer other_word p_hole readfirst repeat request_export uniform v_hole wave_shift
wide wrong_lane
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


def check_one(paths, mode, name):
    old, legacy, portable, trial = [d / name for d in paths]
    shape, number = old.stem.split("-")
    n = int(number)
    compute = shape == "compute"
    require(old.read_bytes() == portable.read_bytes(), ("unset changed", mode, name))
    if compute:
        require(old.read_bytes() == legacy.read_bytes() == trial.read_bytes(), name)
        require(psv(trial) == (5, (n, n)), name)
        run.validate(trial)
        return "compute_unchanged"

    require(n in SIZES and psv(old) == (13, (0, 0xffffffff)), name)
    require(psv(legacy) == (13, (32, 32)), name)
    # Width remains unproven for guest LDS, first-lane reads and exact
    # storage without a proved unique writer. Missing/uniform have no
    # shared publication in the legacy exact path.
    eligible = (shape not in GUEST_STORAGE | {"readfirst"}
                and (mode != "exact" or shape in (*SHAPES, "missing", "uniform")))
    expected = old if eligible else legacy
    require(trial.read_bytes() == expected.read_bytes(), ("unexpected output", mode, name))
    if shape == "readfirst":
        asm = sp.check_output(["dxc", "-dumpbin", trial], text=True)
        require(re.search(
            r"(%\d+) = call i32 @dx\.op\.waveReadLaneFirst\.i32\(i32 118, i32 %\d+\)"
            r".*?(%\d+) = uitofp i32 \1 to float"
            r".*?call void @dx\.op\.storeVertexOutput\.f32\(i32 171, i32 0, i32 0, "
            r"i8 2, float \2,", asm, re.S), ("missing lane-to-depth path", name))
    # Compare identical files once. Every parent forced MS listing should
    # reproduce the exact upstream failure with this pinned validator.
    result = sp.run(["dxv", legacy], stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
    require(result.returncode > 0 and ERROR in result.stdout, (legacy, result.stdout))
    require(("Not all elements of output SV_Position" in result.stdout)
            == (shape == "missing_position"), (legacy, result.stdout))
    ok = run.validate(old)
    if not ok:
        negative = sp.run(["dxv", trial], stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
        require(negative.returncode > 0 and (ERROR in negative.stdout) == (not eligible)
                and "Not all elements of output SV_Position" in negative.stdout, name)
        return "invalid_position"
    if eligible:
        return "repaired"
    return "still_rejected"


def measure(out, mask):
    rows = {}
    for mode in MODES:
        paths = [out / version / f"{mask}-{mode}-{flag}"
                 for version in ("reference", "candidate") for flag in ("absent", "on")]
        names = {p.name for p in paths[0].glob("*.dxil")}
        require(len(names) == 89 and names == EXPECTED and all(
            {p.name for p in d.glob("*.dxil")} == names for d in paths), "incomplete comparison")
        fixed = out / "candidate" / f"{mask}-base-absent"
        for name in names:
            shape = name.split("-")[0]
            differs = (mode == "guarded" and shape in SHAPES) or (
                mode == "exact" and shape not in {"compute", "full", "missing", "uniform"})
            require(((fixed / name).read_bytes() != (paths[2] / name).read_bytes()) == differs,
                    ("count mode mismatch", mode, name))
        result = {name: check_one(paths, mode, name) for name in sorted(names)}
        counts = dict(Counter(result.values()))
        print(mask, mode, counts, flush=True)
        require(counts == dict(repaired=21 if mode == "exact" else 69,
                               still_rejected=63 if mode == "exact" else 15,
                               invalid_position=3, compute_unchanged=2), counts)
        rows[mode] = result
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
    parser.add_argument("parent", type=Path, help="clean worktree of BUNT #50")
    parser.add_argument("out", type=Path, help="new external scratch location")
    parser.add_argument("--mask", type=lambda s: None if s == "unset" else int(s),
                        default=16716287, help="decimal shader mask or unset")
    args = parser.parse_args()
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
