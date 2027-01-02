//! The probes of bounced light closer together at High (`JAXE_RAY_TRACING=finest`, build 1.0.2.1 only).
//!
//! The title gathers bounced light with probes laid over the picture. Every level has one place of them each 32 pixels,
//! but Ultra each 8. Ultra also traces every reflection at the picture's full size and keeps its light in maps four times
//! as large, which one of the title's programs has no room for: mirrors turn pink or blue. Here High keeps all that is
//! its own, and only its places are 16 pixels apart: four times as many.
//!
//! **No more than a ray can name.** A ray carries its probe's number in 16 bits. With more than 65,536 of them the rays
//! of the rest go to the first ones, and the lower part of the picture is left without bounced light. So in a picture
//! with too many the distance stays the title's. How many lie at one place, one behind the other, is the second number of
//! the level's row. The title makes the probes' maps anew whenever the size of the picture changes, and there it is asked.
//!
//! The row, the function and the limit: Darner 826b9252 and PegasusVI, each on its own; 16 pixels at High: Tequila's
//! `LARP_RT_Q3_PROBES`, which has it at Ultra. All GPL-3.0-or-later. Not seen in the game here.
use std::sync::atomic::{
    AtomicU32, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use jaxe_loader::callhook::{self, Regs};

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// High's row of the levels' table (`crate::reflections`): how many pixels apart the places are, how many lie at one.
const HIGH: usize = 0x06B4_D960;
const OWN: u32 = 32;
const CLOSER: u32 = 16;
/// More at one place than any level can have would be another table.
const DEEPEST: u32 = 16;

/// Makes the probes' maps for a picture and a level; its one argument also tells the two below the picture's sides.
const SETUP: usize = 0x01EE_7BC0;
/// push r15 ; push r14 ; push r13 ; push r12 ; push rsi ; push rdi ; push rbp ; push rbx
const SETUP_PROLOGUE: [u8; 12] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];
const SIDES: [usize; 2] = [0x007B_4DC0, 0x007B_4D80];
/// The title's read of its limit, which is this level's own distance (`picture`'s `probe-spacing` makes it that number):
/// mov r15d, [rip + limit] and mov r15d, 32 ; nop
const LIMIT_READ: usize = 0x01EE_803F;
const LIMIT_READS: [[u8; 7]; 2] = [[0x44, 0x8B, 0x3D, 0x42, 0x5C, 0xC6, 0x04], [0x41, 0xBF, 32, 0, 0, 0, 0x90]];
/// How far apart they are in use, and as the maps were made.
const IN_USE: usize = 0x06B4_DC84;
const MADE: usize = 0x06B4_DC88;

/// A ray can name so many.
const MOST: u64 = 1 << 16;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// Frames until the log is told what the title made of it. 0: nothing to tell.
static TELL: AtomicU32 = AtomicU32::new(0);
const SETTLED: u32 = 120;

fn count(by: u32, deep: u32, sides: [u32; 2]) -> u64 {
    sides.iter().map(|side| u64::from(side.div_ceil(by))).product::<u64>() * u64::from(deep)
}

/// How far apart the places are in a picture with these sides.
fn apart(deep: u32, sides: [u32; 2]) -> u32 {
    if count(CLOSER, deep, sides) <= MOST { CLOSER } else { OWN }
}

/// # Safety
/// `base` is the mapped title image of `size` bytes; no title thread runs yet, and the settings are loaded.
pub unsafe fn install(blake3_hex: &str, base: usize, size: usize) {
    if !crate::settings::rays::finest() {
        return;
    }
    // SAFETY: the caller's.
    match unsafe { place(blake3_hex, base, size) } {
        Ok(deep) => tracing::info!(deep, "light probes: {CLOSER} pixels apart at High where a ray can name them all, {OWN} in the title"),
        Err(why) => tracing::warn!("light probes: as far apart as the title has them: {why}"),
    }
}

/// # Safety
/// As [`install`].
unsafe fn place(blake3_hex: &str, base: usize, size: usize) -> Result<u32, String> {
    if blake3_hex != RETAIL_BUILD {
        return Err("not for this game build (1.0.2.1 only)".into());
    }
    if size <= HIGH + 8 {
        return Err("the image is too small".into());
    }
    // SAFETY: inside the mapped image, on 4 bytes, and nobody runs yet.
    let ([own, deep], read) = unsafe { (*((base + HIGH) as *const [u32; 2]), *((base + LIMIT_READ) as *const [u8; 7])) };
    if own != OWN || !(1..=DEEPEST).contains(&deep) || !LIMIT_READS.contains(&read) {
        return Err(format!("another table or code: {own} pixels, {deep} deep, {read:02x?}"));
    }
    BASE.store(base, Release);
    // SAFETY: the retail image; the hook compares the entry's pushes, which hold no relative operand.
    unsafe { callhook::hook_entry(base + SETUP, &SETUP_PROLOGUE, made) }.map_err(|e| format!("not hooked: {e}"))?;
    Ok(deep)
}

/// Entered where the title makes the probes' maps.
unsafe extern "C" fn made(regs: *mut Regs) {
    let base = BASE.load(Acquire);
    // SAFETY: the title's function with the argument it gave, as it asks them itself first thing; the row lies in its
    // writable data and is read further on by this very call, on this thread.
    let (by, deep, sides) = unsafe {
        let reset = (*regs).rcx as usize;
        let side = |at: usize| std::mem::transmute::<usize, extern "system" fn(usize) -> u32>(base + at)(reset);
        let (sides, row) = (SIDES.map(side), &mut *((base + HIGH) as *mut [u32; 2]));
        row[0] = apart(row[1], sides);
        (row[0], row[1], sides)
    };
    tracing::info!("light probes: {by} pixels apart at High in a picture of {} by {}, {} of them, {deep} deep", sides[0], sides[1], count(by, deep, sides));
    TELL.store(SETTLED, Relaxed);
}

/// Once a frame, between the title's frame graphs. Some frames after the maps were made the log says what is in use, for
/// the title may know a reason of its own against it.
pub(crate) fn frame() {
    if TELL.load(Relaxed) == 0 || TELL.fetch_sub(1, Relaxed) != 1 {
        return;
    }
    let base = BASE.load(Relaxed);
    // SAFETY: two numbers of the title's data that are always there; whole, on 4 bytes.
    let now = [IN_USE, MADE].map(|at| unsafe { ((base + at) as *const u32).read_volatile() });
    tracing::info!("light probes: {} pixels apart in use, maps made for {}", now[0], now[1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_come_closer_only_while_a_ray_can_name_every_one() {
        // At one place four, one behind the other: the largest picture a console draws still has room.
        assert_eq!((apart(4, [2560, 1440]), count(16, 4, [2560, 1440])), (16, 57_600));
        assert_eq!(apart(4, [1920, 1080]), 16);
        assert_eq!((apart(4, [3440, 1440]), count(16, 4, [3440, 1440])), (32, 77_400));
        assert_eq!(apart(4, [3840, 2160]), 32);
        assert_eq!((apart(1, [3840, 2160]), apart(2, [3840, 2160])), (16, 16));
        // Four times as many as the title has, where both sides divide.
        assert_eq!(count(16, 4, [2560, 1472]), 4 * count(32, 4, [2560, 1472]));
        // The last one still has a number, and one more does not.
        assert_eq!((apart(1, [4096, 4096]), apart(1, [4112, 4096])), (16, 32));
        for sides in [[0, 0], [1, 1], [u32::MAX, u32::MAX]] {
            assert!([16, 32].contains(&apart(DEEPEST, sides)), "{sides:?}");
        }
    }

    #[test]
    fn another_build_or_a_small_image_is_left_alone() {
        // SAFETY: neither reads at `base`.
        unsafe {
            assert!(place("other", 0, usize::MAX).is_err());
            assert!(place(RETAIL_BUILD, 0, HIGH).is_err());
        }
    }

    /// The title's function, its two questions and High's row in an image of ours.
    #[test]
    fn the_row_follows_the_picture_each_time_the_maps_are_made() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        const SIZE: usize = 0x06B5_0000;
        // SAFETY: a fresh range of its own; only the pages below are made real.
        let base = unsafe { VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        assert_ne!(base, 0);
        let put = |at: usize, bytes: &[u8]| {
            let page = (base + at) & !0xfff;
            let len = (base + at + bytes.len()).next_multiple_of(0x1000) - page;
            // SAFETY: inside the range reserved above.
            unsafe {
                assert!(!VirtualAlloc(page as *const _, len, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + at) as *mut u8, bytes.len());
            }
        };
        // mov eax, [rcx] ; ret and mov eax, [rcx + 4] ; ret
        put(SIDES[0], &[0x8b, 0x01, 0xc3]);
        put(SIDES[1], &[0x8b, 0x41, 0x04, 0xc3]);
        // The pushes, then: mov eax, [rip + the row] ; the pops ; ret
        let mut code = SETUP_PROLOGUE.to_vec();
        code.extend([0x8b, 0x05]);
        code.extend(((HIGH - (SETUP + code.len() + 4)) as u32).to_le_bytes());
        code.extend([0x5b, 0x5d, 0x5f, 0x5e, 0x41, 0x5c, 0x41, 0x5d, 0x41, 0x5e, 0x41, 0x5f, 0xc3]);
        put(SETUP, &code);
        put(IN_USE, &[0; 8]);
        let row = |own: u32, deep: u32| put(HIGH, &[own.to_le_bytes(), deep.to_le_bytes()].concat());
        // Another table or another read of the limit, and nothing is touched.
        for (own, deep, read) in [(8, 1, LIMIT_READS[0]), (32, 0, LIMIT_READS[0]), (32, 99, LIMIT_READS[1]), (32, 4, [0x90; 7])] {
            row(own, deep);
            put(LIMIT_READ, &read);
            // SAFETY: the image above, which only this test runs.
            assert!(unsafe { place(RETAIL_BUILD, base, SIZE) }.is_err(), "{own} {deep} {read:x?}");
        }
        row(32, 4);
        put(LIMIT_READ, &LIMIT_READS[1]);
        // SAFETY: as above; the code laid out there takes one pointer and gives a number.
        let make = unsafe {
            assert_eq!(place(RETAIL_BUILD, base, SIZE), Ok(4));
            std::mem::transmute::<usize, extern "system" fn(*const [u32; 2]) -> u32>(base + SETUP)
        };
        // What the title reads in the same call is already the picture's.
        for (sides, by) in [([2560, 1440], 16), ([3840, 2160], 32), ([1920, 1080], 16)] {
            assert_eq!(make(&sides), by, "{sides:?}");
        }
        assert_eq!(TELL.load(Relaxed), SETTLED);
        (0..SETTLED + 5).for_each(|_| frame());
        assert_eq!(TELL.load(Relaxed), 0, "told once");
        // SAFETY: the range reserved above, which nobody runs or reads any more.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }
}
