//! Where the title's lists end at the values they write, from its calls to what the host's queues are told.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use super::*;
use crate::askwhy::{Ask, Who};
use crate::host::{stand_in, test_card};
use crate::queue::{cuts, give_for_test};
use crate::queues::{COMPUTE, GRAPHICS};
use crate::shadow::Shadow;

/// (Each of the title's calls goes to the card at once.)
const PLAIN: [(&str, &str); 4] =
    [("JAXE_CARD_TIMES", "0"), ("JAXE_SUBMIT_AHEAD", "0"), ("JAXE_MERGE_SUBMISSIONS", "0"), ("JAXE_JOIN_PARTS", "0")];

fn with(switch: &'static str) -> Vec<(&'static str, &'static str)> {
    PLAIN.into_iter().chain([("JAXE_CUT_USED_WRITES", switch)]).collect()
}

/// A title's buffer that both queues may touch.
const AT: usize = 0x5_0000_0000;

/// What else the compute list goes behind the graphics list for.
#[derive(Clone, Copy, PartialEq)]
enum Besides {
    Nothing,
    /// It reads what the last piece writes.
    Shares,
    /// It waits for all earlier work, as the title's setup lists do.
    Syncs,
}
use Besides::*;

struct Title {
    /// A value compute waits for in every frame, and one it waited for once.
    each: &'static AtomicU64,
    once: &'static AtomicU64,
    buffer: Arc<Shadow>,
    frame: u64,
}

/// What a frame came to: the graphics queue's calls, and by how many signals of it compute began ahead of the last.
type Frame = (usize, u64);

/// A dispatch, as the list remembers it: it keeps the pipeline.
fn worked(list: &crate::host::HostList) {
    list.note_gpu_work();
    list.keep(&crate::heaps::stand_in::buffer());
}

impl Title {
    fn new() -> Self {
        let value = || &*Box::leak(Box::new(AtomicU64::new(0)));
        let buffer = Arc::new(Shadow::pieces(crate::heaps::stand_in::buffer(), AT as u64, 0x1_0000));
        let (each, once) = (value(), value());
        waited_at(&ValueWait::for_qword(each, 0), COMPUTE);
        waited_at(&ValueWait::for_qword(once, 0), COMPUTE);
        Self { each, once, buffer, frame: 0 }
    }

    /// A graphics list of three pieces of work with a value written behind the first and the second, and a compute list
    /// that waits for the first value.
    fn frame(&mut self, besides: Besides) -> Frame {
        self.frame += 1;
        crate::frame::pass_for_test(1);
        let before = stand_in::calls(GRAPHICS).len();
        let list = a_list_of_stand_ins_for(0);
        let work = || worked(host_list(list).unwrap());
        work();
        write64(list, self.each.as_ptr() as u64, self.frame, 0, 0);
        work();
        write64(list, self.once.as_ptr() as u64, self.frame, 0, 0);
        work();
        host_list(list).unwrap().defer_gpu_write(&self.buffer, AT, 0x1000);
        close(list);
        give_for_test(GRAPHICS, list);

        let waiter = a_list_of_stand_ins_for(2);
        cut(waiter, ValueWait::for_qword(self.each, self.frame));
        let host = host_list(waiter).unwrap();
        worked(host);
        match besides {
            Nothing => {}
            Shares => host.defer_refresh(&self.buffer, AT, 0x20, Ask::sized(Who::Fill, 0x20)),
            Syncs => sync_wait(waiter, 0, 0, 0, 0),
        }
        close(waiter);
        give_for_test(COMPUTE, waiter);
        let (last, waited) = (stand_in::signalled()[GRAPHICS], stand_in::waited(COMPUTE));
        assert!(waited > 0 && waited + 3 > last && waited <= last, "compute waits for this frame's graphics: {waited} of {last}");
        stand_in::land();
        assert_eq!(self.each.load(Ordering::SeqCst), self.frame);
        assert_eq!(self.once.load(Ordering::SeqCst), self.frame);
        (stand_in::calls(GRAPHICS).len() - before, last - waited)
    }

    fn frames(&mut self, n: usize, besides: Besides) -> Vec<Frame> {
        (0..n).map(|_| self.frame(besides)).collect()
    }
}

const ALL: Frame = (3, 2);

/// A list goes to the card in pieces, and the last of them reads a buffer of the title's frame heaps. The buffer comes
/// back in the next turn, as the card has done the pieces before. The turn waits until it has done that one too.
#[test]
fn a_frame_heap_that_comes_back_waits_for_the_last_piece_of_a_list() {
    if test_card::apart_with(&with("1")) {
        return;
    }
    const BUFFERS: [(usize, usize); 1] = [(1, AT)];
    let title = Title::new();
    // (Without a host no turn counts.)
    stand_in::install_once();
    crate::heapfeed::turned(&BUFFERS);
    let list = a_list_of_stand_ins_for(0);
    for value in [title.each, title.once] {
        worked(host_list(list).unwrap());
        write64(list, value.as_ptr() as u64, 1, 0, 0);
    }
    let last = host_list(list).unwrap();
    last.hold_copy(&title.buffer);
    worked(last);
    let before = stand_in::calls(GRAPHICS).len();
    close(list);
    give_for_test(GRAPHICS, list);
    assert!(stand_in::calls(GRAPHICS).len() > before + 1, "the list went out whole");

    let sent = stand_in::signalled()[GRAPHICS];
    let reached = || crate::host::host().unwrap().reached()[GRAPHICS];
    stand_in::reach(GRAPHICS, sent - 1);
    assert_eq!(reached(), sent - 1);
    // (Who waits for a fence of the stand-ins has it reach what he waits for.)
    crate::heapfeed::turned(&BUFFERS);
    assert_eq!(reached(), sent, "the buffer is filled while the last piece still has to read it");
}

#[test]
fn a_list_ends_only_at_the_write_the_other_queue_gains_by() {
    if test_card::apart_with(&with("1")) {
        return;
    }
    let mut title = Title::new();
    let frames = title.frames(60, Nothing);
    // Nothing is known at first. Then the write nobody waits for any more goes on.
    assert_eq!(frames[..4], [ALL; 4]);
    assert_eq!(frames[20..], [(2, 1); 40]);
}

#[test]
fn a_list_goes_on_at_a_write_whose_waiter_waits_for_all_of_it_anyway() {
    if test_card::apart_with(&with("1")) {
        return;
    }
    let mut title = Title::new();
    for besides in [Shares, Syncs] {
        let frames = title.frames(100, besides);
        assert!(frames[..4].iter().all(|f| f.1 == 0), "compute waits for the whole submission: {frames:?}");
        assert_eq!(frames[20..], [(1, 0); 80], "and no end comes back for nothing");
        // That is over: compute waits for too much once, then the end at its value is back, and stays.
        let frames = title.frames(60, Nothing);
        assert_eq!(frames[0], (1, 0));
        assert_eq!(frames[1..], [(2, 1); 59]);
    }
}

#[test]
fn lists_end_at_every_write_the_other_queue_ever_waited_for_unless_asked() {
    if test_card::apart_with(&with("0")) {
        return;
    }
    let mut title = Title::new();
    assert_eq!(title.frames(40, Nothing), [ALL; 40]);
    assert_eq!(title.frames(40, Shares), [(3, 0); 40]);
    assert_eq!(cuts::taken(), [0; 4], "nothing is kept of it");
}

/// Lists of both queues that write some of eight values behind a piece of work each, where a list of the other queue
/// waits for one of them, now and then one that touches what the writer does. Whatever ends are left out, the card
/// begins nothing behind a wait before it has done what the title recorded ahead of the write.
#[test]
fn whatever_a_list_ends_at_a_waiter_stays_behind_the_write_it_waits_for() {
    if test_card::apart_with(&with("1")) {
        return;
    }
    let title = Title::new();
    let values: Vec<&'static AtomicU64> = (0..8).map(|_| &*Box::leak(Box::new(AtomicU64::new(0)))).collect();
    for v in &values {
        waited_at(&ValueWait::for_qword(v, 0), COMPUTE);
        waited_at(&ValueWait::for_qword(v, 0), GRAPHICS);
    }
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let name = |list: This| windows::core::Interface::as_raw(&host_list(list).unwrap().list) as usize;
    // The place in the log of the call with a list.
    let place = |on: usize, list: usize| {
        let calls = stand_in::calls(on);
        calls.iter().find(|(_, lists)| lists.contains(&list)).unwrap_or_else(|| panic!("{list:x} went nowhere")).0
    };
    let mut asked = 0;
    for frame in 1..=400 {
        crate::frame::pass_for_test(1);
        // Of each value written in this frame: who wrote it, and the host list with the work ahead of the write.
        let mut written: Vec<(u64, usize, usize)> = Vec::new();
        for _ in 0..2 + below(3) {
            let on = [GRAPHICS, COMPUTE][below(2) as usize];
            let list = a_list_of_stand_ins_for(if on == COMPUTE { 2 } else { 0 });
            let wait = written.iter().copied().filter(|w| w.1 != on).nth(below(3) as usize);
            if let Some((v, ..)) = wait {
                cut(list, ValueWait::for_qword(values[v as usize], frame));
            }
            let first = name(list);
            for _ in 0..1 + below(3) {
                worked(host_list(list).unwrap());
                if below(3) == 0 {
                    host_list(list).unwrap().defer_gpu_write(&title.buffer, AT, 0x1000);
                }
                let (v, ahead) = (below(8), name(list));
                // (Each value once a frame.)
                if below(4) != 0 && written.iter().all(|w| w.0 != v) {
                    write64(list, values[v as usize].as_ptr() as u64, frame, 0, 0);
                    written.push((v, on, ahead));
                }
            }
            worked(host_list(list).unwrap());
            close(list);
            give_for_test(on, list);
            if let Some((_, by, ahead)) = wait {
                asked += 1;
                assert!(stand_in::behind(place(on, first), place(by, ahead)), "frame {frame}: ahead of what it waits for");
            }
        }
        stand_in::land();
        for &(v, ..) in &written {
            assert_eq!(values[v as usize].load(Ordering::SeqCst), frame);
        }
    }
    let [ended, went_on, waits, gained] = cuts::taken();
    assert!(asked > 150 && ended > 100 && went_on > 100 && waits > gained && gained > 20,
        "{asked} waits; {ended} ends, {went_on} left out, {gained} of {waits} of use");
}
