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
    may_join(host, &part(first.to_vec()), waits, &part(vec![later])).err()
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
    assert_eq!(may_join(host, &part(MOST_LISTS), &[], &part(1)), Err(Apart::Full));
    assert!(may_join(host, &part(MOST_LISTS - 1), &[], &part(1)).is_ok());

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
    let ask = |first: &[(usize, bool)], later: &Touch| wanted(|| uses(first), later);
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
