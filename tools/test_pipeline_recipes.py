import struct
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pipeline_recipes as recipes  # noqa: E402


def state(bias=(0, 0.0, 0.0), names=(b"POSITION",), targets=1):
    bias, clamp, slope = bias
    numbers = [0, 0] + [0, 0, 2, 1, 1, 2, 1, 1, 4, 15] * 8 + [0xFFFFFFFF]
    numbers += [3, 1, 1, bias, 1, 0, 0, 0, 0]
    numbers += [1, 1, 2, 0, 255, 255] + [1, 1, 1, 8] * 2
    numbers += [0, 3, targets] + [28] * targets + [0] * (8 - targets) + [55, 1, 0]
    layout = b"".join(bytes([len(n)]) + n + struct.pack("<6I", 0, 16, 0, 0, 0, 0) for n in names)
    return struct.pack("<Bff", 0, clamp, slope) + struct.pack(f"<{len(numbers)}I", *numbers) + bytes([len(names)]) + layout


def recipe(key, *shaders, graphics=b"", origin=0):
    body = struct.pack("<BH", origin, 0) + bytes([key]) * 16 + bytes([len(shaders)])
    for stage, row in shaders:
        body += bytes([stage]) + bytes(range(32)) + (struct.pack("<I", row) if stage & 0x80 else b"")
    body += b"\1" + graphics if graphics else b"\0"
    return struct.pack("<I", len(body)) + body


def file(*all_recipes):
    return b"LNPRCP01" + b"".join(all_recipes)


class PipelineRecipes(unittest.TestCase):
    def test_a_recipe_becomes_a_record_with_the_titles_subobjects(self):
        data, counts = recipes.convert(file(recipe(1, (5, 0)), recipe(2, (0, 0), (1, 0), graphics=state((7, 0.25, 1.5)))))
        self.assertEqual(counts, (2, 0, 0))
        self.assertEqual(data[:8], b"VICPSOS1")
        short = bytes(range(7, -1, -1))  # The first eight bytes of the hash, as a little-endian number.
        self.assertEqual(data[8:23], struct.pack("<I", 11) + b"\1\5" + short + b"\0")
        body = data[27:]
        self.assertEqual(body[:19], b"\2\0" + short + b"\1" + short)
        self.assertEqual(body[19], 1)
        sizes, at = {}, 20
        while at < len(body):
            kind, size = struct.unpack_from("<2I", body, at)
            sizes[kind] = body[at + 8:at + 8 + size]
            at += 8 + size
        self.assertEqual({k: len(v) for k, v in sizes.items()},
                         {8: 328, 9: 4, 10: 44, 21: 56, 13: 4, 14: 4, 15: 36, 16: 4, 17: 8, 12: 4 + 4 + 8 + 24})
        self.assertEqual(struct.unpack("<4I2f5I", sizes[10]), (3, 1, 1, 7, 0.25, 1.5, 1, 0, 0, 0, 0))
        self.assertEqual(struct.unpack("<9I", sizes[15]), (28, 0, 0, 0, 0, 0, 0, 0, 1))

    def test_variants_and_the_shadow_passes_of_settings_nobody_drew_with_are_left_out(self):
        ours, other, none = (0, 0.5, 1.0), (0, 0.25, 0.5), (0, 0.0, 0.0)
        data = file(recipe(1, (7, 0), graphics=state(ours)), recipe(2, (7, 0), graphics=state(ours)),
                    recipe(3, (7, 0), graphics=state(other)), recipe(4, (7, 0), graphics=state(none)),
                    recipe(5, (7, 0), (0x81, 9), graphics=state(ours), origin=1), recipe(6, (5, 0)))
        self.assertEqual(recipes.convert(data)[1], (6, 1, 0))
        self.assertEqual(recipes.convert(data, {"01" * 16})[1], (6, 1, 1))

    def test_whatever_is_no_description_is_refused(self):
        good = state()
        at_targets = len(good) - 1 - 9 - 24 - 12 - 36
        for name, data in {
            "another file": b"DXBC" + bytes(40),
            "cut short": file(recipe(1, (5, 0)))[:-1],
            "a byte more": file(recipe(1, (7, 0), graphics=good + b"x")),
            "text for a semantic": file(recipe(1, (7, 0), graphics=state(names=(b"a line of text",)))),
            "no stage": file(recipe(1, (8, 0))),
            "no shader": file(recipe(1)),
            "twice": file(recipe(1, (5, 0)), recipe(1, (5, 0))),
            "nine targets": file(recipe(1, (7, 0), graphics=good[:at_targets] + b"\x09" + good[at_targets + 1:])),
        }.items():
            with self.subTest(name), self.assertRaises(recipes.Refused):
                recipes.convert(data)
        recipes.convert(file(recipe(1, (7, 0), graphics=good)))


if __name__ == "__main__":
    unittest.main()
