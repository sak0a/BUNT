//! What the host refuses for want of memory, asked for again.
//!
//! What is made once is kept with its refusal as the answer, which is right
//! for a shader the driver cannot compile and wrong for a refusal that says
//! there was no memory just then (E_OUTOFMEMORY, or a commit limit): the PC
//! has memory again a moment later, and what was refused meanwhile stayed
//! missing for the rest of the run. Three answers to it:
//!
//! - A pipeline ([`Again`]) is tried again by a worker while draws ask for
//!   it. Every draw with it asks in every frame, so asking never tries: an
//!   object has a time its next try is due ([`Retry`]: from half a second on,
//!   twice as long each time, and every [`LONGEST`] from then on, as the PC
//!   can be short of memory for as long as another program runs), and all
//!   objects share a [`Gate`]: after a refusal one of them tries, alone, and
//!   the others follow once one was made. So with any number of them a worker
//!   has one try every [`GATE_LONGEST`]. The thread that sees the refusal notes
//!   it ([`note`]), who keeps the answer asks ([`take`]).
//! - A kind of heap that buffers are placed in ([`Pause`]) is left alone for
//!   the same times; its buffers are committed ones meanwhile.
//! - A texture is made once more at once if there was memory to let go
//!   ([`once_more`]), and its refusal stands. Later is too late for it: the
//!   uploads and the title's layout changes of the time between are lost.
//!   Freed view slots hold textures (`crate::slotfree`), so all that may go
//!   back do first, and the card is waited for, which may still read them.
//!
//! `BUNT_OOM_RETRY=0`: a refusal for want of memory is kept like any other.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Foundation::{E_OUTOFMEMORY, ERROR_COMMITMENT_LIMIT, ERROR_NOT_ENOUGH_MEMORY};
use windows::core::HRESULT;

use crate::host::now_ms;

/// An object's first wait and the longest one, ms.
const FIRST: u64 = 500;
const LONGEST: u64 = 64_000;
/// The wait between two objects' tries while they are refused, ms: the
/// first and the longest.
const GATE_FIRST: u64 = 250;
const GATE_LONGEST: u64 = 4_000;

/// The wait after the `n`th refusal, from 0.
fn wait_after(n: u32) -> u64 {
    (FIRST << n.min(16)).min(LONGEST)
}

/// Whether `code` says that there was no memory, and not that there is
/// anything wrong with what was asked for.
pub(crate) fn short(code: HRESULT) -> bool {
    code == E_OUTOFMEMORY
        || code == ERROR_NOT_ENOUGH_MEMORY.to_hresult()
        || code == ERROR_COMMITMENT_LIMIT.to_hresult()
}

/// `BUNT_OOM_RETRY` (read once): on unless it is `0`.
fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("BUNT_OOM_RETRY").map_or(true, |v| v.trim() != "0"))
}

thread_local! {
    static NOTED: Cell<bool> = const { Cell::new(false) };
}

/// The host refused something this thread makes with `code`.
pub(crate) fn note(code: HRESULT) {
    if short(code) && enabled() {
        NOTED.set(true);
        GATE.close(now_ms());
    }
}

/// Whether a refusal since the last call, on this thread, was for want of
/// memory.
pub(crate) fn take() -> bool {
    NOTED.replace(false)
}

/// How a try ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum End {
    Made,
    /// No memory, once more.
    Short,
    /// Refused for what it is.
    Refused,
}

/// Lets one object try at a time while objects are refused, and all of them
/// while they are made.
pub(crate) struct Gate {
    /// When the next object may try; 0 while open.
    next: AtomicU64,
    /// The wait after the next refusal.
    wait: AtomicU64,
    trying: AtomicBool,
}

pub(crate) static GATE: Gate = Gate::new();

impl Gate {
    const fn new() -> Self {
        Self {
            next: AtomicU64::new(0),
            wait: AtomicU64::new(GATE_FIRST),
            trying: AtomicBool::new(false),
        }
    }

    /// The retry carries its admission through the worker queue. Only the
    /// one admitted alone may release that place when it finishes.
    fn enter(&self, now: u64) -> Option<u64> {
        let next = self.next.load(Relaxed);
        if next == 0 {
            Some(TRYING_OPEN)
        } else if now >= next && !self.trying.swap(true, Relaxed) {
            Some(TRYING)
        } else {
            None
        }
    }

    /// Something was refused for want of memory. (A refusal of an object's
    /// first making closes it too, and leaves the wait as it is.)
    fn close(&self, now: u64) {
        self.next
            .store((now + self.wait.load(Relaxed)).max(1), Relaxed);
    }

    fn leave(&self, now: u64, end: End, admission: u64) {
        // A new shortage may have begun while a job was queued. An
        // earlier admission cannot release its exclusive retry or reopen
        // the gate. A further shortage still extends the backoff.
        match end {
            End::Made if admission == TRYING => {
                self.wait.store(GATE_FIRST, Relaxed);
                self.next.store(0, Relaxed);
            }
            End::Short => {
                let wait = self.wait.load(Relaxed);
                self.wait.store((wait * 2).min(GATE_LONGEST), Relaxed);
                self.next.store((now + wait).max(1), Relaxed);
            }
            End::Refused | End::Made => {}
        }
        if admission == TRYING {
            self.trying.store(false, Relaxed);
        }
    }
}

/// [`Retry::due`] while it is tried, and once its refusal stands.
const TRYING_OPEN: u64 = u64::MAX - 2;
const TRYING: u64 = u64::MAX - 1;
const OVER: u64 = u64::MAX;

/// When an object is tried again.
struct Retry {
    due: AtomicU64,
    tried: AtomicU32,
}

impl Retry {
    fn new(now: u64) -> Self {
        Self {
            due: AtomicU64::new(now + FIRST),
            tried: AtomicU32::new(0),
        }
    }

    /// Whether the caller is to try it now, which [`Retry::end`] ends. One
    /// load where it is not due.
    fn begin(&self, gate: &Gate, now: u64) -> bool {
        let due = self.due.load(Relaxed);
        if now < due || due >= TRYING_OPEN {
            return false;
        }
        let Some(admission) = gate.enter(now) else {
            return false;
        };
        let mine = self
            .due
            .compare_exchange(due, admission, Relaxed, Relaxed)
            .is_ok();
        if !mine && admission == TRYING {
            gate.trying.store(false, Relaxed);
        }
        mine
    }

    fn end(&self, gate: &Gate, now: u64, end: End) {
        let tried = self.tried.fetch_add(1, Relaxed) + 1;
        let due = if end == End::Short {
            now + wait_after(tried)
        } else {
            OVER
        };
        let admission = self.due.swap(due, Relaxed);
        gate.leave(now, end, admission);
    }
}

/// In place of an object the host refused for want of memory: when it is
/// tried again, and what came of it.
pub(crate) struct Again<T> {
    made: OnceLock<T>,
    retry: Retry,
}

impl<T> Again<T> {
    pub(crate) fn new() -> Self {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                every_s = LONGEST / 1000,
                "host objects: one refused for want of memory is tried again until there is some, more and more \
                 seldom (BUNT_OOM_RETRY=0: not)"
            );
        });
        Self {
            made: OnceLock::new(),
            retry: Retry::new(now_ms()),
        }
    }

    pub(crate) fn get(&self) -> Option<&T> {
        self.made.get()
    }

    /// Whether the caller is to have it tried now ([`Again::run`]).
    pub(crate) fn due(&self) -> bool {
        self.retry.begin(&GATE, now_ms())
    }

    /// Tries it once more with `make`, which notes what the host answers
    /// ([`note`]), for the caller that found it due. Whether it was made.
    pub(crate) fn run(&self, make: impl FnOnce() -> Option<T>) -> bool {
        if !matches!(self.retry.due.load(Relaxed), TRYING | TRYING_OPEN) {
            return false;
        }
        take();
        let made = make();
        let end = match (&made, take()) {
            (Some(_), _) => End::Made,
            (None, true) => End::Short,
            (None, false) => End::Refused,
        };
        if let Some(made) = made {
            let _ = self.made.set(made);
        }
        self.retry.end(&GATE, now_ms(), end);
        static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
        let n = COUNTS[end as usize].fetch_add(1, Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::info!(
                ?end,
                made = COUNTS[End::Made as usize].load(Relaxed),
                short = COUNTS[End::Short as usize].load(Relaxed),
                refused = COUNTS[End::Refused as usize].load(Relaxed),
                "host objects: tried again after a refusal for want of memory"
            );
        }
        end == End::Made
    }
}

/// The least time between two passes of [`give_back`], ms.
const PASS_EVERY: u64 = 250;

/// The longest wait for the card in a pass, three frames of 30 a second, and
/// the least time between two of them, ms.
const STAND: Duration = Duration::from_millis(100);
const STAND_EVERY: u64 = 1_000;

/// The passes of [`give_back`].
struct Passes {
    next: u64,
    next_stand: u64,
    /// When the last one ended, and whether there was memory to let go.
    ended: u64,
    gave: bool,
}

/// Held for the whole of a pass, by a thread that waits for no lock its
/// callers may have.
static PASSES: Mutex<Passes> = Mutex::new(Passes { next: 0, next_stand: 0, ended: 0, gave: false });

/// Lets go of memory the layer keeps for speed alone: the textures that freed
/// view slots hold, the empty heaps of placed buffers and of texture objects.
/// Whether there was any. One refused while another thread does this waits for
/// it, and what that found is its answer.
fn give_back() -> bool {
    let refused = now_ms();
    let mut passes = PASSES.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_ms();
    if now < passes.next {
        return passes.gave && passes.ended >= refused;
    }
    passes.next = now + PASS_EVERY;
    let slots = crate::slotfree::send_for_memory();
    if slots > 0 && now >= passes.next_stand {
        passes.next_stand = now + STAND_EVERY;
        crate::host::wait_for_memory(STAND);
        tracing::info!(slots, ms = now_ms() - now, "a texture found no memory: freed view slots went back at once");
    }
    let bytes = crate::heaps::trim_empty(now, Some(0), false).1 + crate::texslab::give_back();
    (passes.ended, passes.gave) = (now_ms(), slots > 0 || bytes > 0);
    passes.gave
}

/// `make`, for what nobody can make later: a texture whose uploads and
/// layouts go by it from its first use on. Where there was no memory for it
/// it is made once more, at once, if the layer had some to let go. (After
/// clancy-larp a835f04, crates/clancy-gpu/src/oomretry.rs, GPL-3.0-or-later.)
pub(crate) fn once_more(make: impl FnMut() -> HRESULT) -> HRESULT {
    once_more_with(|| enabled() && give_back(), make)
}

fn once_more_with(give_back: impl FnOnce() -> bool, mut make: impl FnMut() -> HRESULT) -> HRESULT {
    let first = make();
    if short(first) && give_back() {
        make()
    } else {
        first
    }
}

/// How long a pool that several share asks for no more memory, its lock held
/// around it: as [`Retry`], and from the start once more was given.
#[derive(Default)]
pub(crate) struct Pause {
    until: u64,
    refused: u32,
}

impl Pause {
    pub(crate) const fn new() -> Self {
        Self {
            until: 0,
            refused: 0,
        }
    }

    pub(crate) fn on(&self, now: u64) -> bool {
        now < self.until
    }

    /// The host refused it more with `code`. The milliseconds of the pause;
    /// none: for the run.
    pub(crate) fn refused(&mut self, code: HRESULT, now: u64) -> Option<u64> {
        let wait = wait_after(self.refused);
        self.refused = self.refused.saturating_add(1);
        let again = short(code) && enabled();
        self.until = if again { now + wait } else { OVER };
        again.then_some(wait)
    }

    pub(crate) fn made(&mut self) {
        *self = Self::new();
    }
}

/// With less than this left a [`Refused`] object of some hundred MB may have found too little.
const SHORT: u64 = 1 << 30;
/// And with this much it is worth a try. (A full card is kept about that far from its budget.)
const ROOM: u64 = 512 << 20;

/// Whether the card or Windows has less than `least` left.
fn less_than(least: u64) -> bool {
    crate::cardmem::figures()
        .is_some_and(|f| f.budget != 0 && f.budget.saturating_sub(f.used) < least)
        || crate::host::memory_headroom().is_some_and(|(_, commit)| commit < least)
}

/// A large object that every frame asks for and that could not be made: an upscaler's
/// feature, or a frame generator's. Whoever makes it does not always say why, and a try
/// takes long and is on the title's own thread. So it is asked for again only if there was
/// little memory as it was refused, or [`note`] was told so, and only once there is some:
/// after the times of [`Pause`]. Refused with memory there it stays refused, until something
/// else is asked for.
pub(crate) struct Refused<K> {
    what: Option<K>,
    pause: Pause,
}

impl<K: PartialEq> Refused<K> {
    pub(crate) const fn new() -> Self {
        Self { what: None, pause: Pause::new() }
    }

    /// Whether `what` was refused and is not to be made now. (For a try: what was noted
    /// before is not its own.)
    pub(crate) fn stands(&mut self, what: &K) -> bool {
        take();
        self.stands_at(what, now_ms(), || less_than(ROOM))
    }

    fn stands_at(&mut self, what: &K, now: u64, little: impl FnOnce() -> bool) -> bool {
        if self.what.as_ref() != Some(what) {
            return false;
        }
        if self.pause.on(now) {
            return true;
        }
        if little() {
            // (Not asked in every frame.)
            self.pause.until = now + FIRST;
            return true;
        }
        false
    }

    /// `what` could not be made.
    pub(crate) fn refused(&mut self, what: K) {
        let short = take() || less_than(SHORT);
        if let Some(ms) = self.refused_at(what, now_ms(), short) {
            tracing::warn!(ms, "there was little memory for it: asked for again once there is some (BUNT_OOM_RETRY)");
        }
    }

    fn refused_at(&mut self, what: K, now: u64, short: bool) -> Option<u64> {
        if self.what.as_ref() != Some(&what) {
            *self = Self { what: Some(what), ..Self::new() };
        }
        let code = if short { E_OUTOFMEMORY } else { HRESULT(-1) };
        self.pause.refused(code, now)
    }

    /// It was made, or something else was.
    pub(crate) fn made(&mut self) {
        *self = Self::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{E_ABORT, E_INVALIDARG, E_NOTIMPL};
    use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_UNSUPPORTED};

    #[test]
    fn only_memory_errors_are_worth_another_try() {
        for code in [0x8007_000e_u32, 0x8007_0008, 0x8007_05af] {
            assert!(short(HRESULT(code as i32)), "{code:#x}");
        }
        for code in [
            E_INVALIDARG,
            E_ABORT,
            E_NOTIMPL,
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_UNSUPPORTED,
        ] {
            assert!(!short(code), "{code:?}");
            note(code);
            assert!(!take(), "{code:?}");
        }
        note(E_OUTOFMEMORY);
        assert!(take());
        assert!(!take(), "a note is for one refusal");
    }

    /// Asks as draws do, 40 of them a frame at 120 frames a second. The PC is short of memory
    /// for two hours.
    #[test]
    fn an_object_asked_for_in_every_frame_is_tried_ever_more_seldom_until_there_is_memory() {
        let (gate, retry) = (Gate::new(), Retry::new(0));
        gate.close(0);
        let back = 2 * 3600 * 1000;
        let (mut tries, mut made) = (Vec::new(), None);
        for frame in 0..((back / 1000 + 600) * 120) {
            let now = frame * 1000 / 120;
            for _ in 0..40 {
                if retry.begin(&gate, now) {
                    let end = if now < back { End::Short } else { End::Made };
                    if end == End::Made {
                        assert!(made.is_none(), "made twice");
                        made = Some(now);
                    } else {
                        tries.push(now);
                    }
                    retry.end(&gate, now, end);
                }
            }
        }
        let gaps: Vec<u64> = tries.windows(2).map(|t| t[1] - t[0]).collect();
        assert!(
            tries[0] >= FIRST && gaps.windows(2).all(|g| g[0] <= g[1] + 9),
            "{gaps:?}"
        );
        assert!(
            gaps.iter().all(|&g| (2 * FIRST..=LONGEST + 9).contains(&g)),
            "{gaps:?}"
        );
        // The first ten took four minutes, and were all there were.
        let hour = tries.iter().filter(|&&at| at >= back / 2).count();
        assert!((55..=57).contains(&hour), "{hour} tries in the second hour");
        let made = made.expect("its objects stay missing though there is memory again");
        assert!(made <= back + LONGEST + 9, "{made}");
    }

    #[test]
    fn one_of_thousands_tries_while_memory_is_short_and_all_are_made_once_it_is_back() {
        let gate = Gate::new();
        gate.close(0);
        let objects: Vec<Retry> = (0..3227).map(|_| Retry::new(0)).collect();
        let (mut tries, mut made, mut trying) = (0, 0, None::<usize>);
        for frame in 0..(90 * 60u64) {
            let now = frame * 1000 / 60;
            let back = now >= 45_000;
            // A try takes a frame.
            if let Some(i) = trying.take() {
                assert!(
                    !objects.iter().any(|o| o.begin(&gate, now)),
                    "a second one at {now}"
                );
                objects[i].end(&gate, now, if back { End::Made } else { End::Short });
                made += u32::from(back);
                continue;
            }
            for (i, o) in objects.iter().enumerate() {
                if o.begin(&gate, now) {
                    if !back {
                        tries += 1;
                        trying = Some(i);
                    } else {
                        o.end(&gate, now, End::Made);
                        made += 1;
                    }
                }
            }
        }
        // 45 s at 0.25, 0.5, 1, 2 and then 4 s apart.
        assert!((10..=16).contains(&tries), "{tries} tries in 45 s");
        assert_eq!(made, 3227);
    }

    #[test]
    fn an_older_retry_does_not_release_the_only_try_during_a_new_shortage() {
        for result in [End::Refused, End::Short, End::Made] {
            let gate = Gate::new();
            let [old, current, other] = std::array::from_fn(|_| Retry::new(0));
            assert!(old.begin(&gate, FIRST));
            // A fresh refusal closes the gate while an earlier job is still in the queue.
            gate.close(FIRST);
            let now = FIRST + GATE_FIRST;
            assert!(current.begin(&gate, now));
            assert!(!other.begin(&gate, now));
            old.end(&gate, now, result);
            // Even after the backoff, only the running job can let another in.
            let later = now + GATE_LONGEST;
            assert!(!other.begin(&gate, later), "{result:?} let a second one in");
            current.end(&gate, later, End::Refused);
            assert!(other.begin(&gate, later));
        }
    }

    #[test]
    fn a_refusal_for_another_reason_stands_and_leaves_the_gate_to_others() {
        let gate = Gate::new();
        let (bad, good) = (Retry::new(0), Retry::new(0));
        gate.close(0);
        assert!(!bad.begin(&gate, FIRST - 1));
        assert!(bad.begin(&gate, FIRST));
        assert!(!good.begin(&gate, FIRST), "one at a time");
        bad.end(&gate, FIRST, End::Refused);
        assert!(good.begin(&gate, FIRST));
        good.end(&gate, FIRST, End::Made);
        for now in [FIRST, 1_000_000, u64::MAX - 2] {
            assert!(!bad.begin(&gate, now) && !good.begin(&gate, now));
        }
    }

    #[test]
    fn a_pool_pauses_longer_each_time_and_from_the_start_once_it_grew() {
        let (mut pause, mut now, mut waits) = (Pause::new(), 1_000, Vec::new());
        assert!(!pause.on(now));
        // (Three hours without memory for it.)
        for _ in 0..170 {
            let wait = pause.refused(E_OUTOFMEMORY, now).expect("given up for the run");
            assert!(pause.on(now) && pause.on(now + wait - 1) && !pause.on(now + wait));
            now += wait;
            waits.push(wait);
        }
        assert_eq!(waits[..7], [500, 1_000, 2_000, 4_000, 8_000, 16_000, 32_000]);
        assert!(waits[7..].iter().all(|&wait| wait == 64_000), "{waits:?}");
        pause.made();
        assert!(!pause.on(now));
        assert_eq!(pause.refused(E_OUTOFMEMORY, now), Some(500));
        pause.made();
        assert_eq!(pause.refused(E_INVALIDARG, now), None);
        assert!(pause.on(now + (1 << 40)));
    }

    /// Every frame asks, at 60 a second, as frame generation does.
    #[test]
    fn a_feature_refused_on_a_full_card_is_made_once_there_is_room_and_any_other_is_not_asked_again() {
        // Memory is short until `back`; the feature can be made from then on. When it was tried.
        let tries = |short: bool, back: u64| {
            let (mut refused, mut made, mut tries) = (Refused::new(), None, Vec::new());
            for now in (0..300_000).step_by(16) {
                if made.is_some() || refused.stands_at(&"4K", now, || short && now < back) {
                    continue;
                }
                tries.push(now);
                if short && now >= back {
                    made = Some(now);
                    refused.made();
                } else {
                    refused.refused_at("4K", now, short);
                }
            }
            (tries, made)
        };
        let (at, made) = tries(true, 100_000);
        let made = made.expect("off for the run");
        assert!((100_000..=100_000 + FIRST + 16).contains(&made), "{made}");
        assert_eq!(at, [0, made], "tried while there was nothing to make it of");
        // With memory there it was refused for what it is.
        assert_eq!(tries(false, 0), (vec![0], None));
        // Another size is another question, and its refusal is its own.
        let mut refused = Refused::new();
        refused.refused_at("4K", 0, false);
        assert!(refused.stands_at(&"4K", 1 << 40, || false));
        assert!(!refused.stands_at(&"1080p", 0, || true));
        assert_eq!(refused.refused_at("1080p", 0, true), Some(FIRST));
        assert_eq!(refused.refused_at("1080p", FIRST, true), Some(2 * FIRST), "longer each time");
        assert!(!refused.stands_at(&"4K", 1, || false));
    }

    #[test]
    fn a_texture_is_made_once_more_only_for_memory_that_was_let_go() {
        let run = |answers: &[HRESULT], gives: bool| {
            let (mut made, mut passes) = (0, 0);
            let last = once_more_with(
                || {
                    passes += 1;
                    gives
                },
                || {
                    made += 1;
                    answers[made - 1]
                },
            );
            (last, made, passes)
        };
        let ok = HRESULT(0);
        assert_eq!(run(&[ok], true), (ok, 1, 0));
        assert_eq!(run(&[E_OUTOFMEMORY, ok], true), (ok, 2, 1));
        assert_eq!(
            run(&[E_OUTOFMEMORY, E_OUTOFMEMORY], true),
            (E_OUTOFMEMORY, 2, 1)
        );
        assert_eq!(run(&[E_OUTOFMEMORY], false), (E_OUTOFMEMORY, 1, 1));
        assert_eq!(run(&[E_INVALIDARG], true), (E_INVALIDARG, 1, 0));
    }

    /// One refused while another thread lets go of memory waits for that and
    /// then has it too. The next one gets no pass so soon.
    #[test]
    fn a_pass_serves_all_who_were_refused_until_it_ended() {
        if crate::host::test_card::apart() {
            return;
        }
        let mut passes = PASSES.lock().unwrap();
        let other = std::thread::spawn(give_back);
        std::thread::sleep(Duration::from_millis(30));
        assert!(!other.is_finished());
        let now = now_ms();
        *passes = Passes { next: now + 60_000, next_stand: 0, ended: now, gave: true };
        drop(passes);
        assert!(other.join().unwrap());
        std::thread::sleep(Duration::from_millis(20));
        assert!(!give_back());
    }

    #[test]
    fn what_a_later_try_makes_is_what_there_is() {
        let again = Again::new();
        assert!(!again.run(|| panic!("not due yet")));
        again.retry.due.store(TRYING, Relaxed);
        assert!(!again.run(|| {
            note(E_OUTOFMEMORY);
            None
        }));
        assert!(again.get().is_none());
        again.retry.due.store(TRYING, Relaxed);
        // A blob the driver had no memory for, then the pipeline without it.
        assert!(again.run(|| {
            note(E_OUTOFMEMORY);
            Some(7)
        }));
        assert_eq!(again.get(), Some(&7));
        assert!(!take(), "the note does not outlive the try");
    }
}
