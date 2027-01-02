//! A script that reads through nothing goes on, where that is asked for
//! (`BUNT_SCRIPT_READ_GUARD`).
//!
//! The title's script interpreter takes values through addresses its scripts
//! hold and does not look whether anything is there. What is not there yet,
//! or no longer, ends the run with a read of a small address.
//!
//! **`1` answers two reads of one mission**, the known place of the story
//! ([`crate::scripts`]): the handles of an object that was never made are 0,
//! by which the script's own test passes them over. Nothing else is done for
//! it. Any other use of the missing object still ends the run.
//!
//! **`all` answers 0 to every read** of the interpreter whose value goes to
//! the script's stack and nowhere else, as from memory that is there and
//! empty. A list that is not there has the length 0. What the script does with
//! that 0 is not known: a mission may go on that should not, and be saved. So
//! it is for somebody who cannot get on otherwise and has a copy of the saves.
//!
//! What a script writes, calls or copies through nothing ends the run as
//! before. So does a place that asks [`AT_ONCE`] times within [`MOMENT`], or
//! [`IN_ALL`] times: a script that waits for a value other than 0 would stand
//! there for good. No code of the title changes.
//!
//! The reads are from the Coroq contributors, by way of LarpCity (797c7e0f,
//! `empty_reads.rs`). Mandy (e3bbfccf, `script_reads.rs`) has the same 49. One
//! of them has a guard of its own here, [`super::script_list`]. That the
//! mission can go on without the two handles is from skuza's VODKA (824373ff,
//! `script_guard.rs`), which goes on behind the script's test. This lets the
//! script make it. All are GPL-3.0-or-later.

use super::Image;
use crate::scripts::{Place, lets_go_of_nothing};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = "BUNT_SCRIPT_READ_GUARD";
/// What the switch says for every read.
pub(super) const ALL: &str = "all";

/// Windows maps nothing in the first 64 KiB of a process.
const NOTHING_BELOW: usize = 0x1_0000;

/// What the thread goes on with behind a read through nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gives {
    /// 0 in this register.
    Zero(Register),
    /// The flags of this register's number compared with a length of 0.
    NoLength(Register),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Register {
    Rax,
    Rcx,
    Rdx,
}
use Register::{Rax, Rcx, Rdx};

impl Register {
    fn of(self, context: &mut CONTEXT) -> &mut u64 {
        match self {
            Rax => &mut context.Rax,
            Rcx => &mut context.Rcx,
            Rdx => &mut context.Rdx,
        }
    }
}

/// One kind of instruction, and where the interpreter has it.
struct Kind {
    code: &'static [u8],
    gives: Gives,
    at: &'static [usize],
}
const KINDS: [Kind; 31] = [
    // mov edx, dword [rdx]
    Kind {
        code: &[0x8B, 0x12],
        gives: Gives::Zero(Rdx),
        at: &[0x3DE_5030],
    },
    // movzx edx, byte [rdx]
    Kind {
        code: &[0x0F, 0xB6, 0x12],
        gives: Gives::Zero(Rdx),
        at: &[0x3DE_45D8],
    },
    // movzx edx, word [rdx]
    Kind {
        code: &[0x0F, 0xB7, 0x12],
        gives: Gives::Zero(Rdx),
        at: &[0x3DE_4AE7],
    },
    // movsx edx, byte [rdx]
    Kind {
        code: &[0x0F, 0xBE, 0x12],
        gives: Gives::Zero(Rdx),
        at: &[0x3DE_4412],
    },
    // movsx edx, word [rdx]
    Kind {
        code: &[0x0F, 0xBF, 0x12],
        gives: Gives::Zero(Rdx),
        at: &[0x3DE_475C],
    },
    // mov rdx, qword [rdx]
    Kind {
        code: &[0x48, 0x8B, 0x12],
        gives: Gives::Zero(Rdx),
        at: &[0x3DE_5553],
    },
    // cmp ecx, dword [rdx+8]
    Kind {
        code: &[0x3B, 0x4A, 0x08],
        gives: Gives::NoLength(Rcx),
        at: &[0x3DE_52CB],
    },
    // cmp edx, dword [rax+8]
    Kind {
        code: &[0x3B, 0x50, 0x08],
        gives: Gives::NoLength(Rdx),
        at: &[0x3DE_27EE, 0x3DE_29D2, 0x3DE_2C30, 0x3DE_2F54, 0x3DE_9530],
    },
    // mov edx, dword [rdx+8]
    Kind {
        code: &[0x8B, 0x52, 0x08],
        gives: Gives::Zero(Rdx),
        at: &[0x3DE_915C, 0x3DE_916C],
    },
    // mov eax, dword [rax+rdx]
    Kind {
        code: &[0x8B, 0x04, 0x10],
        gives: Gives::Zero(Rax),
        at: &[0x3DE_683B],
    },
    // mov ecx, dword [rcx+rdx]
    Kind {
        code: &[0x8B, 0x0C, 0x11],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_3655, 0x3DE_4797],
    },
    // movzx ecx, byte [rcx+rdx]
    Kind {
        code: &[0x0F, 0xB6, 0x0C, 0x11],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_2B48, 0x3DE_39B5],
    },
    // movzx ecx, word [rcx+rdx]
    Kind {
        code: &[0x0F, 0xB7, 0x0C, 0x11],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_312E, 0x3DE_6DC8],
    },
    // movsx ecx, byte [rcx+rdx]
    Kind {
        code: &[0x0F, 0xBE, 0x0C, 0x11],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_2963, 0x3DE_61CD],
    },
    // movsx ecx, word [rcx+rdx]
    Kind {
        code: &[0x0F, 0xBF, 0x0C, 0x11],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_2DD7, 0x3DE_508D],
    },
    // mov rax, qword [rax+rdx]
    Kind {
        code: &[0x48, 0x8B, 0x04, 0x10],
        gives: Gives::Zero(Rax),
        at: &[0x3DE_6899],
    },
    // mov rcx, qword [rcx+rdx]
    Kind {
        code: &[0x48, 0x8B, 0x0C, 0x11],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_460A, 0x3DE_5401],
    },
    // mov eax, dword [rax+rdx+8]
    Kind {
        code: &[0x8B, 0x44, 0x10, 0x08],
        gives: Gives::Zero(Rax),
        at: &[0x3DE_62CA],
    },
    // mov ecx, dword [rcx+rdx+8]
    Kind {
        code: &[0x8B, 0x4C, 0x11, 0x08],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_298C, 0x3DE_6D94],
    },
    // mov ecx, dword [rcx+rdx+0x18]
    Kind {
        code: &[0x8B, 0x4C, 0x11, 0x18],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_53EB],
    },
    // movzx ecx, byte [rcx+rdx+8]
    Kind {
        code: &[0x0F, 0xB6, 0x4C, 0x11, 0x08],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_527D, 0x3DE_8E27],
    },
    // movzx ecx, byte [rcx+rdx+0x18]
    Kind {
        code: &[0x0F, 0xB6, 0x4C, 0x11, 0x18],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_49A5],
    },
    // movzx ecx, word [rcx+rdx+8]
    Kind {
        code: &[0x0F, 0xB7, 0x4C, 0x11, 0x08],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_792B, 0x3DE_9724],
    },
    // movzx ecx, word [rcx+rdx+0x18]
    Kind {
        code: &[0x0F, 0xB7, 0x4C, 0x11, 0x18],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_4F10],
    },
    // movsx ecx, byte [rcx+rdx+8]
    Kind {
        code: &[0x0F, 0xBE, 0x4C, 0x11, 0x08],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_64B2, 0x3DE_8A50],
    },
    // movsx ecx, byte [rcx+rdx+0x18]
    Kind {
        code: &[0x0F, 0xBE, 0x4C, 0x11, 0x18],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_498E],
    },
    // movsx ecx, word [rcx+rdx+8]
    Kind {
        code: &[0x0F, 0xBF, 0x4C, 0x11, 0x08],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_45C6, 0x3DE_922E],
    },
    // movsx ecx, word [rcx+rdx+0x18]
    Kind {
        code: &[0x0F, 0xBF, 0x4C, 0x11, 0x18],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_4AD5],
    },
    // mov rax, qword [rax+rdx+8]
    Kind {
        code: &[0x48, 0x8B, 0x44, 0x10, 0x08],
        gives: Gives::Zero(Rax),
        at: &[0x3DE_531D],
    },
    // mov rcx, qword [rcx+rdx+8]
    Kind {
        code: &[0x48, 0x8B, 0x4C, 0x11, 0x08],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_2B7B, 0x3DE_5770],
    },
    // mov rcx, qword [rcx+rdx+0x18]
    Kind {
        code: &[0x48, 0x8B, 0x4C, 0x11, 0x18],
        gives: Gives::Zero(Rcx),
        at: &[0x3DE_591F],
    },
];

/// The same place may ask this often within [`MOMENT`], and in a run.
const AT_ONCE: u32 = 64;
const MOMENT: Duration = Duration::from_millis(100);
const IN_ALL: u32 = 3_600;

/// The image whose reads are answered, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static EVERY: AtomicBool = AtomicBool::new(false);
static ANSWERS: AtomicU64 = AtomicU64::new(0);
static ASKED: Mutex<Asked> = Mutex::new(Asked([None; 32]));

/// For the report of a crash: what was answered before it.
pub(crate) fn answered_before() -> Option<String> {
    let answers = ANSWERS.load(Ordering::Relaxed);
    (answers != 0).then(|| {
        format!("  before this, {answers} reads of scripts through nothing got 0 ({SWITCH})")
    })
}

/// How often each place has asked.
struct Asked([Option<(Place, Instant, u32, u32)>; 32]);

impl Asked {
    /// Counts one more for `place`, and gives how many it were in all. None if
    /// it does not get on.
    fn again(&mut self, place: Place, now: Instant) -> Option<u32> {
        let of_it = |entry: &Option<(Place, Instant, u32, u32)>| {
            entry.is_some_and(|(asked, ..)| asked == place)
        };
        let n = self.0.iter().position(of_it).unwrap_or_else(|| {
            // None is less than any time: free, or the longest not asked.
            let since = |n: &usize| self.0[*n].map(|(_, since, ..)| since);
            (0..self.0.len()).min_by_key(since).expect("not empty")
        });
        let entry = match &mut self.0[n] {
            Some(entry) if entry.0 == place => entry,
            other => other.insert((place, now, 0, 0)),
        };
        if now.saturating_duration_since(entry.1) >= MOMENT {
            (entry.1, entry.2) = (now, 0);
        }
        entry.2 += 1;
        entry.3 += 1;
        (entry.2 <= AT_ONCE && entry.3 <= IN_ALL).then_some(entry.3)
    }
}

/// Has [`answered`] take the reads of `image`, those of the mission or, where
/// the switch says [`ALL`], every one.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    let word = std::env::var(SWITCH).unwrap_or_default();
    arm(image, word.trim().eq_ignore_ascii_case(ALL))
}

fn arm(image: Image, every: bool) -> Result<(), String> {
    for kind in &KINDS {
        for &at in kind.at {
            image.holds(&[(at, kind.code)])?;
        }
    }
    EVERY.store(every, Ordering::Relaxed);
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether an access violation is a script's read through nothing that is
/// answered. The thread then goes on behind it with what it [`Gives`].
pub(super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    let at = context.Rip as usize;
    if base == 0 || record.NumberParameters < 2 {
        return false;
    }
    let address = record.ExceptionInformation[1];
    if address >= NOTHING_BELOW || !super::read_nothing(at, address, record, context) {
        return false;
    }
    let rva = at.wrapping_sub(base);
    let Some(kind) = KINDS.iter().find(|kind| kind.at.contains(&rva)) else {
        return false;
    };
    let Some(place) = Place::now(context) else {
        return false;
    };
    if !EVERY.load(Ordering::Relaxed) && !lets_go_of_nothing(rva, address, place, context) {
        return false;
    }
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let often = asked.again(place, Instant::now());
    drop(asked);
    let Some(often) = often else {
        tracing::error!(
            at = format_args!("title+{rva:#x}"),
            "guard: script {place} reads through nothing again and again and does not get on; the game ends ({SWITCH})"
        );
        return false;
    };
    match kind.gives {
        Gives::Zero(register) => *register.of(context) = 0,
        Gives::NoLength(register) => {
            let number = *register.of(context) as u32;
            context.EFlags = super::script_list::compared_with_0(context.EFlags, number);
        }
    }
    context.Rip += kind.code.len() as u64;
    let answers = ANSWERS.fetch_add(1, Ordering::Relaxed) + 1;
    // Each place once, but for a run with no end of them.
    if answers.is_power_of_two() || (often == 1 && answers < 1_000) {
        tracing::warn!(
            answers,
            at = format_args!("title+{rva:#x}"),
            read = format_args!("{address:#x}"),
            "guard: script {place} read through nothing and got 0; if the mission does not go on, load a save from before it ({SWITCH})"
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_code_is_the_read_it_is_taken_for() {
        use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register as R};
        let mut places: Vec<usize> = Vec::new();
        for Kind { code, gives, at } in &KINDS {
            let read = Decoder::new(64, code, DecoderOptions::NONE).decode();
            assert_eq!(read.len(), code.len(), "{code:02x?}");
            assert_eq!(
                (read.op0_kind(), read.op1_kind()),
                (OpKind::Register, OpKind::Memory)
            );
            let (loads, of) = match *gives {
                Gives::Zero(of) => (true, of),
                Gives::NoLength(of) => (false, of),
            };
            let to = [(Rax, R::RAX), (Rcx, R::RCX), (Rdx, R::RDX)]
                .iter()
                .find(|(ours, _)| *ours == of)
                .unwrap()
                .1;
            assert_eq!(read.op0_register().full_register(), to, "{code:02x?}");
            // A load of 32 bits empties the upper half too, one of 16 or 8
            // would not.
            assert!(read.op0_register().size() >= 4);
            match read.mnemonic() {
                Mnemonic::Mov | Mnemonic::Movzx | Mnemonic::Movsx => assert!(loads),
                Mnemonic::Cmp => {
                    assert!(!loads && read.memory_displacement64() == 8);
                    assert_eq!(read.op0_register().size(), 4);
                }
                other => panic!("{other:?}"),
            }
            places.extend(at.iter());
        }
        places.sort_unstable();
        assert_eq!(places.len(), 48);
        // None runs into the next, and one is a guard's of its own.
        assert!(places.windows(2).all(|pair| pair[0] + 8 <= pair[1]));
        assert!(
            places
                .iter()
                .all(|at| crate::scripts::INTERPRETER.contains(at))
        );
        assert!(!places.contains(&0x3DE_39F1));
    }

    #[test]
    fn a_place_that_does_not_get_on_is_given_up() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let place = |offset| Place { program: 7, offset };
        // A loop: one too many within the moment.
        let mut asked = Asked([None; 32]);
        assert!((1..=AT_ONCE).all(|n| asked.again(place(1), at(0)) == Some(n)));
        assert!(asked.again(place(1), at(99)).is_none());
        // Another place is not it, and behind the moment it may ask again.
        assert_eq!(asked.again(place(2), at(99)), Some(1));
        assert_eq!(asked.again(place(1), at(100)), Some(AT_ONCE + 2));
        // One that asks with each picture, at 60 a second: a minute.
        let mut asked = Asked([None; 32]);
        let often = (0..10_000)
            .take_while(|n| asked.again(place(1), at(n * 17)).is_some())
            .count();
        assert_eq!(often, IN_ALL as usize);
        // More places than there is room for: the oldest goes.
        let mut asked = Asked([None; 32]);
        assert!((0..AT_ONCE).all(|_| asked.again(place(0), at(0)).is_some()));
        assert!((1..=32).all(|n| asked.again(place(n), at(n as u64)) == Some(1)));
        assert_eq!(asked.again(place(0), at(40)), Some(1));
        assert!(asked.0.iter().flatten().all(|entry| entry.0 != place(1)));
    }
}

#[cfg(all(test, windows))]
mod title_tests {
    use super::super::testing::{self, Title};
    use super::*;
    use crate::scripts::testing::Script;
    use crate::scripts::{CODE, HANDLES, LETS_GO, MISSION, READS, STACK, VALUE};

    /// [`BASE`] and the counts are one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// Where each read goes on in the stand-in.
    const BEHIND: usize = 0x3DE_A000;

    /// All the reads, each with a jump to one end behind it, which keeps the
    /// flags.
    fn stand_in() -> Title {
        let title = Title::new(0x3DF_0000, &[(0x3DE_2000, 0x9000)]);
        for (at, code, _) in reads() {
            title.write(at, code);
            let jump = at + code.len();
            title.write(jump, &[0xE9]);
            title.write(jump + 1, &((BEHIND - jump - 5) as u32).to_le_bytes());
        }
        // pushfq; pop r11; add rsp, 80h; ret
        let end = [
            0x9C, 0x41, 0x5B, 0x48, 0x81, 0xC4, 0x80, 0x00, 0x00, 0x00, 0xC3,
        ];
        title.write(BEHIND, &end);
        title
    }

    fn reads() -> impl Iterator<Item = (usize, &'static [u8], Gives)> {
        KINDS
            .iter()
            .flat_map(|kind| kind.at.iter().map(|&at| (at, kind.code, kind.gives)))
    }

    impl Script {
        /// Runs the read at `at` in this script, `offset` into its code. Gives
        /// the registers and the flags behind it.
        fn run(
            &self,
            title: Title,
            at: usize,
            offset: usize,
            regs: [usize; 3],
        ) -> ([usize; 3], u32) {
            let [mut rax, mut rcx, mut rdx] = regs;
            let flags: usize;
            let thread = self.thread.as_ptr() as usize;
            // SAFETY: the stand-in's code changes these registers, takes off
            // what is put on the stack here and comes back.
            unsafe {
                std::arch::asm!(
                    "lea r11, [rip + 2f]",
                    "sub rsp, 88h",
                    "mov [rsp + 80h], r11",
                    "mov [rsp + 50h], {program}",
                    "mov [rsp + 58h], {thread}",
                    "jmp {code}",
                    "2:",
                    program = in(reg) self.programs[0].as_ptr(),
                    thread = in(reg) thread,
                    code = in(reg) title.base + at,
                    inout("rax") rax,
                    inout("rcx") rcx,
                    inout("rdx") rdx,
                    in("rsi") self.code.as_ptr() as usize + offset,
                    in("r13") thread + STACK,
                    out("r11") flags,
                );
            }
            ([rax, rcx, rdx], flags as u32)
        }

        /// The handle's read, of an object that is not there.
        fn lets_go(&self, title: Title, n: usize) -> ([usize; 3], u32) {
            let offset = n * LETS_GO[n].len() + READS;
            self.run(title, VALUE, offset, [1, 2, HANDLES[n]])
        }
    }

    fn exits() -> Vec<(usize, usize)> {
        reads().map(|(at, ..)| (at, BEHIND)).collect()
    }

    fn alone() -> std::sync::MutexGuard<'static, ()> {
        let alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        BASE.store(0, Ordering::Relaxed);
        *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Asked([None; 32]);
        alone
    }

    #[test]
    fn the_mission_goes_on_without_the_object() {
        let _alone = alone();
        let (title, mission) = (stand_in(), Script::of_the_mission());
        let both = || [0, 1].map(|n| mission.lets_go(title, n).0);
        let (_, stopped) = testing::stops(title, &exits(), both);
        assert_eq!(stopped, 2, "the title as it is");
        arm(title.image(), false).unwrap();
        let before = ANSWERS.load(Ordering::Relaxed);
        let (registers, stopped) = testing::stops(title, &exits(), both);
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(stopped, 0);
        assert_eq!(registers, [[1, 2, 0]; 2], "the handle is 0");
        assert_eq!(ANSWERS.load(Ordering::Relaxed), before + 2);
    }

    /// Without the word for all: another script, other code of this one,
    /// another field, and another read all end the run.
    #[test]
    fn only_those_two_reads_of_the_mission_are_answered() {
        let _alone = alone();
        let title = stand_in();
        arm(title.image(), false).unwrap();
        let mission = Script::of_the_mission();
        let mut changed = LETS_GO.concat();
        changed[49] ^= 1;
        let (_, stopped) = testing::stops(title, &exits(), || {
            Script::new(MISSION + 1, &LETS_GO.concat()).lets_go(title, 0);
            Script::new(MISSION, &changed).lets_go(title, 0);
            // The first place with the second's field, and one further on.
            mission.run(title, VALUE, READS, [1, 2, HANDLES[1]]);
            mission.run(title, VALUE, READS + 1, [1, 2, HANDLES[0]]);
            mission.run(title, VALUE, READS, [1, 2, 0x34]);
            for (at, ..) in reads().filter(|&(at, ..)| at != VALUE) {
                mission.run(title, at, READS, [0, 0x10, 0x1C]);
            }
        });
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(stopped, 5 + 47);
    }

    /// The registers for `code` to read from `at`: a number in the others.
    fn from(code: &[u8], at: usize) -> [usize; 3] {
        use iced_x86::{Decoder, DecoderOptions, Register as R};
        let read = Decoder::new(64, code, DecoderOptions::NONE).decode();
        [R::RAX, R::RCX, R::RDX].map(|register| match register {
            _ if register == read.memory_base() => at,
            _ => 0x10,
        })
    }

    #[test]
    fn asked_for_all_each_read_finds_empty_memory() {
        let _alone = alone();
        let (title, script) = (stand_in(), Script::new(7, &[0; 64]));
        let run = |base: usize| -> Vec<_> {
            reads()
                .enumerate()
                .map(|(n, (at, code, _))| script.run(title, at, n, from(code, base)))
                .collect()
        };
        let (_, stopped) = testing::stops(title, &exits(), || run(0));
        assert_eq!(stopped, 48, "the title as it is");
        arm(title.image(), true).unwrap();
        let (answers, stopped) = testing::stops(title, &exits(), || run(0));
        assert_eq!(stopped, 0);
        // The same from memory that is there, all zeros, and from full.
        let mut memory = vec![0u8; 0x200];
        let there = memory.as_ptr() as usize;
        let empty = run(there);
        memory.fill(0xFF);
        let full = run(there);
        // Somewhere, but not in memory, is not nothing.
        let nowhere = title.base + 0x1000;
        let (_, stopped) = testing::stops(title, &exits(), || run(nowhere));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(stopped, 48);
        for (n, (at, code, gives)) in reads().enumerate() {
            let [mut of_nothing, mut of_zeros] = [answers[n].0, empty[n].0];
            match gives {
                Gives::Zero(of) => {
                    assert_eq!(of_nothing[of as usize], 0, "{at:#x}");
                    assert_ne!(full[n].0[of as usize], 0, "{at:#x}");
                }
                // The flags a compare sets. Below a length, and at its end.
                Gives::NoLength(_) => {
                    assert_eq!(answers[n].1 & 0x8D5, empty[n].1 & 0x8D5, "{at:#x}");
                    assert_eq!([empty[n].1 & 1, full[n].1 & 1], [0, 1], "{at:#x}");
                }
            }
            // No other register changes: but for where it was read from, all
            // are as with zeros.
            for (i, register) in from(code, 0).into_iter().enumerate() {
                if register == 0 && of_zeros[i] == there {
                    (of_nothing[i], of_zeros[i]) = (0, 0);
                }
            }
            assert_eq!(of_nothing, of_zeros, "{at:#x}");
        }
    }

    #[test]
    fn a_script_in_a_loop_ends_the_run() {
        let _alone = alone();
        let (title, mission) = (stand_in(), Script::of_the_mission());
        arm(title.image(), false).unwrap();
        let often = |times: u32| (0..times).for_each(|_| _ = mission.lets_go(title, 0));
        // As many at once as may be, in less than the moment it takes: the
        // clock is looked at, so that a slow PC does not fail this.
        let start = Instant::now();
        let (_, stopped) = testing::stops(title, &exits(), || often(AT_ONCE + 1));
        BASE.store(0, Ordering::Relaxed);
        if start.elapsed() < MOMENT {
            assert_eq!(stopped, 1);
        }
    }

    #[test]
    fn a_script_s_own_frame_is_looked_at_first() {
        let _alone = alone();
        let (title, mut script) = (stand_in(), Script::of_the_mission());
        arm(title.image(), true).unwrap();
        // A program whose code is somewhere else, or begins behind.
        let code = script.programs[0][CODE / 8];
        for wrong in [title.base + 0x1000, code + 0x1000] {
            script.programs[0][CODE / 8] = wrong;
            let (_, stopped) = testing::stops(title, &exits(), || script.lets_go(title, 0));
            assert_eq!(stopped, 1, "{wrong:#x}");
        }
        BASE.store(0, Ordering::Relaxed);
    }

    #[test]
    fn one_changed_byte_leaves_every_read_to_the_title() {
        let _alone = alone();
        let sites: Vec<_> = reads().map(|(at, code, _)| (at, code)).collect();
        let install = |image: Image| arm(image, true);
        for &(at, code) in &sites {
            let title = stand_in();
            title.write(at + code.len() - 1, &[code[code.len() - 1] ^ 0x40]);
            assert!(install(title.image()).is_err(), "{at:#x}");
        }
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }
}
