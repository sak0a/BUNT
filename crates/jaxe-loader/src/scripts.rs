//! Which script of the title's ran, and what is known of a place in one.
//!
//! The title's script interpreter is one function for all scripts, so that a
//! crash in it is always at one of the same few addresses, whatever mission it
//! was. The report of such a crash names the script by its number, which is the
//! same for every player, how far into its code it was, and who had called it.
//!
//! One such place is a known one of the story. In the mission "Feng Shui",
//! after "New Game" in the game on the console, a clean-up of script
//! 0x6c653e50 lets go of two handles of an object: for each it reads the
//! handle, and only if it is not 0 empties and releases it. Where the object
//! was never made, the first of those reads is of 2Ch (`title+0x3DE5030`). It
//! was reported from several ports, on both makers' cards, and wherever the
//! drive is known from a hard disk. Twice it was gone once the files of
//! `pack\shared_minigame000` were on an SSD: it seems that the title goes on
//! before they are there, as it never does on a console. The report says so.
//!
//! Another is in the mission "Fully Catered". As the scene at the delivery
//! begins, script 0xa06a51d6 calls a method of an object that is not there
//! (`title+0x3DE5CEA`). Five players met it with five ports, on both console
//! profiles. A port that answered the call with 0 found that the scene never
//! came and the mission did not end, so nothing is answered here: the report
//! says what helped one of them. A call on a missing object is at this
//! address in every script, each with a cause of its own, so the report names
//! the method too.
//!
//! How the interpreter keeps its frame, the mission's script and its two
//! places are from skuza's VODKA (824373ff and 99fc71df, `script_guard.rs` and
//! `script_report.rs`), after ka1qux (c1b11e4a and 14749f48, clancy-larp).
//! Both are GPL-3.0-or-later.

use std::fmt;
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_RECORD, ReadProcessMemory,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// The interpreter's code, and where a script's 32-bit value is read.
pub(crate) const INTERPRETER: std::ops::Range<usize> = 0x3DE_256C..0x3DE_9BAB;
pub(crate) const VALUE: usize = 0x3DE_5030;

/// The mission's script.
pub(crate) const MISSION: u32 = 0x6C65_3E50;
/// How far into the object each handle is.
pub(crate) const HANDLES: [usize; 2] = [0x2C, 0x30];
/// What the script does with each, in the interpreter's own code: the two
/// differ in where the script keeps the object and in the field.
pub(crate) const LETS_GO: [[u8; 50]; 2] = [lets_go(0x7B, 0xB1), lets_go(0xE6, 0x4D)];
/// How far into that the interpreter is at the read.
pub(crate) const READS: usize = 11;

const fn lets_go(object: u8, field: u8) -> [u8; 50] {
    [
        0x03, 0x8B, 0xD5, 0xA0, 0x87, object, 0x7D, 0x93, field, 0x6D, 0x7D, 0x81, 0xF7, 0xD2,
        0xDD, 0x0B, 0x81, 0xF7, 0xD2, 0xE2, 0x48, 0x7C, 0x94, 0xD7, 0x32, 0x58, 0xDC, 0x32, object,
        0x7D, 0x93, field, 0xDD, 0x0B, 0x9E, 0x12, 0xDC, 0x32, object, 0x7D, 0x93, field, 0x1F,
        0xCD, 0xA5, 0xD9, 0x5B, 0x22, 0xA4, 0xD0,
    ]
}

/// In the interpreter's frame: the program it runs and the script's thread.
const PROGRAM: usize = 0x50;
const THREAD: usize = 0x58;
/// In a program: its number (`u32`) and its code.
const NUMBER: usize = 0x10;
pub(crate) const CODE: usize = 0xE8;
/// In a thread: the frame of the running function, the frame of the one the
/// title called, and the top of the script's stack, which `r13` names.
const FRAME: usize = 0x48;
const FIRST_FRAME: usize = 0x50;
pub(crate) const STACK: usize = 0x90;
/// A frame: where its function goes on, and its program.
const FRAME_LEN: usize = 0x38;
const FRAME_PROGRAM: usize = 8;

/// A place in a script: its program's number, and how far into its code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub(crate) program: u32,
    pub(crate) offset: usize,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#010x} at +{:#x}", self.program, self.offset)
    }
}

/// `N` bytes at `at`, if they can be read.
pub(crate) fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let (mut bytes, mut read) = ([0; N], 0);
    // SAFETY: the system looks at the source; the destination has `N` bytes.
    let done = unsafe {
        let to = bytes.as_mut_ptr().cast();
        ReadProcessMemory(GetCurrentProcess(), at as _, to, N, &mut read)
    };
    (done != 0 && read == N).then_some(bytes)
}

fn word(at: Option<usize>) -> Option<usize> {
    read(at?).map(usize::from_le_bytes)
}

impl Place {
    fn of(program: usize, at: usize) -> Option<Self> {
        let number = u32::from_le_bytes(read(program.checked_add(NUMBER)?)?);
        let offset = at.checked_sub(word(program.checked_add(CODE))?)?;
        // No program is that long.
        (offset < 1 << 24).then_some(Self {
            program: number,
            offset,
        })
    }

    /// Where the script is that the interpreter runs at `context`.
    pub(crate) fn now(context: &CONTEXT) -> Option<Self> {
        let frame = context.Rsp as usize;
        let thread = word(frame.checked_add(THREAD))?;
        if context.R13 as usize != thread.checked_add(STACK)? {
            return None;
        }
        Self::of(word(frame.checked_add(PROGRAM))?, context.Rsi as usize)
    }

    /// The functions of scripts that called it, the nearest first.
    fn callers(context: &CONTEXT) -> impl Iterator<Item = Self> {
        let thread = word((context.Rsp as usize).checked_add(THREAD));
        let of = |field: usize| word(thread?.checked_add(field));
        let (now, first) = (of(FRAME), of(FIRST_FRAME));
        (1..=3).map_while(move |n| {
            let frame = now?.checked_sub(n * FRAME_LEN)?;
            if frame < first? {
                return None;
            }
            let program = word(frame.checked_add(FRAME_PROGRAM))?;
            Self::of(program, word(Some(frame))?)
        })
    }
}

/// Whether the mission's script is about to let go of a handle of an object
/// that is not there.
pub(crate) fn lets_go_of_nothing(
    rva: usize,
    address: usize,
    place: Place,
    context: &CONTEXT,
) -> bool {
    let Some(n) = HANDLES.iter().position(|&field| field == address) else {
        return false;
    };
    rva == VALUE
        && place.program == MISSION
        && (context.Rsi as usize)
            .checked_sub(READS)
            .and_then(read)
            .is_some_and(|code: [u8; 50]| code == LETS_GO[n])
}

/// Where a call reads the class of the object it is for: mov rdi, [r15]. The
/// method's class and number and how many values go in, the object first, are
/// in rbx, rbp and r14.
const CALL: usize = 0x3DE_5CEA;

/// The call in the mission "Fully Catered".
const CATERING: Place = Place {
    program: 0xA06A_51D6,
    offset: 0x1_1A29,
};
const CATERING_PLACE: &str = "  script: the mission \"Fully Catered\" stops here in this version of the game, in other ports too. One player got past it: load a save from before the mission in front of it, play that one again, save, close the game, start it and wait for the message. Copy your saves first.";

const KNOWN_PLACE: &str = "  script: the game on the console in the mission \"Feng Shui\" began before its files were read, as from a hard disk. With the game's folder pack\\shared_minigame000 on an SSD players got past it.";

/// For the report of a crash at `rva` of the title: which script it was in,
/// and what is known of the place.
pub(crate) fn told(rva: usize, record: &EXCEPTION_RECORD, context: &CONTEXT) -> Vec<String> {
    let mut lines = Vec::new();
    if INTERPRETER.contains(&rva)
        && let Some(place) = Place::now(context)
    {
        let callers: String = Place::callers(context)
            .map(|caller| format!(", called from {caller}"))
            .collect();
        lines.push(format!("  script {place}{callers}"));
        let address = record.ExceptionInformation[1];
        if record.NumberParameters >= 2 && lets_go_of_nothing(rva, address, place, context) {
            lines.push(KNOWN_PLACE.into());
        }
        if rva == CALL && record.NumberParameters >= 2 && address == 0 && context.R15 == 0 {
            let (class, method, values) = (context.Rbx as u32, context.Rbp as u32, context.R14);
            lines.push(format!(
                "  script: it called method {method} of class {class:#x} with {values} values on an object that is not there"
            ));
            if place == CATERING {
                lines.push(CATERING_PLACE.into());
            }
        }
    }
    lines
}

/// A script as the interpreter keeps it, for tests.
#[cfg(all(test, windows))]
pub(crate) mod testing {
    use super::*;

    /// A script of two functions, the first of which has called the other.
    pub(crate) struct Script {
        pub(crate) code: Vec<u8>,
        pub(crate) programs: [Vec<usize>; 2],
        frames: Vec<usize>,
        pub(crate) thread: Vec<usize>,
    }

    impl Script {
        pub(crate) fn new(number: u32, code: &[u8]) -> Self {
            let mut script = Self {
                code: code.to_vec(),
                programs: [number, 0x0BAD_CAFE].map(|number| {
                    let mut program = vec![0; 32];
                    program[NUMBER / 8] = number as usize;
                    program
                }),
                frames: vec![0; 2 * FRAME_LEN / 8],
                thread: vec![0; 0x100 / 8],
            };
            let code = script.code.as_ptr() as usize;
            for program in &mut script.programs {
                program[CODE / 8] = code;
            }
            script.frames[0] = code + 3;
            script.frames[1] = script.programs[1].as_ptr() as usize;
            let first = script.frames.as_ptr() as usize;
            script.thread[FIRST_FRAME / 8] = first;
            script.thread[FRAME / 8] = first + FRAME_LEN;
            script
        }

        /// The mission's two places, one behind the other.
        pub(crate) fn of_the_mission() -> Self {
            Self::new(MISSION, &LETS_GO.concat())
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::testing::Script;
    use super::*;
    use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;

    #[test]
    fn a_crash_says_which_script_it_was() {
        let report_at = |script: &Script, rva: usize, address: usize, offset: usize, object| {
            // SAFETY: plain numbers.
            let (mut record, mut context) = unsafe {
                (
                    std::mem::zeroed::<EXCEPTION_RECORD>(),
                    std::mem::zeroed::<CONTEXT>(),
                )
            };
            let mut frame = [0usize; 0x80 / 8];
            frame[PROGRAM / 8] = script.programs[0].as_ptr() as usize;
            frame[THREAD / 8] = script.thread.as_ptr() as usize;
            record.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
            record.NumberParameters = 2;
            record.ExceptionInformation[1] = address;
            context.Rsp = frame.as_ptr() as u64;
            context.R13 = (script.thread.as_ptr() as usize + STACK) as u64;
            context.Rsi = (script.code.as_ptr() as usize + offset) as u64;
            (context.Rbx, context.Rbp, context.R14) = (0x7EEC, 8, 5);
            context.R15 = object;
            told(rva, &record, &context)
        };
        let report = |script: &Script, rva, address| report_at(script, rva, address, READS, 1);
        let mission = Script::of_the_mission();
        let said = report(&mission, VALUE, HANDLES[0]);
        assert_eq!(
            said[0],
            "  script 0x6c653e50 at +0xb, called from 0x0badcafe at +0x3"
        );
        assert!(said[1].contains("pack\\shared_minigame000"), "{said:?}");
        // Another of its reads, another script, and no script at all.
        assert_eq!(report(&mission, VALUE, 0x34).len(), 1);
        assert_eq!(
            report(&Script::new(7, &[0; 64]), 0x3DE_5CEA, 0),
            ["  script 0x00000007 at +0xb, called from 0x0badcafe at +0x3"]
        );
        assert!(report(&mission, 0x3DE_9BAB, HANDLES[0]).is_empty());

        // A call on an object that is not there, in any script and in the one
        // that is known for it.
        let called = "  script: it called method 8 of class 0x7eec with 5 values on an object that is not there";
        let other = Script::new(7, &[0; 64]);
        assert_eq!(report_at(&other, CALL, 0, READS, 0)[1..], [called]);
        let catering = Script::new(CATERING.program, &[0; 0x1_2000]);
        let said = report_at(&catering, CALL, 0, CATERING.offset, 0);
        assert!(
            said[0].starts_with("  script 0xa06a51d6 at +0x11a29,"),
            "{said:?}"
        );
        assert_eq!(said[1..], [called, CATERING_PLACE]);
        // Another call of its, and a read through an object that is there.
        assert_eq!(
            report_at(&catering, CALL, 0, CATERING.offset + 8, 0)[1..],
            [called]
        );
        assert_eq!(
            report_at(&catering, CALL, 0x10, CATERING.offset, 0x10).len(),
            1
        );
    }
}
