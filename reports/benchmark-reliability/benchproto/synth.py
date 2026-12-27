"""Deterministic synthetic evidence. Nothing here is a measurement of any real system.

A scenario yields what a harness would collect for one run: a process table, candidate
performance logs with per-second rows and raw intervals, the route log, the done marker,
optional independent capture records and the aggregate signals of the scored window.
"""
import random
from dataclasses import dataclass, field

from . import ownership, policy
from .sections import ROUTE_M

T0_MS = 1_800_000_000_000          # an arbitrary fixed wall-clock origin
SETTLE_S, TAIL_S = 20.0, 3.0


@dataclass
class Scenario:
    name: str
    seed: int = 1
    mode: str = policy.CONTROLLED
    speed: float = 20.0
    cap_fps: float = 60.0                       # 0 for uncapped
    base_ms: float = 11.0                       # render time away from the city
    city_factor: float = 1.3                    # extra cost between 600 and 1,200 m
    jitter: float = 0.035
    hitches: tuple = ()                         # (seconds into lap, extra ms)
    throttle: tuple = None                      # (from s, to s, fps): a cap that engages
    contention: tuple = None                    # (from s, to s, factor on render time)
    engine_lost: tuple = None                   # (seconds into lap, frames missing from the log)
    signals: dict = field(default_factory=dict)
    capture: bool = False                       # independent capture records present
    capture_pid: int = None                     # None: the owned pid
    capture_extra: dict = field(default_factory=dict)
    process: str = "clean"                      # clean | second_session | pid_reuse
    logs: str = "clean"                         # clean | foreign_newer | stale_only
    done: str = "clean"                         # clean | stale | stop | missing
    lap: str = "finished"                       # finished | aborted
    tail_ms: tuple = ()                         # extra long frames spread evenly (hidden-tail case)
    viewport: str = "pass"                      # pass | invalid


def _frames(sc):
    """(present time in ms since lap start, interval in us) for the whole process."""
    rng = random.Random(sc.seed)
    lap_s = ROUTE_M / sc.speed
    floor_us = 1e6 / sc.cap_fps if sc.cap_fps else 0.0
    hitches = sorted(sc.hitches)
    spread = list(sc.tail_ms)
    every = lap_s / (len(spread) + 1) if spread else 0
    hitches = sorted(hitches + [(every * (i + 1), ms) for i, ms in enumerate(spread)])
    t, noise, out = -SETTLE_S * 1000, 0.0, []
    end = (lap_s + TAIL_S) * 1000 if sc.lap == "finished" else lap_s * 500
    while t < end:
        noise = 0.9 * noise + rng.gauss(0, sc.jitter * 0.44)       # AR(1): neighbours agree
        metres = sc.speed * max(t, 0) / 1000
        cost = sc.base_ms * (sc.city_factor if 600 <= metres <= 1200 else 1.0) * (1 + noise)
        s = t / 1000
        if sc.contention and sc.contention[0] <= s < sc.contention[1]:
            cost *= sc.contention[2]
        us = max(cost * 1000, floor_us)
        if sc.throttle and sc.throttle[0] <= s < sc.throttle[1]:
            us = max(us, 1e6 / sc.throttle[2])
        while hitches and hitches[0][0] <= s:
            us += hitches.pop(0)[1] * 1000
        us = max(1, round(us))
        t += us / 1000
        out.append((t, us))
    return out


def _rows(frames, drop=None):
    """One row a second, written at the first present a second after the last row."""
    rows, since, held = [], frames[0][0], []
    for t, us in frames:
        held.append(us)
        if t - since >= 1000:
            kept = list(held)
            if drop and drop[0] * 1000 <= t and not drop[2]:
                del kept[:drop[1]]
                drop[2] = True
            ordered = sorted(kept)
            rows.append({"unix_ms": round(T0_MS + t), "fps": len(held) * 1000 / (t - since),
                         "present_p99_ms": ordered[round((len(ordered) - 1) * 0.99)] / 1000,
                         "present_us": kept, "wall_ms": t - since})
            since, held = t, []
    return rows


def build(sc):
    frames = _frames(sc)
    lap_s = ROUTE_M / sc.speed
    start_ms, end_ms = T0_MS, round(T0_MS + lap_s * 1000)
    run_started_ns = (T0_MS - 60_000) * 1_000_000
    owned = ownership.Proc(4242, run_started_ns + 1_000_000, "jaxe.exe", session="benchmark")
    run = ownership.Run("01JBENCH0000SYNTHETIC0001", "/runs/01JBENCH0000SYNTHETIC0001",
                        run_started_ns, (owned.pid, owned.created_ns))
    table = [owned]
    if sc.process == "second_session":
        table.append(ownership.Proc(5151, run_started_ns - 3_600_000_000_000, "jaxe.exe", session="play"))
    if sc.process == "pid_reuse":          # the benchmark exited; its pid now names another program
        table = [ownership.Proc(4242, run_started_ns + 900_000_000_000, "notepad.exe", session="other")]
    rows = _rows(frames, list(sc.engine_lost) + [False] if sc.engine_lost else None)
    mine = {"name": "perf-own.csv", "directory": run.run_dir + "/logs", "rows": rows,
            "mtime_ns": rows[-1]["unix_ms"] * 1_000_000, "first_ms": rows[0]["unix_ms"],
            "last_ms": rows[-1]["unix_ms"]}
    candidates = [mine]
    if sc.logs == "foreign_newer":         # another session keeps writing after this run ended
        other = _rows(_frames(Scenario("other", seed=sc.seed + 77, base_ms=22.0, cap_fps=0)))
        candidates.append({"name": "perf-other.csv", "directory": "/install/logs", "rows": other,
                           "mtime_ns": mine["mtime_ns"] + 5_000_000_000,
                           "first_ms": other[0]["unix_ms"], "last_ms": other[-1]["unix_ms"]})
    if sc.logs == "stale_only":
        old = [dict(r, unix_ms=r["unix_ms"] - 86_400_000) for r in rows]
        candidates = [dict(mine, rows=old, first_ms=old[0]["unix_ms"], last_ms=old[-1]["unix_ms"],
                           mtime_ns=old[-1]["unix_ms"] * 1_000_000)]
    finished = sc.lap == "finished"
    tp = [f"route: 6 points, {ROUTE_M} m a lap, 1 laps, speed={sc.speed}, up 6 m",
          f"lap 1 start unix={start_ms / 1000:.3f}"]
    if finished:
        tp += [f"lap 1 end unix={end_ms / 1000:.3f} (finished)", "fly: finished: 1 lap(s)",
               f"viewport check {sc.viewport} tracked=2300 samples=2300 missing=0 stalled=false"]
    else:
        tp += ["STOP: flight or rendered viewport check failed"]
    done = {"clean": ownership.DONE_TEXT, "stale": ownership.DONE_TEXT, "missing": None,
            "stop": "STOP: flight or rendered viewport check failed"}[sc.done]
    if not finished and sc.done == "clean":
        done = "STOP: flight or rendered viewport check failed"
    done_mtime = run_started_ns - 10 ** 12 if sc.done == "stale" else end_ms * 1_000_000
    signals = dict(mode=sc.mode, presentation_mode_changes=None, occluded_ms=None,
                   external_cpu_pct=None, external_gpu_pct=None)
    signals.update(sc.signals)
    records = capture(sc, frames, owned.pid) if sc.capture else None
    return {"scenario": sc, "run": run, "table": table, "candidates": candidates,
            "tp_log": "\n".join(tp), "done_text": done, "done_mtime_ns": done_mtime,
            "exit_seen": sc.process != "pid_reuse" or True, "lap_ms": (start_ms, end_ms),
            "speed": sc.speed, "signals": policy.Signals(**signals), "capture": records,
            "truth": frames}


def capture(sc, frames, owned_pid):
    """Independent per-present records in the shape a frame-capture tool exports."""
    rng = random.Random(sc.seed + 9)
    pid = sc.capture_pid or owned_pid
    extra = dict(sc.capture_extra)
    out, last_shown, t_prev = [], None, None
    for i, (t, us) in enumerate(frames):
        at = t + rng.uniform(-0.15, 0.15)
        s = t / 1000
        mode = "Hardware: Independent Flip"
        change = extra.get("mode_change")                 # (from s, to s)
        if change and change[0] <= s < change[1]:
            mode = "Composed: Flip"
        dropped = extra.get("dropped_every") and i % extra["dropped_every"] == 0
        shown = None
        if not dropped:
            shown = None if last_shown is None else at - last_shown
            last_shown = at
        out.append({"pid": pid, "swapchain": "0xA", "t_ms": at,
                    "between_presents_ms": None if t_prev is None else at - t_prev,
                    "between_display_ms": shown, "displayed": not dropped,
                    "frame_type": "Application", "present_mode": mode})
        t_prev = at
        if extra.get("generated"):                        # one generated frame per rendered one
            out.append({"pid": pid, "swapchain": "0xA", "t_ms": at + us / 2000,
                        "between_presents_ms": us / 2000, "between_display_ms": us / 2000,
                        "displayed": True, "frame_type": "AMD FSR-FG", "present_mode": mode})
        if extra.get("second_swapchain") and i % 30 == 0:  # a small overlay surface
            out.append({"pid": pid, "swapchain": "0xB", "t_ms": at, "between_presents_ms": 500.0,
                        "between_display_ms": 500.0, "displayed": True,
                        "frame_type": "Application", "present_mode": "Composed: Flip"})
    lost = extra.get("capture_lost")                       # (seconds into lap, records missing)
    if lost:
        first = next(i for i, r in enumerate(out) if r["t_ms"] >= lost[0] * 1000)
        del out[first:first + lost[1]]
    return {"records": out, "events_lost": bool(lost)}
