use super::*;

fn state() -> State {
    State {
        ready: Default::default(),
        waits: Default::default(),
        standing: 0,
        since: None,
        frames: BTreeMap::new(),
        worst_frames: Vec::new(),
        late_in_frame: Vec::new(),
        total: Default::default(),
        created: Vec::new(),
        created_on_list: 0,
        created_total: 0,
    }
}

#[test]
fn waits_side_by_side_count_once_in_what_the_frame_stood() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut s = state();
    // Two threads from 0 to 300 and from 100 to 900, then one alone from 2,000 to 2,050.
    s.enter(at(0), 7);
    s.enter(at(100), 7);
    s.leave(1, at(300));
    assert_eq!(s.total[1].stood, Duration::ZERO, "one still stands");
    s.leave(1, at(900));
    s.enter(at(2000), 9);
    s.leave(1, at(2050));
    assert_eq!(s.total[1].stood, Duration::from_millis(950));
    assert_eq!(s.total[0].stood, Duration::ZERO);
    assert_eq!((s.standing, s.since), (0, None));
    // By frame, the longest first. A frame of many short loads stands as long.
    for (i, frame) in [(0, 9), (1, 9), (2, 11)] {
        s.enter(at(3000 + 1000 * i), frame);
        s.leave(1, at(3000 + 1000 * i + 500));
    }
    s.settle(|_| false);
    s.late_in_frame.extend([1, 1, 2, 40]);
    assert_eq!(
        frames(&s.worst_frames, &s.late_in_frame),
        "9: 0 in 1050 ms, 7: 0 in 900 ms, 11: 0 in 500 ms, \
         in all 4 frames, late in one: median 1, p95 40, most 40"
    );
    assert!(s.frames.is_empty());
}

#[test]
fn only_the_first_to_ask_counts_the_pipeline_and_the_line_names_the_longest() {
    let shared = Mutex::new(state());
    let took = |us, read, driver| {
        Some(Took {
            us,
            phases: [0, 0, 0, read, 0, driver],
        })
    };
    let stand = |key: &'static str, kind, ms: u64, built, took: Option<Took>, first: bool| {
        let began = Instant::now() - Duration::from_millis(ms);
        shared.lock().unwrap().enter(began, 5);
        drop(Standing {
            state: &shared,
            stretch: 1,
            frame: 5,
            began,
            first: first.then(|| Asked {
                key,
                kind,
                made: Box::new(move || (built, took, key == "quick")),
            }),
            misses: 0,
        });
    };
    stand(
        "slow",
        Kind::Quad,
        1500,
        Built::Compiled,
        took(1_400_000, 0, 1_390_000),
        true,
    );
    stand("slow", Kind::Quad, 1500, Built::Compiled, None, false);
    stand(
        "quick",
        Kind::Graphics,
        120,
        Built::Loaded,
        took(100_000, 60_000, 30_000),
        true,
    );
    stand("short", Kind::Graphics, 3, Built::Unknown, None, true);
    let mut s = shared.into_inner().unwrap();
    s.ready[1].push("made".into());
    s.total[1].needed += 1;
    assert_eq!(s.frames[&5].0, 3, "three pipelines in the frame");
    let listed = |key: &str| matches!(key, "slow" | "made");
    s.settle(listed);
    let total = &s.total[1];
    assert_eq!((total.needed, total.not_ready, total.compiled), (4, 3, 1));
    assert_eq!((total.over_100ms, total.over_1s), (2, 1));
    assert_eq!(total.drawn_before, 1);
    assert_eq!(
        total.kinds.map(|k| [k[0], k[1], k[2]]),
        [[2, 2, 0], [1, 1, 1], [0; 3]]
    );
    assert!((1500..1600).contains(&(total.kinds[1][3] / 1000)));
    let [loaded, none, bad] = &total.split;
    assert!(loaded.text().starts_with("1 waits 12"), "{}", loaded.text());
    assert!(
        loaded.text().ends_with(
            ", translation 0 (0.0/0.0), gate 0 (0.0/0.0), root 0 (0.0/0.0), read 60 (60.0/60.0), \
             check 0 (0.0/0.0), driver 30 (30.0/30.0), rest 10 (10.0/10.0)"
        ),
        "{}",
        loaded.text()
    );
    assert!(
        none.text()
            .contains(" driver 1390 (1390.0/1390.0), rest 10 "),
        "{}",
        none.text()
    );
    assert!(
        bad.text().starts_with("0 waits 0 (0.0/0.0), "),
        "{}",
        bad.text()
    );
    // The made one of the list was needed too, only the slow one was not ready.
    assert_eq!(total.on_list[..2], [2, 1]);
    assert!((1500..1600).contains(&(total.on_list[2] / 1000)));
    let text = waits(&total.worst, listed);
    assert!(
        text.starts_with("slow 15")
            && text.contains(" compiled on the list, quick 12")
            && text.ends_with(" loaded"),
        "{text}"
    );
    // Settled once: the next line adds nothing for them.
    s.settle(listed);
    assert_eq!(s.total[1].on_list[..2], [2, 1]);
}

#[test]
fn nothing_is_counted_before_the_world() {
    // The world is up only in a process that drew it.
    assert!(now().is_none());
    let shader = crate::pipeline::shader("compute", b"early");
    let p = Pending::new(vec![shader], None);
    assert!(wait(&p, 0, true).is_none());
    ready(&p);
    created("early");
    let state = STATE.lock().unwrap();
    assert_eq!(state.standing, 0);
    assert_eq!(state.created_total, 0);
    assert_eq!(state.total[0].needed + state.total[1].needed, 0);
}

#[test]
fn the_median_and_the_tail_are_those_of_the_samples() {
    assert_eq!(middle_and_tail([].into_iter()), "0.0/0.0");
    assert_eq!(middle_and_tail([7_000].into_iter()), "7.0/7.0");
    // 1 to 100 ms, in any order: the 50th and the 95th.
    let all = (1..=100u32).rev().map(|ms| ms * 1000);
    assert_eq!(middle_and_tail(all), "50.0/95.0");
    let mut split = Split::default();
    // Nineteen quick reads and one slow driver: the sum hides which it is.
    for i in 0..20u32 {
        let driver = if i == 0 { 900_000 } else { 200 };
        let phases = [0, 0, 0, 3_000, 0, driver];
        split.add(
            u64::from(driver) + 3_500,
            Took {
                us: driver + 3_100,
                phases,
            },
        );
    }
    let text = split.text();
    for part in [
        "20 waits 974 ",
        "queue 8 (0.4/0.4)",
        "read 60 (3.0/3.0)",
        "driver 904 (0.2/0.2)",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}
