//! Who waits for whom in a frame that is a little long (`JAXE_FRAME_TRACE=<ms>`, as
//! [`crate::frame_trace::tail`]; nothing otherwise).
//!
//! A long frame of the title's can have no thread at work and a card with nothing to do: its
//! threads wait for one another, and the one that all wait for is not among those of the frame. So
//! here a wait is noted on its own path, by the thread that waits:
//!
//! - the title's calls into Windows that wait. They pass through `jaxe_hle`'s functions only with
//!   the switch on; else the title is bound to Windows' own;
//! - the layer's own waits, where they are noted anyway ([`crate::stall::doing`]), and those at
//!   its queue of submissions, at the title's fences, frame events and presents.
//!
//! Every wait of a thread of the frame is summed up, so that what is left of its time with neither
//! a wait nor work is known too. One of [`LONG_US`] and more, of any thread, is kept with what
//! ended it: who releases an object looks whether somebody waits for it ([`releasing`]) and leaves
//! its name there. A thread of the frame leaves the places in the title it waited at.
//!
//! At a long frame's end the presenting thread takes the waits of that time, and the trace's
//! writer tells the longest of each of the frame's threads, and the way back from the present: the
//! presenting thread ran until its last wait ended, the thread that ended it ran until its own
//! last wait ended, and so on to the frame's beginning ([`path`]). What stands there as run may
//! hold waits shorter than [`LONG_US`]. What it had done by then is told of each ([`runs`]).
//!
//! No wait is changed, begun sooner or ended later but by the noting itself: two readings of the
//! clock and two short locks a wait, one more lock a release that somebody waits for, some hundred
//! nanoseconds. A thread's stack is walked (some microseconds) only after a long wait of the
//! frame's threads, and by who ends one.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

use crate::freeze::KEYS;
use crate::host::now_us;
use crate::stall::Doing;

mod runs;
pub(crate) mod workers;
pub(crate) use runs::{Counts, Ran, command, dispatched, reads};
pub use runs::{Records, beside_so_far, count_beside, phase, polled, polls_ns, records, workers_by};
pub use workers::job_workers_by;

/// What a thread waits in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    /// A wait of the title's for one object (an event, a semaphore, a thread) or for several.
    Object,
    Objects,
    Sleep,
    Condition,
    CriticalSection,
    Lock,
    Address,
    /// The title's wait for the card, at a fence's memory.
    Fence,
    FrameEvent,
    /// Windows' present, or what comes before it: the last one's end, or that the swap chain has room.
    Present,
    /// The engine's own hold before a present, for a display that follows the frames.
    Pacing,
    /// Until the layer's thread that submits has done all the title gave it, or has room again.
    Submissions,
    /// That thread, with nothing to do.
    Given,
    /// Of the layer: [`Doing`].
    Idle,
    GuardsLock,
    JournalLock,
    Reading,
    /// A thread that touched title memory while its mapping changed, until that was over.
    MappingGap,
    Change,
    Card,
    Line,
    Refresh,
    Pipeline,
    Readback,
    Save,
    File,
    Upscaler,
    SwapChain,
    TitleMemory,
    HostMemory,
    Texture,
    DriverSleep,
    /// For the table of streamed geometry (`crate::pieces`) and for that of streamed memory
    /// (`crate::pager`), which the title's loading threads hold too.
    GeometryTable,
    StreamedMemory,
}

impl Kind {
    /// In their order.
    const ALL: [Kind; 34] = [
        Kind::Object, Kind::Objects, Kind::Sleep, Kind::Condition, Kind::CriticalSection, Kind::Lock,
        Kind::Address, Kind::Fence, Kind::FrameEvent, Kind::Present, Kind::Pacing, Kind::Submissions,
        Kind::Given, Kind::Idle, Kind::GuardsLock, Kind::JournalLock, Kind::Reading, Kind::MappingGap, Kind::Change,
        Kind::Card, Kind::Line, Kind::Refresh, Kind::Pipeline, Kind::Readback, Kind::Save,
        Kind::File, Kind::Upscaler, Kind::SwapChain, Kind::TitleMemory, Kind::HostMemory,
        Kind::Texture, Kind::DriverSleep, Kind::GeometryTable, Kind::StreamedMemory,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Object => "object",
            Kind::Objects => "objects",
            Kind::Sleep => "sleep",
            Kind::Condition => "condition",
            Kind::CriticalSection => "critical_section",
            Kind::Lock => "lock",
            Kind::Address => "address",
            Kind::Fence => "fence",
            Kind::FrameEvent => "frame_event",
            Kind::Present => "present",
            Kind::Pacing => "pacing",
            Kind::Submissions => "submissions",
            Kind::Given => "nothing_given",
            Kind::Idle => "idle",
            Kind::GuardsLock => "guards_lock",
            Kind::JournalLock => "journal_lock",
            Kind::Reading => "reading_in_place",
            Kind::MappingGap => "mapping_gap",
            Kind::Change => "mapping_change",
            Kind::Card => "card",
            Kind::Line => "flights",
            Kind::Refresh => "refresh_jobs",
            Kind::Pipeline => "pipeline",
            Kind::Readback => "readback",
            Kind::Save => "save",
            Kind::File => "file",
            Kind::Upscaler => "upscaler",
            Kind::SwapChain => "swap_chain",
            Kind::TitleMemory => "title_memory",
            Kind::HostMemory => "host_memory",
            Kind::Texture => "texture",
            Kind::DriverSleep => "driver_sleep",
            Kind::GeometryTable => "geometry_table",
            Kind::StreamedMemory => "streamed_memory",
        }
    }

    /// Of what a thread of the layer notes; none for what is work.
    fn of(doing: Doing) -> Option<Kind> {
        Some(match doing {
            Doing::Nothing | Doing::Handler | Doing::PipelineMake | Doing::StorageRead => return None,
            Doing::RelayReadback | Doing::RelayDeviceCheck => return None,
            Doing::Idle => Kind::Idle,
            Doing::GuardsLock => Kind::GuardsLock,
            Doing::JournalLock => Kind::JournalLock,
            Doing::ReadingWait => Kind::Reading,
            Doing::GapWait => Kind::MappingGap,
            Doing::ChangeWait => Kind::Change,
            Doing::CardWait => Kind::Card,
            Doing::LineWait => Kind::Line,
            Doing::WideWait => Kind::Refresh,
            Doing::PipelineWait => Kind::Pipeline,
            Doing::ReadbackWait => Kind::Readback,
            Doing::Save => Kind::Save,
            Doing::File => Kind::File,
            Doing::Upscaler => Kind::Upscaler,
            Doing::SwapChain => Kind::SwapChain,
            Doing::TitleMemory => Kind::TitleMemory,
            Doing::HostMemory => Kind::HostMemory,
            Doing::TextureWait => Kind::Texture,
            Doing::DriverSleep => Kind::DriverSleep,
        })
    }
}

/// A wait from here on is kept by itself.
pub(crate) const LONG_US: u64 = 1_000;
/// So many are kept: of some thirty threads that wait three times a frame, those of forty frames.
const KEPT: usize = 4096;
/// Places in the title told of a thread, from the innermost.
pub(crate) const PLACES: usize = 6;
/// Two sleeps from one place this close are one loop.
const LOOP_US: u64 = 200;

static ON: AtomicBool = AtomicBool::new(false);

/// Whether waits are noted.
#[inline]
pub fn on() -> bool {
    ON.load(Relaxed)
}

/// Whether the environment asks for it: read before the title is bound to its functions, which
/// are the layer's from then on.
pub fn wanted() -> bool {
    let wanted = crate::frame_trace::from_asked(std::env::var("JAXE_FRAME_TRACE").ok().as_deref());
    if wanted {
        ON.store(true, Relaxed);
    }
    wanted
}

/// Where the title's image lies, and its size: its places are told as offsets.
static TITLE: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

pub fn title_at(base: usize, size: usize) {
    TITLE[1].store(size, Relaxed);
    TITLE[0].store(base, Relaxed);
}

/// Where it was said to be: its base, 0 not yet, and its size.
#[doc(hidden)]
pub fn title() -> [usize; 2] {
    TITLE.each_ref().map(|n| n.load(Relaxed))
}

pub(crate) fn in_title(address: usize) -> Option<u32> {
    let [base, size] = title();
    let offset = address.checked_sub(base).filter(|_| base != 0)?;
    (offset < size).then_some(offset as u32)
}

/// One wait that was long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wait {
    pub(crate) thread: u32,
    pub(crate) kind: Kind,
    pub(crate) begin: u64,
    pub(crate) end: u64,
    /// The thread that ended it and when; 0: not known.
    pub(crate) by: u32,
    pub(crate) by_at: u64,
    /// Offsets in the title, 0 where there are no more.
    pub(crate) places: [u32; PLACES],
    pub(crate) by_places: [u32; PLACES],
    pub(crate) timed_out: bool,
    /// What the thread that ended it had done since its own last one.
    pub(crate) by_ran: Option<Ran>,
}

static WAITS: Mutex<VecDeque<Wait>> = Mutex::new(VecDeque::new());

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// An object, address or queue somebody waits for ([`KEYED`]).
#[derive(Default)]
struct Awaited {
    waiting: u32,
    /// A thread of the frame is among them.
    frame: bool,
    /// Since the first of them.
    since: u64,
    by: u32,
    by_at: u64,
    by_places: [u32; PLACES],
    by_ran: Option<Ran>,
}

/// By key, one each: a second key in the same place has no name for who ends its waits.
struct Place {
    key: AtomicUsize,
    held: Mutex<Awaited>,
}

const KEYS_MOST: usize = 2048;
static KEYED: [Place; KEYS_MOST] = [const {
    Place {
        key: AtomicUsize::new(0),
        held: Mutex::new(Awaited { waiting: 0, frame: false, since: 0, by: 0, by_at: 0, by_places: [0; PLACES], by_ran: None }),
    }
}; KEYS_MOST];

fn place_of(key: usize) -> &'static Place {
    // (Handles are multiples of four, addresses of eight.)
    &KEYED[(key >> 2 ^ key >> 13) % KEYS_MOST]
}

/// Per part of the frame: the microseconds its thread has waited so far, and the wait it is in
/// (when it began, 0 none, and its [`Kind`]).
static WAITED: [AtomicU64; KEYS] = [const { AtomicU64::new(0) }; KEYS];
static OPEN: [(AtomicU64, AtomicU32); KEYS] = [const { (AtomicU64::new(0), AtomicU32::new(0)) }; KEYS];

thread_local! {
    /// This thread is in a wait that is noted: one inside it is part of it.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    /// The loop of sleeps it is in: the place, since when what is not kept yet, until when.
    static LOOP: Cell<(u32, u64, u64)> = const { Cell::new((0, 0, 0)) };
}

fn me() -> u32 {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// The places in the title on this thread's stack. (The layer's own frames above them are left out.)
fn places() -> [u32; PLACES] {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    let (mut frames, mut out) = ([std::ptr::null_mut(); 24], [0; PLACES]);
    // SAFETY: fills at most so many return addresses.
    let n = unsafe { RtlCaptureStackBackTrace(1, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) };
    let of_title = frames[..usize::from(n)].iter().filter_map(|&f| in_title(f as usize));
    for (to, at) in out.iter_mut().zip(of_title) {
        *to = at;
    }
    out
}

/// A wait under way, noted when this is dropped.
#[must_use]
pub struct Waiting(Option<Begun>);

struct Begun {
    kind: Kind,
    key: usize,
    /// Its key's place is its own.
    keyed: bool,
    role: Option<usize>,
    at: u64,
    timed_out: bool,
}

impl Waiting {
    /// Nothing is noted.
    pub(crate) fn none() -> Self {
        Waiting(None)
    }

    /// It ended because its time was up.
    pub fn timed_out(&mut self, was: bool) {
        if let Some(b) = &mut self.0 {
            b.timed_out = was;
        }
    }
}

/// This thread waits in `kind` from now on, for `key` where that has one (not 0): the handle or
/// address that [`releasing`] is told.
#[inline]
pub fn waits(kind: Kind, key: usize) -> Waiting {
    if on() { begin(kind, key) } else { Waiting(None) }
}

fn begin(kind: Kind, key: usize) -> Waiting {
    if INSIDE.try_with(|i| i.replace(true)).unwrap_or(true) {
        return Waiting(None);
    }
    workers::begins(kind, key);
    let role = crate::freeze::role_of(me());
    let at = now_us();
    let keyed = key != 0 && {
        let place = place_of(key);
        let mut held = held(&place.held);
        let mine = held.waiting == 0 || place.key.load(Relaxed) == key;
        if mine {
            if held.waiting == 0 {
                *held = Awaited { since: at, ..Awaited::default() };
                place.key.store(key, Relaxed);
            }
            held.waiting += 1;
            held.frame |= role.is_some();
        }
        mine
    };
    if let Some(role) = role {
        OPEN[role].1.store(kind as u32, Relaxed);
        OPEN[role].0.store(at.max(1), Relaxed);
    }
    Waiting(Some(Begun { kind, key, keyed, role, at, timed_out: false }))
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let Some(b) = self.0.take() else { return };
        use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
        // The title may ask for the error of the call this stood around.
        // SAFETY: a plain query of this thread's own state.
        let error = unsafe { GetLastError() };
        let end = now_us();
        let (mut by, mut by_at, mut by_places, mut by_ran) = (0, 0, [0; PLACES], None);
        if b.keyed {
            let place = place_of(b.key);
            let mut held = held(&place.held);
            // (Of several that wait a release may have woken another one: this one's time ran out.)
            if held.by_at >= b.at && !b.timed_out {
                (by, by_at, by_places, by_ran) = (held.by, held.by_at, held.by_places, held.by_ran);
            }
            held.waiting -= 1;
            if held.waiting == 0 {
                place.key.store(0, Relaxed);
            }
        }
        let us = end.saturating_sub(b.at);
        if let Some(role) = b.role {
            OPEN[role].0.store(0, Relaxed);
            WAITED[role].fetch_add(us, Relaxed);
        }
        if us >= LONG_US {
            let places = if b.role.is_some() { places() } else { [0; PLACES] };
            keep(Wait {
                thread: me(),
                kind: b.kind,
                begin: b.at,
                end,
                by,
                by_at,
                places,
                by_places,
                timed_out: b.timed_out,
                by_ran,
            });
        }
        runs::waited(us, us >= LONG_US);
        let _ = INSIDE.try_with(|i| i.set(false));
        // SAFETY: as above.
        unsafe { SetLastError(error) };
    }
}

fn keep(wait: Wait) {
    let mut all = held(&WAITS);
    if all.len() == KEPT {
        all.pop_front();
    }
    all.push_back(wait);
}

/// The kinds and enders of the waits of `thread` that were long, as they ended. For the tests of
/// what notes them.
#[doc(hidden)]
pub fn long_ones(thread: u32) -> Vec<(Kind, u32)> {
    held(&WAITS).iter().filter(|w| w.thread == thread).map(|w| (w.kind, w.by)).collect()
}

/// This thread is about to end waits for `key` (a handle or an address). Called ahead of what
/// ends them: who waits may go on at once.
#[inline]
pub fn releasing(key: usize) {
    if on() && key != 0 && place_of(key).key.load(Relaxed) == key {
        ends(key);
    }
}

#[cold]
fn ends(key: usize) {
    let place = place_of(key);
    let at = now_us();
    let (long, frame) = {
        let held = held(&place.held);
        (at.saturating_sub(held.since) >= LONG_US, held.frame)
    };
    // (Walked and read with nothing locked.)
    let places = if long && frame { places() } else { [0; PLACES] };
    let ran = if long { runs::so_far() } else { None };
    let mut held = held(&place.held);
    if place.key.load(Relaxed) == key {
        (held.by, held.by_at, held.by_places, held.by_ran) = (me(), at, places, ran);
    }
}

/// A lock whose waits are noted with who had it ([`lock`]).
pub(crate) struct Held<T: 'static> {
    // (In this order: who waits is told before the lock is free.)
    told: Told,
    guard: MutexGuard<'static, T>,
}

struct Told {
    key: usize,
    /// Where it stands that this thread has the lock ([`locks_held`]).
    has: Option<&'static AtomicU64>,
}

impl Told {
    fn new(kind: Kind, key: usize) -> Self {
        let has = on().then(|| LOCKS.iter().position(|&k| k == kind)).flatten().map(|at| &HAVE[at]);
        if let Some(has) = has {
            static TIMES: AtomicU32 = AtomicU32::new(0);
            let time = TIMES.fetch_add(1, Relaxed);
            has.store(u64::from(time) << 32 | u64::from(me()), Relaxed);
        }
        Told { key, has }
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        if let Some(has) = self.has {
            has.store(0, Relaxed);
        }
        releasing(self.key);
    }
}

/// The engine's locks that the title's threads need: who has each is told ([`locks_held`]).
pub(crate) const LOCKS: [Kind; 4] = [Kind::GuardsLock, Kind::JournalLock, Kind::GeometryTable, Kind::StreamedMemory];
static HAVE: [AtomicU64; LOCKS.len()] = [const { AtomicU64::new(0) }; LOCKS.len()];

/// Who has each of [`LOCKS`] now: the thread in the lower half, and above it a number that is
/// another one each time the lock is taken. 0: nobody.
pub(crate) fn locks_held() -> [u64; LOCKS.len()] {
    HAVE.each_ref().map(|h| h.load(Relaxed))
}

/// `lock` taken. A wait for it is noted as `kind`; one that is free is taken with one try, as a
/// `Mutex` does it.
pub(crate) fn lock<T>(kind: Kind, lock: &'static Mutex<T>) -> Held<T> {
    try_lock(kind, lock).unwrap_or_else(|| wait_for(kind, lock))
}

/// The same for one that was just found taken.
pub(crate) fn wait_for<T>(kind: Kind, lock: &'static Mutex<T>) -> Held<T> {
    let key = std::ptr::from_ref(lock).cast::<u8>() as usize;
    let _noted = waits(kind, key);
    Held { guard: held(lock), told: Told::new(kind, key) }
}

/// The same if it is free now.
pub(crate) fn try_lock<T>(kind: Kind, lock: &'static Mutex<T>) -> Option<Held<T>> {
    let guard = match lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    Some(Held { guard, told: Told::new(kind, std::ptr::from_ref(lock).cast::<u8>() as usize) })
}

impl<T> Held<T> {
    /// Waits at `signal` with the lock let go, for `most` at the longest. Whether that was up.
    pub(crate) fn wait_timeout(self, signal: &std::sync::Condvar, most: std::time::Duration) -> (Self, bool) {
        let Held { guard, told } = self;
        let (guard, up) = signal.wait_timeout(guard, most).unwrap_or_else(|e| e.into_inner());
        (Held { guard, told }, up.timed_out())
    }
}

impl<T> std::ops::Deref for Held<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> std::ops::DerefMut for Held<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

/// `sleep` is a `Sleep` of the title's from `place` (its offset in the image). Its polls sleep in
/// loops, a millisecond or nothing at a time: a loop is kept in pieces that are long together.
pub fn sleeps(place: usize, sleep: impl FnOnce()) {
    if !on() || INSIDE.try_with(Cell::get).unwrap_or(true) {
        return sleep();
    }
    workers::begins(Kind::Sleep, 0);
    let role = crate::freeze::role_of(me());
    let at = now_us();
    sleep();
    let end = now_us();
    if let Some(role) = role {
        WAITED[role].fetch_add(end.saturating_sub(at), Relaxed);
    }
    let place = place as u32;
    let (last, since, until) = LOOP.get();
    let since = if last == place && at.saturating_sub(until) < LOOP_US { since } else { at };
    let long = end.saturating_sub(since) >= LONG_US;
    if long {
        let mut places = [0; PLACES];
        places[0] = place;
        keep(Wait {
            thread: me(),
            kind: Kind::Sleep,
            begin: since,
            end,
            by: 0,
            by_at: 0,
            places,
            by_places: [0; PLACES],
            timed_out: false,
            by_ran: None,
        });
    }
    runs::waited(end.saturating_sub(at), long);
    LOOP.set((place, if long { end } else { since }, end));
}

/// This thread has just been in `kind` for so long, timed by its caller.
pub(crate) fn took(kind: Kind, for_: std::time::Duration) {
    if !on() || INSIDE.try_with(Cell::get).unwrap_or(true) {
        return;
    }
    let (end, us) = (now_us(), for_.as_micros() as u64);
    let role = crate::freeze::role_of(me());
    if let Some(role) = role {
        WAITED[role].fetch_add(us, Relaxed);
    }
    if us >= LONG_US {
        let none = [0; PLACES];
        let places = if role.is_some() { places() } else { none };
        let begin = end.saturating_sub(us);
        keep(Wait { thread: me(), kind, begin, end, by: 0, by_at: 0, places, by_places: none, timed_out: false, by_ran: None });
    }
    runs::waited(us, us >= LONG_US);
}

/// What the layer notes of a thread, as a wait. For [`crate::stall::doing`].
#[inline]
pub(crate) fn noted(doing: Doing) -> Waiting {
    match on().then(|| Kind::of(doing)).flatten() {
        Some(kind) => begin(kind, 0),
        None => Waiting(None),
    }
}

/// How long the frame's threads have waited so far, by their part, with what is open at `now`.
pub(crate) fn waited(now: u64) -> [u64; KEYS] {
    std::array::from_fn(|i| {
        let open = OPEN[i].0.load(Relaxed);
        let open = if open == 0 { 0 } else { now.saturating_sub(open) };
        WAITED[i].load(Relaxed) + open
    })
}

/// The waits of a stretch of time, and whose they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Taken {
    begin: u64,
    end: u64,
    /// The thread that ends the frame.
    from: u32,
    threads: [u32; KEYS],
    /// In the order they ended.
    waits: Vec<Wait>,
    /// What the thread that ends the frame has done since its last one.
    ran: Option<Ran>,
    /// What the engine's calls for memory came to since the frame before.
    memory: Vec<crate::memcalls::Came>,
    /// Where the title's job workers stood that got nowhere.
    stuck: Vec<crate::freeze::stuck::Stuck>,
}

impl Taken {
    pub(crate) fn begin(&self) -> u64 {
        self.begin
    }
    pub(crate) fn end(&self) -> u64 {
        self.end
    }
    /// A frame that the thread `from` ends, with these waits: whose, from when to when, and who ended it when.
    #[cfg(test)]
    pub(crate) fn for_test([begin, end]: [u64; 2], from: u32, waits: &[(u32, [u64; 2], (u32, u64))]) -> Self {
        let none = [0; PLACES];
        let waits = waits.iter().map(|&(thread, [begin, end], (by, by_at))| Wait {
            thread, kind: Kind::Object, begin, end, by, by_at, places: none, by_places: none, timed_out: false, by_ran: None,
        });
        Self { begin, end, from, waits: waits.collect(), ..Self::default() }
    }
}

/// The waits that end or stand in `[begin, end)`, for the thread that calls.
pub(crate) fn taken(begin: u64, end: u64) -> Taken {
    let threads = crate::freeze::threads();
    let mut waits: Vec<Wait> = {
        let all = held(&WAITS);
        // (They are put there as they end, but for a moment.)
        let recent = all.iter().rev().take_while(|w| w.end + 10 * LONG_US >= begin);
        recent.filter(|w| w.end > begin && w.begin < end).copied().collect()
    };
    waits.sort_by_key(|w| w.end);
    let mut out: Vec<Wait> = Vec::with_capacity(waits.len() + KEYS);
    for w in waits {
        // The pieces of one loop.
        if w.kind == Kind::Sleep
            && let Some(last) = out.iter_mut().rev().find(|l| l.thread == w.thread)
            && last.kind == Kind::Sleep
            && last.places[0] == w.places[0]
            && w.begin.saturating_sub(last.end) < LOOP_US
        {
            last.end = w.end;
            continue;
        }
        out.push(w);
    }
    for (role, &thread) in threads.iter().enumerate() {
        let (at, kind) = (OPEN[role].0.load(Relaxed), OPEN[role].1.load(Relaxed));
        if thread != 0 && at != 0 && end.saturating_sub(at) >= LONG_US {
            let kind = Kind::ALL[kind as usize];
            let none = [0; PLACES];
            out.push(Wait { thread, kind, begin: at, end, by: 0, by_at: 0, places: none, by_places: none, timed_out: false, by_ran: None });
        }
    }
    Taken {
        begin,
        end,
        from: me(),
        threads,
        waits: out,
        ran: runs::so_far(),
        memory: crate::memcalls::since_last(),
        stuck: crate::freeze::stuck::taken(begin, end),
    }
}

/// A step on the way back from a frame's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) thread: u32,
    pub(crate) what: Then,
    pub(crate) us: u64,
    /// Of [`Then::Ran`]: what it had done by the end of the step, since its last long wait. (That
    /// may lie before the frame.)
    pub(crate) ran: Option<Ran>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// It ran, or waited for less than [`LONG_US`] at a time.
    Ran,
    /// It waited, and who ended that is not known.
    Waited(Kind),
    /// Its wait was ended, and it went on so much later. At a condition it also waited for the
    /// lock to be free again, which who woke it may have held on to.
    Woke,
}

/// The way back from `end` to `begin`, the last step first: what [`Taken::from`] did until its last
/// wait ended, then what the thread did that ended that wait, and so on.
pub(crate) fn path(t: &Taken) -> Vec<Step> {
    const STEPS: usize = 40;
    let (mut who, mut at, mut ran, mut steps) = (t.from, t.end, t.ran, Vec::new());
    let mut step = |thread, what, us: u64, ran| {
        if us > 0 {
            steps.push(Step { thread, what, us, ran });
        }
    };
    for _ in 0..STEPS {
        // Its last wait that had ended by then. (One it stood in then is not one it ran out of.)
        let last = t.waits.iter().filter(|w| w.thread == who && w.end <= at && w.end > t.begin).max_by_key(|w| w.end);
        let Some(w) = last else {
            step(who, Then::Ran, at - t.begin, ran);
            break;
        };
        step(who, Then::Ran, at - w.end, ran);
        let since = w.begin.max(t.begin);
        if w.by != 0 && w.by != who && (since..=w.end).contains(&w.by_at) {
            step(who, Then::Woke, w.end - w.by_at, None);
            (who, at, ran) = (w.by, w.by_at, w.by_ran);
        } else {
            step(who, Then::Waited(w.kind), w.end - since, None);
            (at, ran) = (since, None);
        }
        if at <= t.begin {
            break;
        }
    }
    steps
}

/// The longest `most` waits of `thread` within the time, each with the part of it that lies there,
/// in the order of time.
pub(crate) fn longest(t: &Taken, thread: u32, most: usize) -> Vec<(Wait, u64)> {
    let part = |w: &Wait| w.end.min(t.end).saturating_sub(w.begin.max(t.begin));
    let mut own: Vec<_> = t.waits.iter().filter(|w| w.thread == thread).map(|w| (*w, part(w))).collect();
    own.sort_by_key(|&(_, us)| std::cmp::Reverse(us));
    own.retain(|&(_, us)| us >= LONG_US);
    own.truncate(most);
    own.sort_by_key(|(w, _)| w.begin);
    own
}

fn told(places: &[u32; PLACES]) -> String {
    let all: Vec<String> = places.iter().take_while(|&&p| p != 0).map(|p| format!("{p:#x}")).collect();
    all.join(" ")
}

fn ms(us: u64) -> String {
    format!("{:.1}", us as f64 / 1e3)
}

impl Taken {
    /// How the lines name a thread: by its part in the frame, or as it was named, in one word.
    fn name(&self, thread: u32) -> String {
        match self.threads.iter().position(|&t| t == thread) {
            Some(role) => crate::freeze::ROLES[role].to_owned(),
            None => crate::overlay::threads::plain_label(thread)
                .replace(|c: char| !(c.is_ascii_alphanumeric() || "_-.#+".contains(c)), "_"),
        }
    }

    /// The lines of the frame `frame`: the longest waits of its threads (`each`), and the way back.
    pub(crate) fn log(&self, frame: u64, each: bool) {
        const EACH: usize = 3;
        /// Shorter steps are left out of the line.
        const TOLD_US: u64 = 100;
        for &thread in self.threads.iter().filter(|&&t| t != 0 && each) {
            for (w, us) in longest(self, thread, EACH) {
                // How long who ended it had run by then.
                let ran = self.waits.iter().filter(|o| w.by != 0 && o.thread == w.by && o.end <= w.by_at).map(|o| o.end);
                tracing::info!(
                    frame,
                    thread = self.name(thread).as_str(),
                    kind = %w.kind.name(),
                    ms = %ms(us),
                    at_ms = %ms(w.begin.max(self.begin) - self.begin),
                    timed_out = w.timed_out.then_some(true),
                    by = (w.by != 0).then(|| self.name(w.by)).as_deref(),
                    by_ran_ms = ran.max().map(|end| ms(w.by_at - end)).as_deref(),
                    places = told(&w.places).as_str(),
                    by_places = told(&w.by_places).as_str(),
                    "frame wait"
                );
            }
        }
        let mut names = std::collections::HashMap::new();
        let mut way = String::new();
        for s in path(self).into_iter().filter(|s| s.us >= TOLD_US) {
            let name = names.entry(s.thread).or_insert_with(|| self.name(s.thread));
            if let Some(ran) = s.ran.filter(|_| s.us >= LONG_US) {
                ran.log(frame, name);
            }
            let what = match s.what {
                Then::Ran => "ran",
                Then::Waited(kind) => kind.name(),
                Then::Woke => "woke",
            };
            if !way.is_empty() {
                way.push_str(" < ");
            }
            way.push_str(&format!("{name} {what} {}", ms(s.us)));
        }
        tracing::info!(frame, way = way.as_str(), "frame path");
        crate::memcalls::log(&self.memory, frame, |thread| self.name(thread));
        crate::freeze::stuck::log(&self.stuck, frame, self.begin, |thread| self.name(thread));
    }
}

#[cfg(test)]
mod tests;
