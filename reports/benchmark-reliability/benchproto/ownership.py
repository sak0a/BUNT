"""Run identity, process ownership, completion and log selection, as pure functions.

A process is identified by (pid, creation time), never by its name and never by pid alone:
Windows reuses a pid as soon as its last handle closes. The harness keeps the handle it got
from starting the process, puts that process in a job of its own and ends only that.
The fake process table below stands in for the operating system; nothing here touches one.
"""
from dataclasses import dataclass, field

ENGINES = ("jaxe.exe", "jaxe-rx6000.exe")
DONE_TEXT = "drive benchmark done"


@dataclass(frozen=True)
class Proc:
    pid: int
    created_ns: int
    image: str
    parent: tuple = None            # (pid, created_ns) of the starter, if known
    session: str = "unrelated"      # label used by tests only


@dataclass
class Run:
    run_id: str
    run_dir: str
    started_ns: int
    owned: tuple                    # (pid, created_ns) of the process this run started
    grace_ms: int = 25_000
    events: list = field(default_factory=list)


def family(run, table):
    """The owned process and what it started, matched by identity and never older than it."""
    found = [p for p in table if (p.pid, p.created_ns) == run.owned]
    grew = True
    while grew:
        grew = False
        for p in table:
            if p in found or p.parent is None:
                continue
            if any((q.pid, q.created_ns) == p.parent and p.created_ns >= q.created_ns for q in found):
                found.append(p)
                grew = True
    return found


def legacy_targets(table):
    """release/bench-watch.ps1 line 35: every process with an engine's name is stopped."""
    return [p for p in table if p.image.lower() in ENGINES]


def termination_plan(run, table, closes_when_asked=True):
    """Ask the owned process to close, wait a bounded time, then end that process and its
    family only. A pid that now belongs to a different process is skipped and reported."""
    plan, own = [], family(run, table)
    reused = [p for p in table if p.pid == run.owned[0] and p.created_ns != run.owned[1]]
    if reused:
        plan.append(("skip", reused[0].pid, "pid reused by another process"))
    if not own:
        plan.append(("none", run.owned[0], "owned process already gone"))
        return plan
    plan.append(("request_close", own[0].pid, "window close request to the owned process"))
    if not closes_when_asked:
        plan.append(("wait", own[0].pid, f"up to {run.grace_ms} ms"))
        plan.extend(("terminate", p.pid, "owned handle or job, this run only") for p in own)
    return plan


def check_completion(run, done_text, done_mtime_ns, tp_log, exit_seen, marker_run_id=None):
    """Why this run is not a finished lap, as a list of reasons (empty: it is)."""
    reasons = []
    if done_text is None:
        reasons.append("no done marker")
    else:
        if done_mtime_ns < run.started_ns:
            reasons.append("stale done marker (older than this run)")
        if done_text.strip() != DONE_TEXT:
            reasons.append("done marker reports a stop, not a finished drive")
        if marker_run_id is not None and marker_run_id != run.run_id:
            reasons.append("done marker belongs to another run")
    if "lap 1 start" not in tp_log or "(finished)" not in tp_log or "fly: finished:" not in tp_log:
        reasons.append("no finished lap in the route log")
    if "STOP:" in tp_log or "DEATH/RESPAWN" in tp_log:
        reasons.append("route log reports a stop or a respawn")
    if not exit_seen:
        reasons.append("owned process exit not observed")
    return reasons


def select_perf_log(run, candidates, lap_start_ms, lap_end_ms):
    """Choose the performance log of this run or explain why none qualifies.

    `candidates`: dicts with name, directory, mtime_ns, first_ms, last_ms and optional run_id
    (an id the engine would echo into the header; today it does not).
    """
    mine = [c for c in candidates if c["directory"] == run.run_dir + "/logs"]
    if any(c.get("run_id") for c in mine):
        mine = [c for c in mine if c.get("run_id") == run.run_id]
    fresh = [c for c in mine if c["first_ms"] * 1_000_000 >= run.started_ns - 2_000_000_000]
    covering = [c for c in fresh if c["first_ms"] <= lap_start_ms and c["last_ms"] >= lap_end_ms]
    if not mine:
        return None, "no performance log in this run's own directory"
    if not fresh:
        return None, "stale performance log (begins before this run)"
    if len(covering) != 1:
        return None, ("performance log does not cover the lap" if not covering
                      else "more than one performance log covers the lap")
    return covering[0], None


def legacy_select(candidates):
    """bench-watch.ps1 line 42 and the launcher's score.rs: the newest file by write time."""
    return max(candidates, key=lambda c: c["mtime_ns"]) if candidates else None
