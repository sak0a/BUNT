"""Cross-check the engine's own present intervals against independent per-present records.

The engine measures the time between two returns of its present call for rendered frames.
A capture tool records every present of every swap chain of every process, and which of
them reached the screen. They agree only when the comparison uses the same process, the
same swap chain and rendered (not generated) frames. Displayed cadence is reported apart.

Record fields (see COLUMNS for the capture tool's CSV names):
  pid, swapchain, t_ms, between_presents_ms, between_display_ms, displayed, frame_type,
  present_mode
"""
from statistics import median

from .metrics import displayed_metrics

# PresentMon console CSV column -> field, checked against CsvOutput.cpp at 02aa0982 (2.7.0-dev)
# and the v2.6.1 tag. Order: default format, --v2_metrics, --v1_metrics.
COLUMNS = {"pid": ("ProcessID",), "swapchain": ("SwapChainAddress",),
           "t_ms": ("TimeInMs", "CPUStartTime", "TimeInSeconds"),
           "between_presents_ms": ("MsBetweenPresents", "FrameTime", "msBetweenPresents"),
           "between_display_ms": ("MsBetweenDisplayChange", "DisplayedTime", "msBetweenDisplayChange"),
           "until_displayed_ms": ("MsUntilDisplayed", "DisplayLatency", "msUntilDisplayed"),
           "frame_type": ("FrameType",), "present_mode": ("PresentMode",)}
# FrameType strings the console writes: Application (also for NotSet and Repeated), and for
# generated frames "Intel XeSS-FG", "AMD AFMF", "AMD FSR-FG" or "Unknown". The column exists
# only with --track_frame_type and needs application or driver instrumentation; without it
# every present reads as rendered, so frame generation must also be off by configuration.
RENDERED = ("Application", "")
MAX_DRIFT_PPM = 1000.0          # predeclared estimate: 0.1 % disagreement in summed time
MAX_MEDIAN_DIFF_MS = 0.5        # predeclared estimate: typical per-interval disagreement
EDGE_FRAMES = 1                 # a row is stamped just after its last present


def from_csv_rows(rows):
    """Map capture-tool CSV dictionaries to records. 'NA' in a display column means the
    present never reached the screen. TimeInSeconds (v1) becomes milliseconds."""
    def pick(row, field):
        for name in COLUMNS[field]:
            if name in row:
                return name, row[name]
        return None, None

    out = []
    for row in rows:
        name, at = pick(row, "t_ms")
        _, until = pick(row, "until_displayed_ms")
        _, between = pick(row, "between_display_ms")
        gone = until in (None, "NA", "") or between in (None, "NA", "") or row.get("Dropped") == "1"
        out.append({"pid": int(pick(row, "pid")[1]), "swapchain": pick(row, "swapchain")[1],
                    "t_ms": float(at) * (1000 if name == "TimeInSeconds" else 1),
                    "between_presents_ms": float(pick(row, "between_presents_ms")[1]),
                    "between_display_ms": None if gone else float(between),
                    "displayed": not gone, "frame_type": pick(row, "frame_type")[1] or "",
                    "present_mode": pick(row, "present_mode")[1] or ""})
    return out


def validate(engine_us, span_ms, capture, owned_pid, clock_origin_ms):
    """Compare one scored window. `span_ms` is the wall-clock span the engine intervals cover
    (the stamps of the rows that bound them); `clock_origin_ms` is the wall-clock time of the
    capture's zero. Alignment is by time, because under a frame cap every interval looks the
    same and a pattern match is ambiguous."""
    reasons, notes = [], []
    mine = [r for r in capture["records"] if r["pid"] == owned_pid]
    if not mine:
        return {"ok": False, "reasons": ["no independent records for the owned process"], "notes": []}
    if capture.get("events_lost"):
        notes.append("the capture reported lost events")
    chains = {}
    for r in mine:
        chains.setdefault(r["swapchain"], []).append(r)
    main = max(chains.values(), key=len)
    if len(chains) > 1:
        share = 100 * (len(mine) - len(main)) / len(mine)
        notes.append(f"{len(chains)} swap chains; the busiest is used, {share:.1f} % of presents ignored")
        if share > 30:
            reasons.append("no single swap chain carries the picture")
    rendered = [r for r in main if r["frame_type"] in RENDERED]
    generated = len(main) - len(rendered)
    if generated:
        notes.append(f"{generated} generated presents kept apart from {len(rendered)} rendered ones")
    lo, hi = (w - clock_origin_ms for w in span_ms)
    inside = [r for r in rendered if lo < r["t_ms"] <= hi]
    if len(inside) < 2:
        return {"ok": False, "reasons": ["the capture does not cover the scored window"], "notes": notes}
    times = [r["t_ms"] for r in inside]
    other = [round(1000 * (b - a)) for a, b in zip(times, times[1:])]
    n = min(len(engine_us), len(other))
    diff = median(abs(e - o) for e, o in zip(engine_us[:n], other[:n])) / 1000
    missing = len(inside) - len(engine_us)
    result = {"frames_engine": len(engine_us), "frames_capture": len(inside),
              "median_abs_diff_ms": diff, "generated_presents": generated}
    if missing > EDGE_FRAMES:
        reasons.append(f"{missing} presents seen by the capture are missing from the engine log")
    elif missing < -EDGE_FRAMES:
        reasons.append(f"the capture lost {-missing} presents inside the window")
    elif diff > MAX_MEDIAN_DIFF_MS:
        reasons.append("interval sequences do not match (another swap chain or a wrong clock origin)")
    drift = 1e6 * (sum(engine_us) / 1000 - (hi - lo)) / (hi - lo)
    result["drift_ppm"] = drift
    if not reasons and abs(drift) > MAX_DRIFT_PPM:
        reasons.append(f"summed time disagrees with the capture's span by {drift:.0f} ppm")
    modes = []
    for r in inside:
        if not modes or modes[-1] != r["present_mode"]:
            modes.append(r["present_mode"])
    result["present_modes"] = modes
    result["present_mode_changes"] = len(modes) - 1
    shown = [round(1000 * r["between_display_ms"]) for r in inside if r["displayed"] and r["between_display_ms"]]
    result["displayed"] = displayed_metrics(shown, sum(not r["displayed"] for r in inside)) if shown else None
    result.update(ok=not reasons, reasons=reasons, notes=notes)
    return result
