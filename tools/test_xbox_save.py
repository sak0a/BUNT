"""Where the import puts a profile. All folders are made up. crates/bunt-core/src/home.rs is the rule."""
from pathlib import Path
import os
import tempfile
import unittest

from xbox_save import home


class Folder(unittest.TestCase):
    def test_it_is_the_folder_that_the_game_uses(self):
        for folders, link, name in (
                ([], None, "bunt"),
                (["bunt/data", "BUNT/play-layouts"], None, "bunt"),
                (["bunt/data", "BUNT/data"], None, "BUNT"),
                (["bunt/data", "BUNT"], "BUNT/data", "BUNT"),
                (["bunt/data"], "BUNT", "BUNT")):
            with self.subTest(folders=folders, link=link), tempfile.TemporaryDirectory() as root:
                local = Path(root)
                for folder in folders:
                    (local / folder).mkdir(parents=True)
                if link:
                    try:
                        os.symlink(local / "not connected", local / link, target_is_directory=True)
                    except OSError:
                        self.skipTest("no right to make links")
                self.assertEqual(home(local), local / name)


if __name__ == "__main__":
    unittest.main()
