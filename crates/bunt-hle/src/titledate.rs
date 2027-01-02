//! A date of its own for the title, for tests: `BUNT_TITLE_DATE=2026-12-31T13:53:00Z`.
//!
//! The calls by which the title asks for the date answer that moment as it starts, and run on from
//! there at the true pace. Off without the variable, and no launcher sends it. A bench build counts
//! the same calls with it or without, and says after a minute and after five which of them the title
//! makes ([`start`]): without one the date cannot be the cause of anything.
//!
//! **What is changed** ([`Way::Now`]): imports of the title and its DLLs, and what they look up by
//! name. The C library asks Windows itself, past any import of the title's, so its clock calls are
//! taken one by one as well, and the C++ library's.
//!
//! **What must mean the true time** ([`Way::Until`]): a wait or a timer with an absolute time. The
//! title works that out from the clock above and hands it to Windows, which goes by the true one.
//! The time is moved back on its way. Left as it is, a wait would end at once or last for days.
//!
//! **What is left alone:** counters and tick counts, conversions of a time the title names itself
//! (only counted, [`Way::Seen`]), the stamps of files, the layer's own log, the stamps of the saves.
//! So the title may see its save written later than it takes the day to be. Code that reads the time
//! from the page Windows shares with every process cannot be changed from here; [`shared_page`]
//! tells whether the image has any.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime as host_now;
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// From 1601, where Windows counts from, to 1970, in 100 ns.
const TO_1970: i64 = 116_444_736_000_000_000;
const SECOND: i64 = 10_000_000;

/// What the title's clock is ahead of the true one (negative: behind), in 100 ns.
static AHEAD: AtomicI64 = AtomicI64::new(0);

/// The moment asked for, in 100 ns since 1601.
fn asked() -> Option<i64> {
    static ASKED: OnceLock<Option<i64>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let text = std::env::var("BUNT_TITLE_DATE").ok()?;
        if text.trim().is_empty() {
            return None;
        }
        let at = parse(text.trim());
        if at.is_none() {
            tracing::warn!(
                "title date: BUNT_TITLE_DATE={text:?} is no moment like 2026-12-31T13:53:00Z: the title has the true date"
            );
        }
        at
    })
}

/// Whether the title's clock calls come here at all.
fn on() -> bool {
    cfg!(feature = "bench") || asked().is_some()
}

/// `2026-12-31T13:53:00Z` in 100 ns since 1601. Only this form, and only years a PC can have.
fn parse(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let form = b"0000-00-00T00:00:00Z";
    if b.len() != form.len()
        || !b.iter().zip(form).all(|(b, f)| {
            if *f == b'0' {
                b.is_ascii_digit()
            } else {
                b == f
            }
        })
    {
        return None;
    }
    let n = |from: usize, to: usize| text[from..to].parse::<i64>().unwrap();
    let (year, month, day) = (n(0, 4), n(5, 7), n(8, 10));
    let (hour, minute, second) = (n(11, 13), n(14, 16), n(17, 19));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        28 + i64::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1980..2100).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=days[month as usize - 1]).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let before = (1601..year)
        .map(|y| 365 + i64::from(y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)))
        .sum::<i64>()
        + days[..month as usize - 1].iter().sum::<i64>()
        + day
        - 1;
    Some((((before * 24 + hour) * 60 + minute) * 60 + second) * SECOND)
}

/// The moment as [`parse`] takes it.
fn written(at: i64) -> String {
    let t = system_time(at);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn joined(t: FILETIME) -> i64 {
    (i64::from(t.dwHighDateTime) << 32) | i64::from(t.dwLowDateTime)
}

fn parted(t: i64) -> FILETIME {
    FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    }
}

fn system_time(at: i64) -> SYSTEMTIME {
    // SAFETY: plain data, filled by a conversion of a local.
    unsafe {
        let mut out = std::mem::zeroed();
        FileTimeToSystemTime(&parted(at), &mut out);
        out
    }
}

fn true_now() -> i64 {
    let mut t = parted(0);
    // SAFETY: a local of the right kind.
    unsafe { host_now(&mut t) };
    joined(t)
}

/// The title's now, in 100 ns since 1601.
fn now() -> i64 {
    true_now() + AHEAD.load(Relaxed)
}

/// How a call is treated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Answers the title's now.
    Now,
    /// Takes an absolute time of the title's: handed on as the true one.
    Until,
    /// Only counted.
    Seen,
    /// Gives the true date away in a form not made here: counted, and named if the date is set.
    Leak,
}

/// The calls taken: a name, its way, and the function that stands in for it. The index of a name is
/// its place in [`NEXT`] and [`CALLS`].
macro_rules! calls {
    ($($place:ident $name:literal $way:ident $hook:expr;)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[derive(Clone, Copy)]
        enum Call { $($place,)* }
        const TAKEN: &[(&str, Way)] = &[$(($name, Way::$way),)*];
        fn hook(i: usize) -> usize {
            [$($hook as *const () as usize,)*][i]
        }
    };
}

calls! {
    FileTimeNow "GetSystemTimeAsFileTime" Now file_time::<{ Call::FileTimeNow as usize }>;
    FileTimePrecise "GetSystemTimePreciseAsFileTime" Now file_time::<{ Call::FileTimePrecise as usize }>;
    SystemTime "GetSystemTime" Now get_system_time;
    LocalTime "GetLocalTime" Now get_local_time;
    RtlPrecise "RtlGetSystemTimePrecise" Now rtl_precise;
    NtTime "NtQuerySystemTime" Now nt_time;
    Time64 "_time64" Now time64;
    Time32 "_time32" Now time32;
    Ftime64 "_ftime64" Now ftime::<{ Call::Ftime64 as usize }, true>;
    Ftime64S "_ftime64_s" Now ftime::<{ Call::Ftime64S as usize }, true>;
    Ftime32 "_ftime32" Now ftime::<{ Call::Ftime32 as usize }, false>;
    Ftime32S "_ftime32_s" Now ftime::<{ Call::Ftime32S as usize }, false>;
    Spec64 "_timespec64_get" Now timespec::<{ Call::Spec64 as usize }, true>;
    Spec32 "_timespec32_get" Now timespec::<{ Call::Spec32 as usize }, false>;
    XtimeTicks "_Xtime_get_ticks" Now xtime_ticks;
    XtimeGet "xtime_get" Now timespec::<{ Call::XtimeGet as usize }, true>;

    PoolTimer "SetThreadpoolTimer" Until due_second::<{ Call::PoolTimer as usize }>;
    PoolTimerEx "SetThreadpoolTimerEx" Until due_second::<{ Call::PoolTimerEx as usize }>;
    Waitable "SetWaitableTimer" Until waitable;
    WaitableEx "SetWaitableTimerEx" Until waitable_ex;
    PoolWait "SetThreadpoolWait" Until due_third::<{ Call::PoolWait as usize }>;
    PoolWaitEx "SetThreadpoolWaitEx" Until due_third::<{ Call::PoolWaitEx as usize }>;
    CndWait "_Cnd_timedwait" Until cnd_wait;
    MtxLock "_Mtx_timedlock" Until mtx_lock;
    ThrdSleep "_Thrd_sleep" Until xtime_first::<{ Call::ThrdSleep as usize }>;
    XtimeMillis "_Xtime_diff_to_millis" Until xtime_first::<{ Call::XtimeMillis as usize }>;

    Zone "GetTimeZoneInformation" Seen pass::<{ Call::Zone as usize }>;
    ZoneDynamic "GetDynamicTimeZoneInformation" Seen pass::<{ Call::ZoneDynamic as usize }>;
    ZoneYear "GetTimeZoneInformationForYear" Seen pass::<{ Call::ZoneYear as usize }>;
    ToSystem "FileTimeToSystemTime" Seen pass::<{ Call::ToSystem as usize }>;
    ToFile "SystemTimeToFileTime" Seen pass::<{ Call::ToFile as usize }>;
    ToLocalFile "FileTimeToLocalFileTime" Seen pass::<{ Call::ToLocalFile as usize }>;
    ToLocal "SystemTimeToTzSpecificLocalTime" Seen pass::<{ Call::ToLocal as usize }>;
    Local64 "_localtime64" Seen pass::<{ Call::Local64 as usize }>;
    Local64S "_localtime64_s" Seen pass::<{ Call::Local64S as usize }>;
    Local32 "_localtime32" Seen pass::<{ Call::Local32 as usize }>;
    Local32S "_localtime32_s" Seen pass::<{ Call::Local32S as usize }>;
    Gm64 "_gmtime64" Seen pass::<{ Call::Gm64 as usize }>;
    Gm64S "_gmtime64_s" Seen pass::<{ Call::Gm64S as usize }>;
    Gm32 "_gmtime32" Seen pass::<{ Call::Gm32 as usize }>;
    Gm32S "_gmtime32_s" Seen pass::<{ Call::Gm32S as usize }>;
    Mk64 "_mktime64" Seen pass::<{ Call::Mk64 as usize }>;
    MkGm64 "_mkgmtime64" Seen pass::<{ Call::MkGm64 as usize }>;
    Mk32 "_mktime32" Seen pass::<{ Call::Mk32 as usize }>;
    Strftime "strftime" Seen pass::<{ Call::Strftime as usize }>;

    StrDate "_strdate" Leak pass::<{ Call::StrDate as usize }>;
    StrDateS "_strdate_s" Leak pass::<{ Call::StrDateS as usize }>;
    StrTime "_strtime" Leak pass::<{ Call::StrTime as usize }>;
    StrTimeS "_strtime_s" Leak pass::<{ Call::StrTimeS as usize }>;
    WStrDateS "_wstrdate_s" Leak pass::<{ Call::WStrDateS as usize }>;
    WStrTimeS "_wstrtime_s" Leak pass::<{ Call::WStrTimeS as usize }>;
}

const N: usize = TAKEN.len();
/// What each name was bound to before: the host's own, or another of ours. 0: not imported.
static NEXT: [AtomicUsize; N] = [const { AtomicUsize::new(0) }; N];
static CALLS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
/// Whether calls are counted: a bench build, for its first five minutes.
static COUNTING: AtomicBool = AtomicBool::new(false);
/// Places in the title that made a call: the call, where it returns to, how often (a sample).
static PLACES: [[AtomicUsize; 3]; 96] = [const { [const { AtomicUsize::new(0) }; 3] }; 96];

/// What the title's import `name`, bound to `next`, is bound to: the same where the title has the
/// true date and nobody counts.
pub(crate) fn wrap(name: &str, next: usize) -> usize {
    if next == 0 || !on() {
        return next;
    }
    let Some(i) = TAKEN.iter().position(|(n, _)| *n == name) else {
        return next;
    };
    // The same function by another DLL's name: the first serves.
    let _ = NEXT[i].compare_exchange(0, next, Relaxed, Relaxed);
    hook(i)
}

#[inline]
fn note(call: usize) {
    if COUNTING.load(Relaxed) {
        counted(call);
    }
}

#[cold]
#[inline(never)]
fn counted(call: usize) {
    let n = CALLS[call].fetch_add(1, Relaxed);
    // Each of the first, then one in 64: walking the stack costs a few hundred nanoseconds.
    if n >= 256 && !n.is_multiple_of(64) {
        return;
    }
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    let mut frames = [std::ptr::null_mut(); 3];
    // SAFETY: room for three frames: this function, the hook, and the title's.
    let got = unsafe { RtlCaptureStackBackTrace(0, 3, frames.as_mut_ptr(), std::ptr::null_mut()) };
    let from = frames[usize::from(got).saturating_sub(1)] as usize;
    for place in &PLACES {
        let there = place[1].load(Relaxed);
        let mine = there == from && place[0].load(Relaxed) == call;
        if mine || (there == 0 && place[1].compare_exchange(0, from, Relaxed, Relaxed).is_ok()) {
            place[0].store(call, Relaxed);
            place[2].fetch_add(if n >= 256 { 64 } else { 1 }, Relaxed);
            return;
        }
    }
}

/// The function `call` was bound to, as one of type `F`.
///
/// # Safety
/// `F` is the type of that function.
unsafe fn next<F: Copy>(call: usize) -> F {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    let at = NEXT[call].load(Relaxed);
    // SAFETY: a hook only runs once its name was bound (`wrap`), which set this; the type is the
    // caller's word.
    unsafe { std::mem::transmute_copy(&at) }
}

// ---- now ----

extern "system" fn file_time<const I: usize>(out: *mut FILETIME) {
    note(I);
    if !out.is_null() {
        // SAFETY: the title's own place for the answer.
        unsafe { out.write_unaligned(parted(now())) };
    }
}

extern "system" fn get_system_time(out: *mut SYSTEMTIME) {
    note(Call::SystemTime as usize);
    // SAFETY: as above.
    unsafe { out.write_unaligned(system_time(now())) };
}

extern "system" fn get_local_time(out: *mut SYSTEMTIME) {
    note(Call::LocalTime as usize);
    let utc = system_time(now());
    let mut local = utc;
    // SAFETY: two locals, and the zone this PC is in.
    unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) };
    // SAFETY: the title's own place for the answer.
    unsafe { out.write_unaligned(local) };
}

extern "system" fn rtl_precise() -> i64 {
    note(Call::RtlPrecise as usize);
    now()
}

extern "system" fn nt_time(out: *mut i64) -> i32 {
    note(Call::NtTime as usize);
    // SAFETY: the title's own place for the answer.
    unsafe { out.write_unaligned(now()) };
    0
}

fn since_1970() -> i64 {
    now() - TO_1970
}

extern "C" fn time64(out: *mut i64) -> i64 {
    note(Call::Time64 as usize);
    let t = since_1970().div_euclid(SECOND);
    if !out.is_null() {
        // SAFETY: as above.
        unsafe { out.write_unaligned(t) };
    }
    t
}

extern "C" fn time32(out: *mut i32) -> i32 {
    note(Call::Time32 as usize);
    let t = since_1970().div_euclid(SECOND) as i32;
    if !out.is_null() {
        // SAFETY: as above.
        unsafe { out.write_unaligned(t) };
    }
    t
}

/// `struct __timeb64` and `__timeb32`: the seconds, then the milliseconds in 16 bits, then the zone,
/// which the C library fills.
extern "C" fn ftime<const I: usize, const WIDE: bool>(out: *mut u8) -> i32 {
    note(I);
    // SAFETY: the C library's function of this type; the plain forms answer nothing, which is not
    // looked at.
    let answer = unsafe { next::<extern "C" fn(*mut u8) -> i32>(I)(out) };
    if !out.is_null() {
        let t = since_1970();
        put_seconds::<WIDE>(out, t.div_euclid(SECOND));
        let ms = (t.rem_euclid(SECOND) / 10_000) as u16;
        // SAFETY: the title's own structure.
        unsafe {
            out.add(if WIDE { 8 } else { 4 })
                .cast::<u16>()
                .write_unaligned(ms)
        };
    }
    answer
}

fn put_seconds<const WIDE: bool>(out: *mut u8, seconds: i64) {
    // SAFETY: the callers' structure begins with them.
    unsafe {
        if WIDE {
            out.cast::<i64>().write_unaligned(seconds);
        } else {
            out.cast::<i32>().write_unaligned(seconds as i32);
        }
    }
}

/// `timespec` and the C++ library's `xtime`: the seconds, then the nanoseconds in 32 bits.
extern "C" fn timespec<const I: usize, const WIDE: bool>(out: *mut u8, base: i32) -> i32 {
    note(I);
    // SAFETY: the C library's function of this type.
    let answer = unsafe { next::<extern "C" fn(*mut u8, i32) -> i32>(I)(out, base) };
    if answer != 0 && !out.is_null() {
        let t = since_1970();
        put_seconds::<WIDE>(out, t.div_euclid(SECOND));
        let ns = (t.rem_euclid(SECOND) * 100) as i32;
        // SAFETY: the title's own structure.
        unsafe {
            out.add(if WIDE { 8 } else { 4 })
                .cast::<i32>()
                .write_unaligned(ns)
        };
    }
    answer
}

extern "C" fn xtime_ticks() -> i64 {
    note(Call::XtimeTicks as usize);
    since_1970()
}

// ---- until ----

/// The title's due time as the true one. Times from now on (negative), none, and "at once" (0) stay.
fn true_due(due: *const i64) -> Option<i64> {
    if due.is_null() {
        return None;
    }
    // SAFETY: the title's own time.
    let t = unsafe { due.read_unaligned() };
    (t > 0).then(|| (t - AHEAD.load(Relaxed)).max(1))
}

/// `due` or, where it is an absolute time, the place of the true one in `kept`.
fn due_in(due: *const i64, kept: &mut i64) -> *const i64 {
    match true_due(due) {
        Some(t) => {
            *kept = t;
            kept
        }
        None => due,
    }
}

/// The due time is the second of four arguments or fewer.
extern "system" fn due_second<const I: usize>(
    a: usize,
    due: *const i64,
    c: usize,
    d: usize,
) -> usize {
    note(I);
    let mut kept = 0;
    let due = due_in(due, &mut kept);
    // SAFETY: a function of at most four whole arguments, handed on.
    unsafe { next::<extern "system" fn(usize, *const i64, usize, usize) -> usize>(I)(a, due, c, d) }
}

/// The due time is the third of four arguments or fewer.
extern "system" fn due_third<const I: usize>(
    a: usize,
    b: usize,
    due: *const i64,
    d: usize,
) -> usize {
    note(I);
    let mut kept = 0;
    let due = due_in(due, &mut kept);
    // SAFETY: as above.
    unsafe { next::<extern "system" fn(usize, usize, *const i64, usize) -> usize>(I)(a, b, due, d) }
}

extern "system" fn waitable(
    timer: usize,
    due: *const i64,
    period: i32,
    routine: usize,
    context: usize,
    resume: i32,
) -> i32 {
    note(Call::Waitable as usize);
    let mut kept = 0;
    let due = due_in(due, &mut kept);
    type F = extern "system" fn(usize, *const i64, i32, usize, usize, i32) -> i32;
    // SAFETY: the function of this type, and the title's other arguments.
    unsafe { next::<F>(Call::Waitable as usize)(timer, due, period, routine, context, resume) }
}

extern "system" fn waitable_ex(
    timer: usize,
    due: *const i64,
    period: i32,
    routine: usize,
    context: usize,
    wake: usize,
    tolerable: u32,
) -> i32 {
    note(Call::WaitableEx as usize);
    let mut kept = 0;
    let due = due_in(due, &mut kept);
    type F = extern "system" fn(usize, *const i64, i32, usize, usize, usize, u32) -> i32;
    // SAFETY: as above.
    unsafe {
        next::<F>(Call::WaitableEx as usize)(timer, due, period, routine, context, wake, tolerable)
    }
}

/// The C++ library's absolute time: seconds since 1970 and nanoseconds.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Xtime {
    seconds: i64,
    nanoseconds: i32,
}

impl Xtime {
    /// As the true time.
    fn back(self) -> Self {
        let t = i128::from(self.seconds) * 1_000_000_000 + i128::from(self.nanoseconds)
            - i128::from(AHEAD.load(Relaxed)) * 100;
        Self {
            seconds: t.div_euclid(1_000_000_000) as i64,
            nanoseconds: t.rem_euclid(1_000_000_000) as i32,
        }
    }
}

fn back(at: *const Xtime) -> Xtime {
    // SAFETY: the C++ library's callers always name one.
    unsafe { at.read_unaligned() }.back()
}

extern "C" fn cnd_wait(condition: usize, mutex: usize, until: *const Xtime) -> i32 {
    note(Call::CndWait as usize);
    let until = back(until);
    type F = extern "C" fn(usize, usize, *const Xtime) -> i32;
    // SAFETY: the function of this type.
    unsafe { next::<F>(Call::CndWait as usize)(condition, mutex, &until) }
}

extern "C" fn mtx_lock(mutex: usize, until: *const Xtime) -> i32 {
    note(Call::MtxLock as usize);
    let until = back(until);
    // SAFETY: as above.
    unsafe {
        next::<extern "C" fn(usize, *const Xtime) -> i32>(Call::MtxLock as usize)(mutex, &until)
    }
}

extern "C" fn xtime_first<const I: usize>(until: *const Xtime) -> i32 {
    note(I);
    let until = back(until);
    // SAFETY: as above.
    unsafe { next::<extern "C" fn(*const Xtime) -> i32>(I)(&until) }
}

/// A call of at most four whole arguments, handed on as it is.
extern "system" fn pass<const I: usize>(a: usize, b: usize, c: usize, d: usize) -> usize {
    note(I);
    // SAFETY: as it came.
    unsafe { next::<extern "system" fn(usize, usize, usize, usize) -> usize>(I)(a, b, c, d) }
}

// ---- what is said ----

/// Reads of the page Windows shares with every process, found in code by their bytes: of its system
/// time, and of anything else in it or its address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharedPage {
    pub system_time: usize,
    pub other: usize,
}

/// Looks for the forms compilers write: an absolute address of 32 bits (`[7FFE0014h]`), and the
/// address as a constant loaded into a register.
pub fn shared_page(code: &[u8]) -> SharedPage {
    let mut found = SharedPage::default();
    for i in 0..code.len().saturating_sub(5) {
        // The upper half of 0x7FFE0000 and on.
        if code[i + 4] != 0xFE || code[i + 5] != 0x7F {
            continue;
        }
        let offset = u16::from_le_bytes([code[i + 2], code[i + 3]]);
        // A memory operand without a base (SIB 25h), or `mov r32, imm32` right before.
        let operand = code[i + 1] == 0x25 && code[i] & 0xC7 == 0x04;
        let constant = code[i + 1] & 0xF8 == 0xB8;
        if offset < 0x1000 && (operand || constant) {
            if (0x14..0x20).contains(&offset) {
                found.system_time += 1;
            } else {
                found.other += 1;
            }
        }
    }
    found
}

/// Before the title runs, its imports bound: its clock starts at the moment asked for. `code`: the
/// image's parts with code.
pub fn start<'a>(code: impl Iterator<Item = &'a [u8]>) {
    if !on() {
        return;
    }
    if let Some(at) = asked() {
        let ahead = at - true_now();
        AHEAD.store(ahead, Relaxed);
        tracing::warn!(
            "title date: the title starts at {} and runs on from there, {:.2} days {} the true time (BUNT_TITLE_DATE, for tests)",
            written(at),
            ahead.unsigned_abs() as f64 / (86_400 * SECOND) as f64,
            if ahead < 0 { "behind" } else { "ahead of" }
        );
    }
    let page = code
        .map(shared_page)
        .fold(SharedPage::default(), |a, b| SharedPage {
            system_time: a.system_time + b.system_time,
            other: a.other + b.other,
        });
    let bound = |way: &[Way]| {
        let names: Vec<&str> = TAKEN
            .iter()
            .zip(&NEXT)
            .filter(|((_, w), next)| way.contains(w) && next.load(Relaxed) != 0)
            .map(|((name, _), _)| *name)
            .collect();
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(" ")
        }
    };
    tracing::info!(
        "title date: the title imports for the date: {}; waits with a time of day: {}; conversions: {}; code that reads \
         the shared page's system time itself: {} places, that page otherwise: {}",
        bound(&[Way::Now, Way::Leak]),
        bound(&[Way::Until]),
        bound(&[Way::Seen]),
        page.system_time,
        page.other
    );
    if asked().is_some() && bound(&[Way::Leak]) != "none" {
        tracing::warn!(
            "title date: these still give the true date: {}",
            bound(&[Way::Leak])
        );
    }
    if cfg!(feature = "bench") {
        COUNTING.store(true, Relaxed);
        let _ = std::thread::Builder::new()
            .name("BUNT title date".into())
            .spawn(|| {
                std::thread::sleep(Duration::from_secs(60));
                tracing::info!("title date: calls in the first minute: {}", said());
                std::thread::sleep(Duration::from_secs(240));
                COUNTING.store(false, Relaxed);
                tracing::info!("title date: calls in the first five minutes: {}", said());
            });
    }
}

/// Each call made, how often, and the places in the title most of them come from.
fn said() -> String {
    let image = crate::runtime::main_image().unwrap_or(0);
    let mut parts = Vec::new();
    for (i, (name, _)) in TAKEN.iter().enumerate() {
        let n = CALLS[i].load(Relaxed);
        if n == 0 {
            continue;
        }
        let mut places: Vec<(usize, usize)> = PLACES
            .iter()
            .map(|p| [p[0].load(Relaxed), p[1].load(Relaxed), p[2].load(Relaxed)])
            .filter(|p| p[1] != 0 && p[0] == i)
            .map(|p| (p[2], p[1]))
            .collect();
        places.sort_unstable_by(|a, b| b.cmp(a));
        let from: Vec<String> = places
            .iter()
            .take(6)
            .map(|&(n, at)| match at.checked_sub(image) {
                Some(rva) if image != 0 && rva < 1 << 31 => format!("title+{rva:#x} {n}"),
                _ => format!("{at:#x} {n}"),
            })
            .collect();
        parts.push(format!("{name} {n} ({})", from.join(", ")));
    }
    if parts.is_empty() {
        "none".to_owned()
    } else {
        parts.join("; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400 * SECOND;

    #[test]
    fn a_moment_is_read_as_windows_counts_it() {
        assert_eq!(parse("1980-01-01T00:00:00Z"), Some(119_600_064_000_000_000));
        // 1,798,725,180 s after 1970.
        assert_eq!(
            parse("2026-12-31T13:53:00Z"),
            Some(TO_1970 + 1_798_725_180 * SECOND)
        );
        for text in [
            "2026-12-31T13:53:00Z",
            "2028-02-29T23:59:59Z",
            "2000-02-29T00:00:00Z",
        ] {
            assert_eq!(written(parse(text).unwrap()), text);
        }
        for bad in [
            "",
            "2026-12-31",
            "2026-12-31 13:53:00",
            "2026-12-31T13:53:00",
            "2026-13-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "2026-12-31T24:00:00Z",
            "1979-12-31T00:00:00Z",
            "2100-01-01T00:00:00Z",
            "2026-12-31T13:53:0\u{e9}Z",
            "+026-12-31T13:53:00Z",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn an_absolute_time_goes_back_and_any_other_stays() {
        // (`AHEAD` belongs to the process of its own below.)
        assert_eq!(true_due(std::ptr::null()), None);
        for stays in [0, -50_000, i64::MIN] {
            assert_eq!(true_due(&stays), None);
        }
        assert_eq!(
            true_due(&parse("2026-12-31T13:53:00Z").unwrap()),
            parse("2026-12-31T13:53:00Z")
        );
    }

    #[test]
    fn reads_of_the_shared_page_are_told_from_other_bytes() {
        // mov rax,[7FFE0014h]; mov eax,[7FFE0320h]; mov ecx,7FFE0000h; movabs of something else;
        // mov eax,[rax+7FFE0014h], which is no such read; a place past the page.
        let code = [
            &[0x48, 0x8B, 0x04, 0x25, 0x14, 0x00, 0xFE, 0x7F][..],
            &[0x8B, 0x04, 0x25, 0x20, 0x03, 0xFE, 0x7F],
            &[0xB9, 0x00, 0x00, 0xFE, 0x7F],
            &[0x48, 0xB8, 0x14, 0x00, 0xFE, 0x00, 0, 0, 0, 0],
            &[0x8B, 0x80, 0x14, 0x00, 0xFE, 0x7F],
            &[0x8B, 0x04, 0x25, 0x14, 0x10, 0xFE, 0x7F],
        ]
        .concat();
        assert_eq!(
            shared_page(&code),
            SharedPage {
                system_time: 1,
                other: 2
            }
        );
        assert_eq!(shared_page(&[]), SharedPage::default());
    }

    fn resolved(dll: &str, name: &str) -> usize {
        use bunt_loader::{ImportResolver, Resolution};
        let symbol = bunt_pe::ImportSymbol::Name {
            hint: 0,
            name: name.into(),
        };
        match crate::HleResolver::default().resolve(dll, &symbol) {
            Resolution::Found { address, .. } => address,
            Resolution::Missing => panic!("{dll}!{name} is missing"),
        }
    }

    /// As the title's imports are bound: every clock call answers the date asked for, waits with an
    /// absolute time end when they should, and the true clock is as it was.
    #[test]
    #[ignore = "run by the_title_gets_its_own_date_and_nobody_else, in a process of its own"]
    fn the_title_s_calls() {
        let own = asked();
        let host = |name: &str| crate::host::function("kernel32.dll", name).unwrap();
        if own.is_none() && !cfg!(feature = "bench") {
            // Not asked for and not counted: the host's own functions, and nothing between.
            for name in [
                "GetSystemTimeAsFileTime",
                "GetLocalTime",
                "SetWaitableTimer",
            ] {
                assert_eq!(resolved("kernel32.dll", name), host(name), "{name}");
            }
            return;
        }
        type FileNow = extern "system" fn(*mut FILETIME);
        // SAFETY (all of these): the types of the functions of these names.
        let get = |dll: &str, name: &str| resolved(dll, name);
        let file_now: FileNow = unsafe {
            std::mem::transmute(get(
                "api-ms-win-core-sysinfo-l1-1-0.dll",
                "GetSystemTimeAsFileTime",
            ))
        };
        let precise: FileNow =
            unsafe { std::mem::transmute(get("kernel32.dll", "GetSystemTimePreciseAsFileTime")) };
        let system: extern "system" fn(*mut SYSTEMTIME) =
            unsafe { std::mem::transmute(get("kernel32.dll", "GetSystemTime")) };
        let time64: extern "C" fn(*mut i64) -> i64 =
            unsafe { std::mem::transmute(get("ucrtbase.dll", "_time64")) };
        let ftime64: extern "C" fn(*mut u8) =
            unsafe { std::mem::transmute(get("ucrtbase.dll", "_ftime64")) };
        let ticks: extern "C" fn() -> i64 =
            unsafe { std::mem::transmute(get("msvcp140.dll", "_Xtime_get_ticks")) };
        assert_ne!(file_now as usize, host("GetSystemTimeAsFileTime"));
        start(std::iter::empty());

        let wanted = own.unwrap_or_else(true_now);
        let near = |got: i64, what: &str| {
            assert!(
                (got - wanted).abs() < 20 * SECOND,
                "{what}: {} for {}",
                written(got),
                written(wanted)
            );
        };
        let (mut a, mut b, mut s) = (parted(0), parted(0), system_time(0));
        file_now(&mut a);
        precise(&mut b);
        near(joined(a), "file time");
        near(joined(b), "precise file time");
        system(&mut s);
        assert_eq!((s.wYear, s.wMonth, s.wDay), {
            let t = system_time(wanted);
            (t.wYear, t.wMonth, t.wDay)
        });
        let mut kept = 0;
        assert_eq!(time64(&mut kept), kept);
        near(kept * SECOND + TO_1970, "_time64");
        near(ticks() + TO_1970, "_Xtime_get_ticks");
        let mut block = [0u8; 16];
        ftime64(block.as_mut_ptr());
        near(
            i64::from_le_bytes(block[..8].try_into().unwrap()) * SECOND + TO_1970,
            "_ftime64",
        );
        assert!(u16::from_le_bytes(block[8..10].try_into().unwrap()) < 1000);
        // It runs on at the true pace.
        std::thread::sleep(Duration::from_millis(300));
        file_now(&mut b);
        assert!((SECOND / 4..5 * SECOND).contains(&(joined(b) - joined(a))));
        // Nobody else's clock moved.
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        assert!((since.as_secs() as i64 * SECOND + TO_1970 - true_now()).abs() < 20 * SECOND);

        // A timer 200 ms from the title's now, by the title's clock.
        use windows_sys::Win32::System::Threading::{CreateWaitableTimerW, WaitForSingleObject};
        type SetTimer = extern "system" fn(usize, *const i64, i32, usize, usize, i32) -> i32;
        let set: SetTimer = unsafe { std::mem::transmute(get("kernel32.dll", "SetWaitableTimer")) };
        let waited = |due: i64| {
            // SAFETY: a timer of this test, which ends with the process.
            let timer = unsafe { CreateWaitableTimerW(std::ptr::null(), 1, std::ptr::null()) };
            assert_eq!(set(timer as usize, &due, 0, 0, 0, 0), 1);
            let started = std::time::Instant::now();
            // SAFETY: that timer.
            assert_eq!(
                unsafe { WaitForSingleObject(timer, 5_000) },
                0,
                "the timer never came"
            );
            started.elapsed().as_millis()
        };
        file_now(&mut a);
        let absolute = waited(joined(a) + SECOND / 5);
        assert!((100..3_000).contains(&absolute), "{absolute} ms");
        let relative = waited(-SECOND / 5);
        assert!((150..3_000).contains(&relative), "{relative} ms");

        // The C++ library's sleep until a moment.
        let sleep: extern "C" fn(*const Xtime) -> i32 =
            unsafe { std::mem::transmute(get("msvcp140.dll", "_Thrd_sleep")) };
        let until = ticks() + SECOND / 5;
        let started = std::time::Instant::now();
        sleep(&Xtime {
            seconds: until.div_euclid(SECOND),
            nanoseconds: (until.rem_euclid(SECOND) * 100) as i32,
        });
        let slept = started.elapsed().as_millis();
        assert!((100..3_000).contains(&slept), "{slept} ms");

        if cfg!(feature = "bench") {
            let said = said();
            assert!(
                said.contains("GetSystemTimeAsFileTime 3 (") && said.contains("_time64 1 ("),
                "{said}"
            );
            assert!(!said.contains("SetThreadpoolTimer"), "{said}");
        }
    }

    #[test]
    fn the_title_gets_its_own_date_and_nobody_else() {
        for date in [
            Some("2026-12-31T13:53:00Z"),
            Some("2031-06-01T00:00:00Z"),
            None,
            Some("yesterday"),
        ] {
            let mut run = std::process::Command::new(std::env::current_exe().unwrap());
            run.args([
                "--exact",
                "--ignored",
                "titledate::tests::the_title_s_calls",
            ])
            .env_remove("BUNT_TITLE_DATE");
            if let Some(date) = date {
                run.env("BUNT_TITLE_DATE", date);
            }
            let run = run.output().unwrap();
            let said = String::from_utf8_lossy(&run.stdout);
            assert!(
                run.status.success() && said.contains("1 passed"),
                "{date:?}: {said}\n{}",
                String::from_utf8_lossy(&run.stderr)
            );
        }
    }

    /// Two days on, in this process alone: 1.5 days is a day and a half off, whole and in parts.
    #[test]
    fn days_are_parted_right() {
        let t = parse("2026-12-31T13:53:00Z").unwrap() + DAY * 3 / 2 + 12_345_678;
        assert_eq!(joined(parted(t)), t);
        assert_eq!(written(t), "2027-01-02T01:53:01Z");
        let x = Xtime {
            seconds: 1_798_725_180,
            nanoseconds: 999_999_900,
        };
        assert_eq!(x.back(), x);
    }

    #[test]
    fn every_call_has_a_place_and_a_hook() {
        let mut names: Vec<&str> = TAKEN.iter().map(|t| t.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), N);
        assert!((0..N).all(|i| hook(i) != 0));
        assert_eq!(
            TAKEN[Call::PoolTimer as usize],
            ("SetThreadpoolTimer", Way::Until)
        );
        assert_eq!(TAKEN[Call::WStrTimeS as usize], ("_wstrtime_s", Way::Leak));
    }
}
