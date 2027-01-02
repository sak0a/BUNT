//! A loading screen draws no more pictures than the limits allow, and the loading behind it
//! waits for none of them (`JAXE_LOAD_TICKS`, on).
//!
//! Behind a loading screen the title's main thread runs some hundred ticks back to
//! back. It posts each to its render thread and looks every millisecond whether that
//! has answered. The render thread shows the loading screen meanwhile. Before each
//! picture it asks the title's limiter ([`LIMITER`]) whether one is due, and the
//! limiter looks for a post between two sleeps of 2 ms towards it. Once a picture is
//! begun nobody looks: the thread waits until the one before it is presented. So a
//! picture that the layer holds back (`jaxe_gpu::frame`: the limits for loading, for a
//! pause and for the background) holds the loading back too, 16 ms at 60 a second and
//! 66 ms at 15. And without a frame limit the title draws up to 1,000 a second, which
//! takes the processor and the card from the loading.
//!
//! So the limiter's answer for the loading screen is given here. It is "not yet" until the
//! next picture can begin without being held (`jaxe_gpu::frame::picture_due`), and ticks
//! are answered in between. Pictures are left out, ticks are not. Nothing of the title's is
//! read or changed.
//!
//! Once a loading screen is gone, one line says what it took. `report` writes that line and
//! leaves the limiter to the title, `0` touches nothing. With both there is no limit for
//! loading.
//!
//! With `JAXE_LOAD_POLLS=1` (off by default) the main thread looks for an answer twice as
//! often and more. So it does where it waits for its streaming, before the first picture and
//! between the steps of a load ([`STREAMING`]): there it sleeps a millisecond between two
//! looks, some of them also when nothing is left to wait for, and Windows makes 1.5 to 2 of
//! each. It sleeps half a millisecond instead. Bedrock counted 0.45 to 0.93 s of a load and
//! 1.8 and 4.2 s of two starts in these sleeps, of which only a part can be saved.
//!
//! With `JAXE_LOAD_WAITS=1` (off by default) two more lines say what the main thread waited for
//! meanwhile ([`mains`]).
//!
//! PengVIn and Mandy (8c0ff4c3e) found that the limiter holds a load up, and where the
//! loading screen asks it. Tequila (e0630583) and Bedrock (420813b) found the posts and
//! the sleeps around them. All are GPL-3.0-or-later. The code is ours.

use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, SetLastError};

pub mod mains;

/// The one build whose places these are.
const KNOWN_BLAKE3: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// Where the loading screen's update asks the limiter, and the limiter.
const ASKS: usize = 0x04fd_1b5f;
const LIMITER: usize = 0x0012_0530;
/// The return address of the main thread's `Sleep(1)` while its tick is not answered.
const ANSWER: usize = 0x023c_f729;
/// And while its streaming is not through.
const STREAMING: [usize; 6] = [
    0x01c8_2ba3,
    0x01c8_2c00,
    0x01e1_011f,
    0x01e1_018f,
    0x01e1_01d7,
    0x01e1_0287,
];

/// How long a thread rests before it looks again. Windows' timers of high resolution end at
/// the clock's half milliseconds, so it is 0.5 ms and a little.
const REST: Duration = Duration::from_micros(400);

/// The loading screen is gone when its update was not run for so long.
const GONE: Duration = Duration::from_millis(1000);

const OFF: u8 = 0;
const REPORT: u8 = 1;
const ON: u8 = 2;
static MODE: AtomicU8 = AtomicU8::new(OFF);
static BASE: AtomicUsize = AtomicUsize::new(0);
/// `JAXE_LOAD_POLLS`.
static POLLS: AtomicBool = AtomicBool::new(false);

/// Sleeps of the main thread for an answer and for its streaming, and their nanoseconds.
static ANSWERS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static STREAMED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Pictures of the loading screen, answers of "not yet", and the nanoseconds spent on both.
static PICTURES: AtomicU64 = AtomicU64::new(0);
static EARLY: AtomicU64 = AtomicU64::new(0);
static LIMITED_NS: AtomicU64 = AtomicU64::new(0);

/// The loading screen that stands: when its update first ran and last, in [`now_ms`].
static FIRST: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);
static WATCHED: AtomicBool = AtomicBool::new(false);

fn now_us() -> u64 {
    static ZERO: OnceLock<Instant> = OnceLock::new();
    ZERO.get_or_init(Instant::now).elapsed().as_micros() as u64
}

fn now_ms() -> u64 {
    now_us() / 1000
}

fn mode_of(asked: Option<&str>) -> Result<u8, String> {
    match asked.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "1" | "on") => Ok(ON),
        Some("report") => Ok(REPORT),
        Some("0" | "off") => Ok(OFF),
        Some(other) => Err(format!("{other} is not 0, 1 or report")),
    }
}

/// The title's `Sleep(ms)` called from `place`, which `sleep` makes.
pub(super) fn sleeps(place: usize, ms: u32, sleep: impl FnOnce()) {
    let _noted = mains::notes();
    if MODE.load(Relaxed) == OFF || ms != 1 {
        return sleep();
    }
    let sums = match place {
        ANSWER => &ANSWERS,
        place if STREAMING.contains(&place) => &STREAMED,
        _ => return sleep(),
    };
    let began = Instant::now();
    if POLLS.load(Relaxed) {
        rest()
    } else {
        sleep()
    }
    sums[0].fetch_add(1, Relaxed);
    sums[1].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
}

/// (The title's own sleeps leave the thread's last error alone.)
fn rest() {
    // SAFETY: this thread's own value.
    let error = unsafe { GetLastError() };
    std::thread::sleep(REST);
    // SAFETY: as above.
    unsafe { SetLastError(error) };
}

/// In place of the loading screen's call of the limiter: 1, its next picture is not due.
extern "system" fn limiter() -> u8 {
    static SHOWN: Mutex<Option<Instant>> = Mutex::new(None);
    LAST.store(now_ms(), Relaxed);
    watch();
    let began = Instant::now();
    let early = if MODE.load(Relaxed) == ON {
        let early = !jaxe_gpu::frame::picture_due(
            &mut SHOWN.lock().unwrap_or_else(PoisonError::into_inner),
        );
        if early {
            rest();
        }
        u8::from(early)
    } else {
        // SAFETY: the title's own function of this signature, at its place in the known build.
        unsafe {
            std::mem::transmute::<usize, extern "system" fn() -> u8>(BASE.load(Acquire) + LIMITER)()
        }
    };
    LIMITED_NS.fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    (if early == 0 { &PICTURES } else { &EARLY }).fetch_add(1, Relaxed);
    early
}

/// Whether a loading screen stands, as far as is known here.
pub fn stands() -> bool {
    WATCHED.load(Relaxed)
}

/// A thread for each loading screen says what it took when it is gone.
fn watch() {
    if WATCHED.load(Relaxed) || WATCHED.swap(true, AcqRel) {
        return;
    }
    FIRST.store(LAST.load(Relaxed), Relaxed);
    mains::begins();
    // Without the thread there is no line, and nothing else depends on one.
    let _ = std::thread::Builder::new()
        .name("jaxe-load-ticks".into())
        .spawn(|| {
            while now_ms().saturating_sub(LAST.load(Relaxed)) < GONE.as_millis() as u64 {
                std::thread::sleep(GONE / 4);
            }
            say();
            WATCHED.store(false, Release);
        });
}

fn say() {
    mains::say([&FIRST, &LAST].map(|ms| ms.load(Relaxed) * 1000));
    let take = |n: &AtomicU64| n.swap(0, Relaxed);
    let ms = |ns: u64| ns / 1_000_000;
    let [sleeps, slept] = ANSWERS.each_ref().map(take);
    let [streaming, streamed] = STREAMED.each_ref().map(take);
    tracing::info!(
        s = format_args!(
            "{:.2}",
            LAST.load(Relaxed).saturating_sub(FIRST.load(Relaxed)) as f64 / 1000.0
        ),
        pictures = take(&PICTURES),
        looks_between = take(&EARLY),
        between_ms = ms(take(&LIMITED_NS)),
        tick_sleeps = sleeps,
        tick_wait_ms = ms(slept),
        streaming_sleeps = streaming,
        streaming_wait_ms = ms(streamed),
        ours = MODE.load(Relaxed) == ON,
        shorter_sleeps = POLLS.load(Relaxed),
        "loading screen: gone (JAXE_LOAD_TICKS)"
    );
}

/// Takes the loading screen's question to the limiter, if asked and in the known build.
///
/// # Safety
/// `base` is the mapped title image and no title code runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let said = |name: &str| std::env::var(name).ok();
    let polls = said("JAXE_LOAD_POLLS").is_some_and(|v| v.trim() == "1");
    // SAFETY: the caller's promise.
    unsafe { install_as(said("JAXE_LOAD_TICKS").as_deref(), polls, blake3_hex, base) };
    if mains::asked() && MODE.load(Relaxed) != OFF {
        mains::start();
    }
}

/// # Safety
/// As for [`install`].
unsafe fn install_as(asked: Option<&str>, polls: bool, blake3_hex: &str, base: usize) {
    let refused = |why: &str| {
        tracing::warn!(
            why,
            "loading screen: left to the title's own limiter (JAXE_LOAD_TICKS)"
        )
    };
    let mode = match mode_of(asked) {
        Ok(OFF) if polls || mains::asked() => REPORT,
        Ok(OFF) => return,
        Ok(mode) => mode,
        Err(why) => return refused(&why),
    };
    if !blake3_hex.eq_ignore_ascii_case(KNOWN_BLAKE3) {
        return refused("not the known build");
    }
    let mut call = [0xE8; 5];
    call[1..].copy_from_slice(&(LIMITER as i32 - (ASKS as i32 + 5)).to_le_bytes());
    BASE.store(base, Release);
    // SAFETY: the caller's promise. The bytes are compared there, and ours has the signature of
    // the function it stands in for.
    match unsafe { jaxe_loader::call_site(base + ASKS, &call, limiter as *const () as usize) } {
        Ok(()) => {
            if mode == ON {
                jaxe_gpu::frame::loading_pictures_ask();
            }
            POLLS.store(polls, Release);
            MODE.store(mode, Release);
        }
        Err(why) => refused(&why.to_string()),
    }
}

#[cfg(all(test, windows))]
mod tests;
