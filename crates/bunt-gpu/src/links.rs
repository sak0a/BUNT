//! Holds up one link of the title's frame for a while, for measuring: what of that shows in the frame tells whether
//! the frame waits for the link (`BUNT_RECORD_DELAY`, and the app's `recording`, which says in which frames).
//!
//! A frame of the title's goes through its update thread, its render thread, whoever sends the lists, and its submit
//! thread's present, each beside the others' frames. The one that takes longest decides, and no figure of one thread
//! says which that is. Without the switch each place reads one word a frame.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum Link {
    /// The title's update thread, ahead of the game's tick.
    Update,
    /// Who hands the lists to the card (`bunt-submit-ahead`, or the title's thread without it), ahead of a frame's first.
    Submit,
    /// The title's submit thread in its present, once the lists are sent.
    Present,
}

pub const LINKS: [Link; 3] = [Link::Update, Link::Submit, Link::Present];

static US: [AtomicU32; LINKS.len()] = [const { AtomicU32::new(0) }; LINKS.len()];
static HELD: [AtomicU64; LINKS.len()] = [const { AtomicU64::new(0) }; LINKS.len()];
/// The present has been since the last lists were sent.
static FIRST: AtomicBool = AtomicBool::new(true);

/// From now on `link` is held up for so many microseconds in each frame. 0: no more.
pub fn hold(link: Link, us: u32) {
    US[link as usize].store(us, Relaxed);
}

/// How often it was so far.
pub fn held(link: Link) -> u64 {
    HELD[link as usize].load(Relaxed)
}

/// The calling thread is at `link`.
pub fn at(link: Link) {
    at_by(link, Instant::now);
}

fn at_by(link: Link, mut now: impl FnMut() -> Instant) {
    let us = US[link as usize].load(Relaxed);
    if us == 0 || (link == Link::Submit && !FIRST.swap(false, Relaxed)) {
        return;
    }
    HELD[link as usize].fetch_add(1, Relaxed);
    let until = now() + Duration::from_micros(us.into());
    while now() < until {
        std::hint::spin_loop();
    }
}

/// The title presents, until this is dropped: what is sent behind it is of its next frame.
pub(crate) fn presents() -> impl Drop {
    struct Presents;
    impl Drop for Presents {
        fn drop(&mut self) {
            FIRST.store(true, Relaxed);
        }
    }
    at(Link::Present);
    Presents
}

/// By a clock of the test's, which goes on by a millisecond each time it is read: on a busy machine any call can take
/// longer than the delay by the wall's.
#[test]
fn a_link_is_held_up_once_a_frame_and_only_while_asked() {
    let began = Instant::now();
    // How often it was held up, and the milliseconds that stood there.
    let took = |link| {
        let (before, mut read) = (held(link), 0);
        at_by(link, || {
            read += 1;
            began + Duration::from_millis(read - 1)
        });
        (held(link) - before, read.saturating_sub(1))
    };
    assert_eq!(LINKS.map(took), [(0, 0); 3], "nothing is asked for");
    LINKS.iter().for_each(|&link| hold(link, 3_000));
    assert_eq!(LINKS.map(took), [(1, 3); 3]);
    // The frame's other lists go as they come, and the first behind the present is held up again.
    assert_eq!([Link::Submit, Link::Submit].map(took), [(0, 0); 2]);
    let before = held(Link::Present);
    let presents = presents();
    assert_eq!((held(Link::Present) - before, took(Link::Submit)), (1, (0, 0)), "what the present itself sends");
    drop(presents);
    assert_eq!([Link::Submit, Link::Submit].map(took), [(1, 3), (0, 0)]);
    hold(Link::Submit, 0);
    drop(super::links::presents());
    assert_eq!((took(Link::Submit), took(Link::Update)), ((0, 0), (1, 3)), "one alone is let go");
    // And in play by the real one.
    let real = Instant::now();
    at(Link::Update);
    assert!(real.elapsed() >= Duration::from_millis(3));
    LINKS.iter().for_each(|&link| hold(link, 0));
}

/// The title's calls need its frame, so the places are looked up in the text: each ahead of the work it holds up.
#[test]
fn each_link_is_held_up_ahead_of_its_work() {
    let order = |text: &str, from: &str, held: &str, work: &str| {
        let body = text.split(from).nth(1).unwrap_or_else(|| panic!("{from} is gone"));
        let at = |what: &str| body.find(what).unwrap_or_else(|| panic!("{what} is not in {from}"));
        assert!(at(held) < at(work), "{held} comes after {work}");
    };
    let (queue, host) = (include_str!("queue.rs"), include_str!("host.rs"));
    let present = "extern \"system\" fn present(";
    order(queue, present, "submitahead::drain(", "links::presents()");
    order(queue, present, "links::presents()", "host.present(");
    order(host, "pub(crate) fn execute_prepared(", "links::at(crate::links::Link::Submit)", "self.submit(");
    order(
        include_str!("../../../apps/bunt-engine/src/hooks.rs"),
        "extern \"system\" fn ingame_ticking(",
        "links::at(bunt_gpu::links::Link::Update)",
        "original(state)",
    );
}
