"""Plain-text example reports and manifests from synthetic evidence."""
import hashlib
from dataclasses import asdict

from . import SYNTHETIC, pipeline, policy, sections

SHOW = (("mean_fps", "mean FPS (frames / time)", "{:.2f}"), ("p50_ms", "p50 frame time", "{:.2f} ms"),
        ("p95_ms", "p95", "{:.2f} ms"), ("p99_ms", "p99", "{:.2f} ms"), ("p999_ms", "p99.9", "{:.2f} ms"),
        ("max_ms", "longest frame", "{:.1f} ms"), ("low1_avg_fps", "1% low (slowest 1% of frames, averaged)", "{:.2f} fps"),
        ("low01_avg_fps", "0.1% low (slowest 0.1%, averaged)", "{:.2f} fps"),
        ("over_16.67_time_pct", "time in frames over 16.67 ms", "{:.2f} %"),
        ("over_11.11_time_pct", "time in frames over 11.11 ms", "{:.2f} %"),
        ("over_8.33_time_pct", "time in frames over 8.33 ms", "{:.2f} %"),
        ("h50_per_min", "frames of 50 ms or more", "{:.2f} / min"), ("h100_per_min", "100 ms or more", "{:.2f} / min"),
        ("h500", "500 ms or more", "{} in the window"))


def _sha(text):
    return hashlib.sha256(text.encode()).hexdigest()


def manifest(ev, verdict, position="A1"):
    sc, run, s = ev["scenario"], ev["run"], ev["signals"]
    m = verdict["metrics"]
    start, end = ev["lap_ms"]
    a, b = sections.SECTIONS_M["full"]
    sig = {k: v for k, v in asdict(s).items() if k not in ("mode", "equivalence_established")}
    sig["capture_running"] = ev["capture"] is not None
    if verdict.get("capture_check") and verdict["capture_check"].get("present_mode_changes") is not None:
        sig["presentation_mode_changes"] = verdict["capture_check"]["present_mode_changes"]
    return {
        "schema": "bunt-run-manifest/1", "synthetic": True, "run_id": run.run_id[:26].ljust(26, "0"),
        "mode": s.mode, "created_utc": "2027-01-15T08:00:00Z",
        "experiment": {"id": "synthetic-example", "arm": position[0], "block": 1, "position": position,
                       "cache": "warm", "predeclared_sha256": _sha("predeclared note")},
        "build": {"commit": "703aff4925589195a9a1145e29b9709be2002028", "patch_sha256": None,
                  "engine_sha256": _sha("synthetic engine"), "features": ["bench"]},
        "settings": {"effective_sha256": _sha("synthetic settings"), "resolution": "1920x1080",
                     "refresh_hz": 60.0, "frame_cap": int(sc.cap_fps), "vsync": False,
                     "frame_generation": False, "ray_tracing": "profile", "background_cap": "off",
                     "window_mode": "borderless"},
        "route": {"hash": "camera-v2 route hash", "traversal": "fixed_time", "speed_mps": sc.speed,
                  "step_m": None, "laps": 1, "sections_m": {"full": [a, b]}},
        "ownership": {"pid": run.owned[0], "process_created_utc_ns": run.owned[1], "job": True,
                      "close": "closed_when_asked", "others_untouched": True},
        "window": {"lap_start_unix_ms": start, "lap_end_unix_ms": end, "scored_from_m": a,
                   "scored_to_m": b, "frames": m and m["frames"], "seconds": m and round(m["seconds"], 3)},
        "evidence": {"tp-log.txt": _sha(ev["tp_log"]), "done.txt": _sha(ev["done_text"] or ""),
                     "logs/perf-own.csv": _sha("synthetic rows")},
        "signals": sig,
        "verdict": {"status": verdict["status"], "decision": verdict["decision"],
                    "reasons": [f"{d}: {r}" for d, r in verdict["reasons"]],
                    "promotable_to_scoring": verdict["status"] == "scored",
                    "metrics": m and {k: m[k] for k, _, _ in SHOW}},
    }


def text(ev, verdict, title):
    m = verdict["observed_metrics"]
    lines = [f"*** {SYNTHETIC} ***", title, "=" * len(title),
             f"mode: {verdict['mode']}    status: {verdict['status'].upper()}    decision: {verdict['decision']}",
             f"run {ev['run'].run_id}   route 4,698.6 m at {ev['speed']:g} m/s, fixed time, scored 100 m to lap end",
             f"performance log: {verdict['log']} (this run's own directory)", ""]
    lines.append("Why")
    for decision, reason in verdict["reasons"]:
        lines.append(f"  [{decision}] {reason}")
    if not verdict["reasons"]:
        lines.append("  nothing to note")
    lines.append("")
    if m:
        label = {"scored": "Scored figures", "validation": "Validation figures (capture ran; not pooled with scored runs)",
                 "annotated": "Exploration figures (not comparable with scored runs)"}.get(
                     verdict["status"], "Observed figures (NOT scored; kept for the record)")
        lines.append(f"{label}: {m['frames']} frames in {m['seconds']:.1f} s")
        for key, name, fmt in SHOW:
            lines.append(f"  {name:42} {fmt.format(m[key])}")
        if m["sparse"]:
            lines.append(f"  too few samples beyond: {', '.join(m['sparse'])}")
    check = verdict.get("capture_check")
    if check:
        lines += ["", "Independent capture (kept apart from the engine's figures)"]
        if "frames_engine" in check:
            lines.append(f"  presents: engine {check['frames_engine']}, capture {check['frames_capture']}; "
                         f"typical difference {check['median_abs_diff_ms']:.3f} ms; drift {check['drift_ppm']:.0f} ppm")
            lines.append(f"  presentation modes seen: {' -> '.join(check['present_modes'])}")
            if check["displayed"]:
                d = check["displayed"]
                lines.append(f"  displayed cadence: {d['mean_fps']:.2f} fps, p99 {d['p99_ms']:.2f} ms, "
                             f"{d['dropped_frames']} rendered frames never shown")
        for note in check["notes"] + check["reasons"]:
            lines.append(f"  note: {note}")
    s = ev["signals"]
    lines += ["", "Aggregate state changes in the window (counts and durations only)",
              f"  focus left the game {s.focus_lost} time(s), {s.unfocused_ms / 1000:.0f} s unfocused; "
              f"input withheld on {s.input_suppressed} polls, reached the title on {s.input_reached}",
              f"  outside load: CPU {s.external_cpu_pct} %, GPU {s.external_gpu_pct} % (None = not observed)",
              f"  ownership: only pid {ev['run'].owned[0]} of this run was closed; "
              f"{sum(1 for p in ev['table'] if p.session != 'benchmark')} other process(es) left alone"]
    return "\n".join(lines) + "\n"
