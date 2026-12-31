//! Made-up functions with records of their own, run instruction by
//! instruction beside the walk of [`jaxe_core::unwind`], so that the caller
//! it has to come to is known at each.

use super::*;
use windows_sys::Win32::System::Diagnostics::Debug::{
    IMAGE_RUNTIME_FUNCTION_ENTRY, RtlAddFunctionTable, RtlDeleteFunctionTable,
};

const RSP: usize = 4;
/// The registers a function gives back as it found them.
const KEPT: [usize; 8] = [3, 5, 6, 7, 12, 13, 14, 15];

/// The made-up stack: where it is, and its words, of which the caller's
/// begin at `TOP`.
const LOW: u64 = 0x10_0000;
const WORDS: usize = 4 << 10;
const TOP: u64 = LOW + (WORDS as u64 - 64) * 8;

/// Where the function, a part of it elsewhere and code of others are in the
/// image, and the two records.
const WHOLE: usize = 0x400;
const PART: usize = 0x800;
const OTHERS: usize = 0xE00;
const RECORDS: [usize; 2] = [0x40, 0x200];

const FUNCTIONS: u64 = 10_000;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }

    /// Takes one of `all` away.
    fn out_of(&mut self, all: &mut Vec<usize>) -> usize {
        all.swap_remove(self.below(all.len()))
    }
}

/// What an instruction does.
#[derive(Clone, Copy, Debug)]
enum Does {
    Push(usize),
    Pop(usize),
    /// Takes room on the stack, or gives it back.
    Room(i32),
    /// The first register is the second and so much.
    Lea(usize, usize, i32),
    /// The first register to where the second and so much leads, and back.
    Save(usize, usize, i32),
    Load(usize, usize, i32),
    /// The register is used for something else.
    Use(usize),
    Nothing,
    /// Returns or jumps out: the last one.
    Leaves,
}

impl Does {
    fn code(self) -> Vec<u8> {
        let one = |op: u8, r: usize| match r {
            0..8 => vec![op | r as u8],
            _ => vec![0x41, op | r as u8 & 7],
        };
        // The register, and what another and so much leads to.
        let two = |op: u8, r: usize, base: usize, n: i32| {
            let short = i8::try_from(n);
            let form = if short.is_ok() { 0x40 } else { 0x80 };
            let mut code = vec![0x48 | (r as u8 >> 3) << 2 | base as u8 >> 3, op];
            code.push(form | (r as u8 & 7) << 3 | base as u8 & 7);
            if base & 7 == RSP {
                code.push(0x24);
            }
            match short {
                Ok(n) => code.push(n as u8),
                Err(_) => code.extend(n.to_le_bytes()),
            }
            code
        };
        match self {
            Does::Push(r) => one(0x50, r),
            Does::Pop(r) => one(0x58, r),
            Does::Room(n) => {
                let (op, n) = if n < 0 { (0xEC, -n) } else { (0xC4, n) };
                match i8::try_from(n) {
                    Ok(n) => vec![0x48, 0x83, op, n as u8],
                    Err(_) => [&[0x48, 0x81, op][..], &n.to_le_bytes()].concat(),
                }
            }
            Does::Lea(r, base, n) => two(0x8D, r, base, n),
            Does::Save(r, base, n) => two(0x89, r, base, n),
            Does::Load(r, base, n) => two(0x8B, r, base, n),
            Does::Use(r) => vec![0x48 | r as u8 >> 3, 0xC7, 0xC0 | r as u8 & 7, 1, 2, 3, 4],
            Does::Nothing => vec![0x90],
            Does::Leaves => unreachable!("there are several"),
        }
    }
}

/// A function, or the part of it that is elsewhere.
#[derive(Default)]
struct Code {
    bytes: Vec<u8>,
    /// Where each instruction is, and what it does.
    does: Vec<(usize, Does)>,
    /// The codes for its record: what it has done of the prolog by a place.
    codes: Vec<Vec<u16>>,
    prolog: usize,
}

impl Code {
    fn put(&mut self, does: Does) {
        self.does.push((self.bytes.len(), does));
        self.bytes.extend(does.code());
    }

    /// An instruction of the prolog, which the record has as `op` with `info`.
    fn prolog(&mut self, does: Does, op: u16, info: usize, more: &[u16]) {
        self.put(does);
        self.prolog = self.bytes.len();
        let mut code = vec![self.prolog as u16 | op << 8 | (info as u16) << 12];
        code.extend(more);
        self.codes.push(code);
    }

    /// `r` to the frame and `at`, to which `base` and `n` lead.
    fn save(&mut self, r: usize, at: i32, (base, n): (usize, i32), random: &mut Random) {
        let does = Does::Save(r, base, n);
        if random.one_in(2) {
            self.prolog(does, 4, r, &[(at / 8) as u16]);
        } else {
            self.prolog(does, 5, r, &[at as u16, 0]);
        }
    }

    fn leaves(&mut self, code: &[u8]) {
        self.does.push((self.bytes.len(), Does::Leaves));
        self.bytes.extend(code);
    }

    /// The record: a part's goes on in that of the `whole`.
    fn record(&self, version: u8, frame: u8, whole: Option<[u32; 3]>) -> Vec<u8> {
        // Version 2 has where the epilogs are ahead of the others.
        let epilogs: &[u16] = if version == 2 { &[0x1608, 0x0600] } else { &[] };
        let codes = self.codes.iter().rev().flatten();
        let mut codes: Vec<u16> = epilogs.iter().chain(codes).copied().collect();
        let flags = if whole.is_some() { 4 } else { 0 };
        let mut record = vec![
            version | flags << 3,
            self.prolog as u8,
            codes.len() as u8,
            frame,
        ];
        codes.resize(codes.len().next_multiple_of(2), 0);
        record.extend(codes.iter().flat_map(|code| code.to_le_bytes()));
        record.extend(whole.iter().flatten().flat_map(|word| word.to_le_bytes()));
        record
    }
}

/// The forms that are easily got wrong.
#[derive(Clone, Copy)]
enum Rare {
    /// In the prolog of a part, with a frame register and more room taken
    /// after it was set.
    PartsProlog,
    /// In the epilog of a part that jumps to the function's own begin.
    PartToBegin,
    /// At `lea rsp, [r12 + n]` with an `n` that is a pop or its prefix.
    R12,
}

/// The way up from the function's begin, in its prolog, its body, its part
/// and its epilogs, leads to the caller with its registers.
#[test]
fn every_instruction_of_a_made_up_function_leads_to_its_caller() {
    let mut random = Random(5);
    // The image's memory, at the alignment of an entry.
    let mut image = vec![0u32; 0x400];
    let mut met = [0u32; 3];
    let (mut places, mut wrong) = (0u32, 0u32);
    let mut first = String::new();
    for round in 0..FUNCTIONS {
        let random = &mut random;
        let mut free = KEPT.to_vec();
        let mut whole = Code::default();
        // The prolog: registers pushed, room taken, and then in any order
        // others saved in that room and the frame register set.
        let framed = random.one_in(2);
        let mut pushed = Vec::new();
        if framed && random.one_in(3) {
            free.retain(|r| *r != 12);
            pushed.push(12);
        }
        for _ in 0..random.below(4) + 1 {
            pushed.push(random.out_of(&mut free));
        }
        for &r in &pushed {
            whole.prolog(Does::Push(r), 0, r, &[]);
        }
        let mut room = 0;
        for _ in 0..random.below(3) {
            let most = random.of(&[16, 16, 40, 1200]);
            let n = 8 * (1 + random.below(most) as i32);
            let does = Does::Room(-n);
            match n {
                ..=128 => whole.prolog(does, 2, n as usize / 8 - 1, &[]),
                _ if random.one_in(4) => whole.prolog(does, 1, 1, &[n as u16, 0]),
                _ => whole.prolog(does, 1, 0, &[(n / 8) as u16]),
            }
            room += n;
        }
        // The register, and what it is ahead of the frame: by anything, or by
        // all but some 0x40 bytes.
        let most = room / 16 * 16;
        let ahead = if random.one_in(2) {
            random.below(16) as i32 * 16
        } else {
            most - 0x40
        };
        let frame = framed.then(|| (pushed[0], ahead.clamp(0, most.min(0xF0))));
        // Where the frame and `at` is from, once all of it is set.
        let place = |at: i32| frame.map_or((RSP, at), |(r, ahead)| (r, at - ahead));
        let mut slots: Vec<usize> = (0..room as usize / 8).collect();
        let mut saved = Vec::new();
        let last = random.below(3);
        let sets = random.below(last + 1);
        for i in 0..=last {
            if i == sets
                && let Some((r, ahead)) = frame
            {
                whole.prolog(Does::Lea(r, RSP, ahead), 3, 0, &[]);
            }
            if i < last && !slots.is_empty() {
                let (r, at) = (
                    random.out_of(&mut free),
                    random.out_of(&mut slots) as i32 * 8,
                );
                whole.save(r, at, (RSP, at), random);
                saved.push((r, at));
            }
        }
        // The body, where all of them are used and `rsp` can move.
        let more = if framed && random.one_in(2) { 48 } else { 0 };
        let used = pushed.iter().chain(saved.iter().map(|(r, _)| r));
        for &r in used.filter(|r| frame.is_none_or(|(frame, _)| frame != **r)) {
            whole.put(Does::Use(r));
        }
        if more != 0 {
            whole.put(Does::Room(-more));
        }
        whole.put(Does::Nothing);
        let body = whole.does.len();
        // A part elsewhere, which saves registers of its own.
        let mut part = Code::default();
        let mut own = Vec::new();
        for _ in 0..random.below(4) {
            if !free.is_empty() && !slots.is_empty() {
                let at = random.out_of(&mut slots) as i32 * 8;
                own.push((random.out_of(&mut free), at));
            }
        }
        for &(r, at) in &own {
            part.save(r, at, place(at), random);
        }
        for &(r, _) in &own {
            part.put(Does::Use(r));
        }
        for &(r, at) in &own {
            let (base, n) = place(at);
            part.put(Does::Load(r, base, n));
        }
        // Both have an end: registers back, room back, and out.
        let mut jumps_to_begin = [false; 2];
        for (i, code) in [&mut whole, &mut part].into_iter().enumerate() {
            for &(r, at) in &saved {
                let (base, n) = place(at);
                code.put(Does::Load(r, base, n));
            }
            match place(room) {
                (RSP, 0) => {}
                (RSP, room) => code.put(Does::Room(room)),
                (r, n) => code.put(Does::Lea(RSP, r, n)),
            }
            for &r in pushed.iter().rev() {
                code.put(Does::Pop(r));
            }
            let at = [WHOLE, PART][i] + code.bytes.len() + 5;
            let jump = |to: usize| [&[0xE9][..], &(to as i32 - at as i32).to_le_bytes()].concat();
            jumps_to_begin[i] = random.one_in(4);
            if jumps_to_begin[i] {
                code.leaves(&jump(WHOLE));
            } else {
                let forms: [&[u8]; 6] = [
                    &[0xC3],
                    &[0xF3, 0xC3],
                    &[0xC2, 0, 0],
                    &[0x48, 0xFF, 0x25, 0, 0, 0, 0],
                    &[0x48, 0xFF, 0xE0],
                    &jump(OTHERS),
                ];
                code.leaves(random.of(&forms));
            }
        }
        // The image: its two entries, their records and the code.
        let version = if random.one_in(4) { 2 } else { 1 };
        let register = frame.map_or(0, |(r, ahead)| r as u8 | ((ahead / 16) as u8) << 4);
        let entry_of = |at: usize, code: &Code, record: usize| {
            [at, at + code.bytes.len(), record].map(|word| word as u32)
        };
        let entries = [
            entry_of(WHOLE, &whole, RECORDS[0]),
            entry_of(PART, &part, RECORDS[1]),
        ];
        let mut bytes = vec![0xCC; image.len() * 4];
        let mut put = |at: usize, new: &[u8]| bytes[at..at + new.len()].copy_from_slice(new);
        put(
            0,
            entries
                .map(|e| e.map(u32::to_le_bytes))
                .as_flattened()
                .as_flattened(),
        );
        put(RECORDS[0], &whole.record(version, register, None));
        put(
            RECORDS[1],
            &part.record(version, register, Some(entries[0])),
        );
        put(WHOLE, &whole.bytes);
        put(PART, &part.bytes);
        for (word, new) in image.iter_mut().zip(bytes.chunks_exact(4)) {
            *word = u32::from_le_bytes(new.try_into().unwrap());
        }
        let table = image.as_ptr().cast::<IMAGE_RUNTIME_FUNCTION_ENTRY>();
        let base = table as u64;
        // SAFETY: two entries for code of ours, taken away again below.
        assert!(unsafe { RtlAddFunctionTable(table, 2, base) });

        // The caller's registers and return address, and a stack where every
        // word is another.
        let mut stack: Vec<u64> = (0..WORDS as u64)
            .map(|i| 0x7100_0000_0000 | i << 4)
            .collect();
        let slot = |at: u64| {
            let inside = at % 8 == 0 && (LOW..LOW + WORDS as u64 * 8).contains(&at);
            inside.then(|| (at - LOW) as usize / 8)
        };
        let mut caller = Registers {
            rip: 0x7300_0000_0000 | round,
            of: std::array::from_fn(|i| 0x7200_0000_0000 | i as u64),
        };
        caller.of[RSP] = TOP + 8;
        stack[slot(TOP).unwrap()] = caller.rip;
        // The function runs to the end of its body, from there to its own
        // end and, with what was so at the body's end, through its part.
        let mut now = caller.of;
        now[RSP] = TOP;
        let mut at_body = now;
        for (code, at, from, to) in [
            (&whole, WHOLE, 0, body),
            (&whole, WHOLE, body, whole.does.len()),
            (&part, PART, 0, part.does.len()),
        ] {
            now = at_body;
            for &(offset, does) in &code.does[from..to] {
                let mut found = Registers {
                    rip: base + (at + offset) as u64,
                    of: now,
                };
                let word = |at: u64| slot(at).map(|i| stack[i]);
                // SAFETY: the image is there, and its entries are above.
                let there = unsafe { up(&mut found, entry, word) };
                let same = |i: &usize| found.of[*i] == caller.of[*i];
                let right = there && found.rip == caller.rip && same(&RSP) && KEPT.iter().all(same);
                places += 1;
                if !right {
                    wrong += 1;
                    if first.is_empty() {
                        first = format!("function {round}, {does:?} at {:#x}", at + offset);
                    }
                }
                let ends = matches!(does, Does::Leaves | Does::Pop(_));
                let rare = [
                    (at == PART && (1..part.prolog).contains(&offset) && more != 0)
                        .then_some(Rare::PartsProlog),
                    (at == PART && ends && jumps_to_begin[1]).then_some(Rare::PartToBegin),
                    matches!(does, Does::Lea(RSP, 12, 0x40 | 0x48 | 0x58)).then_some(Rare::R12),
                ];
                for rare in rare.into_iter().flatten() {
                    met[rare as usize] += 1;
                }
                let word_at =
                    |r: usize, n: i32| slot(now[r].wrapping_add_signed(n.into())).unwrap();
                match does {
                    Does::Push(r) => {
                        now[RSP] -= 8;
                        stack[slot(now[RSP]).unwrap()] = now[r];
                    }
                    Does::Pop(r) => {
                        now[r] = stack[word_at(RSP, 0)];
                        now[RSP] += 8;
                    }
                    Does::Room(n) => now[RSP] = now[RSP].wrapping_add_signed(n.into()),
                    Does::Lea(r, base, n) => now[r] = now[base].wrapping_add_signed(n.into()),
                    Does::Save(r, base, n) => stack[word_at(base, n)] = now[r],
                    Does::Load(r, base, n) => now[r] = stack[word_at(base, n)],
                    Does::Use(r) => now[r] = 0x7400_0000_0000 | r as u64,
                    Does::Nothing | Does::Leaves => {}
                }
            }
            if to == body {
                at_body = now;
            }
        }
        // SAFETY: the table from above.
        assert!(unsafe { RtlDeleteFunctionTable(table) });
    }
    println!("{places} places, rare ones {met:?}, wrong {wrong}");
    assert_eq!(wrong, 0, "of {places} places, the first: {first}");
    assert!(met.iter().all(|n| *n > 300), "{met:?}");
}
