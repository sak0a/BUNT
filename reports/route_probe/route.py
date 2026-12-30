"""Compile a short, diagnostic-only BUNT street loop. Never starts the game."""

import argparse
import ast
from bisect import bisect_right
from decimal import Decimal, ROUND_HALF_UP, localcontext
import hashlib
import json
import math
from pathlib import Path
import struct


SOURCE = Path(__file__).resolve().parents[2] / "crates/jaxe-hle/src"
# The upstream commit whose drive sources were reviewed. The waypoints, the default camera path and its
# route_blake3 are those of 703aff4925589195a9a1145e29b9709be2002028, the earlier pin. The scene is not:
# since b938e64e the drive clears police activity, so check drive_setup in window.py before comparing laps.
COMMIT = "cc4f2b30fe2cff7ab272d50219f9ddfd993d96a8"
PINS = {
    "benchfly.rs": "cacf8bfe8a52af51150609c0994a00ab8ff6b6df3ac1b49e5423a6ce32adb606",
    "benchfly/camera.rs": "cb570b5c74651ac62a5791eb4415cf5a816ae00e33daf15a7c7e9dab1472d96e",
}
SPEED = 20
UP = 6
# The first-use diagnostic retains the complete original approach to 280 m.
PRESETS = {"city": (600, 1200, 100, 100), "quiet": (3000, 3600, 100, 100),
           "first-use": (240, 320, 240, 100)}


def source(name):
    data = (SOURCE / name).read_bytes().replace(b"\r\n", b"\n")
    if hashlib.sha256(data).hexdigest() != PINS[name]:
        raise ValueError(f"{name} changed since {COMMIT}, review the route and camera first")
    return data.decode()


def f32(n):
    return struct.unpack("<f", struct.pack("<f", n))[0]


def coordinate(n):
    """Rust Display for the f32 coordinates in the fly line, including decimal ties."""
    with localcontext() as ctx:
        ctx.rounding = ROUND_HALF_UP
        value = Decimal.from_float(n)
        for ctx.prec in range(1, 10):
            rounded = +value
            if f32(float(rounded)) == n:
                return format(rounded, "f")
    raise ValueError("coordinate does not round-trip as f32")


def distances(points):
    along = [0.0]
    for a, b in zip(points, points[1:]):
        x, y, z = (p - q for p, q in zip(a, b))
        along.append(along[-1] + math.sqrt(x * x + y * y + z * z))
    return along


def original():
    text = source("benchfly.rs")
    source("benchfly/camera.rs")
    start = text.index(" = [", text.index("const ROUTE:")) + 3
    raw = ast.literal_eval(text[start:text.index(";", start)])
    points = [tuple(map(f32, p)) for p in raw]
    return points + [points[0]]


def build(start_m=600.0, end_m=1200.0, approach_m=100.0, departure_m=100.0):
    """Return a manifest and strict XYZ text. All distances follow the 3D polyline."""
    args = (start_m, end_m, approach_m, departure_m)
    if any(type(n) is not int and (type(n) is not float or not math.isfinite(n)) for n in args):
        raise ValueError("distances must be finite numbers")
    full = original()
    along = distances(full)
    lap = along[-1]
    if not 0 <= start_m < end_m <= lap:
        raise ValueError(f"core must fit inside the original lap of {lap:.3f} m")
    # Pose::at takes the chord at +/- min(lap / 16, 12) m. Keep that
    # sample interval clear of the seam with a metre to spare.
    if min(approach_m, departure_m) < 13:
        raise ValueError("camera yaw requires at least 13 m on each side")
    core = end_m - start_m
    if max(approach_m, departure_m) >= lap or approach_m + core + departure_m >= lap:
        raise ValueError("outbound distance with margins must be shorter than a full lap")
    if (approach_m + core) / SPEED <= approach_m / SPEED:
        raise ValueError("core too short to produce distinct offsets")
    first, last = start_m - approach_m, end_m + departure_m

    def at(m):
        m %= lap
        i = min(bisect_right(along, m) - 1, len(full) - 2)
        t = (m - along[i]) / (along[i + 1] - along[i])
        return tuple(f32(a + (b - a) * t) for a, b in zip(full[i], full[i + 1]))

    # A margin can cross the source lap seam. Include each interior
    # corner once. A straight cut still needs three street points.
    interior = [
        point
        for cycle in (-lap, 0, lap)
        for d, point in zip(along[:-1], full[:-1])
        if first < cycle + d < last
    ]
    points = [at(first), *(interior or [at((first + last) / 2)]), at(last)]
    short = distances(points + [points[0]])
    if any(b - a < 0.101 for a, b in zip(short, short[1:])):
        raise ValueError("a cut is too close to a waypoint or the seam, adjust margins")
    length = short[-1]
    if length < 192:
        raise ValueError("closed route must be at least 192 m to retain 12 m yaw smoothing")
    lines = [" ".join(map(coordinate, p)) for p in points]
    text = "\n".join(lines) + "\n"
    return {
        "schema": "bunt-route-v1",
        "source_commit": COMMIT,
        "source_sha256": dict(PINS),
        "route_sha256": hashlib.sha256(text.encode("ascii")).hexdigest(),
        "fly_args": f"{' '.join(lines)} speed={SPEED} up={UP} laps=1 loop",
        "point_count": len(points),
        "speed_mps": SPEED,
        "up_m": UP,
        "start_m": start_m,
        "end_m": end_m,
        "approach_m": approach_m,
        "departure_m": departure_m,
        "source_length_m": lap,
        "source_lap_s": lap / SPEED,
        "length_m": length,
        "closure_m": length - short[-2],
        "lap_s": length / SPEED,
        "core_start_s": approach_m / SPEED,
        "core_end_s": (approach_m + core) / SPEED,
        "capture_points": [
            {"fraction": f, "lap_s": (approach_m + f * core) / SPEED, "source_m": start_m + f * core}
            for f in (0.25, 0.5, 0.75)
        ],
    }, text


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="new directory for route.txt and manifest.json")
    parser.add_argument("--preset", choices=PRESETS)
    parser.add_argument("--start-m", type=float)
    parser.add_argument("--end-m", type=float)
    parser.add_argument("--approach-m", type=float)
    parser.add_argument("--departure-m", type=float)
    args = parser.parse_args()
    try:
        values = (args.start_m, args.end_m, args.approach_m, args.departure_m)
        if args.preset and any(v is not None for v in values):
            raise ValueError("use a preset or explicit distances")
        defaults = PRESETS[args.preset or "city"]
        plan, text = build(*(d if v is None else v for d, v in zip(defaults, values)))
        args.out.mkdir(parents=True, exist_ok=False)
        (args.out / "route.txt").write_bytes(text.encode("ascii"))
        (args.out / "manifest.json").write_bytes((json.dumps(plan, indent=2) + "\n").encode())
    except (OSError, ValueError) as err:
        parser.error(str(err))
    print(f"Diagnostic only. Planned {plan['lap_s']:.3f} s including return, "
          f"core [{plan['core_start_s']:.3f}, {plan['core_end_s']:.3f}) s from lap start.")


if __name__ == "__main__":
    main()
