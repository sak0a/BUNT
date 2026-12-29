//! A character whose shape is gone has its legs set on the ground as if the
//! shape had no height of its own.
//!
//! Six functions that set a character's legs on the ground read how high its
//! shape stands (`[shape+28h]`). The shape's address is a field (928h) of a
//! part of the character that stays while the shape is taken away, when the
//! character is put together anew. Other functions of the title look whether
//! there is a shape, these do not, and the read of address 28h ends the game.
//!
//! At these six reads, and only when the address is 28h with nothing in
//! `rax`, the read is done again from an object that is all zeros. The height
//! is then 0 and the function goes on. None of the six reads `rax` again
//! before it is written. A shape that is there is read as before, and no code
//! of the title changes.
//!
//! The fault was worked out by the PengVIn authors. The six places and the
//! answer 0 are those of LarpCity (3d150012, `empty_reads.rs`), which this
//! follows, and of the Linux port (JaxeMaster, 67dc9c94, `leg_ik_bound.rs`),
//! which looks at the address in eleven stubs instead. Both are
//! GPL-3.0-or-later.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = "JAXE_LEG_IK_GUARD";

/// The height in a shape.
const HEIGHT: usize = 0x28;
/// Where each function loads the shape's address into `rax`, and its code
/// from there to the end of the read, whose length is the last number.
const READS: [(usize, &[u8], usize); 6] = [
    // mov rax, [rax+928h]; vfmsub213ss xmm1, xmm6, xmm0;
    // vaddss xmm0, xmm1, [rax+28h]
    (
        0x202_1659,
        &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC4, 0xE2, 0x49, 0xAB, 0xC8, 0xC5, 0xF2,
            0x58, 0x40, 0x28,
        ],
        5,
    ),
    // The same with xmm7.
    (
        0xD_644C,
        &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC4, 0xE2, 0x41, 0xAB, 0xC8, 0xC5, 0xF2,
            0x58, 0x40, 0x28,
        ],
        5,
    ),
    // mov rax, [rax+928h]; vmovss xmm11, [rax+28h]
    (
        0x340_A482,
        &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0x7A, 0x10, 0x58, 0x28,
        ],
        5,
    ),
    // The same into xmm10.
    (
        0xD_181C,
        &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0x7A, 0x10, 0x50, 0x28,
        ],
        5,
    ),
    // mov rax, [r14+928h]; vmulps xmm0, xmm0, xmm6;
    // vbroadcastss xmm1, [rax+28h]
    (
        0xC_AA76,
        &[
            0x49, 0x8B, 0x86, 0x28, 0x09, 0x00, 0x00, 0xC5, 0xF8, 0x59, 0xC6, 0xC4, 0xE2, 0x79,
            0x18, 0x48, 0x28,
        ],
        6,
    ),
    // mov rax, [rax+928h]; vshufpd xmm0, xmm7, xmm7, 1;
    // vaddss xmm0, xmm0, [rax+28h]
    (
        0x202_6FD2,
        &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0xC1, 0xC6, 0xC7, 0x01, 0xC5, 0xFA,
            0x58, 0x40, 0x28,
        ],
        5,
    ),
];

/// A shape of no height.
#[repr(C, align(64))]
struct Zeros([u8; 64]);
static ZEROS: Zeros = Zeros([0; 64]);

/// The image whose reads are answered, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static ANSWERS: AtomicU64 = AtomicU64::new(0);

/// Has [`answered`] take the reads of `image`.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&READS.map(|(at, code, _)| (at, code)))?;
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether an access violation is one of the reads with no shape. It is then
/// done again from [`ZEROS`].
pub(super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    let here = |&(at, code, read): &(usize, &[u8], usize)| {
        super::read_nothing(base + at + code.len() - read, HEIGHT, record, context)
    };
    if base == 0 || context.Rax != 0 || !READS.iter().any(here) {
        return false;
    }
    context.Rax = &raw const ZEROS as u64;
    let answers = ANSWERS.fetch_add(1, Ordering::Relaxed) + 1;
    if answers.is_power_of_two() {
        tracing::warn!(
            answers,
            "guard: a character's shape was gone while its legs were set on the ground; the title goes on with a height of 0 ({SWITCH})"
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

    /// The six pieces of code, each with a `ret` behind it.
    fn stand_in() -> Title {
        let title = Title::new(0x340_B000, &READS.map(|(at, _, _)| (at, 0x40)));
        for (at, code, _) in READS {
            title.write(at, code);
            title.write(at + code.len(), &[0xC3]);
        }
        title
    }

    /// Registers the code reads or writes: xmm0, 1, 7, 10 and 11.
    type Numbers = [[f32; 4]; 5];

    /// Runs the code at a read for a part whose shape is at `shape`.
    fn set_legs(title: Title, at: usize, shape: *const f32) -> Numbers {
        let mut part = vec![0usize; 0x930 / 8];
        part[0x928 / 8] = shape as usize;
        let given = [
            [1.5f32, 2.5, -3.5, 4.5],
            [0.75, 8.0, 16.0, 32.0],
            [5.0, 6.0, 7.0, 8.0],
        ];
        let mut out: Numbers = [[0.0; 4]; 5];
        // SAFETY: the code at `at` reads the part and the shape and returns. It
        // changes `rax` and the registers named. xmm6 is given back.
        unsafe {
            std::arch::asm!(
                "sub rsp, 0x20",
                "movups [rsp], xmm6",
                "movups xmm0, [{given}]",
                "movups xmm1, [{given} + 0x10]",
                "movups xmm7, [{given} + 0x20]",
                "movups xmm6, [{given} + 0x10]",
                "call {code}",
                "movups [{out}], xmm0",
                "movups [{out} + 0x10], xmm1",
                "movups [{out} + 0x20], xmm7",
                "movups [{out} + 0x30], xmm10",
                "movups [{out} + 0x40], xmm11",
                "movups xmm6, [rsp]",
                "add rsp, 0x20",
                code = in(reg) title.base + at,
                given = in(reg) given.as_ptr(),
                out = in(reg) out.as_mut_ptr(),
                inout("rax") part.as_ptr() => _,
                in("r14") part.as_ptr(),
                inout("xmm10") 0.0f32 => _,
                inout("xmm11") 0.0f32 => _,
                out("xmm0") _, out("xmm1") _, out("xmm7") _,
            );
        }
        out
    }

    #[test]
    fn a_character_without_a_shape_has_its_legs_set_as_with_no_height() {
        let here = std::arch::is_x86_feature_detected!("avx")
            && std::arch::is_x86_feature_detected!("fma");
        if !here {
            return;
        }
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let shape = |height: f32| {
            let mut shape = [f32::NAN; 16];
            shape[HEIGHT / 4] = height;
            shape
        };
        let (flat, tall) = (shape(0.0), shape(2.0));
        let exits = READS.map(|(at, code, read)| (at + code.len() - read, at + code.len()));
        let all = |shape: *const f32| READS.map(|(at, _, _)| set_legs(title, at, shape));
        let none = std::ptr::null();
        let (_, stopped) = testing::stops(title, &exits, || all(none));
        assert_eq!(stopped, 6, "the title as it is");
        let as_it_was = (all(flat.as_ptr()), all(tall.as_ptr()));
        assert!(
            (0..6).all(|n| as_it_was.0[n] != as_it_was.1[n]),
            "the height counts"
        );

        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let (gone, stopped) = testing::stops(title, &exits, || all(none));
        let with_shape = (all(flat.as_ptr()), all(tall.as_ptr()));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(stopped, 0);
        assert_eq!(gone, as_it_was.0);
        assert_eq!(with_shape, as_it_was, "a shape that is there");
    }

    #[test]
    fn only_a_read_of_nothing_at_one_of_the_six_is_answered() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        // SAFETY: the stand-in, which nothing runs.
        unsafe { install(title.image()) }.unwrap();
        // SAFETY: plain data.
        let (mut context, mut record): (CONTEXT, EXCEPTION_RECORD) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        let at = title.base + READS[0].0 + 12;
        context.Rip = at as u64;
        record.ExceptionCode = windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
        record.ExceptionAddress = at as *mut _;
        record.NumberParameters = 2;
        record.ExceptionInformation[1] = HEIGHT;
        let answers = |change: &dyn Fn(&mut EXCEPTION_RECORD, &mut CONTEXT)| {
            let (mut record, mut context) = (record, context);
            change(&mut record, &mut context);
            let rax = context.Rax;
            let answered = answered(&record, &mut context);
            assert_eq!(answered, context.Rax != rax);
            answered
        };
        assert!(answers(&|_, _| {}));
        assert!(
            !answers(&|_, c| c.Rax = 8),
            "an address that is not nothing"
        );
        assert!(!answers(&|r, _| r.ExceptionInformation[1] = 0x30));
        assert!(!answers(&|r, _| r.ExceptionInformation[0] = 1), "a write");
        assert!(!answers(&|r, c| {
            r.ExceptionAddress = (at - 5) as *mut _;
            c.Rip -= 5;
        }));
        BASE.store(0, Ordering::Relaxed);
        assert!(!answers(&|_, _| {}), "not installed");
    }

    #[test]
    fn one_changed_byte_leaves_the_reads_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let sites = READS.map(|(at, code, _)| (at, code));
        refuses_every_changed_byte(stand_in(), &sites, install);
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }
}
