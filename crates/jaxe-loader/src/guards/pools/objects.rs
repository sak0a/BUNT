//! An object of the world goes without a record when there is none left.
//!
//! What stands in the world far away is a short entry. Coming nearer it is
//! made in full, and the title keeps a record of it in a pool of 1,500. It
//! does not ask whether one is free: with none left it ends at `+0x515566B`.
//! One player's game did so again and again at one place of the map, with
//! more traffic and farther detail than the title's own.
//!
//! Only at that stop, the thread goes on at the function's own way out with
//! an empty record. Its one caller looks for that and goes on, and so do the
//! places that ask for the record of an object: the title itself leaves some
//! objects without one. Nothing of the title's code changes, and no record
//! that is there is touched.
//!
//! The stop is from Darner (bc59b57d, `object_room.rs`). The way out, the
//! caller and those who ask are from Coroq (63151de5,
//! `hooks/asset_requests/full.rs`), which changes the title's code there and
//! has run the title's own function that way. Both are GPL-3.0-or-later.

use super::super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(in super::super) const SWITCH: &str = "JAXE_OBJECT_RECORD_GUARD";

/// The stop, and what the title has behind it: `int3`; `xor edi, edi`; `jmp`
const STOP: usize = 0x515_566B;
const STOP_CODE: [u8; 8] = [0xCC, 0x31, 0xFF, 0xE9, 0x65, 0xFD, 0xFF, 0xFF];
/// Where the function leaves with the record in `rcx`.
const LEAVES: usize = 0x515_5654;
/// Its one caller: `call +0x5155340`
const ASKS: usize = 0x4B_DD74;
const ASKS_CODE: [u8; 5] = [0xE8, 0xC7, 0x75, 0xC9, 0x04];
const SITES: [(usize, &[u8]); 2] = [(STOP, &STOP_CODE), (ASKS, &ASKS_CODE)];

/// The flags `xor ecx, ecx` leaves of those it writes: zero and even.
const WRITTEN: u32 = 0x8D5;
const OF_ZERO: u32 = 0x44;

static BASE: AtomicUsize = AtomicUsize::new(0);
static WITHOUT: AtomicU64 = AtomicU64::new(0);

/// # Safety
/// [`super::super::install_guards`]'s contract.
pub(in super::super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    image
        .at(LEAVES, 1)
        .ok_or("the way out is outside the image")?;
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether the thread is at the stop. It then leaves the function with an
/// empty record.
pub(in super::super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !super::super::stopped_at(base + STOP, record, context) {
        return false;
    }
    context.Rcx = 0;
    context.EFlags = context.EFlags & !WRITTEN | OF_ZERO;
    context.Rip = (base + LEAVES) as u64;
    let objects = WITHOUT.fetch_add(1, Ordering::Relaxed) + 1;
    if objects.is_power_of_two() {
        tracing::warn!(
            objects,
            "guard: the title has no record left for an object of the world, which goes without ({SWITCH})"
        );
    }
    true
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;

    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// The function that makes a record, and where the test ends a thread
    /// that was stopped.
    const MAKES: usize = 0x515_5340;
    const GAVE_UP: usize = 0x515_5680;

    /// `fn(whether one is free) -> record`: the record is 9 if one is, and 1
    /// for a thread that was stopped.
    fn stand_in() -> Title {
        let title = Title::new(0x515_6000, &[(ASKS, 16), (MAKES, 16), (LEAVES, 0x40)]);
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // test ecx, ecx; mov ecx, 9; jne LEAVES; jmp STOP
        title.write(MAKES, &[0x85, 0xC9, 0xB9, 9, 0, 0, 0, 0x0F, 0x85]);
        title.write(MAKES + 9, &((LEAVES - MAKES - 13) as i32).to_le_bytes());
        title.write(MAKES + 13, &[0xE9]);
        title.write(MAKES + 14, &((STOP - MAKES - 18) as i32).to_le_bytes());
        title.write(LEAVES, &[0x48, 0x89, 0xC8, 0xC3]); // mov rax, rcx; ret
        title.write(GAVE_UP, &[0xB8, 1, 0, 0, 0, 0xC3]); // mov eax, 1; ret
        title
    }

    #[test]
    fn an_object_without_a_record_does_not_end_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let exits = [(STOP, GAVE_UP)];
        let makes = |free: u32| {
            // SAFETY: a function written by `stand_in`.
            let makes: extern "system" fn(u32) -> u64 =
                unsafe { std::mem::transmute(title.base + MAKES) };
            makes(free)
        };
        let run = || testing::stops(title, &exits, || [makes(1), makes(0), makes(1)]);
        assert_eq!(run(), ([9, 1, 9], 1), "the title's own stop");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let went_on = run();
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(went_on, ([9, 0, 9], 0));
    }

    #[test]
    fn other_code_keeps_its_stop() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(), &SITES, install);
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
        // The caller names the function the stop is in, and Coroq's short jump
        // from behind the stop goes to the way out.
        let by = i32::from_le_bytes(ASKS_CODE[1..].try_into().unwrap());
        assert_eq!((ASKS + 5).wrapping_add_signed(by as isize), MAKES);
        assert_eq!(STOP + 4 - 0x1B, LEAVES);
    }
}
