use super::*;

/// An image of one function (or two parts of one) at 0x100, its record at
/// 0x20, filled with instructions that do nothing.
#[repr(C, align(16))]
struct Image([u8; 0x400], Option<(u64, u32, u32)>);

const BEGIN: u32 = 0x100;
const END: u32 = 0x180;

impl Image {
    fn new(record: &[u8]) -> Box<Self> {
        let mut image = Box::new(Image([0x90; 0x400], None));
        image.put(0x20, record);
        image
    }

    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn base(&self) -> u64 {
        self.0.as_ptr() as u64
    }

    fn entry(&self, pc: u64) -> Option<(u64, Function)> {
        let parts = [(BEGIN, END, 0x20), (0x200, 0x240, 0x60)];
        // The entry behind the function, if it has one, of this image or not.
        if let Some((image, begin, end)) = self.1
            && (self.base() + u64::from(begin)..self.base() + u64::from(end)).contains(&pc)
        {
            return Some((
                image,
                Function {
                    begin,
                    end,
                    record: 0x80,
                },
            ));
        }
        parts.into_iter().find_map(|(begin, end, record)| {
            let at = pc.checked_sub(self.base())?;
            let here = (u64::from(begin)..u64::from(end)).contains(&at);
            here.then_some((self.base(), Function { begin, end, record }))
        })
    }
}

/// Where the made-up stack is, and each of its words: its own number.
const LOW: u64 = 0x5000;
const WORDS: u64 = 64;
const HIGH: u64 = LOW + WORDS * 8;

fn word(at: u64) -> Option<u64> {
    (LOW..=HIGH - 8).contains(&at).then(|| (at - LOW) / 8)
}

/// From `at` in the image, with `rsp` and `rbp` as given and `rbx` 0xB.
fn from(image: &Image, at: u32, rsp: u64, rbp: u64) -> Option<Registers> {
    let mut r = Registers {
        rip: image.base() + u64::from(at),
        of: [0; 16],
    };
    (r.of[3], r.of[RSP], r.of[5]) = (0xB, rsp, rbp);
    // SAFETY: the image is there, and the entries are its own.
    unsafe { up(&mut r, |pc| image.entry(pc), word) }.then_some(r)
}

/// `rip`, `rsp`, `rbp` and `rbx` of the caller.
fn caller(image: &Image, at: u32, rsp: u64, rbp: u64) -> Option<(u64, u64, u64, u64)> {
    from(image, at, rsp, rbp).map(|r| (r.rip, r.of[RSP], r.of[5], r.of[3]))
}

/// push rbp; mov rbp, rsp
const FRAMED: [u8; 8] = [1, 4, 2, 0x05, 4, 0x03, 1, 0x50];

#[test]
fn a_frame_register_leads_to_the_caller_only_where_it_is_in_the_stack() {
    let image = Image::new(&FRAMED);
    let at = BEGIN + 0x20;
    assert_eq!(
        caller(&image, at, LOW, LOW + 80),
        Some((11, LOW + 96, 10, 0xB))
    );
    // To the last word there is, wherever `rsp` was.
    assert_eq!(
        caller(&image, at, 0, HIGH - 16),
        Some((WORDS - 1, HIGH, WORDS - 2, 0xB))
    );
    for rbp in [
        HIGH - 8,
        HIGH - 12,
        HIGH - 4,
        HIGH,
        HIGH + 8,
        LOW - 8,
        LOW - 1,
        0,
        u64::MAX,
        u64::MAX - 7,
    ] {
        assert_eq!(caller(&image, at, LOW, rbp), None, "rbp {rbp:#x}");
    }
    // In the prolog, ahead of where it is set, it is the caller's.
    assert_eq!(caller(&image, BEGIN, LOW, 0), Some((0, LOW + 8, 0, 0xB)));
    assert_eq!(
        caller(&image, BEGIN + 1, LOW, 0),
        Some((1, LOW + 16, 0, 0xB))
    );
}

#[test]
fn a_frame_register_ahead_of_the_frame_counts_from_the_frame() {
    // push rbp; sub rsp, 0x20; lea rbp, [rsp + 0x10]; mov [rsp + 0x30], rbx
    let image = Image::new(&[1, 14, 5, 0x15, 14, 0x34, 6, 0, 10, 0x03, 5, 0x32, 1, 0x50]);
    let at = BEGIN + 0x20;
    assert_eq!(caller(&image, at, 0, LOW + 16), Some((5, LOW + 48, 4, 6)));
    // `rbx` is past the end although the way to the caller is not.
    assert_eq!(caller(&image, at, 0, HIGH - 32), None);
    assert_eq!(
        caller(&image, at, 0, HIGH - 40),
        Some((WORDS - 2, HIGH - 8, WORDS - 3, WORDS - 1))
    );
    // At its 11th byte the frame is set and `rbx` not saved yet.
    assert_eq!(
        caller(&image, BEGIN + 11, 0, LOW + 16),
        Some((5, LOW + 48, 4, 0xB))
    );
    assert_eq!(
        caller(&image, BEGIN + 9, LOW, 0),
        Some((5, LOW + 48, 4, 0xB))
    );
}

#[test]
fn a_register_saved_ahead_of_the_frame_register_counts_from_the_stack() {
    // push rbp; sub rsp, 0x20; mov [rsp + 0x18], rbx; mov rbp, rsp
    let image = Image::new(&[1, 13, 5, 0x05, 13, 0x03, 10, 0x34, 3, 0, 5, 0x32, 1, 0x50]);
    let saved = Some((5, LOW + 48, 4, 3));
    assert_eq!(caller(&image, BEGIN + 10, LOW, 0), saved);
    assert_eq!(caller(&image, BEGIN + 13, 0, LOW), saved);
}

#[test]
fn room_and_registers_far_away_are_read_where_they_are_or_not_at_all() {
    // sub rsp, 0x80 (in eighths), rbx at 0x90
    let near = Image::new(&[1, 7, 4, 0, 7, 0x34, 0x12, 0, 7, 0x01, 0x10, 0]);
    assert_eq!(
        caller(&near, BEGIN + 0x20, LOW, 3),
        Some((16, LOW + 0x88, 3, 0x12))
    );
    assert_eq!(caller(&near, BEGIN + 0x20, HIGH - 0x90, 3), None);
    assert_eq!(
        caller(&near, BEGIN + 0x20, HIGH - 0x98, 3),
        Some((WORDS - 3, HIGH - 0x10, 3, WORDS - 1))
    );
    // The same in the long forms, whose numbers are bytes.
    let far = Image::new(&[1, 7, 6, 0, 7, 0x35, 0x90, 0, 0, 0, 7, 0x11, 0x80, 0, 0, 0]);
    assert_eq!(
        caller(&far, BEGIN + 0x20, LOW, 3),
        Some((16, LOW + 0x88, 3, 0x12))
    );
    // A megabyte and more than four gigabytes less one: out, wherever from.
    for room in [[0, 0, 0x10, 0], [0xF8, 0xFF, 0xFF, 0xFF]] {
        let mut image = Image::new(&[1, 7, 3, 0, 7, 0x11, 0, 0, 0, 0]);
        image.put(0x26, &room);
        assert_eq!(caller(&image, BEGIN + 0x20, LOW, 3), None);
    }
}

#[test]
fn a_frame_of_the_processor_gives_its_own_return_address() {
    for (code, ahead) in [(0x0A, 0), (0x1A, 8)] {
        let image = Image::new(&[1, 0, 1, 0, 0, code]);
        // `rip` is its first word, `rsp` its fourth.
        assert_eq!(
            caller(&image, BEGIN + 0x20, LOW + 40 - ahead, 3),
            Some((5, 8, 3, 0xB))
        );
        assert_eq!(caller(&image, BEGIN + 0x20, HIGH - 24 - ahead, 3), None);
    }
}

#[test]
fn a_part_of_a_function_goes_on_in_the_record_of_the_whole() {
    let mut image = Image::new(&FRAMED);
    // The part has saved rbx itself, and made room. Three codes take the
    // space of four.
    let whole: Vec<u8> = [BEGIN, END, 0x20]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    image.put(
        0x60,
        &[4 << 3 | 1, 5, 3, 0x05, 5, 0x34, 3, 0, 1, 0x02, 0, 0],
    );
    image.put(0x6C, &whole);
    assert_eq!(
        caller(&image, 0x210, 0, LOW + 80),
        Some((11, LOW + 96, 10, 13))
    );
    assert_eq!(caller(&image, 0x210, 0, 0), None);
    // A chain that leads to itself ends.
    let itself: Vec<u8> = [0x200, 0x240, 0x60]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    image.put(0x6C, &itself);
    assert_eq!(caller(&image, 0x210, 0, LOW + 80), None);
}

#[test]
fn an_epilog_is_run_from_where_it_was_left() {
    let mut image = Image::new(&[1, 5, 3, 0x05, 5, 0x03, 2, 0x50, 1, 0x30]);
    let epilog = |image: &mut Image, code: &[u8]| {
        image.put(0x100, &[0x90; 0x80]);
        image.put(0x140, code);
    };
    // lea rsp, [rbp + 8]; pop rbx; ret
    epilog(&mut image, &[0x48, 0x8D, 0x65, 8, 0x5B, 0xC3]);
    assert_eq!(
        caller(&image, 0x140, 0, LOW + 8),
        Some((3, LOW + 32, LOW + 8, 2))
    );
    assert_eq!(
        caller(&image, 0x144, LOW + 80, 0),
        Some((11, LOW + 96, 0, 10))
    );
    assert_eq!(
        caller(&image, 0x145, LOW + 80, 0),
        Some((10, LOW + 88, 0, 0xB))
    );
    // Where it leads out of the stack, there is no caller.
    for rbp in [0, HIGH - 8, HIGH - 16] {
        assert_eq!(caller(&image, 0x140, LOW, rbp), None, "rbp {rbp:#x}");
    }
    // Nor where a register it takes is not there, though the return is.
    assert_eq!(caller(&image, 0x144, LOW - 8, LOW), None);
    assert_eq!(caller(&image, 0x145, HIGH, LOW), None);
    // add rsp, 16; pop r12; jmp out of the function
    epilog(
        &mut image,
        &[0x48, 0x83, 0xC4, 16, 0x41, 0x5C, 0xE9, 0, 1, 0, 0],
    );
    let left = from(&image, 0x140, LOW, 0).unwrap();
    assert_eq!((left.rip, left.of[RSP], left.of[12]), (3, LOW + 32, 2));
    // The same with a jump to where a table says: jmp [rax + 0x30]
    epilog(
        &mut image,
        &[0x48, 0x83, 0xC4, 16, 0x41, 0x5C, 0x48, 0xFF, 0x60, 0x30],
    );
    let left = from(&image, 0x144, LOW + 16, 0).unwrap();
    assert_eq!((left.rip, left.of[RSP], left.of[12]), (3, LOW + 32, 2));
    // A jump within the function is none: the record tells, and `rbp`.
    epilog(&mut image, &[0x5B, 0xEB, 0x10]);
    assert_eq!(
        caller(&image, 0x140, LOW, LOW + 80),
        Some((12, LOW + 104, 10, 11))
    );
    // Nor is one to another part of the same function.
    let whole: Vec<u8> = [BEGIN, END, 0x20]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    image.put(0x60, &[4 << 3 | 1, 0, 0, 0x05]);
    image.put(0x64, &whole);
    epilog(&mut image, &[0xE9, 0xBB, 0, 0, 0]);
    assert_eq!(
        caller(&image, 0x140, LOW, LOW + 80),
        Some((12, LOW + 104, 10, 11))
    );
    // A register taken off the stack in the middle of a function is not
    // the end of it, even where the stack is no more.
    epilog(&mut image, &[0x5B, 0x90, 0xC3]);
    assert_eq!(
        caller(&image, 0x140, 0, LOW + 80),
        Some((12, LOW + 104, 10, 11))
    );
}

/// As in `ntdll`, `kernelbase` and `ucrtbase`: the function looks at
/// something with one register saved and leaves, or goes on with its prolog.
#[test]
fn an_exit_ahead_of_the_prologs_end_is_run_from_where_it_was_left() {
    // push rbx; test ecx, ecx; jnz +2; pop rbx; ret; sub rsp, 0x20
    let mut image = Image::new(&[1, 11, 2, 0, 11, 0x32, 1, 0x30]);
    image.put(
        0x100,
        &[
            0x53, 0x85, 0xC9, 0x75, 2, 0x5B, 0xC3, 0x48, 0x83, 0xEC, 0x20,
        ],
    );
    // The saved rbx on top, then the return.
    let pushed = Some((1, LOW + 16, 3, 0));
    for at in [0x101, 0x103, 0x105] {
        assert_eq!(caller(&image, at, LOW, 3), pushed, "{at:#x}");
    }
    // It is taken back: only the return is there.
    assert_eq!(
        caller(&image, 0x106, LOW + 8, 3),
        Some((1, LOW + 16, 3, 0xB))
    );
    // Behind the exit the prolog goes on with it saved.
    assert_eq!(caller(&image, 0x107, LOW, 3), pushed);
    assert_eq!(caller(&image, 0x10B, LOW, 3), Some((5, LOW + 48, 3, 4)));
}

/// As there too: the entry ends and the return its epilog comes to is the
/// first of the next one.
#[test]
fn an_epilog_goes_on_behind_the_entrys_end_where_the_image_has_code() {
    // push rbx; sub rsp, 0x20
    let mut image = Image::new(&[1, 5, 2, 0, 5, 0x32, 1, 0x30]);
    // add rsp, 0x20; pop rbx | ret
    image.put(0x17B, &[0x48, 0x83, 0xC4, 0x20, 0x5B, 0xC3]);
    let before = Some((5, LOW + 48, 3, 4));
    let wrong = Some((9, LOW + 80, 3, 8));
    // No entry covers what is behind: it is not looked at, and the record
    // gives the room back once more.
    assert_eq!(caller(&image, 0x17B, LOW, 3), before);
    assert_eq!(caller(&image, 0x17F, LOW + 32, 3), wrong);
    // Nor where it is another image's, or does not begin there yet.
    for other in [
        (image.base() + 0x1000, END, 0x190),
        (image.base(), END + 1, 0x190),
    ] {
        image.1 = Some(other);
        assert_eq!(caller(&image, 0x17F, LOW + 32, 3), wrong);
    }
    // The next function of the image, of any length.
    for to in [END + 1, END + 0x10] {
        image.1 = Some((image.base(), END, to));
        assert_eq!(caller(&image, 0x17B, LOW, 3), before);
        assert_eq!(caller(&image, 0x17F, LOW + 32, 3), before);
    }
    // What follows is no epilog's end: the function goes on there.
    image.put(0x180, &[0x90]);
    assert_eq!(caller(&image, 0x17F, LOW + 32, 3), wrong);
}

#[test]
fn code_without_a_record_has_its_return_address_on_top() {
    let image = Image::new(&FRAMED);
    assert_eq!(
        caller(&image, 0x300, LOW + 16, 7),
        Some((2, LOW + 24, 7, 0xB))
    );
    for rsp in [0, LOW - 8, HIGH - 4, HIGH, u64::MAX] {
        assert_eq!(caller(&image, 0x300, rsp, 7), None, "rsp {rsp:#x}");
    }
    // A record of a form that is not known says nothing.
    let mut later = Image::new(&FRAMED);
    later.put(0x20, &[3]);
    assert_eq!(caller(&later, BEGIN + 0x20, LOW, LOW + 80), None);
}
