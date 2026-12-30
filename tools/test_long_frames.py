import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import long_frames  # noqa: E402
from test_frame_tails import coloured, stamp, trace_line  # noqa: E402

T = 1_800_000_000_000
# What a usual frame of 14 ms has, and a card that is busy all but 1.5 of it.
USUAL = dict(card_idle_us=1500, behind_us=200, stood_us=1000, both_us=2000, graphics_held_us=300, compute_held_us=9000,
             graphics_idle_us=1700, compute_idle_us=2000, submissions=60, landed=60, graphics_calls=80,
             graphics_lists=240, graphics_waits=8, compute_calls=20, compute_lists=30, compute_waits=9, textures=3,
             texture_bytes=2 << 20, mip_copies=4, buffer_bytes=1 << 20, update_us=9000, render_us=8000,
             submit_us=7000, tick_ago_us=20000, meter_us=0, read_us=9)
BEGIN = dict(empty=0, sweep_views_us=0, sweep_rest_us=0, sweep_pools_us=0, waiting_views_us=10, returned_us=300,
             order_us=5, objects_us=40, shadows_us=20, slots=70, lingers_us=60, made=2, making_us=150)


def lines(frame, us=14_000, work="", stages=None, trace=None, way=None, waits=(), **more):
    at = T + frame * 14
    first = trace_line(at, frame, us, stages=dict({"frame_wait": 5000, "land": 900}, **(stages or {})),
                       **dict(dict(prepare_us=4000, gpu_wait_us=1000), **(trace or {})))
    parts = " ".join(f"{k}={more.pop(k, v)}" for k, v in BEGIN.items())
    parts += "".join(f" {k}={more.pop(k)}" for k in list(more) if k.endswith("_waited_us"))
    tail = " ".join(f"{k}={v}" for k, v in dict(USUAL, **more).items() if v is not None)
    return [first, f'{stamp(at)}  INFO jaxe_gpu::frame_trace::tail: frame tail frame={frame} {tail} work_ms="{work}"',
            f"{stamp(at)}  INFO jaxe_gpu::frame_trace::tail: frame begin frame={frame} {parts}",
            *(f"{stamp(at)}  INFO jaxe_gpu::titlewaits: frame wait frame={frame} {wait}" for wait in waits),
            *([f'{stamp(at)}  INFO jaxe_gpu::titlewaits: frame path frame={frame} way="{way}"'] if way else [])]


def session(*longs, usual=None):
    """Usual frames with these (interval, what it had) at every twentieth."""
    out = []
    for i, (us, more) in enumerate(longs):
        base = 20 * i
        for frame in range(base, base + 12):
            out += lines(frame, us, **more) if frame == base + 8 else lines(frame, **(usual or {}))
    return out


def judged(*longs, text=None):
    rows = long_frames.read(text or "\n".join(session(*longs)))
    listed = long_frames.long_frames(rows, 22_000)
    return [f["cause"] for f in listed], long_frames.report(listed, rows)


class LongFrames(unittest.TestCase):
    def test_a_late_card_and_a_late_processor_are_told_apart(self):
        cases = [
            ("card: busy longer", dict(card_idle_us=1500, stood_us=12_000, texture_bytes=40 << 20)),
            ("card: busy longer", dict(card_idle_us=1500, trace=dict(gpu_wait_us=12_000))),
            ("card: graphics behind compute", dict(card_idle_us=1500, stood_us=12_000, graphics_held_us=9000)),
            # Nobody waited for the card: it had the frame before to do while we were late.
            ("processor, hidden by a frame ahead: render works", dict(card_idle_us=1500, render_us=19_000)),
            ("processor, hidden by a frame ahead: land", dict(card_idle_us=1500, stages={"land": 11_000})),
            ("processor, hidden by a frame ahead: waits", dict(card_idle_us=1500)),
            # A late card can be waited for in the present, but so is the screen.
            ("undecided: waited at the present", dict(card_idle_us=1500, stages={"present": 11_000})),
            ("undecided: waited at the present", dict(card_idle_us=1500, trace=dict(present_us=11_000))),
            ("processor: present", dict(card_idle_us=12_000, stages={"present": 11_000})),
            # The title waited, and for what it does not say.
            ("undecided: the title waited", dict(card_idle_us=1500, stages={"frame_wait": 16_000})),
            ("processor: land", dict(card_idle_us=12_000, stages={"land": 11_000})),
            ("processor: pipeline", dict(card_idle_us=12_000, trace=dict(pipeline_max_us=9000))),
            ("processor: update works", dict(card_idle_us=12_000, update_us=20_000)),
            # The others waited for one that is none of the frame's: a stage that waits names nothing.
            ("processor: waits", dict(card_idle_us=12_000, stages={"frame_wait": 17_000}, tick_ago_us=32_000)),
            ("meter", dict(card_idle_us=12_000, meter_us=8_000)),
            ("mixed: open", dict(card_idle_us=7_500)),
            ("mixed: render works", dict(card_idle_us=7_500, render_us=19_000)),
        ]
        causes, text = judged(*((26_000, more) for _, more in cases))
        self.assertEqual(causes, [name for name, _ in cases])
        self.assertIn("textures 40.0 (2.0) MiB", text)
        self.assertRegex(text, r"\ncard: busy longer +2 +24\.0 +26\.0  1 of 2")
        self.assertRegex(text, r"\nprocessor: land +1 +12\.0 +26\.0  0 of 1")
        self.assertRegex(text, r"26\.0 +14\.0 +24\.5 \(12\.5\) +1\.5 \(1\.5\)  card: busy longer")

    def test_who_held_the_frame_up_is_read_from_the_way_back(self):
        usual = {"way": "submit ran 6.0 < update ran 7.9 < update woke 0.1"}
        ran = dict(update_us=9000, update_waited_us=4000)
        cases = [
            # The frame's threads waited for a worker, for one of many alike, or for a loop of sleeps.
            ("processor: Job_Worker_* ran", "submit ran 6.0 < update ran 7.0 < Job_Worker_7 ran 8.0 < Job_Worker_2 ran 5.0", ran),
            ("processor: update waits, sleep", "submit ran 6.0 < update ran 7.0 < update sleep 13.0", ran),
            ("processor: render woke late", "submit ran 6.0 < render woke 12.0 < update ran 8.0", ran),
            ("processor: other ran and waited", "submit ran 6.0 < update ran 8.0 < other ran 5.0 < other lock 4.0 < other woke 3.0", ran),
            # One of its own that ran: it worked, or it stood without a wait, or neither covers it.
            ("processor: update works", "submit ran 6.0 < update ran 20.0", dict(update_us=20_000, update_waited_us=4000)),
            ("processor: update neither works nor waits", "submit ran 6.0 < update ran 20.0", dict(update_us=9000, update_waited_us=4000)),
            ("processor: update ran", "submit ran 6.0 < update ran 20.0", dict(update_us=13_000, update_waited_us=6500)),
            # As much as usual on every step, or steps that no single thread explains.
            ("processor: waits", "submit ran 6.0 < update ran 8.0", ran),
            ("processor: waits", "submit ran 10.0 < update ran 12.0 < other ran 4.0", ran),
            # Not a line of the engine's: as without it.
            ("processor: waits", "submit ran 6.0 < C:/Secret ran 20.0", ran),
        ]
        longs = [(26_000, dict(card_idle_us=12_000, way=way, **more)) for _, way, more in cases]
        # (The last thread's time: what it did when neither it worked nor was in a wait that is noted.)
        causes, text = judged(text="\n".join(session(*longs, usual=dict(usual, update_waited_us=4000))))
        self.assertEqual(causes, [name for name, *_ in cases])
        self.assertIn("on the way back: Job_Worker_* ran 13.0 (0.0)", text)
        self.assertRegex(text, r"\nJob_Worker_\* +ran +1 +13\.0 +13\.0")
        self.assertRegex(text, r"\nupdate +ran +4 +40\.4 +12\.1")
        self.assertNotIn("Secret", text)
        # A step that is grown is told too where a stage names the cause.
        cause, text = judged(text="\n".join(session((26_000, dict(card_idle_us=12_000, stages={"land": 11_000},
                             way="submit ran 18.0 < update ran 8.0")), usual=usual)))
        self.assertEqual(cause, ["processor: land"])
        self.assertIn("on the way back: submit ran 18.0 (6.0)", text)

    def test_the_longest_waits_stand_with_who_ended_them_and_where(self):
        waits = ['thread="update" kind=object ms=12.0 at_ms=0.5 by="Job_Worker_3" by_ran_ms="11.0" places="0x25a 0x9fe5bc0" '
                 'by_places="0x11"', 'thread="update" kind=sleep ms=3.0 at_ms=13.0 places="0x77" by_places=""',
                 'thread="submit" kind=condition ms=9.0 at_ms=1.0 timed_out=true by="C:/Secret" places="Secret" by_places=""',
                 'thread="Secret name" kind=object ms=5.0 at_ms=1.0 places="" by_places=""']
        more = dict(card_idle_us=12_000, waits=waits, way="submit ran 26.0")
        rows = long_frames.read("\n".join(session((26_000, more), (26_000, more))))
        listed = long_frames.long_frames(rows, 22_000)
        text = long_frames.report(listed, rows, each=True)
        self.assertIn("\n         update: 12.0 object ended by Job_Worker_* that ran 11.0 at 0x25a<0x9fe5bc0 from 0x11; "
                      "3.0 sleep at 0x77\n         submit: 9.0 condition\n", text)
        self.assertRegex(text, r"\nupdate +object +0x25a +Job_Worker_\* +0x11 +2 +12\.0 +12\.0\n")
        self.assertNotIn("Secret", text)
        # Without being asked only the table of all frames has them.
        self.assertNotIn("ended by Job", long_frames.report(listed, rows))

    def test_a_long_frame_is_measured_against_usual_ones_of_its_own_place(self):
        # Two long ones beside each other are not each other's usual, and a later stretch is slower.
        log = session((26_000, dict(card_idle_us=1500)))
        log[27:30] = lines(9, 30_000, card_idle_us=1500)
        for frame in range(300, 312):
            log += lines(frame, 24_000 if frame == 308 else 19_000, card_idle_us=1500)
        rows = long_frames.read("\n".join(log))
        listed = long_frames.long_frames(rows, 22_000)
        self.assertEqual([(f["row"]["frame"], f["usual"]["interval_us"]) for f in listed],
                         [(8, 14_000), (9, 14_000), (308, 19_000)])
        # With nothing usual beside it there is no judgement.
        alone, _ = judged(text="\n".join(lines(1, 30_000) + lines(2)))
        self.assertEqual(alone, ["nothing beside it"])

    def test_one_line_decides_an_idle_card_and_a_wait_and_no_more(self):
        first = [line for line in session(
            (26_000, dict(stages={"land": 11_000}, trace=dict(gpu_busy_est_us=13_000))),
            (26_000, dict(trace=dict(gpu_busy_est_us=26_000, gpu_wait_us=12_000))),
            (26_000, dict(stages={"land": 11_000}, trace=dict(gpu_busy_est_us=26_000))),
            (26_000, dict(trace=dict(gpu_busy_est_us=26_000)))) if "frame trace" in line]
        causes, text = judged(text="\n".join(map(coloured, first)))
        self.assertEqual(causes, ["processor: land", "card: busy longer", "undecided: land grew", "undecided: open"])
        self.assertIn("(it has one line: JAXE_FRAME_TRACE=22 writes more)", text)
        first = first[:12]
        blind = [line.replace("gpu_busy_est_us", "x") for line in first]
        causes, text = judged(text="\n".join(blind))
        self.assertEqual(causes, ["clock off: land"])
        self.assertIn("The card's clock did not run", text)

    def test_times_that_nobody_measured_are_missing_and_not_zero(self):
        log = "\n".join(session((26_000, {}))).replace("graphics_held_us=300", "graphics_held_us=0")
        rows = long_frames.read(log.replace("compute_held_us=9000", "compute_held_us=0"))
        self.assertFalse(any({"graphics_held_us", "compute_held_us", "both_us"} & set(r) for r in rows))
        # One that was measured keeps its zeros.
        self.assertIn("graphics_held_us", long_frames.read(log)[0])

    def test_the_parts_of_the_two_stages_stand_beside_what_grew(self):
        _, text = judged((26_000, dict(card_idle_us=12_000, stages={"sweep": 2000}, empty=1, sweep_views_us=1900,
                                       returned_us=2300, slots=400)))
        for part in ("begin: slots given back 2.3 (0.3)", "sweep 2.0 (0.0)", "sweep: views let go 1.9 (0.0)"):
            self.assertIn(part, text)
        self.assertIn("card found empty 1 (0); slots given back 400 (70)", text)

    def test_nothing_of_the_log_s_text_is_printed(self):
        log = session((26_000, dict(card_idle_us=12_000, work="file* 9, save 3")),
                      (26_000, dict(card_idle_us=12_000, work="C:\\Users\\Secret 9")))
        _, text = judged(text="\n".join(log + [f"{stamp(T)}  WARN jaxe_gpu::host: Secret words"]))
        self.assertIn("work ms: file* 9, save 3", text)
        self.assertNotIn("Secret", text)

    def test_the_frame_after_the_meter_s_second_is_found_in_the_csv_alone(self):
        def table(first):
            rows = [f"{T + 1000 * i},{' '.join(map(str, [first] + [14_000] * 69))}" for i in range(1, 62)]
            return "unix_ms,present_us\n" + "\n".join(rows)
        self.assertIn("60 of 4200 frames are long. 60 of them are the first of the 60 seconds, by chance 0.9",
                      long_frames.seconds(table(26_000), 22_000))
        self.assertIn("takes +12.00 ms more", long_frames.seconds(table(26_000), 22_000))
        self.assertIn("0 of 4200 frames are long", long_frames.seconds(table(14_100), 22_000))
        # Laps leave out what is not scored.
        lap = [(1, T + 10_000, T + 30_000)]
        self.assertIn("of the 15 seconds", long_frames.seconds(table(26_000), 22_000, lap))
        with self.assertRaises(ValueError):
            long_frames.seconds("a,b\n1,2", 22_000)

    def test_a_run_folder_is_read_whole_with_the_place_on_the_route(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "logs").mkdir()
            shift = 10 * 1000
            route = (f"route: 6 points, 1000.0 m a lap, 1 laps, speed=20, up 6 m\n"
                     f"lap 1 start unix={(T - shift) / 1000:.3f} utc=x\nlap 1 end unix={(T + shift) / 1000:.3f} utc=x (finished)\n")
            (root / "tp-log.txt").write_text(route)
            log = "\n".join(session((26_000, dict(card_idle_us=1500))))
            (root / "stderr.log").write_text(log)
            (root / "logs/run-1.log.err").write_text(log)
            (root / "logs/perf-1.csv").write_text("unix_ms,present_us\n")
            out = subprocess.run([sys.executable, "-B", str(HERE / "long_frames.py"), folder],
                                 capture_output=True, text=True, check=True).stdout
        self.assertEqual(out.count("1 long frames"), 1, out)
        self.assertRegex(out, r"\n +0\.1 +1 +506 +26\.0 +14\.0 ")

    def test_the_fields_it_reads_are_the_engines(self):
        crates = HERE.parent / "crates/jaxe-gpu/src"
        source = "".join((crates / p).read_text(encoding="utf-8") for p in ("frame_trace.rs", "frame_trace/tail.rs"))
        for key in list(USUAL) + list(BEGIN) + ["work_ms", "inline_copy_bytes", "enhanced_barriers", "gpu_busy_est_us", "stages_us"]:
            self.assertRegex(source, rf"\b{key}\b")
        self.assertIn('"frame tail"', source)
        self.assertIn('"frame begin"', source)
        waits = (crates / "titlewaits.rs").read_text(encoding="utf-8")
        for key in ("way", "thread", "kind", "ms", "by", "by_ran_ms", "places", "by_places", '"frame wait"', '"frame path"'):
            self.assertRegex(waits, rf"[\s(]{key}\b" if key.isidentifier() else key)
        for thread in long_frames.THREADS:
            self.assertRegex(source, rf"\b{thread}_waited_us\b")
        capture = (crates / "capture.rs").read_text(encoding="utf-8")
        self.assertIn(f"WORLD_DRAWS: u64 = {long_frames.WORLD_DRAWS};", capture)


if __name__ == "__main__":
    unittest.main()
