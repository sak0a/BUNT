"""Offline checks of tools/former_names.py with made-up files."""

import hashlib
import unittest
from unittest.mock import patch

import former_names


class FormerNames(unittest.TestCase):
    def test_the_package_of_jaxe_is_taken_in_under_our_names(self):
        mod = b"MZ" + former_names.wide("\0jaxe\0") + b"rest"
        new = mod.replace(former_names.wide("jaxe"), former_names.wide("bunt"))
        sha = lambda data: hashlib.sha256(data).hexdigest()
        made = {"mods/made-up.dll": (sha(mod), {former_names.wide("\0jaxe\0"): former_names.wide("\0bunt\0")}, sha(new))}
        with patch.object(former_names, "MODS", made):
            self.assertEqual(former_names.from_base("mods/made-up.dll", mod), ("mods/made-up.dll", new))
            for other in (mod + b"x", new, b""):
                with self.assertRaisesRegex(ValueError, "mods/made-up.dll is not the build"):
                    former_names.from_base("mods/made-up.dll", other)
            # The pin of the result is looked at too, and that each word is there once.
            made["mods/made-up.dll"] = (sha(mod), made["mods/made-up.dll"][1], sha(mod))
            with self.assertRaisesRegex(ValueError, "came out another one"):
                former_names.from_base("mods/made-up.dll", mod)
            made["mods/made-up.dll"] = (sha(mod + mod), {former_names.wide("\0jaxe\0"): former_names.wide("\0bunt\0")}, "")
            with self.assertRaisesRegex(ValueError, "once"):
                former_names.from_base("mods/made-up.dll", mod + mod)
        self.assertIsNone(former_names.from_base("jaxe.ico", b"x"))
        self.assertEqual(former_names.from_base("saves/jaxe-saves.zip", b"x"), ("saves/bunt-saves.zip", b"x"))
        source = former_names.SOURCE
        self.assertEqual(former_names.from_base(source + "src/Main.cpp", b'L"JAXE_QUICKSAVE" // Jaxe'),
                         (source + "src/Main.cpp", b'L"BUNT_QUICKSAVE" // BUNT'))
        self.assertEqual(former_names.from_base(source + "LICENSE", b"Jaxe")[1], b"Jaxe")
        self.assertEqual(former_names.from_base("bin/SDL3.dll", b"jaxe"), ("bin/SDL3.dll", b"jaxe"))
        # Every word is as long as the one it takes the place of, so that nothing in the program moves.
        for _, words, _ in former_names.MODS.values():
            self.assertTrue(words and all(len(old) == len(new) for old, new in words.items()))


if __name__ == "__main__":
    unittest.main()
