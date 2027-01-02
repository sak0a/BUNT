//! Three questions about a part that is not there get the answer for an empty
//! one.
//!
//! Two short functions of the title look a part of an entity up and read a
//! flag in it without a look whether there is one: is the part inactive
//! (`title+0x69af23`), and does a character writhe on the ground
//! (`title+0x44f41a4`). The title's walk through its loaded rooms takes a
//! room's box, 70h into the room, at a place that may have no room yet
//! (`title+0x50e732e`). Each of these reads ends the game.
//!
//! At these three reads, and only with the address that nothing gives, the
//! read is done again from a part that is all zeros, or from a box with no
//! room in it. The part is then inactive, the character does not writhe, and
//! the walk's next test passes over the box as over any other empty one.
//! None of the three reads the address again behind that. A part that is
//! there is read as before, and no code of the title changes.
//!
//! The faults were worked out by the PengVIn authors (2aba0df3). The places
//! and the answers are the same in LarpCity (3d150012, `empty_reads.rs`),
//! which this follows, in the Linux port (JaxeMaster, 73de5e48,
//! `entity_components.rs` and `x3d_fixes.rs`) and in Suspect (ba759788,
//! `entity_components.rs` and `interior_bounds.rs`), which look at the
//! address in stubs instead. All are GPL-3.0-or-later.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = "BUNT_MISSING_PART_GUARD";

/// `test byte ptr [rax+20h], 1`; `sete al`
const INACTIVE: usize = 0x69_AF23;
const INACTIVE_CODE: [u8; 7] = [0xF6, 0x40, 0x20, 0x01, 0x0F, 0x94, 0xC0];
/// `mov al, [rax+0E5Dh]`; `and al, 40h`; `shr al, 6`
const WRITHES: usize = 0x44F_41A4;
const WRITHES_CODE: [u8; 11] = [
    0x8A, 0x80, 0x5D, 0x0E, 0x00, 0x00, 0x24, 0x40, 0xC0, 0xE8, 0x06,
];
/// `mov rcx, [rbx+r13+188h]`, a call of [`BOX_OF`], the read of both corners
/// (`vmovaps xmm1, [rax]`, `vmovaps xmm2, [rax+10h]`), and the test that goes
/// to the next place unless the first is not past the second on three axes.
const WALK: usize = 0x50E_7321;
const WALK_CODE: [u8; 41] = [
    0x4A, 0x8B, 0x8C, 0x2B, 0x88, 0x01, 0x00, 0x00, 0xE8, 0xE2, 0x02, 0x00, 0x00, 0xC5, 0xF8, 0x28,
    0x08, 0xC5, 0xF8, 0x28, 0x50, 0x10, 0xC5, 0xF0, 0xC2, 0xC2, 0x02, 0xC5, 0xF8, 0x50, 0xC0, 0xF6,
    0xD0, 0xA8, 0x07, 0x0F, 0x85, 0x9C, 0x00, 0x00, 0x00,
];
const CORNER: usize = WALK + 13;
/// `lea rax, [rcx+70h]`; `ret`
const BOX_OF: usize = 0x50E_7610;
const BOX_OF_CODE: [u8; 5] = [0x48, 0x8D, 0x41, 0x70, 0xC3];
const SITES: [(usize, &[u8]); 4] = [
    (INACTIVE, &INACTIVE_CODE),
    (WRITHES, &WRITHES_CODE),
    (WALK, &WALK_CODE),
    (BOX_OF, &BOX_OF_CODE),
];

/// A read of a part that may be missing.
struct Read {
    at: usize,
    /// `rax` there with no part, and how far from it the read is.
    rax: usize,
    field: usize,
    /// The address that is read from then.
    instead: fn() -> usize,
    what: &'static str,
}
const READS: [Read; 3] = [
    Read {
        at: INACTIVE,
        rax: 0,
        field: 0x20,
        instead: || &raw const ZEROS as usize,
        what: "an entity was asked whether a part is inactive that it does not have: yes",
    },
    Read {
        at: WRITHES,
        rax: 0,
        field: 0xE5D,
        instead: || &raw const ZEROS as usize,
        what: "a character without that part was asked whether it writhes: no",
    },
    Read {
        at: CORNER,
        rax: BOX_OF_CODE[3] as usize,
        field: 0,
        instead: || &raw const NO_ROOM as usize,
        what: "a place without a room was passed over",
    },
];

/// A part of zeros, longer than the farthest field read.
#[repr(C, align(64))]
struct Zeros([u8; 0xE80]);
static ZEROS: Zeros = Zeros([0; 0xE80]);

/// Two corners, on a boundary the title's reads need.
#[repr(C, align(64))]
struct Corners([[f32; 4]; 2]);
/// The first is past the second on each axis.
static NO_ROOM: Corners = Corners([[1.0, 1.0, 1.0, 0.0], [-1.0, -1.0, -1.0, 0.0]]);

/// The image whose reads are answered, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static ANSWERS: [AtomicU64; READS.len()] = [const { AtomicU64::new(0) }; READS.len()];

/// Has [`answered`] take the reads of `image`.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether an access violation is one of the reads with no part. It is then
/// done again from what stands for one.
pub(super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    let here = |read: &Read| {
        context.Rax == read.rax as u64
            && super::read_nothing(base + read.at, read.rax + read.field, record, context)
    };
    let Some(n) = READS.iter().position(here) else {
        return false;
    };
    context.Rax = (READS[n].instead)() as u64;
    let answers = ANSWERS[n].fetch_add(1, Ordering::Relaxed) + 1;
    if answers.is_power_of_two() {
        tracing::warn!(answers, "guard: {} ({SWITCH})", READS[n].what);
    }
    true
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;

    /// [`BASE`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// Where the walk goes for the next place.
    const NEXT: usize = WALK + WALK_CODE.len() + 0x9C;
    /// Where the test sends a thread that was stopped.
    const GAVE_UP: [usize; 2] = [INACTIVE + 0x20, WALK + 0x60];
    const STOPPED: u8 = 9;

    /// The three pieces of code, each as `fn(address) -> al`: of a part, or of
    /// a place that has its room's address 188h into it.
    fn stand_in() -> Title {
        let title = Title::new(
            0x50E_8000,
            &[
                (INACTIVE - 3, 0x40),
                (WRITHES - 3, 0x40),
                (WALK - 13, 0x400),
            ],
        );
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        for (at, code) in &SITES[..2] {
            // mov rax, rcx; the code; ret
            title.write(at - 3, &[0x48, 0x89, 0xC8]);
            title.write(at + code.len(), &[0xC3]);
        }
        // push rbx; push r13; sub rsp, 28h; mov rbx, rcx; xor r13d, r13d
        let enter = [
            0x53, 0x41, 0x55, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCB, 0x45, 0x31, 0xED,
        ];
        title.write(WALK - enter.len(), &enter);
        for (at, al) in [
            (WALK + WALK_CODE.len(), 1),
            (NEXT, 0),
            (GAVE_UP[1], STOPPED),
        ] {
            // mov al, 1 or 0; add rsp, 28h; pop r13; pop rbx; ret
            let leave = [0xB0, al, 0x48, 0x83, 0xC4, 0x28, 0x41, 0x5D, 0x5B, 0xC3];
            title.write(at, &leave);
        }
        title.write(GAVE_UP[0], &[0xB0, STOPPED, 0xC3]);
        title
    }

    fn ask(title: Title, at: usize, of: *const u8) -> u8 {
        // SAFETY: a function written by `stand_in`, which reads `of`.
        let asked: extern "system" fn(*const u8) -> u8 =
            unsafe { std::mem::transmute(title.base + at) };
        asked(of)
    }

    /// A part with one byte that is not 0.
    fn part(field: usize, byte: u8) -> Vec<u8> {
        let mut part = vec![0; 0xE80];
        part[field] = byte;
        part
    }

    /// What the walk does at a place with a room of these corners.
    fn walk(title: Title, room: Option<[[f32; 4]; 2]>) -> u8 {
        let mut place = vec![0usize; 0x190 / 8];
        let corners = room.map(Corners);
        if let Some(corners) = &corners {
            place[0x188 / 8] = (&raw const *corners as usize).wrapping_sub(0x70);
        }
        ask(title, WALK - 13, place.as_ptr().cast())
    }

    #[test]
    fn a_part_that_is_not_there_is_asked_like_an_empty_one() {
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let (inactive, writhes) = (INACTIVE - 3, WRITHES - 3);
        let gone = || {
            let none = std::ptr::null();
            [
                ask(title, inactive, none),
                ask(title, writhes, none),
                walk(title, None),
            ]
        };
        // Parts and rooms that are there.
        let there = || {
            let (off, on) = (part(0x20, 0xFE), part(0x20, 1));
            let (still, writhing) = (part(0xE5D, 0xBF), part(0xE5D, 0x40));
            let (low, high) = ([-4.0, 0.0, 2.0, 9.0], [4.0, 0.0, 3.0, -9.0]);
            let flat = |axis: usize| {
                let mut other = high;
                other[axis] = low[axis] - 1.0;
                walk(title, Some([low, other]))
            };
            [
                ask(title, inactive, off.as_ptr()),
                ask(title, inactive, on.as_ptr()),
                ask(title, writhes, still.as_ptr()),
                ask(title, writhes, writhing.as_ptr()),
                walk(title, Some([low, high])),
                flat(0),
                flat(1),
                flat(2),
            ]
        };
        let exits = [
            (INACTIVE, GAVE_UP[0]),
            (WRITHES, GAVE_UP[0]),
            (CORNER, GAVE_UP[1]),
        ];
        let (_, stopped) = testing::stops(title, &exits, gone);
        assert_eq!(stopped, 3, "the title as it is");
        let as_it_was = there();
        assert_eq!(as_it_was, [1, 0, 0, 1, 1, 0, 0, 0]);

        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let (gone, stopped) = testing::stops(title, &exits, gone);
        let with_parts = there();
        BASE.store(0, Ordering::Relaxed);
        assert_eq!((gone, stopped), ([1, 0, 0], 0));
        assert_eq!(with_parts, as_it_was, "what is there");
    }

    #[test]
    fn only_a_read_of_nothing_at_one_of_the_three_is_answered() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        // SAFETY: the stand-in, which nothing runs.
        unsafe { install(title.image()) }.unwrap();
        let answers = |at: usize, rax: usize, address: usize| {
            // SAFETY: plain data.
            let (mut context, mut record): (CONTEXT, EXCEPTION_RECORD) =
                unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
            (context.Rip, context.Rax) = ((title.base + at) as u64, rax as u64);
            record.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
            record.ExceptionAddress = (title.base + at) as *mut _;
            record.NumberParameters = 2;
            record.ExceptionInformation[1] = address;
            let answered = answered(&record, &mut context);
            assert_eq!(answered, context.Rax != rax as u64);
            assert_eq!(context.Rip, (title.base + at) as u64);
            answered
        };
        for read in &READS {
            assert!(answers(read.at, read.rax, read.rax + read.field));
            // A part at another address, another read there, another place.
            assert!(!answers(read.at, read.rax + 8, read.rax + 8 + read.field));
            assert!(!answers(read.at, read.rax, read.rax + read.field + 8));
            assert!(!answers(read.at + 4, read.rax, read.rax + read.field));
        }
        BASE.store(0, Ordering::Relaxed);
        assert!(!answers(INACTIVE, 0, 0x20), "not installed");
    }

    #[test]
    fn the_walk_asks_for_the_box_and_passes_over_an_empty_one() {
        let to = |end: usize| {
            let by = &WALK_CODE[end - 4 - WALK..end - WALK];
            end.wrapping_add_signed(i32::from_le_bytes(by.try_into().unwrap()) as isize)
        };
        assert_eq!(to(CORNER), BOX_OF);
        assert_eq!(to(WALK + WALK_CODE.len()), NEXT);
        assert_eq!(WALK_CODE[CORNER - WALK..][..4], [0xC5, 0xF8, 0x28, 0x08]);
    }

    #[test]
    fn one_changed_byte_leaves_the_reads_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(), &SITES, install);
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }
}
