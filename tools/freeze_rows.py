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
         ("heap", "a heap was long to make", "ms"),
         ("mark", "perf log: mark", None))
FIELD = re.compile(r'(?<!\S)(\w+)=("[^"]*"|\[[^\]]*\]|[^\s"\[]*)(?=\s|$)')


def fields(text):
    return {k: v.strip('"') for k, v in FIELD.findall(text) if v}


# Only values the engine can report, including logs cut off during a write.
PHASES = {"start", "background", "play", "paused", "loading"}
CAUSES = {"frame_reset", "save", "file", "upscaler", "swap_chain", "title_memory", "host_memory",
          "texture", "driver_sleep", "compilation", "gpu", "present", "submission", "paging",
          "kernel_lock", "system_call", "cpu_starved", "process_held", "title_cpu", "title_worker",
          "storage", "title_idle", "unexplained"}


def measured(row, key):
    value = row.get(key, "")
    return value if re.fullmatch(r"[0-9]{1,20}(?:[.][0-9]{1,20})?", value) else None


def unsigned(value):
    if re.fullmatch(r"[0-9]{1,20}", value) and (n := int(value)) < 1 << 64:
        return n
    return None


def whole(row, key):
    return unsigned(row.get(key, "")) or 0


def frame_fields(message):
    """A missing or damaged identifier must never become frame zero."""
    header = re.match(r"(?:frame trace|freeze(?: card| stack)?) frame=([0-9]{1,20})(?=\s|$)", message)
    if not header:
        return None, {}
    row = {}
    for key, value in FIELD.findall(message):
        if key in row:
            if key in ("frame", "interval_us"):
                return None, {}
            if key == "stages_us":
                value = ""
        row[key] = value.strip('"')
    return unsigned(header[1]), row


# Only the fixed labels from freeze::work_in, never arbitrary text from a log.
WORK = re.compile(r"(save|file|store|upscaler|swap_chain|title_memory|host_memory|texture|driver_sleep)([*]?) ([0-9]{1,20})")


def measurements(named):
    """Samples and overlapping work in the freeze itself. A star means a different thread."""
    parts = []
    # The watcher logs zero ready and paging threads even without a
    # process snapshot. Only a snapshot supplies the fault fields.
    sampled = any(re.fullmatch(r"[0-9]{1,20}", named.get(k, "")) for k in ("hard_faults", "page_faults"))
    for key in ("ready_threads", "paging_threads", "hard_faults"):
        value = named.get(key, "")
        if re.fullmatch(r"[0-9]{1,20}", value) and (sampled or int(value)):
            parts.append(f"{key.removesuffix('_threads')}={value}")
    for item in named.get("work_ms", "").split(", "):
        match = WORK.fullmatch(item)
        if match:
            parts.append(f"{match[1]}{match[2]}={match[3]}")
    return " ".join(parts)


# What a `freeze card` line has, as it is printed: the submissions, then Windows' count of the card.
CARD = (("begun", "begun"), ("landed", "landed"), ("flying", "flying_before"), ("none_begun", "none_begun_ms"),
        ("dry", "dry_ms"), ("stuck", "stuck_ms"), ("window", "window_ms"), ("engine", "engine_ms"),
        ("ours", "engine_ours_ms"), ("system", "engine_system_ms"), ("card_mib", "card_change_mib"),
        ("shared_mib", "shared_change_mib"), ("demoted_mib", "demoted_mib"))
CHANGES = {"card_mib", "shared_mib"}
# Threads of the engine's own and the frame's parts have fixed names. Any other is another's.
THREAD = re.compile(r"update|render|submit|events|queues|worker|(bunt|upload)[a-z0-9 -]{1,32}")
CALL = re.compile(r"Nt[A-Za-z0-9]{2,60}")
NOTED = re.compile(r"[a-z_]{2,20}")


def carded(row):
    """The line of the card, numbers alone."""
    parts = []
    for name, key in CARD:
        value = row.get(key, "")
        if re.fullmatch(r"-?[0-9]{1,12}", value):
            parts.append(f"{name}={int(value):+d}" if name in CHANGES else f"{name}={int(value)}")
    return " ".join(parts)


def stood(row):
    """Where one thread stood: who, what it noted, the call into Windows and from when to when."""
    who, call, noted = (row.get(k, "") for k in ("thread", "call", "noted"))
    who = who if THREAD.fullmatch(who) else "other"
    noted = f"({noted})" if NOTED.fullmatch(noted) else ""
    call = call if CALL.fullmatch(call) else "-"
    return f"{who}{noted} {call} {whole(row, 'at_ms')}..{whole(row, 'to_ms') or whole(row, 'at_ms')}"


def stage_times(raw):
    """Parse the entire array of u64 durations. Dropping one moves all later labels."""
    if not (raw.startswith("[") and raw.endswith("]")):
        return {}
    items = raw[1:-1].split(",", len(STAGES))
    if len(items) != len(STAGES):
        return {}
    stages = {}
    for name, item in zip(STAGES, items):
        item = item.strip()
        if (value := unsigned(item)) is None:
            return {}
        stages[name] = value
    return stages


def read(text):
    """Trace rows and freeze lines by frame, the marks beside them and the samples of the PC."""
    log = dict(rows={}, named={}, card={}, stacks=defaultdict(list), marks=[], samples=[], gaps=[], waited=None, store=None, wrote=None, first=None)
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
            frame, row = frame_fields(message)
            number = {k: n for k, v in row.items() if (n := unsigned(v)) is not None}
            if frame is not None and "interval_us" in number:
                number["stages"] = stage_times(row.get("stages_us", ""))
                log["rows"][frame] = dict(number, end=at)
        elif message.startswith("freeze frame="):
            frame, row = frame_fields(message)
            if frame is not None and unsigned(row.get("interval_us", "")) is not None:
                log["named"][frame] = dict(row, end=at)
        elif message.startswith("freeze card frame="):
            frame, row = frame_fields(message)
            if frame is not None and (card := carded(row)):
                log["card"][frame] = card
        elif message.startswith("freeze stack frame="):
            frame, row = frame_fields(message)
            if frame is not None and unsigned(row.get("at_ms", "")) is not None:
                log["stacks"][frame].append(stood(row))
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
                took = float(measured(fields(message), length) or 0) if length else 0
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
        # Meter::frame sends the same interval to the trace and the watcher.
        conflict = bool(named) and whole(named, "interval_us") != row["interval_us"]
        if conflict:
            named = {}
        begin, end = row["end"] - row["interval_us"] / 1000, row["end"]
        before = [rows[n]["draws"] for n in (frame - 1, frame - 2) if n in rows and "draws" in rows[n]]
        if (seen := unsigned(named.get("draws_before", ""))) is not None:
            before = [seen]
        draws = max(before) if before else row.get("draws", 0)
        phase = named.get("phase") or ("play" if draws >= WORLD_DRAWS else "loading")
        if phase not in PHASES:
            phase = "unknown"
        cause = named.get("cause")
        near = Counter(word for since, until, word in log["marks"]
                       if since - NEAR_MS <= end and until + (RESET_MS if word == "reset" else NEAR_MS) >= begin)
        sample = min(log["samples"], key=lambda s: abs(s[0] - end), default=(0, {}))
        sample = sample[1] if abs(sample[0] - end) <= SAMPLE_MS else {}
        if phase == "play" and not named and sample.get("foreground") == "false":
            phase = "background"
        fits = explain(row, after) if row["stages"] or "prepare_us" in row else "not traced"
        # A freeze can arrive during the trace cooldown. Only the trace
        # carries compilation counts and bytes read. Missing is not zero.
        gpu = row.get("gpu_busy_est_us")
        if gpu is None:
            gpu = unsigned(named.get("gpu_busy_us", ""))
        free = named.get("available_mib", "")
        if not re.fullmatch(r"[0-9]{1,20}", free):
            free = measured(sample, "available_mib")
        gap = polled(log, end)
        listed.append(dict(
            at_s=(begin - log["first"]) / 1000, frame=frame, ms=row["interval_us"] / 1000, phase=phase,
            draws=row.get("draws", 0), draws_before=max(before) if before else None,
            cause=cause if cause in CAUSES else None, fits=fits, poll_ms=gap,
            stages=sorted(((us / 1000, name) for name, us in row["stages"].items() if us >= 5000), reverse=True)[:3],
            gpu_ms=gpu / 1000 if gpu is not None else None, compiled=row.get("compiled"),
            storage_mb=row["storage_bytes"] / 1e6 if "storage_bytes" in row else None,
            card=None if conflict else log["card"].get(frame), stacks=[] if conflict else log["stacks"].get(frame, []),
            near=near, free_mib=free, reads=measured(sample, "page_reads_per_s"), details=measurements(named)))
    return listed


def report(listed, log, name):
    lines = [f"{name}: {len(listed)} long frames",
             "   at_s     ms phase    draws before fits/cause          gpu_ms poll_ms made read_MB free_MiB reads/s "
             "stages (ms), thread and fault counts, work (ms, * other threads), lines beside it"]
    dash = lambda value, form: "-" if value is None else format(value, form)  # noqa: E731
    for f in listed:
        said = f"{f['fits']}/{f['cause']}" if f["cause"] else f["fits"]
        stages = " ".join(f"{n}={ms:.0f}" for ms, n in f["stages"])
        details = " ".join(filter(None, (stages, f["details"])))
        near = " ".join(f"{w}x{n}" if n > 1 else w for w, n in sorted(f["near"].items()))
        lines.append(f"{f['at_s']:7.0f} {f['ms']:6.0f} {f['phase']:<8} {f['draws']:5} "
                     f"{dash(f['draws_before'], 'd'):>6} {said:<19} {dash(f['gpu_ms'], '.0f'):>6} "
                     f"{dash(f['poll_ms'], '.0f'):>7} {dash(f['compiled'], 'd'):>4} {dash(f['storage_mb'], '.1f'):>7} {f['free_mib'] or '-':>8} {f['reads'] or '-':>7} "
                     f"{details}{' | ' + near if near else ''}".rstrip())
        if f["card"]:
            lines.append(f"          card: {f['card']}")
        lines += [f"          {s}" for s in f["stacks"]]
    if any(f["card"] for f in listed):
        lines.append("card: ms and MiB. dry: it had none of ours, stuck: some and none landed. window: between "
                     "Windows' two counts, in which its busiest engine ran for all, for ours and for the system.")
    if any(f["stacks"] for f in listed):
        lines.append("Threads: the call into Windows each stood in (- none), first..last ms of the frame it was seen there.")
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
        lines.append("heaps a thread waited for: " + " ".join(f"{k}={measured(log['waited'], k) or '-'}" for k in keys))
    if log["store"]:
        # The next session's figures less these are what this one wrote to the drive while it streamed.
        keys = ("mb", "zlib_mb", "zlib_cap_mb")
        lines.append("store of streamed data at the start: " + " ".join(f"{k}={measured(log['store'], k) or '-'}" for k in keys))
    if log["wrote"]:
        lines.append(f"written to it in this session: {measured(log['wrote'], 'since_start_mib') or '-'} MiB")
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
