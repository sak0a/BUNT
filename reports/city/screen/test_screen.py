import io
import struct
import unittest

import screen

TAG = b"VICPSOS1"
TREES = (0x8f690b0f5dbbce02, 0x271a87c54ac648a5)
WATER = (0x9bfc2a16c35cb95b, 0x6590393ed93ff071)
ALT = (WATER[0], 0x8a5351822b1a4929)


def words(*nums):
    return struct.pack("<" + "I"*len(nums), *nums)


def item(kind, data):
    return words(kind, len(data)) + data


def body(pair=TREES, state=b"", flag=1):
    return struct.pack("<BBQBQB", 2, 7, pair[0], 1, pair[1], flag) + state


def framed(data):
    return words(len(data)) + data


def query(*bodies):
    return screen.inspect(io.BytesIO(TAG + b"".join(map(framed, bodies))))["pairs"]


def blend(independent=0, active=0, logic=0, mask=15, alpha=0, slot=0):
    rt = words(0, 0, 2, 1, 1, 2, 1, 1, 5, 15)
    data = bytearray(words(alpha, independent) + rt*8 + bytes(4))
    struct.pack_into("<II", data, 8+40*slot, active, logic)
    data[44+40*slot] = mask
    return data


def state(depth=(1, 1, 2, 0), bounds=None, targets=(28,), samples=(1, 0), **kwargs):
    z = words(*depth) + bytes(36)
    d = item(11, z) if bounds is None else item(21, z + words(bounds, 0))
    rt = words(*targets) + bytes(32 - 4*len(targets)) + words(len(targets))
    return d + item(15, rt) + item(16, words(40)) + item(17, words(*samples, 0)) + item(8, blend(**kwargs))


class TestScreen(unittest.TestCase):
    def test_pairs_distinct_and_never_eligible(self):
        groups = query(body(WATER, state()), body(ALT, state(active=1)),
                       body(TREES, flag=0), body((TREES[0], ALT[1])))
        self.assertEqual(groups["WATER"]["unknown"], 1)
        self.assertEqual(groups["WATER"]["uncertainties"], {"draw_state_unverified": 1})
        self.assertEqual(groups["WATER_mesh_alternate_pixel"]["rejected"], 1)
        self.assertEqual(groups["TREES"]["uncertainties"], {"no_stream": 1})
        self.assertEqual(sum(g["records"] for g in groups.values()), 3)

    def test_rejections(self):
        for reason, args in [
            ("depth_disabled", dict(depth=(0, 1, 2, 0))),
            ("depth_not_written", dict(depth=(1, 0, 2, 0))),
            ("depth_comparison", dict(depth=(1, 1, 3, 0))),
            ("stencil", dict(depth=(1, 1, 2, 1))),
            ("depth_bounds_requested", dict(bounds=1)),
            ("incomplete_write_mask", dict(mask=7)),
            ("logic_op", dict(logic=1)),
            ("alpha_to_coverage", dict(alpha=1)),
            ("sample_count_or_quality", dict(samples=(4, 0))),
            ("no_color_target", dict(targets=())),
            ("blend_requested", dict(targets=(28, 28), active=1, independent=1, slot=1)),
        ]:
            with self.subTest(reason=reason):
                g = query(body(state=state(**args)))["TREES"]
                self.assertEqual(g["rejection_reasons"], {reason: 1})
                self.assertEqual((g["rejected"], g["unknown"]), (1, 0))

    def test_target_selection_and_host_override(self):
        for independent, targets in [(0, (28, 28)), (1, (28,))]:
            data = state(targets=targets, active=1, slot=1, independent=independent)
            self.assertEqual(query(body(state=data))["TREES"]["rejected"], 0)
        data = state(active=1, targets=(62,), bounds=0) + item(9, words(0x55))
        g = query(body(state=data))["TREES"]
        self.assertEqual(g["uncertainties"], {"integer_blend_overridden": 1, "sample_mask_or_quad": 1})
        data = state(active=1, targets=(62, 28))
        self.assertEqual(query(body(state=data))["TREES"]["rejected"], 1)

    def test_nonmatching_input_layout_and_forced_samples(self):
        layout = item(12, words(1, 3) + b"POS" + bytes(24))
        raster = item(10, bytes(36) + words(2, 0))
        g = query(body((1, 2), layout), body(state=state() + raster))["TREES"]
        self.assertEqual(g["rejection_reasons"], {"forced_sample_count": 1})

    def test_torn_prefix_never_yields_partial_summary(self):
        record = framed(body(state=state()))
        for i in range(1, len(record)):
            with self.assertRaises(ValueError):
                screen.inspect(io.BytesIO(TAG + record + record[:i]))

    def test_malformed_records(self):
        for bad in [b"", b"VICPSHD1", TAG, TAG + words(2**32 - 1)]:
            with self.assertRaises(ValueError):
                screen.inspect(io.BytesIO(bad))
        for data in [body(flag=2), body(flag=0, state=b"x"), bytes([9]), bytes([1, 8])+bytes(9),
                     body()[:10]+bytes([7])+body()[11:], body(state=item(9, b"")),
                     body(state=item(99, b"")), body(state=item(12, words(33))),
                     body(state=item(12, words(1, 1)+bytes(25))),
                     body(state=item(15, bytes(32)+words(9))),
                     body(state=state()+item(21, bytes(60))), body(state=state()*2)]:
            with self.assertRaises(ValueError):
                query(body(), data)


if __name__ == "__main__":
    unittest.main()
