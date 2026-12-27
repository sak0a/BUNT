"""What the preselected route cuts can show. Without options every number is synthetic arithmetic.

--shift METRES prints the default route started further on, as a JAXE_STREET_ROUTE file.
--run FOLDER compares the cuts lap by lap in one multi-lap drive run, read by frame_tails.py.
--ranks FILE only confirms which bin of each cut ranks higher in a table whose columns you name.
"""
import argparse
import csv
from fractions import Fraction
import json
import math
from pathlib import Path
import re
import statistics

ROOT = Path(__file__).resolve().parents[3]
BIN = 200
CUTS = (((200, 400), (3000, 3200)), ((600, 800), (3000, 3200)),
        ((4200, 4400), (4400, 4600)), ((1000, 1200), (800, 1000)))


def label(cut):
    return f"{cut[0]}-{cut[1]} m"


def nth(n, permille):
    """Nearest rank as compare.py counts it: this percentile is the n-th slowest frame."""
    return n - (permille * n + 999) // 1000 + 1


def p99(values):
    return sorted(values)[-nth(len(values), 990)]


# ---- 1. one lap per process: two causes, one dashboard ----

def drive(world, laps, bins=24, frames=600, extra=5, slow=9):
    """Frame costs by (lap, bin). Bin 21 costs more: at every pass, or only when first crossed in a process."""
    out = {}
    for lap in range(1, laps + 1):
        for b in range(bins):
            costs = [100 + (7 * i + 3 * b) % 11 for i in range(frames)]
            if b == 21 and (world == "place" or lap == 1):
                costs = [c + (40 * extra if i < slow else extra) for i, c in enumerate(costs)]
            out[lap, b] = costs
    return out


def dashboard(world, arms=4, laps=1):
    """Per arm, the median over three runs of each bin's mean and P99, as a report would show it."""
    out = []
    for arm in range(arms):
        runs = [{k: [c + arm + run for c in v] for k, v in drive(world, laps).items()} for run in range(3)]
        out.append({k: (statistics.median(Fraction(sum(r[k]), len(r[k])) for r in runs),
                        statistics.median(p99(r[k]) for r in runs)) for k in runs[0]})
    return out


# ---- 2. the mean falls while P99 rises ----

def opposite(n, gain=1):
    """(frames that set P99, largest rise of those frames, in units of the gain, that still lowers the mean)."""
    k = nth(n, 990)
    # n-k frames gain `gain`, k frames lose `rise`: the mean falls while k * rise < (n-k) * gain.
    return k, Fraction((n - k) * gain, k)


# ---- 3. which drives separate the causes ----

DESIGNS = {
    "1 lap": [(0, 1, 1)],
    "1 lap, second run started a bin further on": [(0, 1, 1), (1, 1, 1)],
    "1 lap, second run reversed": [(0, 1, 1), (0, -1, 1)],
    "2 laps": [(0, 1, 2)],
    "3 laps": [(0, 1, 3)],
    "3 laps, second run reversed": [(0, 1, 3), (0, -1, 3)],
    "2 laps, second run started a bin further on": [(0, 1, 2), (1, 1, 2)],
    "3 laps, second run started a bin further on": [(0, 1, 3), (1, 1, 3)],
    "3 laps, second run started half a lap on": [(0, 1, 3), (4, 1, 3)],
}
DRIFTS = ("none", "steady", "any")


def rows(design, drift, bins):
    """One equation per crossed bin: place (per view), first crossing in the process, and drift with time."""
    out = []
    for start, way, laps in design:
        for step in range(laps * bins):
            b = (start + way * step) % bins
            row = {("place", way, b): 1, "level": 1}
            if step < bins:
                row["first", b] = 1
            if drift == "steady":
                row["drift"] = step
            elif drift == "any":
                row["drift", step] = 1
            out.append({k: Fraction(v) for k, v in row.items() if v})
    return out


def reduce_by(row, basis):
    row = dict(row)
    for pivot, other in basis:
        if row.get(pivot):
            f = row[pivot]
            for k, v in other.items():
                row[k] = row.get(k, 0) - f * v
    return {k: v for k, v in row.items() if v}


def separable(design, drift, question, bins=8, apart=None):
    """Whether the drives determine this difference between bins `apart` from each other, or between any two."""
    basis = []
    for row in rows(design, drift, bins):
        row = reduce_by(row, basis)
        if row:
            pivot = min(row, key=str)
            basis.append((pivot, {k: v / row[pivot] for k, v in row.items()}))
    name = (lambda b: ("place", 1, b)) if question == "place" else (lambda b: ("first", b))
    return all(not reduce_by({name(0): Fraction(1), name(b): Fraction(-1)}, basis)
               for b in (range(1, bins) if apart is None else [apart]))


def table():
    out = []
    for name, design in DESIGNS.items():
        cells = []
        for drift in DRIFTS:
            got = [q for q in ("place", "first") if separable(design, drift, q)]
            cells.append(" and ".join(got) or "neither")
        out.append((name, *cells))
    return out


def chain(shift, apart, lap, fit=10):
    """How many shifts lead from one place of a cut to the other, or None if none does within a lap's worth of bins.

    Two runs that start `shift` metres apart pass places `shift` apart at the same elapsed time. Under a drift
    that both share nothing else can be compared, so a cut needs a chain of such steps. `fit` metres of
    mismatch are allowed. Each step adds noise.
    """
    for k in range(1, int(lap // BIN) + 1):
        if any(min(d % lap, -d % lap) <= fit for d in (k * shift - apart, k * shift + apart)):
            return k
    return None


def default_route():
    text = (ROOT / "crates/jaxe-hle/src/benchfly.rs").read_text(encoding="utf-8")
    body = re.search(r"const ROUTE: \[\[f32; 3\]; \d+\] = \[(.*?)\];", text, re.S)
    if not body:
        raise ValueError("no ROUTE in benchfly.rs")
    return [tuple(map(float, p.split(","))) for p in re.findall(r"\[([^\[\]]+)\]", body[1])]


def corners(points):
    """Distance of every waypoint along the closed route, and the lap's length."""
    along = [0.0]
    for a, b in zip(points, points[1:] + points[:1]):
        along.append(along[-1] + math.dist(a, b))
    return along[:-1], along[-1]


def shifted(points, metres):
    """The same closed route, started `metres` further on. A start between two waypoints becomes a waypoint."""
    along, lap = corners(points)
    metres %= lap
    i = max(i for i, a in enumerate(along) if a <= metres)
    a, b = points[i], points[(i + 1) % len(points)]
    t = (metres - along[i]) / math.dist(a, b)
    start = tuple(round(x + (y - x) * t, 3) for x, y in zip(a, b))
    rest = points[i + 1:] + points[:i + 1]
    return [start] + [p for p in rest if math.dist(p, start) >= 0.1]


def route_file(metres):
    """The shifted route with, as comments, what a second run on it can separate."""
    points = default_route()
    lap = corners(points)[1]
    lines = [f"# default route of {lap:.1f} m, started {metres:g} m further on. Set JAXE_DRIVE_UP=6 as well"]
    for a, b in CUTS:
        k = chain(metres, abs(a[0] - b[0]), lap)
        lines.append(f"# {label(a)} against {label(b)}: " + (
            f"{k} step{'s' * (k > 1)} of comparison" if k else "not separable if cost drifts with time"))
    return "\n".join(lines + [" ".join(f"{x:g}" for x in p) for p in shifted(points, metres)])


# ---- 4. a tester's own files ----

def laps_by_cut(folder, tails=None, start_m=0):
    """The cuts per lap. The lap is the unit of repetition, a bin's neighbouring frames are not independent."""
    import adapters
    run = adapters.companion("frame_tails.py", tails).read(Path(folder), 100)
    route = run["route"]
    if not route["timed"]:
        raise ValueError("a fixed step a frame gives no place from time")
    spans = {lap: (a, b) for lap, a, b in route["laps"]}
    bins = {}
    for us, at, lap, _ in run["frames"]:
        a, b = spans[lap]
        place = (start_m + (at - a) / (b - a) * route["length_m"]) % route["length_m"]
        bins.setdefault((lap, int(place // BIN) * BIN), []).append(us)
    out = []
    for cut in CUTS:
        for lap in spans:
            pair = [bins.get((lap, c[0]), []) for c in cut]
            if min(map(len, pair)) < 100:
                continue
            mean, tail = [sum(v) / len(v) for v in pair], [p99(v) for v in pair]
            out.append({"cut": [label(c) for c in cut], "lap": lap, "first_crossing_in_process": lap == min(spans),
                        "frames": [len(v) for v in pair], "p99_is_nth_slowest": [nth(len(v), 990) for v in pair],
                        "mean_ms": [round(m / 1000, 3) for m in mean], "p99_ms": [t / 1000 for t in tail],
                        "frames_at_or_over_the_higher_p99": [sum(x >= max(tail) for x in v) for v in pair]})
    return out


def ranks(path, low, high, value, group=None):
    """Only the order of the two bins of each cut, per group. No value is printed."""
    with Path(path).open(newline="", encoding="utf-8-sig") as file:
        reader = csv.DictReader(file, strict=True)
        wanted = [low, high, value] + ([group] if group else [])
        lost = [c for c in wanted if c not in (reader.fieldnames or ())]
        if lost:
            raise ValueError(f"no column {', '.join(lost)}. The file has: {', '.join(reader.fieldnames or ())}")
        found = {}
        for r in reader:
            key = (r[group] if group else "all", (float(r[low]), float(r[high])))
            if key in found:
                raise ValueError(f"repeated bin {label(key[1])} in {key[0]}, name a --group column that tells them apart")
            found[key] = float(r[value])
            if not found[key] >= 0:
                raise ValueError(f"unusable value for bin {label(key[1])}")
    out = {}
    for cut in CUTS:
        for g in dict.fromkeys(k[0] for k in found):
            a, b = (found.get((g, tuple(map(float, c)))) for c in cut)
            word = "missing" if None in (a, b) else "first higher" if a > b else "second higher" if b > a else "equal"
            out.setdefault(f"{label(cut[0])} against {label(cut[1])}", {}).setdefault(word, []).append(g)
    return out


def show():
    same = dashboard("place") == dashboard("first")
    second = drive("place", 2)[2, 21] == drive("first", 2)[2, 21]
    print(f"1 lap, any arm: place cost and first-crossing cost give identical bin medians and P99: {same}")
    print(f"2 laps: the second lap is still identical: {second}")
    print("\nframes in a bin | frames that set P99 | rise of those frames that still lowers the mean, in gains of the rest")
    for n in (300, 600, 1200):
        k, limit = opposite(n)
        print(f"{n:15} | {k:19} | below {float(limit):.1f}")
    print("\nwhat the drives determine, by how cost may drift with time since the start")
    print(f"{'':46}{'no drift':18}{'steady drift':18}any drift")
    for name, *cells in table():
        print(f"{name:46}" + "".join(f"{c:18}" for c in cells).rstrip())
    points = default_route()
    along, lap = corners(points)
    print(f"\nsteps of comparison per cut under any shared drift, by start of the second run. The lap is {lap:.1f} m")
    names = [f"{label(a)[:-2]} / {label(b)[:-2]}" for a, b in CUTS]
    print(f"{'start further on by':34}" + "".join(f"{n:24}" for n in names).rstrip())
    for name, metres in [("one bin", BIN), ("five bins", 5 * BIN), ("half a lap", lap / 2)] + [
            (f"waypoint {i + 1}", a) for i, a in enumerate(along) if i]:
        cells = [chain(metres, abs(a[0] - b[0]), lap) for a, b in CUTS]
        print(f"{f'{metres:.1f} m, {name}':34}" + "".join(f"{str(c or 'none'):24}" for c in cells).rstrip())


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("--shift", type=float, metavar="METRES")
    cli.add_argument("--run", type=Path, metavar="FOLDER")
    cli.add_argument("--tails", type=Path, help="path of frame_tails.py")
    cli.add_argument("--start-m", type=float, default=0, help="where a shifted route starts on the default route")
    cli.add_argument("--ranks", type=Path, metavar="FILE")
    for name in ("from", "to", "value", "group"):
        cli.add_argument("--" + name, dest=name + "_", metavar="COLUMN")
    args = cli.parse_args()
    try:
        if args.shift is not None:
            print(route_file(args.shift))
        elif args.run:
            print(json.dumps(laps_by_cut(args.run, args.tails, args.start_m), indent=2))
        elif args.ranks:
            if not (args.from_ and args.to_ and args.value_):
                raise ValueError("name the columns: --from and --to in metres, --value, and --group for arm or run")
            print(json.dumps(ranks(args.ranks, args.from_, args.to_, args.value_, args.group_), indent=2))
        else:
            show()
    except (OSError, ValueError) as exc:
        cli.error(str(exc))


if __name__ == "__main__":
    main()
