"""Compare #60 and this worktree using the same synthetic shader inputs."""
import argparse
from collections import Counter
import json
from pathlib import Path
import struct
import subprocess as sp

import faults
import leader
import prefix
import run
from run import MODES, SHAPES, SIZES, require

PARENT = "ee78f251fa5d9321ff837451a46a9fa2f976cc9a"
ERROR = "WaveSize only allowed on compute or node shaders"
GUEST_STORAGE = {"shared", "two_barriers", "full", "existing"}
FIXED_PINNED = {"late", "aliased_store", "pair_unproved", "two_exchange"}
NEGATIVE = FIXED_PINNED | {"other_mask", "high_shift", "uninit_index"}
VALIDATED = {}

ALL_SHAPES = set(SHAPES) | GUEST_STORAGE | leader.LEADERS | NEGATIVE | prefix.ALL | {
    "main", "missing", "missing_position", "uniform"}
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


def instructions(asm):
    body = asm.split("define void @main() {\n", 1)[1].split("\n}", 1)[0]
    return sum(bool(line.partition(";")[0].strip()) for line in body.splitlines())


def check_one(paths, mode, name, mask, evidence, coverage):
    old, legacy, portable, trial = [d / name for d in paths[:4]]
    shape, number = old.stem.split("-")
    n = int(number)
    exact = mode == "exact"
    infer = exact and prefix.recovery_only(shape, n)
    require(old.read_bytes() == portable.read_bytes(), ("unset changed", mode, name))
    if exact:
        absent, recovery, prev_absent, prev_recovery = [d / name for d in paths[4:]]
        require(absent.read_bytes() == portable.read_bytes() == prev_absent.read_bytes(), absent)
        require((trial.read_bytes() != recovery.read_bytes()) == infer, recovery)
        require((legacy.read_bytes() != prev_recovery.read_bytes()) == (shape in prefix.RECOVERY),
                prev_recovery)
        if shape == "multi_writer" and n == 32:
            # One guest wave, one actual writer. No recovery inference needed.
            require(trial.read_bytes() == prev_recovery.read_bytes(), trial)
        if infer:
            require(trial.read_bytes() == legacy.read_bytes(), "ordinary exact inferred counts")
            require(psv(trial) == (13, (32, 32)), trial)
            validate(trial, pinned=True)
            trial, legacy = recovery, prev_recovery
    if shape == "compute":
        require(old.read_bytes() == legacy.read_bytes() == trial.read_bytes(), name)
        require(psv(trial) == (5, (n, n)), name)
        validate(trial)
        return "compute_unchanged"

    bad = shape == "missing_position"
    unpinned, forced = (13, (0, 0xffffffff)), (13, (32, 32))
    require(n in SIZES and psv(old) == unpinned, old)
    validate(old, malformed=bad)
    direct = exact and shape in prefix.ALL
    # For unresolved senders above, compare diagnostic recovery after
    # verifying that both ordinary exact binaries are identical and rejected.
    pinned = (shape in {"late", "uninit_index"} or bad) if exact else shape in FIXED_PINNED
    previous = (shape in NEGATIVE or bad or (shape == "multi_writer" and n == 32)) if exact else pinned
    require(psv(legacy) == (forced if previous else unpinned), legacy)
    validate(legacy, pinned=previous, malformed=bad)
    require(psv(trial) == (forced if pinned else unpinned), trial)
    validate(trial, pinned=pinned, malformed=bad)
    changed = shape in leader.REDUCED or (previous and not pinned)
    require((trial.read_bytes() != legacy.read_bytes()) == changed, ("changed", mode, name))

    if shape == "aliased_store" and exact:
        # The dead guest write and private publication are both absent.
        # Compare with the pre-existing single-writer guarded prologue.
        control = legacy.parent.parent / f"{mask}-guarded-on" / f"masked-{n}.dxil"
        asm = dump(trial)
        require("@lds" not in asm and "@dx.op.barrier" not in asm
                and "@dx.op.wave" not in asm and "@dx.op.quad" not in asm, name)
        if mask == 16716287:
            require(asm == dump(control), "write-only storage changed guarded outputs")
        return "dead_store"
    if shape in leader.LEADERS and not pinned:
        prior, current = dump(legacy), dump(trial)
        stats = leader.verify(current, n, shape, mode, mask)
        if mask == 16716287 and n > 32:
            stats["mutations_rejected"] = len(faults.mutate(current, n, shape, mode))
        if shape in leader.NEW:
            barriers = prior.count("call void @dx.op.barrier(")
            stats.update(before=instructions(prior), after=instructions(current),
                         width_removed=previous, barriers_removed=barriers-stats["barriers"])
            if shape in leader.REDUCED:
                require(stats["barriers_removed"] >= 1 and stats["before"] > stats["after"], stats)
            if exact:
                require(stats["dwords"] == (7168 if shape == "pair_unproved" else 0), name)
                require(stats["barriers"] == int(shape == "pair_unproved"), name)
        evidence[f"{mode}/{name}"] = stats
        if shape in leader.NEW:
            return "direct_leader" if exact else "folded_shift"
        if shape in leader.EXCHANGE:
            return "retained_exchange"
        return "flat" if shape in ("readfirst", "payload_only") else "folded"
    if direct:
        asm = dump(trial)
        require("@lds" not in asm and "@dx.op.barrier" not in asm
                and "@dx.op.wave" not in asm and "@dx.op.quad" not in asm
                and asm.count("call void @dx.op.setMeshOutputCounts(") == 1
                and asm.count("call void @dx.op.emitIndices(") == 1, trial)
        if mask == 16716287:
            coverage[name] = prefix.verify(asm, n, shape)
        if infer:
            return "recovery_only"
        return "combined" if shape in prefix.COMBINED else "bounded"
    if bad:
        return "invalid_position"
    if shape in NEGATIVE:
        return "negative_unchanged"
    require(not pinned and old.read_bytes() == trial.read_bytes(), name)
    return "unchanged"


def measure(out, mask):
    coverage = {}
    rows, evidence = {}, {}
    for mode in MODES:
        paths = [out / version / f"{mask}-{mode}-{flag}"
                 for version in ("reference", "candidate") for flag in ("absent", "on")]
        if mode == "exact":
            paths.extend(out / version / f"{mask}-exact-recovery-{flag}"
                         for version in ("candidate", "reference") for flag in ("absent", "on"))
        require(len(EXPECTED) == 191 and all(
            {p.name for p in d.glob("*.dxil")} == EXPECTED for d in paths), "incomplete comparison")
        fixed = out / "candidate" / f"{mask}-base-absent"
        for name in EXPECTED:
            shape = name.split("-")[0]
            differs = (mode == "guarded" and shape in SHAPES) or (
                mode == "exact" and shape not in {"compute", "full", "derived_full", "shifted_full",
                                                  "pair_unproved", "missing", "uniform"})
            require(((fixed / name).read_bytes() != (paths[2] / name).read_bytes()) == differs,
                    ("count mode mismatch", mode, name))
            if mode == "guarded" and shape not in SHAPES:
                baseline = out / "candidate" / f"{mask}-base-on" / name
                require(baseline.read_bytes() == (paths[3] / name).read_bytes(), name)
        results = {name: check_one(paths, mode, name, mask, evidence, coverage) for name in sorted(EXPECTED)}
        counts = Counter(results.values())
        print(mask, mode, dict(counts), flush=True)
        exact = mode == "exact"
        require(counts == Counter(unchanged=36 if exact else 87, folded=63, flat=6,
                                  bounded=43 if exact else 0, combined=6 if exact else 0,
                                  recovery_only=8 if exact else 0, retained_exchange=3,
                                  negative_unchanged=6 if exact else 21, dead_store=3 if exact else 0,
                                  direct_leader=12 if exact else 0, folded_shift=0 if exact else 6,
                                  invalid_position=3, compute_unchanged=2), counts)
        rows[mode] = results
    totals = Counter()
    for stats in evidence.values():
        totals.update(stats)
    require(len(evidence) == 240 and totals["groups"] == 3360 and totals["lanes"] == 286720
            and totals["mutations_rejected"] == (572 if mask == 16716287 else 0), totals)
    print("Leader models", len(evidence), "files,", totals["groups"], "groups,",
          totals["lanes"], "lanes,", totals["mutations_rejected"], "faults rejected.")
    if mask == 16716287:
        require(len(coverage) == 57 and sum(v["lanes"] for v in coverage.values()) == 150528,
                "incomplete prefix model")
        (out / "prefix.json").write_text(json.dumps(coverage, indent=2) + "\n")
    (out / f"leaders-{mask}.json").write_text(json.dumps(evidence, indent=2) + "\n")
    (out / f"wave-{mask}.json").write_text(json.dumps(rows, indent=2) + "\n")
    print("Regression checks passed. HOLD for shaders still rejected by dxv.")


def generate(out, mask):
    for version in ("reference", "candidate"):
        folder = out / version
        for mode in MODES + ("exact-recovery",):
            for flag in ("absent", "on"):
                run.emit(folder, mode, mask, wave32=flag == "on",
                         dest=folder / f"{mask}-{mode}-{flag}", controls=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("parent", type=Path, help="clean worktree of BUNT #60")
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
