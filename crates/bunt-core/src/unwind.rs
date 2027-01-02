//! The callers of a thread, found by the unwind records of the images they
//! are in, with every read of its stack checked.
//!
//! `RtlVirtualUnwind` reads the stack where the registers lead it. A function
//! with a frame register is unwound from that register, a saved one is read
//! at an offset the record names, and room is given back by the size it
//! names. In a thread that is reported because something went wrong with it,
//! or behind code without a record, such a register can hold anything. It
//! read address 0 so, in the crash reporter and in the watcher of a freeze.
//! Here the caller says what of the stack is there ([`up`]'s `word`), and the
//! walk ends at the first word that is not.
//!
//! The records are those of the x64 exception handling Microsoft documents.
//! What a caller needs is the return address and the integer registers, so
//! the vector registers are left as they are.

/// `rip` and the integer registers by the numbers unwind records have for
/// them, which are those of the instruction set and the order in `CONTEXT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registers {
    pub rip: u64,
    pub of: [u64; 16],
}

const RSP: usize = 4;

/// `RUNTIME_FUNCTION`: where a function (or a part of one) begins and ends,
/// and its unwind record, from the image's start.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Function {
    pub begin: u32,
    pub end: u32,
    pub record: u32,
}

/// More links than a chain of records has: one that leads in a circle ends.
const LINKS: usize = 32;
/// The flag of a record that goes on in another.
const CHAINED: u8 = 4;

/// The fixed part of an unwind record.
struct Record {
    at: u64,
    flags: u8,
    prolog: u32,
    codes: usize,
    /// The frame register, if there is one, and what it is ahead of the frame.
    frame: Option<(usize, u64)>,
}

/// # Safety
/// `image` is loaded and has a record at `at`, as for what follows.
unsafe fn record(image: u64, at: u32) -> Option<Record> {
    let at = image + u64::from(at);
    // SAFETY: the caller's.
    let [head, prolog, codes, frame] = unsafe { (at as *const [u8; 4]).read() };
    // (A version yet to come has another form.)
    matches!(head & 7, 1 | 2).then_some(Record {
        at,
        flags: head >> 3,
        prolog: u32::from(prolog),
        codes: usize::from(codes),
        frame: (frame & 15 != 0).then_some((usize::from(frame & 15), u64::from(frame >> 4) * 16)),
    })
}

impl Record {
    /// Two bytes of the codes, or of what an earlier code has there.
    unsafe fn code(&self, i: usize) -> [u8; 2] {
        // SAFETY: the caller's: `i` is within the record.
        unsafe { ((self.at + 4) as *const [u8; 2]).add(i).read() }
    }

    unsafe fn half(&self, i: usize) -> u64 {
        // SAFETY: as above.
        u64::from(u16::from_le_bytes(unsafe { self.code(i) }))
    }

    /// The record it goes on in: behind the codes, whose room is even.
    unsafe fn next(&self) -> Option<Function> {
        if self.flags & CHAINED == 0 {
            return None;
        }
        let at = self.at + 4 + (self.codes as u64).next_multiple_of(2) * 2;
        // SAFETY: as above.
        Some(unsafe { (at as *const Function).read_unaligned() })
    }
}

/// The entry an indirect one stands for.
unsafe fn direct(image: u64, function: Function) -> Function {
    if function.record & 1 == 0 {
        return function;
    }
    // SAFETY: the caller's: an entry of the image, and so is the one it names.
    unsafe { ((image + u64::from(function.record & !1)) as *const Function).read_unaligned() }
}

/// The function that a part of it belongs to.
unsafe fn whole(image: u64, function: Function) -> Function {
    // SAFETY: the caller's.
    unsafe {
        let mut part = direct(image, function);
        for _ in 0..LINKS {
            match record(image, part.record).and_then(|r| r.next()) {
                Some(next) => part = direct(image, next),
                None => break,
            }
        }
        part
    }
}

/// From a function to its caller, as if the function returned: false where
/// the way up leads out of the stack, and then `r` is of no use.
///
/// `entry` gives the image that holds an address and its entry there
/// (`RtlLookupFunctionEntry`), and nothing for code without one, which is
/// taken for a function that has not touched its stack. `word` gives the
/// eight bytes at an address of the stack, and nothing where they are not
/// there.
///
/// # Safety
/// The images of `entry` are loaded and stay so, and the entries are theirs.
pub unsafe fn up(
    r: &mut Registers,
    entry: impl Fn(u64) -> Option<(u64, Function)>,
    word: impl Fn(u64) -> Option<u64>,
) -> bool {
    // SAFETY: the caller's.
    unsafe { step(r, &entry, &word) }.is_some()
}

unsafe fn step(
    r: &mut Registers,
    entry: &dyn Fn(u64) -> Option<(u64, Function)>,
    word: &dyn Fn(u64) -> Option<u64>,
) -> Option<()> {
    let Some((image, function)) = entry(r.rip) else {
        return back(r, word);
    };
    // SAFETY: the caller's, for all that is read of the image.
    unsafe {
        let mut function = direct(image, function);
        let mut done = (r.rip.wrapping_sub(image) as u32).wrapping_sub(function.begin);
        let first = record(image, function.record)?;
        // (Asked in the prolog too: some functions leave before it is over,
        // and have taken back by then what it had done.)
        if in_epilog(r, image, function, &first, entry, word)? {
            return back(r, word);
        }
        for _ in 0..LINKS {
            let record = record(image, function.record)?;
            if undo(r, &record, done, word)? {
                // The processor's own frame: it had the caller's `rip` too.
                return Some(());
            }
            let Some(next) = record.next() else {
                return back(r, word);
            };
            // All of a function's prolog ran before a part of it that is
            // somewhere else.
            (function, done) = (direct(image, next), u32::MAX);
        }
        None
    }
}

/// Takes the return address from the stack.
fn back(r: &mut Registers, word: &dyn Fn(u64) -> Option<u64>) -> Option<()> {
    r.rip = word(r.of[RSP])?;
    r.of[RSP] = r.of[RSP].wrapping_add(8);
    Some(())
}

/// Takes back what the prolog has done in its first `done` bytes, last first.
/// True where the frame was made by the processor, and `rip` is the caller's.
unsafe fn undo(
    r: &mut Registers,
    record: &Record,
    done: u32,
    word: &dyn Fn(u64) -> Option<u64>,
) -> Option<bool> {
    // SAFETY: the caller's; no code is read past the record's.
    let code = |i: usize| (i < record.codes).then(|| unsafe { record.code(i) });
    let half = |i: usize| (i < record.codes).then(|| unsafe { record.half(i) });
    let ran = |i: usize| code(i).is_some_and(|[at, _]| u32::from(at) <= done);
    let slots = |[_, op]: [u8; 2]| match op & 15 {
        0 | 2 | 3 | 10 => Some(1),
        1 if op >> 4 != 0 => Some(3),
        1 | 4 | 6 | 8 => Some(2),
        5 | 7 | 9 => Some(3),
        _ => None,
    };
    // Where the frame begins that saved registers are counted from: the
    // frame register tells, once the prolog has set it. A part of a function
    // has it set from its begin on.
    let mut frame = r.of[RSP];
    if let Some((register, ahead)) = record.frame {
        let (mut set, mut i) = (done >= record.prolog || record.flags & CHAINED != 0, 0);
        while !set && let Some(at) = code(i) {
            set = at[1] & 15 == 3 && ran(i);
            i += slots(at)?;
        }
        if set {
            frame = r.of[register].wrapping_sub(ahead);
        }
    }
    let mut machine = false;
    let mut i = 0;
    while let Some(at) = code(i) {
        let of = usize::from(at[1] >> 4);
        let wide = || Some(half(i + 1)? | half(i + 2)? << 16);
        if ran(i) {
            let rsp = r.of[RSP];
            match at[1] & 15 {
                0 => {
                    r.of[RSP] = rsp.wrapping_add(8);
                    r.of[of] = word(rsp)?;
                }
                1 => {
                    let room = if of == 0 { half(i + 1)? * 8 } else { wide()? };
                    r.of[RSP] = rsp.wrapping_add(room);
                }
                2 => r.of[RSP] = rsp.wrapping_add(of as u64 * 8 + 8),
                3 => r.of[RSP] = frame,
                4 => r.of[of] = word(frame.wrapping_add(half(i + 1)? * 8))?,
                5 => r.of[of] = word(frame.wrapping_add(wide()?))?,
                10 => {
                    // (With an error code ahead of it, where the code says so.)
                    let at = rsp.wrapping_add(of as u64 * 8);
                    r.rip = word(at)?;
                    r.of[RSP] = word(at.wrapping_add(24))?;
                    machine = true;
                }
                // Vector registers, and what a record of version 2 says of
                // the epilogs, which are found by their code here.
                _ => {}
            }
        }
        i += slots(at)?;
    }
    Some(machine)
}

/// Where the code ends that is there behind `end`, an entry's end. An entry of
/// the same image that covers that place says so: what it covers is the
/// image's code as much as what the first one does. Without one nothing is
/// known of the bytes there, and nothing is read.
fn behind(image: u64, end: u64, entry: &dyn Fn(u64) -> Option<(u64, Function)>) -> u64 {
    match entry(end) {
        Some((other, next)) if other == image => image + u64::from(next.end),
        _ => end,
    }
}

/// Whether `r.rip` is in an epilog, whose rest is then done to `r` up to the
/// return. An epilog has a form of its own: room given back, registers taken
/// from the stack, and the return or a jump out of the function.
///
/// It can go on behind the entry's end: functions of Windows' own share the
/// return of the next one.
unsafe fn in_epilog(
    r: &mut Registers,
    image: u64,
    function: Function,
    record: &Record,
    entry: &dyn Fn(u64) -> Option<(u64, Function)>,
    word: &dyn Fn(u64) -> Option<u64>,
) -> Option<bool> {
    let (begin, end) = (
        image + u64::from(function.begin),
        image + u64::from(function.end),
    );
    let mut pc = r.rip;
    let last = std::cell::OnceCell::new();
    // SAFETY: the caller's: the function's own code, and that of the image
    // behind it. Past that is none.
    let byte = |at: u64| {
        if at < end || at < *last.get_or_init(|| behind(image, end, entry)) {
            unsafe { (at as *const u8).read() }
        } else {
            0
        }
    };
    let near = |at: u64| byte(at) as i8 as i64 as u64;
    let far = |at: u64| i32::from_le_bytes([0, 1, 2, 3].map(|i| byte(at + i))) as i64 as u64;
    let mut after = r.clone();
    // A register that is not there matters only if this is an epilog.
    let mut there = true;
    match [byte(pc), byte(pc + 1), byte(pc + 2)] {
        [0x48, 0x83, 0xC4] => {
            after.of[RSP] = after.of[RSP].wrapping_add(near(pc + 3));
            pc += 4;
        }
        [0x48, 0x81, 0xC4] => {
            after.of[RSP] = after.of[RSP].wrapping_add(far(pc + 3));
            pc += 7;
        }
        // lea rsp, [frame register + n]. (r12 takes another byte there. It is
        // left to the record then: nothing is given back yet.)
        [rex @ (0x48 | 0x49), 0x8D, to]
            if to >> 3 & 7 == 4 && to & 7 != 4 && matches!(to >> 6, 1 | 2) =>
        {
            let from = usize::from(rex & 1) << 3 | usize::from(to & 7);
            if record.frame.is_none_or(|(register, _)| register != from) {
                return Some(false);
            }
            let short = to >> 6 == 1;
            after.of[RSP] = r.of[from].wrapping_add(if short { near(pc + 3) } else { far(pc + 3) });
            pc += if short { 4 } else { 7 };
        }
        _ => {}
    }
    loop {
        let (rex, op) = match byte(pc) {
            rex @ 0x40..=0x4F => (rex, byte(pc + 1)),
            op => (0, op),
        };
        if !(0x58..=0x5F).contains(&op) {
            break;
        }
        let rsp = after.of[RSP];
        after.of[RSP] = rsp.wrapping_add(8);
        match word(rsp) {
            Some(value) => after.of[usize::from(rex & 1) << 3 | usize::from(op & 7)] = value,
            None => there = false,
        }
        pc += if rex == 0 { 1 } else { 2 };
    }
    let out = |to: u64| {
        if (begin..end).contains(&to) {
            // To its own begin it calls itself, unless it begins elsewhere.
            return to == begin && record.flags & CHAINED == 0;
        }
        // A jump to another part of the same function is none out of it, but
        // to its very begin it calls itself.
        // SAFETY: the caller's.
        entry(to).is_none_or(|(other, part)| unsafe {
            let all = whole(image, function);
            other != image || whole(image, part) != all || to == image + u64::from(all.begin)
        })
    };
    let ends = match [byte(pc), byte(pc + 1), byte(pc + 2)] {
        [0xC3 | 0xC2, ..] | [0xF2 | 0xF3, 0xC3, _] => true,
        [0xEB, ..] => out((pc + 2).wrapping_add(near(pc + 1))),
        [0xE9, ..] => out((pc + 5).wrapping_add(far(pc + 1))),
        [0xFF, 0x25, _] | [0x48, 0xFF, 0x25] => true,
        // jmp register, with the prefix that marks it as an epilog's.
        [0x48..=0x4F, 0xFF, to] => to >> 3 & 7 == 4,
        _ => false,
    };
    if ends {
        *r = after;
        return there.then_some(true);
    }
    Some(false)
}

/// Windows' lookup, for [`up`]'s `entry`.
#[cfg(windows)]
pub fn entry(pc: u64) -> Option<(u64, Function)> {
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn RtlLookupFunctionEntry(
            pc: u64,
            image: *mut u64,
            history: *mut std::ffi::c_void,
        ) -> *const Function;
    }
    let mut image = 0;
    // SAFETY: looks up the entry that covers `pc`, if there is one, which is
    // the image's own and is there as long as the image.
    unsafe {
        let found = RtlLookupFunctionEntry(pc, &mut image, std::ptr::null_mut());
        found.as_ref().map(|f| (image, *f))
    }
}

#[cfg(test)]
mod tests;
