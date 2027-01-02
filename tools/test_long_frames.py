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


JOBS = dict(tex_jobs=0, tex_update_us=0, tex_render_us=0, tex_other_us=0, tex_most_us=0, tex_stood_us=0, tex_line=0,
            tex_held_us=0, tex_over_us=0)


def lines(frame, us=14_000, work="", stages=None, trace=None, way=None, waits=(), ran=(), stuck=(), memory=(), jobs=None, **more):
    at = T + frame * 14
    first = trace_line(at, frame, us, stages=dict({"frame_wait": 5000, "land": 900}, **(stages or {})),
                       **dict(dict(prepare_us=4000, gpu_wait_us=1000), **(trace or {})))
    parts = " ".join(f"{k}={more.pop(k, v)}" for k, v in BEGIN.items())
    parts += "".join(f" {k}={more.pop(k)}" for k in list(more) if k.endswith("_waited_us"))
    tail = " ".join(f"{k}={v}" for k, v in dict(USUAL, **more).items() if v is not None)
    return [first, f'{stamp(at)}  INFO bunt_gpu::frame_trace::tail: frame tail frame={frame} {tail} work_ms="{work}"',
            f"{stamp(at)}  INFO bunt_gpu::frame_trace::tail: frame begin frame={frame} {parts}",
            *([f"{stamp(at)}  INFO bunt_gpu::frame_trace::jobs: frame jobs frame={frame} "
               + " ".join(f"{k}={v}" for k, v in dict(JOBS, **jobs).items())] if jobs is not None else []),
            *(f"{stamp(at)}  INFO bunt_gpu::titlewaits: frame wait frame={frame} {wait}" for wait in waits),
            *(f"{stamp(at)}  INFO bunt_gpu::titlewaits::runs: frame ran frame={frame} {run}" for run in ran),
            *([f'{stamp(at)}  INFO bunt_gpu::titlewaits: frame path frame={frame} way="{way}"'] if way else []),
            *(f"{stamp(at)}  INFO bunt_gpu::memcalls: frame memory frame={frame} {calls}" for calls in memory),
            *(f"{stamp(at)}  INFO bunt_gpu::freeze::stuck: frame stuck frame={frame} {stand}" for stand in stuck)]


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

    def test_the_titles_texture_jobs_are_a_cause_only_where_the_frame_was_behind_them(self):
        usual = dict(jobs=dict(tex_jobs=1, tex_render_us=200, tex_most_us=200, tex_line=1, tex_held_us=200))
        late = dict(card_idle_us=12_000, render_us=19_000)
        cases = [
            # Nine of the twelve ms over, eight of them behind the frame's first. They say more than `render works`.
            ("processor: texture_jobs", dict(tex_jobs=6, tex_render_us=9_200, tex_most_us=3_000, tex_stood_us=2_500, tex_line=7,
                                             tex_held_us=9_200, tex_over_us=8_000)),
            # As long, and nobody waited for them.
            ("processor: render works", dict(tex_jobs=6, tex_render_us=9_200, tex_most_us=3_000, tex_line=7)),
            # Behind them, but for the least of it.
            ("processor: render works", dict(tex_jobs=2, tex_render_us=1_200, tex_most_us=1_100, tex_held_us=1_200, tex_over_us=100)),
            ("processor: render works", dict()),
        ]
        causes, text = judged(text="\n".join(session(*((26_000, dict(late, jobs=jobs)) for _, jobs in cases), usual=usual)))
        self.assertEqual(causes, [name for name, _ in cases])
        self.assertIn("behind texture jobs 9.2 (0.2)", text)
        self.assertIn("texture jobs 6 (1); texture jobs in line 7 (1)", text)
        self.assertIn("The title's texture jobs: 14 in 3 of 4 long frames, 44 in 44 of 44 usual ones beside them\n"
                      "  ms in the long frames by thread: update 0.0, render 19.6, another 0.0; the longest job 3.0; stood 2.5\n"
                      "  behind them stood the frame's end for 10.4 ms in all, 9.2 at the most, 0.7 and more in 2; of that began "
                      "behind a frame's first ms, which is the most a limit of 1 ms can take off: 8.1 in all, 8.0 at the most. "
                      "1 of them would be shorter than 22 ms then", text)
        # A log of an engine without the count says nothing of them, and no zero.
        _, text = judged((26_000, late))
        self.assertNotIn("texture jobs", text)
        # Without a record of waits nobody knows what stood behind them. (Nor what the system does not tell.)
        rows = [line.split(" tex_stood_us")[0] if "frame jobs" in line else line
                for line in session((26_000, dict(late, jobs=dict(cases[0][1]))), usual=usual)]
        causes, text = judged(text="\n".join(rows))
        self.assertEqual(causes, ["processor: render works"])
        self.assertIn("render 9.2, another 0.0; the longest job 3.0\n", text + "\n")
        self.assertNotIn("behind them stood", text)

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

    def test_the_title_s_threads_are_named_by_what_they_end(self):
        # The place is told in one frame, and the names hold in all of them, also in a log without the later lines.
        waits = ['thread="render" kind=object ms=9.0 at_ms=0.5 by="thread_41" by_ran_ms="8.0" places="0x43c3d5d" by_places="0x43c431d 0x1"',
                 'thread="update" kind=object ms=8.0 at_ms=0.5 by="thread_42" places="0x509898d" by_places="0x4e53ab1"',
                 'thread="submit" kind=object ms=7.0 at_ms=0.5 by="thread_43" places="0x56a0d" by_places="0x6380"']
        usual = dict(way="submit ran 6.0 < thread_41 ran 5.0 < thread_42 ran 3.0")
        long = dict(card_idle_us=12_000, way="submit ran 6.0 < thread_41 ran 15.0 < thread_42 ran 4.0 < thread_43 ran 1.0")
        _, text = judged(text="\n".join(session((26_000, dict(long, waits=waits)), (26_000, long), usual=usual)))
        self.assertRegex(text, r"\nrecorder +ran +2 +20\.0 +10\.0\n")
        self.assertRegex(text, r"\njob_worker +ran +2 +2\.0 +1\.0\n")
        self.assertRegex(text, r"\nthread_\* +ran +2 +2\.0 +1\.0\n")
        self.assertIn("ended by recorder that ran 8.0", long_frames.waited(
            long_frames.read("\n".join(lines(1, 26_000, waits=waits)))[0])[0])

    def test_a_longer_run_had_more_to_do_or_was_slower_or_had_no_processor(self):
        def run(who="thread_41", **more):
            has = dict(dict(ms=5.0, on_ms=4.8, waited_ms=0.1, polled_ms=0.05, straight_ms=3.0, **{"from": 3, "to": 3}, idle=6.0, reads=0.2,
                            recording=2.0, polling=0.4, commands=480, phases=2, phase=1, phase_ms=4.0, phase_commands=400, awake=3,
                            queued=0, priority=-1), **more)
            return f'thread="{who}" ' + " ".join(f"{k}={v}" for k, v in has.items() if v is not None)
        waits = ['thread="render" kind=object ms=9.0 at_ms=0.5 by="thread_41" places="0x43c3d5d" by_places="0x43c431d"']
        cases = [
            (dict(ms=15.0, on_ms=14.3, commands=1440), "over 10.0, short waits 0.0, polling 0.0, no processor 0.5, more to do 9.5, slower 0.0"),
            (dict(ms=15.0, on_ms=14.8), "over 10.0, short waits 0.0, polling 0.0, no processor 0.0, more to do 0.0, slower 10.0"),
            (dict(ms=15.0), "over 10.0, short waits 0.0, polling 0.0, no processor 10.0, more to do 0.0, slower 0.0"),
            (dict(ms=15.0, waited_ms=10.1), "over 10.0, short waits 10.0, polling 0.0, no processor 0.0, more to do 0.0, slower 0.0"),
            # Nothing recorded, or no word from the system: what is not known is not said.
            (dict(ms=15.0, on_ms=14.8, commands=0, phases=0, phase=None, phase_ms=None, phase_commands=None),
             "over 10.0, short waits 0.0, polling 0.0, no processor 0.0"),
            (dict(ms=15.0, on_ms=None), "over 10.0, short waits 0.0, polling 0.0"),
            # Polling is on the processor and in a wait at once: it counts once, and as no work.
            (dict(ms=15.0, on_ms=9.8, waited_ms=10.1, polled_ms=5.05),
             "over 10.0, short waits 5.0, polling 5.0, no processor 0.0, more to do 0.0, slower 0.0"),
        ]
        for more, why in cases:
            none = {k: v for k, v in more.items() if k not in ("ms", "waited_ms", "polled_ms") and v in (None, 0)}
            log = session((26_000, dict(card_idle_us=12_000, ran=[run(**more)], waits=waits)), usual=dict(ran=[run(**none)]))
            _, text = judged(text="\n".join(log))
            who = "recorder" if "phase" in none else "recorder phase 1"
            self.assertRegex(text, rf"\n{who} +1  {why}(?:\n|$)".replace(".", r"\."))
        self.assertRegex(text, r"\nrecorder phase 1 +1  long +15\.0 +9\.8 +10\.1 +5\.05 +3\.0 +480 +4\.0 +400 +6\.0 +0\.2 +2\.0 +0\.4 +3 +0 +-1\n")
        # One of a kind that is not among the usual frames, and a line that is not the engine's.
        log = session((26_000, dict(card_idle_us=12_000, ran=[run("other"), run("C:/Secret")])))
        _, text = judged(text="\n".join(log))
        self.assertRegex(text, r"\nother phase 1 +1  long ")
        self.assertNotIn("all together", text)
        self.assertNotIn("Secret", text)

    def test_where_a_worker_stood_that_got_nowhere_is_summed_up_by_place_and_job(self):
        def stand(ms, looks, state, rest, worker="0.3", title="0x5000 0x63e78 0x4d9d123 0x221c29c 0x2215ea2"):
            return (f'thread="thread_7" worker={worker} at_ms=3.1 ms={ms} looks={looks} awake_ms=8.2 state={state} {rest} '
                    f'faults=90 disk_pages=2 title="{title}" stack="ntdll.dll+0x9d5c4 < bunt-engine.exe+0x1234 < title+0x5000"')
        fault = 'reason=push_lock inside=page_fault memory="decommit 5.2 48.0 bunt-io_3" memory_looks={} lock="guards_lock bunt-relay" lock_looks=1'
        way = "submit ran 0.4 < update ran 3.0 < thread_7 ran 10.6"
        held = dict(way=way, stuck=[stand(9.5, 9, "kernel_lock", fault.format(8)), stand(1.5, 1, "kernel_lock", fault.format(1), worker="1.4"),
                                    stand(8.0, 2, "run", "")])
        other = dict(way=way, stuck=[stand(4.0, 4, "wait", "reason=address inside=NtWaitForAlertByThreadId noted=fault_handler", title="0x99 0x221c29c")])
        _, text = judged((26_000, held), (27_000, held), (25_000, other), text="\n".join(
            session((26_000, held), (27_000, held), (25_000, other), usual=dict(way="submit ran 13.0"))))
        self.assertRegex(text, r"kernel_lock push_lock page_fault +bunt-engine\.exe\+0x1234 +0x5000 +2 +22\.0 +9\.5  90 % decommit by bunt-io_\*, 20 % guards_lock")
        self.assertRegex(text, r"wait address NtWaitForAlertByThreadId \(fault_handler\) +bunt-engine\.exe\+0x1234 +0x99 +1 +4\.0 +4\.0  -")
        # What ran stands behind the others, by its job alone.
        table = text.split("Where job workers stood")[1].splitlines()
        self.assertRegex(table[5], r"^runs +- +0x5000 +2 +16\.0 +8\.0  -$")
        # The one that lost most says what the frame lost by it.
        self.assertEqual(text.count("a worker got nowhere 9.5 (0.0)"), 2)
        self.assertIn("a worker got nowhere 4.0 (0.0)", text)
        for bad in ('ms=x looks=2 state=wait title="" stack=""', 'ms=1.0 looks=2 state=wait title="C:/Users/someone" stack=""',
                    'ms=1.0 looks=2 state=wait title="" stack="a name < 0x1"'):
            self.assertIsNone(long_frames.one_stand(bad), bad)

    def test_the_calls_for_memory_of_long_frames_stand_beside_the_usual_ones(self):
        heavy = ['thread="bunt-io_3" n=14 ms=6.30 calls="decommit 12 5.10 48.0 2.20, commit 2 1.20 8.0 0.90"',
                 'thread="bunt-io_4" n=1 ms=1.00 calls="decommit 1 1.00 4.0 1.00"']
        light = ['thread="bunt-io_3" n=1 ms=0.10 calls="commit 1 0.10 0.5 0.10"']
        way = "submit ran 13.0"
        text = judged(text="\n".join(session((26_000, dict(way=way, memory=heavy)), (27_000, dict(way=way)),
                                             usual=dict(way=way, memory=light))))[1]
        self.assertIn("a frame on average: 2 long ones and 22 usual ones", text)
        # Of two long frames one had none.
        self.assertRegex(text, r"bunt-io_\* +decommit +3\.05 +0\.00 +6\.5 +0\.0 +26\.0 +0\.0 +2\.20")
        self.assertRegex(text, r"bunt-io_\* +commit +0\.60 +0\.10 +1\.0 +1\.0 +4\.0 +0\.5 +0\.90")
        self.assertIn("calls for memory 7.3 (0.1)", text)
        for bad in ('thread="a b" n=1 calls="commit 1 0.10 0.5 0.10"', 'thread="x" n=1 calls="secret"', 'thread="x"'):
            self.assertIsNone(long_frames.one_thread(bad), bad)
        # A log without these lines has neither table.
        text = judged((26_000, dict(way=way)))[1]
        self.assertFalse("calls for memory" in text or "Where job workers" in text)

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
        self.assertIn("(it has one line: BUNT_FRAME_TRACE=22 writes more)", text)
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
        _, text = judged(text="\n".join(log + [f"{stamp(T)}  WARN bunt_gpu::host: Secret words"]))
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
        crates = HERE.parent / "crates/bunt-gpu/src"
        source = "".join((crates / p).read_text(encoding="utf-8") for p in ("frame_trace.rs", "frame_trace/tail.rs"))
        for key in list(USUAL) + list(BEGIN) + ["work_ms", "inline_copy_bytes", "enhanced_barriers", "gpu_busy_est_us", "stages_us"]:
            self.assertRegex(source, rf"\b{key}\b")
        self.assertIn('"frame tail"', source)
        self.assertIn('"frame begin"', source)
        waits = (crates / "titlewaits.rs").read_text(encoding="utf-8")
        for key in ("way", "thread", "kind", "ms", "by", "by_ran_ms", "places", "by_places", '"frame wait"', '"frame path"'):
            self.assertRegex(waits, rf"[\s(]{key}\b" if key.isidentifier() else key)
        runs = (crates / "titlewaits/runs.rs").read_text(encoding="utf-8")
        for key in ("ms", "on_ms", "waited_ms", "polled_ms", "straight_ms", "commands", "phases", "phase", "phase_ms", "phase_commands", "idle",
                    "reads", "recording", "polling", "awake", "queued", "priority"):
            self.assertRegex(runs, rf"\n            {key}\b,? ")
        self.assertIn('"frame ran"', runs)
        stuck = (crates / "freeze/stuck.rs").read_text(encoding="utf-8")
        for key in ("thread", "worker", "ms", "looks", "state", "reason", "inside", "noted", "memory", "memory_looks", "lock", "lock_looks",
                    "title", "stack"):
            self.assertRegex(stuck, rf"\n            {key}\b,? ")
        self.assertIn('"frame stuck"', stuck)
        memory = (crates / "memcalls.rs").read_text(encoding="utf-8")
        for said in ("            thread,", "            calls = ", '"frame memory"', '"{} {} {:.2} {mib:.1} {:.2}"'):
            self.assertIn(said, memory)
        for thread in long_frames.THREADS:
            self.assertRegex(source, rf"\b{thread}_waited_us\b")
        capture = (crates / "capture.rs").read_text(encoding="utf-8")
        self.assertIn(f"WORLD_DRAWS: u64 = {long_frames.WORLD_DRAWS};", capture)


if __name__ == "__main__":
    unittest.main()
