use super::*;

/// One frame of `jobs`, begin and end after `from`: phase 9 by the render thread, others by a thread that waited 10.
fn frame(frames: &mut Frames, from: u64, run: u64, jobs: &[(u32, u64, u64)]) {
    let frame = frames.begins(from);
    for &(phase, begin, end) in jobs {
        let taken = (phase != 9).then_some(from + begin - 10);
        frames.recorded(Job { frame, phase: Some(phase), taken, begin: from + begin, end: from + end });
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
    frames.recorded(Job { frame: 3, phase: None, taken: None, begin: 0, end: 1 });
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
