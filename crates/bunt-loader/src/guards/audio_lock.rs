//! A mixer without an output gives its lock back.
//!
//! The title's mixer (`title+0x5267720`) takes the lock of its output
//! streams and, if there is none, returns with the lock still held
//! (`title+0x5267747`). It has none when the default playback device could not
//! be set up. The next thread that mixes then waits for good, the commands
//! for the sound pile up, and the title ends itself when they are full
//! (`title+0x4DCBC9D`), some 15 seconds into the run.
//!
//! The mixer has a second way out (`title+0x5267C7F`) that gives the lock
//! back and undoes the same frame. The early return's jump goes there now.
//! The title then runs without sound, and the log says so and what to try.
//! With an output that jump is not taken.
//!
//! The fault and the way out are in LarpCity (`hooks.rs`,
//! `audio_mix_unlock`), which saw it on one PC, in larp-more-better and in
//! LNX (f3f0899, `audiolock.rs`), all GPL-3.0-or-later. The lock and the
//! function that gives it back are the ones [`super::stale_job`] reads in
//! other code.

use super::Image;
use crate::callhook::{Regs, hook_entry};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const SWITCH: &str = "BUNT_AUDIO_LOCK_GUARD";

/// `je` to the return that keeps the lock.
const EARLY: usize = 0x526_7747;
const EARLY_CODE: [u8; 6] = [0x0F, 0x84, 0xAE, 0x05, 0x00, 0x00];
/// `mov rcx, rdi`; `add rsp, 468h`; `pop rbx`, `rbp`, `rdi`, `rsi`, `r12` to
/// `r15`; `vzeroupper`; `jmp` to the function that gives the lock back.
const UNLOCKS: usize = 0x526_7C7F;
const UNLOCKS_CODE: [u8; 30] = [
    0x48, 0x89, 0xF9, 0x48, 0x81, 0xC4, 0x68, 0x04, 0x00, 0x00, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C,
    0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC5, 0xF8, 0x77, 0xE9, 0x13, 0x5E, 0xB3, 0xFF,
];
/// `fn(engine, whether there is no output)`: `push rsi`, `rdi`, `rbx`;
/// `sub rsp, 20h`.
const NO_OUTPUT: usize = 0x5A6_5430;
const NO_OUTPUT_CODE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
const SITES: [(usize, &[u8]); 3] = [
    (EARLY, &EARLY_CODE),
    (UNLOCKS, &UNLOCKS_CODE),
    (NO_OUTPUT, &NO_OUTPUT_CODE),
];

/// [`EARLY_CODE`] with the way to [`UNLOCKS`].
const fn unlocking() -> [u8; 6] {
    let by = ((UNLOCKS - EARLY - EARLY_CODE.len()) as u32).to_le_bytes();
    [EARLY_CODE[0], EARLY_CODE[1], by[0], by[1], by[2], by[3]]
}

/// Whether the title has said that it has no output.
static SILENT: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn output(regs: *mut Regs) {
    // SAFETY: what the title's code had on entry.
    let silent = unsafe { (*regs).rdx } & 0xFF != 0;
    if SILENT.swap(silent, Ordering::Relaxed) == silent {
        return;
    }
    if silent {
        tracing::warn!(
            "guard: the title could not set up the default playback device and runs without sound. Choose another one in Windows, or turn its spatial sound on and off again, then start again ({SWITCH})"
        );
    } else {
        tracing::info!("guard: the title has a playback device again ({SWITCH})");
    }
}

/// Aims the early return of `image` at the other way out.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    // SAFETY: a jump and a function's first instructions, which are whole and
    // name no address, both compared, in code that does not run yet. The jump
    // stays in its function, with the frame of the return it leaves.
    unsafe {
        hook_entry(image.base + NO_OUTPUT, &NO_OUTPUT_CODE, output)
            .map_err(|why| why.to_string())?;
        crate::patch(image.base + EARLY, &EARLY_CODE, &unlocking()).map_err(|why| why.to_string())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;

    /// [`SILENT`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    const MIX: usize = 0x526_7720;
    /// Where [`EARLY_CODE`] and [`UNLOCKS_CODE`] go.
    const KEEPS: usize = EARLY + 6 + 0x5AE;
    const UNLOCK: usize = 0x4D9_DAB0;

    /// The mixer's streams: their lock, how often they were mixed, and how
    /// many there are at 52Ch.
    type Streams = [u32; 0x530 / 4];

    /// The two functions, with the title's code where it is known.
    fn stand_in() -> Title {
        let title = Title::new(
            0x5A6_6000,
            &[(MIX, 0x700), (UNLOCK, 0x10), (NO_OUTPUT, 0x20)],
        );
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // push r15, r14, r13, r12, rsi, rdi, rbp, rbx; sub rsp, 468h;
        // mov rdi, rcx; inc dword [rdi], the lock; a nop of 8 bytes;
        // cmp dword [rdi+52Ch], 0
        let head = [
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC, 0x68, 0x04, 0x00, 0x00, 0x48, 0x89, 0xCF, 0xFF, 0x07, 0x0F, 0x1F, 0x84, 0x00, 0,
            0, 0, 0, 0x83, 0xBF, 0x2C, 0x05, 0x00, 0x00, 0x00,
        ];
        assert_eq!(MIX + head.len(), EARLY);
        title.write(MIX, &head);
        // inc dword [rdi+4], the mix; jmp to the way out
        title.write(EARLY + 6, &[0xFF, 0x47, 0x04, 0xE9]);
        let by = (UNLOCKS - EARLY - 14) as u32;
        title.write(EARLY + 10, &by.to_le_bytes());
        // The same frame undone, and ret.
        title.write(KEEPS, &UNLOCKS_CODE[3..25]);
        title.write(KEEPS + 22, &[0xC3]);
        // dec dword [rcx]; ret
        title.write(UNLOCK, &[0xFF, 0x09, 0xC3]);
        // movzx eax, dl; add rsp, 20h; pop rbx, rdi, rsi; ret
        title.write(
            NO_OUTPUT + 7,
            &[
                0x0F, 0xB6, 0xC2, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0xC3,
            ],
        );
        title
    }

    /// The lock and the mixes behind one call with so many streams.
    fn mix(title: Title, count: u32) -> [u32; 2] {
        // SAFETY: the stand-in's function.
        let mix: extern "system" fn(*mut Streams) =
            unsafe { std::mem::transmute(title.base + MIX) };
        let mut streams: Streams = [0; 0x530 / 4];
        streams[0x52C / 4] = count;
        mix(&mut streams);
        [streams[0], streams[1]]
    }

    #[test]
    fn a_mixer_without_an_output_gives_its_lock_back() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        assert_eq!(mix(title, 0), [1, 0], "the title as it is");
        assert_eq!(mix(title, 2), [0, 1]);
        // SAFETY: the stand-in, which nothing runs now.
        unsafe { install(title.image()) }.unwrap();
        assert_eq!(mix(title, 0), [0, 0]);
        assert_eq!(mix(title, 2), [0, 1], "with an output, as before");
    }

    #[test]
    fn the_title_still_hears_that_there_is_no_output() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        // SAFETY: the stand-in, which nothing runs now.
        unsafe { install(title.image()) }.unwrap();
        // SAFETY: the stand-in's function.
        let no_output: extern "system" fn(usize, u32) -> u32 =
            unsafe { std::mem::transmute(title.base + NO_OUTPUT) };
        // Only the low byte is the answer.
        for (given, silent) in [(1, true), (0x101, true), (0x100, false), (0, false)] {
            assert_eq!(no_output(0, given), given & 0xFF);
            assert_eq!(SILENT.load(Ordering::Relaxed), silent, "{given:#x}");
        }
    }

    #[test]
    fn the_two_ways_out_are_in_the_same_function() {
        let to = |at: usize, code: &[u8]| {
            let by = i32::from_le_bytes(code[code.len() - 4..].try_into().unwrap());
            (at + code.len()).wrapping_add_signed(by as isize)
        };
        assert_eq!(to(EARLY, &EARLY_CODE), KEEPS);
        assert_eq!(to(EARLY, &unlocking()), UNLOCKS);
        assert_eq!(to(UNLOCKS, &UNLOCKS_CODE), UNLOCK);
        // The way out ends where the return's frame is undone soon after.
        assert!(KEEPS - UNLOCKS - UNLOCKS_CODE.len() < 0x80);
    }

    #[test]
    fn one_changed_byte_leaves_the_mixer_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
