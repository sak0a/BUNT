"""Controls for direct key lookups and the optional differential corpus."""
from itertools import product
import unittest

import check


class KeyChecks(unittest.TestCase):
    def test_ten_bit_spacing_rejects_high_flags_and_wrong_peer(self):
        n = 32
        triangles = [(0, 3, 31), (16, 2, 1)]*(n//2)
        shared = [0]*n + check.pack(triangles, 10)
        self.assertEqual(shared[n], 3 << 10 | 31 << 20)
        self.assertEqual(check.pack([(1, 1, 3)], 10), [0])
        own = [list(v) for v in zip(*triangles)]
        peer = [[col[i ^ 1] for i in range(n)] for col in own]
        loads = [[n + (i ^ 1) for i in range(n)]] + own + peer
        check.check_reads(n, shared, loads, triangles, 10)
        for bit in (5, 9, 15, 19, 25, 29, 30, 31):
            damaged = shared.copy()
            damaged[n] |= 1 << bit
            with self.assertRaisesRegex(ValueError, 'unused packed bits'):
                check.check_reads(n, damaged, loads, triangles, 10)
        loads[4] = own[0]
        with self.assertRaisesRegex(ValueError, 'peer key'):
            check.check_reads(n, shared, loads, triangles, 10)

    def test_shared_key_inputs_require_the_actual_export_bitcast(self):
        exports = {'%10': 0, '%11': 1, 'z': 2, 'w': 3}
        code = [('bitcast', '%10', ('%1',)), ('bitcast', '%11', ('%2',)),
                ('position', 3, ('w',)), ('key_input', '%12', ('z',)),
                ('key_input', '%13', ('w',)), ('umax', '%14', ('%1', '%2')),
                ('store', None, ('%14', '%15'))]
        self.assertEqual(check.key_aliases(code, exports), {'%1': 0, '%2': 1})
        for index, wrong in ((0, ('uitofp', '%10', ('%1',))),
                             (1, ('bitcast', '%11', ('%1',))),
                             (5, ('umax', '%14', ('%1', '%3')))):
            bad = code.copy()
            bad[index] = wrong
            with self.assertRaisesRegex(ValueError, 'shared position'):
                check.key_aliases(bad, exports)

    def test_raw_guard_requires_one_matching_mask_and_detects_hidden_changes(self):
        # With bit 31 set, changing the low field can be invisible after culling.
        mask = str(check.signed(0xbe0f83e0))
        ops = [('and', '%4', ('%3', mask))]
        self.assertEqual(check.guard_source(ops, 32, 0), '%3')
        for wrong, n, edges in ((ops, 32, 1), (ops, 64, 0), (ops*2, 32, 0)):
            with self.assertRaisesRegex(ValueError, 'reject mask'):
                check.guard_source(wrong, n, edges)
        words = [(0x80000000 + 0x00401004*(i % 8)) for i in range(32)]
        check.verify_words(words, 0x80000000)
        words[-1] ^= 1
        with self.assertRaisesRegex(ValueError, 'before culling'):
            check.verify_words(words, 0x80000000)

    def test_replication_crosses_wave_boundaries_and_carries(self):
        word = 0xffffffff
        bases = [32*(i//32) + (i % 8)*4 for i in range(128)]
        values = [(word + i + (i << 10) + (i << 20)) & check.MASK for i in bases]
        check.verify_words(values, word)
        values[32] = values[0]
        with self.assertRaisesRegex(ValueError, 'before culling'):
            check.verify_words(values, word)

    def test_unsigned_intrinsics_preserve_high_bits_and_wrap(self):
        self.assertEqual(check.OPS['umax'](0xffffffff, 2), 0xffffffff)
        self.assertEqual(check.OPS['umad'](0xffffffff, 128, 129), 1)
        extract = check.OPS['ubfe']
        self.assertEqual(extract(7, 7, 0xffffd57f), 42)
        self.assertEqual(extract(8, 31, 0x80000000), 1)
        self.assertEqual(extract(1, 63, 0x80000000), 1)
        self.assertEqual(extract(32, 0, 0xffffffff), 0)

    def test_guard_inputs_cover_each_10_bit_field_under_all_flags(self):
        for n in (32, 64, 128):
            # Each distinct group base adds the same offset to all fields.
            words = {(word + (i | i << 10 | i << 20)) & check.MASK
                     for word in check.guard_words(n) for i in range(0, n, 4)}
            for flags, corner, value in product(range(4), range(3), range(1024)):
                base = value % n & ~3
                tri = [base, base+1, base+2]
                tri[corner] = value
                self.assertIn((flags << 30) | tri[0] | tri[1] << 10 | tri[2] << 20, words)

    def test_repeated_corner_only_permits_whole_tuple_or_zero_for_owner(self):
        n = 32
        shared = [0]*(2*n)
        final = [(1, 1, 2)]*n
        loads = [[n+(i ^ 1) for i in range(n)]] + [[0]*n for _ in range(6)]
        check.check_reads(n, shared, loads, final)
        loads[1:4] = [[x]*n for x in final[0]]
        check.check_reads(n, shared, loads, final)
        for col, value, reason in ((1, 0, 'own'), (4, 1, 'peer'), (2, n, 'outside')):
            damaged = [a.copy() for a in loads]
            damaged[col][0] = value
            with self.assertRaisesRegex(ValueError, reason):
                check.check_reads(n, shared, damaged, final)
        shared[n] = 1 << 21
        with self.assertRaisesRegex(ValueError, 'unused packed bits'):
            check.check_reads(n, shared, loads, final)

    def test_all_ordered_depth_pairs_and_table_bins(self):
        pairs = set()
        samples = set()
        for positions in check.clip_pairs():
            samples.update(map(tuple, positions))
            a, b = ({check.exact_key(p) for p in side}
                    for side in (positions[:4], positions[4:]))
            if len(a) == len(b) == 1 and 0 not in a | b:
                pairs.add((a.pop(), b.pop()))
        grid = {check.bits(k/16) for k in range(1, 17)}
        self.assertEqual(pairs, set(product(grid, repeat=2)))
        for w, row in product((1, 2, 4, 8), range(33)):
            z = check.bits(w/16) + (row << 20)
            point = (0, 0, z, check.bits(w))
            self.assertIn(point, samples)
            expected = check.bits(1/16) + (row << 20)
            self.assertEqual(check.exact_key(point), expected if expected in grid else 0)
