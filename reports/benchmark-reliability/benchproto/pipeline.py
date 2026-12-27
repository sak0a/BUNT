"""One run, from collected evidence to a verdict. Every step can only add reasons; nothing
is discarded, and a run that fails stays in the record with why."""
from dataclasses import replace

from . import legacy, metrics, ownership, policy, presentmon, sections

LEAD_IN_M = 100.0
MIN_SECONDS, MIN_FRAMES = 60.0, 1000


def window_intervals(rows, window_ms):
    """Raw intervals of rows that lie wholly inside the window, plus consistency findings."""
    lo, hi = window_ms
    out, problems, previous = [], [], None
    budgets, span = [], [None, None]
    for row in rows:
        now = row["unix_ms"]
        if previous is not None:
            total_ms = sum(row["present_us"]) / 1000
            if abs(total_ms - (now - previous)) > 125:
                if now > lo and previous < hi:
                    problems.append("a row's intervals do not add up to its time span (lost frames or a clock step)")
            if previous >= lo and now <= hi:
                out.extend(row["present_us"])
                budgets.append(row.get("vram_budget_mb"))
                span = [previous if span[0] is None else span[0], now]
        previous = now
    return out, sorted(set(problems)), tuple(span)


def evaluate(ev, section="full"):
    sc, run = ev["scenario"], ev["run"]
    start_ms, end_ms = ev["lap_ms"]
    reasons = []                                   # (decision, text)
    bad = lambda text: reasons.append((policy.INVALIDATE, text))
    for text in ownership.check_completion(run, ev["done_text"], ev["done_mtime_ns"], ev["tp_log"],
                                           ev["exit_seen"]):
        bad(text)
    finished = "(finished)" in ev["tp_log"]
    chosen, why = ownership.select_perf_log(run, ev["candidates"], start_ms, end_ms)
    scored = None
    signals = replace(ev["signals"], capture_running=ev["capture"] is not None)
    if why:
        bad(why)
    elif finished:
        a, b = sections.SECTIONS_M[section]
        window = sections.window_ms((max(a, LEAD_IN_M), b), start_ms, ev["speed"])
        intervals, problems, span = window_intervals(chosen["rows"], window)
        for text in problems:
            bad(text)
        if len(intervals) < MIN_FRAMES or sum(intervals) / 1e6 < MIN_SECONDS:
            bad("fewer than 60 seconds or 1,000 intervals in the window")
        else:
            scored = metrics.frame_metrics(intervals)
            want_s = (window[1] - window[0]) / 1000
            if abs(scored["seconds"] - want_s) > 2.5:
                bad("the log does not cover the whole window")
        if ev["capture"] and intervals:
            check = presentmon.validate(intervals, span, ev["capture"], run.owned[0],
                                        sections_origin(ev))
            ev["capture_check"] = check
            for text in check["reasons"]:
                bad("independent capture: " + text)
            if check.get("present_mode_changes") is not None:
                signals = replace(signals, presentation_mode_changes=check["present_mode_changes"])
    decision, policy_reasons = policy.decide(signals)
    reasons = policy_reasons + reasons
    decision = max((d for d, _ in reasons), key=policy.RANK.get, default=policy.CONTINUE)
    if not finished and decision != policy.ABORT:
        decision = policy.ABORT
        reasons.append((policy.ABORT, "the lap did not finish"))
    status = {policy.ABORT: "aborted", policy.INVALIDATE: "invalid"}.get(decision)
    if status is None:
        status = "scored" if signals.mode == policy.CONTROLLED else "annotated"
        if status == "scored" and signals.capture_running and not signals.capture_cost_cleared:
            status = "validation"
    return {"scenario": sc.name, "mode": signals.mode, "status": status, "decision": decision,
            "reasons": reasons, "metrics": scored if status in ("scored", "annotated", "validation") else None,
            "observed_metrics": scored, "log": chosen["name"] if chosen else None,
            "capture_check": ev.get("capture_check"),
            "terminate": ownership.termination_plan(run, ev["table"])}


def sections_origin(ev):
    from .synth import T0_MS
    return T0_MS


def legacy_outcome(ev):
    """What the watcher at 703aff4 would do with the same evidence."""
    chosen = ownership.legacy_select(ev["candidates"])
    start_ms, end_ms = ev["lap_ms"]
    summary = legacy.summarize(chosen["rows"], start_ms / 1000, end_ms / 1000) if chosen else None
    done = ev["done_text"] is not None
    valid = done and "viewport check pass " in ev["tp_log"] and ev["done_text"].strip() == ownership.DONE_TEXT
    return {"log": chosen["name"] if chosen else None, "summary": summary if valid else None,
            "printed": summary, "stopped": [(p.pid, p.session) for p in ownership.legacy_targets(ev["table"])]}
