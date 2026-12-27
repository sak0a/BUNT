"""The arithmetic behind the route cuts, and the two readers for a tester's own files."""
import importlib.util
import math
from pathlib import Path
import random
import tempfile
import unittest

import cuts

ROOT = cuts.ROOT


def checker():
    spec = importlib.util.spec_from_file_location(
        "jaxe_compare", ROOT / ".agents/skills/jaxe-performance/scripts/compare.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run_folder(folder, extra):
    """Two 240 s laps of 4,800 m. `extra(lap, metres)` adds to a frame's 20 ms."""
    start, at, frame, lines, logged = 1_800_000_000_000, -1_000_000, 0, ["unix_ms,present_us"], []
    row, began = [], at
    while at < 481_000_000:
        lap, metres = (1, at * 20e-6) if at < 240_000_000 else (2, at * 20e-6 - 4800)
        us = 20_000 + (frame * 37) % 101 + extra(lap, metres)
        at, frame = at + us, frame + 1
        row.append(us)
        if at - began >= 1_000_000:
            lines.append(f"{start + round(at / 1000)},{' '.join(map(str, row))}")
            row, began = [], at
    Path(folder, "perf.csv").write_text("\n".join(lines) + "\n")
    unix = start / 1000
    Path(folder, "tp-log.txt").write_text(
        "route: 6 points, 4800.0 m a lap, 2 laps, speed=20, up 6 m\n"
        f"lap 1 start unix={unix:.3f} utc=x\nlap 1 end unix={unix + 240:.3f} utc=x\n"
        f"lap 2 start unix={unix + 240:.3f} utc=x\nlap 2 end unix={unix + 480:.3f} utc=x (finished)\n")


class Cuts(unittest.TestCase):
    def test_nearest_rank_matches_the_checker(self):
        rng = random.Random(1)
        compare = checker()
        for n in (1000, 1001, 1099, 1100, 4321):
            values = [rng.randint(60_000, 90_000) for _ in range(n)]
            self.assertEqual(cuts.p99(values) / 1000, compare.metrics(values)["p99_ms"])
        # A 200 m bin lasts ten seconds at the default speed. The checker gives no tail for that little.
        with self.assertRaisesRegex(ValueError, "60 seconds and 1000 intervals"):
            compare.metrics([20_000] * 600)
        self.assertEqual([cuts.nth(n, 990) for n in (300, 600, 1200)], [4, 7, 13])

    def test_one_lap_cannot_tell_place_from_first_crossing(self):
        self.assertEqual(cuts.dashboard("place"), cuts.dashboard("first"))
        self.assertEqual(cuts.drive("place", 1), cuts.drive("first", 1))
        place, first = cuts.drive("place", 2), cuts.drive("first", 2)
        self.assertNotEqual(place[2, 21], first[2, 21])
        self.assertEqual({b for b in range(24) if place[2, b] != first[2, b]}, {21})

    def test_the_mean_can_fall_while_p99_rises(self):
        for n in (300, 600, 1200):
            k, limit = cuts.opposite(n)
            before = [1000] * n
            for rise, lower in ((int(limit) - 1, True), (int(limit) + 2, False)):
                after = [1000 - 1] * (n - k) + [1000 + rise] * k
                self.assertEqual(sum(after) < sum(before), lower)
                self.assertEqual(cuts.p99(after) - cuts.p99(before), rise)
            # One slow frame fewer and P99 follows the mean instead.
            self.assertEqual(cuts.p99([999] * (n - k + 1) + [2000] * (k - 1)), 999)

    def test_which_drives_separate_the_causes(self):
        got = {name: cells for name, *cells in cuts.table()}
        for name in cuts.DESIGNS:
            if name.startswith("1 lap"):
                self.assertEqual(got[name], ["neither"] * 3)
        self.assertEqual(got["2 laps"], ["place and first", "first", "neither"])
        self.assertEqual(got["3 laps"], ["place and first", "place and first", "neither"])
        self.assertEqual(got["3 laps, second run reversed"][2], "neither")
        self.assertEqual(got["2 laps, second run started a bin further on"], ["place and first"] * 3)
        # A second start is not enough by itself. Half a lap away it compares each place with one other only.
        self.assertEqual(got["3 laps, second run started half a lap on"], ["place and first", "place and first", "neither"])

    def test_which_shifts_separate_a_cut(self):
        lap, both = 12 * cuts.BIN, lambda s: [(0, 1, 2), (s, 1, 2)]
        for shift in range(1, 12):
            for apart in range(1, 12):
                reach = cuts.chain(shift * cuts.BIN, apart * cuts.BIN, lap) is not None
                self.assertEqual(reach, apart % math.gcd(shift, 12) == 0, (shift, apart))
            for apart in (1, 2, 3, 6):
                reach = cuts.chain(shift * cuts.BIN, apart * cuts.BIN, lap) is not None
                for question in ("place", "first"):
                    self.assertEqual(cuts.separable(both(shift), "any", question, 12, apart), reach, (shift, apart))

    def test_the_shifted_route_is_the_default_route(self):
        points = cuts.default_route()
        along, lap = cuts.corners(points)
        self.assertEqual((len(points), round(lap, 1)), (6, 4698.6))  # as benchfly.rs states it
        # One bin works on this lap although the lap is no whole number of bins. No waypoint and no half lap does.
        far = [abs(a[0] - b[0]) for a, b in cuts.CUTS]
        self.assertEqual([cuts.chain(200, d, lap) for d in far], [14, 12, 1, 1])
        self.assertEqual([cuts.chain(lap / 2, d, lap) for d in far], [None] * 4)
        for start in along[1:]:
            self.assertIn(None, [cuts.chain(start, d, lap) for d in far])
        moved = cuts.shifted(points, 200)
        self.assertEqual((moved[1:6], moved[6]), (points[1:], points[0]))
        self.assertAlmostEqual(math.dist(points[0], moved[0]), 200, delta=0.01)
        self.assertAlmostEqual(cuts.corners(moved)[1], lap, delta=0.01)
        self.assertEqual(cuts.shifted(points, along[2])[0], points[2])
        self.assertEqual(len(cuts.shifted(points, along[2])), 6)
        file = [x for x in cuts.route_file(200).splitlines() if not x.startswith("#")]
        self.assertEqual([len(x.split()) for x in file], [3] * 7)

    def test_reads_the_cuts_lap_by_lap(self):
        slow = lambda lap, metres: 4000 if 4200 <= metres < 4400 and lap == 1 else 0
        with tempfile.TemporaryDirectory() as folder:
            run_folder(folder, slow)
            got = {(tuple(r["cut"]), r["lap"]): r for r in cuts.laps_by_cut(folder)}
            shifted = {(tuple(r["cut"]), r["lap"]): r for r in cuts.laps_by_cut(folder, start_m=200)}
        pair = "4200-4400 m", "4400-4600 m"
        self.assertEqual(len(got), 8)
        self.assertTrue(got[pair, 1]["first_crossing_in_process"])
        self.assertGreater(got[pair, 1]["mean_ms"][0], got[pair, 1]["mean_ms"][1] + 3)
        self.assertAlmostEqual(*got[pair, 2]["mean_ms"], delta=0.1)
        # The same drive read from a start 200 m further on places the cost in the next bin.
        self.assertGreater(shifted[pair, 1]["mean_ms"][1], shifted[pair, 1]["mean_ms"][0] + 3)

    def test_ranks_need_named_columns_and_print_no_value(self):
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder, "routes.csv")
            file.write_text("a,b,x,arm\n4200,4400,7,one\n4400,4600,9,one\n4200,4400,8,two\n4400,4600,8,two\n")
            got = cuts.ranks(file, "a", "b", "x", "arm")
            self.assertEqual(got["4200-4400 m against 4400-4600 m"], {"second higher": ["one"], "equal": ["two"]})
            self.assertEqual(got["200-400 m against 3000-3200 m"], {"missing": ["one", "two"]})
            with self.assertRaisesRegex(ValueError, "no column start. The file has: a, b, x, arm"):
                cuts.ranks(file, "start", "b", "x")
            with self.assertRaisesRegex(ValueError, "repeated bin"):
                cuts.ranks(file, "a", "b", "x")


if __name__ == "__main__":
    unittest.main()
