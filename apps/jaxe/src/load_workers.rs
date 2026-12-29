//! A step of the title's loading that its eight workers run at the same time,
//! one worker after the other.
//!
//! Three other ports say that the step (title+0x5247960) changes tables that
//! all of its workers share without a lock, that a worker can free what
//! another still reads, and that loading then crashes. Nothing of the step
//! but its first 16 bytes was read here. So nothing is changed without
//! [`SWITCH`]: a worker that waits for its turn makes loading longer, and
//! should the step ever wait for another worker, none would go on.
//!
//! `report` only counts how often a worker comes in while another is in. If
//! that is never the case, there is no race to mend.
//!
//! The place was found by ka1qux (Clancy, 1d7c05df) and is in Jaxe's Linux
//! tree (`x3d_fixes.rs`, 73de5e48, JaxeMaster), both GPL-3.0-or-later. The
//! code here is new.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

/// `1`: one worker at a time. `report`: count only. Without it nothing is
/// placed.
const SWITCH: &str = "JAXE_LOAD_WORKERS";

/// BLAKE3 of build 1.0.2.1's image, the only one the offset describes.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `step(worker)`, and how it begins: push r15, r14, r13, r12, rsi, rdi, rbp,
/// rbx; sub rsp, 48h.
const STEP: usize = 0x524_7960;
const ENTRY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x48,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Report,
    OneAtATime,
}

fn mode(word: Option<&str>) -> Option<Mode> {
    let word = word?.trim();
    if word.eq_ignore_ascii_case("report") {
        return Some(Mode::Report);
    }
    ["1", "on", "true", "yes"]
        .iter()
        .any(|on| word.eq_ignore_ascii_case(on))
        .then_some(Mode::OneAtATime)
}

thread_local! {
    /// Whether this thread is in the step. It may come back to it from there.
    static IN: Cell<bool> = const { Cell::new(false) };
}

/// The step's workers.
struct Workers {
    mode: Mode,
    turn: Mutex<()>,
    inside: AtomicU32,
    /// Entries, those with another worker in, and the most workers at once
    /// that came to the step.
    entries: AtomicU64,
    met: AtomicU64,
    most: AtomicU32,
}

impl Workers {
    const fn new(mode: Mode) -> Self {
        Self {
            mode,
            turn: Mutex::new(()),
            inside: AtomicU32::new(0),
            entries: AtomicU64::new(0),
            met: AtomicU64::new(0),
            most: AtomicU32::new(0),
        }
    }

    fn run<T>(&self, step: impl FnOnce() -> T) -> T {
        if IN.replace(true) {
            return step();
        }
        let entries = self.entries.fetch_add(1, Ordering::Relaxed) + 1;
        let others = self.inside.fetch_add(1, Ordering::Relaxed);
        self.most.fetch_max(others + 1, Ordering::Relaxed);
        if others != 0 {
            let met = self.met.fetch_add(1, Ordering::Relaxed) + 1;
            if met.is_power_of_two() {
                tracing::info!(
                    "load workers: {met} of {entries} entries so far while another worker was \
                     there, up to {} at once{} ({SWITCH})",
                    self.most.load(Ordering::Relaxed),
                    match self.mode {
                        Mode::Report => "",
                        Mode::OneAtATime => ", and waited for their turn",
                    }
                );
            }
        }
        let turn = (self.mode == Mode::OneAtATime)
            .then(|| self.turn.lock().unwrap_or_else(PoisonError::into_inner));
        let result = step();
        drop(turn);
        self.inside.fetch_sub(1, Ordering::Relaxed);
        IN.set(false);
        result
    }
}

static WORKERS: OnceLock<Workers> = OnceLock::new();
/// The step as it was.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

type Step = extern "system" fn(usize, usize, usize, usize) -> usize;

/// In place of the step. It takes a 32-bit number and returns nothing. All
/// four registers and the result go through as they are all the same.
extern "system" fn step(a: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: stored by `detour` before the first call can come here.
    let original: Step = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    match WORKERS.get() {
        Some(workers) => workers.run(|| original(a, b, c, d)),
        None => original(a, b, c, d),
    }
}

/// Places what [`SWITCH`] asks for in the image at `base`. Whether it is.
///
/// # Safety
/// The image of the title with this hash is mapped at `base`, stays so, and
/// no thread runs its code yet.
pub unsafe fn install(blake3_hex: &str, base: usize) -> bool {
    let mode = mode(std::env::var(SWITCH).ok().as_deref());
    // SAFETY: as this function's.
    mode.is_some_and(|mode| unsafe { install_as(mode, blake3_hex, base) })
}

/// # Safety
/// As [`install`].
unsafe fn install_as(mode: Mode, blake3_hex: &str, base: usize) -> bool {
    if blake3_hex != BUILD {
        tracing::warn!("load workers: none for this build ({SWITCH})");
        return false;
    }
    // SAFETY: by contract; `detour` compares the entry, whole instructions
    // that address nothing, and `step` has the function's signature.
    let placed = unsafe {
        jaxe_loader::detour(
            base + STEP,
            &ENTRY,
            &[],
            step as *const () as usize,
            &ORIGINAL,
        )
    };
    if let Err(e) = placed {
        tracing::warn!("load workers: {e}: the title's step stays as it is ({SWITCH})");
        return false;
    }
    let _ = WORKERS.set(Workers::new(mode));
    tracing::info!("load workers: {mode:?} at title+{STEP:#x} ({SWITCH})");
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
        VirtualFree,
    };

    const THREADS: usize = 8;

    static HERE: AtomicU32 = AtomicU32::new(0);
    static MOST: AtomicU32 = AtomicU32::new(0);

    /// What the stand-in's step does: it stays for a moment, or until a
    /// second worker is there, and once goes back to itself.
    extern "system" fn body(worker: usize, again: usize) -> usize {
        let here = HERE.fetch_add(1, Ordering::SeqCst) + 1;
        MOST.fetch_max(here, Ordering::SeqCst);
        let start = Instant::now();
        while HERE.load(Ordering::SeqCst) < 2 && start.elapsed() < Duration::from_millis(5) {
            std::thread::yield_now();
        }
        MOST.fetch_max(HERE.load(Ordering::SeqCst), Ordering::SeqCst);
        HERE.fetch_sub(1, Ordering::SeqCst);
        if again != 0 {
            // SAFETY: the stand-in's step below.
            let step: Step = unsafe { std::mem::transmute(again) };
            return step(worker, 0, 0, 0) + 1;
        }
        worker * 10
    }

    /// The only test that places the detour.
    #[test]
    fn the_steps_workers_take_turns() {
        // SAFETY: address space of the test's own with a function in it that
        // begins as the title's and calls `body`.
        let base = unsafe {
            let base = VirtualAlloc(std::ptr::null(), STEP + 0x1000, MEM_RESERVE, PAGE_NOACCESS);
            assert!(!base.is_null());
            let at = base.byte_add(STEP);
            assert!(!VirtualAlloc(at, 64, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            let mut code = ENTRY.to_vec();
            code.extend([0x48, 0xB8]);
            code.extend((body as *const () as usize).to_le_bytes());
            // call rax; add rsp, 48h; the pops; ret.
            code.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x48, 0x5B, 0x5D, 0x5F, 0x5E]);
            code.extend([0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);
            std::ptr::copy_nonoverlapping(code.as_ptr(), at.cast(), code.len());
            base as usize
        };
        let most = || {
            MOST.store(0, Ordering::SeqCst);
            let all = Barrier::new(THREADS);
            std::thread::scope(|s| {
                for worker in 0..THREADS {
                    let all = &all;
                    s.spawn(move || {
                        // SAFETY: the function above.
                        let step: Step = unsafe { std::mem::transmute(base + STEP) };
                        all.wait();
                        for _ in 0..3 {
                            assert_eq!(step(worker, base + STEP, 0, 0), worker * 10 + 1);
                        }
                    });
                }
            });
            MOST.load(Ordering::SeqCst)
        };
        assert!(most() > 1, "as the title has it");
        // SAFETY: the test's image, whose code nothing runs now.
        unsafe {
            assert!(!install_as(Mode::OneAtATime, "0000", base));
            let first = (base + STEP) as *mut u8;
            first.write(0x40);
            assert!(!install_as(Mode::OneAtATime, BUILD, base), "other code");
            first.write(ENTRY[0]);
        }
        assert!(most() > 1);
        // SAFETY: as above.
        assert!(unsafe { install_as(Mode::OneAtATime, BUILD, base) });
        assert_eq!(most(), 1);
        let workers = WORKERS.get().unwrap();
        assert_eq!(workers.entries.load(Ordering::Relaxed), 3 * THREADS as u64);
        assert!(workers.met.load(Ordering::Relaxed) > 0);
        assert_eq!(workers.inside.load(Ordering::Relaxed), 0);
        // SAFETY: reserved above, and nothing runs it any more.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn a_report_counts_and_holds_nobody_up() {
        let workers = Workers::new(Mode::Report);
        for _ in 0..3 {
            assert_eq!(workers.run(|| 7), 7);
        }
        assert_eq!(workers.met.load(Ordering::Relaxed), 0);
        // Both are in at once, or this never ends.
        let both = Barrier::new(2);
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| workers.run(|| both.wait()));
            }
        });
        assert_eq!(workers.met.load(Ordering::Relaxed), 1);
        assert_eq!(workers.most.load(Ordering::Relaxed), 2);
        assert_eq!(workers.entries.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn nothing_is_placed_unless_asked_for() {
        for word in [None, Some(""), Some("0"), Some("off"), Some("2")] {
            assert_eq!(mode(word), None, "{word:?}");
        }
        assert_eq!(mode(Some(" Report ")), Some(Mode::Report));
        assert_eq!(mode(Some("1")), Some(Mode::OneAtATime));
        assert_eq!(mode(Some("on")), Some(Mode::OneAtATime));
    }
}
