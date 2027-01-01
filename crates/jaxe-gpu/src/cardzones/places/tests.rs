use super::*;
use crate::cardzones::kinds;

fn mark(name: &'static str, kind: Option<Kind>, detail: &str) -> Mark {
    let detail = (!detail.is_empty()).then(|| detail.into());
    Mark { kind, calls: 1, parts: 1, detail, ..Mark::of(None, name.into()) }
}

#[test]
fn a_stretch_between_lists_is_told_by_its_length_and_its_neighbours() {
    let mut gaps = Gaps::default();
    for us in [3, 30, 40] {
        gaps.add(Begins::Submission, us, us as f64, "compute a", "draws: b");
    }
    gaps.add(Begins::Call, 300, 300.0, "compute a", "compute c");
    // A tick is a microsecond here, and two frames went by.
    let line = gaps.line(|t| t as f64 / 1000.0, 2.0, 1).unwrap();
    for part in [
        "a submission with no wait ahead 0.036 (1.5): under 5 us 0.002 (0.5), under 50 us 0.035 (1.0)",
        "a further call of one submission 0.150 (0.5): longer 0.150 (0.5)",
        "by what lies ahead > behind: compute a > compute c, a further call of one submission, 0.150 (0.5), longest 0.300",
    ] {
        assert!(line.contains(part), "{part}\nin {line}");
    }
    assert!(!line.contains("draws: b"), "one row alone: {line}");
    assert!(Gaps::default().line(|_| 0.0, 1.0, 9).is_none());
}

#[test]
fn a_barrier_is_told_with_the_programs_around_it() {
    let full = Kind::Barrier(kinds::Barrier::of(&[crate::barriers::FULL], &[], |_| false, false, false));
    let marks = [
        mark(START, None, ""),
        mark("title: barriers", Some(full), "x"),
        mark("compute a", None, ""),
        mark("title: clears", None, ""),
        mark("title: barriers", Some(full), "y"),
        mark("title: clears", None, ""),
        mark("draws: b", None, ""),
        mark("title: barriers", Some(full), ""),
    ];
    let t = [0, 1, 11, 12, 13, 113, 114, 115, 120];
    let mut all = Barriers::default();
    barriers(&mut all, &marks, &t);
    barriers(&mut all, &marks, &t);
    let line = barriers_line(&all, |t| t as f64, 2.0, 2).unwrap();
    let kind = full.text();
    assert!(line.contains(&format!(": compute a > draws: b [{kind}] [y] 100.000 (1.0, longest 100.000); ")), "{line}");
    assert!(line.ends_with(&format!("the list's start > compute a [{kind}] [x] 10.000 (1.0, longest 10.000)")), "{line}");
    let [first, last] = ends(&marks);
    assert_eq!((&*first.name, &*last.name), ("compute a", "draws: b"));
    let [first, last] = ends(&marks[..2]);
    assert_eq!((&*first.name, &*last.name), (START, "title: barriers"));
}

#[test]
fn what_begins_behind_a_stretch_is_told_by_its_submission_its_call_and_its_wait() {
    use crate::cardzones::{SPANS, Sending, Span, WAIT_COPY, between};
    if crate::host::test_card::apart_with(&[("JAXE_CARD_TIMES", "1")]) {
        return;
    }
    let span = |start: u64, submission: u64, behind: u16, begins: bool, place: &'static str| Span {
        start,
        end: start + 100,
        sent: Sending { submission, clock: 1, behind },
        last: "title: barriers".into(),
        first: place.into(),
        place: place.into(),
        begins,
    };
    SPANS[0].lock().unwrap().spans = vec![
        span(1000, 1, 0, false, "a"),
        span(1102, 1, 0, false, "b"),
        span(1210, 1, 0, true, "c"),
        span(1330, 2, 0, false, "d"),
        span(1480, 3, WAIT_COPY, false, "e"),
    ];
    // A tick is a microsecond.
    let gaps = between(0, 1_000_000);
    let line = gaps.places.line(|t| t as f64 / 1000.0, 1.0, 9).unwrap();
    for part in [
        "a submission with no wait ahead 0.020 (1.0): under 50 us",
        "a submission behind a wait 0.050 (1.0): under 100 us",
        "a further call of one submission 0.008 (1.0): under 10 us",
        "a list of the same call 0.002 (1.0): under 5 us",
        "a > b, a list of the same call",
        "b > c, a further call of one submission",
        "c > d, a submission with no wait ahead",
        "d > e, a submission behind a wait",
    ] {
        assert!(line.contains(part), "{part}\nin {line}");
    }
    assert_eq!((gaps.inside.ticks, gaps.sent.ticks), (10, 70), "the older rows stay as they were");
}
