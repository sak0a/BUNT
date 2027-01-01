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
            from: None,
            begin: from + begin,
            done: from + end,
            end: from + end,
            beside: None,
            apart: None,
            sent: 0,
            pages: [0; 2],
            copies: Copies::default(),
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
    frames.recorded(Job {
        frame: 3,
        phase: None,
        taken: None,
        from: None,
        begin: 0,
        done: 1,
        end: 1,
        beside: None,
        apart: None,
        sent: 0,
        pages: [0; 2],
        copies: Copies::default(),
    });
    frames.begins(30_200);
    assert_eq!((frames.number, frames.sums.len(), frames.jobs.len(), frames.late), (5, 3, 0, 1));
    let lines = frames.report(EACH, &[], |p| format!("p{p}"));
    assert!(
        lines[0].contains("10.00 ms from one to the next, 7.00 of it for all phases and 3.00 outside"),
        "{lines:?}"
    );
    assert!(lines[0].contains("took 9.00 ms together") && lines[0].ends_with("1 jobs ended late"), "{lines:?}");
    assert!(lines[2].contains(": p1 6.00 (1.0, 0.5, 100 %); p2 2.00 (1.0, 1.0, 0 %)"), "{lines:?}");
    assert!(lines.len() == 3 && frames.report(EACH + 1, &[], |_| String::new()).is_empty());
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
    // If it may go past none it gets that last one when the two before are taken, which is no sooner than with five.
    assert_eq!(six_in_turn(&jobs), 9);
    assert_eq!([true, false].map(|need| six_in_turn(&[(3, need); 6])), [6, 3]);
    // It begins with the sixth job, and what comes behind waits for one of the five all the same.
    let jobs = [(4, true), (4, true), (4, true), (4, true), (4, true), (3, false), (2, true), (1, false)];
    assert_eq!((six_in_turn(&jobs), six(&jobs), six_in_turn(&[])), (6, 6, 0));
}

#[test]
fn the_share_that_needs_no_second_context_is_told_with_what_does_not_fit() {
    let mut frames = Frames::default();
    let job = |phase, begin, end, beside, sent| Job {
        frame: 1,
        phase: Some(phase),
        taken: Some(begin),
        from: None,
        begin,
        done: end,
        end,
        beside,
        // (With few kinds the first needs none.)
        apart: beside.map(|_| false),
        sent,
        pages: [0; 2],
        copies: Copies::default(),
    };
    frames.begins(0);
    // (In the order they were taken. The last that needs one is taken at 4 ms, and only then is it the turn of 2.)
    for n in 0..7 {
        frames.recorded(job(1, n, n + 4_000, Some(true), 9));
    }
    for one in [job(2, 7, 5_007, Some(false), 0), job(3, 8, 2_008, Some(false), 4), job(4, 9, 1_009, None, 0)] {
        frames.recorded(one);
    }
    frames.begins(10_000);
    let lines = frames.report(EACH, &[], |p| format!("p{p}"));
    let line = lines.iter().find(|l| l.starts_with("compute queues: ")).unwrap();
    assert!(line.starts_with("compute queues: 7.00 ms of the queued jobs, 19 %, need no second context"), "{line}");
    assert!(
        line.contains(
            "8.0 ms in their order, 8.0 the longest first. If it goes past no other job, as it has to: 9.0. With only the kinds \
             0x840c there 35.00 ms need none, and it is 9.0. 8 jobs noted"
        ),
        "{line}"
    );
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
        // (The structures of the rays need theirs for a kind that others wait for.)
        let needs = |function: usize| {
            let record = [0, base + function];
            // SAFETY: records and words of the test's own.
            unsafe { super::needs(record.as_ptr() as usize) }
        };
        assert_eq!(needs(0x93_CD10), [Some(kinds[0] & 0x40 != 0), Some(false)]);
        [0x4A_DB60, 0x15B_4AA0, 0x1234].map(needs)
    };
    let both = |of: [Option<bool>; 3]| of.map(|needs| [needs; 2]);
    assert_eq!(look([0xDE4F; 2]), both([Some(false), Some(true), None]));
    assert_eq!(look([0x5C43; 2]), both([Some(false), Some(false), None]));
    assert_eq!(look([0, 8]), both([Some(false), Some(true), None]));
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
    let lines = frames.report(from + EACH, &[What::Phase(1, 700)], |_| String::new());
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
    let links = [("update", Link::Update), ("submit", Link::Submit), ("present", Link::Present)];
    assert!(links.iter().all(|(name, link)| delay(Some(&format!("{name}:4000"))) == Some(What::Link(*link, 4_000))));
    assert_eq!(delays(Some("run:900, update:4000")), [What::Run(900), What::Link(Link::Update, 4_000)]);
    assert!([None, Some("0"), Some("1:700,"), Some("run:900,flip:1")].map(delays).iter().all(Vec::is_empty));
}

/// Three that take turns: the first shows whole, the second only over 3 ms, which is how far that link is from being the
/// one that decides, and the third not at all. A turn that is cut short is not compared, nor taken for another's.
#[test]
fn several_delays_take_turns_and_each_has_its_own_line() {
    let mut frames = Frames::default();
    let what = [What::Run(1_000), What::Link(Link::Update, 4_000), What::Link(Link::Present, 4_000)];
    let mut from = 1_000;
    let mut seen = Vec::new();
    for n in 1..14 * TURN {
        let by = slowed_by(&what, n);
        if seen.last() != Some(&by) {
            seen.push(by);
        }
        let more = match by {
            Some(What::Run(us)) => us,
            Some(What::Link(Link::Update, us)) => us - 3_000,
            _ => 0,
        };
        // (No job in the last frame of a slowed turn: a loading screen. The next turn is the other delay's.)
        if n == 8 * TURN - 1 {
            frames.begins(from);
        } else {
            frame(&mut frames, from, 5_000, &[(1, 10, 5_000)]);
        }
        from += 9_000 + more;
    }
    frames.begins(from);
    assert_eq!(&seen[..7], [None, Some(what[0]), None, Some(what[1]), None, Some(what[2]), None]);
    assert!(slowed_by(&[], TURN).is_none() && slowed_by(&what[..1], 3 * TURN) == Some(what[0]));
    let lines = frames.report(from + EACH, &what, |_| String::new());
    let of = |start: &str| lines.iter().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("{start}: {lines:?}"));
    assert!(
        of("Run(1000)").ends_with("takes 1.00 ms more with it, give or take 0.00, over 2 pairs of 64 frames"),
        "{lines:?}"
    );
    let update = of("Link(Update, 4000)");
    assert!(
        update.contains("takes 1.00 ms more with it, give or take 0.00, over 2 pairs")
            && update.contains(", held up 0 times"),
        "{update}"
    );
    assert!(of("Link(Present, 4000)").contains("takes 0.00 ms more"), "{lines:?}");
}

/// The title's threads as they call in: two jobs of the queue, one of them slowed, and a phase of the render thread's.
#[test]
fn a_job_is_told_with_its_phase_and_its_wait() {
    const CHILD: &str = "JAXE_TEST_RECORDING_CHILD";
    if std::env::var_os(CHILD).is_none() {
        for (times, delay) in [("1", "0"), ("0", "7:20000"), ("0", "update:3000"), ("0", "0")] {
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
    let slow = delay(Some("7:20000")).is_some_and(|seven| asked().delays == [seven]);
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
                        let whole = phase(number);
                        // (Part of the other.)
                        drop(phase(99));
                        drop(whole);
                        // (The title closes the list.)
                        spin(500);
                    });
                }
            });
            frame
        })
    };
    // (A link is held up by who comes to it, and only in the frames that are slowed.)
    let held = || {
        let before = links::held(Link::Update);
        links::at(Link::Update);
        links::held(Link::Update) - before
    };
    for n in 0..70 {
        assert_eq!(one(n), n);
        assert_eq!(held(), u64::from(asked().delays == [What::Link(Link::Update, 3_000)] && n + 1 >= TURN), "{n}");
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
        assert!(f.jobs.iter().filter(|j| j.taken.is_some()).all(|j| j.begin <= j.done && j.done + 500 <= j.end));
        for (number, waited, took) in queued {
            assert!(waited >= 2_000 && (took >= 20_000) == (slow && number == 7), "{number}: {waited}, {took}");
        }
    });
}

/// Two threads in two batches. Phase 3 takes until 2,000 and phase 78 waits for it. The render thread's own phase 9 is
/// over at 5,000. In the second batch the lighting is queued 1,000 after the first job.
#[test]
fn a_late_job_was_queued_late_or_taken_late_or_stood() {
    let mut frames = Frames::default();
    let job = |phase, [queued, asked, at, taken, end]: [u64; 5], stands, batch, came, empty| Job {
        frame: 1,
        phase: Some(phase),
        taken: Some(taken),
        from: Some(queue::Taken { asked, at, queued, stands, batch, came, empty }),
        begin: taken + 10,
        done: end - 50,
        end,
        beside: None,
        apart: None,
        sent: 0,
        pages: [0; 2],
        copies: Copies::default(),
    };
    frames.begins(1_000);
    frames.batches = vec![
        queue::Batch { first: 1_100, queued: 1_300, threads: 2 },
        queue::Batch { first: 5_000, queued: 6_100, threads: 2 },
    ];
    frames.wakes = vec![1_100, 1_200, 5_000, 6_000];
    frames.left = vec![
        queue::Left { batch: 1, at: 2_600, came: None, empty: 0 },
        queue::Left { batch: 1, at: 3_010, came: None, empty: 0 },
        queue::Left { batch: 2, at: 6_300, came: Some(6_100), empty: 200 },
        queue::Left { batch: 2, at: 8_000, came: None, empty: 0 },
    ];
    for one in [
        job(3, [1_090, 1_150, 1_160, 1_160, 2_000], false, 1, Some(1_150), 0),
        job(78, [1_190, 1_250, 1_250, 2_010, 3_000], true, 1, Some(1_250), 0),
        job(4, [1_250, 2_000, 2_000, 2_000, 2_600], false, 1, None, 0),
        Job {
            phase: Some(9),
            taken: None,
            from: None,
            begin: 3_500,
            done: 4_900,
            end: 4_900,
            ..job(9, [1; 5].map(|n| n * 100), false, 0, None, 0)
        },
        job(5, [4_990, 5_050, 5_050, 5_050, 5_300], false, 2, Some(5_050), 0),
        job(1, [6_000, 6_000, 6_000, 6_000, 8_000], false, 2, None, 700),
    ] {
        frames.recorded(one);
    }
    // (It is asked for at the begin of the frame after it.)
    frames.run = 7_500;
    (frames.jobs[1].pages, frames.jobs[2].pages) = ([31, 0], [12, 7]);
    frames.begins(10_000);
    let Threads { does, rest, pages, .. } = frames.sums[0].threads;
    assert_eq!(does, [840 + 990 + 600 + 250 + 2_000, 760, 700 + 200, 50 + 50 + 50 + 100, 10, 400 + 1_700, 6_300]);
    assert_eq!((does.iter().sum::<u64>(), rest), (2 * 7_500, 7_500 - 1_300 - 1_400));
    assert_eq!((frames.sums[0].waited, frames.sums[0].busy), (10 * 5 + 760, 4_630));
    let lines = frames.report(EACH, &[], |p| format!("p{p}"));
    let line =
        |start: &str| lines.iter().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("{start}: {lines:?}"));
    assert!(
        line("what 2 recording threads did").contains(": 4.68 at their jobs, 0.76 at a job that had to wait"),
        "{lines:?}"
    );
    assert!(
        line("the render thread queued").ends_with(
            "in 2 batches a frame: the first wake 0.10 ms after the frame's begin, all queued after 5.10. It spent 1.30 ms \
             queueing them, 0.00 waiting for jobs, 1.40 on phases of its own and 4.80 on the rest, such as handing lists on. \
             0.00 of that is our own part of it, and 0.00 of the first the queue's lock"
        ),
        "{lines:?}"
    );
    // (Nobody looked at the pages in this test.)
    assert!(!lines.iter().any(|l| l.starts_with("pages")) && (pages.had, pages.shared) == (31, 7), "{pages:?}");
    let came = line("how the longest came");
    assert!(came.contains(": p1 2.0, 5.00, 5.00, 5.01; p78 1.0, 0.19, 0.25, 1.02, stood 0.76 in 100 % until p3 was over (100 %); p3 1.0"), "{came}");
    assert!(!came.contains("p9"), "{came}");
}

/// A phase that is over by chance in some frames is not what a job waited for.
#[test]
fn a_job_that_no_phase_let_go_on_is_told_so() {
    let mut frames = Frames::default();
    for n in 0..5u64 {
        let begin = 1_000 + n * 10_000;
        let frame = frames.begins(begin);
        let job = |phase, taken: u64, end: u64, stands| Job {
            frame,
            phase: Some(phase),
            taken: Some(begin + taken),
            from: Some(queue::Taken { asked: begin, at: begin, stands, batch: 1, ..Default::default() }),
            begin: begin + taken,
            done: begin + end,
            end: begin + end,
            beside: None,
            apart: None,
            sent: 0,
            pages: [0; 2],
            copies: Copies::default(),
        };
        frames.recorded(job(3, 0, if n < 2 { 1_950 } else { 1_600 }, false));
        frames.recorded(job(78, 2_000, 3_000, true));
    }
    frames.begins(60_000);
    let lines = frames.report(EACH + 60_000, &[], |p| format!("p{p}"));
    let came = lines.last().unwrap();
    assert!(came.contains("p78 1.0, 0.00, 0.00, 2.00, stood 2.00 in 100 % for no phase"), "{came}");
}

/// The lowest of all frames counts, not the usual one: a stand-still needs one.
#[test]
fn the_pages_left_for_all_are_told_for_the_usual_and_the_worst_frame() {
    let mut frames = Frames::default();
    let taken = queue::Taken { batch: 1, ..Default::default() };
    for (n, fewest) in [40, 44, 9].into_iter().enumerate() {
        let begin = 1_000 + n as u64 * 10_000;
        frames.begins(begin);
        frames.jobs.push(Job {
            frame: n as u64 + 1,
            phase: Some(6),
            taken: Some(begin),
            from: Some(taken),
            begin,
            done: begin,
            end: begin,
            beside: None,
            apart: None,
            sent: 0,
            pages: [20 + n as u8, n as u8],
            copies: Copies::default(),
        });
        frames.pages = queue::Pages { fewest, most: 44, ..Default::default() };
        frames.close(begin + 10_000);
        frames.jobs.clear();
    }
    let lines = frames.report(EACH + 60_000, &[], |p| format!("p{p}"));
    assert!(
        lines.iter().any(|l| l
            == "pages of command memory that no job has for itself: 44 at most, the fewest left in a frame 40, in the lowest 9. \
                One job had 21 pages at its end, 1 of them of those, in the highest 22 and 2"),
        "{lines:?}"
    );
}

/// What the title's copies of views cost goes to the phase they were made in, and to the frames of the report.
#[test]
fn copies_of_views_and_their_waits_are_told_by_phase() {
    let mut frames = Frames::default();
    let job = |frame, phase, begin: u64, copies| Job {
        frame,
        phase: Some(phase),
        taken: Some(begin),
        from: None,
        begin,
        done: begin + 1_000,
        end: begin + 1_000,
        beside: None,
        sent: 0,
        copies,
        apart: None,
        pages: [0; 2],
    };
    for n in 0..4u64 {
        let begin = 1_000 + n * 10_000;
        let frame = frames.begins(begin);
        // 1,600 calls of 0.2 us with 10 waits of 30 us in all, 480 of them without one, and a phase with none.
        frames.recorded(job(frame, 1, begin, Copies::of(1_600, 0.2, 10, 30.0)));
        frames.recorded(job(frame, 11, begin, Copies::of(480, 0.2, 0, 0.0)));
        frames.recorded(job(frame, 3, begin, Copies::default()));
    }
    frames.begins(60_000);
    let lines = frames.report(EACH + 60_000, &[], |p| format!("p{p}"));
    let line = |what: &str| lines.iter().find(|l| l.contains(what)).unwrap_or_else(|| panic!("{what}: {lines:?}"));
    let whole = line("copies of single views, a frame");
    // (The clock is looked at as the test goes, so a figure may be off in its last place.)
    assert!(whole.contains(": 2080 in the phases, 0.4"), "{whole}");
    let by = line("those copies by phase");
    let of = by.rsplit(": ").next().unwrap();
    let parts: Vec<&str> = of.split("; ").collect();
    assert!(parts.len() == 2 && parts[0].starts_with("p1 0.") && parts[1].starts_with("p11 0."), "{by}");
    assert!(parts[0].contains("(1600), 0.03") && parts[0].contains("(10.0), 0.000 (0.0)"), "{by}");
    assert!(parts[1].ends_with("(480), 0.000 (0.0), 0.000 (0.0)"), "{by}");
}
