use super::*;

fn state() -> State {
    State {
        ready: Default::default(),
        waits: Default::default(),
        standing: 0,
        since: None,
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
    s.enter(at(0));
    s.enter(at(100));
    s.leave(1, at(300));
    assert_eq!(s.total[1].stood, Duration::ZERO, "one still stands");
    s.leave(1, at(900));
    s.enter(at(2000));
    s.leave(1, at(2050));
    assert_eq!(s.total[1].stood, Duration::from_millis(950));
    assert_eq!(s.total[0].stood, Duration::ZERO);
    assert_eq!((s.standing, s.since), (0, None));
}

#[test]
fn only_the_first_to_ask_counts_the_pipeline_and_the_line_names_the_longest() {
    let shared = Mutex::new(state());
    let stand = |key: &'static str, first: bool, ms: u64, built: &'static dyn Fn() -> Built| {
        let began = Instant::now() - Duration::from_millis(ms);
        shared.lock().unwrap().enter(began);
        drop(Standing {
            state: &shared,
            stretch: 1,
            began,
            first: first.then_some(key),
            built,
            misses: 0,
        });
    };
    stand("slow", true, 1500, &|| Built::Compiled);
    stand("slow", false, 1500, &|| Built::Compiled);
    stand("quick", true, 120, &|| Built::Loaded);
    stand("short", true, 3, &|| Built::Unknown);
    let mut s = shared.into_inner().unwrap();
    s.ready[1].push("made".into());
    s.total[1].needed += 1;
    let listed = |key: &str| matches!(key, "slow" | "made");
    s.settle(listed);
    let total = &s.total[1];
    assert_eq!((total.needed, total.not_ready, total.compiled), (4, 3, 1));
    assert_eq!((total.over_100ms, total.over_1s), (2, 1));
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
    assert!(wait("early", true, &|| Built::Unknown).is_none());
    ready("early");
    created("early");
    let state = STATE.lock().unwrap();
    assert_eq!(state.standing, 0);
    assert_eq!(state.created_total, 0);
    assert_eq!(state.total[0].needed + state.total[1].needed, 0);
}
