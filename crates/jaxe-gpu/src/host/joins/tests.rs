//! Each reason for a part to stay apart, asked of lists with the steps that make it, beside one that is none.
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use super::*;
use crate::askwhy::{Ask, Who};
use crate::list::ValueWait;
use crate::shadow::Shadow;

const AT: usize = 0x5_0000_0000;

fn copy() -> Arc<Shadow> {
    Arc::new(Shadow::pieces(crate::heaps::stand_in::buffer(), AT as u64, 0x1_0000))
}

fn list(host: &Host, record: impl FnOnce(&HostList)) -> HostList {
    let list = host.new_list().unwrap();
    record(&list);
    list.close();
    list
}

fn refresh(list: &HostList, of: &Arc<Shadow>, from: usize, len: usize) {
    list.defer_refresh(of, AT + from, len, Ask::sized(Who::Fill, len as u64));
}

/// What stands between two parts, the first having two lists.
fn asked(host: &Host, first: [&HostList; 2], waits: &[ValueWait], later: &HostList) -> Option<Apart> {
    let part = |runs: Vec<_>| Part { runs, after: [0; 2] };
    may_join(host, &mut Ahead::default(), &part(first.to_vec()), waits, &part(vec![later])).err()
}

/// A host whose card has work, in a process of the test's own.
fn busy_host() -> Option<&'static Host> {
    if test_card::apart_with(&[("JAXE_CARD_TIMES", "0"), ("JAXE_JOIN_PARTS", "1")]) {
        return None;
    }
    let host = stand_in::install();
    host.signalled[GRAPHICS].store(2, Ordering::Release);
    Some(host)
}

#[test]
fn steps_that_need_the_part_ahead_sent_keep_a_part_apart() {
    let Some(host) = busy_host() else { return };
    let (x, y) = (copy(), copy());
    // It reads the first page of the title's and writes the third.
    let nothing = list(host, |_| ());
    let ahead = list(host, |l| {
        refresh(l, &x, 0, 0x1000);
        l.defer_gpu_write(&x, AT + 0x2000, 0x1000);
    });
    let ask = |record: &dyn Fn(&HostList)| asked(host, [&nothing, &ahead], &[], &list(host, record));
    let at = |offset: usize| (AT + offset) as *mut u8;
    let from = StepFrom::CopyRegion;
    let mut elsewhere = [0u8; 16];
    let other = elsewhere.as_mut_ptr();

    // What the title wrote beside the shaders' bytes would not reach the card, by either copy of them.
    assert_eq!(ask(&|l| refresh(l, &x, 0x2ff0, 0x20)), Some(Apart::Refresh));
    assert_eq!(ask(&|l| refresh(l, &y, 0x2ff0, 0x20)), Some(Apart::Refresh));
    // The bytes its shaders write are not there yet for the CPU.
    assert_eq!(ask(&|l| l.defer_host_read(at(0x2ff0), 16, || ())), Some(Apart::Steps));
    assert_eq!(ask(&|l| l.defer_copy(other, at(0x2ff0), 16, from)), Some(Apart::Steps));
    // What it reads would be changed under it.
    assert_eq!(ask(&|l| l.defer_copy(at(0xff0), other, 16, from)), Some(Apart::Steps));
    assert_eq!(ask(&|l| l.defer(|| ())), Some(Apart::Steps));

    // Controls: the same beside those bytes, and what the shaders of both do in the same place.
    assert_eq!(ask(&|l| refresh(l, &x, 0x1000, 0x1000)), None);
    assert_eq!(ask(&|l| refresh(l, &x, 0x3000, 0x1000)), None);
    assert_eq!(ask(&|l| l.defer_host_read(at(0x3000), 16, || ())), None);
    assert_eq!(ask(&|l| l.defer_copy(at(0x1000), other, 16, from)), None);
    assert_eq!(ask(&|l| l.defer_gpu_write(&x, AT + 0x2000, 0x1000)), None);
}

#[test]
fn what_the_lists_and_the_card_say_keeps_a_part_apart() {
    let Some(host) = busy_host() else { return };
    let plain = || list(host, |_| ());
    let (a, b, later) = (plain(), plain(), plain());
    let ask = |later: &HostList| asked(host, [&a, &b], &[], later);
    assert_eq!(ask(&later), None);

    // A setup list waits for the other queue's work too.
    let setup = plain();
    setup.mark(Repeat { syncs: true, ..Repeat::default() });
    assert_eq!(ask(&setup), Some(Apart::Setup));

    // Either list of the part ahead may be the one the other queue goes on from.
    let marked = list(host, HostList::end_at_write);
    assert_eq!(asked(host, [&marked, &b], &[], &later), Some(Apart::Marked));
    assert_eq!(asked(host, [&a, &marked], &[], &later), Some(Apart::Marked));
    assert_eq!(ask(&marked), None);

    // What it writes into a readback object is copied behind it, and may be read by address behind that.
    let copied = list(host, |l| l.note_readback(&copy(), AT, 16));
    assert_eq!(asked(host, [&copied, &b], &[], &later), Some(Apart::Backs));
    assert_eq!(asked(host, [&a, &copied], &[], &later), Some(Apart::Backs));
    assert_eq!(ask(&copied), None);

    let part = |n: usize| Part { runs: vec![&a; n], after: [0; 2] };
    let ask = |first: &Part| may_join(host, &mut Ahead::default(), first, &[], &part(1));
    assert_eq!(ask(&part(MOST_LISTS)), Err(Apart::Full));
    assert!(ask(&part(MOST_LISTS - 1)).is_ok());
    let ask = |later: &HostList| asked(host, [&a, &b], &[], later);

    // One submission left, which may end at any time.
    stand_in::reach(GRAPHICS, 1);
    assert_eq!(ask(&later), Some(Apart::Idle));
}

/// Its preparation waits until a flight has landed: as one, the part ahead would not be on the card meanwhile.
#[test]
fn a_part_that_waits_for_a_flight_does_not_hold_back_the_one_ahead() {
    let Some(host) = busy_host() else { return };
    let nothing = list(host, |_| ());
    let x = copy();
    let at = |offset: usize| (AT + offset) as *const u8;
    line().line.push(stand_in::flight(GRAPHICS, 2, &[]));
    line().written = vec![(AT, AT + 0x1000)];
    line().by_copy = vec![(1, AT, AT + 0x1000)];
    let ask = |record: &dyn Fn(&HostList)| asked(host, [&nothing, &nothing], &[], &list(host, record));
    assert_eq!(ask(&|l| l.defer_host_read(at(0xff0), 16, || ())), Some(Apart::Flights));
    assert_eq!(ask(&|l| refresh(l, &x, 0xff0, 0x20)), Some(Apart::Flights));
    // Controls: beside those bytes, and with that flight landed.
    assert_eq!(ask(&|l| l.defer_host_read(at(0x1000), 16, || ())), None);
    assert_eq!(ask(&|l| refresh(l, &x, 0x1000, 0x20)), None);
    line().written.clear();
    line().by_copy.clear();
    assert_eq!(ask(&|l| l.defer_host_read(at(0xff0), 16, || ())), None);
}

#[test]
fn the_last_overlapping_write_decides_a_wait_across_lists() {
    use crate::queue::Written;
    let Some(host) = busy_host() else { return };
    static VALUE: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
    let wait = ValueWait::for_qword(&VALUE[0], 7);
    let at = VALUE[0].as_ptr().cast::<u8>();
    let write = |offset, what, bytes| {
        list(host, |l| l.defer_write(at.wrapping_add(offset), what, bytes))
    };
    let good = write(0, Written::Value(7), 8);
    let bad = write(0, Written::Value(6), 8);
    let next = write(8, Written::Value(6), 8);
    let partial = write(4, Written::Value(0), 4);
    let unknown = write(0, Written::GpuTimestamp, 8);
    for last in [&bad, &partial, &unknown] {
        assert_eq!(met_behind(&[&good, last], &wait), None);
        assert_eq!(met_behind(&[last, &good], &wait), Some([0; 2]));
    }
    assert_eq!(met_behind(&[&good, &next], &wait), Some([0; 2]));
    assert_eq!(met_behind(&[&bad, &next], &wait), None);

    // The order inside one list matters too. Ask the actual join decision.
    let plain = list(host, |_| ());
    let pair = |first, second| {
        list(host, |l| {
            l.defer_write(at, Written::Value(first), 8);
            l.defer_write(at, Written::Value(second), 8);
        })
    };
    let waits = std::slice::from_ref(&wait);
    assert_eq!(asked(host, [&plain, &pair(7, 6)], waits, &plain), Some(Apart::Unmet));
    assert_eq!(asked(host, [&plain, &pair(6, 7)], waits, &plain), None);
}

#[test]
fn a_value_shaders_may_write_is_not_known() {
    let Some(host) = busy_host() else { return };
    static VALUE: AtomicU64 = AtomicU64::new(1);
    let place = VALUE.as_ptr() as usize;
    let nothing = list(host, |_| ());
    let of = |at: usize| Arc::new(Shadow::pieces(crate::heaps::stand_in::buffer(), at as u64, 64));
    let writes = |at: usize| list(host, |l| l.defer_gpu_write(&of(at), at, 8));
    let wait = [ValueWait::for_qword(&VALUE, 1)];
    // Memory has the value now. The part ahead may write another.
    assert_eq!(asked(host, [&nothing, &writes(place)], &wait, &nothing), Some(Apart::Steps));
    assert_eq!(asked(host, [&nothing, &writes(place + 8)], &wait, &nothing), None);
    // Nor what a flight in the air may write there.
    let unmet = [ValueWait::for_qword(&VALUE, 2)];
    line().line.push(stand_in::flight(GRAPHICS, 2, &[]));
    line().written = vec![(place, place + 8)];
    assert_eq!(asked(host, [&nothing, &nothing], &unmet, &nothing), Some(Apart::Unmet));
}

#[test]
fn work_shared_with_a_compute_flight_keeps_a_part_apart() {
    let Some(host) = busy_host() else { return };
    let x = copy();
    let nothing = list(host, |_| ());
    let reads = |from| list(host, |l| refresh(l, &x, from, 0x1000));
    let mut computed = stand_in::flight(COMPUTE, 3, &[]);
    let Late::Run(flight) = &mut computed else { unreachable!() };
    let key = Arc::as_ptr(&x) as usize;
    flight.touch = Some(Box::new(Touch {
        writes: [(key, vec![(AT, AT + 0x1000)])].into_iter().collect(),
        ..Touch::default()
    }));
    line().line.push(computed);
    host.signalled[COMPUTE].store(3, Ordering::Release);
    let ask = |from| asked(host, [&nothing, &nothing], &[], &reads(from));
    assert_eq!(ask(0), Some(Apart::Shared));
    assert_eq!(ask(0x1000), None);
    // The graphics queue is behind it already.
    host.waited.lock().unwrap()[GRAPHICS] = 3;
    assert_eq!(ask(0), None);
}

/// The compute queue goes behind a whole flight for what one part of it wrote.
#[test]
fn a_part_compute_waits_for_is_not_made_longer() {
    let Some(host) = busy_host() else { return };
    let (x, y) = (copy(), copy());
    let key = |c: &Arc<Shadow>| Arc::as_ptr(c) as usize;
    let nothing = list(host, |_| ());
    let writes = |of: &Arc<Shadow>, from| list(host, |l| l.defer_gpu_write(of, AT + from, 0x1000));
    let reads = |of: &Arc<Shadow>, from| list(host, |l| refresh(l, of, from, 0x1000));
    let ask = |first: &HostList, later: &HostList| asked(host, [&nothing, first], &[], later);
    // A graphics flight writes a page of X and reads one of Y. Nobody has waited for it yet.
    let touch = |list: &HostList| Touch::of(&[list], None, &PreludeNotes::default(), 0);
    let mut sent = stand_in::flight(GRAPHICS, 9, &[]);
    let Late::Run(flight) = &mut sent else { unreachable!() };
    flight.touch = Some(Box::new(Touch {
        writes: [(key(&x), vec![(AT, AT + 0x1000)])].into_iter().collect(),
        reads: [(key(&y), vec![(AT, AT + 0x1000)])].into_iter().collect(),
        ..Touch::default()
    }));
    line().line.push(sent);
    host.signalled[GRAPHICS].store(9, Ordering::Release);
    assert_eq!(ask(&writes(&x, 0), &nothing), None);

    // A compute submission that reads that page of X and writes that of Y waits for it. So will the next frame's.
    let computed = list(host, |l| {
        refresh(l, &x, 0, 0x1000);
        l.defer_gpu_write(&y, AT, 0x1000);
    });
    host.compute_lists(&touch(&computed), 0, 0, false);
    assert_eq!(host.waited.lock().unwrap()[COMPUTE], 9);
    assert_eq!(ask(&writes(&x, 0), &nothing), Some(Apart::Wanted));
    assert_eq!(ask(&reads(&y, 0), &nothing), Some(Apart::Wanted));

    // Controls: what compute only reads may be read, other bytes are free, and what the later part has as well compute
    // waits for in any case.
    assert_eq!(ask(&reads(&x, 0), &nothing), None);
    assert_eq!(ask(&writes(&x, 0x4000), &nothing), None);
    assert_eq!(ask(&writes(&x, 0), &writes(&x, 0)), None);
}

/// Of a texture compute only reads the write counts, of one it writes every use.
#[test]
fn compute_waits_for_textures_by_who_writes_them() {
    let Some(_) = busy_host() else { return };
    let uses = |of: &[(usize, bool)]| Touch {
        textures: of.iter().map(|&(key, write)| (key, TexUse { write, bracket: false })).collect(),
        ..Touch::default()
    };
    let nothing = Touch::default();
    let ask = |first: &[(usize, bool)], later: &Touch| wanted(&uses(first)).iter().any(|key| !wanted(later).contains(key));
    // Texture 1 was written by graphics and read by compute, 2 the other way round, 3 read by both.
    let sent = uses(&[(1, true), (2, false), (3, false)]);
    let computed = uses(&[(1, false), (2, true), (3, false)]);
    waited_for(&computed, &[(5, Some(&sent))], 0);
    assert!(!ask(&[(1, true)], &nothing), "it waited for nothing");
    waited_for(&computed, &[(5, Some(&sent))], 5);
    assert!(ask(&[(1, true)], &nothing) && ask(&[(2, false)], &nothing));
    assert!(!ask(&[(1, false)], &nothing) && !ask(&[(3, false)], &nothing) && !ask(&[(4, true)], &nothing));
    assert!(!ask(&[(1, true)], &uses(&[(1, true)])));
    // Reading it, the later part is not what compute waits for.
    assert!(ask(&[(1, true)], &uses(&[(1, false)])));
}

/// One submission of two lists, as every call that is not split: the shaders of the first write a page, the second
/// brings it up to date. With the refresh that every such write has ahead of it the title's bytes are in the copy;
/// without it they are not, and that is counted.
#[test]
fn the_titles_bytes_under_shader_writes_are_there_if_the_write_has_its_refresh() {
    let Some(host) = busy_host() else { return };
    const PAGE: usize = 0x1000;
    // (Not a value of that alignment in a box: it is made on the stack first, and with MSVC past its guard page.)
    let layout = std::alloc::Layout::from_size_align(0x1_0000, 0x1_0000).unwrap();
    // SAFETY: a layout with a size.
    let memory = || unsafe { std::alloc::alloc_zeroed(layout) };
    for refreshed in [true, false] {
        let (title, copy) = (memory(), memory());
        let shadow = Arc::new(Shadow::of_memory(copy, title as u64, 0x1_0000));
        let at = title as usize + 2 * PAGE;
        let ask = || Ask::sized(Who::Fill, PAGE as u64);
        let writes = list(host, |l| {
            if refreshed {
                shadow.refresh(l, at as u64, PAGE as u64, ask());
            }
            shadow.gpu_writes(l, at as u64, PAGE as u64);
        });
        // It asks for the page beside it too, which nobody writes.
        let reads = list(host, |l| shadow.refresh(l, at as u64, 2 * PAGE as u64, ask()));
        // SAFETY: the test's own memory, of 16 pages.
        unsafe { title.write_bytes(7, 0x1_0000) };
        let before = tally::lost_so_far();
        let lists = vec![crate::list::Detached::of(writes), crate::list::Detached::of(reads)];
        host.execute_late(lists, vec![0, 1], GRAPHICS, [0; 2]);
        // SAFETY: as above.
        let there = |page: usize| unsafe { *copy.add(page * PAGE + 100) };
        assert_eq!([there(2), there(3)], [if refreshed { 7 } else { 0 }, 7]);
        let [lost, bare] = tally::lost_so_far();
        let one = u64::from(!refreshed);
        assert_eq!([lost - before[0], bare - before[1]], [one, one]);
        stand_in::land();
    }
}

/// Flights that grow by lists drawn by lot: what is kept of the parts ahead gives the answers that going over all of
/// them gives, and the steps' answers are those of the rules a call is cut by.
#[test]
fn what_is_kept_of_a_flight_answers_as_all_of_it_would() {
    let Some(host) = busy_host() else { return };
    let copies: Vec<_> = (0..4).map(|_| copy()).collect();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut lot = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        ((seed >> 11) % n) as usize
    };
    let mut elsewhere = [0u8; 64];
    let other = elsewhere.as_mut_ptr();
    let mut answers = std::collections::BTreeMap::new();
    let mut longest = 0;
    for round in 0..400 {
        // Something in the air at times, and something compute waited for.
        let written = if round % 3 == 0 { vec![(AT + 0xc000, AT + 0xd000)] } else { Vec::new() };
        line().by_copy = written.iter().map(|&(a, b)| (1, a, b)).collect();
        line().written = written;
        let key = Arc::as_ptr(&copies[lot(4)]) as usize;
        let at = AT + 0x1000 * lot(16);
        let wait = Wait { ranges: vec![(at, at + 0x1000)], written: lot(2) == 0, frame: crate::frame::current() };
        *WANTED.lock().unwrap() = (round % 2 == 0).then(|| [(key, wait)].into_iter().collect());
        let lists: Vec<HostList> = (0..10)
            .map(|_| {
                list(host, |l| {
                    for _ in 0..lot(7) {
                        let (of, at) = (&copies[lot(4)], 0x800 * lot(32));
                        match lot(24) {
                            0..=13 => refresh(l, of, at, 0x400),
                            14..=20 => l.defer_gpu_write(of, AT + at, 0x400),
                            21 => l.defer_copy((AT + at) as *mut u8, other, 64, StepFrom::CopyRegion),
                            22 => l.defer_host_read((AT + at) as *const u8, 64, || ()),
                            _ if lot(6) == 0 => l.defer(|| ()),
                            _ => {}
                        }
                    }
                    match lot(24) {
                        0 => l.end_at_write(),
                        1 => l.note_readback(&copies[0], AT, 16),
                        _ => {}
                    }
                })
            })
            .collect();
        let mut known = Ahead::default();
        let mut from = 0;
        for n in 1..lists.len() {
            let part = |runs: std::ops::Range<usize>| Part { runs: lists[runs].iter().collect(), after: [0; 2] };
            let (first, later) = (part(from..n), part(n..n + 1));
            let kept = may_join(host, &mut known, &first, &[], &later);
            assert_eq!(kept, may_join(host, &mut Ahead::default(), &first, &[], &later), "round {round}, list {n}");
            let steps = sendprep::closed_anew(&first.runs, &later.runs, &[]);
            match kept {
                Err(Apart::Steps) => assert_eq!(steps, Err(sendprep::Open::Steps)),
                Err(Apart::Refresh) => assert_eq!(steps, Err(sendprep::Open::Refresh)),
                // Asked ahead of the steps.
                Err(Apart::Marked) => assert!(first.runs.iter().any(|l| l.ends_at_write())),
                Err(Apart::Backs) => assert!(crate::copyback::any_behind(&first.runs)),
                _ => assert_eq!(steps, Ok(()), "round {round}, list {n}: {kept:?}"),
            }
            // A part that goes along waits for no flight that the first did not wait for.
            if kept.is_ok() {
                let both = [&first.runs[..], &later.runs].concat();
                assert!(late_blocked_by(&both, false).is_none() || late_blocked_by(&first.runs, false).is_some());
                longest = longest.max(both.len());
            } else {
                (from, known) = (n, Ahead::default());
            }
            *answers.entry(format!("{:?}", kept.err())).or_insert(0) += 1;
        }
    }
    for kind in ["None", "Some(Marked)", "Some(Backs)", "Some(Steps)", "Some(Refresh)", "Some(Wanted)", "Some(Flights)"] {
        assert!(answers.get(kind).is_some_and(|&n| n >= 20), "too few of {kind}: {answers:?}");
    }
    assert!(longest >= 6, "{longest}");
}
