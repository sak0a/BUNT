import math
import struct
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import lamp_trace as t


def rgb9e5(v):
    """A grey of this light."""
    if v <= 0:
        return 0
    exponent = max(0, math.floor(math.log2(v)) + 16)
    m = round(v / 2.0 ** (exponent - 24))
    if m > 511:
        exponent, m = exponent + 1, round(v / 2.0 ** (exponent + 1 - 24))
    return exponent << 27 | m << 18 | m << 9 | m


def r11g11b10(v):
    def one(mantissa):
        e = math.floor(math.log2(v))
        return (e + 15) << mantissa | int((v / 2.0**e - 1) * (1 << mantissa))
    return one(6) | one(6) << 11 | one(5) << 22


class LampTrace(unittest.TestCase):
    def save(self, folder, frame, stage, fmt, size, half, word, dark, lamp):
        w, h = (t.WIDTH // 2, t.HEIGHT // 2) if half else (t.WIDTH, t.HEIGHT)
        data = bytearray(struct.pack("<I", dark) * (w * h))
        x, y = (lamp[0] >> 1, lamp[1] >> 1) if half else lamp
        for i in range(-1, 2):
            for k in range(-1, 2):
                struct.pack_into("<I", data, 4 * ((y + k) * w + x + i), word)
        (Path(folder) / f"{frame:06}-{stage}-{fmt}-{size[0]}x{size[1]}.bin").write_bytes(data)

    def test_a_pulse_of_the_glow_alone_is_told_from_a_steady_scene(self):
        with tempfile.TemporaryDirectory() as folder:
            for n in range(12):
                lamp = (300 + 2 * n, 150)
                self.save(folder, 50 + n, "source", 67, (2560, 1440), False, rgb9e5(1000), rgb9e5(0.02), lamp)
                self.save(folder, 50 + n, "before", 26, (1280, 720), True, r11g11b10([8.0, 16.0][n % 2]), r11g11b10(0.0156), lamp)
                self.save(folder, 50 + n, "bloom", 26, (1280, 720), True, r11g11b10(12.0), r11g11b10(0.0156), lamp)
            (only,) = t.burst(folder, 1)["lamps"]
        self.assertLessEqual(max(abs(a - b) for a, b in zip(only["at"], (300, 150))), 1)
        self.assertEqual(only["source"]["largest_step"], 0)
        self.assertGreater(only["before"]["usual_step"], 90)
        self.assertEqual(only["bloom"]["largest_step"], 0)
        self.assertEqual((only["bloom"]["frames"], only["screen"]), (12, None))

    def test_a_missing_frame_ends_a_run(self):
        self.assertEqual(t.steadiness([1.0, 1.0, None, 3.0, 3.0])["largest_step"], 0)
        self.assertIsNone(t.steadiness([1.0, None, 3.0]))

    def test_places_go_with_the_size_of_the_picture(self):
        self.assertEqual(t.project((512, 200), (2560, 1440), (2560, 1440)), [512, 200])
        x, y = t.project((512, 200), (2560, 1440), (3840, 2160))
        full = [(512 + t.origin(2560, 1024, False) + 0.5) * 1.5, (200 + t.origin(1440, 320, True) + 0.5) * 1.5]
        self.assertAlmostEqual(x + t.origin(3840, 1024, False) + 0.5, full[0], delta=0.5)
        self.assertAlmostEqual(y + t.origin(2160, 320, True) + 0.5, full[1], delta=0.5)


if __name__ == "__main__":
    unittest.main()
