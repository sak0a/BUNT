"""Reject unusable timings, stale rows and incomplete plane checks."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('setup_run', Path(__file__).with_name('run.py'))
setup = importlib.util.module_from_spec(spec)
spec.loader.exec_module(setup)


class Timings(unittest.TestCase):
    def setUp(self):
        self.limits = '9 11 2 0.5 512 1024 100 396'
        arms = ['d32', 'resident', 'seed', 'bridge', 'bridge_seed']
        self.rows = [setup.HEADER]
        for b in range(3):
            order = arms[b:] + arms[:b]
            for j, name in enumerate(order + order[::-1]):
                t = 100000 * len(self.rows)
                # Components in ticks, large marker must be absent from setup.
                x = t + (2000 if b == 0 else b*10)
                d = 198 if name.startswith('bridge') else 99
                s = 0 if name == 'd32' else 99
                self.rows.append(f'{b},{j},{name},{t},{x},{x+40},{x+8040},{x+8100},{d},{s}')

    def report(self):
        return setup.verify(self.limits, '\n'.join(self.rows))

    def test_skip_warmup_and_marker(self):
        result = self.report()
        self.assertEqual((result['median_ns'], result['p95_ns'], result['observations']), (58, 60, 4))
        for arm in result['arms'].values():
            self.assertEqual(arm['marker']['median_ns'], 4000)
            self.assertEqual(arm['total']['p95_ns'], 4060)
            self.assertEqual(arm['depth_out']['median_ns'], 30)

    def test_bad_rows(self):
        for column, value, reason in [(2, 'seed', 'event order'), (3, '0', 'invalid clock'),
                                      (4, '0', 'invalid clock'), (7, str(1 << 64), 'invalid clock'),
                                      (8, '0', 'plane checks'), (9, '0', 'plane checks')]:
            cells = self.rows[2].split(',')
            cells[column] = value
            old = self.rows[2]
            self.rows[2] = ','.join(cells)
            with self.assertRaisesRegex(ValueError, reason):
                self.report()
            self.rows[2] = old

    def test_bad_metadata(self):
        for period in ('-1', '0', 'inf', 'nan'):
            self.limits = f'9 11 2 {period} 512 1024 100 396'
            with self.assertRaisesRegex(ValueError, 'timestamp'):
                self.report()

    def test_order_and_truncation(self):
        self.rows[-2], self.rows[-1] = self.rows[-1], self.rows[-2]
        with self.assertRaisesRegex(ValueError, 'event order'):
            self.report()
        self.rows.pop()
        with self.assertRaisesRegex(ValueError, 'incomplete sweep'):
            self.report()


class Payback(unittest.TestCase):
    def test_setup_can_reverse_a_draw_saving(self):
        from intervals import compare
        original = [0, 1, 2, 102, 103]
        cheap = [0, 6, 12, 72, 83]
        costly = [0, 30, 50, 110, 150]
        blocks = compare([original, cheap, cheap, original, original, costly, costly, original])
        self.assertEqual(blocks[0]['draw_saved_ns'], 40)
        self.assertEqual(blocks[0]['setup_premium_ns'], 20)
        self.assertEqual(blocks[0]['net_saved_ns'], 20)
        self.assertEqual(blocks[1]['draw_saved_ns'], 40)
        self.assertEqual(blocks[1]['net_saved_ns'], -47)
        for bad in ([original]*7, [original]*7+[[0, 1, 1, 2, 3]]):
            with self.assertRaises(ValueError):
                compare(bad)


if __name__ == '__main__':
    unittest.main()
