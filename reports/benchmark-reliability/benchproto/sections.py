"""Route sections by distance, so a window means the same place at 20 and at 50 m/s.

The built-in loop is 4,698.6 m (crates/jaxe-hle/src/benchfly.rs ROUTE). In fixed-time traversal
the fly computes distance = speed * time since the first route callback, so a distance maps to
an exact time offset. In fixed-step traversal distance = step * frame index, so it maps to an
exact frame index. Either way the window is declared in metres and then verified against the
recorded progress, never assumed from wall time.
"""
import math
from fractions import Fraction

ROUTE_M = 4698.6
# The 100 m lead-in replaces the checker's fixed 5 s trim (5 s * 20 m/s). At 50 m/s a 5 s trim
# would discard 250 m, so a time trim compares different places between the two speeds.
SECTIONS_M = {"full": (100.0, ROUTE_M), "city_600_1200": (600.0, 1200.0)}


def window_ms(section, lap_start_ms, speed_mps):
    a, b = section
    if not 0 <= a < b <= ROUTE_M + 1e-6 or speed_mps <= 0:
        raise ValueError("section outside the route")
    return lap_start_ms + 1000 * a / speed_mps, lap_start_ms + 1000 * b / speed_mps


def window_frames(section, step_m):
    a, b = section
    if step_m <= 0:
        raise ValueError("step must be positive")
    step = Fraction(step_m).limit_denominator(1_000_000)   # 1/3 m a frame is 20 m/s at 60 fps
    return math.ceil(Fraction(a) / step), math.floor(Fraction(b) / step)


def verify_progress(samples, speed_mps, lap_start_ms, tolerance_m=5.0):
    """`samples`: (unix_ms, travelled_m) pairs from the fly's progress file. Returns the worst
    disagreement between recorded distance and speed * elapsed. A mismatch beyond the
    tolerance means the window no longer names the intended place."""
    worst = 0.0
    for unix_ms, travelled in samples:
        expected = speed_mps * (unix_ms - lap_start_ms) / 1000
        worst = max(worst, abs(travelled - min(expected, ROUTE_M)))
    return worst, worst <= tolerance_m
