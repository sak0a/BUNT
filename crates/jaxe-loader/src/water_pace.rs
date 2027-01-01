//! Shallow water at the console's pace (`water-pace` of `JAXE_PICTURE_FIXES`, build 1.0.2.1 only).
//!
//! The title works out the waves at a beach, in a pool and round whoever wades through them on the card, one step a
//! frame, and every step is a thirtieth of a second, a number in its code (+0xaa2a00). A console draws thirty
//! frames a second, so there the waves keep time. At 60 they run twice as fast, at 120 four times.
//!
//! Here a step is the time since the frame before, a thirtieth at the most: after a pause, or below 30 frames a
//! second, the water is as slow as it is on the console. Three calls are turned. The first does all the waters
//! of a frame, and the time is taken there. The other two are the passes of one water: one gets its step in
//! `xmm3`, the other at the address in `r9`, a number of the caller's own. Both go on to the title's function
//! with every other argument as it was.
//!
//! Cause and places: Xiaohu 4.2.0 and LarpSandwich Native, by way of Tequila 89a0481f and Mandy 762c88a6, all
//! GPL-3.0-or-later.
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use crate::detour::{self, DetourError};

/// A direct call of five bytes: where it is and the function it names.
type Call = (usize, usize);
const FRAME: Call = (0x262_66f3, 0x2e7_86f0);
const FIRST_PASS: Call = (0xaa_2a63, 0x88_d4f0);
const SECOND_PASS: Call = (0xaa_2a9a, 0xaa_2d40);

/// The title's step in seconds, the longest there is, and the shortest, for two frames that begin at once.
const LONGEST: f32 = 1.0 / 30.0;
const SHORTEST: f32 = 0.001;

/// The step of this frame (an `f32`'s bits). The thread that records a frame's waters sets it first.
static STEP: AtomicU32 = AtomicU32::new(LONGEST.to_bits());
static FRAME_TITLE: AtomicUsize = AtomicUsize::new(0);
static FIRST_TITLE: AtomicUsize = AtomicUsize::new(0);
static SECOND_TITLE: AtomicUsize = AtomicUsize::new(0);

fn bytes((at, to): Call) -> [u8; 5] {
    let mut code = [0xe8; 5];
    code[1..].copy_from_slice(&(to as i32 - (at as i32 + 5)).to_le_bytes());
    code
}

/// The step `after_us` microseconds behind the last frame's waters; none: the first.
fn step(after_us: Option<u64>) -> f32 {
    after_us
        .map_or(LONGEST, |us| us as f32 / 1e6)
        .clamp(SHORTEST, LONGEST)
}

extern "system" fn frame(waters: usize, list: usize) {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    /// The time of the last frame's waters behind [`START`], one more than the microseconds. 0: none yet.
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = START.elapsed().as_micros() as u64 + 1;
    let last = LAST.swap(now, Relaxed);
    STEP.store(
        step((last != 0).then(|| now.saturating_sub(last))).to_bits(),
        Relaxed,
    );
    // SAFETY: the function this call named, with its own two arguments.
    unsafe {
        let title: extern "system" fn(usize, usize) =
            std::mem::transmute(FRAME_TITLE.load(Relaxed));
        title(waters, list);
    }
}

#[unsafe(naked)]
extern "system" fn first_pass() {
    core::arch::naked_asm!(
        "movss xmm3, dword ptr [rip + {step}]",
        "jmp qword ptr [rip + {title}]",
        step = sym STEP,
        title = sym FIRST_TITLE,
    )
}

#[unsafe(naked)]
extern "system" fn second_pass() {
    core::arch::naked_asm!(
        "mov eax, dword ptr [rip + {step}]",
        "mov dword ptr [r9], eax",
        "jmp qword ptr [rip + {title}]",
        step = sym STEP,
        title = sym SECOND_TITLE,
    )
}

/// # Safety
/// As `picture::place`: `[base, base + size)` is mapped memory whose code no thread executes.
pub(crate) unsafe fn place(base: usize, size: usize) -> Result<(), DetourError> {
    let calls = [
        (FRAME, &FRAME_TITLE, frame as *const () as usize),
        (FIRST_PASS, &FIRST_TITLE, first_pass as *const () as usize),
        (
            SECOND_PASS,
            &SECOND_TITLE,
            second_pass as *const () as usize,
        ),
    ];
    for (call, ..) in calls {
        // SAFETY: inside the mapped image, asked first.
        if call.0 + 5 > size || unsafe { *((base + call.0) as *const [u8; 5]) } != bytes(call) {
            return Err(DetourError::OtherCode(base + call.0));
        }
    }
    for (call, title, ours) in calls {
        title.store(base + call.1, Relaxed);
        // SAFETY: a direct call of the title's, compared above; ours goes on to the function it named. If a later
        // one cannot be turned, those before it hand on the longest step, which is the title's own.
        unsafe { detour::call_site(base + call.0, &bytes(call), ours) }?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::tests::Image;

    #[test]
    fn ten_seconds_of_water_take_ten_seconds_at_any_frame_rate() {
        for fps in [30u64, 48, 60, 144, 300] {
            let at = |n: u64| n * 1_000_000 / fps;
            let gone: f32 = (1..=10 * fps).map(|n| step(Some(at(n) - at(n - 1)))).sum();
            assert!((gone - 10.0).abs() < 0.02, "{fps}: {gone}");
            // The title's: a thirtieth in each.
            let title = (10 * fps) as f32 * LONGEST;
            assert!((title - 10.0 * fps as f32 / 30.0).abs() < 0.02);
        }
        assert_eq!(
            [step(None), step(Some(3_000_000)), step(Some(0))],
            [LONGEST, LONGEST, SHORTEST]
        );
    }

    /// The bytes the two sources compare.
    #[test]
    fn the_calls_are_the_titles() {
        assert_eq!(bytes(FRAME), [0xe8, 0xf8, 0x1f, 0x85, 0x00]);
        assert_eq!(bytes(FIRST_PASS), [0xe8, 0x88, 0xaa, 0xde, 0xff]);
        assert_eq!(bytes(SECOND_PASS), [0xe8, 0xa1, 0x02, 0x00, 0x00]);
    }

    /// The three calls in an image of ours, and in the place of the title's functions some that say what they got.
    #[test]
    fn both_passes_get_the_step_and_keep_their_other_arguments() {
        let image = Image::new();
        for call in [FRAME, FIRST_PASS, SECOND_PASS] {
            image.put(call.0, &bytes(call));
            image.put(call.0 + 5, &[0xc3]);
        }
        // One byte that is not the title's, and nothing is written.
        image.put(SECOND_PASS.0 + 1, &[0xa2]);
        // SAFETY: pages of the test's image.
        assert!(unsafe { place(image.0, crate::picture::tests::SIZE) }.is_err());
        assert_eq!(image.at::<5>(FRAME.0), bytes(FRAME));
        image.put(SECOND_PASS.0 + 1, &[0xa1]);
        // mov [rcx], rdx ; ret
        image.put(FRAME.1, &[0x48, 0x89, 0x11, 0xc3]);
        // lea rax, [rcx+rdx] ; add rax, r8 ; movd r9d, xmm3 ; shl rax, 32 ; or rax, r9 ; ret
        let takes = [
            0x48, 0x8d, 0x04, 0x11, 0x4c, 0x01, 0xc0, 0x66, 0x41, 0x0f, 0x7e, 0xd9, 0x48, 0xc1,
            0xe0, 0x20, 0x4c, 0x09, 0xc8, 0xc3,
        ];
        image.put(FIRST_PASS.1, &takes);
        // lea rax, [rcx+rdx] ; add rax, r8 ; mov r9d, [r9] ; shl rax, 32 ; or rax, r9 ; ret
        let reads = [
            0x48, 0x8d, 0x04, 0x11, 0x4c, 0x01, 0xc0, 0x45, 0x8b, 0x09, 0x48, 0xc1, 0xe0, 0x20,
            0x4c, 0x09, 0xc8, 0xc3,
        ];
        image.put(SECOND_PASS.1, &reads);
        // SAFETY: as above.
        unsafe { place(image.0, crate::picture::tests::SIZE) }.unwrap();
        // SAFETY: code of the test's image: a call that we turned, and `ret`. Each keeps the 32 bytes that the
        // function it goes on to may use, which are the caller's own there as well.
        let (first, second, wrote) = unsafe {
            let called = |at: usize| (image.0 + at) as *const ();
            let frame: extern "system" fn(*mut usize, usize) =
                std::mem::transmute(frame as *const ());
            let (mut wrote, mut time) = (0usize, LONGEST.to_bits());
            std::thread::sleep(std::time::Duration::from_millis(2));
            frame(&mut wrote, 7);
            STEP.store(0.0125f32.to_bits(), Relaxed);
            let takes: extern "system" fn(usize, usize, usize, f32) -> u64 =
                std::mem::transmute(called(FIRST_PASS.0));
            let reads: extern "system" fn(usize, usize, usize, *mut u32) -> u64 =
                std::mem::transmute(called(SECOND_PASS.0));
            let first = takes(1, 2, 3, LONGEST);
            let second = reads(4, 5, 6, &mut time);
            assert_eq!(time, 0.0125f32.to_bits());
            (first, second, wrote)
        };
        let (mine, high) = (u64::from(0.0125f32.to_bits()), |n: u64| n << 32);
        assert_eq!((first, second, wrote), (high(6) | mine, high(15) | mine, 7));
    }
}
