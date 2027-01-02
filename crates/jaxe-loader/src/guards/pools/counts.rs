//! How full the title's pools are and were, for the log.
//!
//! The two functions that make nearly all of them are entered here first, so
//! that every pool is known by its address and by who made it. Once a second
//! a thread of ours reads what each says of itself. Once a minute, as the run
//! ends and with a crash the log says it: the pools that have ended a game
//! or are close to it by name, and the fullest of the others by where their
//! maker is in the title. That way a pool is known before a player's game
//! ends at it, and one that only ever fills is told from a crowd.
//!
//! A pool can go while it is read, as at the end of a session: it is read by
//! way of the system, which fails then, and one that no longer says what it
//! was made with is forgotten. Nothing of the title changes.
//!
//! The lists of what stands in the world are in a pool of another kind, with
//! a table of its free stretches that nothing locks. It is looked at on the
//! thread that has just changed it, behind the title's three calls for it.
//!
//! The two functions, what a pool has where, and that each is told from the
//! others by its maker are from WingVIn (`pool_watch.rs` and its monitor).
//! The names of pools and where the title keeps them are from Mandy
//! (`crowd_room.rs` and `list_room.rs`, 5f5b1d0b, with the three calls),
//! Darner (`object_room.rs`) and Coroq (`hooks/pools.rs`, with the heap they
//! come from). Where two or more name the same place they agree. All are
//! GPL-3.0-or-later. Written anew.

use super::super::Image;
use super::{MODELS, OBJECTS, PLACE_BYTES};
use crate::callhook::{self, Regs};
use crate::scripts::read;
use std::fmt::Write;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{LazyLock, Mutex, Once};
use std::time::{Duration, Instant};

pub(in super::super) const SWITCH: &str = "JAXE_POOL_COUNTS";

/// `fn(pool, places, bytes of a place, ...)`, make a pool with a list of free
/// places of 17 bits and of 24 bits: `push r15`; `push r14`; `push rsi`;
/// `push rdi`, and `push rbp`; `push rbx`
const MAKES: [(usize, &[u8]); 2] = [
    (0x16C_BE00, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57]),
    (
        0x189_5E90,
        &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53],
    ),
];

/// A pool with a name: where the title keeps its address, or the pool itself.
struct Named {
    what: &'static str,
    at: usize,
    itself: bool,
}

const fn named(what: &'static str, at: usize) -> Named {
    Named {
        what,
        at,
        itself: false,
    }
}

const NAMED: [Named; 10] = [
    named("models", MODELS),
    named("pieces of file lists", 0x98C_C210),
    named("objects in full", OBJECTS),
    // Each model of any kind has a place in it too.
    Named {
        what: "all models",
        at: 0x76D_5C98,
        itself: true,
    },
    named("parts of models", 0x999_E9A8),
    named("people's models", 0xA9E_90E0),
    named("vehicles' models", 0xA4B_9C40),
    named("weapons' models", 0x92E_0458),
    named("file lists", 0x98C_C208),
    named("texture records", 0x98D_26A0),
];

/// The heap of the title's that the pools come from: its size, and the least
/// that was ever free in it (`u64` each).
const HEAP: usize = 0x744_38B0;
const HEAP_SIZE: usize = HEAP + 0x1230;
const HEAP_LEAST_FREE: usize = HEAP + 0x1248;

/// A call of the title's, and the function it names: a list of what stands in
/// the world gets more places, gets another length, or is new.
type Call = (usize, usize);
const GROWS: Call = (0x43_5845, 0x43_5860);
const SETS: Call = (0x76_27D5, 0x53B_9580);
const BEGINS: Call = (0x122_6432, 0x1F6_F000);
/// In the pool of those lists: how many places it has (`u32`), the table of
/// its free stretches, of which each has its first place and its length
/// (`u32` each), and how many stretches there are (`u16`).
const LIST_PLACES: usize = 0;
const STRETCHES: usize = 0x10;
const STRETCH_COUNT: usize = 0x18;
/// The first two calls' answer when there is no room.
const NO_ROOM: u32 = 1;

/// How often the pools are looked at, and the lists at the most. After how many
/// looks the log is told, how many names its first line has, how many of the
/// pools without one its last, and the fewest places one of those has: some of
/// the smallest are meant to be full.
const LOOK: Duration = Duration::from_secs(1);
const LISTS_LOOK: Duration = Duration::from_millis(10);
const LOOKS: u32 = 60;
const FIRST: usize = 5;
const OTHERS: usize = 5;
const FEWEST: u32 = 64;

/// The image whose pools are counted, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);

/// How many places a pool has, how many were taken at the last look, and the
/// most at any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Filled {
    places: u32,
    now: u32,
    most: u32,
}

impl Filled {
    fn percent(self) -> u64 {
        u64::from(self.most) * 100 / u64::from(self.places.max(1))
    }
}

/// [`Filled`], as the threads that look and the one that reports share it.
struct Shared([AtomicU32; 3]);

impl Shared {
    const fn new() -> Self {
        Self([const { AtomicU32::new(0) }; 3])
    }

    fn looked(&self, places: u32, now: u32) {
        self.0[0].store(places, Relaxed);
        self.0[1].store(now, Relaxed);
        self.0[2].fetch_max(now, Relaxed);
    }

    /// None before the first look.
    fn get(&self) -> Option<Filled> {
        let [places, now, most] = self.0.each_ref().map(|n| n.load(Relaxed));
        (places != 0).then_some(Filled { places, now, most })
    }
}

static KNOWN: [Shared; NAMED.len()] = [const { Shared::new() }; NAMED.len()];
static LISTS: Shared = Shared::new();
/// The heap's size and the most that was ever taken of it.
static HEAP_FILLED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A pool that was made: its address, where its maker goes on behind that,
/// and what it was made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Made {
    at: usize,
    from: usize,
    bytes: u32,
    filled: Filled,
    /// It was seen as it was made: its maker may be at work on it until then.
    seen: bool,
}

static MADE: Mutex<Vec<Made>> = Mutex::new(Vec::new());

/// A pool is about to be made.
unsafe extern "C" fn making(regs: *mut Regs) {
    // SAFETY: the registers the hook has saved.
    let regs = unsafe { &*regs };
    let made = Made {
        at: regs.rcx as usize,
        from: (regs.ret as usize).wrapping_sub(BASE.load(Relaxed)),
        bytes: regs.r8 as u32,
        filled: Filled {
            places: regs.rdx as u32,
            ..Filled::default()
        },
        seen: false,
    };
    let mut all = MADE.lock().unwrap_or_else(|e| e.into_inner());
    // One made again where another was.
    match all.iter_mut().find(|other| other.at == made.at) {
        Some(other) => *other = made,
        None => all.push(made),
    }
}

/// The bytes of a place, the places and how many are taken, if a pool at `at`
/// can be read and can be one.
fn look_at(at: usize) -> Option<[u32; 3]> {
    let bytes: [u8; 12] = read(at.checked_add(PLACE_BYTES)?)?;
    let [size, places, taken] =
        [0, 4, 8].map(|n| u32::from_le_bytes([bytes[n], bytes[n + 1], bytes[n + 2], bytes[n + 3]]));
    (places != 0 && taken <= places).then_some([size, places, taken])
}

/// Looks at the pools with a name.
fn look_at_the_named(base: usize) {
    for (pool, known) in NAMED.iter().zip(&KNOWN) {
        let at = base + pool.at;
        let at = if pool.itself {
            Some(at)
        } else {
            read(at).map(usize::from_le_bytes).filter(|at| *at != 0)
        };
        if let Some([_, places, taken]) = at.and_then(look_at) {
            known.looked(places, taken);
        }
    }
}

/// Looks at every pool there is.
fn look(base: usize) {
    look_at_the_named(base);
    let heap = [HEAP_SIZE, HEAP_LEAST_FREE].map(|at| read(base + at).map(u64::from_le_bytes));
    if let [Some(size), Some(least_free)] = heap
        && least_free <= size
    {
        HEAP_FILLED[0].store(size, Relaxed);
        HEAP_FILLED[1].store(size - least_free, Relaxed);
    }
    let mut all = MADE.lock().unwrap_or_else(|e| e.into_inner());
    all.retain_mut(|pool| match look_at(pool.at) {
        Some([bytes, places, taken]) if (bytes, places) == (pool.bytes, pool.filled.places) => {
            pool.filled.now = taken;
            pool.filled.most = pool.filled.most.max(taken);
            pool.seen = true;
            true
        }
        _ => !pool.seen,
    });
}

/// What is known, in lines for the log: the pools with a name, and the heap
/// with the fullest of the others. None before a pool was seen. A thread that
/// has faulted may ask, so it waits for nobody.
fn lines(base: usize) -> Vec<String> {
    let known = NAMED.iter().zip(&KNOWN);
    let mut known: Vec<_> = known
        .map(|(pool, known)| (pool.what, known.get()))
        .collect();
    // With those before it, the four that have ended a game.
    known.insert(3, ("lists of the world", LISTS.get()));
    let mut told = known.into_iter().filter_map(|(what, filled)| {
        filled.map(|Filled { places, now, most }| format!("{what} {most}/{places} ({now})"))
    });
    let first: Vec<String> = told.by_ref().take(FIRST).collect();
    if first.is_empty() {
        return Vec::new();
    }
    let second: Vec<String> = told.collect();
    let mut lines = vec![format!(
        "title pools, most taken / places (now): {}",
        first.join(", ")
    )];
    if !second.is_empty() {
        lines.push(format!("  {}", second.join(", ")));
    }
    let heap = HEAP_FILLED.each_ref().map(|n| n.load(Relaxed) >> 20);
    let mut last = format!("  their heap {}/{} MiB", heap[1], heap[0]);
    if let Ok(all) = MADE.try_lock() {
        let named: Vec<usize> = (NAMED.iter().filter(|pool| !pool.itself))
            .filter_map(|pool| read(base + pool.at).map(usize::from_le_bytes))
            .collect();
        let mut others: Vec<&Made> = (all.iter())
            .filter(|pool| pool.seen && pool.filled.places >= FEWEST && !named.contains(&pool.at))
            .collect();
        others.sort_by_key(|pool| std::cmp::Reverse(pool.filled.percent()));
        let _ = write!(last, "; the fullest of {} others:", others.len());
        for pool in others.iter().take(OTHERS) {
            let Filled { places, now, most } = pool.filled;
            let _ = write!(last, " +{:#x} {most}/{places} ({now})", pool.from);
        }
    }
    lines.push(last);
    lines
}

/// Looks once more and has the log say it: as the run ends.
pub fn say() {
    let base = BASE.load(Acquire);
    if base != 0 {
        look(base);
        for line in lines(base) {
            tracing::info!("{line}");
        }
    }
}

/// For a crash report: as the pools are now.
pub(crate) fn at_a_crash() -> Vec<String> {
    let base = BASE.load(Acquire);
    if base == 0 {
        return Vec::new();
    }
    look_at_the_named(base);
    lines(base)
        .into_iter()
        .map(|line| format!("  {line}"))
        .collect()
}

fn watch() {
    let mut looks = 0;
    loop {
        std::thread::sleep(LOOK);
        looks = (looks + 1) % LOOKS;
        let base = BASE.load(Acquire);
        if looks == 0 {
            say();
        } else if base != 0 {
            look(base);
        }
    }
}

/// How many places the pool of lists has, and how many are taken.
///
/// # Safety
/// `pool` is that pool, and this is the thread that has just changed it.
unsafe fn lists_filled(pool: usize) -> (u32, u32) {
    // SAFETY: by contract. The table has as many stretches as the pool says.
    unsafe {
        let places = ((pool + LIST_PLACES) as *const u32).read();
        let table = ((pool + STRETCHES) as *const *const [u32; 2]).read();
        let count = ((pool + STRETCH_COUNT) as *const u16).read();
        let free =
            (0..usize::from(count)).fold(0u32, |free, n| free.saturating_add((*table.add(n))[1]));
        (places, places.saturating_sub(free))
    }
}

/// The function a call of the title's named, as it was.
fn title_function(call: Call) -> usize {
    BASE.load(Relaxed) + call.1
}

/// Looks at the lists, at most once in [`LISTS_LOOK`]: a list changes often,
/// and there can be many stretches. Always if one has found `no_room`, where
/// the title ends next.
///
/// # Safety
/// As [`lists_filled`].
unsafe fn lists_changed(pool: usize, no_room: bool) {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    static LOOKED: AtomicU64 = AtomicU64::new(0);
    let now = START.elapsed().as_micros() as u64 / LISTS_LOOK.as_micros() as u64 + 1;
    if LOOKED.swap(now, Relaxed) != now || no_room {
        // SAFETY: by contract.
        let (places, taken) = unsafe { lists_filled(pool) };
        LISTS.looked(places, taken);
    }
}

type Changes = extern "system" fn(usize, usize, u32) -> u32;
type New = extern "system" fn(usize, u32, usize) -> usize;

extern "system" fn grows(pool: usize, list: usize, more: u32) -> u32 {
    // SAFETY: the function the title's call named, with that call's own
    // arguments; then the pool it has changed, on this thread.
    unsafe {
        let title: Changes = std::mem::transmute(title_function(GROWS));
        let answer = title(pool, list, more);
        lists_changed(pool, answer == NO_ROOM);
        answer
    }
}

extern "system" fn sets(pool: usize, list: usize, places: u32) -> u32 {
    // SAFETY: as in `grows`.
    unsafe {
        let title: Changes = std::mem::transmute(title_function(SETS));
        let answer = title(pool, list, places);
        lists_changed(pool, answer == NO_ROOM);
        answer
    }
}

extern "system" fn begins(pool: usize, places: u32, owner: usize) -> usize {
    // SAFETY: as in `grows`.
    unsafe {
        let title: New = std::mem::transmute(title_function(BEGINS));
        let list = title(pool, places, owner);
        lists_changed(pool, list == 0);
        list
    }
}

const fn call((at, to): Call) -> [u8; 5] {
    let [a, b, c, d] = (to.wrapping_sub(at + 5) as u32).to_le_bytes();
    [0xE8, a, b, c, d]
}

/// # Safety
/// [`super::super::install_guards`]'s contract.
pub(in super::super) unsafe fn install(image: Image) -> Result<(), String> {
    let hooks = [
        (GROWS, grows as *const () as usize),
        (SETS, sets as *const () as usize),
        (BEGINS, begins as *const () as usize),
    ];
    image.holds(&MAKES)?;
    for (at, _) in hooks {
        image.holds(&[(at.0, &call(at))])?;
    }
    let last = NAMED.iter().map(|pool| pool.at).max().unwrap_or(0);
    image
        .at(last, 0x20)
        .and(image.at(HEAP_LEAST_FREE, 8))
        .ok_or("a pool's address is outside the image")?;
    BASE.store(image.base, Release);
    for (at, hook) in hooks {
        // SAFETY: a whole call, compared above; the hook takes and gives what
        // the function does; no thread runs the title yet.
        unsafe { crate::call_site(image.base + at.0, &call(at), hook) }
            .map_err(|why| format!("title+{:#x}: {why}", at.0))?;
    }
    for (at, code) in MAKES {
        // SAFETY: the function's first instructions, compared above, whole
        // and with no address in them; no thread runs the title yet.
        unsafe { callhook::hook_entry(image.base + at, code, making) }
            .map_err(|why| format!("title+{at:#x}: {why}"))?;
    }
    static ONCE: Once = Once::new();
    let mut watched = Ok(());
    ONCE.call_once(|| {
        let thread = std::thread::Builder::new().name("jaxe title pools".into());
        watched = thread.spawn(watch).map(drop).map_err(|why| why.to_string());
    });
    watched
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;

    /// A pool as the title lays one out, and where the stand-in calls a maker.
    const FROM: usize = 0x5AB_B687;
    const SIZE: usize = 0xA9E_90E0 + 0x1000;

    fn sites() -> Vec<(usize, Vec<u8>)> {
        let calls = [GROWS, SETS, BEGINS].map(|at| (at.0, call(at).to_vec()));
        MAKES
            .iter()
            .map(|(at, code)| (*at, code.to_vec()))
            .chain(calls)
            .collect()
    }

    /// Makers that only note what they were given, and lists that answer.
    fn stand_in() -> Title {
        let data = NAMED.iter().map(|pool| (pool.at, 0x20));
        let calls = [GROWS, SETS, BEGINS];
        let code = MAKES
            .iter()
            .map(|(at, _)| (*at, 0x40))
            .chain([(FROM - 0x10, 0x20)]);
        let lists = calls.iter().flat_map(|at| [(at.0 - 4, 0x10), (at.1, 0x10)]);
        let heap = [(HEAP_SIZE, 0x20)];
        let ranges: Vec<_> = data.chain(code).chain(lists).chain(heap).collect();
        let title = Title::new(SIZE, &ranges);
        for (at, code) in sites() {
            title.write(at, &code);
        }
        for (at, code) in MAKES {
            // mov [rcx+8], r8d; mov [rcx+0Ch], edx; mov dword [rcx+10h], 0
            let mut body = vec![0x44, 0x89, 0x41, 0x08, 0x89, 0x51, 0x0C];
            body.extend([0xC7, 0x41, 0x10, 0, 0, 0, 0]);
            if code.len() == 8 {
                body.extend([0x5B, 0x5D]); // pop rbx; pop rbp
            }
            body.extend([0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);
            title.write(at + code.len(), &body);
        }
        for at in calls {
            // sub rsp, 28h | the call | add rsp, 28h; ret
            title.write(at.0 - 4, &[0x48, 0x83, 0xEC, 0x28]);
            title.write(at.0 + 5, &[0x48, 0x83, 0xC4, 0x28, 0xC3]);
            title.write(at.1, &[0xB8, 7, 0, 0, 0, 0xC3]); // mov eax, 7; ret
        }
        title
    }

    /// A pool, which the stand-in and the looks reach by its address.
    type Pool = [AtomicU32; 8];

    /// Has the stand-in make a pool at `pool` by the maker `n`, as if from [`FROM`].
    fn make(title: Title, n: usize, pool: &Pool, places: u32, bytes: u32) {
        let at = FROM - 9;
        // sub rsp, 28h | call | add rsp, 28h; ret
        let to = (MAKES[n].0 as i32 - FROM as i32).to_le_bytes();
        title.write(
            at,
            &[0x48, 0x83, 0xEC, 0x28, 0xE8, to[0], to[1], to[2], to[3]],
        );
        title.write(FROM, &[0x48, 0x83, 0xC4, 0x28, 0xC3]);
        // SAFETY: the code just written, which calls the stand-in's maker.
        unsafe {
            let make: extern "system" fn(*const AtomicU32, u32, u32) =
                std::mem::transmute(title.base + at);
            make(pool.as_ptr(), places, bytes);
        }
    }

    /// The whole of it, in one test: what is counted is one for the process.
    #[test]
    fn every_pool_is_told_by_how_full_it_was() {
        let sites = sites();
        let compared: Vec<_> = sites.iter().map(|(at, code)| (*at, &code[..])).collect();
        refuses_every_changed_byte(stand_in(), &compared, install);
        assert_eq!(BASE.load(Relaxed), 0);
        say();
        assert!(at_a_crash().is_empty(), "not counted");

        let title = stand_in();
        // SAFETY: the stand-in, which nothing runs.
        unsafe { install(title.image()) }.unwrap();
        let pools: [Pool; 4] = Default::default();
        let [models, other, small, gone] = &pools;
        make(title, 0, models, 55_000, 192);
        make(title, 0, other, 41_000, 304);
        make(title, 0, small, 63, 8);
        make(title, 1, gone, 19_000, 40);
        // Looked at while its maker is at work on it: it is not forgotten.
        other[2].store(0, Relaxed);
        look(title.base);
        other[2].store(304, Relaxed);
        let made = [&models[2], &models[3], &gone[3]].map(|n| n.load(Relaxed));
        assert_eq!(made, [192, 55_000, 19_000], "as the title asked");
        let count = |pool: &Pool, taken: u32| pool[4].store(taken, Relaxed);
        title.long(MODELS).store(models.as_ptr() as u64, Relaxed);
        count(models, 51_409);
        count(other, 39_000);
        count(small, 63);
        title.write(HEAP_SIZE, &(596u64 << 20).to_le_bytes());
        title.write(HEAP_LEAST_FREE, &(56u64 << 20).to_le_bytes());
        // The table of all models is where it is, and not behind an address.
        title.write(
            0x76D_5C98 + PLACE_BYTES,
            &[8, 0, 0, 0, 0x60, 0xEA, 0, 0, 0x28, 0xD8, 0, 0],
        );
        look(title.base);
        count(models, 45_044);
        count(other, 100);
        // Given back, and something else is there.
        gone[3].store(7, Relaxed);
        // A list of the world gets places: 25,000 of which 13,000 are free, in two stretches.
        let free = [[100u32, 12_000], [20_000, 1_000]];
        let lists = [25_000u64, 0, free.as_ptr() as u64, 2];
        // SAFETY: the stand-in's calls, on a pool of the test's laid out as the title's.
        let answers = unsafe {
            let call = |at: Call| title.base + at.0 - 4;
            let pool = lists.as_ptr() as usize;
            let changes = [GROWS, SETS].map(|at| std::mem::transmute::<usize, Changes>(call(at)));
            let new: New = std::mem::transmute(call(BEGINS));
            [
                changes[0](pool, 0, 1) as usize,
                changes[1](pool, 0, 1) as usize,
                new(pool, 1, 0),
            ]
        };
        assert_eq!(answers, [7; 3], "the title's own answers");
        assert_eq!(LISTS.get().unwrap().most, 12_000);
        // With no room it is looked at however short the time since the last.
        title.write(GROWS.1 + 1, &[NO_ROOM as u8]);
        for free in [900u64, 0] {
            let free = [[100u32, free as u32]];
            let lists = [25_000u64, 0, free.as_ptr() as u64, 1];
            // SAFETY: as above.
            let grows: Changes = unsafe { std::mem::transmute(title.base + GROWS.0 - 4) };
            assert_eq!(grows(lists.as_ptr() as usize, 0, 1), NO_ROOM);
            assert_eq!(LISTS.get().unwrap().now, 25_000 - free[0][1]);
        }
        look(title.base);
        let said = lines(title.base);
        assert_eq!(
            said,
            [
                "title pools, most taken / places (now): models 51409/55000 (45044), \
                 lists of the world 25000/25000 (25000), all models 55336/60000 (55336)",
                "  their heap 540/596 MiB; the fullest of 1 others: +0x5abb687 39000/41000 (100)",
            ]
        );
        // As the title stands when it ends, and not as it was a second ago.
        count(models, 55_000);
        let crash = at_a_crash();
        assert!(crash[0].starts_with("  title pools, "), "{crash:?}");
        assert!(
            crash[0].contains(" models 55000/55000 (55000),"),
            "{crash:?}"
        );
        BASE.store(0, Relaxed);
        MADE.lock().unwrap().clear();
    }
}
