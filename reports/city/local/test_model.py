"""Consumer checks independent of the mesh shader's ping-pong implementation."""
from itertools import groupby, product
import unittest

from model import depth, geometry, order, permute


def winner(ids, depths, mask, prior, reverse, inclusive):
    # A single D32 sample with depth values in exact sixteenths.
    owner = writes = 0
    for token in ids:
        if not mask & (1 << (token - 1)):
            continue
        z = depths[token - 1]
        if (z > prior if reverse else z < prior) or (inclusive and z == prior):
            owner, prior, writes = token, z, writes + 1
    return (owner, prior), writes


class LocalOrder(unittest.TestCase):
    def test_each_scene_and_direction(self):
        for reverse in (False, True):
            for scene in range(9):
                vertices, triangles = geometry(scene, reverse)
                invalid = [i+1 for i, t in enumerate(triangles) if depth(vertices, t) is None]
                self.assertEqual(invalid, [] if scene < 3 else [2 if scene == 4 else 3])
                full = [2, 1, 3, 8, 7, 6, 5, 4]
                if scene == 0:
                    full = list(range(8, 0, -1))
                elif scene in (1, 2):
                    full = list(range(1, 9))
                elif scene == 4:
                    full = [1, 2, 8, 7, 6, 5, 4, 3]
                self.assertEqual(order(scene, 8, reverse), full)
                self.assertEqual(order(scene, 0, reverse), list(range(1, 9)))
            self.assertEqual(order(0, 1, reverse), [2, 1, 4, 3, 6, 5, 8, 7])

    def test_exhaustive_stable_runs(self):
        # Exhaust the ternary alphabet. Unknowns may neither move nor be crossed.
        for keys in product((None, 3, 13), repeat=8):
            for reverse in (False, True):
                expected = []
                for invalid, run in groupby(range(1, 9), lambda i: keys[i - 1] is None):
                    expected.extend(run if invalid else sorted(
                        run, key=lambda i: keys[i - 1], reverse=reverse))
                self.assertEqual(permute(keys, 8, reverse), expected)

    def test_all_masks_and_incoming_depth(self):
        for reverse, inclusive in product((False, True), repeat=2):
            for keys in ([14, 13, 12, 11, 10, 9, 8, 7], [8] * 8,
                         [12, 4, None, 9, 2, 2, 7, 4]):
                # An unknown primitive can still draw and tie with a known one.
                depths = [4 if z is None else z for z in keys]
                schedules = [permute(keys, p, reverse) for p in range(9)]
                for mask, prior in product(range(256), (0, 8, 16)):
                    args = depths, mask, prior, reverse, inclusive
                    expected, writes = winner(schedules[0], *args)
                    for ids in schedules[1:]:
                        actual, count = winner(ids, *args)
                        self.assertEqual(expected, actual)
                        self.assertLessEqual(count, writes)

    def test_stress_and_wrong_tie_order(self):
        for reverse, inclusive in product((False, True), repeat=2):
            args = 255, 0 if reverse else 16, reverse, inclusive
            depths = [2 + i if reverse else 14 - i for i in range(8)]
            writes = [winner(order(0, p, reverse), depths, *args)[1] for p in (0, 1, 8)]
            self.assertEqual(writes, [8, 4, 1])
            # The raster harness clears to the depth of the first layer.
            clear = 255, depths[0], reverse, inclusive
            writes = [winner(order(0, p, reverse), depths, *clear)[1] for p in (0, 1, 8)]
            self.assertEqual(writes, [8 if inclusive else 7, 4, 1])
            ids = list(range(1, 9))
            self.assertNotEqual(winner(ids, [8] * 8, *args)[0],
                                winner(ids[::-1], [8] * 8, *args)[0])


if __name__ == '__main__':
    unittest.main()
