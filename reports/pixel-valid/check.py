"""Verify the stored offline compiler screen against #69 or check a fresh run."""
import csv
from itertools import product
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
MODES = ("retained", "host")
SHAPES = ("masked", "plain")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def rows(path):
    with path.open(newline="") as stream:
        return list(csv.DictReader(stream))


def verify(tree, results):
    keys = list(product((f"w64-{s}-0.dxil" for s in SHAPES),
                        ("ssbo", "texel"), ("navi21", "navi31", "gfx1201")))
    def pairs(file):
        raw = rows(file)
        data = {(r["case"], r["storage"], r["chip"], r["arm"]): r for r in raw}
        require(len(raw) == len(data) == 2*len(keys), "incomplete result")
        return data

    base = pairs(tree/"reports/pixel-root/results.csv")
    arms = [pairs(results/m/"results.csv") for m in MODES]
    for key in keys:
        src = base[key + ("control",)]
        before = base[key + ("direct",)]
        counts = [int(before["Instructions"])]
        for arm in arms:
            require(arm[key + ("control",)] == src, (key, "control changed"))
            after = arm[key + ("direct",)]
            for field in ("VGPRs", "SGPRs", "Scratch size", "LDS size"):
                require(int(after[field]) <= int(before[field]), (key, field))
            for field in ("Instructions", "Code size"):
                require(int(after[field]) < int(before[field]), (key, field))
            counts.append(int(after["Instructions"]))
        print(*key, "#69 / retained / host", *counts)
    if results != HERE:
        for mode in MODES:
            require(rows(results/mode/"results.csv") == rows(HERE/mode/"results.csv"),
                    (mode, "compiler output changed"))
    print("PASS 12 pairs per variant")


if __name__ == "__main__":
    verify(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve() if len(sys.argv)>2 else HERE)
