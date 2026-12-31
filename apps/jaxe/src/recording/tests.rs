use super::*;

/// One frame of `jobs`, begin and end after `from`: phase 9 by the render thread, others by a thread that waited 10.
fn frame(frames: &mut Frames, from: u64, run: u64, jobs: &[(u32, u64, u64)]) {
    let frame = frames.begins(from);
    for &(phase, begin, end) in jobs {
        let taken = (phase != 9).then_some(from + begin - 10);
        frames.recorded(Job {
            frame,
            phase: Some(phase),
            taken,
            begin: from + begin,
            end: from + end,
            beside: None,
            sent: 0,
        });
    }
    frames.run = run;
}

#[test]
fn a_frame_is_from_one_call_for_all_phases_to_the_next() {
    let mut frames = Frames::default();
    for n in 0..3 {
        frame(
            &mut frames,
            100 + n * 10_000,
            7_000,
            &[(2, 1_000, 3_000), (3, 3_000, 4_000), (1, 500, 6_500), (9, 0, 1_000)],
        );
    }
    assert_eq!((frames.number, frames.sums.len()), (3, 2));
    let s = frames.sums[1];
    assert_eq!((s.period, s.run, s.busy, s.waited, s.own), (10_000, 7_000, 9_000, 30, 1_000));
    // One without jobs is none, and a job that ends in the frame after its own is told.
    frames.begins(30_100);
    frames.recorded(Job { frame: 3, phase: None, taken: None, begin: 0, end: 1, beside: None, sent: 0 });
    frames.begins(30_200);
    assert_eq!((frames.number, frames.sums.len(), frames.jobs.len(), frames.late), (5, 3, 0, 1));
    let lines = frames.report(EACH, None, |p| format!("p{p}"));
    assert!(
        lines[0].contains("10.00 ms from one to the next, 7.00 of it for all phases and 3.00 outside"),
        "{lines:?}"
    );
    assert!(lines[0].contains("took 9.00 ms together") && lines[0].ends_with("1 jobs ended late"), "{lines:?}");
    assert!(lines[2].contains(": p1 6.00 (1.0, 0.5, 100 %); p2 2.00 (1.0, 1.0, 0 %)"), "{lines:?}");
    assert!(lines.len() == 3 && frames.report(EACH + 1, None, |_| String::new()).is_empty());
}

#[test]
fn the_threads_take_jobs_as_they_get_free() {
    // One long job last. More threads help less than taking it first, and then not at all, unless it is halved.
    let jobs = [1, 1, 1, 1, 1, 1, 1, 6];
    assert_eq!([5, 6, 8].map(|n| pool(&jobs, n)), [7, 7, 6]);
    assert_eq!([5, 6, 8].map(|n| pool(&[6, 1, 1, 1, 1, 1, 1, 1], n)), [6, 6, 6]);
    let mut frames = Frames::default();
    let ms = |at: u64, long: u64| (1, at * 1_000 + 10, (at + long) * 1_000 + 10);
    frame(&mut frames, 0, 8_000, &[ms(0, 1), ms(0, 1), ms(0, 1), ms(0, 1), ms(0, 1), ms(1, 1), ms(1, 1), ms(1, 6)]);
    frames.begins(9_000);
    assert_eq!(frames.sums[0].pools, [[7_000, 7_000, 7_000, 6_000], [6_000; 4], [3_000; 4]]);
    assert_eq!((median([]), median([3, 1, 2])), (0, 2));
}

/// A sixth thread takes what needs no second context from further back, and nothing else.
#[test]
fn a_sixth_thread_takes_only_jobs_that_need_no_second_context() {
    let all = |need| six(&[(3, need); 6]);
    assert_eq!((all(true), all(false)), (6, 3));
    // It passes two that need one, and has nothing to do behind the last it may take.
    let jobs = [(4, true), (4, true), (4, true), (4, true), (4, true), (4, true), (4, true), (5, false)];
    assert_eq!(six(&jobs), 8);
    assert_eq!(pool(&jobs.map(|j| j.0), 5), 9);
    assert_eq!(six(&[]), 0);
}

#[test]
fn the_share_that_needs_no_second_context_is_told_with_what_does_not_fit() {
    let mut frames = Frames::default();
    let job = |phase, begin, end, beside, sent| Job {
        frame: 1,
        phase: Some(phase),
        taken: Some(begin),
        begin,
        end,
        beside,
        sent,
    };
    frames.begins(0);
    for one in [
        job(1, 0, 6_000, Some(true), 9),
        job(2, 0, 3_000, Some(false), 0),
        job(3, 0, 2_000, Some(false), 4),
        job(4, 0, 1_000, None, 0),
    ] {
        frames.recorded(one);
    }
    frames.begins(10_000);
    let lines = frames.report(EACH, None, |p| format!("p{p}"));
    let line = lines.iter().find(|l| l.starts_with("compute queues: ")).unwrap();
    assert!(line.starts_with("compute queues: 5.00 ms of the queued jobs, 42 %, need no second context"), "{line}");
    assert!(line.contains("6.0 ms in their order, 6.0 the longest first. 2 jobs noted"), "{line}");
    assert!(line.ends_with("Not in the table: p4. In it as never, and yet they did: p3"), "{line}");
}

/// The title's record of a phase has its function, and two words say what may leave the graphics queue.
#[test]
fn a_phase_is_looked_up_by_its_function_and_the_kinds_of_both_frames() {
    static KINDS: [std::sync::atomic::AtomicU32; 2] = [const { std::sync::atomic::AtomicU32::new(0) }; 2];
    let table = jaxe_game::hooks::hooks(jaxe_game::KNOWN_BUILDS[0].blake3).unwrap().render_phases.unwrap().beside;
    let at = KINDS.as_ptr() as usize;
    let base = 0x1000;
    TITLE.set((base, jaxe_game::hooks::Beside { kinds: at - base, ..table })).unwrap();
    // The trees draw, the lighting has three kinds, and one is not known.
    let look = |kinds: [u32; 2]| {
        KINDS.iter().zip(kinds).for_each(|(word, k)| word.store(k, Ordering::Relaxed));
        [0x4A_DB60, 0x15B_4AA0, 0x1234].map(|function| {
            let record = [0, base + function];
            // SAFETY: records and words of the test's own.
            unsafe { needs(record.as_ptr() as usize) }
        })
    };
    assert_eq!(look([0xDE4F; 2]), [Some(false), Some(true), None]);
    assert_eq!(look([0x5C43; 2]), [Some(false), Some(false), None]);
    assert_eq!(look([0, 8]), [Some(false), Some(true), None]);
}

#[test]
fn a_delay_that_the_frame_waits_for_shows_in_it() {
    let mut frames = Frames::default();
    let mut from = 1_000;
    // (Number 0 is before the first.)
    for n in 1..6 * TURN {
        let more = if slowed(n) { 700 } else { 0 };
        frame(&mut frames, from, 5_000, &[(1, 10, 5_000 + more)]);
        // (The street gets busier.)
        from += 9_000 + more + n / 8;
    }
    frames.begins(from);
    let lines = frames.report(from + EACH, Some(What::Phase(1, 700)), |_| String::new());
    assert!(lines[3].contains("a frame takes 0.71 ms more with it, give or take 0.00, over 3 pairs"), "{lines:?}");
    assert_eq!([1, 2].map(|p| longer(Some(What::Phase(1, 700)), p, 5)), [700, 0]);
    assert_eq!([Some(What::All(10)), Some(What::Run(9)), None].map(|w| longer(w, 2, 5_000)), [500, 0, 0]);
}

#[test]
fn a_delay_is_a_phase_the_run_or_a_part_of_all() {
    assert_eq!(delay(Some("1:700")), Some(What::Phase(1, 700)));
    assert_eq!(delay(Some(" run : 900 ")), Some(What::Run(900)));
    assert_eq!(delay(Some("all:10")), Some(What::All(10)));
    for none in ["", "0", "1", "1:", "1:0", "all:101", "x:5", "1:20001", "run:20001", "all:-1"] {
        assert_eq!(delay(Some(none)), None, "{none}");
    }
}

/// The title's threads as they call in: two jobs of the queue, one of them slowed, and a phase of the render thread's.
#[test]
fn a_job_is_told_with_its_phase_and_its_wait() {
    const CHILD: &str = "JAXE_TEST_RECORDING_CHILD";
    if std::env::var_os(CHILD).is_none() {
        for (times, delay) in [("1", "0"), ("0", "7:3000"), ("0", "0")] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "recording::tests::a_job_is_told_with_its_phase_and_its_wait"])
                .envs([(CHILD, "1"), ("JAXE_RECORD_TIMES", times), ("JAXE_RECORD_DELAY", delay)])
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && out.contains("1 passed"),
                "{times} {delay}: {out}{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    }
    let slow = asked().delay.is_some();
    let one = |frame: u64| {
        run(|| {
            // SAFETY: no record.
            let phase = |id| unsafe { phase(id, 0) };
            drop(phase(62));
            std::thread::scope(|threads| {
                for number in [7, 8] {
                    threads.spawn(move || {
                        let _task = task();
                        spin(2_000);
                        let _phase = phase(number);
                        // (Part of the other.)
                        drop(phase(99));
                    });
                }
            });
            frame
        })
    };
    for n in 0..70 {
        assert_eq!(one(n), n);
    }
    frames(|f| {
        if !wanted() {
            assert_eq!((f.number, f.jobs.len()), (0, 0));
            return;
        }
        assert_eq!((f.number, f.sums.len(), f.late), (70, 69, 0));
        assert_eq!(f.jobs.iter().filter(|j| j.taken.is_none()).map(|j| j.phase).collect::<Vec<_>>(), [Some(62)]);
        let queued: Vec<_> =
            f.jobs.iter().filter_map(|j| Some((j.phase?, j.begin - j.taken?, j.end - j.begin))).collect();
        assert_eq!(queued.len(), 2);
        for (number, waited, took) in queued {
            assert!(waited >= 2_000 && (took >= 3_000) == (slow && number == 7), "{number}: {waited}, {took}");
        }
    });
}
