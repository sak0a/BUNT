"""Synthetic BUNT captures. No game, installation, network or GPU required."""

import csv
import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from datetime import datetime, timezone
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "skills/bunt-performance/scripts/compare.py"
SPEC = importlib.util.spec_from_file_location("bunt_compare", SCRIPT)
gate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(gate)


ROUTE = "0123456789abcdef" * 4
MODE = "12:34:55 detached camera v2, route heading, pitch -8 deg, vertical FOV 60 deg, depth of field off, player left in place\n"
REQUIRED = f"12:34:56 viewport check required route_blake3={ROUTE}\n"
PASSED = ("12:36:30 viewport check pass tracked=195 samples=195 missing=0 stalled=false "
          "last_frames=Some((4700, 4699))\n12:36:30 detached=true camera mismatches=0\n")


def fixture(root, mode="flat", *, cli=False, switch=False, runs=8, legacy=False, focus=True):
    for i, name in enumerate(("A1", "B1", "B2", "A2", "A3", "B3", "B4", "A4")[:runs]):
        b = name.startswith("B")
        folder = root / name
        folder.mkdir()
        (folder / "stderr.log").write_text("optimization work " + " ".join(f"{k}=1" for k in gate.COUNTERS))
        start = 1800000000 + 300 * i
        (folder / "done.txt").write_text("drive benchmark done")
        (folder / "tp-log.txt").write_text(
            "route: 6 points, 4698.6 m a lap, 1 laps, speed=50, up 6 m\n"
            + ("" if legacy else MODE + REQUIRED)
            + f"lap 1 start unix={start}.000 utc=test\n"
            + ("" if legacy else PASSED)
            + f"lap 1 end unix={start + 94}.000 utc=test (finished)\n"
            f"fly: finished: 1 lap(s), 4698.6 m in 4700 frames unix={start + 94}.000 frame 5000\n"
            "fly deaths/respawns seen 0 (must be 0; clean)\n"
        )
        sha = ("b" if b and not switch else "a") * 64
        settings = (
            f"BUNT_DRIVE_BENCH=1\nBUNT_DRIVE_LAPS=1\nBUNT_PERF_LOG=1\n"
            f"BUNT_DRIVE_DIR={name}\nBUNT_DRIVE_DONE={name}\\done.txt\n"
            "BUNT_DRIVE_SPEED=50\nBUNT_FRAME_RATE=60\n"
        )
        if switch:
            settings += f"BUNT_COPY_SLAB_REUSE={int(b)}\n"
        if cli:
            (folder / "profile.txt").write_text(f"{sha}\nrun fixture\n" + settings)
            folder = folder / "logs"
            folder.mkdir()
        else:
            (folder / "settings-1.txt").write_text(
                f"CPU | GPU\n1080p, BENCHMARK RUN\nengine=bunt-engine.exe sha256={sha} rxStamp= flareControl=True\n"
                "shaderDirectory=bin\ncommand: run fixture\ngame: detail = High\n" + settings,
                encoding="utf-16",
            )
        with (folder / "perf-1.csv").open("w", newline="") as out:
            writer = csv.writer(out)
            writer.writerow(
                [
                    "unix_ms",
                    "present_us",
                    "present_max_ms",
                    "shader_cache_misses",
                    "pipelines_making",
                    "vram_used_mb",
                    "vram_budget_mb",
                    "dropped",
                ]
            )
            for j in range(96):
                times = [20000] * 50
                if b and mode == "fps":
                    times = [20833] * 47 + [20849]
                if b and mode == "tail":
                    times = [20000] * 48 + [23800, 16200]
                if name == "B2" and mode == "freeze" and j == 67:
                    times = [20000] * 25 + [500000]
                if name == "B2" and mode == "burst" and 30 <= j < 50:
                    times = [20000] * 48 + [40000]
                if b and mode == "lows" and 20 <= j < 60:
                    # p99 and p99.9 stay inside their limits. What lies behind them does not.
                    slow = 49900 if j in (25, 35, 45, 55) else 22900
                    times = [20000] * 48 + [slow, 40000 - slow] if slow < 40000 else [20000] * 47 + [slow, 10100]
                if b and mode == "pooled_only" and 30 <= j < 40:
                    slow = 24000 if name in ("B1", "B3") else 21600
                    times = [20000] * 48 + [40000 - slow, slow]
                if mode == "cadence":
                    # Every second scores 60 fps with the same histogram. Only B bunches its slow frames.
                    times = [12500, 12500, 25000] * 20
                    if b:
                        times.sort(reverse=bool(j % 2))
                writer.writerow(
                    [
                        (start + j) * 1000,
                        " ".join(map(str, times)),
                        max(times) / 1000,
                        4,
                        0,
                        7000 - 428 * b,
                        7800,
                        0,
                    ]
                )
        if focus:
            newer_columns(folder, "1" if focus is True else focus)


class WindowFocusTests(unittest.TestCase):
    def test_scoring_rejects_lost_or_unknown_focus_only_inside_the_lap(self):
        with tempfile.TemporaryDirectory() as root:
            fixture(Path(root), runs=1, focus=False)
            path = Path(root) / "A1" / "perf-1.csv"
            lines = path.read_text().splitlines()
            start = 1800000000000

            def score(value):
                flags = ["window_foreground"] + ["1"] * (len(lines) - 1)
                flags[11] = value
                flags[-1] = "0"  # After the lap.
                text = "\n".join(f"{line},{flag}" for line, flag in zip(lines, flags))
                return gate.score(text, start, start + 94000)

            self.assertGreater(score("1")["fps"], 0)
            for value in ("0", "", "unknown"):
                with self.assertRaisesRegex(ValueError, "window focus"):
                    score(value)


def newer_columns(folder, value="1", *, first=False):
    """Give a capture the columns the engine added after present_us, at the end or before it."""
    path = next(folder.rglob("perf*.csv"))
    header, *rows = path.read_text().splitlines()
    parts = [(header, "working_set_mb,window_foreground"), *((row, f"5120,{value}") for row in rows)]
    path.write_text("\n".join(f"{b},{a}" if first else f"{a},{b}" for a, b in parts) + "\n")


SETUP = {
    "old": "12:34:50 clock 12 0 freeze -> clock: set and frozen; 12:00:00 at once\n",
    "new": "12:34:49 drive police cleanup before camera clears=1 peak_wanted=0 peak_score=0 witnesses_seen=false\n"
           "12:34:50 clock 12 0 freeze -> clock: set and paused; 12:00:00 at once\n",
}


class ActivationTests(unittest.TestCase):
    def test_partial_interval_and_exclusions_do_not_inflate_unexpected_skips(self):
        def row(second, data):
            return f"2026-01-01T00:00:{second:02d}.000Z  INFO bunt_gpu::work: {data}"
        skip = "pipeline skips in interval excluded=17 other=2 overflow_keys=0"
        text = "\n".join([
            row(0, "runtime activity groups=14"),
            row(5, skip), row(5, "runtime activity groups=23"),
            row(10, skip),
            row(10, 'top skipped pipeline count=17 reason="refused" pipeline=abc exclusion="lamp"'),
            row(10, "runtime activity groups=27"),
            row(15, "runtime activity groups=27"), row(20, skip),
        ])
        result = gate.lap_activity(text, 1767225601000, 1767225616000)
        self.assertEqual(result["skips"]["excluded"], 17)
        self.assertEqual(result["skips"]["other"], 2)
        self.assertEqual(result["skips"]["boundary_other"], 2)
        self.assertEqual(result["skips"]["top_exclusions"], {"lamp": 17})
        self.assertEqual(result["deltas"]["groups"], 4)
        self.assertNotIn("lighting", result["deltas"])
        self.assertIsNone(gate.lap_activity("", 0, 1000)["skips"])
        with self.assertRaisesRegex(ValueError, "reset"):
            gate.lap_activity(text.replace("groups=27", "groups=22"), 1767225601000, 1767225616000)

    def test_frame_work_requires_streamed_hits_and_distinguishes_barrier_producers(self):
        base = "optimization work " + " ".join(f"{k}=1" for k in gate.COUNTERS)
        base += "\nruntime activity " + " ".join(f"{k}=4" for k in gate.RUNTIME_COUNTERS)
        scope = "shader barrier producer scope draw=1 compute=2 mixed=0 unknown=0 indirect=0 other=0"
        work = ("frame work activity static_blas=1 async_release=2 sync_fallback=0 mip_hits=0 "
                "mip_misses=4 idle_evictions=1 rebar=0 pressure_credit=0 urgent=1 scratch=1 "
                "empty=0 feedback=0 wire=0 rt_paused=0")
        with tempfile.TemporaryDirectory() as d:
            log = Path(d) / "stderr.log"
            def require(key):
                return subprocess.run([sys.executable, "-B", str(SCRIPT), d, "--activity",
                                       "--require", key], capture_output=True, text=True)
            log.write_text(base)
            self.assertIn("not measured", require("mip_hits").stdout)
            log.write_text("\n".join((base, scope, work)))
            self.assertEqual(require("bc7_hits").returncode, 0)
            self.assertIn("inactive", require("mip_hits").stdout)
            self.assertEqual(require("async_release").returncode, 0)
            self.assertEqual(require("barrier_compute").returncode, 0)
            log.write_text(base + "\n" + work.replace("mip_hits=0", "mip_hits=3"))
            self.assertEqual(require("mip_hits").returncode, 0)
        for broken in (work + "\n" + work.replace("async_release=2", "async_release=1"),
                       work.replace(" mip_hits=0", ""), scope.replace(" draw=1", "")):
            with self.assertRaises(ValueError):
                gate.activation(base + "\n" + broken)

    def test_cache_activity_reports_rejections_without_counting_them_as_success(self):
        old = "optimization work " + " ".join(f"{k}=1" for k in gate.COUNTERS)
        old += "\nruntime activity " + " ".join(f"{k}=0" for k in gate.RUNTIME_COUNTERS)
        self.assertNotIn("packed_hits", gate.activation(old)["totals"])
        extra = " ".join(f"{k}=0" for k in gate.CACHE_COUNTERS + gate.REJECTIONS)
        sample = old + " " + extra.replace("bc1_size=0", "bc1_size=23")
        activity = gate.activation(sample)
        self.assertIn("bc1_size=23", activity["reasons"]["gpu_decode"])
        self.assertNotIn("bc1_size", activity["inactive"])
        self.assertIn("packed_hits", activity["inactive"])
        with self.assertRaises(ValueError):
            gate.activation(old + " packed_hits=1")
        with self.assertRaises(ValueError):
            gate.activation(sample + "\n" + old + " " + extra)

    def test_runtime_detail_distinguishes_checks_from_hits_and_preserves_older_logs(self):
        base = "optimization work " + " ".join(f"{k}=1" for k in gate.COUNTERS)
        keys = gate.RUNTIME_COUNTERS + gate.CACHE_COUNTERS + gate.REJECTIONS
        old = "runtime activity " + " ".join(f"{k}=0" for k in keys)
        fields = dict.fromkeys(gate.DETAIL_FIELDS, 0)
        fields.update(static_checks=2, static_dirty=2, ahead_single=4, bc1_depth=7)
        sample = old + " " + " ".join(f"{k}={v}" for k, v in fields.items())
        work = gate.activation(base + "\n" + sample)
        self.assertNotIn("static_reuse", gate.activation(base + "\n" + old)["totals"])
        self.assertEqual(work["totals"]["static_reuse"], 0)
        self.assertNotIn("static_dirty", work["inactive"])
        self.assertEqual(work["reasons"]["static_reuse"], "static_dirty=2")
        self.assertEqual(work["reasons"]["ahead_upload_bytes"], "ahead_single=4")
        self.assertEqual(work["reasons"]["gpu_decode"], "bc1_depth=7")
        for later in (old, sample.replace("static_checks=2", "static_checks=1"),
                      sample.replace("static_dirty=2", "static_dirty=0")):
            with self.assertRaises(ValueError):
                gate.activation("\n".join([base, sample, later]))
        with self.assertRaises(ValueError):
            gate.activation("\n".join([base, old, sample]))

    def test_inactive_reason_expires_after_real_work(self):
        base = "optimization work " + " ".join(f"{k}=1" for k in gate.COUNTERS)
        def sample(n):
            return "runtime activity counts=" + " ".join(f"{k}={n}" for k in gate.RUNTIME_COUNTERS)
        first = base + "\n" + sample(0) + " inactive=bc7_hits (no retained repeat)"
        self.assertEqual(gate.activation(first)["reasons"]["bc7_hits"], "no retained repeat")
        self.assertFalse(gate.activation(first + "\n" + sample(1))["reasons"])
        self.assertNotIn("bc7_hits", gate.activation(base)["totals"])
        with self.assertRaises(ValueError):
            gate.activation(first + "\n" + sample(1) + "\n" + sample(0))

    def test_inactive_missing_and_reset_are_not_accepted_as_work(self):
        def sample(n):
            return "optimization work " + " ".join(f"{k}={n}" for k in gate.COUNTERS)
        self.assertIn("idle_ready", gate.activation(sample(0))["inactive"])
        self.assertFalse(gate.activation(sample(1))["inactive"])
        self.assertFalse(gate.activation("BUNT_IDLE_PREWARM=1")["totals"])
        with self.assertRaises(ValueError):
            gate.activation(sample(1) + "\n" + sample(0))
        with self.assertRaises(ValueError):
            gate.activation("optimization work idle_ready=1")


class LauncherSettingsTests(unittest.TestCase):
    def test_engine_line_after_launcher_cpu_policy_line_is_found_and_policy_kept(self):
        base = (
            "CPU | GPU\n1080p, BENCHMARK RUN\n{extra}engine=bunt-engine.exe sha256=" + "a" * 64
            + " rxStamp= flareControl=True\nshaderDirectory=bin\ncommand: run fixture\ngame: detail = High\n"
            "BUNT_DRIVE_BENCH=1\nBUNT_DRIVE_LAPS=1\nBUNT_PERF_LOG=1\n"
            "BUNT_DRIVE_DIR=X\nBUNT_DRIVE_DONE=X\\done.txt\n"
        )
        plain, _ = gate.settings(base.format(extra=""))
        policy, _ = gate.settings(base.format(extra="cpuPolicy=Ryzen off vendor=AuthenticAMD\n"))
        self.assertEqual(plain["engine"], "a" * 64)
        self.assertEqual(policy["engine"], "a" * 64)
        self.assertIn("cpuPolicy=Ryzen off vendor=AuthenticAMD", policy)
        with self.assertRaises(ValueError):
            gate.settings(base.format(extra="").replace("engine=", "motor="))


class MergeTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.drive = self.root / "drive"
        self.drive.mkdir()
        self.git("init", "--quiet")
        self.path = self.root / "crates/bunt-gpu/src/draw.rs"
        self.path.parent.mkdir(parents=True)
        self.path.write_text("before")
        self.base = self.commit()
        self.path.write_text("after")
        self.head = self.commit()

    def git(self, *args):
        return subprocess.check_output(
            [
                "git", "-c", "core.hooksPath=disabled", "-c", "user.name=Fixture",
                "-c", "user.email=test@example.invalid", "-c", "commit.gpgSign=false", *args,
            ],
            cwd=self.root,
            text=True,
        ).strip()

    def commit(self):
        self.git("add", ".")
        self.git("commit", "-qm", "fix(gpu): handle a missing draw")
        return self.git("rev-parse", "HEAD")

    def check_merge(self, *args, expected=1):
        proc = subprocess.run(
            [
                sys.executable, "-B", str(SCRIPT.with_name("merge.py")),
                "--base", self.base, "--head", self.head, *args,
            ],
            cwd=self.root,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(proc.returncode, expected, proc.stdout + proc.stderr)
        return proc.stdout

    def record(self, root, **changes):
        builds = {"base": self.base, "head": self.head, "A": "a" * 64, "B": "b" * 64}
        (root / "builds.json").write_text(json.dumps({**builds, **changes}))

    def test_engine_changes_need_explicit_evidence_but_docs_can_use_no_gameplay(self):
        self.assertIn("HOLD", self.check_merge())
        self.assertIn("HOLD", self.check_merge("--no-gameplay", "No speed claim"))
        self.base = self.head
        self.path.rename(self.root / "example.md")
        self.head = self.commit()
        self.assertIn("HOLD", self.check_merge())
        self.base = self.head
        (self.root / "example.md").write_text("documentation")
        self.head = self.commit()
        self.assertIn("No engine", self.check_merge("--no-gameplay", "Only documentation", expected=0))

    def test_functional_engine_fix_records_evidence_without_claiming_timing(self):
        evidence = ("Only the error message changes", "Device loss shows the code", "Normal draw still works")
        result = self.check_merge("--functional", *evidence, expected=0)
        self.assertIn("FUNCTIONAL", result)
        self.assertNotIn("TIMING_CLEAR", result)
        for item in evidence:
            self.assertIn(item, result)

    def test_functional_review_needs_reason_outcome_and_control_and_cannot_mask_a_drive(self):
        for missing in range(3):
            evidence = ["Error handling only", "Rejection reported", "Success unchanged"]
            evidence[missing] = "   "
            with self.subTest(missing=missing):
                self.assertIn("HOLD", self.check_merge("--functional", *evidence))
        self.check_merge("--functional", "No speed claim", expected=2)
        self.check_merge("--functional", "Fix", "Works", "Control", "--drive", "drive", expected=2)

    def test_only_matched_current_builds_can_clear_timing(self):
        fixture(self.drive)
        self.check_merge("--drive", "drive")
        for stale in ({"base": self.head}, {"head": self.base}, {"B": "c" * 64}):
            self.record(self.drive, **stale)
            self.assertIn("HOLD", self.check_merge("--drive", "drive"))
        self.record(self.drive)
        self.assertIn("TIMING_CLEAR", self.check_merge("--drive", "drive", expected=0))

    def test_merge_holds_until_focus_and_scene_of_both_builds_are_known(self):
        fixture(self.drive, focus=False)
        self.record(self.drive)
        self.assertIn("window focus not recorded in any run", self.check_merge("--drive", "drive"))
        for folder in self.drive.glob("B[0-9]"):
            newer_columns(folder)
        self.assertIn("window focus not recorded in A1, A2, A3, A4", self.check_merge("--drive", "drive"))
        for folder in self.drive.glob("A[0-9]"):
            newer_columns(folder)
        self.assertIn("TIMING_CLEAR", self.check_merge("--drive", "drive", expected=0))

    def test_merge_holds_when_route_changes_despite_matching_builds(self):
        fixture(self.drive)
        self.record(self.drive)
        for path in self.drive.glob("B*/tp-log.txt"):
            path.write_text(path.read_text().replace(ROUTE, "b" * 64))
        self.assertIn("route_blake3", self.check_merge("--drive", "drive"))

    def test_separate_drive_comparisons_can_use_different_routes(self):
        fixture(self.drive)
        self.record(self.drive)
        other = self.root / "other"
        other.mkdir()
        fixture(other)
        self.record(other)
        for path in other.glob("*/tp-log.txt"):
            path.write_text(path.read_text().replace(ROUTE, "c" * 64))
        result = self.check_merge("--drive", "drive", "--drive", "other", expected=0)
        self.assertEqual(result.count("TIMING_CLEAR"), 2)

    def test_one_binary_cannot_clear_an_engine_fix_but_can_compare_a_launcher_setting(self):
        fixture(self.drive, cli=True, switch=True)
        change = {"B": "a" * 64, "variable": "BUNT_COPY_SLAB_REUSE"}
        self.record(self.drive, **change)
        self.assertIn("HOLD", self.check_merge("--drive", "drive"))
        self.base = self.head
        launcher = self.root / "launcher/src-tauri/src/launch/plan.rs"
        launcher.parent.mkdir(parents=True)
        launcher.write_text("updated switch")
        self.git("add", "launcher/src-tauri/src/launch/plan.rs")
        self.git("commit", "-qm", "fix(launcher): apply the new switch")
        self.head = self.git("rev-parse", "HEAD")
        self.assertIn("HOLD", self.check_merge())
        self.record(self.drive, **change)
        self.assertIn("TIMING_CLEAR", self.check_merge("--drive", "drive", expected=0))

    def test_one_good_route_cannot_hide_missing_runs_or_a_regression(self):
        fixture(self.drive)
        self.record(self.drive)
        cases = (("flat", 4, "REVIEW"), ("fps", 8, "fps"), ("tail", 8, "p99_ms"), ("freeze", 8, "h500"))
        for name, count, reason in cases:
            with self.subTest(name=name):
                other = self.root / name
                other.mkdir()
                fixture(other, mode=name, runs=count)
                self.record(other)
                result = self.check_merge("--drive", "drive", "--drive", name)
                self.assertIn("HOLD", result)
                self.assertIn(reason, result)

    def test_merge_names_a_pooled_tail_gap_that_the_medians_hide(self):
        fixture(self.drive, mode="burst")
        self.record(self.drive)
        self.assertEqual(
            self.check_merge("--drive", "drive"),
            "Drive 1 REVIEW wide spread in p999_ms; pooled p999_ms is 100.0 % worse in B over all frames "
            "(20 to 40 ms, limit 15 %) while the medians of the runs stay within it\n"
            "HOLD - resolve every regression or review finding before merging\n",
        )

    def test_merge_holds_on_a_worse_tail_or_stretch_and_says_what_a_clear_verdict_leaves_out(self):
        for mode, finding in (("pooled_only", "pooled p999_ms is 20.0 % worse"),
                              ("cadence", "the worst 60 frames in a row take 25.0 % longer")):
            root = self.root / mode
            root.mkdir()
            fixture(root, mode=mode)
            self.record(root)
            self.assertIn(finding, self.check_merge("--drive", mode))
        fixture(self.drive, mode="lows")
        self.record(self.drive)
        text = self.check_merge("--drive", "drive", expected=0)
        self.assertIn("Drive 1 TIMING_CLEAR\n  B is worse outside the verdict: low_1pct_fps falls from 50.0 to 4", text)
        self.assertIn("  B is worse outside the verdict: low_01pct_fps falls from 50.0 to 22", text)

    def test_laps_in_the_background_are_reported_and_never_enough_to_merge(self):
        fixture(self.drive, focus="0")
        self.record(self.drive)
        self.assertIn("HOLD - A1: game window focus lost or unverified", self.check_merge("--drive", "drive"))
        text = self.check_merge("--drive", "drive", "--background")
        self.assertIn("Drive 1 REVIEW measured in the background: these laps stand for a comparison of equal "
                      "conditions only, not for foreground play", text)
        self.assertIn("HOLD - resolve every regression or review finding", text)
        worse = self.root / "worse"
        worse.mkdir()
        fixture(worse, mode="freeze", focus="0")
        self.record(worse)
        self.assertIn("REGRESSION h500", self.check_merge("--drive", "worse", "--background"))


class DriveTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def cli(self, expected, *args):
        p = subprocess.run(
            [sys.executable, "-B", str(SCRIPT), str(self.root), *args],
            check=False,
            capture_output=True,
            text=True,
        )
        self.assertEqual(p.returncode, expected, p.stdout[:300] + p.stderr)
        return json.loads(p.stdout)

    def test_viewport_check_excludes_frozen_or_missing_views_and_accepts_legacy(self):
        fixture(self.root, legacy=True)
        log = (self.root / "A1" / "tp-log.txt").read_text()
        done = "drive benchmark done"
        legacy = gate.lap(log, done)
        current = log + "viewport check required route_blake3=fixture\n"
        for suffix in ["", "viewport check invalid stalled=true", "viewport check invalid missing=50"]:
            with self.assertRaisesRegex(ValueError, "viewport"):
                gate.lap(current + suffix, done)
        self.assertEqual(legacy, gate.lap(current + "viewport check pass samples=50", done))

    def test_matching_labels_cannot_hide_route_changes_within_or_between_arms(self):
        fixture(self.root, cli=True)
        for name in ("B4", "B1", "B2", "B3"):
            path = self.root / name / "tp-log.txt"
            path.write_text(path.read_text().replace(ROUTE, "e" * 64))
            with self.subTest(name=name):
                self.assertIn("route_blake3", self.cli(2)["reason"])

    def test_incomplete_or_ambiguous_route_cannot_clear(self):
        fixture(self.root)
        path = self.root / "A1/tp-log.txt"
        original = path.read_text()
        for bad in ("", REQUIRED + REQUIRED, REQUIRED + "route_blake3=" + ROUTE + "\n",
                    REQUIRED.replace(ROUTE, ROUTE[:-1]), REQUIRED.replace(ROUTE, ROUTE + "0"),
                    REQUIRED.replace(ROUTE, "z" * 64), REQUIRED.replace("required ", "")):
            with self.subTest(bad=bad):
                path.write_text(original.replace(REQUIRED, bad))
                self.assertIn("route_blake3", self.cli(2)["reason"])
        for bad in ("", "ignored " + PASSED, PASSED + PASSED):
            path.write_text(original.replace(PASSED, bad))
            self.cli(2)
        path.write_bytes(original.replace("\n", "\r\n").encode())
        self.assertEqual(self.cli(0)["route_blake3"], ROUTE)

    def test_view_evidence_is_complete_and_in_order(self):
        fixture(self.root)
        log = self.root / "B1/tp-log.txt"
        original = log.read_text()
        for bad in (PASSED.replace("false", "true"), PASSED.replace("true", "false"),
                    PASSED.replace("mismatches=0", "mismatches=2"), PASSED.splitlines(True)[0],
                    PASSED.replace("tracked=195", "tracked=0"), PASSED.replace("missing=0", "missing=1"),
                    PASSED.replace("195", "9"), PASSED.replace("195", "9999999999"),
                    PASSED.replace("Some((4700, 4699))", "None"), PASSED.replace("12:36:30", "99:99:99"),
                    "12:36:30 viewport check pass t\n"):
            with self.subTest(bad=bad):
                log.write_text(original.replace(PASSED, bad))
                self.cli(2)
        for bad in (original.replace(REQUIRED, REQUIRED + PASSED).replace(PASSED + "lap 1 end", "lap 1 end"),
                    original.replace(REQUIRED, "").replace(PASSED, REQUIRED + PASSED)):
            log.write_text(bad)
            self.cli(2)
        # Reporter can emit its verdict after the lap-end notification.
        log.write_text(original.replace(PASSED, "").replace("fly deaths", PASSED + "fly deaths"))
        self.cli(0)

    def test_street_height_and_legacy_player_camera(self):
        fixture(self.root, cli=True)
        for folder in self.root.iterdir():
            profile = folder / "profile.txt"
            profile.write_text(profile.read_text() + "BUNT_STREET_ROUTE=test.txt\nBUNT_DRIVE_CAMERA=0\n")
            log = folder / "tp-log.txt"
            log.write_text(log.read_text().replace(MODE, "").replace("up 6 m", "up 1.5 m").replace("detached=true", "detached=false"))
        self.cli(0)
        log.write_text(log.read_text().replace("up 1.5 m", "up 6 m"))
        self.cli(2)

    def test_legacy_is_inspect_only_and_cannot_mix_with_current(self):
        fixture(self.root, legacy=True)
        self.cli(2)
        path = self.root / "A1/tp-log.txt"
        path.write_text(REQUIRED + path.read_text() + PASSED)
        self.cli(2)
        self.root /= "B1"
        report = self.cli(3, "--inspect")
        self.assertIsNone(report["route_blake3"])
        self.assertIn("route_blake3", " ".join(report["blockers"]))
        path = self.root / "tp-log.txt"
        path.write_text(path.read_text() + PASSED)
        self.cli(2, "--inspect")

    def test_flight_and_frame_bounds(self):
        fixture(self.root)
        log = self.root / "A1/tp-log.txt"
        orig = log.read_text()
        for bad in (orig.replace(MODE, ""), orig.replace("camera v2,", "camera v1,"),
                    orig.replace("4700, 4699", f"{2**64}, 4699"), orig.replace(PASSED, "") + PASSED):
            log.write_text(bad)
            self.cli(2)

    def test_lows_and_pacing_preserve_order(self):
        run = gate.metrics([20000] * 3999 + [100000, 200000])
        self.assertAlmostEqual(run["mean_ms"], (3999 * 20 + 300) / 4001)
        self.assertAlmostEqual(run["low_1pct_fps"], 41000 / (39 * 20 + 300))
        self.assertAlmostEqual(run["low_01pct_fps"], 5000 / (3 * 20 + 300))
        smooth = gate.metrics(([18000] * 10 + [32000] * 10) * 120)
        rough = gate.metrics([18000, 32000] * 1200)
        self.assertEqual(smooth["p999_ms"], rough["p999_ms"])
        self.assertEqual((smooth["jumps_over_10ms"], rough["jumps_over_10ms"]), (239, 2399))
        self.assertEqual(rough["jumps_over_10ms_pct"], 100)
        self.assertEqual(gate.metrics([20000, 30000] * 1200)["jumps_over_10ms"], 0)

    def test_pressure_ignores_unscored_rows_and_keeps_idle(self):
        fixture(self.root)
        path = self.root / "A1/perf-1.csv"
        with path.open(newline="") as stream:
            rows = list(csv.reader(stream))
        rows[0].extend(["process_cpu_pct", "ram_private_mb", "pc_free_mb"])
        for j, row in enumerate(rows[1:]):
            row.extend((["99", "1234", "1"] if j <= 5 or j >= 95 else
                        ["0", "0", "512"] if j == 6 else ["", "1000", "6500"]))
        with path.open("w", newline="") as stream:
            csv.writer(stream).writerows(rows)
        report = self.cli(0)["runs"]
        self.assertIsNone(report["B1"]["pressure"]["process_cpu_pct"])
        measured = report["A1"]["pressure"]
        self.assertEqual(measured["process_cpu_pct"]["samples"], 1)
        self.assertEqual(measured["process_cpu_pct"]["max"], 0)
        self.assertEqual(measured["ram_private_mb"]["samples"], 88)
        self.assertEqual(measured["ram_private_mb"]["max"], 1000)
        self.assertEqual(measured["pc_free_mb"]["min"], 512)

    def test_control_and_intervals(self):
        fixture(self.root)
        report = self.cli(0)
        self.assertEqual(report["status"], "TIMING_CLEAR")
        run = report["runs"]["A1"]["metrics"]
        self.assertEqual((run["frames"], run["fps"], run["seconds"], run["p999_ms"]), (4450, 50, 89, 20))

    def drop_samples(self, name, samples):
        start = 1800000000 + 300 * gate.ORDER.index(name)
        rows = []
        for offset, count in samples:
            stamp = datetime.fromtimestamp(start + offset, timezone.utc).isoformat()
            fields = " ".join(f"{key}={count if key == 'classified_drops' else 1}" for key in gate.COUNTERS)
            rows.append(f"{stamp} INFO bunt_gpu::work: optimization work {fields}")
        (self.root / name / "stderr.log").write_text("\n".join(rows))

    def test_one_classified_drop_hidden_by_rounding_needs_review(self):
        fixture(self.root)
        for name in gate.ORDER:
            self.drop_samples(name, [(5, 43), (10, 43 + (name == "B2")), (90, 43 + (name == "B2"))])
        # perflog.rs writes one decimal place for drops per frame.
        path = self.root / "B2/perf-1.csv"
        rows = path.read_text().splitlines()
        cells = rows[10].split(",")
        cells[rows[0].split(",").index("dropped")] = f"{1 / 50:.1f}"
        rows[10] = ",".join(cells)
        path.write_text("\n".join(rows))
        report = self.cli(3)
        self.assertEqual(report["status"], "REVIEW")
        self.assertEqual(report["summary"]["dropped_peak"]["B"]["max"], 0)
        self.assertEqual(report["review"], ["B2 increased observed classified_drops"])
        observed = report["runs"]["B2"]["activity"]["lap"]["classified_window"]
        self.assertEqual((observed["delta"], observed["samples"], observed["span_ms"]), (1, 3, 85000))
        self.drop_samples("A3", [(5, 0), (10, 1), (90, 1)])
        self.cli(0)

    def test_unmatched_counters_and_unscored_edges_do_not_create_drop_evidence(self):
        fixture(self.root)
        for name in gate.ORDER:
            self.drop_samples(name, [(5, 0), (10, 0), (90, 0)])
        self.drop_samples("B2", [(1, 0), (4, 8), (5, 9), (90, 9), (95, 10)])
        self.assertEqual(self.cli(0)["runs"]["B2"]["activity"]["lap"]["classified_window"]["delta"], 0)
        for sample in [[(5, 0)], [(6, 0), (6, 1)], [(8, 0), (6, 1)]]:
            with self.subTest(sample=sample):
                self.drop_samples("B2", sample)
                self.assertIsNone(self.cli(0)["runs"]["B2"]["activity"]["lap"]["classified_window"])
        self.drop_samples("A2", [(10, 9)])
        self.drop_samples("B2", [(5, 0), (10, 1)])
        self.cli(0)

    def test_partial_csv_rows_cannot_supply_a_classified_delta(self):
        fixture(self.root)
        for name in gate.ORDER:
            self.drop_samples(name, [(5, 0), (10, 0), (90, 0)])
        # Shift the CSV half a second earlier. Only 5.5 through 93.5 s score.
        path = self.root / "B2/perf-1.csv"
        header, *rows = path.read_text().splitlines()
        shifted = [str(int(row.split(",", 1)[0]) - 500) + "," + row.split(",", 1)[1] for row in rows]
        path.write_text("\n".join([header, *shifted]))
        self.drop_samples("B2", [(5.25, 0), (5.5, 1), (93.5, 1), (93.75, 2)])
        observed = self.cli(0)["runs"]["B2"]["activity"]["lap"]["classified_window"]
        self.assertEqual(observed, {"delta": 0, "samples": 2, "span_ms": 88000})

    def test_launcher_redactions_need_review_and_preserve_regressions(self):
        fixture(self.root)
        for folder in self.root.iterdir():
            path = folder / "settings-1.txt"
            data = path.read_text(encoding="utf-16")
            data = data.replace(f"BUNT_DRIVE_DIR={folder.name}", "BUNT_DRIVE_DIR=<redacted>")
            data = data.replace(f"BUNT_DRIVE_DONE={folder.name}\\done.txt", "BUNT_DRIVE_DONE=<redacted>")
            path.write_text(data + "BUNT_CACHE_DIR=<redacted>\n", encoding="utf-16")
        self.assertEqual(self.cli(3)["status"], "REVIEW")
        path = self.root / "B1/perf-1.csv"
        data = path.read_text().splitlines()
        row = data[60].split(",")
        row[1] = "20000 " * 25 + "500000"
        row[2] = "500"
        data[60] = ",".join(row)
        path.write_text("\n".join(data))
        self.assertIn("h500", self.cli(1)["failures"])
        path = self.root / "A1/settings-1.txt"
        data = path.read_text(encoding="utf-16").replace(
            "BUNT_DRIVE_DONE=<redacted>", "BUNT_DRIVE_DONE=other"
        )
        path.write_text(data, encoding="utf-16")
        self.cli(2)

    def test_switch_on_one_binary(self):
        fixture(self.root, cli=True, switch=True)
        self.cli(2)
        self.cli(0, "--variable", "BUNT_COPY_SLAB_REUSE")

    def test_savings_do_not_offset_tails(self):
        fixture(self.root, mode="tail")
        report = self.cli(1)
        self.assertIn("p99_ms", report["failures"])
        self.assertAlmostEqual(report["summary"]["p99_ms"]["loss_pct"], 19)
        self.assertEqual(report["summary"]["vram_peak_mib"]["B"]["median"], 6572)
        self.assertEqual(report["summary"]["vram_peak_mib"]["block_deltas"], [-428, -428])

    def test_single_half_second_freeze_survives_medians(self):
        fixture(self.root, mode="freeze")
        report = self.cli(1)
        self.assertEqual(report["failures"], ["h500"])
        self.assertEqual(report["summary"]["h500"]["total_B"], 1)

    def test_same_fps_and_percentiles_reveal_a_long_slow_stretch_across_rows(self):
        fixture(self.root, mode="cadence")
        report = self.cli(3)
        self.assertEqual((report["failures"], report["review"]), ([], [
            "the worst 60 frames in a row take 25.0 % longer in B (1000 to 1250 ms, under 60 fps only in B)"]))
        a, b = [report["runs"][name]["metrics"] for name in ("A1", "B1")]
        for run in (a, b):
            self.assertEqual((run["fps"], run["p999_ms"], run["over_60hz_frames"]), (60, 25, 1780))
        self.assertEqual((a["longest_over_60hz_frames"], a["worst_60_frames_ms"]), (1, 1000))
        self.assertEqual((b["longest_over_60hz_frames"], b["worst_60_frames_ms"]), (40, 1250))
        self.assertEqual(report["summary"]["worst_60_frames_ms"]["block_deltas"], [250, 250])
        self.assertEqual(report["pooled"]["p999_ms"]["block_deltas"], [0, 0])
        self.root /= "B1"
        self.assertEqual(self.cli(3, "--inspect")["metrics"], b)

    def test_a_slightly_slower_stretch_or_one_far_slower_run_are_told_apart(self):
        a = gate.metrics([20000] * 5000)
        a.update(over_budget_rows=0, dropped_peak=0, boundary_max_ms=20, vram_peak_mib=1024, vram_median_mib=900,
                 worst_60_frames_ms=1000)
        def review(*worst):
            runs = {k: {"metrics": dict(a), "window_focus": "verified"} for k in gate.ORDER}
            for name, ms in zip(("A1", "A2", "A3", "A4", "B1", "B2", "B3", "B4"), worst):
                runs[name]["metrics"]["worst_60_frames_ms"] = ms
            return gate.assess(runs)["review"]
        # No longer by the limit, or no longer than an A run was: nothing to say.
        self.assertEqual(review(1000, 1000, 1000, 1000, 1080, 1080, 1080, 1080), [])
        self.assertEqual(review(1000, 1000, 1000, 1200, 1100, 1100, 1100, 1100), [])
        self.assertEqual(review(1300, 1300, 1300, 1300, 1000, 1000, 1000, 1000), [])
        self.assertEqual(review(1000, 1000, 1000, 1000, 1000, 1000, 1000, 1250), [])
        self.assertIn("8.1 % longer in B (1000 to 1081 ms, under 60 fps only in B)",
                      review(1000, 1000, 1000, 1000, 1081, 1081, 1081, 1081)[0])
        self.assertIn("(1200 to 1400 ms)", review(1200, 1200, 1200, 1200, 1400, 1400, 1400, 1400)[0])
        self.assertIn("one run of B has a far slower stretch than any of A (its worst 60 frames in a row take 1251 ms",
                      review(1000, 1000, 1000, 1000, 1000, 1000, 1000, 1251)[0])

    def test_60hz_uses_raw_microseconds_and_includes_first_and_last_windows(self):
        self.assertEqual(gate.cadence([16666, 16667] * 30), {
            "over_60hz_frames": 30, "longest_over_60hz_frames": 1, "worst_60_frames_ms": 999.99,
        })
        for samples in ([500000] + [10000] * 99, [10000] * 99 + [500000]):
            self.assertEqual(gate.cadence(samples)["worst_60_frames_ms"], 1090)
        self.assertEqual(gate.cadence([10000] * 100)["longest_over_60hz_frames"], 0)

    def test_one_block_is_only_a_screen(self):
        fixture(self.root, runs=4)
        self.cli(3)

    def test_pooled_tails_use_nearest_rank_over_every_interval_of_an_arm(self):
        # 60 ms frames. A1 is longer than A2. Pooling counts frames, whichever run they came from.
        slow = {"A1": [70000, 80000, 90000], "A3": [100000]}
        sizes = {"A1": 700, "A2": 300}
        intervals = {
            name: [60000] * (sizes.get(name, 500) - len(slow.get(name, []))) + slow.get(name, [])
            for name in gate.ORDER
        }
        report = gate.pool(intervals)
        self.assertEqual(report["frames"], {"A": 2000, "B": 2000})
        # 2,000 intervals: sorted index ceil(0.999 * 2000) - 1 = 1997 is the third slowest.
        self.assertEqual(report["p999_ms"]["A"], 80)
        # Each block has 1,000 intervals and index 998, the second slowest: 80 ms, then 60 ms.
        self.assertEqual(report["p999_ms"]["block_deltas"], [-20, 0])
        self.assertEqual(report["p999_ms"]["loss_pct"], -25)
        # Index ceil(0.99 * 2000) - 1 = 1979 is the 21st slowest, an ordinary frame.
        self.assertEqual(report["p99_ms"], {"A": 60, "B": 60, "block_deltas": [0, 0], "loss_pct": 0})
        self.assertEqual(report["max_ms"], {"A": 100, "B": 60, "block_deltas": [-30, -40]})

    def test_one_slow_run_moves_pooled_p999_and_asks_for_review_while_the_median_stays(self):
        fixture(self.root, mode="burst")
        report = self.cli(3)
        self.assertEqual((report["failures"], report["review"]), ([], ["wide spread in p999_ms",
            "pooled p999_ms is 100.0 % worse in B over all frames (20 to 40 ms, limit 15 %) "
            "while the medians of the runs stay within it"]))
        row = report["summary"]["p999_ms"]
        self.assertEqual((row["B"]["median"], row["B"]["max"], row["loss_pct"]), (20, 40, 0))
        self.assertEqual(row["block_deltas"], [10, 0])
        pooled = report["pooled"]
        self.assertEqual(pooled["frames"], {"A": 17800, "B": 17780})
        # B2 holds 20 frames of 40 ms. Index ceil(0.999 * 17780) - 1 is the 18th slowest of the arm.
        self.assertEqual(pooled["p999_ms"], {"A": 20, "B": 40, "block_deltas": [20, 0], "loss_pct": 100})
        self.assertEqual(pooled["p99_ms"], {"A": 20, "B": 20, "block_deltas": [0, 0], "loss_pct": 0})
        self.assertEqual(pooled["max_ms"], {"A": 20, "B": 40, "block_deltas": [20, 0]})

    def test_pooled_loss_above_the_per_run_limit_needs_review(self):
        fixture(self.root, mode="pooled_only")
        report = self.cli(3)
        self.assertEqual((report["status"], report["failures"]), ("REVIEW", []))
        self.assertEqual(len(report["review"]), 1)
        self.assertIn("pooled p999_ms is 20.0 % worse in B over all frames (20 to 24 ms, limit 15 %)", report["review"][0])
        self.assertAlmostEqual(report["summary"]["p999_ms"]["loss_pct"], 14)
        self.assertEqual(report["pooled"]["p999_ms"]["loss_pct"], 20)

    def test_single_block_pools_two_runs_per_arm(self):
        fixture(self.root, mode="burst", runs=4)
        report = self.cli(1)
        self.assertEqual(report["failures"], ["p999_ms"])
        pooled = report["pooled"]
        self.assertEqual(pooled["frames"], {"A": 8900, "B": 8880})
        self.assertEqual(pooled["p999_ms"], {"A": 20, "B": 40, "block_deltas": [20], "loss_pct": 100})

    def test_pooled_cadence_keeps_route_pressure_and_lost_work_review(self):
        fixture(self.root, mode="cadence")
        for name in gate.ORDER:
            self.drop_samples(name, [(5, 0), (90, int(name == "B2"))])
        report = self.cli(3)
        self.assertEqual(report["review"][0], "B2 increased observed classified_drops")
        self.assertIn("the worst 60 frames in a row", report["review"][1])
        self.assertEqual(report["route_blake3"], ROUTE)
        self.assertEqual(report["pooled"]["frames"], {"A": 21360, "B": 21360})
        self.assertEqual(report["pooled"]["p999_ms"]["block_deltas"], [0, 0])
        b = report["runs"]["B2"]
        self.assertEqual(b["pressure"]["vram_used_mb"]["samples"], 89)
        self.assertEqual(b["metrics"]["low_01pct_fps"], 40)
        self.assertEqual(b["metrics"]["longest_over_60hz_frames"], 40)
        self.assertEqual(b["metrics"]["worst_60_frames_ms"], 1250)

    def test_pooled_section_is_appended_and_other_reports_keep_their_keys(self):
        fixture(self.root, cli=True, switch=True)
        report = self.cli(0, "--variable", "BUNT_COPY_SLAB_REUSE")
        self.assertEqual(list(report), ["variable", "route", "route_blake3", "engines", "status",
                                        "failures", "review", "summary", "runs", "pooled", "beside_verdict"])
        self.assertEqual(list(report["pooled"]), ["frames", *gate.POOLED])
        self.assertEqual(list(report["summary"]["p999_ms"]),
                         ["A", "B", "block_deltas", "baseline_range", "loss_pct"])
        run = ["route_blake3", "start_ms", "end_ms", "sha256", "metrics", "activity", "pressure",
               "blockers", "redacted", "window_focus"]
        self.assertEqual(list(report["runs"]["A1"]), run)
        self.assertEqual(list(self.cli(2)), ["status", "reason"])
        self.root = self.root / "B1"
        self.assertEqual(list(self.cli(3, "--inspect")), ["status", "engine", "route", *run])

    def test_added_columns_score_as_before_wherever_they_stand(self):
        fixture(self.root, focus=False)
        old = self.cli(3)
        unproven = ["window focus not recorded in any run: show separately that the game was in front throughout"]
        self.assertEqual((old["status"], old["failures"], old.pop("review")), ("REVIEW", [], unproven))
        self.assertNotIn("window_focus", json.dumps(old))
        for name in old["runs"]:
            newer_columns(self.root / name, first=name in ("A1", "B1"))
        new = self.cli(0)
        self.assertEqual({run.pop("window_focus") for run in new["runs"].values()}, {"verified"})
        self.assertEqual((new.pop("status"), new.pop("review")), ("TIMING_CLEAR", []))
        del old["status"]
        for report in (old, new):
            for run in report["runs"].values():
                del run["sha256"]
        self.assertEqual(old, new)

    def test_focus_recorded_by_one_build_needs_review_and_by_one_run_is_invalid(self):
        fixture(self.root, focus=False)
        for name in ("B1", "B2", "B3", "B4"):
            newer_columns(self.root / name)
        report = self.cli(3)
        self.assertEqual((report["status"], report["failures"], report["review"]),
                         ("REVIEW", [], ["window focus not recorded in A1, A2, A3, A4, needs separate evidence"]))
        newer_columns(self.root / "A2")
        self.assertRegex(self.cli(2)["reason"], "A2: perf CSV columns differ between runs of one engine")

    def test_one_binary_cannot_record_focus_in_one_arm_only(self):
        fixture(self.root, cli=True, switch=True, focus=False)
        for name in ("B1", "B2", "B3", "B4"):
            newer_columns(self.root / name)
        self.assertRegex(self.cli(2, "--variable", "BUNT_COPY_SLAB_REUSE")["reason"], "B1: perf CSV columns")

    def test_lost_focus_invalidates_the_comparison(self):
        fixture(self.root, focus=False)
        for name in ("A1", "B1", "B2", "A2", "A3", "B3", "B4", "A4"):
            newer_columns(self.root / name, "0" if name == "B3" else "1")
        self.assertEqual(self.cli(2)["reason"], "B3: game window focus lost or unverified")

    def set_everywhere(self, line, *names):
        for name in names or gate.ORDER:
            path = next(iter((self.root / name).glob("settings*.txt")), self.root / name / "profile.txt")
            coding = "utf-16" if path.name.startswith("settings") else "utf-8"
            path.write_text(path.read_text(encoding=coding) + line + "\n", encoding=coding)

    def test_background_mode_needs_the_background_in_every_second_of_every_run(self):
        fixture(self.root, focus="0")
        # Without the option nothing changes.
        self.assertEqual(self.cli(2)["reason"], "A1: game window focus lost or unverified")
        report = self.cli(3, "--background")
        self.assertEqual((report["status"], report["focus"], report["failures"], report["review"]),
                         ("REVIEW", "background", [], [gate.BACKGROUND]))
        self.assertEqual({run["window_focus"] for run in report["runs"].values()}, {"background"})
        path = self.root / "B3/perf-1.csv"
        kept = path.read_text()
        for row, value in ((3, "1"), (40, "1"), (40, ""), (40, "unknown"), (94, "1")):
            lines = kept.splitlines()
            self.assertTrue(lines[row].endswith(",0"))
            lines[row] = lines[row][:-1] + value
            path.write_text("\n".join(lines) + "\n")
            with self.subTest(row=row, value=value):
                self.assertRegex(self.cli(2, "--background")["reason"], "^B3: not in the background throughout")
        # After the lap it may come back to the front.
        lines = kept.splitlines()
        lines[96] = lines[96][:-1] + "1"
        path.write_text("\n".join(lines) + "\n")
        self.cli(3, "--background")

    def test_background_and_foreground_runs_never_mix(self):
        fixture(self.root)
        self.cli(0)
        self.assertRegex(self.cli(2, "--background")["reason"], "^A1: not in the background throughout")
        for name in gate.ORDER:
            if name.startswith("B"):
                path = self.root / name / "perf-1.csv"
                path.write_text(path.read_text().replace(",5120,1", ",5120,0"))
        self.assertRegex(self.cli(2)["reason"], "^B1: game window focus lost")
        self.assertRegex(self.cli(2, "--background")["reason"], "^A1: not in the background throughout")

    def test_a_frame_limit_for_the_background_invalidates_laps_measured_there(self):
        fixture(self.root, focus="0")
        for value in ("0", "4", "61", "off", "240"):
            # What the engine does not take for a limit.
            self.assertIsNone(gate.background_limit({"BUNT_BACKGROUND_FPS": value}), value)
        for value in ("5", "15", "+30", "60"):
            self.assertIn("limits the frames", gate.background_limit({"BUNT_BACKGROUND_FPS": value}), value)
        self.assertIn("cannot be ruled out", gate.background_limit({"BUNT_BACKGROUND_FPS": "<redacted>"}))
        self.assertIsNone(gate.background_limit({}))
        self.set_everywhere("BUNT_BACKGROUND_FPS=0")
        self.cli(3, "--background")
        self.set_everywhere("BUNT_PAUSE_FPS=60")
        self.cli(3, "--background")

    def test_a_background_limit_in_one_arm_is_enough_and_does_not_matter_in_front(self):
        for arms, first in (("B", "B1"), ("AB", "A1")):
            with tempfile.TemporaryDirectory() as root:
                self.root = Path(root)
                fixture(self.root, focus="0")
                self.set_everywhere("BUNT_BACKGROUND_FPS=15", *(n for n in gate.ORDER if n[0] in arms))
                self.assertEqual(self.cli(2, "--background")["reason"],
                                 f"{first}: BUNT_BACKGROUND_FPS=15 limits the frames of a game in the background")
        with tempfile.TemporaryDirectory() as root:
            self.root = Path(root)
            fixture(self.root)
            self.set_everywhere("BUNT_BACKGROUND_FPS=15")
            self.cli(0)

    def test_an_old_engine_without_the_column_is_named_in_background_mode(self):
        fixture(self.root, focus=False)
        for name in gate.ORDER:
            if name.startswith("B"):
                newer_columns(self.root / name, "0")
        report = self.cli(3, "--background")
        self.assertEqual(report["review"], [gate.BACKGROUND,
            "window focus not recorded in A1, A2, A3, A4: the runner's record has to show the same background state "
            "there"])
        self.set_everywhere("BUNT_BACKGROUND_FPS=30", "A1", "A2", "A3", "A4")
        self.assertRegex(self.cli(2, "--background")["reason"], "^A1: BUNT_BACKGROUND_FPS=30")

    def test_background_mode_keeps_regressions_and_the_other_findings(self):
        fixture(self.root, mode="tail", focus="0")
        report = self.cli(1, "--background")
        self.assertEqual((report["status"], report["focus"]), ("REGRESSION", "background"))
        self.assertIn("p99_ms", report["failures"])
        self.root /= "A1"
        run = self.cli(3, "--inspect", "--background")
        self.assertEqual((run["focus"], run["window_focus"]), ("background", "background"))
        self.assertRegex(self.cli(2, "--inspect")["reason"], "focus lost")

    def test_same_camera_path_with_another_scene_needs_review(self):
        fixture(self.root)
        def prepare(kinds):
            for folder, kind in kinds.items():
                path = self.root / folder / "tp-log.txt"
                text = path.read_text()
                for lines in SETUP.values():
                    text = text.replace(lines, "")
                path.write_text(text.replace(MODE, SETUP.get(kind, "") + MODE))
        arms = ("A1", "B1", "B2", "A2", "A3", "B3", "B4", "A4")
        prepare({name: "old" if name[0] == "A" else "new" for name in arms})
        report = self.cli(3)
        self.assertEqual(report["failures"], [])
        self.assertRegex(report["review"][0], "drive setup in B1, B2, B3, B4 differs from A1")
        self.assertEqual(report["runs"]["A1"]["drive_setup"], {"police_cleared": False, "clock": "frozen"})
        self.assertEqual(report["runs"]["B1"]["drive_setup"], {"police_cleared": True, "clock": "paused"})
        for kind in SETUP:
            prepare(dict.fromkeys(arms, kind))
            self.cli(0)

    def test_diagnostics_visible_but_excluded_from_comparison(self):
        fixture(self.root, cli=True)
        path = self.root / "B1" / "profile.txt"
        path.write_text(path.read_text() + "BUNT_VRAM_TRACE=1\n")
        self.cli(2)
        self.root = self.root / "B1"
        self.assertIn("BUNT_VRAM_TRACE", self.cli(3, "--inspect")["blockers"])

    def test_exact_budget_and_noisy_measurements(self):
        a = gate.metrics([20000] * 5000)
        a.update(
            over_budget_rows=0, dropped_peak=0, boundary_max_ms=20, vram_peak_mib=1024, vram_median_mib=900
        )
        b = {**a, "p99_ms": 22.4, "fps": 48.5}
        runs = {k: {"metrics": a if k.startswith("A") else b, "window_focus": "verified"} for k in gate.ORDER}
        self.assertEqual(gate.assess(runs)["status"], "TIMING_CLEAR")
        runs["B1"] = {**runs["B1"], "metrics": {**b, "fps": 45}}
        self.assertEqual(gate.assess(runs)["status"], "REVIEW")

    def test_hitch_rates_are_time_weighted(self):
        a = gate.metrics([20000] * 6000)
        a.update(
            over_budget_rows=0, dropped_peak=0, boundary_max_ms=20, vram_peak_mib=1024, vram_median_mib=900
        )
        runs = {k: {"metrics": a.copy()} for k in gate.ORDER}
        runs["B1"]["metrics"].update(h100=4)
        self.assertEqual(gate.assess(runs)["status"], "REVIEW")
        runs["B1"]["metrics"].update(h100=5)
        self.assertIn("h100", gate.assess(runs)["failures"])

    def test_memory_growth_requires_review_even_under_budget(self):
        fixture(self.root)
        for folder in self.root.glob("B[0-9]"):
            path = folder / "perf-1.csv"
            path.write_text(path.read_text().replace(",6572,", ",7500,"))
        report = self.cli(3)
        self.assertEqual(report["summary"]["over_budget_rows"]["B"]["max"], 0)
        self.assertEqual(report["summary"]["vram_peak_mib"]["block_deltas"], [500, 500])

    def test_missing_or_mismatched_evidence(self):
        fixture(self.root)
        for file, old, bad in [
            ("tp-log.txt", "(finished)", "(stopped)"),
            ("tp-log.txt", "seen 0", "seen 1"),
            ("tp-log.txt", "speed=50", "speed=80"),
            ("done.txt", "drive benchmark done", "STOP"),
            ("settings-1.txt", "1080p", "720p"),
            ("settings-1.txt", "BUNT_FRAME_RATE=60", "BUNT_GPU_TIMING=0"),
            ("settings-1.txt", "BUNT_FRAME_RATE=60", "BUNT_FRAME_RATE=60\nBUNT_FRAME_RATE=60"),
            ("perf-1.csv", "present_us", "present_p99_ms"),
            ("perf-1.csv", "20000 20000", "0 20000"),
            ("perf-1.csv", "20000 20000", "1000 1000"),
            ("perf-1.csv", "20.0,4,0", "20.0,4,1"),
            ("perf-1.csv", "20.0,4,0", "nan,4,0"),
            ("perf-1.csv", ",7800,0", ",0,0"),
        ]:
            with self.subTest(file=file, bad=bad):
                path = self.root / "B1" / file
                encoding = "utf-16" if file.startswith("settings") else "utf-8"
                orig = path.read_text(encoding=encoding)
                self.assertIn(old, orig)
                path.write_text(orig.replace(old, bad), encoding=encoding)
                with self.assertRaises(ValueError):
                    gate.compare(self.root, "engine")
                path.write_text(orig, encoding=encoding)

    def drift_csv(self, edits, shift=0):
        # 64 complete seconds after trimming, plus a row after the end.
        rows = ["unix_ms,present_us,present_max_ms,shader_cache_misses,pipelines_making,"
                "vram_used_mb,vram_budget_mb,dropped"]
        for second in range(71):
            values = [20_000] * 40 + [100_000, 100_000]
            if second in edits:
                values = edits[second]
            stamp = (second + 1) * 1000 - shift
            rows.append(f"{stamp},{' '.join(map(str, values))},{max(values) / 1000},0,0,7000,7800,0")
        return "\n".join(rows)

    def test_cumulative_drift_rejects_lost_added_and_compensating_intervals(self):
        clean = gate.score(self.drift_csv({}), 1000, 70000)
        self.assertEqual((clean["seconds"], clean["fps"], clean["h100"]), (64, 42, 128))
        # One missing 100 ms interval per row stays under the row tolerance
        # and leaves present_max_ms unchanged. An aggregate check alone can
        # miss a later block of padded rows that cancels the deficit.
        short = [20_000] * 40 + [100_000]
        long = short + [100_000, 100_000]
        lost = dict.fromkeys(range(11, 35), short)
        extra = dict.fromkeys(range(35, 59), long)
        for edits in (lost, extra, {**lost, **extra}):
            kept = []
            with self.assertRaisesRegex(ValueError, "cumulative"):
                gate.score(self.drift_csv(edits), 1000, 70000, kept, with_window=True)
            self.assertEqual(kept, [])

    def test_cumulative_drift_allows_microsecond_truncation_and_bounded_jitter(self):
        # 42 intervals per row. Only the negative bound gets an allowance
        # for truncation. An exact boundary is allowed in both directions.
        for sign in (-1, 1):
            values = [20_000 + sign * 2_500] * 40 + [100_000] * 2
            edits = {6: values}
            for second in range(7, 70):
                edits[second] = [20_000] * 40 + [100_000] * 2
            edits[69][0:2] = [20_000 + sign * 12_500] * 2
            if sign < 0:
                edits = {i: [us - 1 for us in row] for i, row in edits.items()}
            self.assertEqual(gate.score(self.drift_csv(edits), 1000, 70000)["rows"], 64)
            edits[69][0] += sign
            with self.assertRaisesRegex(ValueError, "cumulative"):
                gate.score(self.drift_csv(edits), 1000, 70000)
        jitter = {i: [20_000 + (-1) ** i * 2_500] * 40 + [100_000] * 2 for i in range(6, 70)}
        self.assertEqual(gate.score(self.drift_csv(jitter), 1000, 70000)["seconds"], 64)

    def test_cumulative_drift_excludes_partial_edges_and_keeps_boundary_checks(self):
        short = [20_000] * 40 + [100_000]
        edits = {6: short, 70: short}
        metrics, window, _ = gate.score(self.drift_csv(edits, shift=500), 1000, 70000, with_window=True)
        self.assertEqual((window, metrics["rows"], metrics["boundary_max_ms"]), ((6500, 69500), 63, 100))
        edits[70] = short[:-1]
        with self.assertRaisesRegex(ValueError, "interval/time mismatch"):
            gate.score(self.drift_csv(edits, shift=500), 1000, 70000)

    def test_cumulative_drift_makes_comparison_invalid_before_pooling(self):
        fixture(self.root)
        path = self.root / "B2/perf-1.csv"
        rows = path.read_text().splitlines()
        for i in range(20, 44):
            rows[i] = rows[i].replace("20000 " * 5, "", 1)
        path.write_text("\n".join(rows))
        report = self.cli(2)
        self.assertEqual(report["status"], "INVALID")
        self.assertIn("B2:", report["reason"])
        self.assertIn("cumulative", report["reason"])
        self.assertNotIn("pooled", report)

    def test_coverage_and_time_order(self):
        fixture(self.root)
        path = self.root / "B1" / "perf-1.csv"
        lines = path.read_text().splitlines(keepends=True)
        for rows in (lines[:-4], lines[:30] + lines[31:], lines[:20] + lines[19:]):
            path.write_text("".join(rows))
            with self.assertRaises(ValueError):
                gate.compare(self.root, "engine")
        path.write_text("".join(lines))
        (self.root / "B1").rename(self.root / "tmp")
        (self.root / "B2").rename(self.root / "B1")
        (self.root / "tmp").rename(self.root / "B2")
        self.cli(2)

    def test_hitch_boundaries_and_nearest_rank(self):
        run = gate.metrics([20000] * 3996 + [49999, 50000, 100000, 500000])
        self.assertEqual((run["h50"], run["h100"], run["h500"], run["p999_ms"]), (3, 2, 1, 20))
        self.assertAlmostEqual(run["h50_per_min"], 180 / run["seconds"])


if __name__ == "__main__":
    unittest.main()
