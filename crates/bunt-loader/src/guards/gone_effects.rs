//! A sound effect that is gone is passed over as its mixer comes to it.
//!
//! A group of the title's mixer has 36 places for effects. It goes through
//! them, asks each effect whether it is done, lets it work and hands commands
//! on to it, always with a call through the effect's table of functions. An
//! effect is taken down before its place is emptied (`title+0x7AD20`). In
//! between it has no table, and the run ends with a read of 18h to 50h. BUNT
//! #665 has that twice and a player of VODKA Continued six times (#1110, on
//! foot, at four places), all on an RX 9070 XT: a read of 40h at
//! `+0x4E5984B`.
//!
//! Only where one of the ten questions has read from nothing in this way, the
//! thread goes on as for an empty place: with the next effect, behind the
//! step, or behind the command. Where the title takes the effect out, its
//! place is emptied as always. Nothing is called on the effect and nothing of
//! it is written or given back. No code of the title changes, and an effect
//! that is there is not looked at.
//!
//! The ten places, their ways on and why an effect is without a table are
//! from LarpCity (8644d761, `empty_reads.rs`), after Suspect and KittenSX.
//! Hustler (ca9d552a, `mixer_effects.rs`) saw it happen and has one look
//! before each group's turn instead, which an effect that goes after the look
//! gets past. All are GPL-3.0-or-later. Written anew.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = "BUNT_GONE_EFFECT_GUARD";

/// A question to an effect: where it reads the effect's table, `mov rax,
/// [rax+field]` or `call [rax+field]`, and where the thread goes on without
/// the effect.
struct Question {
    at: usize,
    code: &'static [u8],
    field: u8,
    next: usize,
    next_code: &'static [u8],
}

const fn question(
    at: usize,
    code: &'static [u8],
    next: usize,
    next_code: &'static [u8],
) -> Question {
    Question {
        at,
        code,
        field: code[code.len() - 1],
        next,
        next_code,
    }
}

/// The next place: `inc rdi`; `cmp rdi, 24h`; `jne`. Two loops have it.
const NEXT: &[u8] = &[0x48, 0xFF, 0xC7, 0x48, 0x83, 0xFF, 0x24, 0x75, 0xEA];
/// Behind a command, where one for an empty place goes: `nop`;
/// `add rsp, 90h`
const DONE: usize = 0x4EE_E5CE;
const DONE_CODE: &[u8] = &[0x90, 0x48, 0x81, 0xC4, 0x90, 0x00, 0x00, 0x00];

const QUESTIONS: [Question; 10] = [
    // Whether it is done, of each in turn. One that is gone is.
    question(0x4E5_984B, &[0x48, 0x8B, 0x40, 0x40], 0x4E5_983D, NEXT),
    // All are done, and each is told.
    question(0x4E5_978C, &[0xFF, 0x50, 0x18], 0x4E5_977B, NEXT),
    // A step of the mix, in a function that has nothing on the stack yet: its
    // end is any `ret`. Then the same effect is asked once more behind it:
    // `inc r14`; `cmp r14, 24h`; `je`
    question(
        0x4E5_9BCA,
        &[0x48, 0x8B, 0x40, 0x50],
        0x4E5_9B3F,
        &[0xC3, 0x8B, 0x96, 0xF8, 0x07, 0x00, 0x00],
    ),
    question(
        0x4E5_9AE4,
        &[0x48, 0x8B, 0x40, 0x48],
        0x4E5_9AA0,
        &[0x49, 0xFF, 0xC6, 0x49, 0x83, 0xFE, 0x24, 0x74, 0x61],
    ),
    // It is taken out: `mov qword [rsi+rdi*8+508h], 0`, its place
    question(
        0x7_ACF6,
        &[0xFF, 0x50, 0x20],
        0x7_AD3D,
        &[
            0x48, 0xC7, 0x84, 0xFE, 0x08, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
    ),
    // Commands: a number, a whole number, many of each, and data.
    question(0x4EE_E4EC, &[0x48, 0x8B, 0x40, 0x28], DONE, DONE_CODE),
    question(0x4EE_E543, &[0x48, 0x8B, 0x40, 0x30], DONE, DONE_CODE),
    question(0x4EE_E65A, &[0x48, 0x8B, 0x40, 0x28], DONE, DONE_CODE),
    question(0x4EE_E682, &[0x48, 0x8B, 0x40, 0x30], DONE, DONE_CODE),
    question(0x4EE_E6ED, &[0x48, 0x8B, 0x40, 0x38], DONE, DONE_CODE),
];

/// The image whose questions are answered, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static PASSED_OVER: AtomicU64 = AtomicU64::new(0);

/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    for question in &QUESTIONS {
        image.holds(&[
            (question.at, question.code),
            (question.next, question.next_code),
        ])?;
    }
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether an access violation is one of the questions to an effect without a
/// table. The thread then goes on without the effect.
pub(super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || context.Rax != 0 {
        return false;
    }
    let here = |question: &&Question| {
        super::read_nothing(
            base + question.at,
            usize::from(question.field),
            record,
            context,
        )
    };
    let Some(question) = QUESTIONS.iter().find(here) else {
        return false;
    };
    // A call has pushed nothing yet.
    context.Rip = (base + question.next) as u64;
    let times = PASSED_OVER.fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::warn!(
            times,
            at = format_args!("title+{:#x}", question.at),
            "guard: a sound effect was gone as the mixer came to it and was passed over ({SWITCH})"
        );
    }
    true
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::selected;
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;

    /// [`BASE`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    const ENTER: usize = 0x4E5_9820;
    const LOOP: usize = 0x4E5_9830;
    const ASK: usize = 0x4E5_9848;
    const LEAVE: usize = 0x4E5_9870;
    const GAVE_UP: usize = 0x4E5_9890;
    /// In a group: its places for effects.
    const PLACES: usize = 0x508;

    fn sites() -> Vec<(usize, &'static [u8])> {
        let both = |q: &'static Question| [(q.at, q.code), (q.next, q.next_code)];
        QUESTIONS.iter().flat_map(both).collect()
    }

    /// The loop that asks each effect whether it is done, around the title's
    /// own code for the next place and the question: `fn(group) -> whether
    /// every place was come to`.
    fn stand_in() -> Title {
        let ranges = [
            (0x4E5_9000, 0x1000),
            (0x4EE_E000, 0x1000),
            (0x7_A000, 0x1000),
        ];
        let title = Title::new(0x4EF_0000, &ranges);
        for (rva, code) in sites() {
            title.write(rva, code);
        }
        // push rsi; push rdi; sub rsp, 28h; mov rsi, rcx; xor edi, edi; jmp LOOP
        title.write(
            ENTER,
            &[
                0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0x31, 0xFF, 0xEB, 0x03,
            ],
        );
        // mov rcx, [rsi+rdi*8+508h]; test rcx, rcx; jne ASK
        title.write(
            LOOP,
            &[0x48, 0x8B, 0x8C, 0xFE, 0x08, 0x05, 0, 0, 0x48, 0x85, 0xC9],
        );
        title.write(LOOP + 11, &[0x75, (ASK - LOOP - 13) as u8]);
        // (the next place) jmp LEAVE
        title.write(0x4E5_9846, &[0xEB, (LEAVE - ASK) as u8]);
        // mov rax, [rcx]; (the question) call rax; jmp to the next place
        title.write(ASK, &[0x48, 0x8B, 0x01]);
        title.write(0x4E5_984F, &[0xFF, 0xD0, 0xEB, 0xEA]);
        // mov eax, edi, or 0 for a thread that was stopped
        let end = [0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3];
        title.write(LEAVE, &[0x89, 0xF8]);
        title.write(LEAVE + 2, &end);
        title.write(GAVE_UP, &[0x31, 0xC0]);
        title.write(GAVE_UP + 2, &end);
        title
    }

    /// An effect: its table, and how often it was asked.
    type Effect = [usize; 2];

    extern "system" fn done(effect: *mut Effect) -> u32 {
        // SAFETY: the stand-in passes the effect it was given.
        unsafe { (*effect)[1] += 1 };
        1
    }

    #[test]
    fn a_group_plays_on_without_an_effect_that_is_gone() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let table = [done as *const () as usize; 0x58 / 8];
        let run = |gone: bool| {
            let mut effects: [Effect; 3] = [[table.as_ptr() as usize, 0]; 3];
            if gone {
                effects[1][0] = 0;
            }
            let mut group = vec![0usize; PLACES / 8 + 36];
            for (place, effect) in [0, 7, 35].into_iter().zip(&mut effects) {
                group[PLACES / 8 + place] = effect as *mut Effect as usize;
            }
            // SAFETY: the stand-in's loop, over a group of the test's.
            let asks: extern "system" fn(*const usize) -> u32 =
                unsafe { std::mem::transmute(title.base + ENTER) };
            let exits = [(QUESTIONS[0].at, GAVE_UP)];
            let (places, ended) = testing::stops(title, &exits, || asks(group.as_ptr()));
            (places, ended, effects.map(|effect| effect[1]))
        };
        assert_eq!(run(false), (36, 0, [1, 1, 1]));
        assert_eq!(run(true), (0, 1, [1, 0, 0]), "the title's own end");
        let guard = selected(|_| None).find(|g| g.switch == SWITCH).unwrap();
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { (guard.install)(title.image()) }.unwrap();
        let (gone, there) = (run(true), run(false));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(gone, (36, 0, [1, 0, 1]));
        assert_eq!(there, (36, 0, [1, 1, 1]));
    }

    #[test]
    fn each_question_goes_on_where_it_should_and_nothing_else_does() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        // SAFETY: the stand-in, which nothing runs.
        unsafe { install(title.image()) }.unwrap();
        let goes_on = |at: usize, rax: usize, address: usize, write: usize| {
            // SAFETY: plain data.
            let (mut context, mut record): (CONTEXT, EXCEPTION_RECORD) =
                unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
            (context.Rip, context.Rax) = ((title.base + at) as u64, rax as u64);
            record.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
            record.ExceptionAddress = (title.base + at) as *mut _;
            record.NumberParameters = 2;
            record.ExceptionInformation[..2].copy_from_slice(&[write, address]);
            answered(&record, &mut context).then(|| context.Rip as usize - title.base)
        };
        let fields = [0x40, 0x18, 0x50, 0x48, 0x20, 0x28, 0x30, 0x28, 0x30, 0x38];
        for (question, field) in QUESTIONS.iter().zip(fields) {
            let at = question.at;
            assert_eq!(
                goes_on(at, 0, field, 0),
                Some(question.next),
                "title+{at:#x}"
            );
            // A table elsewhere, another field, a write, another place.
            assert_eq!(goes_on(at, 8, field + 8, 0), None);
            assert_eq!(goes_on(at, 0, field + 8, 0), None);
            assert_eq!(goes_on(at, 0, field, 1), None);
            assert_eq!(goes_on(at + 1, 0, field, 0), None);
        }
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(goes_on(QUESTIONS[0].at, 0, 0x40, 0), None, "not installed");
    }

    #[test]
    fn other_code_keeps_its_questions() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(), &sites(), install);
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }
}
