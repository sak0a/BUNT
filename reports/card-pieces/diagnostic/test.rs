fn trial(input: &[(usize, u32, u32, u32, bool)], inflight: bool) -> Counts {
    let owner = [Arc::new(0), Arc::new(1)];
    let mut at = 4;
    let mut ranges: Vec<_> = input
        .iter()
        .map(|&(id, first, pieces, skew, compared)| {
            let span = super::CardSpan {
                first,
                pieces,
                skew,
                from: 0,
                to: 1,
            };
            let row = CardRange {
                shadow: owner[id].clone(),
                declared: (0, 1),
                span,
                at,
                compared,
                groups: pieces,
            };
            if compared {
                at += pieces;
            }
            row
        })
        .collect();
    let c = measure(&ranges, inflight);
    if inflight {
        super::share_card_pieces(&mut ranges);
    }
    let before = || ranges.iter().filter(|r| r.compared);
    let groups = before().map(|r| u64::from(r.span.pieces)).sum::<u64>();
    let calls = before().count() as u64;
    let ok = inflight && calls != 0 && calls == input.len() as u64;
    assert_eq!(c.plans, 1);
    assert_eq!(c.empty + c.partial + c.unavailable + c.eligible, 1);
    assert_eq!(c.empty, u64::from(input.is_empty()));
    assert_eq!(c.partial, u64::from(calls != input.len() as u64));
    assert_eq!(c.eligible, u64::from(ok));
    assert_eq!(c.ranges, input.len() as u64);
    assert_eq!(c.pieces, input.iter().map(|r| u64::from(r.2)).sum::<u64>());
    assert_eq!((c.compared_groups, c.compared_dispatches), (groups, calls));
    assert_eq!(
        (c.eligible_groups, c.eligible_dispatches),
        if ok { (groups, calls) } else { (0, 0) }
    );
    assert_eq!(
        c.duplicate_groups,
        groups - before().map(|r| u64::from(r.groups)).sum::<u64>()
    );
    assert_eq!(
        c.joined_dispatches,
        calls - before().filter(|r| r.groups > 0).count() as u64
    );
    assert_eq!(c.with_alias, u64::from(c.duplicate_groups != 0));
    assert_eq!(c.with_join, u64::from(c.joined_dispatches != 0));
    c
}

pub(super) fn run_tests() {
    let a = (0, 0, 1, 0, true);
    trial(&[], true);
    trial(&[a, a], false);
    trial(&[a, a, (0, 1, 1, 0, false)], true);
    trial(&[a, (1, 0, 1, 0, true), (1, 1, 1, 4, true)], true);
    trial(&[(0, 0, 65535, 0, true), (0, 65535, 1, 0, true)], true);
    trial(&[(0, 0, 65534, 0, true), (0, 65534, 1, 0, true)], true);
    assert_eq!(trial(&[a, a, a], true).duplicate_groups, 2);
    let adjacent = trial(&[a, (0, 1, 1, 0, true)], true);
    assert_eq!(
        (adjacent.duplicate_groups, adjacent.joined_dispatches),
        (0, 1)
    );
    let mut seed = 42157u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..10000 {
        let mut rows = Vec::new();
        let mut first = 0;
        for _ in 0..rnd() % 40 {
            first += rnd() % 5;
            rows.push((
                (rnd() % 8 == 0) as usize,
                first,
                1 + rnd() % 6,
                rnd() % 7 / 6,
                rnd() % 40 != 0,
            ));
        }
        trial(&rows, rnd() % 5 != 0);
    }
    observe(&[], true);
    observe(&[], false);
    let lock = TOTAL.lock().unwrap();
    assert_eq!(lock.as_ref().unwrap().empty, 2);
    observe(&[], false);
    missing();
    line(1.0);
    drop(lock);
    for counter in [&DROPPED, &NO_WORK, &SKIPPED] {
        assert_eq!(counter.load(Relaxed), 1);
    }
    line(1.0);
    for counter in [&DROPPED, &NO_WORK, &SKIPPED] {
        assert_eq!(counter.load(Relaxed), 0);
    }
    assert!(TOTAL.lock().unwrap().is_none());
    println!("PASS 8 fixtures, 10000 mixed schedules, nonblocking contention and reset");
}
