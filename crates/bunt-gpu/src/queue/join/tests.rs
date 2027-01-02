//! The queue's own line (`release_held`) and the host's own submission on queues that write down what they are told.
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::{Ahead, Held, QUEUE_IIDS, QueueDesc, Releaser, Written, create, lock, presented, queue, release_held, signal};
use super::super::{entry_tests, waiting_add};
use crate::barriers::FULL;
use crate::host::stand_in::{self, behind, calls, globals, reach, signalled};
use crate::host::{HostList, test_card};
use crate::list::{Detached, ValueWait};
use crate::object::{S_OK, This};
use crate::queues::{COMPUTE, GRAPHICS};

/// (No timestamps, for which the lists would need a heap.)
const APART: &[(&str, &str)] = &[("BUNT_CARD_TIMES", "0"), ("BUNT_JOIN_PARTS", "0")];
const JOINED: &[(&str, &str)] = &[("BUNT_CARD_TIMES", "0"), ("BUNT_JOIN_PARTS", " 1 ")];

/// A queue of the title's for host queue `on`.
fn new_queue(on: usize) -> usize {
    let mut out: This = std::ptr::null();
    let desc = QueueDesc { kind: if on == COMPUTE { 2 } else { 0 }, priority: 0, flags: 0, nodes: 1 };
    assert_eq!(create(std::ptr::null(), &desc, &QUEUE_IIDS[0], &mut out), S_OK);
    out as usize
}

/// A value in the title's memory.
fn value() -> &'static AtomicU64 {
    Box::leak(Box::new(AtomicU64::new(0)))
}

/// A part of one list, and that list as the queue will name it.
fn part(record: impl FnOnce(&HostList)) -> (Held, usize) {
    use windows::core::Interface;
    let list = stand_in::install_once().new_list().unwrap();
    record(&list);
    list.close();
    let name = list.list.as_raw() as usize;
    (Held::Run(vec![Detached::of(list)], vec![0], [0; 2]), name)
}

fn writes(list: &HostList, at: &AtomicU64, value: u64) {
    list.defer_write(at.as_ptr().cast(), Written::Value(value), 8);
}

fn waits(at: &'static AtomicU64, value: u64) -> Held {
    Held::Value(ValueWait::for_qword(at, value), presented())
}

/// Gives the title's queue `q` this, behind what it holds, and lets the queues go on.
fn give(q: usize, line: impl IntoIterator<Item = Held>) {
    lock(&queue(q as This).held).extend(line);
    waiting_add(q);
    release_held(None, Releaser::Queue);
}

/// The graphics queue has two submissions the card has not run: whatever comes is not waited for.
fn keep_busy(q: usize) {
    for _ in 0..2 {
        give(q, [part(|_| ()).0]);
    }
}

/// The lists of the graphics queue's calls after the first `skip`.
fn sent(skip: usize) -> Vec<Vec<usize>> {
    calls(GRAPHICS).into_iter().skip(skip).map(|(_, lists)| lists).collect()
}

/// Whether the card has all of `a` done and seen before any of `b`, both on the graphics queue: they are in calls of
/// their own, or a wait for all work stands between them.
fn kept_apart(a: usize, b: usize) -> bool {
    let all = calls(GRAPHICS);
    let at = |l: usize| {
        let (call, lists) = all.iter().enumerate().find(|(_, c)| c.1.contains(&l)).unwrap();
        (call, lists.1.iter().position(|&x| x == l).unwrap())
    };
    let ((call_a, a), (call_b, b)) = (at(a), at(b));
    call_a < call_b || call_a == call_b && a < b && all[call_a].1[a + 1..b].iter().any(|&l| globals(l) == [FULL])
}

#[test]
fn a_part_whose_wait_is_met_goes_with_the_one_ahead_behind_a_wait_for_all_work() {
    if test_card::apart_with(JOINED) {
        return;
    }
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    let (there, own) = (value(), value());
    there.store(7, Ordering::SeqCst);
    let before = signalled()[GRAPHICS];
    // The second part waits for what is in memory, the third for what the second writes.
    let ((a, a_), (b, b_), (c, c_)) = (part(|_| ()), part(|l| writes(l, own, 3)), part(|_| ()));
    give(q, [a, waits(there, 7), b, waits(own, 3), c]);
    let sent = sent(2);
    let [lists] = &sent[..] else { panic!("{sent:x?}") };
    let [x, first, y, second, z] = lists[..] else { panic!("{lists:x?}") };
    assert_eq!([x, y, z], [a_, b_, c_], "the title's order");
    assert_eq!([globals(first), globals(second)], [[FULL]; 2]);
    assert_eq!(signalled()[GRAPHICS], before + 1);
    assert!(lock(&queue(q as This).held).is_empty());
}

/// With the title's barriers folded into the lists ahead of them (`BUNT_FOLD_BARRIER_LISTS`) a list may still be open
/// when it is sent: the wait is recorded at its end and takes no list of its own.
#[test]
fn a_list_that_is_still_open_takes_the_wait_itself() {
    if test_card::apart_with(&[JOINED[0], JOINED[1], ("BUNT_FOLD_BARRIER_LISTS", "1")]) {
        return;
    }
    use windows::core::Interface;
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    let there = value();
    let open = || {
        let list = stand_in::install_once().new_list().unwrap();
        list.note_gpu_work();
        list.close_title();
        let name = list.list.as_raw() as usize;
        (Held::Run(vec![Detached::of(list)], vec![0], [0; 2]), name)
    };
    let ((a, a_), (b, b_)) = (open(), open());
    give(q, [a, waits(there, 0), b]);
    assert_eq!(sent(2), [[a_, b_]]);
    assert_eq!([globals(a_), globals(b_)], [vec![FULL], vec![]]);
}

/// By turns the same line goes as one submission in the frames of one state and as two in the other's. (Without the
/// `bench` feature nothing goes by turns.)
#[test]
fn what_is_sent_follows_the_turns() {
    if test_card::apart_with(&[APART[0], APART[1], ("BUNT_TURNS", "join-parts,12,4,3"), ("BUNT_PERF_LOG", "1")]) {
        return;
    }
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    let mut frames = [0; 2];
    for frame in 0..160 {
        let on = super::on();
        let n = calls(GRAPHICS).len();
        give(q, [part(|_| ()).0, waits(value(), 0), part(|_| ()).0]);
        assert_eq!(sent(n).len(), if on { 1 } else { 2 }, "frame {frame}");
        frames[usize::from(on)] += 1;
        crate::frame_lab::frame(16_000);
        if frame % 40 == 39 {
            stand_in::land();
            keep_busy(q);
        }
    }
    let least = if cfg!(feature = "bench") { 48 } else { 0 };
    assert!(frames[1] >= least && frames[0] >= least, "{frames:?}");
}

/// Without the switch every part is a submission of its own, as before.
#[test]
fn parts_stay_apart_unless_asked() {
    if test_card::apart_with(APART) {
        return;
    }
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    let there = value();
    let before = signalled()[GRAPHICS];
    let ((a, a_), (b, b_)) = (part(|_| ()), part(|_| ()));
    give(q, [a, waits(there, 0), b]);
    assert_eq!(sent(2), [[a_], [b_]]);
    assert_eq!(signalled()[GRAPHICS], before + 2);
}

/// Nothing goes past a signal of the title's, a wait that is not met, or a write the other queue goes on from; and a
/// part ahead of them is not held back for what is behind.
#[test]
fn a_signal_an_unmet_wait_and_a_marked_write_stay_where_they_are() {
    if test_card::apart_with(JOINED) {
        return;
    }
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    let fence = entry_tests::new_fence();
    let (later, own) = (value(), value());

    // The signal is behind the first part alone.
    let ((a, a_), (b, b_)) = (part(|_| ()), part(|_| ()));
    lock(&queue(q as This).held).push(a);
    waiting_add(q);
    signal(q as This, fence as This, 1);
    give(q, [b]);
    assert_eq!(sent(2), [[a_], [b_]]);
    assert_eq!(
        crate::host::behind_signal(fence as This, 1),
        Some([signalled()[GRAPHICS] - 1, 0]),
        "the title's fence would wait for the second part too"
    );

    // The part ahead goes at once, the one behind once its value is there.
    let ((a, a_), (b, b_)) = (part(|_| ()), part(|_| ()));
    give(q, [a, waits(later, 1), b]);
    assert_eq!(sent(4), [[a_]]);
    later.store(1, Ordering::SeqCst);
    release_held(None, Releaser::Queue);
    assert_eq!(sent(4), [[a_], [b_]]);

    // A write that is not the value waited for does not meet the wait, whatever memory holds now.
    later.store(5, Ordering::SeqCst);
    let ((a, a_), (b, _)) = (part(|l| writes(l, later, 4)), part(|_| ()));
    let (c, c_) = part(|_| ());
    give(q, [c, waits(later, 5), a, waits(later, 5), b]);
    let last = sent(6);
    assert!(last[0].starts_with(&[c_]) && last[0].ends_with(&[a_]), "{last:x?}");

    // A list that ends at a write the compute queue waits for.
    let ((a, a_), (b, b_)) = (
        part(|l| {
            writes(l, own, 1);
            l.end_at_write();
        }),
        part(|_| ()),
    );
    let n = calls(GRAPHICS).len();
    give(q, [a, waits(own, 1), b]);
    assert_eq!(sent(n), [[a_], [b_]]);
}

/// The compute queue's work the second part waits for would hold up the first as well.
#[test]
fn a_part_behind_the_other_queue_does_not_take_the_one_ahead_with_it() {
    if test_card::apart_with(JOINED) {
        return;
    }
    let (q, other) = (new_queue(GRAPHICS), new_queue(COMPUTE));
    keep_busy(q);
    let made = value();
    let (c, _) = part(|l| writes(l, made, 9));
    give(other, [c]);
    let [(computed, _)] = calls(COMPUTE)[..] else { panic!() };
    let ((a, a_), (b, b_)) = (part(|_| ()), part(|_| ()));
    give(q, [a, waits(made, 9), b]);
    assert_eq!(sent(2), [[a_], [b_]]);
    let [.., (first, _), (second, _)] = calls(GRAPHICS)[..] else { panic!() };
    assert!(!behind(first, computed) && behind(second, computed));

    // Control: once the card is past it the wait costs nobody anything. Both parts are behind it all the same, which
    // tells the host what of that flight it may meet (`Host::title_ordered`).
    let made = value();
    give(other, [part(|l| writes(l, made, 9)).0]);
    let computed = signalled()[COMPUTE];
    reach(COMPUTE, computed);
    assert!(stand_in::ordered(GRAPHICS) < computed);
    let ((a, a_), (b, b_)) = (part(|_| ()), part(|_| ()));
    give(q, [a, waits(made, 9), b]);
    let last = sent(4);
    assert!(last.len() == 1 && last[0].starts_with(&[a_]) && last[0].ends_with(&[b_]), "{last:x?}");
    assert_eq!(stand_in::ordered(GRAPHICS), computed);
}

/// The log says how often the compute queue is put behind a joined submission, for what one part of it wrote.
#[test]
fn compute_waits_for_joined_submissions_are_counted() {
    if test_card::apart_with(JOINED) {
        return;
    }
    let (q, other) = (new_queue(GRAPHICS), new_queue(COMPUTE));
    keep_busy(q);
    const AT: usize = 0x5_0000_0000;
    let x = std::sync::Arc::new(crate::shadow::Shadow::pieces(crate::heaps::stand_in::buffer(), AT as u64, 0x1_0000));
    let writes = || part(|l| l.defer_gpu_write(&x, AT, 0x1000));
    let compute = || {
        let ask = crate::askwhy::Ask::sized(crate::askwhy::Who::Fill, 0x20);
        give(other, [part(|l| l.defer_refresh(&x, AT, 0x20, ask)).0]);
        crate::host::tally::compute_waits_told()
    };
    // Alone, and with a part behind it (that writes elsewhere: nothing says yet that compute waits for the first).
    give(q, [writes().0]);
    let ((a, a_), (b, b_)) = (writes(), part(|_| ()));
    give(q, [a, waits(value(), 0), b]);
    let last = sent(3);
    assert!(last[0].starts_with(&[a_]) && last[0].ends_with(&[b_]), "{last:x?}");
    assert_eq!(compute(), [1, 1]);
    assert_eq!(crate::host::stand_in::waited(COMPUTE), signalled()[GRAPHICS]);
    give(q, [writes().0]);
    assert_eq!(compute(), [2, 1]);

    // The groups of a call are joined too.
    let y = std::sync::Arc::new(crate::shadow::Shadow::pieces(crate::heaps::stand_in::buffer(), 2 * AT as u64, 0x1_0000));
    let take = |(held, _): (Held, usize)| match held {
        Held::Run(lists, order, _) => (lists, order),
        _ => unreachable!(),
    };
    let head = vec![take(part(|l| l.defer_gpu_write(&y, 2 * AT, 0x1000))), take(part(|_| ()))];
    let n = calls(GRAPHICS).len();
    Ahead { queue: q, to: GRAPHICS, head, tail: Vec::new(), remaining: None, lists: 2 }.run(Vec::new());
    assert_eq!(calls(GRAPHICS).len(), n + 1);
    let ask = crate::askwhy::Ask::sized(crate::askwhy::Who::Fill, 0x20);
    give(other, [part(|l| l.defer_refresh(&y, 2 * AT, 0x20, ask)).0]);
    assert_eq!(crate::host::tally::compute_waits_told(), [3, 2]);

    // Known now, so the next is not made longer.
    let ((a, a_), (b, b_)) = (writes(), part(|_| ()));
    let n = calls(GRAPHICS).len();
    give(q, [a, waits(value(), 0), b]);
    assert_eq!(sent(n), [[a_], [b_]]);
    assert_eq!(compute(), [4, 2]);
}

/// A card with nothing else to do is given the first part at once.
#[test]
fn a_card_that_waits_gets_each_part_as_it_comes() {
    if test_card::apart_with(JOINED) {
        return;
    }
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    reach(GRAPHICS, signalled()[GRAPHICS]);
    let there = value();
    let ((a, a_), (b, b_)) = (part(|_| ()), part(|_| ()));
    give(q, [a, waits(there, 0), b]);
    assert_eq!(sent(2), [[a_], [b_]]);
}

/// As the submitting thread has it from the title: lists up to the first wait in two groups, and a part behind that wait.
fn submission(q: usize) -> (Ahead, [usize; 3]) {
    let take = |(held, name)| match held {
        Held::Run(lists, order, _) => ((lists, order), name),
        _ => unreachable!(),
    };
    let [(a, a_), (b, b_), (c, c_)] = std::array::from_fn(|_| take(part(|_| ())));
    let waits = vec![ValueWait::for_qword(value(), 0)];
    let tail = vec![(waits, c.0, c.1)];
    let ahead = Ahead { queue: q, to: GRAPHICS, head: vec![a, b], tail, remaining: None, lists: 3 };
    (ahead, [a_, b_, c_])
}

/// The groups of one call have nothing between them, as in the call; the part behind the wait has.
#[test]
fn a_whole_submission_goes_as_one_while_the_card_has_work() {
    if test_card::apart_with(JOINED) {
        return;
    }
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    let (ahead, [a, b, c]) = submission(q);
    ahead.run(Vec::new());
    let all = sent(2);
    let [lists] = &all[..] else { panic!("{all:x?}") };
    let [x, y, wait, z] = lists[..] else { panic!("{lists:x?}") };
    assert_eq!([x, y, z], [a, b, c]);
    assert_eq!(globals(wait), [FULL]);

    // A card at its last submission is given each piece on its own.
    reach(GRAPHICS, signalled()[GRAPHICS]);
    let (ahead, [a, b, c]) = submission(q);
    ahead.run(Vec::new());
    // (By the third it has two to run again, but the second has gone.)
    assert_eq!(sent(3), [[a], [b], [c]]);
}

/// What keeps parts apart keeps the groups of a call apart too: here a refresh of bytes the first group's shaders write.
/// The groups on either side of such a cut still go together.
#[test]
fn groups_stay_apart_where_parts_would() {
    if test_card::apart_with(JOINED) {
        return;
    }
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    const AT: usize = 0x5_0000_0000;
    let x = std::sync::Arc::new(crate::shadow::Shadow::pieces(crate::heaps::stand_in::buffer(), AT as u64, 0x1_0000));
    let refresh = |l: &HostList, from: usize| {
        l.defer_refresh(&x, AT + from, 0x20, crate::askwhy::Ask::sized(crate::askwhy::Who::Fill, 0x20));
    };
    let take = |(held, name)| match held {
        Held::Run(lists, order, _) => ((lists, order), name),
        _ => unreachable!(),
    };
    let submit = |from: usize| {
        let (a, a_) = take(part(|l| l.defer_gpu_write(&x, AT + 0x2000, 0x1000)));
        let (b, b_) = take(part(|l| refresh(l, from)));
        let (c, c_) = take(part(|_| ()));
        let head = vec![a, b, c];
        Ahead { queue: q, to: GRAPHICS, head, tail: Vec::new(), remaining: None, lists: 3 }.run(Vec::new());
        [a_, b_, c_]
    };
    let [a, b, c] = submit(0x2ff0);
    assert_eq!(sent(2), [vec![a], vec![b, c]]);
    // Control: bytes beside them.
    let [a, b, c] = submit(0x3000);
    assert_eq!(sent(4), [[a, b, c]]);
    // A group that stays apart is the one the next is asked against.
    let (a, a_) = take(part(|l| l.defer_gpu_write(&x, AT + 0x2000, 0x1000)));
    let (b, b_) = take(part(|l| {
        refresh(l, 0x2000);
        l.defer_gpu_write(&x, AT + 0x5000, 0x1000);
    }));
    let (c, c_) = take(part(|l| refresh(l, 0x5000)));
    let head = vec![a, b, c];
    Ahead { queue: q, to: GRAPHICS, head, tail: Vec::new(), remaining: None, lists: 3 }.run(Vec::new());
    assert_eq!(sent(5), [[a_], [b_], [c_]]);
}

#[test]
fn a_whole_submission_stays_in_pieces_unless_asked() {
    if test_card::apart_with(APART) {
        return;
    }
    let q = new_queue(GRAPHICS);
    keep_busy(q);
    let (ahead, [a, b, c]) = submission(q);
    ahead.run(Vec::new());
    assert_eq!(sent(2), [[a], [b], [c]]);
}

/// Every line of up to seven parts, drawn by lot, runs in the title's order with the joined parts kept apart, and each
/// part behind what its wait names.
#[test]
fn any_line_runs_in_the_titles_order() {
    if test_card::apart_with(JOINED) {
        return;
    }
    let (q, other) = (new_queue(GRAPHICS), new_queue(COMPUTE));
    let fence = entry_tests::new_fence();
    keep_busy(q);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut lot = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let (mut joined, mut signals) = (0, 0);
    for round in 0..300 {
        let from = calls(GRAPHICS).len();
        let mut title = Vec::new();
        // Which part each made its value: on this queue, or in a call of the other.
        let mut wanted: Vec<(usize, Result<usize, usize>)> = Vec::new();
        let mut made: Vec<(&'static AtomicU64, Result<usize, usize>)> = Vec::new();
        for _ in 0..2 + lot(6) {
            if lot(4) == 0 {
                let at = value();
                give(other, [part(|l| writes(l, at, 1)).0]);
                made.push((at, Err(calls(COMPUTE).last().unwrap().0)));
            }
            let mut line = Vec::new();
            let own = value();
            let ends = lot(6) == 0;
            let (run, name) = part(|l| {
                writes(l, own, 1);
                if ends {
                    l.end_at_write();
                }
            });
            if !made.is_empty() && lot(4) != 0 {
                let (at, by) = made[lot(made.len() as u64) as usize];
                line.push(waits(at, 1));
                wanted.push((name, by));
            }
            line.push(run);
            made.push((own, Ok(name)));
            title.push(name);
            // (Not let go yet, so that a whole line is there when it goes.)
            lock(&queue(q as This).held).extend(line);
            if lot(5) == 0 {
                signals += 1;
                waiting_add(q);
                signal(q as This, fence as This, signals);
            }
        }
        waiting_add(q);
        release_held(None, Releaser::Queue);
        let ran = calls(GRAPHICS).split_off(from);
        let order: Vec<usize> = ran.iter().flat_map(|c| c.1.iter().copied()).filter(|l| title.contains(l)).collect();
        assert_eq!(order, title, "round {round}");
        assert!(title.windows(2).all(|w| kept_apart(w[0], w[1])), "round {round}: {ran:x?}");
        for (name, by) in wanted {
            match by {
                Ok(ahead) => assert!(kept_apart(ahead, name), "round {round}"),
                Err(call) => {
                    let at = ran.iter().find(|c| c.1.contains(&name)).unwrap().0;
                    assert!(behind(at, call), "round {round}: a part ran ahead of the compute work it waits for");
                }
            }
        }
        joined += title.len() - ran.len();
        // The card falls behind for some rounds, then all of it lands.
        if round % 4 == 3 {
            stand_in::land();
            assert_eq!(crate::fence::value(fence as This), signals);
            keep_busy(q);
        } else {
            reach(COMPUTE, signalled()[COMPUTE].saturating_sub(lot(3)));
        }
    }
    assert!(joined > 200, "{joined} parts joined: the test shows nothing");
}

/// With the count on (`BUNT_LIGHTING_MONITOR`): a queue that goes past a gate it has closed again is told of, one that
/// finds its own last value is not. (Both go on, as always.)
#[test]
fn a_gate_that_a_queue_goes_past_after_closing_it_is_counted() {
    use super::super::closed::closed;
    if test_card::apart_with(&[APART[0], APART[1], ("BUNT_LIGHTING_MONITOR", "1")]) {
        return;
    }
    let (q, other) = (new_queue(GRAPHICS), new_queue(COMPUTE));
    let gate = value();
    give(q, [part(|l| writes(l, gate, 7)).0, waits(gate, 7), part(|_| ()).0]);
    assert_eq!(closed(), 0, "the value it wrote last");
    give(q, [part(|l| writes(l, gate, 0)).0]);
    give(other, [waits(gate, 7), part(|_| ()).0]);
    assert_eq!(closed(), 0, "another queue may be ahead of the second write");
    give(q, [waits(gate, 7), part(|_| ()).0]);
    assert_eq!(closed(), 1);
    assert!(lock(&queue(q as This).held).is_empty());
}
