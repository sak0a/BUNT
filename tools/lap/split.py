#!/usr/bin/env python3
"""Parts the draws of two laps with JAXE_CARD_TIMES=1 JAXE_CARD_TIMES_ALL=1 into work by the vertex and work by the pixel.

  python3 -I split.py LAP_720.txt LAP_1440.txt

Each file has the line(s) "the card's time by what ran (JAXE_CARD_TIMES) ..." of one lap. The last one counts.
Between 1280x720 and 2560x1440 the pixels grow four times and the mesh work stays. So of a kind that takes a at 720p and b
at 1440p, (4a - b) / 3 is mesh work and 4 (b - a) / 3 are pixels, both at 1440p. The card's clock may differ between the
laps: work that does not hang on the size says by how much, and a is brought to the clock of b first.
"""
import re
import statistics
import sys

# Work of one size at any resolution: caches of light in the world, the structures of the rays, the culling's start.
SAME = ("9938c251", "8cb27ccf", "a53a7977", "BLAS build", "TLAS build", "BLAS refit")
LIGHT = ("25ebc920", "1d7b3021", "23f70fe3", "72c739b6")
CULL = ("3b471c12", "764ca63d", "4fb41636", "17af15c4", "epthPyramid", "Cull")
ROW = re.compile(r"^(.*?)\s+(\d+\.\d+) \((\d+\.\d+), (\d+\.\d+)\)$")


def read(path):
    text = [l for l in open(path, encoding="utf-8", errors="replace") if "the card's time by what ran" in l]
    if not text:
        sys.exit(f"{path}: no line of JAXE_CARD_TIMES")
    line = text[-1].rstrip("\n")
    body = line.split("the longest stretch in ms): ", 1)[1].split("; the draws of all pipelines", 1)[0]
    rows = {}
    for part in body.split("; "):
        m = ROW.match(part.strip())
        if m:
            name, ms, n = m[1].strip(), float(m[2]), float(m[3])
            old = rows.get(name, (0.0, 0.0))
            rows[name] = (old[0] + ms, old[1] + n)
    return rows


def main(low, high):
    a, b = read(low), read(high)
    if len(b) < 100:
        print(f"only {len(b)} kinds: was JAXE_CARD_TIMES_ALL=1 set?")
    steady = [b[k][0] / a[k][0] for k in b if k in a and a[k][0] > 0.03 and any(s in k for s in SAME) and "draws" not in k]
    clock = statistics.median(steady) if steady else 1.0
    print(f"clock: what does not hang on the size takes {clock:.3f} times as long at 1440p ({len(steady)} kinds)")
    draws = {k for k in a.keys() | b.keys() if k.startswith("draws")}
    got = []
    for k in draws:
        (x, nx), (y, ny) = a.get(k, (0, 0)), b.get(k, (0, 0))
        x *= clock
        got.append((k, x, y, (4 * x - y) / 3, 4 * (y - x) / 3, ny or nx))
    total = lambda of, i: sum(g[i] for g in got if of(g))
    alone = lambda g: " + " not in g[0]
    for what, of in [
        ("all draws", lambda g: True),
        ("  without a pixel program (shadows, depth)", alone),
        ("  with one", lambda g: not alone(g)),
        ("  the tiled lighting", lambda g: any(h in g[0] for h in LIGHT)),
        ("  kinds from 0.05 ms", lambda g: g[2] >= 0.05),
        ("  smaller kinds", lambda g: g[2] < 0.05),
    ]:
        n = sum(1 for g in got if of(g))
        print(f"{what:45} {n:5} kinds  {total(of, 2):6.2f} ms at 1440p: {total(of, 3):6.2f} by the vertex, {total(of, 4):6.2f} by the pixel,"
              f" {sum(g[5] for g in got if of(g)):7.0f} stretches")
    small = sorted(1000 * g[2] / g[5] for g in got if g[5] >= 0.5 and g[2] > 0)
    if small:
        floor = small[len(small) // 10]
        print(f"a stretch of draws of one kind: {floor:.2f} us for the cheapest tenth, {statistics.median(small):.2f} in the middle. All stretches"
              f" at the cheapest: {floor * sum(g[5] for g in got) / 1000:.2f} ms (the price of a change, with the mark's own)")
    print(f"culling on the card: {sum(v[0] for k, v in b.items() if any(c in k for c in CULL)):.2f} ms at 1440p, the lamps' "
          f"{sum(v[0] for k, v in b.items() if '764ca63d' in k):.3f}")
    print("most work by the vertex, ms at 1440p (by the pixel, stretches):")
    for k, _, y, m, p, n in sorted(got, key=lambda g: -g[3])[:20]:
        print(f"  {m:.3f} ({p:.3f}, {n:.0f})  {k}")


if __name__ == "__main__":
    main(*sys.argv[1:3])
