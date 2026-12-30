"""List every long frame of a player's session and say what its log rows can and cannot explain.

Reads the engine log alone (run-*.log.err), read-only, and prints numbers and fixed words, no text of
the log. A row's figures come from threads that overlap: they rule causes out, they do not add up.
Drive laps have a tool of their own, frame_tails.py.
"""
import argparse
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from frame_tails import ANSI, LINE, STAGES, decode, signal  # noqa: E402
from datetime import datetime  # noqa: E402

WORLD_DRAWS = 500  # as capture::WORLD_DRAWS: fewer show a loading screen, a menu or a title card
RESET_MS = 3000  # what a frame reset threw away is made again in the seconds after it
NEAR_MS = 300  # a line is written a moment after what it tells
SAMPLE_MS = 6000  # the PC is sampled every five seconds
# The controller reports its longest poll gap roughly every five seconds when it exceeds 16 ms.
# Its timestamp belongs to the report. Several frames may share the same peak.
POLL_MS = 5500
# Lines that stand beside freezes: a word for each, its text and the field that gives its length.
MARKS = (("save", "game save: update written", "ms"),
         ("reset", "frame reset asked", None),
         ("reset", "the title's upscaler context made", "took_ms"),
         ("submission", "slow submission begin", None),
         ("mark", "perf log: mark", None))
FIELD = re.compile(r'\b(\w+)=("[^"]*"|\[[^\]]*\]|[^\s"\[]+)')


def fields(text):
    return {k: v.strip('"') for k, v in FIELD.findall(text)}


def whole(row, key):
    value = row.get(key, "")
    return int(value) if re.fullmatch(r"\d+", value) else 0


def read(text):
    """Trace rows and freeze lines by frame, the marks beside them and the samples of the PC."""
    log = dict(rows={}, named={}, marks=[], samples=[], gaps=[], waited=None, store=None, wrote=None, first=None)
    for line in text.splitlines():
        found = LINE.match(ANSI.sub("", line))
        if not found:
            continue
        try:
            at = datetime.fromisoformat(found[1].replace("Z", "+00:00")).timestamp() * 1000
        except ValueError:
            continue
        log["first"] = at if log["first"] is None else log["first"]
        level, message = found[2], found[3].partition(": ")[2]
        if message.startswith("frame trace "):
            row = fields(message)
            stages = [int(x) for x in re.findall(r"\d+", row.get("stages_us", ""))]
            number = {k: int(v) for k, v in row.items() if re.fullmatch(r"\d+", v)}
            if "interval_us" in number and "frame" in number:
                number["stages"] = dict(zip(STAGES, stages)) if len(stages) == len(STAGES) else {}
                log["rows"][number["frame"]] = dict(number, end=at)
        elif message.startswith("freeze frame="):
            row = fields(message)
            log["named"][whole(row, "frame")] = dict(row, end=at)
        elif message.startswith("heaps made while their taker waited"):
            log["waited"] = fields(message)
        elif message.startswith("dstorage store: read "):
            log["store"] = fields(message)
        elif message.startswith("dstorage store: written "):
            log["wrote"] = fields(message)
        elif message.startswith("hardware sample "):
            log["samples"].append((at, fields(message)))
        elif message.startswith("input starvation candidates"):
            row = fields(message)
            log["gaps"].append((at, whole(row, "gap_us") / 1000 if row.get("suspect") == "poll scheduling" else None))
        elif message.startswith("controller: peak reading age and poll gap"):
            # stats::report writes any candidate first. This also ends a quiet
            # interval, so a later report's peak cannot fill in for it.
            log["gaps"].append((at, None))
        if level in ("WARN", "ERROR"):
            log["marks"].append((at, at, "warning"))
        for word, words, length in MARKS:
            if words in message:
                took = float(fields(message).get(length, 0) or 0) if length else 0
                log["marks"].append((at - took, at, word))
    return log


def explain(row, after):
    """The one thing of the row that covers half of it, or what none of them leaves."""
    us = row["interval_us"]
    name, _ = signal(row)
    if name != "unexplained":
        return name
    if row.get("gpu_busy_est_us", 0) * 10 >= us * 9:
        return "gpu"
    # Until 2120bc17 a present's own work counted for the row after its frame.
    if after and after["stages"].get("present", 0) >= max(us // 2, after["interval_us"]):
        return "present"
    if not row["stages"]:
        return "no stages"
    stage, most = max(row["stages"].items(), key=lambda s: s[1])
    if most * 2 >= us:
        return "present" if stage == "present" else f"stage:{stage}"
    if sum(row["stages"].values()) * 4 <= us:
        return "outside"
    return "mixed"


def polled(log, end):
    """The first nearby report's poll scheduling peak, if available."""
    for at, gap in log["gaps"]:
        if end <= at <= end + POLL_MS:
            # A scheduling candidate always exceeds 16 ms. Zero means a missing or invalid field.
            return gap or None
    return None


def freezes(log, least_us):
    rows, out = log["rows"], []
    for frame, row in sorted(rows.items()):
        if row["interval_us"] >= least_us:
            out.append((frame, row, rows.get(frame + 1)))
    traced = {frame for frame, _, _ in out}
    for frame, named in log["named"].items():
        if frame not in traced and whole(named, "interval_us") >= least_us:
            row = dict(frame=frame, interval_us=whole(named, "interval_us"), draws=whole(named, "draws"),
                       stages={}, end=named["end"])
            out.append((frame, row, None))
    listed = []
    for frame, row, after in sorted(out, key=lambda f: f[1]["end"]):
        named = log["named"].get(frame, {})
        begin, end = row["end"] - row["interval_us"] / 1000, row["end"]
        before = [rows[n]["draws"] for n in (frame - 1, frame - 2) if n in rows and "draws" in rows[n]]
        if "draws_before" in named:
            before = [whole(named, "draws_before")]
        draws = max(before) if before else row.get("draws", 0)
        phase = named.get("phase") or ("play" if draws >= WORLD_DRAWS else "loading")
        near = Counter(word for since, until, word in log["marks"]
                       if since - NEAR_MS <= end and until + (RESET_MS if word == "reset" else NEAR_MS) >= begin)
        sample = min(log["samples"], key=lambda s: abs(s[0] - end), default=(0, {}))
        sample = sample[1] if abs(sample[0] - end) <= SAMPLE_MS else {}
        if phase == "play" and not named and sample.get("foreground") == "false":
            phase = "background"
        fits = explain(row, after) if row["stages"] or "prepare_us" in row else "not traced"
        gap = polled(log, end)
        listed.append(dict(
            at_s=(begin - log["first"]) / 1000, frame=frame, ms=row["interval_us"] / 1000, phase=phase,
            draws=row.get("draws", 0), draws_before=max(before) if before else None,
            cause=named.get("cause"), fits=fits, poll_ms=gap,
            stages=sorted(((us / 1000, name) for name, us in row["stages"].items() if us >= 5000), reverse=True)[:3],
            gpu_ms=row["gpu_busy_est_us"] / 1000 if "gpu_busy_est_us" in row else None,
            compiled=row.get("compiled", 0), storage_mb=row.get("storage_bytes", 0) / 1e6,
            near=near, free_mib=sample.get("available_mib"), reads=sample.get("page_reads_per_s")))
    return listed


def report(listed, log, name):
    lines = [f"{name}: {len(listed)} long frames",
             "   at_s     ms phase    draws before fits/cause          gpu_ms poll_ms made read_MB free_MiB reads/s "
             "largest stages, lines beside it"]
    dash = lambda value, form: "-" if value is None else format(value, form)  # noqa: E731
    for f in listed:
        said = f"{f['fits']}/{f['cause']}" if f["cause"] else f["fits"]
        stages = " ".join(f"{n}={ms:.0f}" for ms, n in f["stages"])
        near = " ".join(f"{w}x{n}" if n > 1 else w for w, n in sorted(f["near"].items()))
        lines.append(f"{f['at_s']:7.0f} {f['ms']:6.0f} {f['phase']:<8} {f['draws']:5} "
                     f"{dash(f['draws_before'], 'd'):>6} {said:<19} {dash(f['gpu_ms'], '.0f'):>6} "
                     f"{dash(f['poll_ms'], '.0f'):>7} {f['compiled']:4} {f['storage_mb']:7.1f} {f['free_mib'] or '-':>8} {f['reads'] or '-':>7} "
                     f"{stages}{' | ' + near if near else ''}".rstrip())
    if any(f["poll_ms"] is not None for f in listed):
        lines.append("poll_ms shows a nearby report's interval peak. The log does not say when the gap occurred.")
    groups = defaultdict(list)
    for f in listed:
        groups[f["phase"], f["cause"] or f["fits"]].append(f)
    lines.append("phase    cause               count  sum_ms longest  beside: reset save warning")
    for (phase, cause), some in sorted(groups.items(), key=lambda g: -sum(f["ms"] for f in g[1])):
        beside = [sum(word in f["near"] for f in some) for word in ("reset", "save", "warning")]
        lines.append(f"{phase:<8} {cause:<19} {len(some):5} {sum(f['ms'] for f in some):7.0f} "
                     f"{max(f['ms'] for f in some):7.0f}          " + " ".join(f"{n:5}" for n in beside))
    if log["waited"]:
        keys = ("rt", "rt_longest_ms", "rt_over_16_ms", "others", "others_longest_ms", "others_over_16_ms")
        lines.append("heaps a thread waited for: " + " ".join(f"{k}={log['waited'].get(k, '-')}" for k in keys))
    if log["store"]:
        # The next session's figures less these are what this one wrote to the drive while it streamed.
        keys = ("mb", "zlib_mb", "zlib_cap_mb")
        lines.append("store of streamed data at the start: " + " ".join(f"{k}={log['store'].get(k, '-')}" for k in keys))
    if log["wrote"]:
        lines.append(f"written to it in this session: {log['wrote'].get('since_start_mib', '-')} MiB")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", nargs="+", type=Path, help="run-*.log.err of the install's logs folder")
    parser.add_argument("--least", type=float, default=100, metavar="MS", help="shortest frame listed (100)")
    args = parser.parse_args()
    for path in args.log:
        log = read(decode(path.read_bytes()))
        print(report(freezes(log, args.least * 1000), log, path.name))


if __name__ == "__main__":
    main()
