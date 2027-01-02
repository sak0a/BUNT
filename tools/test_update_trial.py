"""The packages of the update trial: the launcher is the new one, and everything else is as it was released."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from zipfile import ZipFile

from build_windows import ROOT, from_source
from former_names import SCRIPT, STAND_INS
from update_trial_package import VERSION, changed


class Packages(unittest.TestCase):
    def test_only_the_launcher_and_what_goes_with_it_change(self):
        with TemporaryDirectory() as folder:
            folder = Path(folder)
            old, new = folder / "BUNT-v1.zip", folder / "BUNT-v2.zip"
            source = sorted(from_source(ROOT))
            with ZipFile(old, "w") as package:
                for name in ("BUNT.exe", SCRIPT, "BUNT Classic.cmd", "version.txt", "bin/bunt-engine.exe", "bin/shader-replace/a.dxil", source[0]):
                    package.writestr(name, "released")
            program = folder / "program"
            program.write_text("new program")
            changed(old, new, ROOT, program, "2026.12.31.999")
            with ZipFile(new) as package:
                names = package.namelist()
                self.assertEqual(len(names), len(set(names)), "a name twice")
                self.assertTrue({*source, *STAND_INS, "bunt.ico"} <= set(names))
                self.assertNotIn("BUNT Classic.cmd", names)
                read = {name: package.read(name) for name in names}
            self.assertEqual(read["BUNT.exe"], b"new program")
            for name, path in STAND_INS.items():
                self.assertEqual(read[name], (ROOT / path).read_bytes())
            self.assertEqual(read["version.txt"], b"2026.12.31.999")
            self.assertEqual([read["bin/bunt-engine.exe"], read["bin/shader-replace/a.dxil"]], [b"released"] * 2)
            self.assertNotEqual(read[source[0]], b"released")

    def test_something_else_is_no_package(self):
        with TemporaryDirectory() as folder:
            old = Path(folder) / "a.zip"
            with ZipFile(old, "w") as package:
                package.writestr("BUNT.exe", "x")
            with self.assertRaisesRegex(ValueError, f"{SCRIPT}, version.txt"):
                changed(old, Path(folder) / "b.zip", ROOT, old, "1")

    def test_a_version_is_a_version(self):
        self.assertTrue(VERSION.fullmatch("2026.12.31.4"))
        for wrong in ("v2026.12.31.4", "2026.12.31", "2026.12.31.4/../x", ""):
            self.assertFalse(VERSION.fullmatch(wrong), wrong)


if __name__ == "__main__":
    unittest.main()
