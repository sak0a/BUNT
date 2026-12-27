"""Exact frame metrics from raw per-frame present intervals in microseconds.

Rules: never average rates, never average per-second percentiles, never infer a tail from
one-second bins. FPS is frames divided by time. Percentiles are nearest rank (Hyndman-Fan
type 1), sorted index ceil(q*n)-1, the same index the repository checker uses
(.agents/skills/jaxe-performance/scripts/compare.py, `ordered[(permille*n - 1)//1000]`).
"""
from fractions import Fraction

BUDGETS_US = {"16.67": Fraction(1_000_000, 60), "11.11": Fraction(1_000_000, 90),
              "8.33": Fraction(1_000_000, 120)}
HITCH_US = {"h50": 50_000, "h100": 100_000, "h500": 500_000}
QUANTILES = {"p50": Fraction(1, 2), "p95": Fraction(95, 100), "p99": Fraction(99, 100),
             "p999": Fraction(999, 1000)}
# A frame counts as over a budget only when it exceeds it by more than this. Under a cap at
# the budget's own rate, pacing jitter puts half of all frames a few microseconds over, so
# without a tolerance "time above 16.67 ms" reads about 50 % on a perfectly paced run.
# 250 us is a predeclared estimate to calibrate against an A/A set.
BUDGET_TOLERANCE_US = 250
# A quantile is "supported" when at least this many samples lie at or beyond it.
MIN_TAIL_SUPPORT = 10


def nearest_rank(ordered, q):
    """Value at sorted index ceil(q*n)-1 with exact rational arithmetic."""
    n = len(ordered)
    if n == 0:
        raise ValueError("no samples")
    q = Fraction(q)
    if not 0 < q <= 1:
        raise ValueError("quantile outside (0, 1]")
    return ordered[(q.numerator * n - 1) // q.denominator]


def worst_share_fps(ordered, share):
    """'x% low' as the frame rate of the slowest ceil(share*n) frames: k / their summed time.

    This is the worst-frames average. It is a different statistic from the percentile low
    (1e6 / p99) and from the lowest one-second average, so each gets its own name.
    """
    n = len(ordered)
    k = -(-(Fraction(share).numerator * n) // Fraction(share).denominator)  # ceil
    k = max(1, k)
    worst = ordered[n - k:]
    return k * 1_000_000 / sum(worst)


def frame_metrics(intervals_us):
    """All scored statistics of one window. `intervals_us` are positive integers."""
    if not intervals_us:
        raise ValueError("no samples")
    if min(intervals_us) <= 0:
        raise ValueError("non-positive interval")
    ordered = sorted(intervals_us)
    n, total = len(ordered), sum(ordered)
    seconds = total / 1e6
    out = {"frames": n, "seconds": seconds, "mean_fps": n / seconds,
           "mean_ms": total / n / 1000, "max_ms": ordered[-1] / 1000}
    for name, q in QUANTILES.items():
        out[name + "_ms"] = nearest_rank(ordered, q) / 1000
        out[name + "_support"] = n - (q.numerator * n - 1) // q.denominator
    out["p99_fps"] = 1000 / out["p99_ms"]            # percentile low, frame weighted
    out["p999_fps"] = 1000 / out["p999_ms"]
    out["low1_avg_fps"] = worst_share_fps(ordered, Fraction(1, 100))
    out["low01_avg_fps"] = worst_share_fps(ordered, Fraction(1, 1000))
    for name, budget in BUDGETS_US.items():
        over = [t for t in ordered if t > budget + BUDGET_TOLERANCE_US]
        out[f"over_{name}_frames"] = len(over)
        out[f"over_{name}_time_s"] = sum(over) / 1e6                  # time spent in late frames
        out[f"over_{name}_excess_s"] = float(sum(t - budget for t in over)) / 1e6  # lateness itself
        out[f"over_{name}_time_pct"] = 100 * sum(over) / total
    for name, limit in HITCH_US.items():
        count = sum(t >= limit for t in ordered)
        out[name] = count
        out[name + "_per_min"] = count * 60 / seconds
    out["sparse"] = [name for name in QUANTILES if out[name + "_support"] < MIN_TAIL_SUPPORT]
    return out


def displayed_metrics(display_intervals_us, dropped):
    """Displayed cadence is reported beside, never mixed into, the present cadence."""
    out = frame_metrics(display_intervals_us)
    out["dropped_frames"] = dropped
    return out
