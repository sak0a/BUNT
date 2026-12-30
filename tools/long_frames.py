"""Sort the frames that are only a little long by cause, each against the median of the frames beside it.

Reads the engine log of a session or a run folder, read-only, and prints numbers and fixed words, no text
of the log. The log needs JAXE_FRAME_TRACE=<ms> (or 1) and, to tell the card from the processor,
JAXE_CARD_CLOCK=1. The figures of a frame overlap: they rule causes out, they do not add up. A perf CSV
alone answers one question: whether the long frames are those after the meter's work once a second.
"""
import argparse
import csv
import io
import re
import sys
from collections import defaultdict
from datetime import datetime
from pathlib import Path
from statistics import median

sys.path.insert(0, str(Path(__file__).resolve().parent))
from frame_tails import ANSI, LINE, LOGS, STAGES, TRIM_MS, course, decode  # noqa: E402

BEFORE, AFTER = 12, 6  # rows beside a long frame that are looked at; the engine writes 8 and 3
FEWEST = 3  # fewer usual ones among them give no median
SIDE = 0.6  # the part of the time over the usual that says whether the card or the processor was late
WORLD_DRAWS = 500  # as capture::WORLD_DRAWS: fewer show a loading screen or a menu
# Where a thread waits for another: what a late frame does to it, never what makes it late.
WAITS = {"wait", "frame_wait"}
THREADS = ("update", "render", "submit", "events", "queues")
# Shown with the usual figure where a frame has a good deal more: key, name, unit, least difference.
AMOUNTS = (("texture_bytes", "textures", 2**20, "MiB", 1), ("buffer_bytes", "buffers", 2**20, "MiB", 1),
           ("inline_copy_bytes", "title copies", 2**20, "MiB", 1), ("textures", "uploads", 1, "", 8),
           ("mip_copies", "mip copies", 1, "", 8), ("submissions", "submissions", 1, "", 8),
           ("graphics_lists", "lists", 1, "", 20), ("compute_lists", "compute lists", 1, "", 10),
           ("enhanced_barriers", "barriers", 1, "", 400), ("draws", "draws", 1, "", 500),
           ("empty", "card found empty", 1, "", 1), ("slots", "slots given back", 1, "", 64),
           ("made", "textures made", 1, "", 8),
           ("storage_bytes", "read", 2**20, "MiB", 2))
WORK = re.compile(r"[a-z_]{2,20}\*? [0-9]{1,9}(?:, [a-z_]{2,20}\*? [0-9]{1,9})*")


def read(text):
    """The rows of the trace in their order, each with the lines that belong to it."""
    rows = []
    for line in text.splitlines():
        found = LINE.match(ANSI.sub("", line))
        if not found or found[2] != "INFO":
            continue
        message = found[3].partition(": ")[2]
        whole = {k: int(v) for k, v in re.findall(r"\b(\w+)=(\d+)(?=\s|$)", message)}
        if message.startswith("frame trace ") and {"frame", "interval_us"} <= whole.keys():
            try:
                at = datetime.fromisoformat(found[1].replace("Z", "+00:00")).timestamp() * 1000
            except ValueError:
                continue
            stages = re.search(r"stages_us=\[([\d, ]+)\]", message)
            listed = [int(x) for x in stages[1].split(",")] if stages else []
            if len(listed) == len(STAGES):
                whole.update({f"stage {name}": us for name, us in zip(STAGES, listed)})
            if "gpu_busy_est_us" in whole:
                whole["busy"] = whole["gpu_busy_est_us"]
                whole["idle"] = max(0, whole["interval_us"] - whole["busy"])
            rows.append(dict(whole, at_ms=at))
        elif message.startswith("frame begin ") and rows and whole.get("frame") == rows[-1]["frame"]:
            rows[-1].update(whole)
        elif message.startswith("frame tail ") and rows and whole.get("frame") == rows[-1]["frame"]:
            work = re.search(r'work_ms="([^"]*)"', message)
            rows[-1].update(whole, tail=True)
            if "card_idle_us" in whole:
                rows[-1]["idle"] = whole["card_idle_us"]
                rows[-1]["busy"] = max(0, rows[-1]["interval_us"] - whole["card_idle_us"])
            if work and WORK.fullmatch(work[1]):
                rows[-1]["work"] = work[1]
    # With the panel open and no JAXE_CARD_CLOCK=1 nobody measures these, and the rows have 0.
    held = ("graphics_held_us", "compute_held_us")
    if not any(row.get(key) for row in rows for key in held):
        for row in rows:
            for key in (*held, "both_us"):
                row.pop(key, None)
    return rows


def beside(rows, at, least_us):
    """The median of each figure over the usual frames beside row `at`; None without enough of them."""
    own = rows[at]
    near = [r for r in rows[max(0, at - BEFORE):at] + rows[at + 1:at + 1 + AFTER]
            if r["interval_us"] < least_us and abs(r["frame"] - own["frame"]) <= BEFORE + AFTER
            and r.get("draws", WORLD_DRAWS) >= WORLD_DRAWS]
    if len(near) < FEWEST:
        return None
    keys = set.intersection(*(set(r) for r in near)) - {"frame", "mark", "at_ms", "tail", "work"}
    return {k: median(r[k] for r in near) for k in keys}


def judge(row, usual):
    """What covers half of the time the frame took longer than the usual one, most telling first."""
    more = {k: row[k] - v for k, v in usual.items() if k in row}
    half = more["interval_us"] / 2
    covers = lambda key: more.get(key, 0) >= half  # noqa: E731
    if covers("meter_us"):
        return "meter"
    stage = max((k for k in more if k.startswith("stage ") and k[6:] not in WAITS),
                key=lambda k: more[k], default=None)
    who = next((name for key, name in (("pipeline_max_us", "pipeline"), ("residency_us", "residency"))
                if covers(key)), None)
    if not who and stage and covers(stage):
        who = stage[6:]
    if not who:
        thread = max(THREADS, key=lambda t: more.get(f"{t}_us", 0))
        who = f"{thread} works" if covers(f"{thread}_us") else None
    waited = covers("stood_us") or covers("gpu_wait_us")
    if "busy" not in more:
        return f"clock off: {who or ('waits for the card' if waited else 'open')}"
    # The two add up to the interval, so half would always name one of them.
    most = SIDE * more["interval_us"]
    if more["idle"] >= most:
        return f"processor: {who or 'waits'}"
    if more["busy"] < most:
        return f"mixed: {who or 'open'}"
    # The card had something of ours all along. That is a late card only where we waited for it: a late processor
    # looks the same while the card still has the frame before to do.
    if waited:
        return "card: graphics behind compute" if covers("graphics_held_us") else "card: busy longer"
    # A full card is also waited for in the present, and so is the screen.
    if covers("present_us") or covers("stage present"):
        return "undecided: waited at the present"
    title_waits = any(covers(f"stage {name}") for name in WAITS)
    if "stood_us" not in more or (title_waits and not who):
        return f"undecided: {f'{who} grew' if who else 'the title waited' if title_waits else 'open'}"
    return f"processor, hidden by a frame ahead: {who or 'waits'}"


def long_frames(rows, least_us, laps=None):
    listed = []
    for at, row in enumerate(rows):
        if row["interval_us"] < least_us or row.get("draws", WORLD_DRAWS) < WORLD_DRAWS:
            continue
        lap = next(((n, start) for n, start, end in laps or ()
                    if start + TRIM_MS <= row["at_ms"] <= end), None)
        if laps is not None and lap is None:
            continue
        usual = beside(rows, at, least_us)
        listed.append(dict(row=row, usual=usual, lap=lap,
                           cause=judge(row, usual) if usual else "nothing beside it"))
    return listed


def words(row, usual):
    """The times that grew by 0.7 ms or more, longest first, then the amounts, each with the usual."""
    named = {f"stage {s}": s for s in STAGES} | {f"{t}_us": f"{t} works" for t in THREADS} | {
        "graphics_held_us": "graphics behind compute", "compute_held_us": "compute behind graphics",
        "graphics_idle_us": "graphics idle", "compute_idle_us": "compute idle", "behind_us": "idle behind us",
        "stood_us": "stood for the card", "gpu_wait_us": "waited for the card", "prepare_us": "preparing",
        "pipeline_max_us": "pipeline", "residency_us": "residency", "meter_us": "meter",
        "tick_ago_us": "tick ago", "present_us": "Present", "storage_us": "storage",
        "sweep_views_us": "sweep: views let go", "sweep_rest_us": "sweep: once a second",
        "sweep_pools_us": "sweep: pool views", "waiting_views_us": "begin: views that waited",
        "returned_us": "begin: slots given back", "order_us": "begin: order", "objects_us": "begin: uploads",
        "shadows_us": "begin: written copies", "lingers_us": "lingers", "making_us": "textures made"}
    grown = sorted(((row[k] - usual[k], name, usual[k]) for k, name in named.items() if k in row and k in usual),
                   reverse=True)
    out = [f"{name} {(d + u) / 1000:.1f} ({u / 1000:.1f})" for d, name, u in grown[:8] if d >= 700]
    for key, name, unit, said, least in AMOUNTS:
        if key in row and key in usual and row[key] - usual[key] >= max(least * unit, usual[key] / 2):
            a, b = row[key] / unit, usual[key] / unit
            out.append(f"{name} {a:.1f} ({b:.1f}) {said}".rstrip() if unit > 1 else f"{name} {a:.0f} ({b:.0f})")
    if "work" in row:
        out.append(f"work ms: {row['work']}")
    return "; ".join(out) or "-"


def report(listed, rows, route=None):
    first = rows[0]["at_ms"] if rows else 0
    out = [f"{len(listed)} long frames, {len(rows)} rows, {sum('tail' in r for r in rows)} with a second line",
           "Times in ms, in brackets the median of the usual frames beside it. idle: the card had nothing of ours.",
           f"{'at s':>7} {'lap':>3} {'at m':>6} {'ms':>6} {'usual':>6} {'busy':>12} {'idle':>12}  cause | what it had more of"]
    pair = lambda f, key: (f"{f['row'][key] / 1000:.1f} ({f['usual'][key] / 1000:.1f})"  # noqa: E731
                           if f["usual"] and key in f["row"] and key in f["usual"] else "-")
    for f in listed:
        row, usual = f["row"], f["usual"]
        lap, place = "-", "-"
        if f["lap"]:
            lap = f["lap"][0]
            if route and route["timed"]:
                span = next(end - start for n, start, end in route["laps"] if n == lap)
                place = f"{(row['at_ms'] - f['lap'][1]) / span * route['length_m']:.0f}"
        out.append(f"{(row['at_ms'] - first) / 1000:7.1f} {lap:>3} {place:>6} {row['interval_us'] / 1000:6.1f} "
                   f"{usual['interval_us'] / 1000 if usual else 0:6.1f} {pair(f, 'busy'):>12} {pair(f, 'idle'):>12}  "
                   f"{f['cause']} | {words(row, usual) if usual else '-'}")
    groups = defaultdict(list)
    for f in listed:
        groups[f["cause"]].append(f)
    over = lambda f: (f["row"]["interval_us"] - f["usual"]["interval_us"]) / 1000 if f["usual"] else 0  # noqa: E731
    out.append(f"{'cause':<52} {'count':>5} {'ms over':>8} {'longest':>8}  with twice the usual bytes of textures")
    for cause, some in sorted(groups.items(), key=lambda g: -sum(map(over, g[1]))):
        known = [f for f in some if f["usual"] and "texture_bytes" in f["row"] and "texture_bytes" in f["usual"]]
        heavy = sum(f["row"]["texture_bytes"] >= max(2**20, 2 * f["usual"]["texture_bytes"]) for f in known)
        out.append(f"{cause:<52} {len(some):5} {sum(map(over, some)):8.1f} "
                   f"{max(f['row']['interval_us'] for f in some) / 1000:8.1f}  "
                   f"{f'{heavy} of {len(known)}' if known else '-'}")
    if any(f["cause"].startswith("undecided") for f in listed):
        out.append("undecided: the card was not idle, and the row does not say whether we waited for it"
                   + ("" if any("stood_us" in f["row"] for f in listed) else
                      " (it has one line: JAXE_FRAME_TRACE=22 writes more)") + ".")
    if listed and not any("busy" in f["row"] for f in listed):
        out.append("The card's clock did not run (JAXE_CARD_CLOCK=1), so nothing says whether the card was late.")
    return "\n".join(out)


def seconds(text, least_us, laps=None):
    """Whether the long frames of a perf CSV are the first after the meter's work once a second.

    A row is written in the present that ends its last interval, so the time that takes is in the
    first interval of the next row."""
    rows = csv.DictReader(io.StringIO(text), strict=True)
    if not {"unix_ms", "present_us"} <= set(rows.fieldnames or ()):
        raise ValueError("need the original perf CSV with unix_ms and present_us")
    frames = longs = firsts = first_longs = 0
    extra, previous = [], None
    for row in rows:
        now, values = int(row["unix_ms"]), [int(x) for x in row["present_us"].split()]
        inside = previous is not None and (laps is None or any(
            previous >= start + TRIM_MS and now <= end for _, start, end in laps))
        previous = now
        if not inside or len(values) < 10:
            continue
        frames, longs = frames + len(values), longs + sum(us >= least_us for us in values)
        firsts, first_longs = firsts + 1, first_longs + (values[0] >= least_us)
        extra.append(values[0] - median(values[1:]))
    if not frames:
        return "perf CSV: no row to look at"
    return (f"perf CSV: {longs} of {frames} frames are long. {first_longs} of them are the first of the {firsts} "
            f"seconds, by chance {longs * firsts / frames:.1f} would be. That first frame takes "
            f"{median(extra) / 1000:+.2f} ms more than the median of its second (median of {firsts}).")


def gather(path):
    """The logs, perf CSVs and tp-log.txt of a run folder, or the one file."""
    if path.is_file():
        return ([], [path], None) if path.suffix == ".csv" else ([path], [], None)
    places = [path, path / "logs"]
    logs = {p for place in places for name in LOGS for p in place.glob(name)}
    laps = path / "tp-log.txt"
    return sorted(logs), sorted(p for place in places for p in place.glob("perf*.csv")), laps if laps.is_file() else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs="+", type=Path, help="run folders, engine logs or perf CSVs")
    parser.add_argument("--least", type=float, default=22, metavar="MS", help="shortest frame listed (22)")
    args = parser.parse_args()
    for path in args.paths:
        logs, tables, lap_log = gather(path)
        route = course(decode(lap_log.read_bytes()))[0] if lap_log else None
        laps, seen = route["laps"] if route else None, set()
        print(f"{path.name}:")
        for table in tables:
            print(seconds(decode(table.read_bytes()), args.least * 1000, laps))
        for log in logs:
            rows = read(decode(log.read_bytes()))
            key = tuple((r["frame"], r["interval_us"]) for r in rows)
            if rows and key not in seen:  # a launcher log can lie there twice
                seen.add(key)
                print(report(long_frames(rows, args.least * 1000, laps), rows, route))
        if logs and not seen:
            print("no frame trace row in the log: JAXE_FRAME_TRACE=22 writes the long frames")


if __name__ == "__main__":
    getattr(sys.stdout, "reconfigure", lambda **_: None)(errors="backslashreplace")
    main()
