"""Run with python -B tools/test_build_windows.py. No network or compilation."""

import hashlib
import json
from io import BytesIO
import os
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import build_windows as build
import bunt_release as release
import third_party_licenses as licenses
from check_release_zip import GONE, LICENSED, STAND_INS

# Every folder apps/jaxe/build.rs wrote on Linux with DXC 1.10 at upstream 4db77fe9, the two of the ray
# check (JAXE_RAY_SOUND) and by-hand (JAXE_BY_HAND_SHADERS), KEY as in shader_id().
SHADER_FOLDERS = """
. by-hand contact/high/KEY contact/low/KEY contact/medium/KEY fast-cs fast-cs/rt-off-indirect/KEY
fast-cs/rt-off-world/KEY finalgather finalgather-static
finalgather/texture-reads/KEY finalgather-static/texture-reads/KEY gather-verify
hybrid-denoise hybrid-denoise/fast hybrid-denoise/stability motion-denoise motion-denoise/fast
motion-denoise/stability nvidia polaris/KEY probe-finite/KEY probe-finite-limit/KEY probe-limit/KEY radeon-lighting
radeon-lighting/finalgather-static radeon-lighting/finalgather-static/rt-off-indirect/KEY
radeon-lighting/finalgather-static/rt-off-world/KEY radeon-lighting/finalgather-static/texture-reads/KEY
radeon-lighting/lighting-history radeon-lighting/lighting-history/stability
radeon-lighting/lighting-history/texture-reads/KEY
radeon-lighting/probe-finite/KEY radeon-lighting/probe-finite-limit/KEY radeon-lighting/probe-limit/KEY
radeon-lighting/ray-sound/KEY ray-binning-guard/KEY ray-binning-limit/KEY ray-limit/KEY ray-sound/KEY
shader-work soft-bloom spatial-denoise
spatial-denoise/fast spatial-denoise/stability vignette vignette/soft-bloom volume-work/KEY
""".split()
# What the pinned runtime 2026.12.30.1 cannot have, because these folders are newer.
NEW_FOLDERS = ("ray-sound", "radeon-lighting/ray-sound", "by-hand")
SOURCES = build.ROOT / "shaders/replace"
# The tight texts (JAXE_TIGHT_COMPUTE_SHADERS). Their folder may be empty.
if any((SOURCES / "tight").glob("*.hlsl")):
    NEW_FOLDERS += ("tight",)
SHADER_LIST = build.shader_list


def kerosene(version):
    return b"MZ" + "Kerosene for Jaxe (F12)".encode("utf-16le") + f"\0{version}\0".encode("utf-16le")


class WindowsPackage(unittest.TestCase):
    def setUp(self):
        work = TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.cache = self.root / "target/package-cache"
        self.cache.mkdir(parents=True)
        for file in build.EXTRAS:
            (self.cache / file).write_bytes(b"fixture")
        with ZipFile(self.cache / build.RX, "w") as rx:
            rx.writestr("jaxe-rx6000.exe", b"engine")
            rx.writestr("shader-replace-rx6000/test.dxil", b"shader")
        fake = {p.name: build.digest(p) for p in self.cache.iterdir()}
        patcher = patch.object(build, "EXTRAS", fake)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.engine = self.root / "target/release"
        self.ui = self.root / "launcher/src-tauri/target/release/BUNT.exe"
        self.shader = "1234567890abcdef.compute.dxil"
        self.variant = "polaris/1234567890abcdef/" + self.shader
        self.runtime = self.root / build.BASE_NAME
        with ZipFile(self.runtime, "w") as base:
            for name in ("bin/jaxe.exe", "jaxe.ps1", "jaxe Launcher.cmd", "bin/bindings.ini",
                         "bin/D3D12/D3D12Core.dll", "bin/SDL3.dll", "version.txt", "LICENSE",
                         "optiscaler/OptiScaler.dll", "optiscaler/Licenses/LatencyFleX2.txt",
                         "licenses/quicksave/README.md", "saves/jaxe-saves.zip", "saves/presets/progress-70.zip",
                         "bench/save/0009000000000001/config/SARC0015~f3ad35e1a05a7da0/v1/manifest",
                         "bin/shader-replace/" + self.shader,
                         "bin/shader-replace/polaris/aaaaaaaaaaaaaaaa/" + self.shader):
                base.writestr(name, b"old")
        for path in (self.ui, self.engine / "jaxe.exe", self.engine / "steam_api64.dll",
                     self.engine / "steam-controller-support/steam-controller-support.vdf",
                     self.root / "bindings.ini", self.root / "release/jaxe.ico",
                     self.root / "target/shader-replace" / self.shader,
                     self.root / "target/shader-replace" / self.variant):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"MZnew")
        patcher = patch.object(build, "shader_list", return_value={self.shader, "polaris/KEY/" + self.shader})
        patcher.start()
        self.addCleanup(patcher.stop)
        for name in (*STAND_INS.values(), *(f"release/{name}" for name in build.FROM_SOURCE)):
            (self.root / name).parent.mkdir(exist_ok=True)
            (self.root / name).write_bytes((build.ROOT / name).read_bytes())
        # Without the pins of bundled files, which only have to fit the real runtime.
        self.pins = self.root / "launcher/schema/addons.json"
        self.pins.parent.mkdir(parents=True)
        self.pins.write_text("{}")
        # Small ones in place of the large files that this checkout has in its folders.
        for path in build.from_source(build.ROOT).values():
            copy = self.root / path.relative_to(build.ROOT)
            if not copy.exists():
                copy.parent.mkdir(parents=True, exist_ok=True)
                copy.write_bytes(b"checkout " + path.name.encode())

    def package(self, version=None, commit=""):
        def stub(archive, output, stamp):
            output.write_bytes(b"MZsetup")
        with patch.object(build, "make_setup", stub):
            build.package(self.root, self.runtime, self.engine, self.ui, version, commit)
        name = f"BUNT-v{version}.zip" if version else "BUNT-Windows.zip"
        return self.root / "target/package" / name

    def test_cargo_target_and_separate_launcher_outputs(self):
        target = self.root / "target" / ".." / "build output"
        triple = "x86_64-pc-windows-msvc"
        with patch.dict(build.os.environ, CARGO_TARGET_DIR=str(target), CARGO_BUILD_TARGET=triple), \
                patch.object(build.subprocess, "run") as run:
            engine, ui = build.build_programs(self.root)
        # Cargo receives the resolved path, including any expanded Windows short names.
        target = self.root.resolve() / "build output"
        self.assertEqual(engine, target / triple / "release")
        self.assertEqual(ui, target / "launcher" / triple / "release/BUNT.exe")
        self.assertEqual(run.call_args_list[2].kwargs["env"]["CARGO_TARGET_DIR"], str(target))
        self.assertEqual(run.call_args_list[3].kwargs["env"]["CARGO_TARGET_DIR"], str(target / "launcher"))

    def test_build_replaces_both_programs_and_preserves_runtime_files(self):
        (self.engine / "jaxe.ini").write_bytes(b"omit")
        archive = self.package()
        with ZipFile(archive) as z:
            self.assertEqual(z.read("BUNT.exe"), self.ui.read_bytes())
            self.assertEqual(z.read("bin/jaxe.exe"), b"MZnew")
            self.assertEqual(z.read("bin/bindings.ini"), b"MZnew")
            self.assertEqual(z.read("bin/D3D12/D3D12Core.dll"), b"old")
            self.assertEqual(z.read("LICENSE"), b"old")
            self.assertEqual(z.read("sixm/mods/sixm/sixm.dll"), b"fixture")
            self.assertEqual(z.read("sixm/mods/sixm_host.dll"), b"fixture")
            self.assertEqual(z.read("sixm/version.txt").decode(), "v" + build.BASE_VERSION)
            self.assertEqual(z.read("bin/jaxe-rx6000.exe"), b"engine")
            self.assertEqual(z.read("bin/jaxe-rx6000.ver"), b"3")
            self.assertEqual(z.read("bin/BUNT-RX6000.zip"), (self.cache / build.RX).read_bytes())
            self.assertNotIn("mods/sixm_host.dll", z.namelist())
            self.assertEqual(z.read("version.txt").decode(), build.BASE_VERSION)
            self.assertEqual(z.read("bin/shader-replace/" + self.variant), b"MZnew")
            self.assertFalse(any("aaaaaaaaaaaaaaaa" in x or x.endswith((".log", ".ini.tmp", "jaxe.ini"))
                                 for x in z.namelist()))
        stamp = archive.with_suffix(".zip.sha256").read_text()
        self.assertEqual(stamp, f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}\n")

    def test_package_names_its_commit_together_with_its_version(self):
        with ZipFile(self.package("2026.12.31.1", "0123456789" * 4 + "+")) as z:
            self.assertEqual(z.read("commit.txt").decode(), "2026.12.31.1 " + "0123456789" * 4 + "+")
        here = build.source_commit(build.ROOT)
        self.assertRegex(here, r"^([0-9a-f]{40}\+?)?$")
        self.assertEqual(build.source_commit(self.root), "")

    def test_versioned_package_and_failed_rebuild(self):
        path = self.package("2026.12.31.1")
        with ZipFile(path) as z:
            self.assertEqual(z.read("version.txt"), b"2026.12.31.1")
            self.assertNotIn("commit.txt", z.namelist())
        original = path.read_bytes()
        self.ui.write_bytes(b"broken")
        with self.assertRaisesRegex(ValueError, "BUNT.exe"):
            self.package("2026.12.31.1")
        self.assertEqual(path.read_bytes(), original)

    def test_missing_shader_cannot_fall_back_to_old_package(self):
        (self.root / "target/shader-replace" / self.shader).unlink()
        with self.assertRaisesRegex(ValueError, "missing local shader"):
            self.package()

    def full_tree(self):
        """target/shader-replace as build.rs leaves it: every file it writes from this checkout's sources."""
        folder = self.root / "target/shader-replace"
        build.shutil.rmtree(folder)
        expected = SHADER_LIST(SOURCES)
        for name in expected:
            path = folder / name.replace("KEY", "0123456789abcdef")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(name.encode())
        build.shader_list.return_value = expected
        # The runtime of 25 December has the older folders only, under the keys of another compiler.
        with ZipFile(BytesIO(self.runtime.read_bytes())) as old, ZipFile(self.runtime, "w") as base:
            for name in old.namelist():
                if not name.startswith("bin/shader-replace/"):
                    base.writestr(name, old.read(name))
            for name in expected:
                if not name.startswith(tuple(folder + "/" for folder in NEW_FOLDERS)):
                    base.writestr("bin/shader-replace/" + name.replace("KEY", "a" * 16), b"old")
        return folder, expected

    def test_package_holds_every_shader_the_build_made_and_not_only_those_of_the_old_runtime(self):
        _, expected = self.full_tree()
        with ZipFile(self.package()) as z:
            packed = {build.shader_id(n.removeprefix("bin/shader-replace/")): z.read(n)
                      for n in z.namelist() if n.startswith("bin/shader-replace/")}
        self.assertEqual(packed, {name: name.encode() for name in expected})
        for folder in NEW_FOLDERS:
            self.assertTrue(any(name.startswith(folder + "/") for name in packed), folder)

    def test_incomplete_or_unknown_shader_tree_stops_packaging_and_names_the_file(self):
        folder, expected = self.full_tree()
        for part in NEW_FOLDERS + ("fast-cs", "finalgather-static", "vignette/soft-bloom"):
            name = min(n for n in expected if n.startswith(part + "/"))
            path = folder / name.replace("KEY", "0123456789abcdef")
            data = path.read_bytes()
            path.unlink()
            with self.subTest(missing=name), self.assertRaisesRegex(ValueError, "missing local shader output " + name):
                self.package()
            path.write_bytes(b"")
            with self.subTest(empty=name), self.assertRaisesRegex(ValueError, "invalid shader file"):
                self.package()
            path.write_bytes(data)
        for name in ("next-work/" + self.shader, "private.log", "shader-work/1ea7e2dbf731c8dc.compute.dxil.part",
                     "aaaaaaaaaaaaaaaa.compute.dxil"):
            path = folder / name
            path.parent.mkdir(exist_ok=True)
            path.write_bytes(b"unknown")
            with self.subTest(unknown=name), self.assertRaisesRegex(ValueError, "unexpected shader output " + name):
                self.package()
            path.unlink()
        self.package()

    def test_shader_list_names_the_folders_the_build_script_writes(self):
        expected = SHADER_LIST(SOURCES)
        self.assertEqual({str(Path(name).parent.as_posix()) for name in expected if not name.startswith("tight/")},
                         set(SHADER_FOLDERS))
        # A folder added to build.rs has to reach shader_list() too. Read each folder name it uses.
        script = (build.ROOT / "apps/jaxe/build.rs").read_text(encoding="utf-8")
        body = script[script.index("fn replacements() {"):]
        used = set(re.findall(r'\.join\("([a-z][a-z-]*)"\)', body)) | set(re.findall(r'\(\s*"([a-z][a-z-]+)", ', body))
        used |= set(re.findall(r'^\s*"((?:finalgather|lighting)[a-z/-]*)",$', body, re.M))
        known = {part for name in SHADER_FOLDERS for part in name.split("/")} | {"tight"}
        elsewhere = {"shaders", "replace", "target", "shader-replace"}
        self.assertGreater(len(used & known), 15)
        self.assertEqual({part for name in used for part in name.split("/")} - known - elsewhere, set())
        with self.assertRaisesRegex(ValueError, "no replacement shaders"):
            (self.root / "empty").mkdir()
            SHADER_LIST(self.root / "empty")

    def test_shader_list_finds_each_tight_text_by_itself_and_its_ray_guards(self):
        sources = self.root / "shaders/replace"
        build.shutil.copytree(SOURCES, sources, ignore=build.shutil.ignore_patterns("tight"))
        before = SHADER_LIST(sources)
        (sources / "tight").mkdir()
        (sources / "tight/README.md").write_text("no shader")
        self.assertEqual(SHADER_LIST(sources), before)
        water, rays = "a25ed0e3d4d521ba.compute", "6d7fe7745ab9c6d8.compute"
        (sources / f"tight/{water}.hlsl").write_text("// water")
        self.assertEqual(SHADER_LIST(sources) - before, {f"tight/KEY/{water}.dxil"})
        (sources / f"tight/{rays}.hlsl").write_text("// rays")
        self.assertEqual(SHADER_LIST(sources) - before, {
            f"tight/KEY/{water}.dxil", f"tight/KEY/{rays}.dxil",
            *(f"tight/KEY/{guard}/KEY/{rays}.dxil" for guard in ("ray-binning-guard", "ray-limit", "ray-binning-limit"))})
        self.assertEqual(build.shader_id(f"tight/{'a' * 16}/ray-limit/{'b' * 16}/{rays}.dxil"),
                         f"tight/KEY/ray-limit/KEY/{rays}.dxil")

    @unittest.skipUnless(os.environ.get("JAXE_TEST_SHADER_PACK"), "set JAXE_TEST_SHADER_PACK to a built target folder")
    def test_real_build_output_is_packed_whole(self):
        folder = Path(os.environ["JAXE_TEST_SHADER_PACK"]) / "shader-replace"
        files = build.shaders(folder, SHADER_LIST(SOURCES), [])
        self.assertEqual(set(files.values()), {p for p in folder.rglob("*") if p.is_file()})

    def test_runtime_inventory_still_reports_a_shader_this_build_no_longer_makes(self):
        with ZipFile(self.runtime, "a") as base:
            base.writestr("bin/shader-replace/polaris/bbbbbbbbbbbbbbbb/fedcba0987654321.compute.dxil", b"old")
        with self.assertRaisesRegex(ValueError, "missing local shader output polaris/KEY/fedcba0987654321"):
            self.package()

    def test_package_takes_the_watcher_and_patch_of_this_checkout_and_no_upstream_starter(self):
        starters = {"jaxe-launcher.exe", "Jaxe-Classic-Launcher.cmd", "Jaxe-Irradiance-Limit.cmd", "BUNT Classic.cmd"}
        with ZipFile(self.runtime, "a") as base:
            for name in (*build.FROM_SOURCE, *starters):
                base.writestr(name, b"old")
        with ZipFile(self.package()) as z:
            for name in build.FROM_SOURCE:
                self.assertEqual(z.read(name), (build.ROOT / "release" / name).read_bytes())
            self.assertFalse(starters & set(z.namelist()))
            # Those that earlier updaters need are not the runtime's, but only open BUNT.exe.
            for name, source in STAND_INS.items():
                self.assertEqual(z.read(name), (build.ROOT / source).read_bytes())
                self.assertIn(b"BUNT.exe", z.read(name))
        self.assertEqual({name.lower() for name in starters}, build.UPSTREAM_ONLY)
        (self.root / "release/bench-watch.ps1").unlink()
        with self.assertRaisesRegex(ValueError, "missing or empty build output bench-watch.ps1"):
            self.package()

    def test_setup_has_the_icon_of_bunt(self):
        # Setup, its uninstaller and the shortcuts of earlier versions take this file, BUNT.exe the other.
        self.assertEqual((build.ROOT / "release/jaxe.ico").read_bytes(),
                         (build.ROOT / "launcher/src-tauri/icons/icon.ico").read_bytes())

    def test_optiscaler_and_the_licences_are_exactly_those_of_this_checkout(self):
        files = build.from_source(build.ROOT)
        tracked = build.subprocess.run(["git", "ls-files", "-z", "release/optiscaler", "release/licenses"], cwd=build.ROOT,
                                       capture_output=True, text=True, check=True).stdout.split("\0")
        self.assertEqual({name.removeprefix("release/") for name in tracked if name}, {
            name for name in files if name.startswith(("optiscaler/", "licenses/")) and name not in build.LICENSES})
        # The build that this repository has checked, and not a newer one of a runtime.
        self.assertEqual(build.digest(files["optiscaler/OptiScaler.dll"]),
                         "30cff75ae4a2c0631592b740af31f3e1a86ec4a5ec1d32cd70094bb1b3335748")
        self.assertIn(b"nightly-20261206", files["optiscaler/version.txt"].read_bytes())
        for text in LICENSED.values():
            self.assertGreater(files[text].stat().st_size, 500, text)
        with ZipFile(self.package()) as z:
            packed = set(z.namelist())
            for name, path in build.from_source(self.root).items():
                self.assertEqual(z.read(name), path.read_bytes(), name)
        self.assertEqual({name for name in packed if name.startswith("optiscaler/")},
                         {name for name in files if name.startswith("optiscaler/")})
        self.assertIn("licenses/quicksave/README.md", packed)
        for name in ("bin/steam_api64.dll", "bin/steam-controller-support/steam-controller-support.vdf",
                     "saves/jaxe-saves.zip", "saves/presets/progress-70.zip",
                     "bench/save/0009000000000001/config/SARC0015~f3ad35e1a05a7da0/v1/manifest"):
            self.assertIn(name, packed)
        (self.root / "release/licenses/sdl3/LICENSE.txt").unlink()
        with self.assertRaisesRegex(ValueError, "bin/SDL3.dll needs its licence text"):
            self.package()

    def test_the_list_of_rust_and_npm_packages_has_every_one_of_the_lock_files(self):
        self.assertEqual(licenses.problems(build.ROOT), [], "run tools/third_party_licenses.py")
        self.assertIn(licenses.LIST.removeprefix("release/"), build.from_source(build.ROOT))
        self.assertIn(licenses.STD.removeprefix("release/"), build.from_source(build.ROOT))
        for name in (*licenses.LOCKS, licenses.LIST, licenses.STD, "rust-toolchain.toml"):
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            (self.root / name).write_bytes((build.ROOT / name).read_bytes())
        self.assertEqual(licenses.problems(self.root), [])
        crate = '\n[[package]]\nname = "new-crate"\nversion = "1.0.0"\nsource = "registry+https://example.invalid"\n'
        for name, old, new, wrong in (
            ("Cargo.lock", "\n[[package]]\n", crate + "\n[[package]]\n", ["Cargo.lock has new-crate 1.0.0, the list does not"]),
            ("launcher/src-tauri/Cargo.lock", 'name = "tauri"\nversion = "', 'name = "tauri"\nversion = "9',
             ["launcher/src-tauri/Cargo.lock has tauri 92", "the list has tauri 2"]),
            ("launcher/pnpm-lock.yaml", "'@tauri-apps/api@", "'@tauri-apps/api@9",
             ["launcher/pnpm-lock.yaml has @tauri-apps/api 92", "the list has @tauri-apps/api 2"]),
            ("rust-toolchain.toml", 'channel = "', 'channel = "9', ["the list has another Rust than 91"]),
        ):
            with self.subTest(name):
                path = self.root / name
                before = path.read_text(encoding="utf-8")
                self.assertIn(old, before)
                path.write_text(before.replace(old, new, 1), encoding="utf-8")
                found = licenses.problems(self.root)
                self.assertEqual(len(found), len(wrong), found)
                for text, start in zip(found, wrong):
                    self.assertTrue(text.startswith(start), text)
                path.write_text(before, encoding="utf-8")

    def test_licences_that_do_not_fit_the_gpl_are_told_apart(self):
        for fits in ("MIT", "MIT/Apache-2.0", "GPL-2.0-only OR MIT", "Apache-2.0 WITH LLVM-exception", "MIT AND BSD-3-Clause",
                     "(MIT OR Proprietary) AND Unicode-3.0"):
            self.assertTrue(licenses.fits(fits), fits)
        for wrong in ("", "GPL-2.0-only", "MIT AND GPL-2.0-only", "OpenSSL", "CC-BY-NC-4.0", "SSPL-1.0 AND (MIT OR ISC)", "MIT)"):
            self.assertFalse(licenses.fits(wrong), wrong)

    def test_runtime_problems_are_all_named_before_the_build_starts(self):
        def check():
            with patch.object(build, "runtime_archive", return_value=self.runtime), \
                    patch.object(build.sys, "platform", "win32"), patch.object(build.sys, "argv", ["build"]), \
                    patch.object(build, "build_programs", side_effect=AssertionError("built")), \
                    patch.object(build.argparse.ArgumentParser, "exit", side_effect=lambda code, text: self.fail(text)):
                build.main()

        # The real pins of the launcher against a runtime of 25 December, then a repaired one.
        with self.assertRaises(self.failureException) as caught:
            check()
        text = str(caught.exception)
        for part in (build.BASE_NAME, "preinstalled/AddProne.zip", "needs SHA-256 b56308fc", "found missing",
                     "kerosene-patched/Kerosene.asi", "kerosene-patched/LICENSE", "kerosene-patched/THIRD-PARTY.txt",
                     "docs/windows-runtime.md"):
            self.assertIn(part, text)
        self.assertNotIn("kerosene.patch", text)
        self.assertTrue((build.ROOT / "docs/windows-runtime.md").is_file())
        with patch.object(release, "runtime_archive", return_value=self.runtime), \
                self.assertRaisesRegex(ValueError, "Kerosene"):
            release.prepare(self.cache)
        with ZipFile(self.runtime, "a") as base:
            for name in ("LICENSE", "THIRD-PARTY.txt"):
                base.writestr("kerosene-patched/" + name, b"text")
            base.writestr("preinstalled/AddProne.zip", b"fixture")
            base.writestr("kerosene-patched/Kerosene.asi", kerosene("0.13.5-alpha"))
        pins = build.launcher_pins(build.ROOT)
        next(mod for mod in pins["mods"] if mod["key"] == "AddProne")["pin"]["packed"] = hashlib.sha256(b"fixture").hexdigest()
        with patch.object(build, "launcher_pins", return_value=pins):
            with self.assertRaisesRegex(ValueError, "Kerosene.asi is not the v0.15.0-alpha rebuild") as caught:
                build.check_runtime(build.ROOT, self.runtime)
            self.assertEqual(str(caught.exception).count("\n  - "), 1)
            self.repack({"kerosene-patched/Kerosene.asi": kerosene("0.15.0-alpha")})
            build.check_runtime(build.ROOT, self.runtime)
            with self.assertRaisesRegex(self.failureException, "built"):
                check()
            with patch.object(build.sys, "argv", ["build", "--check-runtime", str(self.runtime)]):
                build.main()
            build.shader_list.return_value = {self.shader}
            with self.assertRaisesRegex(ValueError, "does not make: polaris/KEY/" + self.shader):
                build.check_runtime(build.ROOT, self.runtime)

    def repack(self, changes):
        with ZipFile(BytesIO(self.runtime.read_bytes())) as old, ZipFile(self.runtime, "w") as new:
            for name in old.namelist():
                new.writestr(name, changes.get(name, old.read(name)))

    def test_stale_compiler_variant_never_selected_by_directory_order(self):
        other = self.root / "target/shader-replace/polaris/ffffffffffffffff" / self.shader
        other.parent.mkdir(parents=True)
        other.write_bytes(b"stale")
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            self.package()

    def test_cache_miss_hit_and_corruption(self):
        data = self.runtime.read_bytes()
        with patch.object(build, "BASE_SHA256", build.digest(self.runtime)), \
                patch.object(build, "urlopen", return_value=BytesIO(data)) as get:
            cached = build.runtime_archive(self.cache)
            self.assertEqual(build.runtime_archive(self.cache).read_bytes(), data)
            cached.write_bytes(b"wrong")
            with self.assertRaisesRegex(ValueError, "cached"):
                build.runtime_archive(self.cache)
            get.assert_called_once()

    def test_private_input_uses_only_bunt_and_is_checked(self):
        def download(args, **kwargs):
            self.assertEqual(args[:6], ["gh", "release", "download", build.RUNTIME_TAG, "--repo", "sak0a/BUNT"])
            Path(args[-1]).write_bytes(b"wrong")

        missing = build.HTTPError("url", 404, "private", {}, None)
        with patch.object(build, "urlopen", side_effect=missing) as get, \
                patch.object(build.subprocess, "run", download):
            with self.assertRaisesRegex(ValueError, "verification"):
                build.runtime_archive(self.cache)
        self.assertEqual(get.call_args.args[0],
                         f"https://github.com/sak0a/BUNT/releases/download/{build.RUNTIME_TAG}/{build.BASE_NAME}")
        self.assertFalse((self.cache / build.BASE_NAME).exists())

    def test_stage_builds_the_shader_pack_and_manifest_and_never_replaces_a_draft(self):
        version = "2026.12.31.1"
        self.package(version)
        setup = self.root / "target/package" / f"BUNT-Setup-v{version}.exe"
        self.assertTrue(setup.is_file())
        folder = release.stage(self.root, version)
        with self.assertRaises(FileExistsError):
            release.stage(self.root, version)
        self.assertEqual((folder / setup.name).read_bytes(), setup.read_bytes())
        self.assertFalse(any(f.suffix == ".dll" for f in folder.iterdir()))
        with ZipFile(folder / f"BUNT-shaders-v{version}.zip") as pack:
            self.assertEqual(pack.read("shader-replace/" + self.shader), b"MZnew")
            self.assertEqual(len(pack.namelist()), 2)
        sums = (folder / "SHA256SUMS.txt").read_text().splitlines()
        self.assertEqual(len(sums), 3)
        for line in sums:
            sha, name = line.split("  ")
            self.assertEqual(build.digest(folder / name), sha)
        # Both launchers look for these names. launcher/src-tauri/src/updates/parity.rs has the same four.
        self.assertEqual(sorted(f.name for f in folder.iterdir()), [
            f"BUNT-Setup-v{version}.exe", f"BUNT-shaders-v{version}.zip", f"BUNT-v{version}.zip", "SHA256SUMS.txt"])

    def test_release_refuses_bad_versions_and_stale_checksums(self):
        for version in ["v2026.12.31.1", "2026.02.29.1", "2026.12.26.0", "2026.12.31.1/..", build.BASE_VERSION]:
            with self.assertRaises(ValueError):
                release.stage(self.root, version)
        package = self.package("2026.12.31.1")
        package.with_suffix(".zip.sha256").write_text("wrong")
        with self.assertRaisesRegex(ValueError, "checksum"):
            release.stage(self.root, "2026.12.31.1")

    def test_draft_is_pinned_unpublished_and_read_back_before_success(self):
        version = "2026.12.31.1"
        head = "b" * 40
        folder = self.root / ("v" + version)
        folder.mkdir()
        asset = folder / "SHA256SUMS.txt"
        asset.write_bytes(b"fixture")
        remote = {"tagName": folder.name, "isDraft": True, "isPrerelease": False, "targetCommitish": head, "assets": [{
            "name": asset.name, "size": asset.stat().st_size, "digest": "sha256:" + build.digest(asset),
            "state": "uploaded",
        }]}
        with patch.object(release, "stage", return_value=folder), \
                patch.object(release.subprocess, "check_output", side_effect=[head, b""]), \
                patch.object(release, "gh", side_effect=["[]", "draft", json.dumps(remote)]) as cli:
            release.draft(self.root, version, head)
            create = cli.call_args_list[1].args
            self.assertEqual(create[:5], ("create", folder.name, "--draft", "--target", head))
            # Both launchers skip a pre-release and ask for the latest release, so this is a normal one.
            self.assertNotIn("--prerelease", create)
            self.assertNotIn("--latest=false", create)
            self.assertEqual(create[create.index("--title") + 1], f"BUNT {version}")
            notes = create[create.index("--notes") + 1]
            self.assertRegex(notes.split("\n\n")[0], "one PC only.*RX 9070 XT.*Expect bugs")
            for word in (f"BUNT-Setup-v{version}.exe", "SHA256SUMS.txt", "SmartScreen", f"/tree/{head})",
                         "https://github.com/sak0a/BUNT/issues"):
                self.assertIn(word, notes)
            # What the maintainer has to do is not for players, and no placeholder is left.
            self.assertNotRegex(notes, "(?i)distribution rights|scan evidence|before publication|draft|[{}]")
            self.assertEqual(cli.call_args_list[2].args[:2], ("view", folder.name))

        for wrong in ({"isDraft": False}, {"isPrerelease": True}):
            with self.subTest(wrong), patch.object(release, "stage", return_value=folder), \
                    patch.object(release.subprocess, "check_output", side_effect=[head, b""]), \
                    patch.object(release, "gh", side_effect=["[]", "draft", json.dumps({**remote, **wrong})]):
                with self.assertRaisesRegex(ValueError, "draft target"):
                    release.draft(self.root, version, head)

    def test_draft_refuses_an_existing_release_before_upload(self):
        head = "b" * 40
        folder = self.root / "v2026.12.31.1"
        with patch.object(release, "stage", return_value=folder), \
                patch.object(release.subprocess, "check_output", return_value=head), \
                patch.object(release, "gh", return_value=json.dumps([{"tagName": folder.name}])) as cli:
            with self.assertRaisesRegex(ValueError, "already exists"):
                release.draft(self.root, "2026.12.31.1", head)
            cli.assert_called_once()

    def test_damaged_multiplayer_input_stops_packaging(self):
        (self.cache / "sixm.dll").write_bytes(b"wrong")
        with self.assertRaisesRegex(ValueError, "cached"):
            self.package()

    def test_bad_download_never_becomes_cached_input(self):
        with patch.object(build, "urlopen", return_value=BytesIO(b"wrong")):
            with self.assertRaisesRegex(ValueError, "verification"):
                build.runtime_archive(self.cache)
        self.assertFalse((self.cache / build.BASE_NAME).exists())


if __name__ == "__main__":
    unittest.main()
