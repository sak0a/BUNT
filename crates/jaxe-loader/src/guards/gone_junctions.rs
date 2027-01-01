//! A vehicle whose road junction is gone drives on without it.
//!
//! The title works out how far a vehicle is from the junction it drives to,
//! and when it will be there (`title+0x4F4A2F0`). It looks up the way into
//! the junction for that, and the lookup gives nothing once the junction is
//! no longer loaded, as in the seconds after the player was put somewhere
//! else. Others who ask look at the answer. This function reads it at once,
//! at four places, and each ends the run with a read of 8Ch.
//!
//! Only when one of the four was made from nothing, the thread goes on where
//! the function goes itself without an answer: past the time, which stays as
//! it was set at the start, to its "not known", or to where it goes for a
//! vehicle that has no way in. No code of the title changes, and a junction
//! that is there is not looked at.
//!
//! The fault, the four places and the ways on are from Tequila (eee046ad,
//! `junctionguard.rs`), which puts a look in front of each read. Mandy
//! answers the same four with the same ways on (d1205768,
//! `title_faults.rs`). Both are GPL-3.0-or-later. What the ways on lead to is
//! their reading. What is checked here is that the code runs from each read
//! to its way on, or from there to the read, instruction by instruction.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = super::RARE_FAULTS;

/// How far into the way in each read is.
const FIELD: usize = 0x8C;

/// A read of the way into a junction, in `rax`.
struct Read {
    at: usize,
    code: [u8; 8],
    /// Where the function goes on without one.
    without: usize,
}
const READS: [Read; 4] = [
    // vdivss xmm0, xmm0, [rax+8Ch]: the time to a junction whose distance is
    // known
    Read {
        at: 0x4F4_A401,
        code: [0xC5, 0xFA, 0x5E, 0x80, 0x8C, 0x00, 0x00, 0x00],
        without: 0x4F4_A419,
    },
    // vsubss xmm6, xmm6, [rax+8Ch]: the distance of a vehicle not yet on its
    // way in
    Read {
        at: 0x4F4_A598,
        code: [0xC5, 0xCA, 0x5C, 0xB0, 0x8C, 0x00, 0x00, 0x00],
        without: NOT_KNOWN,
    },
    // vdivss xmm0, xmm0, [rax+8Ch]: the time to it, looked up anew
    Read {
        at: 0x4F4_A5BB,
        code: [0xC5, 0xFA, 0x5E, 0x80, 0x8C, 0x00, 0x00, 0x00],
        without: NOT_KNOWN,
    },
    // vmovss xmm0, [rax+8Ch]: a vehicle at the first node of its way
    Read {
        at: 0x4F4_A603,
        code: [0xC5, 0xFA, 0x10, 0x80, 0x8C, 0x00, 0x00, 0x00],
        without: 0x4F4_A742,
    },
];
/// The function's end with the answer that neither is known.
const NOT_KNOWN: usize = 0x4F4_A4A3;

/// The image whose reads are answered, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static ANSWERS: AtomicU64 = AtomicU64::new(0);

/// Has [`answered`] take the reads of `image`.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&READS.each_ref().map(|read| (read.at, &read.code[..])))?;
    for read in &READS {
        let [from, to] = [read.at.min(read.without), read.at.max(read.without)];
        image.reads_on(from, to)?;
    }
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether an access violation is one of the reads with no junction. The
/// thread then goes on without one.
pub(super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || context.Rax != 0 {
        return false;
    }
    let here = |read: &&Read| super::read_nothing(base + read.at, FIELD, record, context);
    let Some(read) = READS.iter().find(here) else {
        return false;
    };
    context.Rip = (base + read.without) as u64;
    let answers = ANSWERS.fetch_add(1, Ordering::Relaxed) + 1;
    if answers.is_power_of_two() {
        tracing::warn!(
            answers,
            at = format_args!("title+{:#x}", read.at),
            "guard: a vehicle's road junction was gone, and it drives on without ({SWITCH})"
        );
    }
    true
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;

    /// [`BASE`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// The stand-in's entries, one for each read, and where the test sends a
    /// thread that was stopped.
    const ENTRIES: usize = 0x4F4_A800;
    const GAVE_UP: usize = 0x4F4_A900;
    const STOPPED: u32 = 9;

    /// A way into a junction, as far as it is read.
    #[repr(C)]
    struct WayIn {
        before: [u8; FIELD],
        speed: f32,
    }

    /// Each read as `fn(way in, its number) -> (eax, xmm0)`: 1 from behind the
    /// read, 2 from [`NOT_KNOWN`], 3 and 4 from the two other ways on.
    fn stand_in() -> Title {
        let title = Title::new(0x4F5_0000, &[(0x4F4_A000, 0x1000)]);
        title.write(0x4F4_A000, &[0x90; 0xA00]);
        let ends = |at: usize, eax: u32| {
            title.write(at, &[0xB8]);
            title.write(at + 1, &eax.to_le_bytes());
            title.write(at + 5, &[0xC3]);
        };
        for (n, read) in READS.iter().enumerate() {
            title.write(read.at, &read.code);
            // mov rax, rcx; jmp to the read
            let entry = ENTRIES + 0x10 * n;
            title.write(entry, &[0x48, 0x89, 0xC8, 0xE9]);
            let to = read.at.wrapping_sub(entry + 8) as u32;
            title.write(entry + 4, &to.to_le_bytes());
            ends(read.at + read.code.len(), 1);
        }
        ends(READS[0].without, 3);
        ends(NOT_KNOWN, 2);
        ends(READS[3].without, 4);
        ends(GAVE_UP, STOPPED);
        title
    }

    /// Runs each read on `way_in`: where it ended, and 12 worked with it.
    fn run(title: Title, way_in: *const WayIn) -> [(u32, f32); READS.len()] {
        std::array::from_fn(|n| {
            let (mut zero, mut six) = (12.0f32, 12.0f32);
            let ended: u64;
            // SAFETY: the stand-in's code, which changes these registers alone
            // and returns.
            unsafe {
                std::arch::asm!(
                    "call {entry}",
                    entry = in(reg) title.base + ENTRIES + 0x10 * n,
                    in("rcx") way_in,
                    lateout("rax") ended,
                    inout("xmm0") zero,
                    inout("xmm6") six,
                );
            }
            (ended as u32, if n == 1 { six } else { zero })
        })
    }

    #[test]
    fn a_vehicle_whose_junction_is_gone_goes_on_without_it() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let exits = READS.each_ref().map(|read| (read.at, GAVE_UP));
        let gone = std::ptr::null();
        let (ends, stopped) = testing::stops(title, &exits, || run(title, gone));
        assert_eq!(stopped, 4, "the title as it is");
        assert!(ends.iter().all(|&(end, _)| end == STOPPED));
        let way_in = WayIn {
            before: [0; FIELD],
            speed: 4.0,
        };
        let there = run(title, &way_in);
        assert_eq!(there, [(1, 3.0), (1, 8.0), (1, 3.0), (1, 4.0)]);

        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let before = ANSWERS.load(Ordering::Relaxed);
        let (ends, stopped) = testing::stops(title, &exits, || run(title, gone));
        assert_eq!(stopped, 0);
        // What was worked out so far stays as it was.
        assert_eq!(ends, [(3, 12.0), (2, 12.0), (2, 12.0), (4, 12.0)]);
        assert_eq!(ANSWERS.load(Ordering::Relaxed), before + 4);
        assert_eq!(run(title, &way_in), there);
        // A way in that is somewhere, but not in memory, is not nothing.
        let nowhere = (title.base + 0x1000) as *const WayIn;
        let (_, stopped) = testing::stops(title, &exits, || run(title, nowhere));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(stopped, 4);
    }

    #[test]
    fn one_changed_byte_leaves_the_reads_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let sites = READS.each_ref().map(|read| (read.at, &read.code[..]));
        refuses_every_changed_byte(stand_in(), &sites, install);
        // `mov rax, imm64` right in front of a way on: nothing starts there.
        let title = stand_in();
        title.write(READS[3].without - 1, &[0x48, 0xB8]);
        // SAFETY: as above.
        assert!(unsafe { install(title.image()) }.is_err());
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }
}
