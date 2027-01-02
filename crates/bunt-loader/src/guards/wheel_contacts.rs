//! What the wheels of a vehicle touch is let go of once.
//!
//! A vehicle's wheels keep what they touch in an object. The title's
//! function that lets go of it (`title+0x518D310`) reads where it is, ends
//! it, and writes only then that there is none. The task of the vehicle's
//! physics calls it, and so does a script that freezes a vehicle, on another
//! thread and under no lock that both take. Where the second came before the
//! first was through, it ended the same object again, and the title stopped
//! in its own free (`0x80000003` at `title+0x3BF4`), or later, where the
//! memory was somebody else's by then.
//!
//! The function is entered here first, and the object taken out of its place
//! in one step. Whoever gets it ends it, as the title does. The title's
//! function then finds none and does the rest. A thread that is alone does
//! the same work as before, but for the place being empty while the object
//! is ended, and no longer only behind that.
//!
//! The fault and the repair are from Tequila (173a6399 and e27edf59,
//! `vehcontacts.rs`). Mandy has the same (29c90f52, `wheel_contacts.rs`),
//! with the code that ends the object compared too, and a count of how often
//! two met, which this follows. Both are GPL-3.0-or-later.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub(super) const SWITCH: &str = super::RARE_FAULTS;

/// `fn(wheels)`: `push rsi`; `push rdi`; `push rbx`; `sub rsp, 20h`
const LET_GO: usize = 0x518_D310;
const ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
/// `mov rax, [rcx+0C0h]`, the object; `test rax, rax`; `jne` to [`ENDS`];
/// `mov qword [rcx+0C0h], 0`
const LOOKS: usize = LET_GO + ENTRY.len();
const LOOKS_CODE: [u8; 23] = [
    0x48, 0x8B, 0x81, 0xC0, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC0, 0x75, 0x55, 0x48, 0xC7, 0x81, 0xC0,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
/// `mov r8, [rax]`; `mov rsi, rcx`; `mov rcx, rax`; `mov edx, 1`;
/// `call [r8+8]`
const ENDS: usize = LOOKS + 12 + LOOKS_CODE[11] as usize;
const ENDS_CODE: [u8; 18] = [
    0x4C, 0x8B, 0x00, 0x48, 0x89, 0xCE, 0x48, 0x89, 0xC1, 0xBA, 0x01, 0x00, 0x00, 0x00, 0x41, 0xFF,
    0x50, 0x08,
];
const SITES: [(usize, &[u8]); 3] = [(LET_GO, &ENTRY), (LOOKS, &LOOKS_CODE), (ENDS, &ENDS_CODE)];
/// Where the wheels have the object.
const TOUCHED: usize = 0xC0;

/// `fn(wheels)`, the title's function.
type LetGo = unsafe extern "system" fn(usize);
/// `fn(object, 1)`, the second of an object's table: ends the object and
/// gives its memory back.
type End = unsafe extern "system" fn(usize, u32) -> usize;

/// The title's function as it was.
static AS_WAS: AtomicUsize = AtomicUsize::new(0);
/// The wheels whose object is being ended now, each at a place by its
/// address. Only for the count: two vehicles that share a place, or a thread
/// that comes before the note, can at most leave a meeting out of it.
static ENDING: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];
static MET: AtomicU64 = AtomicU64::new(0);

#[cold]
fn met() {
    let times = MET.fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::warn!(
            times,
            "guard: two threads let go of what a vehicle's wheels touch at once; it is ended once ({SWITCH})"
        );
    }
}

/// In place of the title's function.
///
/// # Safety
/// `wheels` are a vehicle's, as the title passes them.
unsafe extern "system" fn let_go(wheels: usize) {
    let place = &ENDING[(wheels >> 4) % ENDING.len()];
    // SAFETY: the title's own call: the pointer is aligned and in the wheels,
    // and the object has its end as the second in its table, which is called
    // as the title does. The original was kept before this could be reached.
    unsafe {
        let touched = AtomicUsize::from_ptr((wheels + TOUCHED) as *mut usize);
        let seen = touched.load(Ordering::SeqCst);
        // Most wheels have none most of the time: those are only read.
        let object = match seen {
            0 => 0,
            _ => touched.swap(0, Ordering::SeqCst),
        };
        if object != 0 {
            place.store(wheels, Ordering::SeqCst);
            let table = *(object as *const usize);
            let end: End = std::mem::transmute(*((table + 8) as *const usize));
            end(object, 1);
            _ = place.compare_exchange(wheels, 0, Ordering::SeqCst, Ordering::Relaxed);
        } else if seen != 0 || place.load(Ordering::SeqCst) == wheels {
            met();
        }
        let as_was: LetGo = std::mem::transmute(AS_WAS.load(Ordering::Acquire));
        as_was(wheels);
    }
}

/// Enters the function of `image` here first.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    let hook = let_go as *const () as usize;
    // SAFETY: the function's first instructions, compared above, whole and
    // with no address in them; the hook takes and gives what the function
    // does; no thread runs the title yet.
    unsafe { crate::detour(image.base + LET_GO, &ENTRY, &[], hook, &AS_WAS) }
        .map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// [`AS_WAS`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// How often the object was ended, and how often with its memory.
    static ENDED: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
    /// Threads that are through the title's function.
    static THROUGH: AtomicUsize = AtomicUsize::new(0);
    /// Whether [`end`] waits for the other thread.
    static MEETS: AtomicUsize = AtomicUsize::new(0);

    fn until(is: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(20);
        while !is() {
            if Instant::now() > end {
                return false;
            }
            std::thread::yield_now();
        }
        true
    }

    /// The object's end. It lasts until the other thread has come this far
    /// too, or is through without.
    extern "system" fn end(_object: usize, memory: u32) -> usize {
        let before = ENDED[0].fetch_add(1, Ordering::SeqCst);
        ENDED[1].fetch_add(memory as usize, Ordering::SeqCst);
        let other = || THROUGH.load(Ordering::SeqCst) != 0 || ENDED[0].load(Ordering::SeqCst) > 1;
        if before == 0 && MEETS.load(Ordering::SeqCst) != 0 {
            assert!(until(other), "the other thread did not come");
        }
        0
    }

    /// The title's function around the code compared. What it does behind
    /// that is counted in the wheels' first word.
    fn stand_in() -> Title {
        let title = Title::new(0x519_0000, &[(0x518_D000, 0x1000)]);
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // lock inc qword [rcx]; add rsp, 20h; pop rbx; pop rdi; pop rsi; ret
        title.write(
            LOOKS + LOOKS_CODE.len(),
            &[
                0xF0, 0x48, 0xFF, 0x01, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0xC3,
            ],
        );
        // mov rcx, rsi; jmp to the place being emptied
        let behind = ENDS + ENDS_CODE.len();
        let emptied = (LOOKS + 12).wrapping_sub(behind + 8) as u32;
        title.write(behind, &[0x48, 0x89, 0xF1, 0xE9]);
        title.write(behind + 4, &emptied.to_le_bytes());
        title
    }

    struct Vehicle {
        wheels: Box<[AtomicUsize; 0x20]>,
        _object: Box<usize>,
        _table: Box<[usize; 2]>,
    }

    impl Vehicle {
        fn new() -> Self {
            let table = Box::new([0, end as *const () as usize]);
            let object = Box::new(table.as_ptr() as usize);
            let wheels = Box::new([const { AtomicUsize::new(0) }; 0x20]);
            wheels[TOUCHED / 8].store(&raw const *object as usize, Ordering::SeqCst);
            Self {
                wheels,
                _object: object,
                _table: table,
            }
        }

        fn let_go(&self, title: Title) {
            // SAFETY: the stand-in's function, or the hook in its place.
            let let_go: LetGo = unsafe { std::mem::transmute(title.base + LET_GO) };
            // SAFETY: wheels as long as a vehicle's up to the object.
            unsafe { let_go(self.wheels.as_ptr() as usize) };
        }

        /// The calls that are through, and what is in the object's place.
        fn after(&self) -> (usize, usize) {
            let at = |n: usize| self.wheels[n].load(Ordering::SeqCst);
            (at(0), at(TOUCHED / 8))
        }
    }

    fn start(meets: bool) {
        for count in ENDED.iter().chain([&THROUGH]) {
            count.store(0, Ordering::SeqCst);
        }
        MEETS.store(meets as usize, Ordering::SeqCst);
    }

    fn ended() -> [usize; 2] {
        ENDED.each_ref().map(|count| count.load(Ordering::SeqCst))
    }

    /// Two threads let go of the same wheels' object, the second while the
    /// first ends it. Gives how often it was ended.
    fn two_at_once(title: Title) -> usize {
        start(true);
        let vehicle = Vehicle::new();
        std::thread::scope(|threads| {
            threads.spawn(|| vehicle.let_go(title));
            assert!(until(|| ended()[0] != 0), "the first did not come");
            vehicle.let_go(title);
            THROUGH.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(vehicle.after(), (2, 0));
        ended()[0]
    }

    #[test]
    fn of_two_threads_one_ends_the_object() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        assert_eq!(two_at_once(title), 2, "the title as it is");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let before = MET.load(Ordering::Relaxed);
        for times in 1..=100 {
            assert_eq!(two_at_once(title), 1);
            assert_eq!(MET.load(Ordering::Relaxed), before + times);
        }
    }

    #[test]
    fn a_thread_that_is_alone_does_what_it_did() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        for guarded in [false, true] {
            if guarded {
                // SAFETY: as above.
                unsafe { install(title.image()) }.unwrap();
            }
            let before = MET.load(Ordering::Relaxed);
            start(false);
            let vehicle = Vehicle::new();
            vehicle.let_go(title);
            assert_eq!((ended(), vehicle.after()), ([1, 1], (1, 0)));
            // Wheels that touch nothing.
            vehicle.let_go(title);
            assert_eq!((ended(), vehicle.after()), ([1, 1], (2, 0)));
            assert_eq!(MET.load(Ordering::Relaxed), before, "nobody met");
        }
    }

    #[test]
    fn one_changed_byte_leaves_the_title_s_function() {
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
