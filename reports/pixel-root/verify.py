"""Check saved results or a clean rerun, including #67's control machine digests."""
import argparse
import csv
from itertools import product
from pathlib import Path
from emit import PINS, HERE


def table(path):
    with path.open(newline="") as stream:
        return list(csv.DictReader(stream))


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def verify(repo, output):
    old = table(repo / "reports/city-bindings/drivers/amd.csv")
    REF = {
        ("w64-" + row["case"] + ".dxil", row["storage"], row["chip"], row["arm"]): row
        for row in old if row["stage"] == "ps" and row["wave"] == "auto"
    }
    names = list(product(PINS, ("ssbo", "texel"), ("navi21", "navi31", "gfx1201")))
    rows = table(output / "results.csv")
    runs = {(r["case"], r["storage"], r["chip"], r["arm"]): r for r in rows}
    require(len(runs) == len(rows) == 2 * len(names), "missing or repeated results")
    savings = []
    for key in names:
        a = runs[key + ("control",)]
        b = runs[key + ("direct",)]
        before = REF[key + ("0",)]
        paired = REF[key + ("1",)]
        for field in ("Instructions", "Code size", "VGPRs", "SGPRs", "Scratch size", "LDS size", "isa_sha256"):
            require(a[field] == before[field], (key, "changed control", field))
        for field in ("VGPRs", "SGPRs", "Scratch size", "LDS size"):
            require(int(b[field]) <= int(a[field]), (key, "pressure", field))
        counts = [int(x["Instructions"]) for x in (a, paired, b)]
        savings.append(counts[0] - counts[2])
        require(savings[-1] > 0 and int(b["Code size"]) < int(a["Code size"]), key)
        if key[2] == "gfx1201":
            print(*key, "original / paired / direct", *counts)
    print("PASS", len(names), "compiler pairs, reduction range", min(savings), max(savings))
    if output != HERE:
        require(rows == table(HERE / "results.csv"), "review changed output on this compiler")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("output", nargs="?", type=Path, default=HERE)
    args = parser.parse_args()
    verify(args.checkout.resolve(), args.output.resolve())
