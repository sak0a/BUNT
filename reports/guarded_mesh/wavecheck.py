"""Compare #51 and this worktree using the same synthetic shader inputs."""
import argparse
from collections import Counter
import json
from pathlib import Path
import struct
import subprocess as sp

import faults
import leader
import run
from run import MODES, SHAPES, SIZES, require

PARENT = "af76d6111c164ad216b4a7aef3197980fc2e1afe"
ERROR = "WaveSize only allowed on compute or node shaders"
GUEST_STORAGE = {"shared", "two_barriers", "full", "existing"}
FIRST = {"readfirst", "derived", "derived_shared"}
NEGATIVE = {"derived_full", "late", "twice", "aliased_store", "dead"}
VALIDATED = {}


ALL_SHAPES = set(SHAPES) | GUEST_STORAGE | FIRST | NEGATIVE | set("""
alias bad_shift branch_nz duplicate early main missing missing_position multi_writer
no_writer other_word p_hole repeat request_export uniform v_hole wave_shift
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


def validate(file, *, pinned=False, malformed=False):
    data = file.read_bytes()
    if data not in VALIDATED:
        r = sp.run(["dxv", file], stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
        VALIDATED[data] = (r.returncode, r.stdout)
    code, msg = VALIDATED[data]
    require(code >= 0 and (code > 0) == (pinned or malformed)
            and (ERROR in msg) == pinned
            and ("Not all elements of output SV_Position" in msg) == malformed, (file, msg))


def dump(file):
    return sp.check_output(["dxc", "-dumpbin", file], text=True)


def check_one(paths, mode, name, mask, evidence):
    old, legacy, portable, trial = [d / name for d in paths]
    shape, number = old.stem.split("-")
    n = int(number)
    require(old.read_bytes() == portable.read_bytes(), ("unset changed", mode, name))
    if shape == "compute":
        require(old.read_bytes() == legacy.read_bytes() == trial.read_bytes(), name)
        require(psv(trial) == (5, (n, n)), name)
        validate(trial)
        return "compute_unchanged"

    bad = shape == "missing_position"
    unpinned, forced = (13, (0, 0xffffffff)), (13, (32, 32))
    require(n in SIZES and psv(old) == unpinned, name)
    validate(old, malformed=bad)
    denied = shape in NEGATIVE
    previous_width = (shape in GUEST_STORAGE | FIRST | NEGATIVE
                      or (mode == "exact" and shape not in (*SHAPES, "missing", "uniform")))
    if shape == "dead":
        # A dead intrinsic can disappear in the parent depending on the passes.
        previous_width = psv(legacy) == forced
    require(psv(legacy) == (forced if previous_width else unpinned), legacy)
    validate(legacy, pinned=previous_width, malformed=bad)
    if not previous_width:
        require(old.read_bytes() == legacy.read_bytes(), legacy)
    repaired = shape in GUEST_STORAGE | FIRST or (shape == "main" and mode == "exact")
    pinned = previous_width and not repaired
    require(psv(trial) == (forced if pinned else unpinned), trial)
    validate(trial, pinned=pinned, malformed=bad)
    if shape in FIRST:
        prior, current = dump(legacy), dump(trial)
        require("call i32 @dx.op.waveReadLaneFirst.i32(" in prior, legacy)
        require("@dx.op.wave" not in current and "@dx.op.quad" not in current, trial)
        require(trial.read_bytes() != old.read_bytes(), ("reused host-first bytes", trial))
        stats = leader.verify(current, n, shape, mode, mask)
        if mask == 16716287 and n > 32:
            stats["mutations_rejected"] = len(faults.mutate(current, n, shape, mode))
        evidence[f"{mode}/{name}"] = stats
        return "broadcast" if shape != "readfirst" else "flat_leader"
    # Except the actual leader rewrites, a fix must equal the earlier
    # unforced bytes. All exclusions and other cases must equal #51.
    expected = old if repaired else legacy
    require(trial.read_bytes() == expected.read_bytes(), ("unexpected output", mode, name))
    if bad:
        return "invalid_position"
    if denied:
        return "negative_unchanged"
    if pinned:
        return "still_rejected"
    return "newly_unpinned" if repaired else "previously_valid"


def measure(out, mask):
    rows, evidence = {}, {}
    for mode in MODES:
        paths = [out / version / f"{mask}-{mode}-{flag}"
                 for version in ("reference", "candidate") for flag in ("absent", "on")]
        require(len(EXPECTED) == 110 and all(
            {p.name for p in d.glob("*.dxil")} == EXPECTED for d in paths), "incomplete comparison")
        fixed = out / "candidate" / f"{mask}-base-absent"
        for name in EXPECTED:
            shape = name.split("-")[0]
            differs = (mode == "guarded" and shape in SHAPES) or (
                mode == "exact" and shape not in {"compute", "full", "derived_full", "missing", "uniform"})
            require(((fixed / name).read_bytes() != (paths[2] / name).read_bytes()) == differs,
                    ("count mode mismatch", mode, name))
            if mode == "guarded" and shape not in SHAPES:
                baseline = out / "candidate" / f"{mask}-base-on" / name
                require(baseline.read_bytes() == (paths[3] / name).read_bytes(), name)
        results = {name: check_one(paths, mode, name, mask, evidence) for name in sorted(EXPECTED)}
        counts = Counter(results.values())
        print(mask, mode, dict(counts), flush=True)
        exact = mode == "exact"
        require(counts == Counter(previously_valid=21 if exact else 69,
                                  newly_unpinned=15 if exact else 12, flat_leader=3,
                                  still_rejected=45 if exact else 0, broadcast=6,
                                  negative_unchanged=15, invalid_position=3, compute_unchanged=2), counts)
        rows[mode] = results
    totals = Counter()
    for stats in evidence.values():
        totals.update(stats)
    require(len(evidence) == 27 and totals["groups"] == 378 and totals["lanes"] == 32256
            and totals["mutations_rejected"] == (102 if mask == 16716287 else 0), totals)
    print("Leader models", len(evidence), "files,", totals["groups"], "groups,",
          totals["lanes"], "lanes,", totals["mutations_rejected"], "faults rejected.")
    (out / f"leaders-{mask}.json").write_text(json.dumps(evidence, indent=2) + "\n")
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
    parser.add_argument("parent", type=Path, help="clean worktree of BUNT #51")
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
