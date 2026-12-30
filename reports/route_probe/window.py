"""Find diagnostic present intervals on the same stretch of a full or shortened drive."""
import argparse
from collections import Counter
import csv
import hashlib
import importlib.util
import io
import json
import math
from pathlib import Path
import re

import route

HERE = Path(__file__).resolve().parent
SCRIPT = HERE.parents[1] / ".agents/skills/jaxe-performance/scripts/compare.py"
spec = importlib.util.spec_from_file_location("drive_compare", SCRIPT)
drive = importlib.util.module_from_spec(spec)
spec.loader.exec_module(drive)
require = drive.require

OPTIONAL = ("preparing_ms", "gpu_wait_ms", "copy_ms", "copyback_ms", "draws", "process_cpu_pct",
            "card_busy_pct", "graphics_waits_compute_ms", "compute_waits_graphics_ms")
TRACE = ("frame", "interval_us", "skipped", "prepare_us", "gpu_wait_us", "pipeline_max_us",
         "draws", "shader_misses", "pending", "storage_us", "residency_us", "non_ok")


def selection(folder, full):
    m = json.loads((folder / "manifest.json").read_bytes())
    plan, txt = route.build(*(m[k] for k in ("start_m", "end_m", "approach_m", "departure_m")))
    require(m == plan and (folder / "route.txt").read_bytes() == txt.encode(), "modified bundle")
    if full:
        points = route.original()[:-1]
        args = " ".join(route.coordinate(v) for point in points for v in point)
        args += " speed=20 up=6 laps=1 loop"
        count, length, offset = len(points), m["source_length_m"], m["start_m"] / route.SPEED
    else:
        args, count, length = m["fly_args"], m["point_count"], m["length_m"]
        offset = m["core_start_s"]
    desc = f"route: {count} points, {length:.1f} m a lap, 1 laps, speed=20, up 6 m"
    return m, args, desc, offset


# SHA-256 of the exact benchfly.rs hash input -> BLAKE3 from the engine's Rust crate.
# Bind to the camera and point bytes, never to a user-supplied preset name.
CAMERA = ("detached camera v2, route heading, pitch -8 deg, vertical FOV 60 deg, "
          "depth of field off, player left in place")
ROUTE_DIGESTS = {
    # Full lap, city, quiet, first-use
    "4aa9262a7517086207b286add2b1074d74fb99c398fba1187c0b630b81e5f74e":
        "078f41266a08121ba6070ddeaf4587ff88bdd658c44db7959436ff2f63ac9e18",
    "b5e670b84a033087bffe440eafe4fcdb77ffe7e77d62cee296611be8e1ffe58c":
        "43d415d43883e17f5246dc12e252a880d1111ce58db753164bbaf0ba775138b6",
    "161a32c5e0c15d32d924a06bd19d4ae3b2f6cf139742d24040e6ddbf50a5548f":
        "e2327046161914e6bb4784ea47dbf0b9b7db5e252a04b1967cb301e9bbb8a69a",
    "495b07d9285e50573deec39534723b1fdfcd55968d989fbde1754356c99bfba9":
        "11ec65e6d7ae44477f5880e49c2bda07dd894554d7233da387f16664c5976dc4",
}


def expected_digest(args):
    suffix = " speed=20 up=6 laps=1 loop"
    require(route.COMMIT == "cc4f2b30fe2cff7ab272d50219f9ddfd993d96a8" and args.endswith(suffix),
            "review camera and route pins for this version")
    payload = f"camera-v2|{args.removesuffix(suffix)}|6".encode("ascii")
    pinned = ROUTE_DIGESTS.get(hashlib.sha256(payload).hexdigest())
    if pinned:
        return pinned
    try:
        from blake3 import blake3
    except ImportError as err:
        raise ValueError("custom short route needs Python blake3 to verify route_blake3") from err
    return blake3(payload).hexdigest()


def read_lap(folder, hashes, args, desc):
    text = drive.read_one(folder, "tp-log.txt", hashes)
    start, end, recorded = drive.lap(text, drive.read_one(folder, "done.txt", hashes))
    lines = [re.sub(r"^\d\d:\d\d:\d\d ", "", line) for line in text.splitlines()]
    require(recorded == desc and [s for s in lines if s.startswith("route: ")] == [desc],
            "route differs from plan")
    digest = drive.route_identity(text, detached=True)
    require(digest is not None, "missing viewport evidence, use compare.py --inspect for legacy logs")
    require(CAMERA in lines, "unsupported detached camera settings")
    require(digest == expected_digest(args), "route_blake3 differs from planned camera path")
    origin = " ".join(args.split()[:3])
    length = desc.split(", ")[1].split()[0]
    expected = f"fly {args} -> fly: detached camera from {origin}, {length} m in all"
    flights = [s for s in lines if s.startswith("fly ") and " -> " in s]
    require(flights == [expected], "fly path or mode mismatch")
    return start, end, digest, drive.drive_setup(text)


def optional(value):
    if not value or value.lower() == "nan":
        return None
    n = float(value)
    require(math.isfinite(n) and n >= 0, "invalid telemetry")
    return n


def intervals(text, start, end):
    rows = csv.DictReader(io.StringIO(text), strict=True)
    names = rows.fieldnames or []
    require(len(names) == len(set(names)) and drive.COLUMNS <= set(names), "need raw perf CSV")
    previous = before = None
    cumulative = measured = 0
    all_values, events = [], []
    focus = "window_foreground" in names
    for line, row in enumerate(rows, 2):
        require(None not in row and None not in row.values(), "incomplete perf row")
        now, misses = int(row["unix_ms"]), int(row["shader_cache_misses"])
        require(now > 0 and misses >= 0, "invalid clock or counter")
        # The rule of compare.py. An older capture has no such column and is reported as not recorded.
        require(not focus or not start <= now <= end or row["window_foreground"] == "1",
                "game window focus lost or unverified")
        values = [int(x) for x in row["present_us"].split()]
        require(all(0 < us < 2**32 for us in values), "invalid interval")
        if previous is None:
            require(now <= start, "CSV starts late")
        else:
            require(now > previous and misses >= before, "clock or shader counter reset")
            if now > start and previous < end:
                delta = sum(values) - 1000*(now-previous)
                require(values and abs(delta) <= 125000 and
                        abs(max(values)/1000 - float(row["present_max_ms"])) < .006,
                        "missing or inconsistent intervals")
                # Integer microseconds truncate up to one us per present.
                # A series of small missing spans can evade the single-row test.
                cumulative += delta
                measured += len(values)
                require(-125000-measured <= cumulative <= 125000, "clock drift or missing intervals")
                details = {k: optional(row.get(k)) for k in OPTIONAL}
                details.update(shader_misses=misses-before, pipelines_making=int(row["pipelines_making"]),
                               vram_used_mb=int(row["vram_used_mb"]), vram_budget_mb=int(row["vram_budget_mb"]),
                               dropped=optional(row["dropped"]))
                require(details["dropped"] is not None and
                        all(x is None or x >= 0 for x in details.values()), "invalid counters")
                if not details["vram_budget_mb"]:
                    details["vram_used_mb"] = details["vram_budget_mb"] = None
                # Anchor the ordered intervals at row end. Also keep the estimate
                # from row start, so an edge classification must agree at both.
                cursor = (now-start)*1000 - sum(values)
                for j, us in enumerate(values):
                    events.append((len(all_values)+j, cursor, delta, line, j, details))
                    cursor += us
        all_values.extend(values)
        previous, before = now, misses
    require(previous is not None and previous >= end, "CSV ends early")
    return all_values, events, "verified" if focus else "not recorded"


def signatures(values):
    return [tuple(values[i-2:i+3]) for i in range(2, len(values)-2)]


def correlate(path, hashes, values, top):
    """Match five consecutive intervals in both streams. No clock or frame-ID guessing."""
    raw = path.read_bytes()
    hashes["trace"] = hashlib.sha256(raw).hexdigest()
    rows = []
    encoding = "utf-16" if raw.startswith((b"\xff\xfe", b"\xfe\xff")) else "utf-8-sig"
    for line in raw.decode(encoding).splitlines():
        line = re.sub(r"\x1b\[[\d;]*m", "", line)
        if "frame trace" not in line or "interval_us=" not in line:
            continue
        tokens = re.findall(r"\b(\w+)=(\d+)(?=\s|$)", line)
        fields = {k: int(v) for k, v in tokens if k in TRACE}
        require(len(fields) == len(TRACE) == sum(k in TRACE for k, _ in tokens),
                "incomplete frame trace")
        rows.append(fields)
    require(rows, "no plain-text frame trace records")
    seq = signatures([r["interval_us"] for r in rows])
    counts, matches = Counter(signatures(values)), Counter(seq)
    for event in top:
        key = tuple(event["context_us"])
        state = "unmatched"
        if len(key) == 5 and counts[key] == matches[key] == 1:
            i = seq.index(key)
            block = rows[i:i+5]
            if all(not r["skipped"] and r["frame"] == block[0]["frame"]+j for j, r in enumerate(block)):
                event["trace_candidate"] = block[2]
                state = "unique_five_interval_candidate"
            else:
                state = "trace_gap"
        elif len(key) == 5 and matches[key]:
            state = "ambiguous"
        event["trace_status"] = state


def diagnose(bundle, folder, full=False, zone=None, trace=None):
    m, args, desc, offset = selection(bundle, full)
    if zone is None:
        zone = next((name for name, (a, b, _, _) in route.PRESETS.items()
                     if (a, b) == (m["start_m"], m["end_m"])), "custom")
    require(re.fullmatch(r"[a-zA-Z0-9_-]{1,48}", zone), "invalid zone label")
    hashes = {"bundle_route": m["route_sha256"], "expected_fly_args": hashlib.sha256(args.encode()).hexdigest()}
    start, end, digest, setup = read_lap(folder, hashes, args, desc)
    files = [p for d in (folder, folder / "logs") for p in d.glob("perf*.csv")]
    require(len(files) == 1, "need one perf CSV")
    data = drive.read_one(files[0].parent, "perf*.csv", hashes)
    values, events, focus = intervals(data, start, end)
    lo = round(offset*1e6)
    hi = lo + round((m["end_m"] - m["start_m"]) * 1e6/route.SPEED)
    require(0 <= lo < hi <= (end-start)*1000, "core outside lap")
    keep, edges = [], []
    for entry in events:
        i, t, skew, *_ = entry
        left, right = min(t, t+skew)-2000, max(t, t+skew)+values[i]+2000
        if left >= lo and right < hi:
            keep.append(entry)
        elif left < hi and right >= lo:
            edges.append(values[i])
    require(keep, "no whole intervals inside this core")
    # Keep denominators visible. Never join across an excluded interval.
    windows = over = span = rolling = 0
    prev = -2
    for i, *_ in keep:
        if i != prev+1:
            span = rolling = 0
        span += 1
        rolling += values[i]
        if span > 60:
            rolling -= values[i-60]
        if span >= 60:
            windows += 1
            over += rolling > 1000000
        prev = i
    top = []
    for i, t, skew, line, col, details in sorted(keep, key=lambda x: -values[x[0]])[:5]:
        top.append(dict(present_us=values[i], approx_lap_s=t/1e6,
                        approx_source_m=round(m["start_m"]+(t-lo)*route.SPEED/1e6, 3),
                        perf_row=line, interval_index=col, row_skew_us=skew, row_telemetry=details,
                        context_us=values[max(i-2, 0):i+3], trace_status="not_supplied"))
    if trace is not None:
        correlate(trace, hashes, values, top)
    return dict(kind="diagnostic-only", zone=zone, mode="full" if full else "short",
                source_m=[m["start_m"], m["end_m"]], core_lap_s=[lo/1e6, hi/1e6],
                intervals=len(keep), over_60hz_budget=sum(values[i]*60 > 1000000 for i, *_ in keep),
                windows_of_60=windows, windows_over_one_second=over,
                excluded_boundary_intervals=len(edges),
                excluded_boundary_max_us=max(edges, default=None), top=top, route_blake3=digest,
                window_focus=focus, drive_setup=setup, sha256=hashes)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("bundle", type=Path)
    p.add_argument("run", type=Path)
    p.add_argument("--full", action="store_true", help="expect the stock full route")
    p.add_argument("--zone")
    p.add_argument("--trace", type=Path, help="optional plain-text frame trace from this run")
    a = p.parse_args()
    try:
        print(json.dumps(diagnose(a.bundle, a.run, a.full, a.zone, a.trace), indent=2, allow_nan=False))
    except (OSError, KeyError, TypeError, csv.Error, ValueError) as err:
        p.error(str(err))
