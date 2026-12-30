import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import freeze_rows  # noqa: E402
from test_frame_tails import coloured, stamp, trace_line  # noqa: E402

T = 1_800_000_000_000


def rows(*lines, least=100):
    log = freeze_rows.read("\n".join(lines))
    listed = freeze_rows.freezes(log, least * 1000)
    return listed, freeze_rows.report(listed, log, "run.log")


def info(ms, target, text, level="INFO"):
    return f"{stamp(ms)}  {level} {target}: {text}"


class FreezeRows(unittest.TestCase):
    def test_a_row_says_what_covered_half_of_it(self):
        quiet = {"execute": 900}
        cases = {
            "outside": (dict(gpu_busy_est_us=1000), {}, quiet),
            "gpu": (dict(gpu_busy_est_us=195_000), {}, quiet),
            "cpu_prepare": (dict(prepare_us=150_000), {}, quiet),
            "stage:land": ({}, {}, {"land": 120_000}),
            "mixed": ({}, {}, {"land": 40_000, "queue": 40_000}),
            # An engine before 2120bc17 put it into the row after.
            "present": ({}, {"present": 190_000}, quiet),
        }
        for wanted, (own, after, stages) in cases.items():
            with self.subTest(wanted):
                listed, _ = rows(trace_line(T, 9, 16_000), trace_line(T + 200, 10, 200_000, stages=stages, **own),
                                 trace_line(T + 217, 11, 17_000, stages=after))
                self.assertEqual([(f["frame"], f["fits"], f["phase"]) for f in listed], [(10, wanted, "play")])

    def test_loading_is_told_by_the_picture_before_and_marks_by_their_time(self):
        listed, text = rows(
            info(T - 9000, "jaxe_hle::settings::menu", 'settings: frame reset asked (taa toggled and put back) why="after a load"'),
            trace_line(T - 7550, 4, 16_000, draws=22),
            trace_line(T - 6000, 5, 1_488_000, draws=11),
            trace_line(T, 8, 16_000, draws=22), trace_line(T + 300, 9, 300_000, draws=2400),
            trace_line(T + 60_000, 90, 16_000), trace_line(T + 60_200, 91, 200_000, draws=0),
            info(T + 60_190, "jaxe_hle::modules::xgamesave", 'game save: update written blobs=2 ms=150 result=0x0'),
            info(T + 60_150, "jaxe_hle::modules::kernel", r'refused dll="C:\Users\Secret Name\x.dll"', "WARN"))
        self.assertEqual([(f["phase"], dict(f["near"])) for f in listed],
                         [("loading", {"reset": 1}), ("loading", {}), ("play", {"save": 1, "warning": 1})])
        self.assertNotIn("Secret", text)
        self.assertRegex(text, r"play +stage:frame_wait +1 +200 +200 +0 +1 +1")

    def test_a_poll_peak_is_interval_context_for_every_frame_beside_it(self):
        slow = trace_line(T, 9, 200_000, stages={"execute": 900})
        later = trace_line(T + 1000, 40, 500_000, stages={"execute": 900})
        covered = trace_line(T + 2000, 90, 200_000, stages={"land": 120_000})
        peak = info(T + 3000, "jaxe_hle::modules::gameinput::stats",
                    'input starvation candidates gap_us=190000 suspect="poll scheduling" extra="private text"')
        listed, text = rows(slow, later, covered, peak)
        self.assertEqual([(f["fits"], f["poll_ms"]) for f in listed],
                         [("outside", 190), ("outside", 190), ("stage:land", 190)])
        self.assertRegex(text, r"play +outside +2 +700 +500")
        self.assertIn("interval peak", text)
        self.assertNotIn("private text", text)

    def test_no_poll_sample_leaves_the_gap_unknown(self):
        def poll(ms, gap, suspect="poll scheduling"):
            return info(ms, "jaxe_hle::modules::gameinput::stats",
                        f'input starvation candidates gap_us={gap} suspect="{suspect}" phase_peak_us=[120, 9, 1, 3, 0]')
        freeze = trace_line(T, 9, 200_000, stages={"execute": 900})
        for sample in (None, poll(T - 100, 190_000), poll(T + 9000, 190_000),
                       poll(T + 3000, 190_000, "device sampling"), poll(T + 3000, "missing")):
            with self.subTest(sample=sample):
                listed, text = rows(*sorted([freeze, sample] if sample else [freeze]))
                self.assertIsNone(listed[0]["poll_ms"])
                self.assertEqual(listed[0]["fits"], "outside")
                self.assertRegex(text, r"outside +150 +- +0 ")

    def test_a_quiet_report_ends_the_interval_before_a_later_peak(self):
        target = "jaxe_hle::modules::gameinput::stats"
        report = "controller: peak reading age and poll gap (not display latency) reads=7 age_us=123 gap_us={}"
        lines = (trace_line(T, 9, 200_000, stages={"execute": 900}),
                 info(T + 100, target, report.format(900)),
                 trace_line(T + 1000, 40, 200_000, stages={"execute": 900}),
                 info(T + 5050, target, 'input starvation candidates gap_us=200000 suspect="poll scheduling"'),
                 info(T + 5050, target, report.format(200_000)))
        for form in (str, coloured):
            listed, _ = rows(*map(form, lines))
            self.assertEqual([(f["fits"], f["poll_ms"]) for f in listed], [("outside", None), ("outside", 200)])

    def test_a_named_freeze_goes_before_what_the_row_fits(self):
        named = ("freeze frame={} cause=title_cpu interval_us={} share_pct=80 at_s=9 phase=paused draws=7 "
                 'draws_before=2500 looks=9 looked="title_cpu 80"')
        listed, text = rows(trace_line(T, 9, 200_000), info(T + 15, "jaxe_gpu::freeze", named.format(9, 200_000)),
                            # In the cooldown of the trace: known by its line alone.
                            info(T + 900, "jaxe_gpu::freeze", named.format(40, 180_000)),
                            info(T + 950, "jaxe_gpu::freeze", named.format(44, 90_000)))
        self.assertEqual([(f["frame"], f["cause"], f["phase"], f["draws_before"]) for f in listed],
                         [(9, "title_cpu", "paused", 2500), (40, "title_cpu", "paused", 2500)])
        self.assertRegex(text, r"paused +title_cpu +2 +380 +200")

    def test_a_freeze_without_a_trace_keeps_its_own_measurements(self):
        freeze = ("freeze frame=9 cause=title_worker interval_us=180000 phase=play draws=3000 "
                  'work_ms="host_memory 87, store* 52, private 42, file bad" '
                  "gpu_busy_us=41000 ready_threads=2 paging_threads=0 hard_faults=4 available_mib=350")
        lines = (info(T, "jaxe_gpu::overlay::threads", "hardware sample available_mib=730"),
                 info(T + 500, "jaxe_gpu::freeze", freeze))
        for form in (str, coloured):
            (f,), text = rows(*map(form, lines))
            self.assertEqual((f["gpu_ms"], f["free_mib"], f["fits"]), (41, "350", "not traced"))
            self.assertEqual((f["compiled"], f["storage_mb"]), (None, None))
            self.assertRegex(text, r"41 +- +- +- +350")
            self.assertIn("ready=2 paging=0 hard_faults=4", text)
            self.assertIn("host_memory=87 store*=52", text)
            self.assertNotIn("private", text)
            self.assertNotIn("bad", text)

    def test_a_short_freeze_has_its_card_and_the_calls_its_threads_stood_in(self):
        what = "jaxe_gpu::freeze"
        listed, text = rows(
            info(T - 20, "jaxe_gpu::heaps::apart", "a heap was long to make kind=Upload mib=128 ms=59 apart=false"),
            info(T, what, 'freeze frame=9 cause=title_idle interval_us=71000 share_pct=60 phase=play draws=2400 '
                          'draws_before=2400'),
            info(T, what, "freeze card frame=9 begun=0 landed=28 flying_before=28 flying_after=0 none_begun_ms=71 "
                          "dry_ms=30 stuck_ms=10 window_ms=140 engine_ms=60 engine_ours_ms=55 engine_system_ms=12 "
                          "card_mib=9100 card_change_mib=-128 budget_mib=15000 budget_change_mib=0 demoted_mib=0 "
                          "demoted_change_mib=0 shared_mib=900 shared_change_mib=128 asking_us=300"),
            info(T, what, 'freeze stack frame=9 at_ms=30 to_ms=50 thread="submit" state=system noted="execute" '
                          'call="NtGdiDdDDISubmitCommand" took_us=40 stack="win32u.dll+0x1 < secret.exe+0x2"'),
            info(T, what, 'freeze stack frame=9 at_ms=31 to_ms=31 thread="jaxe-upload-arenas" state=? '
                          'noted="host_memory" call="NtGdiDdDDICreateAllocation" took_us=9 stack="win32u.dll+0x9"'),
            info(T, what, 'freeze stack frame=9 at_ms=33 to_ms=33 thread="Secret Name" state=run took_us=9 stack="a+0x9"'),
            least=45)
        self.assertEqual([(f["ms"], dict(f["near"])) for f in listed], [(71, {"heap": 1})])
        self.assertIn("card: begun=0 landed=28 flying=28 none_begun=71 dry=30 stuck=10 window=140 engine=60 ours=55 "
                      "system=12 card_mib=-128 shared_mib=+128 demoted_mib=0", text)
        self.assertIn("submit(execute) NtGdiDdDDISubmitCommand 30..50", text)
        self.assertIn("jaxe-upload-arenas(host_memory) NtGdiDdDDICreateAllocation 31..31", text)
        self.assertRegex(text, r"\n +other - 33\.\.33\n")
        self.assertNotIn("ecret", text)

    def test_unknown_freeze_fields_are_not_printed_as_measurements(self):
        listed, text = rows(
            info(T - 200, "jaxe_gpu::overlay::threads", "hardware sample available_mib=512 page_reads_per_s=private"),
            info(T, "jaxe_gpu::freeze", "freeze frame=9 cause=private interval_us=180000 phase=private draws=3000"),
            info(T + 10, "jaxe_gpu::heaps", "heaps made while their taker waited rt=3 rt_longest_ms=12.25 others=private"),
            info(T + 20, "store", "dstorage store: read mb=private zlib_mb=25"),
            info(T + 30, "store", "dstorage store: written since_start_mib=private"))
        self.assertNotIn("private", text)
        self.assertEqual((listed[0]["phase"], listed[0]["cause"]), ("unknown", None))
        self.assertIn("512", text)
        self.assertIn("rt=3 rt_longest_ms=12.25", text)
        self.assertIn("mb=- zlib_mb=25", text)

    def test_malformed_stage_vectors_cannot_shift_or_invent_a_stage(self):
        line = trace_line(T, 9, 180_000, stages={"land": 150_000})
        for valid in (line, line.replace(", ", ",")):
            (f,), _ = rows(valid)
            self.assertEqual(f["fits"], "stage:land")
        for damaged in (line.replace("150000", "-150000"),
                        line.replace("150000", str(1 << 64)),
                        line.replace("stages_us=[", "stages_us=[" + "9" * 5000 + ", "),
                        line.replace(", ", " -> "), line[:-1], line + "x", line + "]", line + "[1]"):
            with self.subTest(length=len(damaged)):
                (f,), _ = rows(damaged)
                self.assertEqual(f["frame"], 9)
                self.assertEqual(f["fits"], "no stages")
                self.assertEqual(f["stages"], [])

    def test_damaged_identifiers_cannot_borrow_frame_zero(self):
        def lines(frame):
            return (trace_line(T, frame, 180_000),
                    info(T, "freeze", f"freeze frame={frame} cause=save interval_us=180000"),
                    info(T, "freeze", f"freeze card frame={frame} begun=7"),
                    info(T, "freeze", f'freeze stack frame={frame} at_ms=0 to_ms=5 thread="submit"'))

        for frame in (0, (1 << 64) - 1):
            (f,), _ = rows(*map(coloured, lines(frame)))
            self.assertEqual((f["frame"], f["cause"], f["card"], f["stacks"]),
                             (frame, "save", "begun=7", ["submit - 0..5"]))
        for bad in ("", "?", "-1", '0"', '"0"x', "0 frame=1", 1 << 64, "9" * 5000):
            with self.subTest(bad=str(bad)[:24]):
                trace, named, card, stack = lines(bad)
                self.assertEqual(rows(trace, named)[0], [])
                (f,), _ = rows(lines(0)[0], named, card, stack)
                self.assertEqual((f["cause"], f["card"], f["stacks"]), (None, None, []))

    def test_a_partial_freeze_cannot_replace_a_complete_one(self):
        good = info(T, "freeze", "freeze frame=9 cause=save interval_us=180000")
        for tail in ("freeze frame=9", "freeze frame=9 cause=gpu interval_us=bad",
                     "freeze frame=9 cause=gpu interval_us=180000 frame="):
            (f,), _ = rows(good, info(T, "freeze", tail))
            self.assertEqual(f["cause"], "save")
        (f,), _ = rows(trace_line(T, 9, 230_000), good,
                       info(T, "freeze", "freeze card frame=9 begun=7"),
                       info(T, "freeze", 'freeze stack frame=9 at_ms=2 thread="submit"'))
        self.assertEqual((f["ms"], f["cause"], f["card"], f["stacks"]), (230, None, None, []))

    def test_a_duplicate_stage_field_cannot_choose_the_cause(self):
        trace = trace_line(T, 9, 180_000, stages={"land": 150_000})
        quoted = trace.replace("stages_us=[", 'stages_us="[') + '"'
        for line in (trace + " stages_us=[]", trace + " stages_us=" + trace.split("stages_us=")[1],
                     quoted + "x"):
            (f,), _ = rows(line)
            self.assertEqual((f["frame"], f["fits"]), (9, "no stages"))

    def test_missing_draw_count_and_overflow_do_not_replace_trace_evidence(self):
        previous = trace_line(T - 10, 8, 10_000, draws=1234)
        freeze = info(T, "freeze", f"freeze frame=9 interval_us=180000 draws_before=? gpu_busy_us={1 << 64}")
        (f,), _ = rows(previous, freeze)
        self.assertEqual((f["draws_before"], f["phase"], f["gpu_ms"]), (1234, "play", None))

    def test_only_top_level_fields_identify_a_frame(self):
        named = info(T, "freeze", 'freeze frame=9 cause=save interval_us=180000 threads="worker frame=2"')
        stack = info(T, "freeze", 'freeze stack frame=9 at_ms=7 to_ms=12 thread="submit" stack="place frame=7"')
        (f,), _ = rows(named + " x.interval_us=1", stack)
        self.assertEqual((f["ms"], f["cause"], f["stacks"]), (180, "save", ["submit - 7..12"]))

    def test_a_cut_off_duration_cannot_hide_earlier_freezes(self):
        freeze = info(T, "jaxe_gpu::freeze", "freeze frame=4 cause=save interval_us=180000 phase=play")
        for ms in ("9e", "inf", "NaN", "-1", "450.5"):
            with self.subTest(ms=ms):
                mark = info(T + 700, "jaxe_gpu::heaps", "a heap was long to make ms=" + ms)
                (f,), _ = rows(freeze, mark)
                self.assertEqual(f["cause"], "save")
                self.assertEqual(f["near"]["heap"], int(ms == "450.5"))

    def test_a_log_without_those_lines_is_printed_as_before(self):
        listed, text = rows(info(T, "jaxe_gpu::freeze", "freeze frame=9 cause=save interval_us=180000 phase=play"))
        self.assertEqual((listed[0]["card"], listed[0]["stacks"]), (None, []))
        self.assertNotRegex(text, "card:|Threads:")

    def test_zero_and_absent_measurements_are_distinct(self):
        freeze = "freeze frame=9 cause=gpu interval_us=180000 phase=play draws=3000"
        named = info(T + 20, "jaxe_gpu::freeze", freeze)
        (f,), text = rows(named + " looks=0 ready_threads=0 paging_threads=0")
        self.assertNotIn("ready=", text)
        self.assertNotIn("paging=", text)
        self.assertIsNone(f["gpu_ms"])
        self.assertIsNone(f["free_mib"])
        traced = trace_line(T, 9, 180_000, gpu_busy_est_us=0)
        (f,), text = rows(traced, named + " gpu_busy_us=12000 available_mib=0")
        self.assertEqual((f["gpu_ms"], f["free_mib"], f["compiled"], f["storage_mb"]), (0, "0", 0, 0))
        self.assertRegex(text, r"0 +- +0 +0[.]0 +0")
        (f,), _ = rows(traced.replace("gpu_busy_est_us=0", ""), named + " gpu_busy_us=12000")
        self.assertEqual(f["gpu_ms"], 12)

    def test_the_sample_nearest_in_time_is_beside_a_freeze(self):
        sample = "hardware sample process_cpu_pct=42 available_mib={} total_mib=32000 page_reads_per_s={} foreground={}"
        lines = (info(T, "jaxe_gpu::overlay::threads", sample.format(700, 900.5, "true")),
                 trace_line(T + 1000, 9, 200_000),
                 info(T + 60_000, "jaxe_gpu::overlay::threads", sample.format(9000, 0.0, "false")),
                 trace_line(T + 61_000, 900, 200_000), trace_line(T + 90_000, 1900, 200_000))
        for form in (str, coloured):
            listed, _ = rows(*map(form, lines))
            self.assertEqual([(f["free_mib"], f["reads"], f["phase"]) for f in listed],
                             [("700", "900.5", "play"), ("9000", "0.0", "background"), (None, None, "play")])

    def test_the_store_of_streamed_data_is_told_with_its_growth(self):
        _, text = rows(info(T, "jaxe_hle::modules::dstorage::store",
                            "dstorage store: read entries=41000 mb=21000 cap_gb=256 zlib_mb=5200 zlib_cap_mb=8192 "
                            "bad_records=0 torn_index_bytes=0 unindexed_data_bytes=0"),
                       *(info(T + s, "jaxe_hle::modules::dstorage::store",
                              f"dstorage store: written kib=900000 since_start_mib={mib} zlib_mib=5400 zlib_cap_mib=8192")
                         for s, mib in ((60_000, 878), (120_000, 1756))))
        self.assertIn("at the start: mb=21000 zlib_mb=5200 zlib_cap_mb=8192", text)
        self.assertIn("in this session: 1756 MiB", text)

    def test_the_texts_it_joins_on_are_the_engines(self):
        crates = HERE.parent / "crates"
        source = "".join((crates / p).read_text(encoding="utf-8") for p in (
            "jaxe-hle/src/modules/xgamesave.rs", "jaxe-hle/src/settings/menu.rs", "jaxe-gpu/src/fsr.rs",
            "jaxe-gpu/src/host.rs", "jaxe-gpu/src/perflog.rs", "jaxe-gpu/src/heaps/ahead.rs", "jaxe-gpu/src/heaps/apart.rs",
            "jaxe-hle/src/modules/dstorage/store.rs", "jaxe-gpu/src/overlay/threads.rs", "jaxe-hle/src/modules/gameinput/stats.rs"))
        for text in [words for _, words, _ in freeze_rows.MARKS] + ["heaps made while their taker waited",
                                                                   "hardware sample {line}", "input starvation candidates",
                                                                   "controller: peak reading age and poll gap",
                                                                   '"poll scheduling"', '"dstorage store: read"',
                                                                   '"dstorage store: written"', "since_start_mib"]:
            self.assertIn(text, source)
        freeze = (crates / "jaxe-gpu/src/freeze.rs").read_text(encoding="utf-8")
        for key in [key for _, key in freeze_rows.CARD] + ["at_ms", "to_ms", "thread", "noted", "call"]:
            self.assertIn(f" {key} = ", freeze)
        for line in ('"freeze card"', '"freeze stack"'):
            self.assertIn(line, freeze)
        capture = (crates / "jaxe-gpu/src/capture.rs").read_text(encoding="utf-8")
        self.assertIn(f"WORLD_DRAWS: u64 = {freeze_rows.WORLD_DRAWS};", capture)


if __name__ == "__main__":
    unittest.main()
