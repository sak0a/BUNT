"""Synthetic laps for turns.py. No game, installation, network or GPU required.

The laps have what makes two real ones differ: the street, a slow wander, jitter that goes on from frame to
frame, stalls. Nothing here is a measurement.
"""

import importlib.util
import json
import math
import random
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / ".agents/skills/jaxe-performance/scripts/turns.py"
SPEC = importlib.util.spec_from_file_location("jaxe_turns", SCRIPT)
turns = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(turns)

# Written by crates/jaxe-gpu/src/turns/tests.rs, which holds the engine to it.
ENGINE_ROWS = ROOT / "crates/jaxe-gpu/src/turns/rows.csv"
PLAN = dict(feature="barriers", frames=32, guard=8, offset=1, seed=1, tells="acted")


def street(rng, seconds=117.4, ramp=0, rhythm=0, period=1):
    """The frame times of a lap in us. `ramp`: heavier by that much at its end. `rhythm`: up and down by that
    much every `period` frames."""
    times, at, wander, jitter = [], 0, 0, 0
    phases = [rng.random() * math.tau for _ in range(3)]
    while at < seconds * 1e6:
        x = at / (seconds * 1e6)
        us = 14000 + ramp * x + sum(size * math.sin(math.tau * turns_ * x + phase) for size, turns_, phase
                                    in zip((1500, 900, 500), (3, 11, 37), phases))
        wander = 0.995 * wander + rng.gauss(0, 90)
        jitter = 0.5 * jitter + rng.gauss(0, 900)
        us += wander + jitter + (rhythm if len(times) % period < period / 2 else -rhythm)
        if rng.random() < 0.012:
            us += rng.expovariate(1 / 5000)
        if rng.random() < 0.0006:
            us += 8000 + rng.expovariate(1 / 20000)
        times.append(max(6000, int(us)))
        at += times[-1]
    return times


def by_turns(times, rng, effect=0, lag=0, slow=0, plan=PLAN, lots=True):
    """`times` driven by turns. `effect`: us that B adds. `lag`: frames it takes to come and go. `slow`: us that B
    adds to frames that are slow already. `lots`: whether the order of each block is drawn."""
    frames = [turns.Frame(us, draws=4000 + i % 7) for i, us in enumerate(times)]
    turns.pretend(frames, plan["frames"], plan["guard"], rng if lots else Fixed())
    state = 0
    for f in frames:
        state += (f.on - state) / (lag or 1)
        f.us += int(effect * state) + (slow if f.on and f.us > 18000 else 0)
        f.asked, f.acted = f.turn is not None, f.on
    return frames


class Fixed:
    """Lots that always fall the same."""
    def randrange(self, _):
        return 0

    def random(self):
        return 0.9


def judged(*laps, plan=PLAN, draws=1200):
    return turns.judge([turns.blocks_of(turns.turns_of(frames, plan)) for frames in laps], draws=draws)


def told(result):
    """Whether it reports a difference: the two questions that decide."""
    return bool(result["typical_ms"]["resolved"] or result["slowest"]["resolved"])


class JudgeTests(unittest.TestCase):
    def test_no_effect_is_not_reported_in_95_of_100_laps(self):
        reported = carried = 0
        for seed in range(100):
            rng = random.Random(seed)
            result = judged(by_turns(street(rng), rng))
            reported += told(result)
            carried += bool(result["settling"]["resolved"] or result["lasting"]["resolved"])
        self.assertLessEqual(reported, 5)
        self.assertLessEqual(carried, 5)

    def test_a_known_effect_is_recovered_with_its_sign_and_size(self):
        for effect in (-300, 300):
            held = found = 0
            for seed in range(50):
                rng = random.Random(seed)
                r = judged(by_turns(street(rng), rng, effect))["typical_ms"]
                held += r["low"] <= effect / 1000 <= r["high"]
                found += r["resolved"] == (1 if effect > 0 else -1)
                self.assertNotEqual(r["resolved"], -1 if effect > 0 else 1)
            self.assertGreaterEqual(held, 46)
            self.assertGreaterEqual(found, 48)

    def test_several_laps_tell_what_one_cannot(self):
        def at(laps, seed):
            made = []
            for lap in range(laps):
                rng = random.Random(1000 * seed + lap)
                made.append(by_turns(street(rng), rng, -120))
            return judged(*made)["typical_ms"]["resolved"] == -1
        one, four = (sum(at(laps, seed) for seed in range(12)) for laps in (1, 4))
        self.assertLess(one, 8)
        self.assertGreaterEqual(four, 10)

    def test_drift_and_rhythm_of_the_route_are_not_an_effect(self):
        for route in (dict(ramp=8000), dict(rhythm=600, period=128), dict(rhythm=600, period=64)):
            reported = 0
            for seed in range(40):
                rng = random.Random(seed)
                reported += told(judged(by_turns(street(rng, **route), rng)))
            self.assertLessEqual(reported, 4, route)
        # Turns in one fixed order take a rhythm of their own length for an effect. That is why lots are drawn.
        rng = random.Random(1)
        rhythm = [15000 + (600 if (i + 96) % 128 < 64 else -600) + rng.randrange(800) for i in range(9000)]
        self.assertTrue(judged(by_turns(rhythm, None, lots=False))["typical_ms"]["resolved"])
        self.assertFalse(judged(by_turns(rhythm, random.Random(2)))["typical_ms"]["resolved"])

    def test_what_lasts_into_the_next_turn_is_noticed(self):
        """Slow to come and go within a turn, and over more than one."""
        for lag, least in ((25, 18), (60, 18)):
            seen = 0
            for seed in range(20):
                rng = random.Random(seed)
                r = judged(by_turns(street(rng), rng, -1500, lag=lag))
                seen += bool(r["settling"]["resolved"] or r["lasting"]["resolved"])
            self.assertGreaterEqual(seen, least, lag)
        # Gone within the guard frames: nothing to notice.
        seen = 0
        for seed in range(20):
            rng = random.Random(seed)
            r = judged(by_turns(street(rng), rng, -1500, lag=2))
            seen += bool(r["settling"]["resolved"] or r["lasting"]["resolved"])
        self.assertLessEqual(seen, 2)

    def test_slower_slow_frames_are_counted_and_leave_the_frame_time_alone(self):
        found = 0
        for seed in range(20):
            rng = random.Random(seed)
            r = judged(by_turns(street(rng), rng, slow=6000))
            found += r["slowest"]["resolved"] == 1 and r["p99_ms"]["b_minus_a"] > 1
            self.assertLess(abs(r["typical_ms"]["b_minus_a"]), 0.3)
        self.assertGreaterEqual(found, 14)

    def test_a_stall_of_seconds_does_not_decide(self):
        rng = random.Random(3)
        frames = by_turns(street(rng), rng, -400)
        slow = next(f for f in frames[4000:] if f.on and not f.guard)
        slow.us = 2_000_000
        r = judged(frames)
        self.assertEqual(r["typical_ms"]["resolved"], -1)
        self.assertGreater(r["mean_ms"]["b_minus_a"], 0)
        self.assertLess(r["mean_ms"]["low"], 0)


# What a drive leaves beside the CSV (crates/jaxe-hle/src/benchfly.rs), as in test_performance.py.
SETUP = ("12:34:49 drive police cleanup before camera clears=1 peak_wanted=0 peak_score=0 witnesses_seen=false\n"
         "12:34:50 clock 12 0 freeze -> clock: set and {}; 12:00:00 at once\n")
LOG = ("route: 6 points, 4698.6 m a lap, 1 laps, speed=40, up 6 m\n{setup}"
       "12:34:55 detached camera v2, route heading, pitch -8 deg\n"
       "12:34:56 viewport check required route_blake3={route}\n"
       "lap 1 start unix={start}.000 utc=test\n"
       "12:36:30 viewport check pass tracked=195 samples=195 missing=0 stalled=false last_frames=Some((4700, 4699))\n"
       "12:36:30 detached=true camera mismatches=0\n"
       "lap 1 end unix={end}.000 utc=test (finished)\n"
       "fly: finished: 1 lap(s), 4698.6 m in 4700 frames unix={end}.000 frame 5000\n"
       "fly deaths/respawns seen 0 (must be 0; clean)\n")
START = 1_800_000_000


def token(f):
    if f.turn is None:
        return "-"
    return f"{f.turn}{('AB' if not f.guard else 'ab')[f.on]}{'+' if f.acted else '.' if f.asked else ''}"


def drive(root, name, frames, plan=PLAN, *, cells=None, header=None, setup=SETUP.format("paused"), engine="a",
          settings="", route="0123456789abcdef" * 4, turned="barriers"):
    """A run folder of an isolated CLI drive. `cells`: column -> (row number, its cell) -> cell."""
    folder = root / name
    (folder / "logs").mkdir(parents=True)
    end = START + 117
    (folder / "done.txt").write_text("drive benchmark done")
    (folder / "tp-log.txt").write_text(LOG.format(setup=setup, route=route, start=START, end=end))
    asked = f"JAXE_TURNS={turned}\n" if turned else ""
    (folder / "profile.txt").write_text(
        f"{engine * 64}\nrun fixture\nJAXE_DRIVE_BENCH=1\nJAXE_DRIVE_LAPS=1\nJAXE_PERF_LOG=1\nJAXE_DRIVE_SPEED=40\n"
        f"JAXE_DRIVE_DIR={name}\nJAXE_DRIVE_DONE={name}\\done.txt\nJAXE_FRAME_RATE=0\nJAXE_VSYNC=0\n{asked}{settings}")
    columns = ["unix_ms", "present_us", "present_max_ms", "shader_cache_misses", "pipelines_making", "vram_used_mb",
               "vram_budget_mb", "dropped", "window_foreground"]
    text = ("feature={feature} frames={frames} guard={guard} offset={offset} seed={seed} tells={tells}".format(**plan)
            if plan else None)
    columns += turns.COLUMNS if plan else ()
    rows, at, now = [], 0, START * 1_000_000
    while at < len(frames):
        row, us = [], 0
        while at < len(frames) and us < 1_000_000:
            row.append(frames[at])
            us += row[-1].us
            at += 1
        now += us
        values = dict(unix_ms=now // 1000, present_us=" ".join(str(f.us) for f in row),
                      present_max_ms=max(f.us for f in row) / 1000, shader_cache_misses=4, pipelines_making=0,
                      vram_used_mb=7000, vram_budget_mb=15000, dropped=0, window_foreground=1, turn_plan=text,
                      turn=" ".join(map(token, row)), turn_draws=" ".join(str(f.draws) for f in row))
        for column, change in (cells or {}).items():
            values[column] = change(len(rows), values[column])
        rows.append(",".join(str(values[c]) for c in columns))
    first = {**dict.fromkeys(columns, ""), "unix_ms": START * 1000 - 20, "shader_cache_misses": 4,
             "present_us": "20000", "present_max_ms": 20, "pipelines_making": 0, "window_foreground": 1}
    lines = [",".join(columns), ",".join(str(first[c]) for c in columns), *rows]
    (folder / "logs/perf-1.csv").write_text("\n".join(lines) + "\n")
    return folder


class RunTests(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name)

    def frames(self, seed=1, effect=0, **more):
        rng = random.Random(seed)
        return by_turns(street(rng, seconds=150), rng, effect, **more)

    def cli(self, *args, expected=0):
        run = subprocess.run([sys.executable, "-B", str(SCRIPT), *map(str, args)], capture_output=True, text=True)
        self.assertEqual(run.returncode, expected, run.stdout + run.stderr)
        self.assertEqual(run.stderr, "")
        return run.stdout

    def refused(self, reason, *folders):
        with self.assertRaisesRegex(ValueError, reason):
            turns.evaluate(list(folders))

    def test_a_lap_with_an_effect_and_one_without(self):
        faster = drive(self.root, "faster", self.frames(1, -400))
        slower = drive(self.root, "slower", self.frames(1, 400))
        nothing = drive(self.root, "nothing", self.frames(1))
        text = self.cli(faster)
        self.assertRegex(text, r"^FASTER: barriers, \d\d blocks of 4 x 32 frames \(8 of each left out\), 1 lap")
        self.assertRegex(text, r"That is \+[23]\.\d+ % frames")
        self.assertIn("SLOWER", self.cli(slower, expected=1))
        text = self.cli(nothing, expected=3)
        self.assertTrue(text.startswith("NOT_RESOLVED"), text)
        self.assertRegex(text, r"An effect under about 0\.\d+ ms \(\d\.\d %\) would not have shown")
        report = json.loads(self.cli(faster, "--json"))
        self.assertEqual((report["status"], report["turn_frames"], report["runs"][0]["run"]), ("FASTER", 32, "faster"))
        self.assertGreater(report["frames"]["A"], 2500)
        self.assertEqual(report["frames"]["A"], report["frames"]["B"])

    def test_the_same_twice_is_clean_or_condemns_the_setup(self):
        same = {**PLAN, "feature": "same", "tells": "nothing"}
        clean = drive(self.root, "clean", self.frames(1), same, turned="same,32,8")
        self.assertIn("SAME_CLEAN: same", self.cli(clean))
        broken = drive(self.root, "broken", self.frames(1, -400), same, turned="same")
        self.assertIn("this setup cannot be trusted", self.cli(broken, expected=3))

    def test_laps_are_pooled_only_when_nothing_else_differs(self):
        one = drive(self.root, "one", self.frames(1, -400))
        two = drive(self.root, "two", self.frames(2, -400), {**PLAN, "seed": 9, "offset": 30})
        report = turns.evaluate([one, two])
        self.assertEqual((report["status"], len(report["runs"])), ("FASTER", 2))
        self.assertEqual(report["blocks"], sum(r["blocks"] for r in report["runs"]))
        for name, change, reason in (
            ("engine", dict(engine="b"), "laps differ in engine"),
            ("setup", dict(setup=SETUP.format("frozen")), "laps differ in drive_setup"),
            ("route", dict(route="f" * 64), "laps differ in route_blake3"),
            ("switch", dict(settings="JAXE_RT_WHOLE=1\n"), "laps differ in JAXE_RT_WHOLE"),
        ):
            self.refused(reason, one, drive(self.root, name, self.frames(2, -400), **change))
        self.refused("laps differ in their turns", one,
                     drive(self.root, "turns", self.frames(2, plan={**PLAN, "guard": 12}), {**PLAN, "guard": 12}))
        self.assertIn("named twice", self.cli(one, one, expected=2))

    def test_laps_that_prove_nothing_are_refused(self):
        def at(row, value):
            return lambda i, was: value if i >= row else was
        for name, change, reason in (
            ("misses", dict(cells=dict(shader_cache_misses=at(50, 5))), "shader activity"),
            ("making", dict(cells=dict(pipelines_making=at(50, 1))), "shader activity"),
            ("focus", dict(cells=dict(window_foreground=lambda i, was: 0 if i == 60 else was)), "focus lost"),
            ("blind", dict(cells=dict(window_foreground=lambda i, was: "")), "focus lost or unverified"),
            ("scene", dict(setup=""), "did not record its scene setup"),
            ("clock", dict(setup=SETUP.format("lost")), "did not record its scene setup"),
            ("capped", dict(settings="", cells={}), None),
            ("lost", dict(cells=dict(turn=lambda i, was: "?" if i == 40 else was)), "do not fit its frames"),
            ("replanned", dict(cells=dict(turn_plan=lambda i, was: was.replace("seed=1", "seed=2") if i > 40 else was)),
             "plan changed"),
            ("other", dict(turned="wc"), "another feature"),
            ("untagged", dict(plan=None), "no turns in this CSV"),
            ("traced", dict(settings="JAXE_GPU_TIMING=1\n"), "JAXE_GPU_TIMING"),
        ):
            folder = drive(self.root, name, self.frames(1, -400), **change)
            if reason:
                self.refused(reason, folder)
            else:
                turns.evaluate([folder])
                profile = folder / "profile.txt"
                kept = profile.read_text()
                for limit in ("JAXE_FRAME_RATE", "JAXE_VSYNC"):
                    profile.write_text(kept.replace(limit + "=0", limit + "=1"))
                    self.refused("evens the two states out", folder)
        self.assertIn("INVALID", self.cli(self.root / "misses", expected=2))

    def test_laps_in_the_background_are_judged_only_when_said_and_only_together(self):
        behind = dict(cells=dict(window_foreground=lambda i, was: 0))
        folder = drive(self.root, "behind", self.frames(1, -400), **behind)
        self.refused("window focus lost", folder)
        report = turns.evaluate([folder], background=True)
        self.assertEqual((report["status"], report["focus"], report["typical_ms"]["resolved"]),
                         ("FASTER", "background", -1))
        text = self.cli(folder, "--background")
        self.assertRegex(text, r"^FASTER: barriers, .* 1 lap\(s\), in the background\n")
        self.assertIn("equal conditions only, not for foreground play", text)
        self.assertEqual(json.loads(self.cli(folder, "--background", "--json"))["focus"], "background")
        front = drive(self.root, "front", self.frames(2, -400))
        self.assertNotIn("focus", turns.evaluate([front]))
        for folders in ([front], [folder, front]):
            with self.assertRaisesRegex(ValueError, "not in the background throughout"):
                turns.evaluate(folders, background=True)
        limited = drive(self.root, "limited", self.frames(1), settings="JAXE_BACKGROUND_FPS=15\n", **behind)
        self.assertIn("INVALID: JAXE_BACKGROUND_FPS=15 limits", self.cli(limited, "--background", expected=2))
        plain = drive(self.root, "plain", [turns.Frame(us) for us in street(random.Random(4), seconds=119)],
                      plan=None, turned=None, **behind)
        report = turns.placebo([plain], [32], 8, tries=2, background=True)
        self.assertIn("equal conditions only", turns.words(report)[1])

    def test_turns_that_do_not_follow_the_plan_are_refused(self):
        def frames(change):
            made = self.frames(1, -400)
            change(made)
            return made

        def flip(made):
            for f in made:
                if f.turn == 41:
                    f.on = not f.on

        def drop(made):
            del made[next(i for i, f in enumerate(made) if f.turn == 41)]

        def late(made):
            next(f for f in made if f.turn == 41 and not f.guard).guard = True

        for name, change, reason in (("flip", flip, "neither A B B A"), ("drop", drop, "longer or shorter"),
                                     ("late", late, "guard frames")):
            self.refused(reason, drive(self.root, name, frames(change)))
        long = {**PLAN, "frames": 480}
        self.refused("complete blocks of four turns", drive(self.root, "long", self.frames(1, plan=long), long))

    def test_a_path_that_did_not_run_is_no_result(self):
        def lap(name, asked, acted, plan=PLAN, effect=0):
            made = self.frames(1, effect)
            for i, f in enumerate(made):
                f.asked, f.acted = f.turn is not None and asked(i), f.on and acted(i)
            return drive(self.root, name, made, plan)
        never, always = (lambda i: False), (lambda i: True)
        self.refused("nothing asked for the feature", lap("unasked", never, never))
        self.refused("never did anything", lap("idle", always, never))
        only_asked = {**PLAN, "tells": "asked"}
        self.assertEqual(turns.evaluate([lap("asked", always, never, only_asked, -400)])["status"], "FASTER")
        rare = turns.evaluate([lap("rare", lambda i: i % 50 == 0, never, only_asked)])
        self.assertEqual(rare["status"], "REVIEW")
        self.assertIn("cannot judge what is rare", rare["review"][0])

    def test_a_gain_with_fewer_draws_or_a_carry_over_needs_review(self):
        made = self.frames(1, -400)
        for f in made:
            f.draws -= 5 * f.on
        report = turns.evaluate([drive(self.root, "draws", made)])
        self.assertEqual((report["status"], report["typical_ms"]["resolved"]), ("REVIEW", -1))
        self.assertIn("a gain may be a missing draw", report["review"][0])
        report = turns.evaluate([drive(self.root, "lag", self.frames(1, -3000, lag=30))])
        self.assertEqual(report["status"], "REVIEW")
        self.assertIn("carry-over", report["review"][0])

    def test_false_turns_over_an_ordinary_lap_find_nothing(self):
        rng = random.Random(4)
        plain = [turns.Frame(us) for us in street(rng, seconds=119)]
        lap = drive(self.root, "plain", plain, plan=None, turned=None)
        report = turns.placebo([lap], [24, 48], 8, tries=25)
        self.assertEqual([r["turn_frames"] for r in report["placebo"]], [24, 48])
        for row in report["placebo"]:
            self.assertLessEqual(row["found"], 4)
            self.assertLess(0.3, row["scatter_ms"] / row["error_ms"])
            self.assertLess(row["scatter_ms"] / row["error_ms"], 1.6)
        self.assertIn("Nothing was switched", "\n".join(turns.words(report)))
        # Laps by turns are none.
        with self.assertRaisesRegex(ValueError, "JAXE_TURNS"):
            turns.placebo([drive(self.root, "turned", self.frames(1))], [48], 12, tries=1)

    def test_an_ordinary_comparison_refuses_laps_by_turns(self):
        drive(self.root, "A1", self.frames(1))
        report = json.loads(subprocess.run(
            [sys.executable, "-B", str(SCRIPT.with_name("compare.py")), "--inspect", str(self.root / "A1")],
            capture_output=True, text=True).stdout)
        self.assertIn("JAXE_TURNS", report["blockers"])


class EngineTests(unittest.TestCase):
    def test_the_rows_the_engine_writes_are_read_as_it_means_them(self):
        lines = ENGINE_ROWS.read_text().splitlines()
        self.assertEqual(lines[0].split(","), ["unix_ms", "present_us", *turns.COLUMNS])
        text = "\n".join([lines[0], "0,,,,", *lines[1:]])
        plan, frames = turns.read_frames(text, -5000, 10_000)
        self.assertEqual((plan["feature"], plan["frames"], plan["guard"], plan["tells"]), ("barriers", 12, 4, "acted"))
        self.assertEqual(len(frames), 130)
        self.assertTrue(all(f.turn is None for f in frames[:plan["offset"]]))
        self.assertEqual([(f.turn, f.guard) for f in frames[plan["offset"]:]],
                         [(i // 12, i % 12 < 4) for i in range(130 - plan["offset"])])
        self.assertEqual([f.draws for f in frames[:3]], [4000, 4001, 4002])
        self.assertTrue(any(f.acted for f in frames if f.on))
        self.assertFalse(any(f.acted for f in frames if not f.on))
        self.assertTrue(any(f.asked and not f.acted for f in frames))
        self.assertTrue(turns.blocks_of(turns.turns_of(frames, plan)))
        source = (ROOT / "crates/jaxe-gpu/src/turns.rs").read_text(encoding="utf-8")
        self.assertIn('",' + ",".join(turns.COLUMNS) + '"', source)


if __name__ == "__main__":
    unittest.main()
