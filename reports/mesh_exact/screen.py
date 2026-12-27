"""Estimate the share of marked graphics draw time carrying 15 program pairs."""
import argparse
from datetime import datetime
import importlib.util
import json
import math
from pathlib import Path
import re

from probe import pairs, require, ROOT

spec = importlib.util.spec_from_file_location(
    "drive", ROOT / ".agents/skills/jaxe-performance/scripts/compare.py")
drive = importlib.util.module_from_spec(spec)
spec.loader.exec_module(drive)

PROGRAMS = set(pairs())
PROBE = "mesh-count-screen-v1 "
STOCK = "sampled GPU ms, totals across marked lists, top zones: "
ROUTES = {
    "full": ("-690.2 170.8 3.7 -709.2 514.6 4.1 -747 1199 4 -150 1200 4 -150 -600 4 -650 -600 4",
             6, "4698.6"),
    "city": ("-717.785 670.03827 4.077288 -747 1199 4 -476.7683 1199.4526 4", 3, "1381.7"),
    "quiet": ("-150 -73.23125 4 -150 -600 4 -423.23123 -600 4", 3, "1393.4"),
}


def window(folder, segment, short, hashes):
    points, count, distance = ROUTES[segment if short else "full"]
    desc = f"route: {count} points, {distance} m a lap, 1 laps, speed=20, up 6 m"
    text = drive.read_one(folder, "tp-log.txt", hashes)
    start, end, recorded = drive.lap(text, drive.read_one(folder, "done.txt", hashes))
    lines = [re.sub(r"^\d\d:\d\d:\d\d ", "", line) for line in text.splitlines()]
    require(recorded == desc and [s for s in lines if s.startswith("route: ")] == [desc],
            "route differs from plan")
    expected = f"fly {points} speed=20 up=6 laps=1 loop -> fly: detached camera from "
    flights = [s for s in lines if s.startswith("fly ") and " -> " in s]
    require(len(flights) == 1 and flights[0].startswith(expected), "fly path or mode mismatch")
    require(text.count("viewport check pass ") == 1 and
            [s for s in lines if s.startswith("detached=")] == ["detached=true camera mismatches=0"],
            "need validated detached camera")
    lo = start + (5000 if short else {"city": 30000, "quiet": 150000}[segment])
    require(lo + 30000 <= end, "core outside lap")
    return lo, lo + 30000


def bounds(raw):
    """Stock top-ten rows. Account for rounding and censored program names."""
    names, fields = raw.rsplit(" queue=", 1)
    match = re.fullmatch(r"([01]) draw=(\S+) barrier=\S+ layer=\S+ start=\S+ title=\S+ other=\S+", fields)
    require(match, "unexpected sampled log layout")
    if match[1] == "1":
        return None
    total = float(match[2])
    require(math.isfinite(total) and total >= 0, "invalid draw time")
    rows = re.split(r"(?<=\.\d{3}), ", names)
    require(1 <= len(rows) <= 10, "unexpected top list")
    seen = set()
    prev = math.inf
    low = high = other = rest = 0.0
    for row in rows:
        hit = re.fullmatch(r"(.+) (\d+\.\d{3})", row)
        require(hit and hit[1] not in seen and float(hit[2]) <= prev, "invalid top zone")
        name, prev = hit[1], float(hit[2])
        seen.add(name)
        if name.startswith("draws: "):
            label = name[7:]
            require(re.fullmatch(r"(?:mesh|vertex) ([a-f0-9]{16})(?: \+ pixel (?:[a-f0-9]{16}|\1-quad-mask))?", label),
                    "need plain stage hashes, unset JAXE_SHADER_NAMES")
            a, b = max(0, prev - .0005), prev + .0005
            if label in PROGRAMS:
                low += a
                high += b
            else:
                other += a
                rest += b
    require(low + other <= total + 1e-8, "visible draws exceed total")
    if len(rows) == 10:
        hidden = len(PROGRAMS - {s[7:] for s in seen if s.startswith("draws: ")})
        high += hidden * (prev + .0005)
    else:
        require(high + rest >= total - 1e-8, "unexplained draws")
        low = max(low, total - rest)
    return total, min(total, low), max(low, min(total - other, high))


def decode(raw):
    require(re.fullmatch(r"\d+( \d+){7}", raw), "invalid probe fields")
    seq, hz, lost, total, matched, mesh, vertex, unknown = map(int, raw.split())
    require(total == matched + mesh + vertex + unknown, "inconsistent draw bins")
    return seq, hz, lost, total, matched, mesh, vertex, unknown


def analyze(text, lo, hi):
    enhanced = PROBE in text
    label = PROBE if enhanced else STOCK
    reports = []
    for line in text.splitlines():
        if label not in line:
            continue
        plain = re.sub(r"\x1b\[[\d;]*m", "", line).strip()
        time = datetime.fromisoformat(plain.split()[0].replace("Z", "+00:00"))
        require(time.tzinfo, "timestamp without timezone")
        now = time.timestamp()*1000
        raw = plain.split(label, 1)[1]
        data = decode(raw) if enhanced else bounds(raw)
        if data is None:
            continue
        if reports:
            last, old = reports[-1]
            require(now > last, "clock moved backwards or repeated")
            if enhanced:
                require(data[0] == old[0]+1, "missing or mixed reports")
        reports.append((now, data))
    inside = [(t, r) for t, r in reports if lo <= t < hi]
    require(len(inside) >= 4 and inside[-1][0] - inside[0][0] >= 14000, "too little coverage")
    for (a, _), (b, _) in zip(inside, inside[1:]):
        require(3500 <= b-a <= 7000, "gap in five-second cadence")
    # Discard the first partial bucket, keep whole intervals inside this core only.
    windows = [r for _, r in inside[1:]]
    out = dict(source="probe" if enhanced else "stock", intervals=len(windows),
               core_offsets_ms=[round(t-lo, 2) for t, _ in inside],
               sampled_only=True, proves_activation=False)
    if enhanced:
        require(inside[0][1][2] == 0, "lost marks at left boundary")
        hz = windows[0][1]
        require(hz > 0 and all(r[1] == hz and r[2] == 0 and r[3] > 0 for r in windows),
                "clock changed, missing GPU data or lost marks")
        total, low, mesh, vertex, unknown = map(sum, zip(*(r[3:] for r in windows)))
        require(unknown == 0, "unclassified draw time")
        out.update(draw_ticks=total, pair_ticks=low, other_mesh_ticks=mesh, vertex_ticks=vertex,
                   hz=hz, reported_mark_loss=0)
        high = low
    else:
        require(all(r[0] > 0 for r in windows), "empty draw interval")
        total, low, high = map(sum, zip(*windows))
        out.update(sampled_draw_ms_sum=total, reported_mark_loss=None)
    out.update(pair_share_pct=[100*low/total, 100*min(high, total)/total])
    return out


def read(folder, segment, short):
    hashes = {}
    lo, hi = window(folder, segment, short, hashes)
    cli = (folder/"profile.txt").is_file()
    require(not (cli and list(folder.glob("settings*.txt"))), "ambiguous settings")
    config, _ = drive.settings(drive.read_one(
        folder, "profile.txt" if cli else "settings*.txt", hashes), cli)
    require(config.get("JAXE_CARD_TIMES", "sample") == "sample" and
            "JAXE_SHADER_NAMES" not in config and "JAXE_DRIVE_STEP" not in config,
            "need realtime sample with plain stage names")
    logs = []
    for pattern in ("stderr.log", "stdout.log", "run-*.log", "run-*.log.err"):
        for path in folder.glob(pattern):
            if path.is_file():
                tmp = {}
                data = drive.read_one(folder, path.name, tmp)
                if PROBE in data or STOCK in data:
                    logs.append(data)
                    hashes.update(tmp)
    require(len(logs) == 1, "need one sampled run log")
    out = analyze(logs[0], lo, hi)
    return dict(segment=segment, short=short, hashes=hashes, engine=config["engine"],
                recorded_counts=config.get("JAXE_MESH_COUNTS"), **out)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("folder", type=Path)
    p.add_argument("segment", choices=("city", "quiet"))
    p.add_argument("--short", action="store_true", help="use #46's matching short route")
    args = p.parse_args()
    try:
        print(json.dumps(read(args.folder, args.segment, args.short), indent=2, allow_nan=False))
    except (ValueError, OSError, OverflowError) as e:
        p.error(str(e))
