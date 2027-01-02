"""Offline checks of tools/to_bunt.py with made-up files and a made-up repository."""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import to_bunt  # noqa: E402


def words(path, text, agents=False):
    return to_bunt.Renamer(agents).text(path, text)


class Names(unittest.TestCase):
    def same(self, path, cases):
        for before, after in cases:
            with self.subTest(path=path, before=before):
                self.assertEqual(words(path, before), after)
                self.assertEqual(words(path, after), after, "a second time nothing changes")

    def test_source_gets_our_names_by_what_they_are(self):
        self.same("crates/jaxe-hle/src/x.rs", [
            ('env("JAXE_LOG", "jaxe_gpu=debug")', 'env("BUNT_LOG", "bunt_gpu=debug")'),
            ("use jaxe_gpu::JaxeSizes;", "use bunt_gpu::BuntSizes;"),
            ('at("bin/jaxe.exe")', 'at("bin/bunt-engine.exe")'),
            ('r"jaxe::advisor: memory"', 'r"bunt_engine::advisor: memory"'),
            ('"jaxe: unhandled exception"', '"bunt: unhandled exception"'),
            (r'r"jaxe\.exe\+0x"', r'r"bunt-engine\.exe\+0x"'),
            ('name == "jaxe launcher.exe"', 'name == "jaxe launcher.exe"'),
            ('"started\\r\\njaxe Launcher.cmd"', '"started\\r\\njaxe Launcher.cmd"'),
            ('"started\\r\\njaxe.log"', '"started\\r\\nbunt.log"'),
            ("    // What jaxe's own hooks do, see `jaxe`.", "    // What BUNT's own hooks do, see `bunt`."),
            ("/// Run `jaxe nv-profile` or `cargo build -p jaxe`.", "/// Run `bunt-engine nv-profile` or `cargo build -p bunt-engine`."),
            ("for jaxe in [JaxeSizes::default()] { patch(jaxe) }", "for bunt in [BuntSizes::default()] { patch(bunt) }"),
            ('local.join("jaxe").join("mods")', 'local.join("BUNT").join("mods")'),
            (r'r"Local\jaxe-test-sensors"', r'r"Local\bunt-test-sensors"'),
            ("X-Jaxe-Tester", "X-BUNT-Tester"),
            ('group: "jaxe keys"', 'group: "BUNT keys"'),
            (r"'done\u3002Jaxe does'", r"'done\u3002BUNT does'"),
        ])

    def test_a_text_says_bunt(self):
        self.same("docs/cpu.md", [
            ("Restart Jaxe. In jaxe, set `JAXE_X=1`.", "Restart BUNT. In BUNT, set `BUNT_X=1`."),
            (r"It is in `%LOCALAPPDATA%\jaxe\cache`.", r"It is in `%LOCALAPPDATA%\BUNT\cache`."),
            ("See [host.rs](../crates/jaxe-gpu/src/host.rs).", "See [host.rs](../crates/bunt-gpu/src/host.rs)."),
        ])
        self.same("launcher/src/translations/de.json", [
            ('  "opt.Jaxe managed": "jaxe-Ordner von Jaxe",', '  "opt.BUNT managed": "BUNT-Ordner von BUNT",'),
            ('  "a": "jaxe+ title",', '  "a": "BUNT+ title",'),
            ('  "g.jaxe keys": "jaxe  keys",', '  "g.BUNT keys": "BUNT  keys",'),
        ])

    def test_the_texts_of_a_language_stay_in_order(self):
        text = '{\n  "g.A": "1",\n  "g.C": "2",\n  "g.jaxe keys": "3"\n}\n'
        self.assertEqual(words("launcher/src/locales/en.json", text),
                         '{\n  "g.A": "1",\n  "g.BUNT keys": "3",\n  "g.C": "2"\n}\n')

    def test_who_made_it_stays(self):
        for path, line in [
            ("crates/jaxe-gpu/src/draw.rs", "// Adapted for Jaxe from xmorvay/Morfin 596682cc (GPL-3.0), 2026-12-16."),
            ("crates/jaxe-gpu/src/draw.rs", "//! From Jaxe 7d71321a (SovietBearz0r, GPL-3.0-or-later)."),
            ("docs/cpu.md", "See [#85](https://github.com/JaxeMaster/Jaxe/blob/v1/crates/jaxe-gpu/src/host.rs)."),
            ("docs/cpu.md", "BUNT is a modified version of Jaxe."),
            ("release/CREDITS.md", "| FasterMP | GPL-3.0, Jaxe's patch is in the package |"),
            ("LICENSE", "jaxe Jaxe JAXE_X"),
            ("release/licenses/x/LICENSE.txt", "jaxe"),
            ("tools/build_windows.py", 'BASE_NAME = f"jaxe-v{BASE_VERSION}.zip"'),
        ]:
            with self.subTest(line=line):
                self.assertEqual(words(path, line), line)

    def test_a_section_about_both_programs_keeps_both(self):
        text = "## Use\nStart Jaxe.\n### Going back to Jaxe\nClose it and start Jaxe.\n## More\nStart Jaxe.\n"
        self.assertEqual(words("README.md", text),
                         "## Use\nStart BUNT.\n### Going back to Jaxe\nClose it and start Jaxe.\n## More\nStart BUNT.\n")

    def test_what_agents_go_by_changes_only_when_asked(self):
        line = "Read $jaxe-pr in .agents/skills/jaxe-pr/SKILL.md, then crates/jaxe-gpu."
        self.assertEqual(words("AGENTS.md", line), line)
        self.assertEqual(to_bunt.new_path(".agents/skills/jaxe-pr/SKILL.md"), ".agents/skills/jaxe-pr/SKILL.md")
        self.assertEqual(words("AGENTS.md", line, agents=True),
                         "Read $bunt-pr in .agents/skills/bunt-pr/SKILL.md, then crates/bunt-gpu.")
        self.assertEqual(words("docs/cpu.md", "[how](../.agents/skills/jaxe-pr/SKILL.md)"),
                         "[how](../.agents/skills/jaxe-pr/SKILL.md)")

    def test_paths(self):
        for old, new in [
            ("apps/jaxe/src/main.rs", "apps/bunt-engine/src/main.rs"),
            ("crates/jaxe-gpu/d3d12ma/LICENSE.txt", "crates/bunt-gpu/d3d12ma/LICENSE.txt"),
            ("release/jaxe Launcher.cmd", "release/BUNT Launcher.cmd"),
            (".jaxe-root", ".bunt-root"),
            ("docs/cpu.md", "docs/cpu.md"),
        ]:
            self.assertEqual(to_bunt.new_path(old), new)


class Keys(unittest.TestCase):
    def test_the_text_of_a_key_comes_back_letter_by_letter(self):
        text = '/// What jaxe and Jaxe do with `JAXE_X` (jaxe.exe).\nself.md_str("jaxe");\n'
        new = words("crates/jaxe-shader/src/emit/lower.rs", text)
        self.assertEqual(new, '/// What bunt and Bunt do with `BUNT_X` (bunt.exe).\nself.md_str("bunt");\n')
        self.assertEqual((to_bunt.was(new), len(new)), (text, len(text)))

    def test_who_made_it_stays_in_them_too(self):
        text = "// Adapted for Jaxe 2026-12-16 from VGLALALA, GPL-3.0. Hangs in Jaxe #213. Jaxe does it.\n"
        for path in ("crates/jaxe-shader/src/emit/by_hash/lds_bytes.rs", "shaders/replace/fast-cs/0123456789abcdef.compute.hlsl"):
            new = words(path, text)
            self.assertEqual(new, text.replace("Jaxe does", "Bunt does"))
            self.assertEqual(to_bunt.was(new), text)

    def test_a_line_that_had_to_change_gives_the_old_one(self):
        changed = [("md_str(MARK)", 'md_str("bunt")')]
        self.assertEqual(to_bunt.was("BUNT_X md_str(MARK)", changed), 'JAXE_X md_str("jaxe")')


class Repository(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.root = Path(self.folder.name)
        self.git("init", "-q")
        self.write("crates/jaxe-a/a.rs", "JAXE_ONE\nsame\n")
        self.write("note.bin", b"jaxe\0")
        self.write("Cargo.lock", '# x\nversion = 4\n\n[[package]]\nname = "ccc"\nversion = "1.0.0"\n\n'
                   '[[package]]\nname = "jaxe"\nversion = "0.1.0"\ndependencies = [\n "ccc",\n "jaxe-a",\n]\n\n'
                   '[[package]]\nname = "jaxe-a"\nversion = "0.1.0"\n')
        self.commit("first")

    def git(self, *args):
        env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        for who in ("AUTHOR", "COMMITTER"):
            env |= {f"GIT_{who}_NAME": "made up", f"GIT_{who}_EMAIL": "made@up.invalid"}
        done = subprocess.run(["git", *args], cwd=self.root, env=env, capture_output=True, text=True, check=False)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout.strip()

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_bytes(text if isinstance(text, bytes) else text.encode())

    def commit(self, text):
        self.git("add", "-A")
        self.git("commit", "-qm", text)
        return self.git("rev-parse", "HEAD")

    def run_script(self, *args, ok=True):
        done = subprocess.run([sys.executable, "-B", to_bunt.__file__, *args], cwd=self.root, capture_output=True,
                              text=True, check=False)
        self.assertEqual(done.returncode == 0, ok, done.stdout + done.stderr)
        return (done.stdout if ok else done.stdout + done.stderr).strip()

    def test_a_checkout_is_renamed_once_and_stays_so(self):
        self.write("kept.txt", "not in git")
        self.run_script()
        self.assertEqual((self.root / "crates/bunt-a/a.rs").read_text(), "BUNT_ONE\nsame\n")
        self.assertFalse((self.root / "crates/jaxe-a").exists())
        self.assertEqual((self.root / "kept.txt").read_text(), "not in git")
        lock = (self.root / "Cargo.lock").read_text()
        self.assertEqual([line for line in lock.splitlines() if line.startswith("name")],
                         ['name = "bunt-a"', 'name = "bunt-engine"', 'name = "ccc"'])
        self.assertIn('dependencies = [\n "bunt-a",\n "ccc",\n]\n\n[[package]]', lock)
        self.git("commit", "-qm", "renamed")
        tree = self.git("rev-parse", "HEAD^{tree}")
        self.assertEqual(self.run_script("--tree", "HEAD"), tree)
        self.assertEqual(self.run_script("--tree", "HEAD~1"), tree)

    def test_nothing_uncommitted_is_lost(self):
        self.write("crates/jaxe-a/a.rs", "mine\n")
        self.assertIn("Commit or put away", self.run_script(ok=False))
        self.assertEqual((self.root / "crates/jaxe-a/a.rs").read_text(), "mine\n")

    def test_two_files_with_one_name_are_told(self):
        self.write("crates/bunt-a/a.rs", "ours\n")
        self.commit("clash")
        self.assertIn("would both be crates/bunt-a/a.rs", self.run_script("--check", ok=False))

    def test_a_name_that_is_left_is_told(self):
        self.assertIn("note.bin: in a file that is no text", self.run_script("--check", ok=False))
        self.git("rm", "-q", "note.bin")
        self.commit("no binary")
        self.run_script("--check")

    def test_a_commit_of_theirs_is_taken_into_our_names(self):
        start = self.git("rev-parse", "HEAD")
        self.git("checkout", "-qb", "theirs")
        self.write("crates/jaxe-a/a.rs", "JAXE_ONE\nsame\nJAXE_TWO\n")
        self.write("crates/jaxe-a/new.rs", "jaxe_new\n")
        theirs = self.commit("feat: two")
        self.git("checkout", "-qb", "ours", start)
        self.run_script()
        self.write("crates/bunt-a/a.rs", "ours first\nBUNT_ONE\nsame\n")
        self.commit("ours")
        taken = self.run_script("--commits", f"{start}..{theirs}").splitlines()[-1]
        self.git("cherry-pick", taken)
        self.assertEqual((self.root / "crates/bunt-a/a.rs").read_text(), "ours first\nBUNT_ONE\nsame\nBUNT_TWO\n")
        self.assertEqual((self.root / "crates/bunt-a/new.rs").read_text(), "bunt_new\n")
        self.assertIn(f"(cherry picked from commit {theirs} of Jaxe)", self.git("log", "-1", "--format=%B"))


if __name__ == "__main__":
    unittest.main()
