"""Offline tests on synthetic evidence only. Names say the condition and the expected result."""
import math
import sys
import unittest
from fractions import Fraction
from pathlib import Path
from statistics import median

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from benchproto import legacy, manifest, metrics, ownership, pipeline, policy, presentmon, report, sections, stats, synth
from benchproto.policy import ABORT, ANNOTATE, BACKGROUND, CONTINUE, CONTROLLED, INVALIDATE
from benchproto.synth import Scenario

QUIET = dict(presentation_mode_changes=0, occluded_ms=0, external_cpu_pct=2.0, external_gpu_pct=0.0)


def run(**kw):
    signals = dict(QUIET)
    signals.update(kw.pop("signals", {}))
    ev = synth.build(Scenario(signals=signals, **kw))
    return ev, pipeline.evaluate(ev)


def texts(verdict, decision=None):
    return [r for d, r in verdict["reasons"] if decision in (None, d)]


class Metrics(unittest.TestCase):
    def test_nearest_rank_uses_the_checkers_index_for_every_count(self):
        for n in range(1, 2500, 7):
            ordered = list(range(n))
            for permille in (500, 950, 990, 999):
                self.assertEqual(metrics.nearest_rank(ordered, Fraction(permille, 1000)),
                                 ordered[(permille * n - 1) // 1000])

    def test_fps_is_frames_over_time_not_the_mean_of_rates(self):
        m = metrics.frame_metrics([10_000, 100_000])
        self.assertAlmostEqual(m["mean_fps"], 2 / 0.11)
        self.assertGreater((100 + 10) / 2, 3 * m["mean_fps"])        # mean of instantaneous rates: 55

    def test_three_things_called_one_percent_low_give_three_numbers(self):
        frames = [10_000] * 985 + [20_000] * 10 + [100_000] * 5
        m = metrics.frame_metrics(frames)
        self.assertAlmostEqual(m["p99_fps"], 50.0)                    # percentile low
        self.assertAlmostEqual(m["low1_avg_fps"], 10 * 1e6 / (5 * 100_000 + 5 * 20_000))   # 16.7
        self.assertNotAlmostEqual(m["p99_fps"], m["low1_avg_fps"], places=0)

    def test_a_capped_run_at_the_budget_is_not_counted_as_over_it(self):
        m = metrics.frame_metrics([16_667] * 2000)
        self.assertEqual(m["over_16.67_frames"], 0)
        self.assertEqual(m["over_11.11_frames"], 2000)

    def test_short_windows_mark_tail_percentiles_as_sparse(self):
        self.assertEqual(metrics.frame_metrics([16_667] * 800)["sparse"], ["p99", "p999"])
        self.assertEqual(metrics.frame_metrics([16_667] * 12_000)["sparse"], [])

    def test_excess_time_is_lateness_and_time_over_is_whole_frames(self):
        m = metrics.frame_metrics([16_667] * 999 + [50_000])
        self.assertAlmostEqual(m["over_16.67_time_s"], 0.05)
        self.assertAlmostEqual(m["over_16.67_excess_s"], (50_000 - 1e6 / 60) / 1e6)
        self.assertEqual((m["h50"], m["h100"]), (1, 0))


class Sections(unittest.TestCase):
    def test_the_city_section_is_the_same_place_at_both_speeds(self):
        self.assertEqual(sections.window_ms((600, 1200), 0, 20), (30_000, 60_000))
        self.assertEqual(sections.window_ms((600, 1200), 0, 50), (12_000, 24_000))
        self.assertEqual(sections.window_frames((600, 1200), 1 / 3), (1800, 3600))

    def test_progress_that_lags_the_plan_fails_verification(self):
        ok = [(1000 * s, 20.0 * s) for s in range(0, 200, 10)]
        self.assertTrue(sections.verify_progress(ok, 20, 0)[1])
        late = [(t, d - 60 if t > 50_000 else d) for t, d in ok]
        self.assertFalse(sections.verify_progress(late, 20, 0)[1])


class Ownership(unittest.TestCase):
    def test_an_unrelated_session_is_never_a_target_but_the_name_match_stops_it(self):
        ev = synth.build(Scenario("second", process="second_session"))
        plan = ownership.termination_plan(ev["run"], ev["table"], closes_when_asked=False)
        self.assertEqual({p for _, p, _ in plan}, {4242})
        self.assertEqual(sorted(p.pid for p in ownership.legacy_targets(ev["table"])), [4242, 5151])

    def test_a_reused_pid_is_skipped(self):
        ev = synth.build(Scenario("reuse", process="pid_reuse"))
        plan = ownership.termination_plan(ev["run"], ev["table"], closes_when_asked=False)
        self.assertEqual([step for step, _, _ in plan], ["skip", "none"])

    def test_children_are_ended_with_the_owner_and_older_namesakes_are_not(self):
        ev = synth.build(Scenario("family"))
        owner = ev["table"][0]
        child = ownership.Proc(6000, owner.created_ns + 5, "jaxe.exe", parent=(owner.pid, owner.created_ns))
        orphan = ownership.Proc(6001, owner.created_ns - 5, "jaxe.exe", parent=(owner.pid, owner.created_ns))
        plan = ownership.termination_plan(ev["run"], [owner, child, orphan], closes_when_asked=False)
        self.assertEqual([p for step, p, _ in plan if step == "terminate"], [4242, 6000])

    def test_a_graceful_close_needs_no_termination(self):
        ev = synth.build(Scenario("graceful"))
        self.assertEqual([s for s, _, _ in ownership.termination_plan(ev["run"], ev["table"])], ["request_close"])

    def test_done_markers_that_are_stale_foreign_or_failures_do_not_complete_a_run(self):
        ev = synth.build(Scenario("done"))
        r, tp = ev["run"], ev["tp_log"]
        fresh = ev["done_mtime_ns"]
        self.assertEqual(ownership.check_completion(r, ownership.DONE_TEXT, fresh, tp, True), [])
        self.assertIn("stale", ownership.check_completion(r, ownership.DONE_TEXT, r.started_ns - 1, tp, True)[0])
        self.assertIn("stop", ownership.check_completion(r, "STOP: fly refused", fresh, tp, True)[0])
        self.assertIn("another run", ownership.check_completion(r, ownership.DONE_TEXT, fresh, tp, True, "OTHER")[0])
        self.assertIn("no done marker", ownership.check_completion(r, None, 0, tp, True))
        self.assertIn("exit not observed", ownership.check_completion(r, ownership.DONE_TEXT, fresh, tp, False)[0])


class Policy(unittest.TestCase):
    def test_action_table_matches_the_documented_decisions(self):
        table = {r["action"]: (r["controlled_today"], r["controlled_gated"], r["background_gated"])
                 for r in policy.action_table()}
        self.assertEqual(table["idle"], (CONTINUE, CONTINUE, CONTINUE))
        self.assertEqual(table["mouse movement, no click"], (INVALIDATE, ANNOTATE, CONTINUE))
        self.assertEqual(table["typing"], (INVALIDATE, ANNOTATE, CONTINUE))
        self.assertEqual(table["click a different window"], (INVALIDATE, INVALIDATE, CONTINUE))
        self.assertEqual(table["controller reconnect"], (INVALIDATE, ANNOTATE, ANNOTATE))
        self.assertEqual(table["heavy CPU or GPU work"], (INVALIDATE, INVALIDATE, ANNOTATE))
        for name in ("resize or Alt+Enter", "minimize", "lock and unlock", "remote desktop or display change"):
            self.assertEqual(table[name], (INVALIDATE,) * 3)

    def test_focus_alone_invalidates_scoring_until_equivalence_is_established(self):
        lost = dict(QUIET, focus_lost=1, unfocused_ms=9000)
        self.assertEqual(policy.decide(policy.Signals(**lost))[0], INVALIDATE)
        self.assertEqual(policy.decide(policy.Signals(equivalence_established=True, **lost))[0], ANNOTATE)

    def test_a_focus_coupled_cap_invalidates_in_both_modes(self):
        for mode in (CONTROLLED, BACKGROUND):
            for field in ("background_cap_configured", "background_cap_ms"):
                self.assertEqual(policy.decide(policy.Signals(mode=mode, **dict(QUIET, **{field: 1})))[0], INVALIDATE)

    def test_unobserved_is_reported_and_never_read_as_zero(self):
        decision, why = policy.decide(policy.Signals())
        self.assertEqual(decision, ANNOTATE)
        self.assertEqual(len([r for _, r in why if "not observed" in r]), 2)

    def test_every_way_out_of_a_live_run_releases_input_once(self):
        path = ["prepare", "launched", "world_reached", "lap_started", "lap_finished"]
        for cut in range(2, len(path) + 1):
            for event in policy.ENDED_EARLY:
                state, actions = policy.walk(path[:cut] + [event])
                self.assertEqual(state, "aborted")
                for action in policy.RELEASE:
                    self.assertEqual(actions.count(action), 1, (cut, event, action))
        state, actions = policy.walk(path + ["exit_seen", "invalid"])
        self.assertEqual((state, actions.count("release_input_gate")), ("invalid", 1))
        self.assertIn("repeat_whole_block", actions)
        self.assertNotIn("release_input_gate", policy.walk(["prepare", "timeout"])[1])
        with self.assertRaises(ValueError):
            policy.step("idle", "lap_started")


class Scenarios(unittest.TestCase):
    def test_clean_controlled_run_is_scored(self):
        ev, v = run(name="clean")
        self.assertEqual((v["status"], v["decision"]), ("scored", CONTINUE))

    def test_a_run_with_capture_is_a_validation_run_until_the_capture_is_shown_free(self):
        ev, v = run(name="clean", capture=True)
        self.assertEqual((v["status"], v["decision"]), ("validation", ANNOTATE))
        self.assertTrue(v["capture_check"]["ok"])
        self.assertLess(abs(v["capture_check"]["drift_ppm"]), 50)
        _, plain = run(name="clean")
        self.assertEqual(v["metrics"], plain["metrics"])
        _, cleared = run(name="clean", capture=True, signals=dict(capture_cost_cleared=True))
        self.assertEqual(cleared["status"], "scored")

    def test_harmless_mouse_movement_keeps_a_background_run(self):
        ev, v = run(name="mouse", mode=BACKGROUND, signals=dict(gate_armed=True, unfocused_ms=229_000,
                                                               input_suppressed=140))
        self.assertEqual((v["status"], v["decision"]), ("annotated", ANNOTATE))
        _, quiet = run(name="mouse", mode=BACKGROUND, signals=dict(gate_armed=True, unfocused_ms=229_000))
        self.assertEqual(v["metrics"], quiet["metrics"])               # the workload did not change

    def test_input_that_reaches_the_title_invalidates_scoring(self):
        _, v = run(name="reached", signals=dict(input_reached=40))
        self.assertEqual(v["status"], "invalid")

    def test_camera_drift_invalidates_and_the_watcher_agrees(self):
        ev, v = run(name="drift", viewport="invalid", signals=dict(viewport_valid=False, camera_mismatches=3))
        self.assertEqual(v["status"], "invalid")
        self.assertIsNone(pipeline.legacy_outcome(ev)["summary"])

    def test_missing_frames_are_caught_by_row_sums_or_by_the_capture(self):
        _, big = run(name="lost40", engine_lost=(100, 40))
        self.assertTrue(any("do not add up" in t for t in texts(big)))
        _, small = run(name="lost5", engine_lost=(100, 5))
        self.assertEqual(small["status"], "scored")                    # 83 ms is inside the 125 ms allowance
        _, seen = run(name="lost5", engine_lost=(100, 5), capture=True)
        self.assertTrue(any("missing from the engine log" in t for t in texts(seen)))

    def test_another_sessions_newer_log_is_ignored_and_that_session_survives(self):
        ev, v = run(name="foreign", process="second_session", logs="foreign_newer")
        old = pipeline.legacy_outcome(ev)
        self.assertEqual((v["status"], v["log"]), ("scored", "perf-own.csv"))
        self.assertEqual(old["log"], "perf-other.csv")
        self.assertIn((5151, "play"), old["stopped"])
        self.assertLess(old["printed"]["avg_fps"], 0.8 * v["metrics"]["mean_fps"])   # the wrong game's figures

    def test_stale_log_and_stale_marker_are_refused(self):
        _, v = run(name="stale", logs="stale_only", done="stale")
        self.assertEqual(v["status"], "invalid")
        found = " | ".join(texts(v))
        self.assertIn("stale performance log", found)
        self.assertIn("stale done marker", found)

    def test_a_done_file_written_by_a_stop_is_not_a_completion(self):
        _, v = run(name="false", done="stop")
        self.assertTrue(any("reports a stop" in t for t in texts(v)))
        self.assertEqual(v["status"], "invalid")

    def test_focus_change_without_throttling_leaves_the_figures_alone(self):
        _, base = run(name="focus")
        _, scored = run(name="focus", signals=dict(focus_lost=1, unfocused_ms=30_000))
        self.assertEqual(scored["status"], "invalid")                  # scoring: equivalence not shown yet
        self.assertEqual(scored["observed_metrics"], base["metrics"])  # yet nothing measurable moved
        _, explore = run(name="focus", mode=BACKGROUND, signals=dict(unfocused_ms=229_000))
        self.assertEqual(explore["status"], "annotated")

    def test_focus_change_with_the_background_cap_is_invalid_everywhere(self):
        signals = dict(focus_lost=1, unfocused_ms=30_000, background_cap_ms=30_000, background_cap_configured=True)
        ev, v = run(name="cap", throttle=(80, 110, 15), signals=signals)
        self.assertEqual(v["status"], "invalid")
        _, b = run(name="cap", mode=BACKGROUND, throttle=(80, 110, 15), signals=signals)
        self.assertEqual(b["status"], "invalid")
        old = pipeline.legacy_outcome(ev)["summary"]
        self.assertIsNotNone(old)                                      # the watcher prints a score
        self.assertLess(old["avg_fps"], 56)                            # that blames the build for the cap

    def test_competing_gpu_work_invalidates_scoring_and_annotates_exploration(self):
        kw = dict(name="gpu", cap_fps=0, contention=(60, 180, 1.25))
        _, v = run(signals=dict(external_gpu_pct=22.0), **kw)
        self.assertEqual(v["status"], "invalid")
        _, b = run(mode=BACKGROUND, signals=dict(external_gpu_pct=22.0, unfocused_ms=229_000), **kw)
        self.assertEqual(b["status"], "annotated")
        _, blind = run(signals=dict(external_gpu_pct=None), **kw)
        self.assertEqual(blind["decision"], ANNOTATE)                  # unobserved load is said, not hidden
        _, calm = run(name="gpu", cap_fps=0)
        self.assertLess(b["metrics"]["mean_fps"], 0.93 * calm["metrics"]["mean_fps"])

    def test_an_aborted_run_is_kept_with_its_reason(self):
        _, v = run(name="aborted", lap="aborted", signals=dict(stop_requested=True))
        self.assertEqual((v["status"], v["metrics"]), ("aborted", None))
        self.assertTrue(texts(v, ABORT))

    def test_a_stall_weighs_its_whole_length_not_one_second(self):
        ev, v = run(name="stall", hitches=((120, 3000),))
        old = pipeline.legacy_outcome(ev)["summary"]
        exact_loss = 100 * (60 - v["metrics"]["mean_fps"]) / 60
        legacy_loss = 100 * (60 - old["avg_fps"]) / 60
        self.assertGreater(exact_loss, 1.2)
        self.assertLess(legacy_loss, exact_loss / 3)
        self.assertEqual(v["metrics"]["h500"], 1)


class Comparison(unittest.TestCase):
    @staticmethod
    def arms(a, b):
        runs, old = {}, {}
        for i, name in enumerate(stats.ORDER):
            kw = dict(a if name[0] == "A" else b)
            ev, v = run(name=name, seed=100 + i, **kw)
            runs[name] = v["metrics"]
            old[name] = pipeline.legacy_outcome(ev)["summary"]
        return runs, old

    def test_a_tail_regression_hidden_by_average_fps_is_reported(self):
        runs, old = self.arms({}, dict(tail_ms=(45,) * 40))
        result = stats.assess(runs)
        self.assertEqual(result["status"], "REGRESSION")
        self.assertIn("p999_ms", result["failures"])
        self.assertIn("h50", result["failures"])
        self.assertNotIn("mean_fps", result["failures"])
        self.assertLess(result["table"]["mean_fps"]["loss_pct"], 1.0)
        self.assertAlmostEqual(result["table"]["p99_ms"]["loss_pct"], 0.0)   # 40 of 13,700 frames sit past p99
        fall = 100 * (1 - median(old[n]["avg_fps"] for n in old if n[0] == "B")
                      / median(old[n]["avg_fps"] for n in old if n[0] == "A"))
        self.assertLess(fall, 1.0)                                     # the watcher's average: under 1 %

    def test_an_a_a_comparison_shows_no_gain_and_no_regression(self):
        runs, _ = self.arms(dict(cap_fps=0), dict(cap_fps=0))
        result = stats.assess(runs)
        self.assertEqual(result["status"], "TIMING_CLEAR")
        fps = result["table"]["mean_fps"]
        self.assertFalse(fps["gain_shown"])
        self.assertLess(abs(fps["mean_effect_pct"]), 0.5)

    def test_abba_cancels_a_steady_drift_that_aabb_would_report(self):
        drift = {n: 100 - 0.5 * i for i, n in enumerate(stats.ORDER)}   # no real difference
        _, blocks = stats.paired_effects(drift)
        self.assertTrue(all(abs(b) < 1e-2 for b in blocks))
        naive = dict(zip(("A1", "A2", "B1", "B2"), (100, 99.5, 99, 98.5)))
        self.assertLess(100 * math.log(median([naive["B1"], naive["B2"]]) / median([naive["A1"], naive["A2"]])), -0.9)

    def test_four_pairs_cannot_reach_five_percent_and_eight_can(self):
        self.assertEqual(stats.sign_flip_p([2.0, 2.1, 1.9, 2.2]), 0.125)
        self.assertLess(stats.sign_flip_p([2.0, 2.1, 1.9, 2.2, 2.0, 2.3, 1.8, 2.1]), 0.01)

    def test_t_quantiles_match_published_values(self):
        for p, df, want in ((0.975, 3, 3.182446), (0.95, 7, 1.894579), (0.975, 30, 2.042272)):
            self.assertAlmostEqual(stats.t_quantile(p, df), want, places=5)

    def test_equivalence_needs_evidence_and_a_real_difference_fails_it(self):
        same = [0.2, -0.3, 0.1, 0.4, -0.2, 0.0, 0.3, -0.1]
        self.assertTrue(stats.tost(same, 1.5)["equivalent"])
        self.assertFalse(stats.tost([1.2, -1.4, 0.9, -1.1], 1.5)["equivalent"])       # too few, too noisy
        self.assertFalse(stats.tost([-4.8, -5.3, -5.1, -4.6, -5.0, -5.4, -4.9, -5.2], 1.5)["equivalent"])

    def test_pairs_needed_grow_with_noise_and_shrink_with_margin(self):
        self.assertLess(stats.tost_pairs_needed(1.0, 3.0), stats.tost_pairs_needed(2.0, 3.0))
        self.assertLess(stats.tost_pairs_needed(2.0, 4.0), stats.tost_pairs_needed(2.0, 2.0))
        self.assertGreaterEqual(stats.tost_power(2.0, 3.0, stats.tost_pairs_needed(2.0, 3.0)), 0.8)

    def test_synthetic_background_runs_pass_and_contended_ones_fail_equivalence(self):
        def effects(contention):
            out = []
            for i in range(8):
                _, c = run(name="c", seed=300 + i, cap_fps=0)
                _, b = run(name="b", seed=400 + i, cap_fps=0, mode=BACKGROUND, contention=contention,
                           signals=dict(unfocused_ms=229_000))
                out.append(100 * math.log(b["metrics"]["mean_fps"] / c["metrics"]["mean_fps"]))
            return out
        self.assertTrue(stats.tost(effects(None), 1.5)["equivalent"])
        self.assertFalse(stats.tost(effects((0, 235, 1.05)), 1.5)["equivalent"])


class Capture(unittest.TestCase):
    def test_wrong_process_lost_events_and_mode_changes_are_named(self):
        _, wrong = run(name="pid", capture=True, capture_pid=777)
        self.assertTrue(any("no independent records" in t for t in texts(wrong)))
        _, lost = run(name="lost", capture=True, capture_extra=dict(capture_lost=(100, 30)))
        self.assertTrue(any("capture lost" in t for t in texts(lost)))
        _, mode = run(name="mode", capture=True, capture_extra=dict(mode_change=(80, 120)),
                      signals=dict(presentation_mode_changes=None))
        self.assertEqual(mode["capture_check"]["present_mode_changes"], 2)
        self.assertEqual(mode["status"], "invalid")
        _, soft = run(name="mode", mode=BACKGROUND, capture=True, capture_extra=dict(mode_change=(80, 120)),
                      signals=dict(presentation_mode_changes=None, unfocused_ms=229_000))
        self.assertEqual(soft["status"], "annotated")

    def test_generated_dropped_and_second_swap_chain_presents_stay_apart(self):
        _, v = run(name="mix", capture=True,
                   capture_extra=dict(generated=True, second_swapchain=True, dropped_every=50))
        check = v["capture_check"]
        self.assertTrue(check["ok"])
        self.assertGreater(check["generated_presents"], 13_000)
        self.assertGreater(check["displayed"]["dropped_frames"], 200)
        self.assertLess(abs(check["frames_engine"] - check["frames_capture"]), 2)

    def test_capture_csv_columns_of_all_three_formats_are_read(self):
        default = {"ProcessID": "7", "SwapChainAddress": "0x1", "TimeInMs": "1500.5", "MsBetweenPresents": "16.6",
                   "MsBetweenDisplayChange": "NA", "MsUntilDisplayed": "NA", "FrameType": "Application",
                   "PresentMode": "Composed: Flip"}
        v1 = {"ProcessID": "7", "SwapChainAddress": "0x1", "TimeInSeconds": "1.5005", "msBetweenPresents": "16.6",
              "msBetweenDisplayChange": "16.7", "msUntilDisplayed": "20.1", "Dropped": "0",
              "PresentMode": "Hardware: Independent Flip"}
        a, b = presentmon.from_csv_rows([default, v1])
        self.assertEqual((a["t_ms"], a["displayed"], a["present_mode"]), (1500.5, False, "Composed: Flip"))
        self.assertAlmostEqual(b["t_ms"], 1500.5)
        self.assertEqual((b["displayed"], b["between_display_ms"], b["frame_type"]), (True, 16.7, ""))


class Manifest(unittest.TestCase):
    def test_example_manifests_are_valid_and_background_is_never_promotable(self):
        ev, v = run(name="clean")
        good = report.manifest(ev, v)
        self.assertEqual(manifest.problems(good), [])
        self.assertTrue(good["verdict"]["promotable_to_scoring"])
        ev, v = run(name="bg", mode=BACKGROUND, signals=dict(gate_armed=True, unfocused_ms=229_000))
        back = report.manifest(ev, v)
        self.assertEqual(manifest.problems(back), [])
        self.assertFalse(back["verdict"]["promotable_to_scoring"])
        back["verdict"]["promotable_to_scoring"] = True
        self.assertIn("never be promotable", manifest.problems(back)[0])

    def test_a_manifest_with_a_cap_setting_or_missing_reasons_is_refused(self):
        ev, v = run(name="clean")
        m = report.manifest(ev, v)
        m["settings"]["background_cap"] = "15"
        self.assertTrue(any("background_cap" in p for p in manifest.problems(m)))
        ev, v = run(name="x", signals=dict(input_reached=1))
        m = report.manifest(ev, v)
        m["verdict"]["reasons"] = []
        self.assertIn("needs its reasons", manifest.problems(m)[0])


if __name__ == "__main__":
    unittest.main(verbosity=2)
