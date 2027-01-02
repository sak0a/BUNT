use super::*;

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
};

const PATHS: u32 = 0xFFEF;

#[test]
fn passes_are_a_hexadecimal_number_of_those_the_title_has_a_path_for() {
    for (text, passes) in [("0", 0), (" 0xDE4F ", 0xDE4F), ("0X5e4f", 0x5E4F), ("ffef", PATHS)] {
        assert_eq!(parse(text, PATHS), Some(passes), "{text:?}");
    }
    for text in ["10", "FFFF", "1DE4F", "", "0x", "+4", "-4", "on", "DE4F,1"] {
        assert_eq!(parse(text, PATHS), None, "{text:?}");
    }
}

/// By turns the title's own word comes back as the title has it by then, not as it was at the first frame and not with
/// what we left in it.
#[test]
fn the_titles_own_word_comes_back_with_what_the_title_changed_meanwhile() {
    let mut word = Word::new();
    assert_eq!(word.next(0xDE0D, Some(0x20A0)), 0x20A0);
    // The title adds two passes to what stands there.
    assert_eq!(word.next(0x20A0 | 0x42, Some(0x20A0)), 0x20A0);
    assert_eq!(word.next(0x20A0, None), 0xDE4F);
    assert_eq!(word.next(0xDE4F, None), 0xDE4F);
    // It takes one away while its own stands, and one of ours that is none of its own.
    assert_eq!(word.next(0x5E4F, Some(0x2001)), 0x2001);
    assert_eq!(word.next(0x0001, None), 0x5E4F);
    // And one that both have.
    assert_eq!(word.next(0x5E4F, Some(0x0001)), 0x0001);
    assert_eq!(word.next(0x0000, None), 0x5E4E);
    assert_eq!(word.changed, 4);
}

/// The title's copying function and a caller of it, at their places in an image that has nothing else.
struct Title {
    base: usize,
    table: AsyncPasses,
    switch: usize,
}

impl Title {
    fn new(change: bool) -> Title {
        let s = bunt_game::hooks::hooks(BUILD).unwrap().subrender.unwrap();
        let table = s.async_passes;
        // The byte that the copying function compares, by its own displacement.
        let by = i32::from_le_bytes(table.copy.old[4..8].try_into().unwrap());
        let switch = (table.copy.rva + 9).wrapping_add_signed(by as isize);
        let size = switch.max(table.word) + 0x1000;
        // SAFETY: a reservation of ours, of which only these pages are used.
        let base = unsafe {
            let base = VirtualAlloc(std::ptr::null(), size, MEM_RESERVE, PAGE_NOACCESS) as usize;
            assert_ne!(base, 0);
            for at in [table.copy.rva, table.handed.rva, table.word, switch] {
                let page = (base + at - 16) & !0xFFF;
                assert!(!VirtualAlloc(page as _, 0x2000, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            }
            base
        };
        let title = Title { base, table, switch };
        let mut copy = table.copy.old.to_vec();
        // (`xor eax, eax` in its other form: the same work in other bytes.)
        if change {
            copy[..2].copy_from_slice(&[0x33, 0xC0]);
        }
        title.write(table.copy.rva, &copy);
        title.write(table.handed.rva - 4, &[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
        title.write(table.handed.rva, &table.handed.bytes);
        title.write(table.handed.rva + 5, &[0x48, 0x83, 0xC4, 0x28, 0xC3]); // add rsp, 0x28; ret
        title.write(switch, &[1]);
        title.set(0xDE4F);
        title
    }

    fn write(&self, rva: usize, bytes: &[u8]) {
        // SAFETY: a page committed above.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.base + rva) as *mut u8, bytes.len()) };
    }

    fn set(&self, word: u32) {
        self.write(self.table.word, &word.to_le_bytes());
    }

    fn call(&self) -> [u8; 5] {
        // SAFETY: as above.
        unsafe { ((self.base + self.table.handed.rva) as *const [u8; 5]).read() }
    }

    /// The title hands a frame over: the passes of that frame, and those of the next.
    fn hands_over(&self) -> [u32; 2] {
        // SAFETY: the code written above.
        unsafe {
            let hand: extern "system" fn() = std::mem::transmute(self.base + self.table.handed.rva - 4);
            hand();
            let word = (self.base + self.table.word) as *const u32;
            [word.add(1).read(), word.read()]
        }
    }
}

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// Through the title's own function and call, on both sides of a frame: the frame handed over keeps the word it was
/// prepared with, the next has the one asked for. Without the switch, with one that is none, and where the code is not
/// the one we know, the title's call stays as it is.
#[test]
fn a_frame_keeps_its_passes_and_the_next_has_those_asked_for() {
    const CASE: &str = "BUNT_TEST_ASYNC_PASSES";
    let Ok(case) = std::env::var(CASE) else {
        for (case, passes) in [
            ("hooked", Some("0x5E43")),
            ("untouched", None),
            ("untouched", Some(" ")),
            ("untouched", Some("0x10")),
            ("other code", Some("0x5E43")),
        ] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "async_passes::tests::a_frame_keeps_its_passes_and_the_next_has_those_asked_for"])
                .env_remove(SWITCH)
                .env_remove("BUNT_TURNS")
                .env(CASE, case);
            if let Some(passes) = passes {
                child.env(SWITCH, passes);
            }
            let out = child.output().unwrap();
            assert!(out.status.success(), "{case}, {passes:?}: {}", String::from_utf8_lossy(&out.stdout));
        }
        return;
    };
    let title = Title::new(case == "other code");
    install(BUILD, title.base);
    if case != "hooked" {
        assert_eq!(title.call(), title.table.handed.bytes);
        assert_eq!([title.hands_over(), title.hands_over()], [[0xDE4F; 2]; 2]);
        return;
    }
    assert_ne!(title.call(), title.table.handed.bytes);
    assert_eq!(title.hands_over(), [0xDE4F, 0x5E43]);
    assert_eq!(title.hands_over(), [0x5E43; 2]);
    // What the title adds itself is not in the next frame either.
    title.set(0x5E43 | 0x4);
    assert_eq!(title.hands_over(), [0x5E47, 0x5E43]);
    // With its async compute off no pass goes there, whatever is asked.
    title.write(title.switch, &[0]);
    assert_eq!(title.hands_over(), [0, 0x5E43]);
}
