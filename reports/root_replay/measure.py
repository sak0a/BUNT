"""Time the executables from build.py in two ABBA blocks per workload."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
from statistics import mean, median
import subprocess


def compare(out, other, width, log):
    arms = {"base": [], other: []}
    for arm in ("base", other, other, "base") * 2:
        exe = out / arm / ("time.exe" if os.name == "nt" else "time")
        raw = subprocess.check_output([exe, str(width)], text=True, timeout=60)
        value, samples = raw.split(" ", 1)
        samples = json.loads(samples)
        if len(samples) != 9 or median(samples) != float(value):
            raise ValueError("Invalid sample window")
        arms[arm].append(float(value))
        row = dict(arm=arm, comparison=other, width=width, ns_per_command=samples,
                   sha256=sha256(exe.read_bytes()).hexdigest())
        print(json.dumps(row), file=log, flush=True)
    a, b = arms.values()
    change = 100 * (median(b) / median(a) - 1)
    blocks = [mean(b[i:i+2]) - mean(a[i:i+2]) for i in [0, 2]]
    print(f"{other} {width:2}  {median(a):.3f} [{min(a):.3f}, {max(a):.3f}] -> "
          f"{median(b):.3f} [{min(b):.3f}, {max(b):.3f}]  {change:+.1f}%  "
          f"blocks {blocks[0]:+.3f}, {blocks[1]:+.3f} ns/command")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    out = parser.parse_args().out.resolve()
    with (out / "timing.jsonl").open("x") as log:
        for other, widths in [("batch", (0, 1, 4, 9, 59)), ("off", (0, 9))]:
            for width in widths:
                compare(out, other, width, log)
