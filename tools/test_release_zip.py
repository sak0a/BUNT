"""Run with python -B tools/test_release_zip.py."""

import hashlib
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
from zipfile import ZipFile, ZipInfo

import check_release_zip
from check_release_zip import LICENSED, QUICKSAVE_FILES, ROOT, bundle_problems, check_release, launcher_pins
from former_names import ANSWERS, GONE, RETIRED, SCRIPT, STAND_INS


STARTERS = {"BUNT.exe": b"MZfixture", **{name: (ROOT / source).read_bytes() for name, source in STAND_INS.items()}}


# What a BUNT package has beside the layout of every package.
BUNT = (
    LICENSED["bin/D3D12/D3D12Core.dll"], "bin/steam_api64.dll", "bin/steam-controller-support/steam-controller-support.vdf",
    "saves/start.zip", "saves/presets/one.zip",
    "bench/save/0009000000000001/config/SARC0015~f3ad35e1a05a7da0/v29/manifest",
)


class ReleaseZip(unittest.TestCase):
    def check_layout(self, engine="bin/bunt-engine.exe", *extra, name="bunt.zip", version=None, tag=None,
                     starters=STARTERS, pins=None, files=None):
        with TemporaryDirectory() as tmp, patch.object(check_release_zip, "launcher_pins", return_value=pins or {}):
            archive = Path(tmp) / name
            with ZipFile(archive, "w") as out:
                for member in (*starters, engine, "bin/D3D12/D3D12Core.dll",
                               "bin/shader-replace/test.dxil", *extra):
                    entry = ZipInfo()
                    # Keep the actual separator in the central directory on Windows.
                    entry.filename = member
                    out.writestr(entry, (files or {}).get(member, STARTERS.get(member, b"fixture")))
                if version is not None:
                    out.writestr("version.txt", version)
            return check_release(archive, tag=tag)

    def test_managed_kerosene_needs_matching_patch(self):
        pins = {"kerosene": {"tag": "v0.15.0-alpha"}}
        with self.assertRaisesRegex(ValueError, "missing managed Kerosene"):
            self.check_layout(pins=pins)
        files = ["kerosene-patched/" + f for f in ("Kerosene.asi", "kerosene.patch", "LICENSE", "THIRD-PARTY.txt")]
        with self.assertRaisesRegex(ValueError, "does not match"):
            self.check_layout("bin/bunt-engine.exe", *files, pins=pins)
        menu = b"MZ" + "\0".join(("Kerosene for BUNT (F12)", "0.15.0-alpha", "")).encode("utf-16le")
        self.assertEqual(self.check_layout("bin/bunt-engine.exe", *files, pins=pins, files={files[0]: menu}), 10)

    def test_the_real_pins_ask_for_the_two_bundled_mods(self):
        missing = bundle_problems(launcher_pins(), lambda name: None)
        self.assertEqual(len([line for line in missing if "preinstalled/AddProne.zip" in line]), 1)
        self.assertEqual(len([line for line in missing if "kerosene-patched/" in line]), 4)

    def test_published_name_requires_matching_version(self):
        name = "bunt-v2026.12.11.2.zip"
        with self.assertRaisesRegex(ValueError, "version.txt"):
            self.check_layout(name=name, version="2026.12.11.1")
        with self.assertRaisesRegex(ValueError, "version.txt"):
            self.check_layout(name=name)

    def test_bunt_update_name_matches_only_its_version(self):
        name = "BUNT-v2026.12.26.4.zip"
        self.assertEqual(self.check_layout("bin/bunt-engine.exe", *BUNT, name=name, version="2026.12.26.4",
                                           tag="v2026.12.26.4"), 13)
        with self.assertRaisesRegex(ValueError, "version.txt"):
            self.check_layout("bin/bunt-engine.exe", *BUNT, name=name, version="2026.12.26.3", tag="v2026.12.26.4")

    def test_a_bunt_package_brings_steam_input_the_saves_and_the_benchmark_save(self):
        for name in BUNT[1:]:
            with self.subTest(name), self.assertRaisesRegex(ValueError, "nothing in the package fits"):
                self.check_layout("bin/bunt-engine.exe", *(n for n in BUNT if n != name), name="BUNT-Windows.zip")

    def test_files_of_other_makers_come_with_their_licence(self):
        others = [file for file in LICENSED if file != "bin/D3D12/D3D12Core.dll"]
        for file in others:
            with self.subTest(file), self.assertRaisesRegex(ValueError, file + " needs its licence text"):
                self.check_layout("bin/bunt-engine.exe", *BUNT, file, name="BUNT-Windows.zip")
            self.check_layout("bin/bunt-engine.exe", *BUNT, file, LICENSED[file], name="BUNT-Windows.zip")
        with self.assertRaisesRegex(ValueError, "needs its licence text"):
            self.check_layout("bin/bunt-engine.exe", *BUNT, name="BUNT-Windows.zip", files={BUNT[0]: b""})

    def test_tag_matches_asset_and_utf8_version(self):
        name = "bunt-v2026.12.11.2.zip"
        for tag in ("v2026.12.11.2", "bunt-v2026.12.11.2"):
            self.assertEqual(self.check_layout(name=name, version="\ufeff2026.12.11.2\r\n", tag=tag), 7)
        for tag in ("v2026.12.11.3", "v2026.12.11.2-rc"):
            with self.assertRaisesRegex(ValueError, "tag"):
                self.check_layout(name=name, version="2026.12.11.2", tag=tag)
        with self.assertRaisesRegex(ValueError, "name"):
            self.check_layout(name="other.zip", version="2026.12.11.2", tag="v2026.12.11.2")

    def test_nvidia_prerelease_requires_its_own_tag(self):
        name = "bunt-nvidia-4gb-v2026.12.25.1.zip"
        version = "2026.12.25.1"
        tag = "nvidia-v" + version
        self.assertEqual(self.check_layout(name=name, tag=tag, version=version), 7)
        with self.assertRaisesRegex(ValueError, "tag"):
            self.check_layout(name=name, tag="v" + version, version=version)
        for retired in RETIRED.values():
            with self.assertRaisesRegex(ValueError, retired):
                self.check_layout("bin/bunt-engine.exe", retired, name=name, tag=tag, version=version)

    def test_slashes_extract_nested_files(self):
        self.assertEqual(self.check_layout("bin/bunt-engine.exe", "docs/café.txt"), 7)

    def test_bundled_prone_needs_the_archive_pinned_by_the_launcher(self):
        pins = {"mods": [{"key": "AddOther"}, {"key": "AddProne", "pin": {"packed": hashlib.sha256(b"fixture").hexdigest().upper()}}]}
        with self.assertRaisesRegex(ValueError, "AddProne"):
            self.check_layout(pins=pins)
        self.assertEqual(self.check_layout("bin/bunt-engine.exe", "preinstalled/AddProne.zip", pins=pins), 7)
        pins["mods"][1]["pin"]["packed"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "AddProne"):
            self.check_layout("bin/bunt-engine.exe", "preinstalled/AddProne.zip", pins=pins)

    def test_retired_radio_is_rejected_but_prone_is_allowed(self):
        for member in ("preinstalled/AddSpotify.zip", "PREINSTALLED/addspotify.ZIP", "bin/mods/zSpotifyRadioTrial.dll",
                       "preinstalled/SpotifyRadioBridgeCLI-v1.9.4.zip", "bin/mods/SpotifySpatialAudio.exe"):
            with self.subTest(member=member), self.assertRaisesRegex(ValueError, "Spotify"):
                self.check_layout("bin/bunt-engine.exe", member)
        self.assertEqual(self.check_layout("bin/bunt-engine.exe", "preinstalled/AddProne.zip"), 7)

    def test_player_zip_omits_root_guides_and_keeps_notices(self):
        for guide in ("README.md", "AMD-lighting.md", "MemoryManagement.md", "rx6000.MD"):
            with self.subTest(guide=guide), self.assertRaisesRegex(ValueError, "guide"):
                self.check_layout("bin/bunt-engine.exe", guide)
        self.assertEqual(self.check_layout("bin/bunt-engine.exe", "fast-bcpack-notices.md",
                                           "optiscaler/Licenses/FidelityFX_v2_LICENSE.md"), 8)

    def test_old_vise_scripts_are_rejected(self):
        with self.assertRaisesRegex(ValueError, "vise-scripts"):
            self.check_layout("bin/bunt-engine.exe", "vise-scripts/autosave.luau")

    def test_quicksave_dll_requires_its_source_and_license(self):
        entries = ["bin/bunt-engine.exe", "mods/quicksave.dll"]
        source = ["licenses/quicksave/" + name for name in QUICKSAVE_FILES]
        self.assertEqual(self.check_layout(*entries, *source), 7 + len(source))
        for missing in ("source/LICENSE", "source/src/Main.cpp", "build.ps1"):
            with self.assertRaisesRegex(ValueError, "quicksave"):
                self.check_layout(*entries, *(name for name in source if not name.endswith(missing)))

    def test_windows_separator_in_engine_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "backslashes"):
            self.check_layout(r"bin\bunt-engine.exe")

    def test_mixed_separators_in_other_files_are_rejected(self):
        with self.assertRaisesRegex(ValueError, "backslashes"):
            self.check_layout("bin/bunt-engine.exe", r"docs\readme.txt")

    def test_bunt_exe_and_what_earlier_updaters_need_are_required(self):
        for missing in STARTERS:
            with self.subTest(missing=missing), self.assertRaisesRegex(ValueError, "missing extracted file " + missing):
                self.check_layout(starters=[name for name in STARTERS if name != missing])

    def test_starters_of_earlier_launchers_are_rejected(self):
        for starter in (*RETIRED.values(), *map(str.upper, RETIRED), *(f"old/{name}" for name in RETIRED.values())):
            with self.subTest(starter), self.assertRaisesRegex(ValueError, "(?i)launcher.exe"):
                self.check_layout(starters=(*STARTERS, starter))
        for starter in sorted(GONE):
            with self.subTest(starter), self.assertRaisesRegex(ValueError, "before BUNT.exe"):
                self.check_layout("bin/bunt-engine.exe", starter)

    def test_unusable_launcher_is_rejected(self):
        for data in (b"", b"not a program"):
            with self.subTest(data=data), self.assertRaisesRegex(ValueError, "BUNT.exe"):
                self.check_layout(files={"BUNT.exe": data})

    def test_stand_ins_are_exactly_those_that_bunt_exe_takes_away_again(self):
        for name in STAND_INS:
            with self.subTest(name), self.assertRaisesRegex(ValueError, "which opens BUNT.exe"):
                self.check_layout(files={name: STARTERS[name].replace(b"\r\n", b"\n")})
        # An updater of an earlier version finds the release's folder by the only one.
        with self.assertRaisesRegex(ValueError, "more than one"):
            self.check_layout("bin/bunt-engine.exe", f"docs/{SCRIPT.upper()}")
        script = STARTERS[SCRIPT]
        self.assertIn(ANSWERS, script)
        self.assertLess(len(script), 600)

    def test_flat_engine_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "bin/bunt-engine.exe"):
            self.check_layout("bunt-engine.exe")


if __name__ == "__main__":
    unittest.main()
