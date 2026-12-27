"""What release/bench-watch.ps1 computes today, reproduced for comparison only.

Lines 61-70 of the watcher at 703aff4: rows inside [lap start + 5 s, lap end] with fps > 0,
the arithmetic mean of the per-second fps column, and '1% low' as the value at sorted index
floor(0.01 * rows). A second with no row (a stall) contributes nothing to either figure.
"""
import math


def summarize(rows, start_s, end_s):
    kept = [r for r in rows if start_s + 5 <= r["unix_ms"] / 1000 <= end_s and r["fps"] > 0]
    if len(kept) < 10:
        return None
    fps = sorted(r["fps"] for r in kept)
    return {"avg_fps": sum(fps) / len(fps), "low1_fps": fps[math.floor(len(fps) * 0.01)],
            "low5_fps": fps[math.floor(len(fps) * 0.05)], "seconds": len(fps),
            "worst_p99_ms": max(r["present_p99_ms"] for r in kept)}


def cpu_trial_keeps(first, second):
    """Save-CpuTrial, line 18: one balanced run then one original run, no repeat, no swap of
    order. Balanced is kept when its mean is 2 % higher and its 1% low is not lower."""
    return first["avg_fps"] >= 1.02 * second["avg_fps"] and first["low1_fps"] >= second["low1_fps"]
