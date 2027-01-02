//! A buffer of the title's frame heaps that comes back while the card still reads it.
//!
//! Each frame heap has two or three buffers, and a turn of the heaps goes on to the next. The title
//! turns them once a frame, ahead of filling it. By then its render thread has ended the frame before,
//! and that thread does not end a frame until the card has done the one before that. So a buffer that
//! comes back in the second frame is free.
//!
//! While a save loads, the heaps turn twice a frame. Then a buffer comes back in the next one, and for
//! that frame nobody has waited. What the title writes goes straight into the card's memory, under the
//! card. An RX 9070 XT was lost by that: the record of an indirect draw was right on the card when its
//! list went out, and when the draw came to it, it was the next frame's geometry. On the console the
//! title waits for its picture to be shown before it goes on, and that is no clock there as it is here.
//!
//! So where the heaps turn, and nothing of the new frame is written yet, the title's thread waits for
//! the lists that read what comes back. Which those are is told by the turn they were recorded in:
//! - From the turn that gave a buffer out to the one before last, in any case. In play the card is done
//!   with them.
//! - Where the render thread has begun fewer than two frames since a buffer was given out, up to this
//!   turn, and for those not sent yet as well. (Never in play: there the card always has the last
//!   frame still to do, and a wait for that would make the two take turns.)
//!
//! It waits for the card's fence with no lock held, so nothing that lands a flight can wait for it. A
//! list that is not sent may want something of this very thread: [`UNSENT`], and [`SENT`] for the card,
//! is how long it stands at most. What is past that is written as before, and counted.
//!
//! This is for the frame heaps alone. The lasting pool is sent whole each frame, as on the console.
//!
//! Coroq (GPL-3.0-or-later) has a wait at the turn too, where it keeps these heaps in the card's
//! memory (`image_heaps/in_card.rs`), for what was sent at the turn before.
//! `JAXE_BUFFER_AGAIN=0` waits for nothing.

use std::cell::OnceCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The longest wait for lists the title has not sent, and that after one of them was in vain.
const UNSENT: Duration = Duration::from_millis(100);
const UNSENT_AGAIN: Duration = Duration::from_millis(10);
/// The longest wait for the card, both together.
const SENT: Duration = Duration::from_millis(500);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("JAXE_BUFFER_AGAIN").map_or(true, |v| v.trim() != "0");
        tracing::info!(on, "frame heaps: a buffer that comes back waits until the card has read it (JAXE_BUFFER_AGAIN)");
        on
    })
}

/// The turn the heaps are in.
static TURN: AtomicU64 = AtomicU64::new(1);
/// The frames the title's render thread has begun.
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// The title's render thread begins a frame.
pub fn frame_begins() {
    FRAMES.fetch_add(1, Relaxed);
}

/// The lists recorded in a turn.
#[derive(Clone, Copy)]
struct Lists {
    turn: u64,
    /// Those that are still to be sent.
    unsent: u32,
    /// By host queue, the value of its fence behind the last of those that were.
    sent: [u64; 2],
}

/// By turn, the last so many.
const TURNS: usize = 16;
static LISTS: Mutex<[Lists; TURNS]> = Mutex::new([Lists { turn: 0, unsent: 0, sent: [0; 2] }; TURNS]);
/// Something was sent, for whoever is [`WAITING`].
static MOVED: Condvar = Condvar::new();
static WAITING: AtomicBool = AtomicBool::new(false);

fn lists() -> MutexGuard<'static, [Lists; TURNS]> {
    LISTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The turns a list was recorded in.
#[derive(Default)]
pub(crate) struct Recorded {
    /// The last of them, 0 for a list that reads no memory of the title's.
    last: AtomicU64,
    of: Mutex<Of>,
}

#[derive(Default)]
struct Of {
    turns: Vec<u64>,
    sent: bool,
}

impl Recorded {
    /// The list reads a copy of title memory: at each such command, on the thread that records it.
    #[inline(always)]
    pub(crate) fn note(&self) {
        let turn = TURN.load(Relaxed);
        if self.last.load(Relaxed) != turn {
            self.note_first(turn);
        }
    }

    #[cold]
    fn note_first(&self, turn: u64) {
        self.last.store(turn, Relaxed);
        if !on() {
            return;
        }
        self.of().turns.push(turn);
        let mut lists = lists();
        let at = &mut lists[turn as usize % TURNS];
        if at.turn < turn {
            *at = Lists { turn, unsent: 0, sent: [0; 2] };
        }
        at.unsent += u32::from(at.turn == turn);
    }

    /// Its recording ends. (What it reads may have been asked for in an earlier turn alone.)
    pub(crate) fn end(&self) {
        if self.last.load(Relaxed) != 0 {
            self.note();
        }
    }

    /// What was recorded goes.
    pub(crate) fn clear(&self) {
        if self.last.swap(0, Relaxed) == 0 {
            return;
        }
        let of = std::mem::take(&mut *self.of());
        if !of.sent {
            gone(of.turns.iter().map(|&turn| (turn, true)), None);
        }
    }

    fn of(&self) -> MutexGuard<'_, Of> {
        self.of.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Lists recorded in these turns (and whether they were still to be sent) are to be sent no more, or
/// were: to this host queue, ahead of this value of its fence.
fn gone(turns: impl Iterator<Item = (u64, bool)>, sent: Option<(usize, u64)>) {
    let mut lists = lists();
    for (turn, counted) in turns {
        let at = &mut lists[turn as usize % TURNS];
        if at.turn == turn {
            at.unsent -= u32::from(counted);
            if let Some((queue, value)) = sent {
                at.sent[queue] = at.sent[queue].max(value);
            }
        }
    }
    drop(lists);
    if WAITING.load(Relaxed) {
        MOVED.notify_all();
    }
}

/// Lists were sent to `queue`, ahead of `value` of its fence; 0 for some the card has run, or that
/// read no memory of the title's.
pub(crate) fn sent<'a>(of: impl Iterator<Item = &'a Recorded>, queue: usize, value: u64) {
    let mut turns = Vec::new();
    for list in of.filter(|l| l.last.load(Relaxed) != 0) {
        let mut of = list.of();
        let counted = !std::mem::replace(&mut of.sent, true);
        turns.extend(of.turns.iter().map(|&turn| (turn, counted)));
    }
    if !turns.is_empty() {
        gone(turns.into_iter(), Some((queue, value)));
    }
}

/// A buffer as it was last given out.
struct Given {
    heap: usize,
    base: usize,
    turn: u64,
    frames: u64,
}

static GIVEN: Mutex<Vec<Given>> = Mutex::new(Vec::new());

/// What a turn waits for.
#[derive(Debug, PartialEq)]
struct Readers {
    /// The turns their lists were recorded in, both included.
    turns: [u64; 2],
    /// The heap and buffer that came back in the next frame. Then also for lists that are not sent yet.
    again: Option<(usize, usize)>,
}

/// The readers of the buffers at `bases` (heap, address), which `turn` gives out when the render
/// thread has begun so many `frames`.
fn readers(given: &mut Vec<Given>, bases: &[(usize, usize)], turn: u64, frames: u64) -> Option<Readers> {
    let (mut from, mut again) = (turn, None);
    for &(heap, base) in bases.iter().filter(|b| b.1 != 0) {
        let now = Given { heap, base, turn, frames };
        let Some(before) = given.iter_mut().find(|g| (g.heap, g.base) == (heap, base)) else {
            // (Three for each of six heaps. More is a second layout of them.)
            if given.len() >= 18 {
                given.clear();
            }
            given.push(now);
            continue;
        };
        from = from.min(before.turn);
        // (Without that count, a buffer that does not change is known by itself.)
        if before.turn + 1 == turn || frames != 0 && frames - before.frames < 2 {
            count(AGAIN + heap.min(5), 1);
            again = again.or(Some((heap, base)));
        }
        *before = now;
    }
    let to = turn - if again.is_some() { 1 } else { 2 };
    // (What is further back than [`LISTS`] goes was waited for since.)
    from = from.max((turn + 1).saturating_sub(TURNS as u64));
    (from <= to).then_some(Readers { turns: [from, to], again })
}

/// The card, as far as a turn asks it.
trait Card {
    /// What the host queues' fences have reached.
    fn reached(&self) -> [u64; 2];
    /// Until `queue`'s has reached `value`, or so long.
    fn wait(&self, queue: usize, value: u64, most: Duration);
}

struct Queues(&'static crate::host::Host);

impl Card for Queues {
    fn reached(&self) -> [u64; 2] {
        self.0.reached()
    }

    fn wait(&self, queue: usize, value: u64, most: Duration) {
        thread_local! {
            // (Kept: a wait that ended early leaves the fence with it.)
            static EVENT: OnceCell<windows::Win32::Foundation::HANDLE> = const { OnceCell::new() };
        }
        // SAFETY: a new event of this thread's, set by the card alone.
        let new = || unsafe { windows::Win32::System::Threading::CreateEventW(None, false, false, None) }.unwrap_or_default();
        let event = EVENT.with(|e| *e.get_or_init(new));
        if event.is_invalid() || !self.0.wait_reached(queue, value, event, most) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// The heaps have turned, and the buffers at `bases` (heap, address) are filled from now on: on the
/// title's update thread, ahead of anything it writes there.
pub fn turned(bases: &[(usize, usize)]) {
    if on() && let Some(host) = crate::host::host() {
        turned_on(bases, &Queues(host));
    }
}

fn turned_on(bases: &[(usize, usize)], card: &impl Card) {
    let turn = TURN.fetch_add(1, Relaxed) + 1;
    count(TURNED, 1);
    let readers = {
        let mut given = GIVEN.lock().unwrap_or_else(PoisonError::into_inner);
        readers(&mut given, bases, turn, FRAMES.load(Relaxed))
    };
    if let Some(readers) = readers {
        wait_for(&readers, turn, card);
    }
}

fn wait_for(readers: &Readers, turn: u64, card: &impl Card) {
    static IN_VAIN: AtomicBool = AtomicBool::new(false);
    let [from, to] = readers.turns;
    let began = Instant::now();
    let for_unsent = match readers.again {
        None => Duration::ZERO,
        Some(_) if IN_VAIN.load(Relaxed) => UNSENT_AGAIN,
        Some(_) => UNSENT,
    };
    // Which queue was waited for, and whether lists that were not sent; of those, how many were with a
    // queue of the title's that holds them.
    let (mut waited_sent, mut waited_unsent) = ([false; 2], false);
    let mut held = 0;
    let mut last;
    let left = loop {
        let lists = lists();
        let mut of = (0, [0; 2]);
        for l in lists.iter().filter(|l| (from..=to).contains(&l.turn)) {
            of = (of.0 + l.unsent, [0, 1].map(|q| of.1[q].max(l.sent[q])));
        }
        let (unsent, sent) = of;
        last = sent;
        let since = began.elapsed();
        if unsent != 0 && since < for_unsent {
            waited_unsent = true;
            WAITING.store(true, Relaxed);
            drop(MOVED.wait_timeout(lists, Duration::from_millis(1)).unwrap_or_else(PoisonError::into_inner));
            held = crate::queue::lists_held().unwrap_or(held);
            continue;
        }
        drop(lists);
        let reached = card.reached();
        let on_the_card = [0, 1].into_iter().find(|&q| sent[q] > reached[q]);
        match on_the_card {
            Some(q) if since < SENT => {
                waited_sent[q] = true;
                card.wait(q, sent[q], SENT - since);
            }
            _ => break (on_the_card.is_some(), unsent * u32::from(readers.again.is_some())),
        }
    };
    if waited_sent == [false; 2] && !waited_unsent && left == (false, 0) {
        return;
    }
    WAITING.store(false, Relaxed);
    if readers.again.is_some() {
        IN_VAIN.store(left.1 != 0, Relaxed);
    }
    let us = began.elapsed().as_micros() as u64;
    count(if readers.again.is_some() { WAITS } else { WAITS_IN_ORDER }, 1);
    count(UNSENT_WAITS, u64::from(waited_unsent));
    count(WAITED_US, us);
    COUNTS[LONGEST_US].fetch_max(us, Relaxed);
    count(IN_TIME_NOT, u64::from(left != (false, 0)));
    static SAID: Mutex<Said> = Mutex::new(Said { lines: 0, last: None });
    let now = Instant::now();
    if SAID.lock().unwrap_or_else(PoisonError::into_inner).says(now, us, left != (false, 0)) {
        let (heap, base) = readers.again.unwrap_or_default();
        tracing::info!(
            frame = crate::frame::current(),
            turn,
            came_again = readers.again.is_some(),
            heap,
            base = format_args!("{base:#x}"),
            recorded_in = format_args!("{from} to {to}"),
            graphics = last[0],
            compute = last[1],
            on_graphics = waited_sent[0],
            on_compute = waited_sent[1],
            not_sent = waited_unsent,
            held_by_queues = held,
            for_pipelines = crate::pipeline::title_waits(),
            us,
            still_on_the_card = left.0,
            still_not_sent = left.1,
            "frame heaps: a buffer came back before the card had read it: waited (JAXE_BUFFER_AGAIN)"
        );
    }
}

/// Which waits have a line: each load turns these heaps some forty times under the card.
struct Said {
    lines: u32,
    last: Option<Instant>,
}

impl Said {
    /// Whether a wait that ended `now` after `us` has one: the first after five seconds without any, one
    /// that is long enough to be seen, and one that was given up. So many in a run at most.
    fn says(&mut self, now: Instant, us: u64, given_up: bool) -> bool {
        let first = self.last.is_none_or(|last| now.duration_since(last) > Duration::from_secs(5));
        self.last = Some(now);
        let says = (first || us >= 5000 || given_up) && self.lines < 400;
        self.lines += u32::from(says);
        says
    }
}

/// Since the start: the turns; by heap, the buffers that came back in the next frame; the waits for
/// such, and for others; those for lists that were not sent; the time of all, and the longest; those
/// that ended by their limit.
static COUNTS: [AtomicU64; 14] = [const { AtomicU64::new(0) }; 14];
const TURNED: usize = 0;
const AGAIN: usize = 1;
const WAITS: usize = 7;
const WAITS_IN_ORDER: usize = 8;
const UNSENT_WAITS: usize = 9;
const WAITED_US: usize = 10;
const LONGEST_US: usize = 11;
const IN_TIME_NOT: usize = 12;

fn count(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Relaxed);
}

/// The line of the counts: once a second, which says it every five, and at the `end` of a run.
pub(crate) fn line(end: bool) {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let n: [u64; 14] = std::array::from_fn(|i| COUNTS[i].load(Relaxed));
    if n[TURNED] == 0 || !end && !crate::work::fifth(&CALLS) {
        return;
    }
    tracing::info!(
        end,
        turns = n[TURNED],
        frames = FRAMES.load(Relaxed),
        came_again_by_heap = format_args!("{:?}", &n[AGAIN..WAITS]),
        waits = n[WAITS],
        waits_in_order = n[WAITS_IN_ORDER],
        for_unsent = n[UNSENT_WAITS],
        waited_us = n[WAITED_US],
        longest_us = n[LONGEST_US],
        past_the_limit = n[IN_TIME_NOT],
        "frame heaps: buffers that came back before the card had read them, since the start (JAXE_BUFFER_AGAIN)"
    );
}

#[cfg(test)]
mod tests;
