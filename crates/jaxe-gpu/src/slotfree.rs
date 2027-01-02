//! The title's view slots go back to its pool only when no list in flight
//! can name them, and their host slots keep what they showed until then.
//!
//! The title gives a view slot back with `desc_view_pool_free`, a lock-free
//! push onto a list that is last in, first out, with no frame count and no
//! fence: the slot freed last is the next one handed out.
//! Two of its paths free a slot
//! while frames in flight still pick it by the index in their data (a
//! material's parameter change, the mip record's release): lists recorded
//! before the free, and for the mip record's release lists of the frame
//! being recorded at the free, recorded after it, carry the index (the same
//! section). On the console that shows nothing: at most one frame is in
//! flight, and a slot handed out again names nothing until its texture's
//! reads are complete, then complete memory. Here the slot's next view is of
//! a host texture whose bytes are copied in at the next submission, and a
//! list sent before reads the texture's piece of the heap as it was left.
//!
//! So the push waits: [`defer`] (from the detour of `desc_view_pool_free`,
//! on the title's thread) queues the slot, and it is pushed ([`send`], and
//! at each later free) when [`FRAMES`] frames have begun since and every
//! submission started by then has finished. The frames counted are the
//! title's submit thread's (`crate::frame::current`: the frame-begin items it
//! has processed), not its render thread's, and a frame's lists are all
//! submitted once the submit thread begins the next frame. While the render
//! thread records frame M, the last frame whose lists can name the slot is
//! M, and the count is M-2 at least: the render thread waits for the present
//! before the last, no more.
//! Once it has recorded M, that last frame is M+1, which the update thread
//! builds then and whose draw data may name the slot, and the count is M-1
//! at least. Either way the count rises by three before every such list is
//! submitted. Until the
//! push no view can be written in the slot: the pool does not have it. The
//! layer's own state is as before: the detour tells it at the title's call
//! that the slot is freed (`crate::descriptor` `view_slot_freeing`,
//! `view_slot_freed`), and its record reads as no view from then
//! ([`defer`] clears the word the push will overwrite with the list's link;
//! no title code reads a freed slot's record).
//!
//! The same wait keeps the host slot: a slot freed while it showed a texture
//! of `crate::texevents`' registry keeps showing it while the slot waits here
//! (`crate::texevents::freed_held`), for the lists above, which may run up to
//! the push. Just before the push [`send`] ends that hold, and the host slot
//! is made from its record, null (`crate::texevents::slot_returning`): after
//! the push the pool may give the slot to a view on any thread at once, and
//! that view's making must find the hold over. So no record is ever written
//! in a slot whose hold stands, and one clock, this module's, ends both.
//!
//! The pool has no count of its own and `desc_view_pool_alloc` gives 0
//! from an empty list, untested by its callers, who write to it. So where
//! the list is empty while slots wait here, that function of the title's
//! ([`taken`], its detour) gets them as their wait is over, and waits for
//! that for [`DRY`]. Only then the oldest go early, their holds ended first
//! all the same, counted and said once. However many wait, none goes early
//! while the pool has others: up to 2027.01.01.2 more than [`LIMIT`] of
//! them sent the oldest back while the card might still read them, on
//! every card but a Radeon.
//!
//! **A burst goes back in parts.** A push ends the hold of a host slot
//! first, which makes the slot null and can let the last hold of a texture
//! go. The title frees thousands of slots at once when a street goes, and
//! three frames later all of them were ready for one submission, whose
//! thread stood for up to 73 ms (`slots_us` of the submission's line, a
//! dozen builds on one PC). So a frame gives back a part of the ready ones
//! ([`Queue::allowed`]), its submissions one share and the title's frees
//! another, and leaves the rest for the next. That only makes a
//! slot wait longer: which are ready is judged as before, oldest first, and
//! all go back. What it costs is bounded: no more than [`CARRY`] ready slots
//! are kept from the pool, and whatever is above goes back at once.
//!
//! The slots that wait hold textures. While the card has little room
//! ([`MIN_ROOM`]) that memory is wanted, and more go back a frame: the
//! submissions go on for [`SHORT`], which has 8,192 slots of 9 us back in 19
//! frames, and each free returns one ([`SHORT_FREES`]), so that the title's
//! next ones do not add to them. Not all at once: a fast drive that frees
//! 1,000 slots a frame has some 7,000 waiting, and a small card falls below
//! that room again and again, each time with a stand of 70 ms on the title's
//! thread that freed the next one. Only a texture that found no memory has
//! them all at once ([`send_for_memory`]).
//!
//! On since six laps on an RX 9070 XT, over the city at 60 m/s. Without it 8
//! to 14 submissions a lap stood for 5 ms and more, up to 9.9, mostly for the
//! slots, with it none, at the same frame rate (`docs/turns.md`).
//! `JAXE_SLOT_SPREAD=0` gives all ready ones back at once.
//!
//! What the push calls is the title's function as it was, which is a
//! compare-and-exchange loop on the pool's globals and may run on any
//! thread.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{
    AtomicBool, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::time::{Duration, Instant};

/// Frames the submit thread must have begun since a free before its stamp
/// is taken (module comment).
const FRAMES: u64 = 3;

/// Slots waiting that are worth a word in the log. The pool holds 327,680; a
/// driven run frees up to some 2,800 a frame.
const LIMIT: usize = 65_536;

/// How long a thread of the title's that needs a slot of the empty pool
/// waits for the card, and how many go early then: its own and some for those
/// that come next.
const DRY: Duration = Duration::from_millis(100);
const DRY_EARLY: usize = 64;

// An ordinary burst of 2,800 slots fits in eleven polls. Do not retain
// extra ready descriptors in the absence of known memory headroom.
const BATCH: usize = 256;
const MAX_CARRY: usize = 3072;
const MIN_ROOM: u64 = 512 << 20;

/// The most ready slots kept from the title's pool for later frames: a
/// fortieth of it, and no more than a driven run holds back for its three
/// frames anyway.
const CARRY: usize = 8192;
/// A frame's submissions give back this part of the slots that were ready as
/// it began, so that a burst is over in about a second, and its frees as many
const PART: usize = 16;
/// but so many at least;
const LEAST: usize = 64;
/// the submissions more of them while this has not been spent.
const SPEND: Duration = Duration::from_millis(2);
/// The same while the card has less than [`MIN_ROOM`]. No frame gets longer
/// by it than the first of a full burst, whose share takes 4.6 ms (512 slots
/// of 9 us).
const SHORT: Duration = Duration::from_millis(4);
/// And its frees one each, up to so many: a drive that frees 1,000 a frame
/// keeps none waiting then. The thread that frees them paid as much before,
/// in one call.
const SHORT_FREES: usize = CARRY / 8;
/// Slots given back between two looks at that time.
const CHUNK: usize = 16;

/// [`SPEND`] or [`SHORT`], or none in a test that counts frames, which must not
/// hang on how fast the machine is.
fn spend(short: bool) -> Duration {
    #[cfg(test)]
    if SHARES_ONLY.load(Relaxed) {
        return Duration::ZERO;
    }
    if short { SHORT } else { SPEND }
}
#[cfg(test)]
pub(crate) static SHARES_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a burst of ready slots goes back in parts (module comment);
/// `JAXE_SLOT_SPREAD=0` turns it off ([`told_off`]).
pub(crate) fn spread() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let usual = *ON.get_or_init(|| {
        let on = !told_off(std::env::var("JAXE_SLOT_SPREAD").ok().as_deref());
        tracing::info!(on, "perf: a burst of freed view slots goes back to the title's pool in parts (JAXE_SLOT_SPREAD)");
        on
    });
    crate::turns::on(crate::turns::Feature::SlotSpread, usual)
}

/// `0`, `off`, `false` or `no`, as a player may write it.
fn told_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

#[test]
fn the_spread_is_on_unless_it_is_told_off_in_any_of_the_words() {
    for word in ["0", "off", "OFF", "false", "No", " 0 ", "no\r"] {
        assert!(told_off(Some(word)), "{word:?}");
    }
    for word in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes")] {
        assert!(!told_off(word), "{word:?}");
    }
}

/// Who gives slots back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    /// The title's thread that frees one ([`defer`]): one for one, up to a
    /// share of each frame, or the next burst would pay for the last.
    Free,
    /// The submitting thread ([`send`]): a share of each frame.
    Submit,
}

/// What a frame may still give back: its submissions and its frees.
#[derive(Clone, Copy, Default)]
struct Share {
    frame: Option<u64>,
    left: usize,
    frees: usize,
    spent: Duration,
}

struct Waiting {
    slot: u64,
    /// The frame of the free.
    frame: u64,
    /// The last submission started when [`FRAMES`] frames had begun since
    /// the free; 0 until then.
    stamp: u64,
}

struct Queue {
    entries: VecDeque<Waiting>,
    /// Length of the stamped prefix `entries[0..stamped]` whose entries all
    /// have `stamp != 0`; every entry at `stamped..` still has `stamp == 0`.
    /// Advancing this cursor avoids rescanning thousands of already-stamped
    /// entries on every `defer` / `send`.
    stamped: usize,
    /// The frame when a poll left ready slots in the stamped prefix.
    split_at: Option<u64>,
    share: Share,
}

impl Queue {
    const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            stamped: 0,
            split_at: None,
            share: Share { frame: None, left: 0, frees: 0, spent: Duration::ZERO },
        }
    }

    fn push(&mut self, slot: u64, frame: u64) {
        self.entries.push_back(Waiting {
            slot,
            frame,
            stamp: 0,
        });
    }

    /// Stamp eligible entries starting at `self.stamped`, then drain the
    /// ready prefix. A limited poll leaves its tail in the original queue.
    fn take_ready(
        &mut self,
        frame: u64,
        started: u64,
        finished: u64,
    ) -> (Vec<u64>, u64, u64) {
        if self.entries.is_empty() {
            return (Vec::new(), 0, 0);
        }
        self.stamp(frame, started);
        let budget =
            if self.stamped > BATCH && crate::native_trials::options().slots {
                self.return_limit(frame, crate::cardmem::room().1)
            } else {
                usize::MAX
            };
        self.drain_ready(frame, finished, 0, budget)
    }

    fn stamp(&mut self, frame: u64, started: u64) {
        // Oldest first, so the frames and the stamps rise along the queue.
        let stamp_value = started.max(1);
        while let Some(w) = self.entries.get_mut(self.stamped) {
            if frame < w.frame.saturating_add(FRAMES) {
                break;
            }
            w.stamp = stamp_value;
            self.stamped += 1;
        }
    }

    /// [`Queue::take_ready`] for a part of the ready slots
    /// ([`Queue::allowed`]); `short`: the card has little room; `spent`: what
    /// giving back the last part took.
    fn take_part(
        &mut self,
        by: By,
        short: bool,
        frame: u64,
        started: u64,
        finished: u64,
        spent: Duration,
    ) -> (Vec<u64>, u64, u64) {
        self.stamp(frame, started);
        let ready = self.ready(finished);
        if ready == 0 {
            return (Vec::new(), 0, 0);
        }
        let allowed = self.allowed(by, short, frame, ready, spent);
        if allowed == 0 {
            return (Vec::new(), 0, 0);
        }
        let taken = self.drain_ready(frame, finished, 0, allowed);
        let left = match by {
            By::Free => &mut self.share.frees,
            By::Submit => &mut self.share.left,
        };
        *left = left.saturating_sub(taken.0.len());
        taken
    }

    /// The slots whose wait is over: the stamps rise along the queue.
    fn ready(&self, finished: u64) -> usize {
        self.entries.partition_point(|w| w.stamp != 0 && w.stamp <= finished)
    }

    /// The oldest slot, off the queue, if its wait is over.
    fn next_ready(&mut self, frame: u64, started: u64, finished: u64) -> Option<Waiting> {
        self.stamp(frame, started);
        let first = self.entries.front()?;
        if first.stamp == 0 || finished < first.stamp {
            return None;
        }
        self.stamped -= 1;
        self.entries.pop_front()
    }

    /// `waited` is the oldest again ([`Queue::next_ready`]).
    fn put_back(&mut self, waited: Waiting) {
        self.entries.push_front(waited);
        self.stamped += 1;
        HAS_WAITING.store(true, Release);
    }

    /// How many of the `ready` slots may go back now. What is above
    /// [`CARRY`] always does: the title's pool must not run dry.
    fn allowed(&mut self, by: By, short: bool, frame: u64, ready: usize, spent: Duration) -> usize {
        self.share.spent += spent;
        if self.share.frame != Some(frame) {
            let part = ready.div_ceil(PART).max(LEAST);
            let frees = if short { SHORT_FREES } else { part };
            self.share = Share { frame: Some(frame), left: part, frees, spent: Duration::ZERO };
        }
        let part = match by {
            By::Free => self.share.frees.min(1),
            By::Submit if self.share.left > 0 || self.share.spent < spend(short) => CHUNK,
            By::Submit => 0,
        };
        ready.saturating_sub(CARRY).max(part)
    }

    // Only spread a burst within this frame. Only already-eligible slots
    // are delayed, and a queue under pressure keeps the original drain.
    fn return_limit(&self, frame: u64, room: Option<u64>) -> usize {
        if self.split_at.is_some_and(|earlier| earlier != frame)
            || self.entries.len() >= LIMIT / 4
            || room.is_none_or(|bytes| bytes < MIN_ROOM)
        {
            return usize::MAX;
        }
        // Some of the stamped prefix may still be in flight. Counting it
        // too can only reduce the number of eligible slots held back.
        BATCH.max(self.stamped.saturating_sub(MAX_CARRY))
    }

    /// The ready slots, off the queue, no more than `budget`. The oldest
    /// `least` are among them whether their wait is over or not: how many it
    /// was not over for comes second, the frames all waited third.
    fn drain_ready(
        &mut self,
        frame: u64,
        finished: u64,
        least: usize,
        budget: usize,
    ) -> (Vec<u64>, u64, u64) {
        self.split_at = None;
        let mut ready = Vec::new();
        let mut early = 0u64;
        let mut waited_frames = 0u64;
        while let Some(w) = self.entries.front() {
            let over = ready.len() < least;
            if !over && (w.stamp == 0 || finished < w.stamp) {
                break;
            }
            if ready.len() == budget {
                // Check eligibility before counting a split. The next
                // poll must see these same entries and their original fences.
                self.split_at = Some(frame);
                SPLITS.fetch_add(1, Relaxed);
                break;
            }
            let was_stamped = w.stamp != 0;
            early += u64::from(over && (!was_stamped || finished < w.stamp));
            waited_frames += frame.saturating_sub(w.frame);
            ready.push(w.slot);
            self.entries.pop_front();
            if was_stamped {
                self.stamped -= 1;
            }
        }
        (ready, early, waited_frames)
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
/// Lock-free mirror of `!QUEUE.entries.is_empty()` so [`send`] skips locking
/// `QUEUE` when idle.
static HAS_WAITING: AtomicBool = AtomicBool::new(false);

/// `desc_view_pool_free` as it was (`apps/jaxe` `hooks`), as an address;
/// 0 until the detour is placed.
static PUSH: AtomicUsize = AtomicUsize::new(0);

const DEFERRED: usize = 0;
const PUSHED: usize = 1;
const EARLY: usize = 2;
const WAITED_FRAMES: usize = 3;
/// Host slots made null while their slot waits here: of texture and other
/// views (must be 0: `crate::texevents::freed_held` keeps a registry
/// texture's), of buffer views (the draws' pass over the buffer views picked
/// by index, `crate::draw`, looks at a freed one again and makes it null).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
const NULLED_WAITING: usize = 4;
const COUNTS: usize = 6;
static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static MOST: AtomicU64 = AtomicU64::new(0);
static EARLY_SAID: AtomicBool = AtomicBool::new(false);
static MANY_SAID: AtomicBool = AtomicBool::new(false);
static DRY_SAID: AtomicBool = AtomicBool::new(false);
/// The last submission that had finished, plus one, as a wait for the empty
/// pool ended in vain ([`refill`]).
static IN_VAIN: AtomicU64 = AtomicU64::new(0);
/// Diagnostics: the slots in [`QUEUE`], by their record's address, for
/// [`nulled`].
static WAITING: Mutex<Option<std::collections::HashSet<u64>>> = Mutex::new(None);

/// Diagnostics: whether the slot at `slot` (its record's address) waits
/// here for its push.
pub(crate) fn active() -> bool {
    PUSH.load(Relaxed) != 0
}

pub(crate) fn waits(slot: u64) -> bool {
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|w| w.contains(&slot))
}

/// The detour is placed: `push` is `desc_view_pool_free` as it was.
pub fn placed(push: usize) {
    PUSH.store(push, Relaxed);
}

/// The title freed the view slot at `slot` (its record's address), and the
/// layer has been told: the record reads as no view from here on, and the
/// slot goes back to the title's pool when no list in flight can name it
/// (module comment). The slots that can go back now do.
pub fn defer(slot: u64) {
    // A write of the record, counted as the layer's writes are
    // (`crate::descriptor::writing`).
    {
        let _writing = crate::descriptor::writing(slot);
        if cfg!(feature = "diagnostics") || jaxe_shader::emit::host_is_amd_vendor() {
            WAITING
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(Default::default)
                .insert(slot);
        }
        // SAFETY: the slot's record, which the title gave up with this call
        // and which no thread writes until the pool hands the slot out
        // again; the push writes this word.
        unsafe { (slot as *mut u32).write_unaligned(0) };
    }
    FRAME[DEFERRED].fetch_add(1, Relaxed);

    let push = PUSH.load(Relaxed);
    let (waiting, (ready, early, waited_frames)) = {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let frame = crate::frame::current();
        q.push(slot, frame);
        let waiting = q.entries.len();
        MOST.fetch_max(waiting as u64, Relaxed);
        let out = if push != 0 {
            take(&mut q, By::Free, Duration::ZERO).0
        } else {
            (Vec::new(), 0, 0)
        };
        HAS_WAITING.store(!q.entries.is_empty(), Release);
        (waiting, out)
    };
    if waiting > LIMIT && !MANY_SAID.swap(true, Relaxed) {
        tracing::warn!(
            "freed view slots: more than {LIMIT} wait to go back to the title's pool; none goes back before its lists \
             have finished (said once)"
        );
    }
    if push != 0 {
        finish_send(push, ready, early, waited_frames, &FREE_RETURNS);
    }
}

/// In place of `desc_view_pool_alloc(out)`, which is `take` as it was: it
/// stores the record of a slot of the pool at `out`, 0 where its list is
/// empty, and every caller writes there what it got without a look. Here the
/// slots that wait are its own then, as soon as it may have them.
///
/// Called with no lock of the layer's held, from any thread of the title's.
///
/// # Safety
/// As the title's function: `out` is the caller's, for one address.
pub unsafe fn taken(out: *mut u64, take: extern "system" fn(*mut u64) -> u64) -> u64 {
    let mut dry: Option<Instant> = None;
    loop {
        let head = take(out);
        // SAFETY: by the contract, and written by the title's function.
        if unsafe { out.read_unaligned() } != 0 {
            return head;
        }
        if !refill(dry.get_or_insert_with(Instant::now).elapsed()) {
            return head;
        }
    }
}

/// The title's pool is empty, and a thread has stood at that for `since`.
/// What may go back to it goes; if nothing may, a moment passes, for the card
/// or for a thread that is giving some back now. After [`DRY`] the oldest go,
/// whatever still names them: a picture with a wrong texture is better than
/// the end of the game. That long once, and not again before the card has
/// finished something. Whether a look at the pool is worth it again.
fn refill(since: Duration) -> bool {
    let push = PUSH.load(Relaxed);
    if push == 0 {
        return false;
    }
    let (frame, started, finished) = (crate::frame::current(), crate::host::started(), crate::host::finished());
    let over = since >= DRY || IN_VAIN.load(Relaxed) == finished + 1;
    let ((mut ready, early, waited_frames), left) = {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        q.stamp(frame, started);
        // (So many at once, and no more: each takes some 9 us.)
        let mut out = q.drain_ready(frame, finished, 0, SHORT_FREES);
        if out.0.is_empty() && over {
            out = q.drain_ready(frame, finished, DRY_EARLY, DRY_EARLY);
        }
        HAS_WAITING.store(!q.entries.is_empty(), Release);
        (out, q.entries.len())
    };
    if ready.is_empty() {
        // (Nothing waits: the title has all of its pool, or soon.)
        if left == 0 && since >= DRY {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
        return true;
    }
    if early > 0 {
        IN_VAIN.store(finished + 1, Relaxed);
        // The pool hands out first what came last: that is to be the oldest.
        ready.reverse();
    }
    if !DRY_SAID.swap(true, Relaxed) {
        tracing::warn!(
            back = ready.len(),
            early,
            left,
            waited_ms = since.as_millis() as u64,
            "freed view slots: the title's pool had none left and got some of those that wait (said once)"
        );
    }
    finish_send(push, ready, early, waited_frames, &FREE_RETURNS);
    true
}

/// The slots that go back now, off the queue, and whether they are all that
/// may: a part of them ([`Queue::take_part`]), or every ready one where the
/// card's room is not known, with the switch off, or for the native trial's own
/// way.
fn take(q: &mut Queue, by: By, spent: Duration) -> ((Vec<u64>, u64, u64), bool) {
    let frame = crate::frame::current();
    let (started, finished) = (crate::host::started(), crate::host::finished());
    let whole = !spread() || crate::native_trials::options().slots;
    let Some(room) = crate::cardmem::room().1.filter(|_| !whole) else {
        return (q.take_ready(frame, started, finished), true);
    };
    let taken = q.take_part(by, room < MIN_ROOM, frame, started, finished, spent);
    if cfg!(feature = "bench") && q.ready(finished) > 0 {
        crate::turns::acted("slot-spread");
    }
    (taken, false)
}

/// Pushes slots whose wait is over (module comment), each after the
/// layer's hold on its host slot is ended; from [`defer`] and once a
/// submission (`Host::submit`). The holds are ended outside the queue's
/// lock: ending one takes the registry's lock and makes the host slot.
/// How many it pushed.
pub(crate) fn send() -> usize {
    let push = PUSH.load(Relaxed);
    if push == 0 || !HAS_WAITING.load(Acquire) {
        return 0;
    }
    let (mut sent, mut spent) = (0, Duration::ZERO);
    loop {
        let ((ready, early, waited_frames), whole) = {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if q.entries.is_empty() {
                HAS_WAITING.store(false, Release);
                return sent;
            }
            let out = take(&mut q, By::Submit, spent);
            if q.entries.is_empty() {
                HAS_WAITING.store(false, Release);
            }
            out
        };
        if ready.is_empty() {
            return sent;
        }
        sent += ready.len();
        let began = Instant::now();
        finish_send(push, ready, early, waited_frames, &SUBMIT_RETURNS);
        spent = began.elapsed();
        if whole {
            return sent;
        }
    }
}

/// All slots whose wait is over go back now, for a texture that found no
/// memory (`crate::oom`), which they hold: a texture is made once, and a long
/// call is better than one that stays missing. The caller may hold locks of the
/// layer's, as a rule that of a heap of views whose slot it makes. That lock
/// is not waited for ([`crate::descriptor::view_slot_returning_now`]): the slot
/// that needs it and those behind it go back their usual way. One caller at a
/// time. How many went.
pub(crate) fn send_for_memory() -> usize {
    let push = PUSH.load(Relaxed);
    if push == 0 || !HAS_WAITING.load(Acquire) {
        return 0;
    }
    // SAFETY: as in [`finish_send`].
    let push: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(push) };
    let (frame, started, finished) = (crate::frame::current(), crate::host::started(), crate::host::finished());
    let queue = || QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let mut sent = 0;
    loop {
        let Some(waited) = queue().next_ready(frame, started, finished) else {
            break;
        };
        let slot = waited.slot;
        let returning = || {
            if let Some(w) = WAITING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                w.remove(&slot);
            }
        };
        if !crate::descriptor::view_slot_returning_now(slot, returning) {
            queue().put_back(waited);
            break;
        }
        FRAME[PUSHED].fetch_add(1, Relaxed);
        FRAME[WAITED_FRAMES].fetch_add(frame.saturating_sub(waited.frame), Relaxed);
        push(slot);
        sent += 1;
    }
    sent
}

/// The slots that wait.
#[cfg(test)]
pub(crate) fn waiting_for_test() -> usize {
    QUEUE.lock().unwrap().entries.len()
}

struct Returns {
    batches: AtomicU64,
    count: AtomicU64,
    micros: AtomicU64,
    largest: AtomicU64,
    slowest: AtomicU64,
}

static SPLITS: AtomicU64 = AtomicU64::new(0);
static FREE_RETURNS: Returns = Returns::new();
static SUBMIT_RETURNS: Returns = Returns::new();

impl Returns {
    const fn new() -> Self {
        Self {
            batches: AtomicU64::new(0),
            count: AtomicU64::new(0),
            micros: AtomicU64::new(0),
            largest: AtomicU64::new(0),
            slowest: AtomicU64::new(0),
        }
    }

    fn record(&self, n: u64, us: u64) {
        self.batches.fetch_add(1, Relaxed);
        self.count.fetch_add(n, Relaxed);
        self.micros.fetch_add(us, Relaxed);
        self.largest.fetch_max(n, Relaxed);
        self.slowest.fetch_max(us, Relaxed);
    }
}

pub(crate) fn report() {
    for (caller, stats) in [("submit", &SUBMIT_RETURNS), ("free", &FREE_RETURNS)] {
        tracing::info!(
            caller,
            batches = stats.batches.load(Relaxed),
            returned = stats.count.load(Relaxed),
            return_us = stats.micros.load(Relaxed),
            peak_slots = stats.largest.swap(0, Relaxed),
            peak_us = stats.slowest.swap(0, Relaxed),
            splits = SPLITS.load(Relaxed),
            early = FRAME[EARLY].load(Relaxed),
            "view slot returns"
        );
    }
}

fn finish_send(push: usize, ready: Vec<u64>, early: u64, waited_frames: u64, stats: &Returns) {
    if waited_frames > 0 {
        FRAME[WAITED_FRAMES].fetch_add(waited_frames, Relaxed);
    }
    if early > 0 {
        FRAME[EARLY].fetch_add(early, Relaxed);
        if !EARLY_SAID.swap(true, Relaxed) {
            tracing::warn!(
                "freed view slots: the title's pool was empty and the card did not finish in time; the oldest go back \
                 before their lists have finished (said once; counted in the periodic line)"
            );
        }
    }
    if ready.is_empty() {
        return;
    }
    let n = ready.len() as u64;
    let started = (crate::native_trials::profile() || crate::native_trials::options().slots)
        .then(Instant::now);
    FRAME[PUSHED].fetch_add(n, Relaxed);
    if let Some(w) = WAITING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        for &slot in &ready {
            w.remove(&slot);
        }
    }
    // SAFETY: `desc_view_pool_free(slot)` as it was, for a slot the title
    // freed and nothing has taken since; a compare-and-exchange loop on the
    // pool's list, on any thread.
    let push: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(push) };
    for slot in ready {
        // Before the push: once the pool has the slot, a view written there
        // on another thread is made at once and must find no hold.
        crate::descriptor::view_slot_returning(slot);
        push(slot);
    }
    if let Some(at) = started {
        stats.record(n, at.elapsed().as_micros() as u64);
    }
}

/// Diagnostics: the host slot of the title slot at `handle` was made null;
/// `buffer`: it held a buffer view. Counted if the slot waits here; of
/// texture and other views, counted by `what` it showed (the texture's
/// description) for the periodic line, and the first [`SAID`] since the
/// start or the title's last frame reset ([`frame_reset`]) said with `how`
/// (who made it null). What it showed, if it was so counted.
#[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
pub(crate) fn nulled(
    handle: u64,
    buffer: bool,
    what: impl FnOnce() -> String,
    how: impl FnOnce() -> String,
) -> Option<String> {
    #[cfg(feature = "diagnostics")]
    if PUSH.load(Relaxed) != 0
        && WAITING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|w| w.contains(&handle))
    {
        FRAME[NULLED_WAITING + usize::from(buffer)].fetch_add(1, Relaxed);
        if !buffer {
            let what = what();
            if NULLED_SAID.fetch_add(1, Relaxed) < SAID {
                tracing::trace!(
                    "freed view slots: the host slot of {handle:#x} made null while the slot is held back: it showed \
                     {what}; {} (frame {})",
                    how(),
                    crate::frame::current()
                );
            }
            *NULLED_BY
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(Default::default)
                .entry(what.clone())
                .or_insert(0) += 1;
            return Some(what);
        }
    }
    None
}

/// The title's frame reset begins (`crate::dlss::resetting`): diagnostics
/// builds say the next [`SAID`] nulls of [`nulled`] again, those of what the
/// reset releases.
pub(crate) fn frame_reset() {
    #[cfg(feature = "diagnostics")]
    {
        NULLED_SAID.store(0, Relaxed);
        tracing::debug!(
            "freed view slots: the title's frame reset begins (frame {})",
            crate::frame::current()
        );
    }
}

/// The nulls [`nulled`] says at most, from the start and from each frame
/// reset.
#[cfg(feature = "diagnostics")]
const SAID: u64 = 200;
#[cfg(feature = "diagnostics")]
static NULLED_SAID: AtomicU64 = AtomicU64::new(0);
/// Since the last line: the nulls [`nulled`] counted of texture and other
/// views, by what the slot showed.
#[cfg(feature = "diagnostics")]
static NULLED_BY: Mutex<Option<std::collections::HashMap<String, u64>>> = Mutex::new(None);

/// The periodic line (diagnostics builds): per frame, the frees held back
/// and the slots pushed, how long they waited, those pushed early for an
/// empty pool (must be 0), and the host slots made null while they waited
/// ([`nulled`]), then those of texture and other views by what they showed.
pub(crate) fn line(frames: f64) {
    #[cfg(feature = "diagnostics")]
    {
        let c: [f64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed) as f64);
        let waiting = QUEUE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len();
        if c[DEFERRED] > 0.0 || waiting > 0 {
            tracing::debug!(
                "freed view slots per frame: {:.1} held back from the title's pool, {:.1} given back (after {:.1} frames \
                 on average), {:.2} given back early for an empty pool (expected 0); host slots made \
                 null while their slot was held back: of texture and other views {:.2} (expected 0), of buffer views \
                 {:.2}; now {waiting} wait, the most since the start {}",
                c[DEFERRED] / frames,
                c[PUSHED] / frames,
                if c[PUSHED] > 0.0 {
                    c[WAITED_FRAMES] / c[PUSHED]
                } else {
                    0.0
                },
                c[EARLY] / frames,
                c[NULLED_WAITING] / frames,
                c[NULLED_WAITING + 1] / frames,
                MOST.load(Relaxed),
            );
        }
        let by = NULLED_BY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_default();
        if !by.is_empty() {
            let mut by: Vec<(String, u64)> = by.into_iter().collect();
            by.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let kinds = by.len();
            let most: Vec<String> = by
                .iter()
                .take(16)
                .map(|(what, n)| format!("{n} of {what}"))
                .collect();
            tracing::debug!(
                "freed view slots: host slots of texture and other views made null while held back since the last \
                 line, by what they showed ({kinds} kinds, the 16 most): {}",
                most.join("; ")
            );
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = frames;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contended_memory_return_restores_the_original_fence_and_order() {
        if crate::host::test_card::apart_with(&[]) {
            return;
        }
        let mut q = Queue::new();
        for slot in 1..=3 {
            q.push(slot, 1);
        }
        assert!(q.next_ready(3, 7, 7).is_none());
        assert!(q.next_ready(4, 9, 8).is_none());
        let first = q.next_ready(4, 10, 9).unwrap();
        assert_eq!((first.slot, first.stamp), (1, 9));
        // A normal drain and a fresh free can intervene while the view lock is busy.
        assert_eq!(q.drain_ready(4, 9, 0, 1).0, [2]);
        q.push(4, 4);
        q.put_back(first);
        assert_eq!(q.stamped, 2);
        assert_eq!(q.take_ready(7, 12, 9).0, [1, 3]);
        assert!(q.next_ready(8, 15, 11).is_none());
        assert_eq!(q.next_ready(8, 15, 12).unwrap().slot, 4);
        assert_eq!(q.stamped, 0);
        assert!(q.entries.is_empty());
    }

    #[test]
    fn sliced_returns_catch_up_after_a_frame_and_keep_inflight_stamps() {
        let mut q = Queue::new();
        for n in 0..600 {
            q.push(n, 1);
        }
        assert!(q.take_ready(4, 17, 16).0.is_empty());
        q.push(600, 4);
        assert!(q.take_ready(7, 42, 16).0.is_empty());
        let limit = q.return_limit(7, Some(MIN_ROOM));
        let (first, early, waited) = q.drain_ready(7, 17, 0, limit);
        assert_eq!(first, (0..256).collect::<Vec<_>>());
        assert_eq!((early, waited), (0, 256 * 6));
        assert_eq!(q.split_at, Some(7));
        assert_eq!(q.stamped, 345);
        assert_eq!(q.return_limit(7, Some(MIN_ROOM)), 256);
        let next = q.return_limit(8, Some(MIN_ROOM));
        assert_eq!(next, usize::MAX);
        assert_eq!(
            q.drain_ready(8, 41, 0, next).0,
            (256..600).collect::<Vec<_>>()
        );
        assert_eq!(q.split_at, None);
        assert_eq!(q.entries.front().unwrap().stamp, 42);
        assert_eq!(q.take_ready(8, 80, 42).0, [600]);
        assert!(q.entries.is_empty());
    }

    #[test]
    fn sliced_returns_keep_the_carry_bounded_and_bypass_pressure() {
        let mut q = Queue::new();
        for i in 0..5000 {
            q.push(i, 2);
        }
        assert!(q.take_ready(5, 27, 16).0.is_empty());
        assert_eq!(q.return_limit(5, None), usize::MAX);
        assert_eq!(q.return_limit(5, Some(MIN_ROOM - 1)), usize::MAX);
        let limit = q.return_limit(5, Some(MIN_ROOM));
        assert_eq!(q.drain_ready(5, 27, 0, limit).0.len(), 5000 - MAX_CARRY);
        assert_eq!(q.entries.len(), MAX_CARRY);
        while q.entries.len() < LIMIT / 4 {
            q.push(5001, 5);
        }
        let limit = q.return_limit(5, Some(MIN_ROOM));
        assert_eq!(limit, usize::MAX);
        assert_eq!(q.drain_ready(5, 27, 0, limit).0.len(), MAX_CARRY);
        assert_eq!(q.stamped, 0);
        assert_eq!(q.split_at, None);
        assert!(q.take_ready(6, 28, 27).0.is_empty());
    }

    fn ref_take_ready(
        q: &mut VecDeque<Waiting>,
        frame: u64,
        started: u64,
        finished: u64,
        least: usize,
    ) -> (Vec<u64>, u64, u64) {
        if q.is_empty() {
            return (Vec::new(), 0, 0);
        }
        for w in q.iter_mut() {
            if w.stamp != 0 {
                continue;
            }
            if frame < w.frame.saturating_add(FRAMES) {
                break;
            }
            w.stamp = started.max(1);
        }
        let mut ready = Vec::new();
        let mut early = 0u64;
        let mut waited_frames = 0u64;
        while let Some(w) = q.front() {
            let over = ready.len() < least;
            if !over && (w.stamp == 0 || finished < w.stamp) {
                break;
            }
            early += u64::from(over && (w.stamp == 0 || finished < w.stamp));
            waited_frames += frame.saturating_sub(w.frame);
            ready.push(w.slot);
            q.pop_front();
        }
        (ready, early, waited_frames)
    }

    /// The same frees given to the way before ([`Queue::take_ready`]) and to
    /// the parts, step by step. `cost`: what giving one back takes.
    struct Both {
        cost: Duration,
        /// Frames after which the parts and the way before take turns.
        turn: Option<u64>,
        /// The frames in which the card has little room.
        short: fn(u64) -> bool,
        old: Queue,
        new: Queue,
        frame: u64,
        started: u64,
        back: [Vec<u64>; 2],
        /// The most that one call gave back before, and the most that all
        /// submissions of a frame give back now.
        most: [usize; 2],
        /// The most that the parts kept beyond the way before.
        kept: usize,
        /// The most that a frame's frees gave back, each way.
        freeing: [usize; 2],
        /// The most that one free gives back now.
        one: usize,
    }

    impl Both {
        fn new(cost: Duration) -> Self {
            let (old, new) = (Queue::new(), Queue::new());
            Both { cost, turn: None, short: |_| false, old, new, frame: 0, started: 1, back: Default::default(), most: [0; 2], kept: 0, freeing: [0; 2], one: 0 }
        }

        fn step(&mut self, old: Vec<u64>, new: Vec<u64>) {
            self.most[0] = self.most[0].max(old.len());
            let at = self.back[1].len();
            self.back[0].extend(old);
            self.back[1].extend(new);
            let [old, new] = &self.back;
            // None earlier than before, in the same order, none left out.
            assert!(new.len() <= old.len() && old[at..new.len()] == new[at..]);
            self.kept = self.kept.max(old.len() - new.len());
            assert!(self.kept <= CARRY);
        }

        fn part(&mut self, by: By, finished: u64, spent: Duration) -> Vec<u64> {
            let (frame, started) = (self.frame, self.started);
            if self.turn.is_some_and(|n| frame / n % 2 == 0) {
                return self.new.take_ready(frame, started, finished).0;
            }
            self.new.take_part(by, (self.short)(frame), frame, started, finished, spent).0
        }

        /// A frame in which the title frees `frees` slots, with four
        /// submissions; the card is two frames behind.
        fn frame(&mut self, frees: usize) {
            self.frame += 1;
            let mut freeing = [0; 2];
            for _ in 0..frees {
                let slot = self.new.entries.len() as u64 + self.back[1].len() as u64;
                self.old.push(slot, self.frame);
                self.new.push(slot, self.frame);
                let finished = self.started.saturating_sub(8);
                let old = self.old.take_ready(self.frame, self.started, finished).0;
                let new = self.part(By::Free, finished, Duration::ZERO);
                freeing = [freeing[0] + old.len(), freeing[1] + new.len()];
                self.one = self.one.max(new.len());
                self.step(old, new);
            }
            self.freeing = [0, 1].map(|i| self.freeing[i].max(freeing[i]));
            let mut sent = 0;
            for _ in 0..4 {
                let finished = self.started.saturating_sub(8);
                let old = self.old.take_ready(self.frame, self.started, finished).0;
                let (mut new, mut spent) = (Vec::new(), Duration::ZERO);
                loop {
                    let part = self.part(By::Submit, finished, spent);
                    if part.is_empty() {
                        break;
                    }
                    spent = self.cost * part.len() as u32;
                    new.extend(part);
                }
                sent += new.len();
                self.step(old, new);
                self.started += 1;
            }
            self.most[1] = self.most[1].max(sent);
        }

        fn frames(&mut self, n: usize, frees: usize) {
            (0..n).for_each(|_| self.frame(frees));
        }

        fn same_at_the_end(&self) {
            assert!(self.old.entries.is_empty() && self.new.entries.is_empty());
            assert_eq!(self.back[0], self.back[1]);
        }
    }

    #[test]
    fn a_burst_goes_back_in_parts_in_order_and_whole() {
        let mut b = Both::new(Duration::from_micros(9));
        b.frames(10, 40);
        assert_eq!(b.back[0].len(), b.back[1].len(), "an ordinary frame ends as before");
        b.frame(7000);
        b.frames(8, 40);
        assert!(b.most[0] >= 6900, "{:?}", b.most);
        // 63 ms before. Now a sixteenth, some 4 ms.
        assert!(b.most[1] <= 500, "{:?}", b.most);
        b.frames(80, 40);
        assert_eq!(b.back[0].len(), b.back[1].len(), "over in a second and a half");
        b.frames(8, 0);
        b.same_at_the_end();
    }

    /// The pool holds 327,680 and nobody asks whether it is dry. The parts
    /// keep no more than [`CARRY`] from it that were there before (checked
    /// at each step above), also where the title makes its views again twice,
    /// as at a frame reset, or frees as many as a driven run at every frame.
    #[test]
    fn no_burst_and_no_rate_keeps_more_than_the_carry_from_the_pool() {
        let mut b = Both::new(Duration::from_micros(9));
        for _ in 0..2 {
            b.frame(28_000);
            b.frames(120, 300);
        }
        assert!(b.kept > CARRY / 2, "{}", b.kept);
        b.frames(300, 2800);
        assert!(b.new.entries.len() <= b.old.entries.len() + CARRY, "no backlog of a rate");
        b.frames(200, 0);
        b.same_at_the_end();
        // And with any mix of them.
        let mut b = Both::new(Duration::from_micros(40));
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        for _ in 0..600 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            b.frame(match x % 16 {
                0 => (x >> 8) as usize % 12_000,
                1..=6 => (x >> 8) as usize % 900,
                _ => 0,
            });
        }
        b.frames(300, 0);
        b.same_at_the_end();
    }

    /// A street that goes six frames after another: the title's thread that
    /// frees the second does not pay for the first.
    #[test]
    fn a_second_burst_does_not_give_the_first_back_on_the_title_s_thread() {
        let mut b = Both::new(Duration::from_micros(9));
        b.frame(7000);
        b.frames(5, 0);
        b.freeing = [0; 2];
        b.frame(7000);
        // One for one it was all that was left of the first, some 5,500.
        assert!(b.freeing[1] <= 7000 / PART, "{:?}", b.freeing);
        b.frames(200, 100);
        b.frames(20, 0);
        b.same_at_the_end();
    }

    /// As in a lap by turns (`crate::turns`), a change in the middle of a
    /// burst both ways.
    #[test]
    fn the_two_ways_can_change_at_any_frame() {
        for turn in [1, 7, 32] {
            let mut b = Both::new(Duration::from_micros(9));
            b.turn = Some(turn);
            for n in 0..40 {
                b.frame(if n % 3 == 0 { 9000 } else { 0 });
                b.frames(12, 150);
            }
            b.frames(100, 0);
            b.same_at_the_end();
        }
    }

    /// The card's room falls below the least and comes back all along a fast
    /// drive. When it falls the waiting slots, some 7,000 at 1,000 a frame, do
    /// not go in one call: the submissions of a frame give back what 4 ms hold,
    /// and each free one.
    #[test]
    fn a_small_card_s_room_comes_and_goes_without_a_stand() {
        let ways: [fn(u64) -> bool; 3] = [|n| n / 30 % 2 == 1, |n| n / 120 % 2 == 1, |n| n / 600 % 2 == 1];
        for short in ways {
            for rate in [40, 100, 300, 600, 1000] {
                let mut b = Both::new(Duration::from_micros(9));
                b.short = short;
                b.frames(1800, rate);
                let (submissions, frees) = (b.most[1], b.freeing[1]);
                assert!(submissions <= CARRY / PART + CHUNK, "{rate}: {submissions}");
                assert!(frees <= rate, "{rate}: {frees}");
                assert_eq!(b.one, 1, "{rate}: one free");
                b.frames(200, 0);
                b.same_at_the_end();
            }
        }
        // And with a street of 7,000 every five seconds.
        let mut b = Both::new(Duration::from_micros(9));
        b.short = ways[1];
        for _ in 0..12 {
            b.frame(7000);
            b.frames(299, 40);
        }
        assert!(b.most[1] <= CARRY / PART + CHUNK && b.freeing[1] <= 40, "{:?} {:?}", b.most, b.freeing);
        b.frames(200, 0);
        b.same_at_the_end();
    }

    /// As many as may wait are 74 ms at 9 us each.
    #[test]
    fn what_waits_is_back_in_19_frames_of_4_ms_where_the_card_is_short() {
        let frames = |short, rate| {
            let mut b = Both::new(Duration::from_micros(9));
            b.short = short;
            b.frame(CARRY);
            // The card is two frames behind the three that they wait anyway.
            b.frames(4, rate);
            assert!(b.back[1].is_empty());
            let mut n = 0;
            while b.back[1].len() < CARRY {
                b.frame(rate);
                n += 1;
            }
            n
        };
        assert_eq!(frames(|_| true, 0), 19);
        // Sooner while the title goes on, whose frees help.
        assert!(frames(|_| true, 1000) < 10);
        // Where there is room it may take its time.
        assert!(frames(|_| false, 0) > 27);
    }

    /// Ordinary frees keep none waiting beyond a frame's worth there.
    #[test]
    fn a_rate_keeps_no_textures_where_the_card_is_short() {
        for (rate, with_room) in [(300, 800), (600, 4000), (1000, 6500)] {
            let mut b = Both::new(Duration::from_micros(9));
            b.short = |n| n > 600;
            b.frames(600, rate);
            let kept = |b: &Both| b.new.entries.len() - b.old.entries.len();
            assert!(kept(&b) > with_room, "{rate}: {}", kept(&b));
            b.frames(30, rate);
            assert!(kept(&b) <= rate, "{rate}: {}", kept(&b));
        }
    }

    #[test]
    fn what_is_above_the_carry_goes_at_once_with_the_frame_s_share_spent() {
        let mut q = Queue::new();
        let ms = Duration::from_millis;
        assert_eq!(q.allowed(By::Submit, false, 1, 3200, Duration::ZERO), CHUNK);
        (q.share.left, q.share.spent) = (0, ms(1));
        // Quick ones go on, in the time of a frame.
        assert_eq!(q.allowed(By::Submit, false, 1, 3000, Duration::ZERO), CHUNK);
        assert_eq!(q.allowed(By::Submit, false, 1, 3000, ms(1)), 0);
        assert_eq!(q.allowed(By::Submit, false, 1, CARRY + 5000, Duration::ZERO), 5000);
        assert_eq!(q.allowed(By::Free, false, 1, CARRY + 5000, Duration::ZERO), 5000);
        assert_eq!(q.allowed(By::Free, false, 1, 3000, Duration::ZERO), 1);
        q.share.frees = 0;
        assert_eq!(q.allowed(By::Free, false, 1, 3000, Duration::ZERO), 0);
        assert_eq!(q.allowed(By::Free, false, 1, CARRY + 5000, Duration::ZERO), 5000);
        // The next frame has a share of its own.
        assert_eq!(q.allowed(By::Submit, false, 2, 3200, ms(9)), CHUNK);
        assert_eq!((q.share.left, q.share.frees, q.share.spent), (200, 200, Duration::ZERO));
    }

    #[test]
    fn a_short_card_s_frame_has_more_time_and_more_frees() {
        let mut q = Queue::new();
        let ms = Duration::from_millis;
        assert_eq!(q.allowed(By::Free, true, 1, 3200, Duration::ZERO), 1);
        assert_eq!((q.share.left, q.share.frees), (200, 1024));
        // The share is given, and 2 ms are over.
        (q.share.left, q.share.frees, q.share.spent) = (0, 0, ms(2));
        assert_eq!(q.allowed(By::Submit, false, 1, 3000, Duration::ZERO), 0);
        assert_eq!(q.allowed(By::Submit, true, 1, 3000, Duration::ZERO), CHUNK);
        assert_eq!(q.allowed(By::Submit, true, 1, 3000, ms(2)), 0);
        assert_eq!(q.allowed(By::Free, true, 1, 3000, Duration::ZERO), 0);
        assert_eq!(q.allowed(By::Free, true, 1, CARRY + 5000, Duration::ZERO), 5000);
    }

    #[test]
    fn queue_stamp_cursor_matches_full_scan_and_early_returns() {
        let mut fast = Queue::new();
        let mut reference: VecDeque<Waiting> = VecDeque::new();
        let mut slot = 0x1000u64;
        let mut frame = 1u64;
        let mut started = 1u64;
        let mut finished = 0u64;

        let check_invariant = |q: &Queue, r: &VecDeque<Waiting>| {
            assert_eq!(q.entries.len(), r.len());
            assert!(q.stamped <= q.entries.len());
            for (i, (a, b)) in q.entries.iter().zip(r.iter()).enumerate() {
                assert_eq!((a.slot, a.frame, a.stamp), (b.slot, b.frame, b.stamp));
                if i < q.stamped {
                    assert_ne!(a.stamp, 0, "prefix index {i} must be stamped");
                } else {
                    assert_eq!(a.stamp, 0, "suffix index {i} must be unstamped");
                }
            }
        };

        // Steady-state frames with staggered submissions & finishes.
        for step in 0..400u64 {
            if step % 20 == 0 {
                frame += 1;
            }
            if step % 7 == 0 {
                started += 1;
            }
            if step % 11 == 0 && finished < started {
                finished += 1;
            }
            for _ in 0..5 {
                slot += 0x20;
                fast.push(slot, frame);
                reference.push_back(Waiting {
                    slot,
                    frame,
                    stamp: 0,
                });
                let got = fast.take_ready(frame, started, finished);
                let exp = ref_take_ready(&mut reference, frame, started, finished, 0);
                assert_eq!(got, exp);
                check_invariant(&fast, &reference);
            }
        }

        // Drain everything.
        frame += FRAMES + 1;
        started += 1;
        finished = started;
        let got = fast.take_ready(frame, started, finished);
        let exp = ref_take_ready(&mut reference, frame, started, finished, 0);
        assert_eq!(got, exp);
        assert!(fast.entries.is_empty());
        assert_eq!(fast.stamped, 0);

        // More than LIMIT, none stamped: however many wait, none goes of itself. Those asked for early go in
        // their order and must not underflow stamped.
        for _ in 0..=LIMIT + 10 {
            slot += 0x20;
            fast.push(slot, frame);
            reference.push_back(Waiting {
                slot,
                frame,
                stamp: 0,
            });
        }
        assert!(fast.take_ready(frame, started, finished).0.is_empty());
        assert_eq!(fast.entries.len(), LIMIT + 11);
        let got = fast.drain_ready(frame, finished, 11, 11);
        let exp = ref_take_ready(&mut reference, frame, started, finished, 11);
        assert_eq!(got, exp);
        assert_eq!((got.0.len(), got.1), (11, 11));
        assert_eq!(fast.stamped, 0);
        check_invariant(&fast, &reference);

        // The same with a mix of stamped (unfinished) and unstamped entries.
        frame += FRAMES;
        started += 10;
        let got = fast.take_ready(frame, started, finished);
        let exp = ref_take_ready(&mut reference, frame, started, finished, 0);
        assert_eq!(got, exp);
        assert!(got.0.is_empty());
        assert_eq!(fast.stamped, LIMIT);
        for _ in 0..5 {
            slot += 0x20;
            fast.push(slot, frame);
            reference.push_back(Waiting {
                slot,
                frame,
                stamp: 0,
            });
        }
        let got = fast.drain_ready(frame, finished, 5, usize::MAX);
        let exp = ref_take_ready(&mut reference, frame, started, finished, 5);
        assert_eq!(got, exp);
        assert_eq!(got.1, 5);
        assert_eq!(fast.stamped, LIMIT - 5);
        check_invariant(&fast, &reference);

        // Those whose wait is over are no early ones.
        let got = fast.drain_ready(frame, started, 5, 5);
        assert_eq!((got.0.len(), got.1), (5, 0));
    }

    #[test]
    #[ignore = "benchmark"]
    fn benchmark_slotfree_cursor_vs_full_scan() {
        use std::time::Instant;

        // Driven run: ~2,800 frees/frame x 3+ frames queued (~8,400 entries, first 2,800 stamped waiting on GPU finish).
        let mut fast = Queue::new();
        let mut old: VecDeque<Waiting> = VecDeque::new();
        for f in 1..=4u64 {
            for i in 0..2_800u64 {
                let s = (f << 20) + i * 32;
                fast.push(s, f);
                old.push_back(Waiting {
                    slot: s,
                    frame: f,
                    stamp: 0,
                });
            }
        }
        // Frame 4: frame-1 entries get stamped with stamp=10 (still in flight, finished=9).
        let _ = fast.take_ready(4, 10, 9);
        let _ = ref_take_ready(&mut old, 4, 10, 9, 0);

        let defers = 2_800u64;
        let t0 = Instant::now();
        for i in 0..defers {
            let s = (5u64 << 20) + i * 32;
            old.push_back(Waiting {
                slot: s,
                frame: 4,
                stamp: 0,
            });
            let (ready, _, _) = ref_take_ready(&mut old, 4, 10, 9, 0);
            std::hint::black_box(ready);
        }
        let old_dt = t0.elapsed();

        let t1 = Instant::now();
        for i in 0..defers {
            let s = (5u64 << 20) + i * 32;
            fast.push(s, 4);
            let (ready, _, _) = fast.take_ready(4, 10, 9);
            std::hint::black_box(ready);
        }
        let new_dt = t1.elapsed();

        eprintln!(
            "{defers} defers in one frame (2,800 stamped + 8,400 queued): old(O(N^2) rescan)={:.3} ms -> new(O(1) cursor)={:.3} ms, speedup={:.1}x",
            old_dt.as_secs_f64() * 1e3,
            new_dt.as_secs_f64() * 1e3,
            old_dt.as_secs_f64() / new_dt.as_secs_f64(),
        );
    }
}

// In an isolated process the callback stands in for the title's pool push.
// Keep the real queue, registry, descriptor heap and D3D12 clear.
#[cfg(test)]
mod burst_tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static RETURNED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    }

    extern "system" fn returned(handle: u64) -> u64 {
        RETURNED.with_borrow_mut(|v| v.push(handle));
        0
    }

    #[test]
    #[ignore = "isolated AMD D3D12 heap and slot pool, with JAXE_NATIVE_SLOTS=1 or JAXE_SLOT_SPREAD=0"]
    fn native_ready_burst_preserves_held_slots_and_fifo_order() {
        crate::native_trials::start();
        let split = std::env::var("JAXE_NATIVE_SLOTS").as_deref() == Ok("1");
        assert!(split || !spread(), "for the trial and for the way without parts");
        const N: usize = 2800;
        let heap = crate::descriptor::test_view_heap_records(N as u32);
        let host = heap.host().unwrap();
        assert!(jaxe_shader::emit::host_is_amd_vendor());
        let h = crate::host::host().unwrap();
        let backing = h.uav_buffer(crate::hostmem::Pool::Copies, 65536).unwrap();
        let handles: Vec<_> = (0..N).map(|i| heap.handle(i as u32).unwrap()).collect();
        let list = h.new_list().unwrap();
        list.note_gpu_work();
        list.close();
        h.execute(&[&list]);
        let fence = crate::host::finished();
        assert!(fence > 0);
        placed(returned as *const () as usize);
        RETURNED.with_borrow_mut(|v| v.reserve(N));
        let repeats = if std::env::var_os("SLOT_TEST_TIMING").is_some() {
            48
        } else {
            0
        };
        for size in [32, N] {
            for pass in 0..=repeats {
                RETURNED.with_borrow_mut(Vec::clear);
                for (i, &slot) in handles[..size].iter().enumerate() {
                    host.test_keep_returning_slot(i as u32, &backing);
                    defer(slot);
                }
                // A registry texture must also remain held until that exact slot returns.
                let held = (pass == 0)
                    .then(|| crate::texevents::hold_returning_test_slot(handles[size - 1]));
                {
                    // Advance just the queue's frame clock to stamp the batch.
                    // Production send() below observes a real completed fence.
                    let mut queue = QUEUE.lock().unwrap();
                    let f = crate::frame::current();
                    assert!(queue.take_ready(f + 2, fence, fence).0.is_empty());
                    assert_eq!(queue.stamped, 0);
                    assert!(
                        queue
                            .take_ready(f + 3, fence, fence - 1)
                            .0
                            .is_empty()
                    );
                    assert_eq!(queue.stamped, size);
                }
                crate::cardmem::set_room(Some(1024 << 20));
                let mut total = 0u128;
                let mut peak = 0;
                let mut sent = 0;
                let mut calls = 0;
                while sent < size {
                    let begin = Instant::now();
                    send();
                    let ns = begin.elapsed().as_nanos();
                    total += ns;
                    peak = peak.max(ns);
                    calls += 1;
                    let n = RETURNED.with_borrow(Vec::len) - sent;
                    assert_eq!(n, (size - sent).min(if split { 256 } else { usize::MAX }));
                    sent += n;
                    assert_eq!(HAS_WAITING.load(Acquire), sent < size);
                    if pass == 0 {
                        assert!(!waits(handles[sent - 1]));
                        assert!(!host.keeps((sent - 1) as u32));
                        assert_eq!(held.as_ref().unwrap().upgrade().is_some(), sent < size);
                        if sent < size {
                            assert!(host.keeps(sent as u32));
                            assert!(waits(handles[sent]));
                        }
                    }
                }
                assert_eq!(QUEUE.lock().unwrap().stamped, 0);
                assert!(QUEUE.lock().unwrap().entries.is_empty());
                assert_eq!(FRAME[EARLY].load(Relaxed), 0);
                RETURNED.with_borrow(|v| assert_eq!(&v[..], &handles[..size]));
                assert!((0..size as u32).all(|i| !host.keeps(i)));
                if pass != 0 {
                    eprintln!(
                        "burst size={size} pass={pass} calls={calls} peak_ns={peak} total_ns={total}"
                    );
                }
            }
        }
        assert_eq!(
            SPLITS.load(Relaxed),
            if split { 10 * (repeats + 1) } else { 0 }
        );
        if crate::native_trials::profile() || split {
            assert_eq!(
                SUBMIT_RETURNS.count.load(Relaxed),
                (repeats + 1) * (32 + N as u64)
            );
            assert_eq!(
                SUBMIT_RETURNS.largest.load(Relaxed),
                if split { 256 } else { N as u64 }
            );
            assert_eq!(FREE_RETURNS.count.load(Relaxed), 0);
        }
        // SAFETY: the isolated test still owns the live device.
        unsafe { h.device.GetDeviceRemovedReason() }.unwrap();
        assert_eq!(h.log_messages(), None);
    }
}

/// The way from the title's free to the title's pool, in a process of its own:
/// a function that takes 9 us stands in for the push.
#[cfg(test)]
mod pool_tests {
    use super::*;
    use crate::host::test_card::{apart, apart_with};

    static POOL: Mutex<Vec<u64>> = Mutex::new(Vec::new());

    extern "system" fn returned(handle: u64) -> u64 {
        let until = Instant::now() + Duration::from_micros(9);
        while Instant::now() < until {
            std::hint::spin_loop();
        }
        POOL.lock().unwrap().push(handle);
        0
    }

    fn pool() -> Vec<u64> {
        POOL.lock().unwrap().clone()
    }

    fn records(n: usize) -> Vec<u64> {
        let at = Box::leak(vec![[0u64; 4]; n].into_boxed_slice()).as_ptr() as u64;
        (0..n as u64).map(|i| at + i * 32).collect()
    }

    /// The title frees all of `slots`, and the lists that may name them run.
    fn free(slots: &[u64]) {
        placed(returned as *const () as usize);
        for &slot in slots {
            defer(slot);
        }
        crate::frame::pass_for_test(FRAMES);
        let last = crate::host::test_started();
        assert_eq!(send(), 0, "a list that may name them runs");
        assert!(pool().is_empty());
        crate::host::test_finished(last);
    }

    /// How many each frame gives back until all are.
    fn frames(slots: &[u64]) -> Vec<usize> {
        let mut each = Vec::new();
        while pool().len() < slots.len() {
            // (A second submission finds the frame's share given.)
            each.push(send() + send());
            crate::frame::pass_for_test(1);
            assert!(each.len() < 1000, "{each:?}");
        }
        assert_eq!(pool(), slots, "each once, the oldest first");
        assert!(QUEUE.lock().unwrap().entries.is_empty());
        assert_eq!(send(), 0);
        each
    }

    #[test]
    fn a_street_s_slots_go_back_over_many_frames() {
        if apart() {
            return;
        }
        crate::cardmem::set_room(Some(4 << 30));
        let slots = records(6000);
        free(&slots);
        let each = frames(&slots);
        // 6,000 of 9 us are 54 ms. A sixteenth of them, or what 2 ms hold.
        assert!(each[0] <= 6000 / PART + 2 * CHUNK, "{each:?}");
        assert!(each.iter().max() == Some(&each[0]) && each.len() < 100, "{each:?}");
    }

    /// The way back from the default.
    #[test]
    fn with_the_switch_off_all_go_back_in_one_call() {
        if apart_with(&[("JAXE_SLOT_SPREAD", "0")]) {
            return;
        }
        assert!(!spread());
        crate::cardmem::set_room(Some(4 << 30));
        let slots = records(6000);
        free(&slots);
        assert_eq!(frames(&slots), [6000]);
    }

    #[test]
    fn all_go_back_in_one_call_where_the_room_is_not_known() {
        if apart() {
            return;
        }
        let slots = records(6000);
        crate::cardmem::set_room(None);
        free(&slots);
        assert_eq!(frames(&slots), [6000]);
    }

    /// A fast drive that frees 800 slots a frame, with four submissions each,
    /// and the card two frames behind. The most that one free, all frees of a
    /// frame and all submissions of a frame gave back.
    fn drive(slots: &mut std::slice::Iter<u64>, frames: usize) -> [usize; 3] {
        let count = || POOL.lock().unwrap().len();
        let mut most = [0; 3];
        for _ in 0..frames {
            let began = count();
            for &slot in slots.by_ref().take(800) {
                let before = count();
                defer(slot);
                most[0] = most[0].max(count() - before);
            }
            let freed = count();
            for _ in 0..4 {
                send();
                crate::host::test_finished(crate::host::test_started().saturating_sub(8));
            }
            most = [most[0], most[1].max(freed - began), most[2].max(count() - freed)];
            crate::frame::pass_for_test(1);
        }
        most
    }

    /// A small card's room falls below the least in a fast drive. The title's
    /// thread that frees the next slot does not give all back that wait, over
    /// 30 ms, and still they are gone a moment later.
    #[test]
    fn a_card_that_becomes_short_in_a_fast_drive_does_not_stand() {
        if apart() {
            return;
        }
        placed(returned as *const () as usize);
        crate::cardmem::set_room(Some(4 << 30));
        let slots = records(160 * 800);
        let mut next = slots.iter();
        drive(&mut next, 60);
        let waiting = || QUEUE.lock().unwrap().entries.len();
        // Five frames' frees wait for the card in any case.
        let before = waiting();
        assert!(before > 5 * 800 + 3000, "{before}");
        crate::cardmem::set_room(Some(MIN_ROOM - (1 << 20)));
        let [one, frees, submissions] = drive(&mut next, 100);
        assert!(one <= 1, "one free gave back {one} of {before}");
        assert!(frees <= 800 && submissions <= CARRY / PART + CHUNK, "{frees} {submissions}");
        let after = waiting();
        assert!(after <= 6 * 800, "{after}");
        crate::host::test_finished(crate::host::test_started());
        crate::frame::pass_for_test(FRAMES);
        send();
        crate::host::test_finished(crate::host::test_started());
        frames(&slots);
    }

    /// More slots than are worth a word, on a card of any maker, while the
    /// lists that may name them run: a place is not loaded before the card is
    /// done with the one before. None goes back, and all do once it is.
    #[test]
    fn however_many_wait_none_goes_back_before_its_lists_have_finished() {
        for amd in [false, true] {
            if apart_with(&[("SLOT_TEST_AMD", if amd { "1" } else { "0" })]) {
                continue;
            }
            jaxe_shader::emit::set_host_amd(std::env::var("SLOT_TEST_AMD").unwrap() == "1");
            placed(returned as *const () as usize);
            crate::cardmem::set_room(Some(4 << 30));
            let slots = records(LIMIT + 100);
            let (before, after) = slots.split_at(LIMIT + 50);
            before.iter().for_each(|&slot| defer(slot));
            assert_eq!((send(), pool().len()), (0, 0), "before a frame has passed");
            crate::frame::pass_for_test(FRAMES);
            let running = crate::host::test_started();
            after.iter().for_each(|&slot| defer(slot));
            assert_eq!((send(), pool().len()), (0, 0), "while their lists run");
            crate::frame::pass_for_test(FRAMES);
            crate::host::test_finished(running);
            let back = send();
            assert!(back >= before.len() - CARRY && back < before.len(), "{back}");
            assert_eq!(FRAME[EARLY].load(Relaxed), 0);
            return;
        }
    }

    /// The title's taking of a slot as it was: the one that came last, 0 where the pool is empty.
    extern "system" fn take(out: *mut u64) -> u64 {
        let mut pool = POOL.lock().unwrap();
        let slot = pool.pop().unwrap_or(0);
        // SAFETY: the caller's word.
        unsafe { out.write(slot) };
        slot ^ 1
    }

    /// The slot the title gets, and how long it stood for it.
    fn taking() -> (u64, Duration) {
        let (mut slot, began) = (7, Instant::now());
        // SAFETY: a word of our own, and the function above.
        let head = unsafe { taken(&mut slot, take) };
        assert_eq!(head, slot ^ 1, "the title's answer to this very try");
        (slot, began.elapsed())
    }

    #[test]
    fn an_empty_pool_gets_the_waiting_slots_as_the_card_finishes() {
        if apart() {
            return;
        }
        crate::cardmem::set_room(Some(4 << 30));
        let slots = records(3000);
        free(&slots[..2000]);
        // (Ready, and kept back for the frames to come.)
        assert_eq!(taking().0, slots[SHORT_FREES - 1], "at once");
        assert_eq!(pool(), slots[..SHORT_FREES - 1], "a part of them");
        while QUEUE.lock().unwrap().entries.len() > 0 {
            POOL.lock().unwrap().clear();
            taking();
        }
        POOL.lock().unwrap().clear();
        // The card runs what may name the rest for a while yet.
        slots[2000..].iter().for_each(|&slot| defer(slot));
        crate::frame::pass_for_test(FRAMES);
        let running = crate::host::test_started();
        assert_eq!(send(), 0);
        let card = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            assert!(pool().is_empty(), "one went early");
            crate::host::test_finished(running);
        });
        let (slot, stood) = taking();
        assert!(slot == slots[2999] && stood < DRY, "{stood:?}");
        card.join().unwrap();
        assert_eq!(FRAME[EARLY].load(Relaxed), 0);
    }

    #[test]
    fn a_card_that_does_not_finish_costs_an_empty_pool_one_wait_and_no_crash() {
        if apart() {
            return;
        }
        placed(returned as *const () as usize);
        crate::cardmem::set_room(Some(4 << 30));
        let slots = records(200);
        slots.iter().for_each(|&slot| defer(slot));
        let early = || FRAME[EARLY].load(Relaxed) as usize;
        let (slot, stood) = taking();
        assert!(slot == slots[0] && stood >= DRY, "{stood:?}");
        assert_eq!((early(), pool().len()), (DRY_EARLY, DRY_EARLY - 1), "no more than the next ones need");
        let rest: Vec<_> = slots[1..].iter().map(|_| taking()).collect();
        assert!(rest.iter().map(|t| t.0).eq(slots[1..].iter().copied()), "the oldest first, each once");
        assert!(rest.iter().map(|t| t.1).sum::<Duration>() < DRY, "and no other wait");
        assert_eq!(early(), slots.len());
        // Nothing waits any more: the title's own answer.
        assert_eq!(taking().0, 0);
        // The card has finished something: it is waited for again, and what is ready goes alone.
        defer(slots[0]);
        crate::frame::pass_for_test(FRAMES);
        send();
        defer(slots[1]);
        crate::host::test_finished(crate::host::test_started());
        assert_eq!((taking().0, pool().len(), early()), (slots[0], 0, slots.len()));
        assert!(taking().1 >= DRY);
        // Nothing has finished since that wait in vain. What is ready all the same goes, and no other with it.
        let before = early();
        defer(slots[2]);
        crate::frame::pass_for_test(FRAMES - 1);
        defer(slots[3]);
        crate::frame::pass_for_test(1);
        assert_eq!((taking().0, early()), (slots[2], before));
    }

    /// The slots of a heap that goes while they wait for their turn: each
    /// goes back to the pool once, and the heap that lies there next keeps
    /// what it shows.
    #[test]
    fn a_heap_released_between_two_parts_is_not_touched_again() {
        if apart() {
            return;
        }
        const N: u32 = 3000;
        crate::cardmem::set_room(Some(4 << 30));
        let heaps = crate::descriptor::test_view_heaps_in_one_place(N);
        let heap = heaps();
        let slots: Vec<_> = (0..N).map(|i| heap.handle(i).unwrap()).collect();
        free(&slots);
        let first = send();
        assert!(first > 0 && first < N as usize, "{first}");
        drop(heap);
        crate::frame::pass_for_test(1);
        // While there is none.
        let second = first + send();
        assert!(second > first && second < N as usize);
        crate::frame::pass_for_test(1);
        let next = heaps();
        let host = next.host().unwrap();
        frames(&slots);
        assert!((0..N).all(|i| !host.keeps(i)));
    }
}
