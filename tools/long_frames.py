"""Sort the frames that are only a little long by cause, each against the median of the frames beside it.

Reads the engine log of a session or a run folder, read-only, and prints numbers, fixed words and the names
of threads, no other text of the log. The log needs BUNT_FRAME_TRACE=<ms> (or 1) and, to tell the card from
the processor, BUNT_CARD_CLOCK=1. The figures of a frame overlap: they rule causes out, they do not add up. A perf CSV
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
           ("made", "textures made", 1, "", 8), ("tex_jobs", "texture jobs", 1, "", 2),
           ("tex_line", "texture jobs in line", 1, "", 4),
           ("storage_bytes", "read", 2**20, "MiB", 2))
# A step of the way back from a present: who, what (ran, woke or a kind of wait), how long.
STEP = re.compile(r"([\w.#+-]{1,40}) ([a-z_]{2,20}) (\d{1,6}\.\d)", re.ASCII)
PLACES = re.compile(r"0x[0-9a-f]{1,8}(?: 0x[0-9a-f]{1,8}){0,5}")
# What Windows says of a thread and where it stood, and a thread's calls for memory of one kind: how many, their
# milliseconds and MiB, and the longest.
STOOD = re.compile(r"([\w.-]{1,40}\+)?0x[0-9a-f]{1,16}", re.ASCII)
MEMORY = re.compile(r"([a-z_]{2,12}) (\d{1,9}) (\d{1,7}\.\d\d) (\d{1,9}\.\d) (\d{1,7}\.\d\d)")
UNDER = re.compile(r"([a-z_]{2,12}) (\d{1,7}\.\d) (\d{1,9}\.\d) ([\w.#+-]{1,40})", re.ASCII)
WINDOWS = ("ntdll", "kernelbase", "kernel32", "win32u")
WORK = re.compile(r"[a-z_]{2,20}\*? [0-9]{1,9}(?:, [a-z_]{2,20}\*? [0-9]{1,9})*")


# The title does not name its threads. What some of them do is known by the place where they end a wait: behind a
# recording job of the render thread's, and where the last task of a graph the update waits for is done.
KNOWN = {"0x43c431d": "recorder", "0x4e53ab1": "job_worker"}
# Behind these calls of the title's stands what a worker does: a task of a graph, or a job of another kind.
CALLS_JOB = ("0x63e78", "0x221c29c")
ENDED = re.compile(r'\bby="(thread_\d+)".* by_places="(0x[0-9a-f]+)')
RAN = re.compile(r"\b(\w+)=(-?\d+(?:\.\d{1,2})?)(?=\s|$)", re.ASCII)


def alike(name, known=None):
    """The name for all threads of its kind: job_worker_3 and _4 do the same."""
    return (known or {}).get(name) or re.sub(r"\d+$", "*", name)


def one_run(message, known):
    """What a thread on the way back had done since its last long wait; None if unreadable."""
    who = re.search(r'\bthread="([\w.#+-]{1,40})"', message, re.ASCII)
    has = {k: float(v) for k, v in RAN.findall(message)}
    if not who or not {"ms", "waited_ms", "polled_ms", "commands", "phases"} <= has.keys():
        return None
    return dict(has, who=alike(who[1], known) + (f" phase {has['phase']:.0f}" if "phase" in has else ""))


def way_back(message, known=None):
    """What was done on the way back from the present, by who and what in microseconds; None if unreadable."""
    way = re.search(r'way="([^"]*)"', message)
    steps = [STEP.fullmatch(step) for step in way[1].split(" < ")] if way and way[1] else []
    if not way or not all(steps):
        return None
    path = defaultdict(int)
    for who, what, ms in (step.groups() for step in steps):
        path[alike(who, known), what] += round(float(ms) * 1000)
    return dict(path)


def one_wait(message, known=None):
    """A long wait of one of the frame's threads; None if unreadable."""
    has = dict(re.findall(r'\b(\w+)="([^"]*)"', message)) | dict(re.findall(r"\b(kind|ms)=([\w.]+)", message))
    step = STEP.fullmatch(f"{has.get('thread')} {has.get('kind')} {has.get('ms')}")
    if not step:
        return None
    named = lambda key: has[key] if PLACES.fullmatch(has.get(key, "")) else ""  # noqa: E731
    by = STEP.fullmatch(f"{has.get('by', '')} ran {has.get('by_ran_ms', '0.0')}")
    return dict(thread=step[1], kind=step[2], ms=float(step[3]), by=alike(by[1], known) if by else None,
                ran=float(by[3]) if by and "by_ran_ms" in has else None,
                places=named("places"), by_places=named("by_places"))


def one_stand(message, known=None):
    """Where a job worker stood that got nowhere; None if unreadable."""
    has = dict(re.findall(r'\b(\w+)="([^"]*)"', message)) | dict(re.findall(r'\b(\w+)=([\w.?-]+)', message))
    word = lambda key: has[key] if re.fullmatch(r"\w{1,48}", has.get(key, ""), re.ASCII) else ""  # noqa: E731
    try:
        ms, looks = float(has["ms"]), int(has["looks"])
        beside, locked = (int(has.get(key, 0)) for key in ("memory_looks", "lock_looks"))
    except (KeyError, ValueError):
        return None
    if not re.fullmatch(r"\w{1,20}|\?", has.get("state", "")):
        return None
    places = has.get("title", "").replace(" .. ", " ").split()
    stack = has.get("stack", "").split(" < ")
    if not all(map(STOOD.fullmatch, [*places, *filter(None, stack)])):
        return None
    job = next((places[at - 1] for call in CALLS_JOB if call in places for at in [places.index(call)] if at), "")
    at = next((p for p in stack if p and not p.lower().startswith(WINDOWS)), "")
    under, lock = UNDER.fullmatch(has.get("memory", "")), has.get("lock", "").split(" ")
    return dict(ms=ms, looks=looks, state=has["state"], reason=word("reason"), inside=word("inside"), noted=word("noted"),
                worker=has.get("worker", ""), at=at, job=job, beside=beside, locked=locked,
                memory=f"{under[1]} by {alike(under[4], known)}" if under else "",
                lock=lock[0] if re.fullmatch(r"[a-z_]{2,20}", lock[0]) else "")


def one_thread(message, known=None):
    """What a thread's calls for memory came to in a frame: {(who, what): (how many, ms, MiB, longest)}; None if unreadable."""
    who, calls = (re.search(rf'\b{key}="([^"]*)"', message) for key in ("thread", "calls"))
    if not who or not calls or not re.fullmatch(r"[\w.#+-]{1,40}", who[1], re.ASCII):
        return None
    found = [MEMORY.fullmatch(call) for call in calls[1].split(", ")]
    if not all(found):
        return None
    return {(alike(who[1], known), f[1]): (int(f[2]), float(f[3]), float(f[4]), float(f[5])) for f in found}


def read(text):
    """The rows of the trace in their order, each with the lines that belong to it."""
    rows = []
    text = ANSI.sub("", text)
    known = {who: KNOWN[place] for who, place in ENDED.findall(text) if place in KNOWN}
    for line in text.splitlines():
        found = LINE.match(line)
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
        elif not rows or whole.get("frame") != rows[-1]["frame"]:
            continue
        elif message.startswith("frame begin "):
            rows[-1].update(whole)
            for thread in THREADS:
                ran, waited = (rows[-1].get(f"{thread}{part}_us") for part in ("", "_waited"))
                if ran is not None and waited is not None:
                    rows[-1][f"{thread}_rest_us"] = max(0, rows[-1]["interval_us"] - ran - waited)
        elif message.startswith("frame jobs "):
            rows[-1].update(whole)
        elif message.startswith("frame path "):
            path = way_back(message, known)
            if path is not None:
                rows[-1]["path"] = path
        elif message.startswith("frame wait "):
            wait = one_wait(message, known)
            if wait:
                rows[-1].setdefault("waits", []).append(wait)
        elif message.startswith("frame ran "):
            run = one_run(message, known)
            if run:
                rows[-1].setdefault("ran", []).append(run)
        elif message.startswith("frame stuck "):
            stand = one_stand(message, known)
            if stand:
                rows[-1].setdefault("stuck", []).append(stand)
        elif message.startswith("frame memory "):
            for key, (n, ms, mib, longest) in (one_thread(message, known) or {}).items():
                memory = rows[-1].setdefault("memory", {})
                was = memory.get(key, (0, 0, 0, 0))
                memory[key] = (was[0] + n, was[1] + ms, was[2] + mib, max(was[3], longest))
        elif message.startswith("frame tail "):
            work = re.search(r'work_ms="([^"]*)"', message)
            rows[-1].update(whole, tail=True)
            if "card_idle_us" in whole:
                rows[-1]["idle"] = whole["card_idle_us"]
                rows[-1]["busy"] = max(0, rows[-1]["interval_us"] - whole["card_idle_us"])
            if work and WORK.fullmatch(work[1]):
                rows[-1]["work"] = work[1]
    # A frame with none of them has no line. (Of the workers the one that lost most time says what it cost.)
    for lines, key, most in (("memory", "memory_us", lambda m: sum(ms for _, ms, _, _ in m.values())),
                             ("stuck", "stuck_us", lambda all_: max(lost(all_).values(), default=0))):
        if any(lines in row for row in rows):
            for row in rows:
                if "path" in row:
                    row[key] = round(1000 * most(row[lines])) if lines in row else 0
    # With the panel open and no BUNT_CARD_CLOCK=1 nobody measures these, and the rows have 0.
    held = ("graphics_held_us", "compute_held_us")
    if not any(row.get(key) for row in rows for key in held):
        for row in rows:
            for key in (*held, "both_us"):
                row.pop(key, None)
    return rows


def lost(stands):
    """The milliseconds each worker stood without running."""
    of = defaultdict(float)
    for s in stands:
        of[s["worker"]] += s["ms"] if s["state"] != "run" else 0
    return of


def beside(rows, at, least_us):
    """The median of each figure over the usual frames beside row `at`; None without enough of them."""
    own = rows[at]
    near = [r for r in rows[max(0, at - BEFORE):at] + rows[at + 1:at + 1 + AFTER]
            if r["interval_us"] < least_us and abs(r["frame"] - own["frame"]) <= BEFORE + AFTER
            and r.get("draws", WORLD_DRAWS) >= WORLD_DRAWS]
    if len(near) < FEWEST:
        return None
    keys = set.intersection(*(set(r) for r in near)) - {"frame", "mark", "at_ms", "tail", "work", "path", "waits", "ran", "stuck", "memory"}
    usual = {k: median(r[k] for r in near) for k in keys}
    if "path" in own and all("path" in r for r in near):
        usual["path"] = {step: median(r["path"].get(step, 0) for r in near) for step in own["path"]}
    return usual


def longer(row, usual):
    """What took longer on the way back from the present than in the usual frames: (us, who, what), most first."""
    path = usual.get("path", {})
    return sorted(((row["path"][step] - us, *step) for step, us in path.items()), reverse=True)


def holder(row, usual, covers, half):
    """Who held the frame up by the way back from the present, where one covers half of the time over."""
    steps = longer(row, usual)
    if not steps:
        return None
    more, who, what = steps[0]
    if more >= half:
        if what != "ran":
            return f"{who} woke late" if what == "woke" else f"{who} waits, {what}"
        # Of the frame's own threads the processor time is known.
        if who in THREADS and f"{who}_us" in usual:
            if covers(f"{who}_us"):
                return f"{who} works"
            return f"{who} neither works nor waits" if covers(f"{who}_rest_us") else f"{who} ran"
        return f"{who} ran"
    whole = defaultdict(int)
    for more, who, _ in steps:
        whole[who] += more
    who = max(whole, key=whole.get)
    return f"{who} ran and waited" if whole[who] >= half else None


def judge(row, usual):
    """What covers half of the time the frame took longer than the usual one, most telling first."""
    more = {k: row[k] - v for k, v in usual.items() if k in row and k != "path"}
    half = more["interval_us"] / 2
    covers = lambda key: more.get(key, 0) >= half  # noqa: E731
    if covers("meter_us"):
        return "meter"
    stage = max((k for k in more if k.startswith("stage ") and k[6:] not in WAITS),
                key=lambda k: more[k], default=None)
    # The title's texture jobs first: they are counted where the frame's end was behind them, and by no one's stage.
    who = next((name for key, name in (("tex_held_us", "texture_jobs"), ("pipeline_max_us", "pipeline"),
                                       ("residency_us", "residency")) if covers(key)), None)
    if not who and stage and covers(stage):
        who = stage[6:]
    if not who:
        who = holder(row, usual, covers, half)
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
        "shadows_us": "begin: written copies", "lingers_us": "lingers", "making_us": "textures made",
        "memory_us": "calls for memory", "stuck_us": "a worker got nowhere",
        "tex_held_us": "behind texture jobs", "tex_update_us": "update: texture jobs",
        "tex_render_us": "render: texture jobs", "tex_other_us": "another thread: texture jobs",
        "tex_stood_us": "texture jobs stood"}
    named |= {f"{t}_waited_us": f"{t} waits" for t in THREADS} | {f"{t}_rest_us": f"{t} neither works nor waits" for t in THREADS}
    grown = sorted(((row[k] - usual[k], name, usual[k]) for k, name in named.items() if k in row and k in usual),
                   reverse=True)
    out = [f"{name} {(d + u) / 1000:.1f} ({u / 1000:.1f})" for d, name, u in grown[:8] if d >= 700]
    for key, name, unit, said, least in AMOUNTS:
        if key in row and key in usual and row[key] - usual[key] >= max(least * unit, usual[key] / 2):
            a, b = row[key] / unit, usual[key] / unit
            out.append(f"{name} {a:.1f} ({b:.1f}) {said}".rstrip() if unit > 1 else f"{name} {a:.0f} ({b:.0f})")
    way = [f"{who} {what} {(more + usual['path'][who, what]) / 1000:.1f} ({usual['path'][who, what] / 1000:.1f})"
           for more, who, what in longer(row, usual)[:4] if more >= 700]
    if way:
        out.append(f"on the way back: {', '.join(way)}")
    if "work" in row:
        out.append(f"work ms: {row['work']}")
    return "; ".join(out) or "-"


def waited(row):
    """A line for each of the frame's threads: its longest waits, who ended them, and where in the title."""
    lines = defaultdict(list)
    for w in row.get("waits", ()):
        said = f"{w['ms']:.1f} {w['kind']}"
        if w["by"]:
            said += f" ended by {w['by']}" + (f" that ran {w['ran']:.1f}" if w["ran"] is not None else "")
        said += "".join(f" {word} {w[key].replace(' ', '<')}" for word, key in (("at", "places"), ("from", "by_places"))
                        if w[key])
        lines[w["thread"]].append(said)
    return [f"{'':>9}{thread}: {'; '.join(said)}" for thread, said in lines.items()]


def holders(listed):
    """Over all long frames: what took longer on the way back, and whose waits were long at which place."""
    over, waits = defaultdict(list), defaultdict(list)
    for f in listed:
        for more, who, what in longer(f["row"], f["usual"]) if f["usual"] else ():
            if more >= 700:
                over[who, what].append(more / 1000)
        for w in f["row"].get("waits", ()):
            first = lambda key: w[key].partition(" ")[0] or "-"  # noqa: E731
            waits[w["thread"], w["kind"], first("places"), w["by"] or "-", first("by_places")].append(w["ms"])
    out = []
    if over:
        out += ["On the way back from the present, what took 0.7 ms or more over the usual:",
                f"{'who':<40} {'what':<16} {'frames':>6} {'ms over':>8} {'longest':>8}"]
        out += [f"{who:<40} {what:<16} {len(some):6} {sum(some):8.1f} {max(some):8.1f}"
                for (who, what), some in sorted(over.items(), key=lambda g: -sum(g[1]))[:12]]
    if waits:
        out += ["The longest waits of the frame's threads:",
                f"{'who':<8} {'in':<16} {'at':<11} {'ended by':<40} {'from':<11} {'count':>5} {'median':>7} {'longest':>8}"]
        out += [f"{who:<8} {kind:<16} {at:<11} {by:<40} {place:<11} {len(some):5} {median(some):7.1f} {max(some):8.1f}"
                for (who, kind, at, by, place), some in sorted(waits.items(), key=lambda g: -sum(g[1]))[:16]]
    return out


def parts(run, usual):
    """What a run took longer than the usual ones of its kind, by why: asleep in short waits, polling ahead of them,
    with no processor for it, for more draws and dispatches than usual, and slower ones. None of what is not known."""
    slept = lambda r: r["waited_ms"] - r["polled_ms"]  # noqa: E731
    off = lambda r: max(0, r["ms"] - r["on_ms"] - slept(r))  # noqa: E731
    over = {"over": run["ms"] - usual["ms"], "short waits": slept(run) - slept(usual),
            "polling": run["polled_ms"] - usual["polled_ms"]}
    if "on_ms" in run and "on_ms" in usual:
        over["no processor"] = off(run) - off(usual)
        if usual["commands"]:
            work, usually = (r["on_ms"] - r["polled_ms"] for r in (run, usual))
            more = usually * (run["commands"] / usual["commands"] - 1)
            over["more to do"], over["slower"] = more, work - usually - more
    return over


def runs(listed, rows, least_us):
    """What those who ran on the way back did, in the long frames and in the usual ones of the whole log."""
    columns = (("ms", "ms", 1), ("on_ms", "on", 1), ("waited_ms", "waits", 1), ("polled_ms", "polled", 2), ("straight_ms", "straight", 1),
               ("commands", "draws", 0), ("phase_ms", "phase", 1), ("phase_commands", "p draws", 0), ("idle", "idle", 1),
               ("reads", "reads", 1), ("recording", "record", 1), ("polling", "polling", 1), ("awake", "awake", 0), ("queued", "queued", 0),
               ("priority", "prio", 0))
    by = [defaultdict(list), defaultdict(list)]
    for row in rows:
        if row["interval_us"] < least_us and row.get("draws", WORLD_DRAWS) >= WORLD_DRAWS:
            for run in row.get("ran", ()):
                by[0][run["who"]].append(run)
    for f in listed:
        for run in f["row"].get("ran", ()):
            by[1][run["who"]].append(run)
    middle = lambda some: {k: median(r[k] for r in some) for k in set.intersection(*map(set, some)) - {"who"}}  # noqa: E731
    figures = lambda m: " ".join(f"{m[k]:8.{n}f}" if k in m else f"{'-':>8}" for k, _, n in columns)  # noqa: E731
    out, sums = [], []
    for who, some in sorted(by[1].items(), key=lambda g: -sum(r["ms"] for r in g[1]))[:12]:
        usual = middle(by[0][who]) if len(by[0][who]) >= FEWEST else None
        out.append(f"{who:<28} {len(some):5}  long {figures(middle(some))}")
        if usual:
            out.append(f"{'':<28} {len(by[0][who]):5} usual {figures(usual)}")
            over = [parts(r, usual) for r in some if r["ms"] - usual["ms"] >= 0.7]
            if over:
                keys = [k for k in ("over", "short waits", "polling", "no processor", "more to do", "slower") if all(k in o for o in over)]
                sums.append(f"{who:<28} {len(over):5}  " + ", ".join(f"{k} {round(sum(o[k] for o in over), 1) + 0.0:.1f}" for k in keys))
    if out:
        out[:0] = ["What those on the way back had done since their last long wait, medians:",
                   f"{'who':<28} {'runs':>5}       " + " ".join(f"{name:>8}" for _, name, _ in columns)]
    if sums:
        out += ["The runs that took 0.7 ms or more over the usual, all together, and why (ms):", *sums]
    return out


def stood(listed):
    """Over all long frames: where job workers stood that were awake and in no wait that is noted."""
    by = defaultdict(list)
    for f in listed:
        for s in f["row"].get("stuck", ()):
            what = "runs" if s["state"] == "run" else " ".join(filter(None, (s["state"], s["reason"], s["inside"], s["noted"] and f"({s['noted']})")))
            by[what, "" if s["state"] == "run" else s["at"], s["job"]].append((f["row"]["frame"], s))
    if not by:
        return []
    often = lambda some, key, looks: max((sum(s[looks] for _, s in some if s[key] == word), word)  # noqa: E731
                                         for word in {s[key] for _, s in some})
    out = ["Where job workers stood that were awake for long and in no wait that is noted (ms; of the looks: a call for memory",
           "of another thread's was under way, a lock of the engine's was taken):",
           f"{'what it did':<52} {'at':<26} {'in the job':<11} {'frames':>6} {'ms':>8} {'longest':>8}  beside it"]
    for (what, at, job), some in sorted(by.items(), key=lambda g: (g[0][0] == "runs", -sum(s["ms"] for _, s in g[1])))[:24]:
        looks = sum(s["looks"] for _, s in some)
        said = [f"{sum(s[n] for _, s in some) * 100 / looks:.0f} % {often(some, key, n)[1]}"
                for key, n in (("memory", "beside"), ("lock", "locked")) if looks and any(s[n] for _, s in some)]
        out.append(f"{what:<52} {at or '-':<26} {job or '-':<11} {len({frame for frame, _ in some}):6} "
                   f"{sum(s['ms'] for _, s in some):8.1f} {max(s['ms'] for _, s in some):8.1f}  {', '.join(said) or '-'}")
    return out


def called(listed, rows, least_us):
    """What the engine's calls for memory took in a long frame and in a usual one of the whole log, by thread and call."""
    long = [f["row"]["memory"] for f in listed if "memory" in f["row"]]
    told = [r for r in rows if "memory_us" in r]
    if not told:
        return []
    usual = [r.get("memory", {}) for r in told if r["interval_us"] < least_us and r.get("draws", WORLD_DRAWS) >= WORLD_DRAWS]
    many = sum("memory_us" in f["row"] for f in listed)
    mean = lambda some, count, key, i: sum(m[key][i] for m in some if key in m) / count if count else 0  # noqa: E731
    keys = sorted({key for m in long + usual for key in m}, key=lambda k: -mean(long, many, k, 1))
    out = [f"The engine's calls for memory, a frame on average: {many} long ones and {len(usual)} usual ones",
           f"{'who':<28} {'what':<12} {'ms long':>8} {'usual':>8} {'calls':>8} {'usual':>8} {'MiB':>8} {'usual':>8} {'longest':>8}"]
    for key in keys[:16]:
        figures = " ".join(f"{mean(some, count, key, i):8.{n}f}" for i, n in ((1, 2), (0, 1), (2, 1))
                           for some, count in ((long, many), (usual, len(usual))))
        out.append(f"{key[0]:<28} {key[1]:<12} {figures} {max((m[key][3] for m in long if key in m), default=0):8.2f}")
    return out


def prepared(listed, rows, least_us):
    """What the title's texture jobs took of the long frames, and the most that a limit a frame could take off them."""
    told = [f["row"] for f in listed if "tex_jobs" in f["row"]]
    if not told:
        return []
    usual = [r for r in rows if "tex_jobs" in r and r["interval_us"] < least_us and r.get("draws", WORLD_DRAWS) >= WORLD_DRAWS]
    total = lambda some, key: sum(r.get(key, 0) for r in some) / 1000  # noqa: E731
    most = lambda some, key: max((r.get(key, 0) for r in some), default=0) / 1000  # noqa: E731
    some = [r for r in told if r["tex_jobs"]]
    who = ", ".join(f"{name} {total(told, key):.1f}" for name, key in
                    (("update", "tex_update_us"), ("render", "tex_render_us"), ("another", "tex_other_us")))
    out = [f"The title's texture jobs: {sum(r['tex_jobs'] for r in told)} in {len(some)} of {len(told)} long frames, "
           f"{sum(r['tex_jobs'] for r in usual)} in {sum(r['tex_jobs'] > 0 for r in usual)} of {len(usual)} usual ones beside them",
           f"  ms in the long frames by thread: {who}; the longest job {most(told, 'tex_most_us'):.1f}"
           + (f"; stood {total(told, 'tex_stood_us'):.1f}" if all("tex_stood_us" in r for r in some) else "")]
    if all("tex_held_us" in r for r in told):
        held = [r for r in told if r["tex_held_us"] >= 700]
        out.append(f"  behind them stood the frame's end for {total(told, 'tex_held_us'):.1f} ms in all, {most(told, 'tex_held_us'):.1f} at "
                   f"the most, 0.7 and more in {len(held)}; of that began behind a frame's first ms, which is the most a limit of "
                   f"1 ms can take off: {total(told, 'tex_over_us'):.1f} in all, {most(told, 'tex_over_us'):.1f} at the most. "
                   f"{sum(r['interval_us'] - r.get('tex_over_us', 0) < least_us for r in told)} of them would be shorter than {least_us / 1000:g} ms then")
    return out


def report(listed, rows, route=None, each=False, least_us=22_000):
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
        out += waited(row) if each else []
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
    out += holders(listed)
    out += runs(listed, rows, least_us)
    out += stood(listed)
    out += called(listed, rows, least_us)
    out += prepared(listed, rows, least_us)
    if any(f["cause"].startswith("undecided") for f in listed):
        out.append("undecided: the card was not idle, and the row does not say whether we waited for it"
                   + ("" if any("stood_us" in f["row"] for f in listed) else
                      " (it has one line: BUNT_FRAME_TRACE=22 writes more)") + ".")
    if listed and not any("busy" in f["row"] for f in listed):
        out.append("The card's clock did not run (BUNT_CARD_CLOCK=1), so nothing says whether the card was late.")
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
    parser.add_argument("--waits", action="store_true", help="under each frame the longest waits of its threads")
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
                print(report(long_frames(rows, args.least * 1000, laps), rows, route, args.waits, args.least * 1000))
        if logs and not seen:
            print("no frame trace row in the log: BUNT_FRAME_TRACE=22 writes the long frames")


if __name__ == "__main__":
    getattr(sys.stdout, "reconfigure", lambda **_: None)(errors="backslashreplace")
    main()
