"""Puts a burst of the lamp recorder (JAXE_LAMP_TRACE_DIR, Shift+2) into numbers: how much each lamp's light jumps from
one frame to the next, in the scene, in the glow as the title made it ("before"), in the glow as it is used and on the
screen.

    python tools/lamp_trace.py <lamps-... folder> [<another>] [--lamps 4] [--json]

The brightest lamps of the first frame are found and followed as the viewer (tools/lamp-trace.html) follows one that
was clicked. For each stage: the mean, the usual step between neighbouring frames and the largest one in percent, and
how far a frame is from the mean of the nine about it (rms, percent). A lamp that stands still and does not pulse has
steps near nought. Frames that are missing end a run: nothing is made up between them.
"""
import argparse
import json
import math
import re
import struct
from pathlib import Path

WIDTH, HEIGHT = 1024, 320
NAME = re.compile(r"(\d+)-(source|before|bloom|screen)-(\d+)-(\d+)x(\d+)\.bin$")
STAGES = ("source", "before", "bloom", "screen")
MARGIN = 15


def small(bits, mantissa):
    exponent, rest = bits >> mantissa, (bits & ((1 << mantissa) - 1)) / (1 << mantissa)
    if exponent == 31:
        return 0.0
    return (1 + rest) * 2.0 ** (exponent - 15) if exponent else rest * 2.0**-14


class Image:
    """A crop of one stage. Texels are read as they are asked for."""

    def __init__(self, path, fmt, size):
        self.data, self.fmt, self.size = path.read_bytes(), fmt, size
        self.width = WIDTH if fmt in (10, 28, 67) else WIDTH // 2
        self.height = HEIGHT if fmt in (10, 28, 67) else HEIGHT // 2
        want = self.width * self.height * (8 if fmt == 10 else 4)
        if fmt not in (10, 26, 28, 67) or len(self.data) != want:
            raise ValueError(f"{path.name}: {len(self.data)} bytes of format {fmt}")

    def light(self, x, y):
        at = y * self.width + x
        if self.fmt == 10:
            r, g, b = (0.0 if h & 0x8000 else small(h, 10) for h in struct.unpack_from("<3H", self.data, 8 * at))
        else:
            word = struct.unpack_from("<I", self.data, 4 * at)[0]
            if self.fmt == 28:
                r, g, b = word & 255, word >> 8 & 255, word >> 16 & 255
            elif self.fmt == 67:
                scale = 2.0 ** ((word >> 27) - 24)
                r, g, b = ((word >> s & 511) * scale for s in (0, 9, 18))
            else:
                r, g, b = small(word & 2047, 6), small(word >> 11 & 2047, 6), small(word >> 22, 5)
        return 0.2126 * r + 0.7152 * g + 0.0722 * b


def origin(size, crop, vertical):
    """Where a full-size crop begins in its picture (lamp_trace.rs, region)."""
    half = size // 2
    return 2 * (half // 2 - half // 12 - crop // 4) if vertical else 2 * ((half - crop // 2) // 2)


def project(at, source, screen):
    """A place of the source's crop in the screen's, whose pictures may differ in size."""
    out = []
    for q, n, m, crop, vertical in zip(at, source, screen, (WIDTH, HEIGHT), (False, True)):
        out.append(round((q + origin(n, crop, vertical) + 0.5) * m / n - 0.5 - origin(m, crop, vertical)))
    return out


def lamps(image, most):
    """The brightest places of a scene, apart from each other."""
    found = []
    bright = [(image.light(x, y), x, y) for y in range(MARGIN, HEIGHT - MARGIN, 2) for x in range(MARGIN, WIDTH - MARGIN, 2)]
    for light, x, y in sorted(bright, reverse=True)[:4000]:
        if light < 1 or len(found) == most:
            break
        if all((x - u) ** 2 + (y - v) ** 2 > 32**2 for u, v in found):
            found.append((x, y))
    return found


def follow(image, at):
    """Where the lamp that was `at` is now."""
    peak, best = 0.0, None
    for k in range(-9, 10):
        for i in range(-9, 10):
            x, y = at[0] + i, at[1] + k
            if MARGIN <= x < WIDTH - MARGIN and MARGIN <= y < HEIGHT - MARGIN:
                score = image.light(x, y) / (1 + 0.07 * (i * i + k * k))
                if score > peak:
                    peak, best = score, (x, y)
    return best if peak >= 1 else None


def measure(stage, image, at, source):
    if stage == "source":
        return max(image.light(at[0] + i, at[1] + k) for i in range(-2, 3) for k in range(-2, 3))
    if stage != "screen":
        return sum(image.light((at[0] >> 1) + i, (at[1] >> 1) + k) for i in range(-3, 4) for k in range(-3, 4))
    x, y = project(at, source.size, image.size)
    if not (MARGIN <= x < WIDTH - MARGIN and MARGIN <= y < HEIGHT - MARGIN):
        return None
    ring = [image.light(x + i, y + k) for i in range(-14, 15) for k in range(-14, 15) if 81 <= i * i + k * k < 225]
    return sum(ring) / len(ring)


def steadiness(values):
    """Of one stage's values, None where there is none."""
    runs, run = [], []
    for v in [*values, None]:
        if v is not None and v > 0:
            run.append(v)
        elif run:
            runs.append(run)
            run = []
    steps = sorted(abs(math.log(b / a)) for r in runs for a, b in zip(r, r[1:]))
    off = [(r[i] / (sum(r[i - 4 : i + 5]) / 9) - 1) ** 2 for r in runs for i in range(4, len(r) - 4)]
    if not steps:
        return None
    seen = [v for r in runs for v in r]
    percent = lambda log: round(100 * (math.exp(log) - 1), 2)
    return {
        "frames": len(seen),
        "mean": round(sum(seen) / len(seen), 4),
        "usual_step": percent(steps[len(steps) // 2]),
        "largest_step": percent(steps[-1]),
        "off_the_mean": round(100 * math.sqrt(sum(off) / len(off)), 2) if off else None,
    }


def burst(folder, most):
    files = {}
    for path in sorted(Path(folder).iterdir()):
        m = NAME.match(path.name)
        if m:
            files.setdefault(int(m[1]), {})[m[2]] = (path, int(m[3]), (int(m[4]), int(m[5])))
    frames = [n for n in sorted(files) if "source" in files[n]]
    if not frames:
        raise SystemExit(f"{folder}: no frame of the recorder's")
    places, tracks = None, []
    for n, last in zip(frames, [None, *frames]):
        images = {stage: Image(*of) for stage, of in files[n].items()}
        source = images["source"]
        if places is None:
            places = lamps(source, most)
            tracks = [{s: [] for s in STAGES} | {"at": p} for p in places]
        for i, track in enumerate(tracks):
            if last is not None and n != last + 1:
                for s in STAGES:
                    track[s].append(None)
            places[i] = places[i] and follow(source, places[i])
            for s in STAGES:
                track[s].append(measure(s, images[s], places[i], source) if places[i] and s in images else None)
    return {
        "folder": str(folder),
        "frames": len(frames),
        "lamps": [{"at": t["at"]} | {s: steadiness(t[s]) for s in STAGES} for t in tracks],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folders", nargs="+")
    parser.add_argument("--lamps", type=int, default=4)
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    found = [burst(f, args.lamps) for f in args.folders]
    if args.json:
        print(json.dumps(found, indent=1))
        return
    for b in found:
        print(f"{b['folder']}: {b['frames']} frames")
        for lamp in b["lamps"]:
            print(f"  lamp at {lamp['at'][0]}, {lamp['at'][1]} of the crop")
            for s in STAGES:
                if v := lamp[s]:
                    print(f"    {s:7} mean {v['mean']:<12} usual step {v['usual_step']:6} %  largest {v['largest_step']:7} %  "
                          f"off the mean of nine {v['off_the_mean']} %  ({v['frames']} frames)")


if __name__ == "__main__":
    main()
