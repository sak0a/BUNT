//! Finer textures while the player drives fast, if asked for
//! (`BUNT_FINER_AT_SPEED=1`).
//!
//! Each streamed texture has one of four levels, 0 the coarsest and 3 the
//! finest. Before the title takes one up it asks a small function
//! (title+0x4FCAB50) with the level it wants and the one there is. A wish for
//! the same or a coarser one is granted. From 28 m/s on (100 km/h) in a
//! vehicle a finer one is not: small things get 0, large ones 2 at most. The
//! console's drive has less to read that way, and a road under a fast car
//! stays as coarse as it was from afar.
//!
//! With the switch every wish is granted, at every speed: two bytes of the
//! function change, the jump to the rule. What the title wants by distance
//! stays, and so do the texture detail and what it leaves out under
//! pressure. This costs reads and the card's memory while driving, so it is
//! off until a lap at speed has measured it.
//!
//! The change is Hustler AMD's (8a309695, `at_speed.rs`). What the rule
//! answers is as Tequila (eb283cfa, `at_speed.rs`) and LarpCity (1ff36537,
//! `stream_speed.rs`) read it, whose first bytes of it are compared here. All
//! are GPL-3.0-or-later.

const SWITCH: &str = "BUNT_FINER_AT_SPEED";

/// `fn(wanted, has, thing) -> level`: `cmp cl, dl`; `ja` to the rule;
/// `mov eax, ecx`; `ret`. The rule begins with whether the player drives:
/// `cmp byte ptr [rip+..], 1`.
const MAY_RISE: usize = 0x4FC_AB50;
const RULE: [u8; 14] = [
    0x38, 0xD1, 0x77, 0x03, 0x89, 0xC8, 0xC3, 0x80, 0x3D, 0xBF, 0xCC, 0x90, 0x04, 0x01,
];
/// The same with two no-ops for the jump.
const GRANTED: [u8; 14] = [
    0x38, 0xD1, 0x90, 0x90, 0x89, 0xC8, 0xC3, 0x80, 0x3D, 0xBF, 0xCC, 0x90, 0x04, 0x01,
];

fn asked(value: Option<&str>) -> bool {
    let value = value.unwrap_or_default().trim();
    ["1", "on", "true", "yes"]
        .iter()
        .any(|on| value.eq_ignore_ascii_case(on))
}

/// Installs it in the image at `base` if the switch asks for it; false if the
/// title keeps its rule. Call before the title runs.
pub fn install(blake3_hex: &str, base: usize) -> bool {
    asked(std::env::var(SWITCH).ok().as_deref()) && grant(blake3_hex, base)
}

fn grant(blake3_hex: &str, base: usize) -> bool {
    if blake3_hex != bunt_game::KNOWN_BUILDS[0].blake3 {
        tracing::warn!("hook: no finer textures at speed for this build ({SWITCH})");
        return false;
    }
    // SAFETY: the address is for this exact image, whose bytes are compared
    // first; they are whole instructions before and after, and no title code
    // runs yet.
    match unsafe { bunt_loader::patch(base + MAY_RISE, &RULE, &GRANTED) } {
        Ok(()) => {
            tracing::info!("hook: textures may become finer at every speed ({SWITCH})");
            true
        }
        Err(e) => {
            tracing::warn!("hook: textures stay coarse at speed ({SWITCH}): {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
        VirtualFree,
    };

    use super::*;

    /// Whether the player drives, as the rule's first instruction names it.
    const DRIVES: usize = 0x98D_781D;
    const SIZE: usize = 0x98D_8000;
    const KNOWN: &str = bunt_game::KNOWN_BUILDS[0].blake3;

    /// The title's function in a stand-in image, with a rule for small
    /// things behind it: the coarsest while the player drives.
    struct Title(usize);

    impl Title {
        fn new() -> Self {
            // SAFETY: memory of the test's own, and code inside it.
            unsafe {
                let base = VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_NOACCESS);
                assert!(!base.is_null());
                for at in [MAY_RISE, DRIVES] {
                    let page = base.byte_add(at);
                    let page = VirtualAlloc(page, 0x80, MEM_COMMIT, PAGE_EXECUTE_READWRITE);
                    assert!(!page.is_null());
                }
                let title = Self(base as usize);
                title.write(MAY_RISE, &RULE);
                // jne +3; xor eax, eax; ret; mov eax, ecx; ret
                let rule = [0x75, 0x03, 0x31, 0xC0, 0xC3, 0x89, 0xC8, 0xC3];
                title.write(MAY_RISE + RULE.len(), &rule);
                title
            }
        }

        fn write(&self, at: usize, bytes: &[u8]) {
            // SAFETY: committed above; nothing runs or reads it meanwhile.
            unsafe {
                let to = (self.0 + at) as *mut u8;
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            }
        }

        /// What comes of each wish for a level: finer, the same, coarser, as
        /// (wanted, has).
        fn answers(&self, drives: bool) -> [u32; 4] {
            self.write(DRIVES, &[drives as u8]);
            // SAFETY: the function above, with its signature.
            let may_rise: extern "system" fn(u32, u32) -> u32 =
                unsafe { std::mem::transmute(self.0 + MAY_RISE) };
            [(3, 0), (2, 1), (1, 1), (0, 2)].map(|(wanted, has)| may_rise(wanted, has))
        }
    }

    impl Drop for Title {
        fn drop(&mut self) {
            // SAFETY: reserved above; none of its code runs any more.
            unsafe { VirtualFree(self.0 as _, 0, MEM_RELEASE) };
        }
    }

    #[test]
    fn a_fast_driver_gets_the_levels_that_are_wanted() {
        let title = Title::new();
        let wanted = [3, 2, 1, 0];
        assert_eq!(title.answers(false), wanted);
        assert_eq!(title.answers(true), [0, 0, 1, 0], "the title's rule");
        assert!(!grant("another build", title.0));
        assert_eq!(title.answers(true), [0, 0, 1, 0]);
        assert!(grant(KNOWN, title.0));
        assert_eq!(title.answers(true), wanted);
        assert_eq!(title.answers(false), wanted);
    }

    #[test]
    fn other_code_keeps_the_title_s_rule() {
        let title = Title::new();
        for at in 0..RULE.len() {
            title.write(MAY_RISE + at, &[RULE[at] ^ 0x40]);
            assert!(!grant(KNOWN, title.0), "title+{:#x}", MAY_RISE + at);
            title.write(MAY_RISE + at, &[RULE[at]]);
        }
        assert_eq!(title.answers(true), [0, 0, 1, 0]);
    }

    #[test]
    fn it_is_off_unless_asked_for() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("2")] {
            assert!(!asked(off), "{off:?}");
        }
        for on in ["1", " on ", "TRUE", "yes"] {
            assert!(asked(Some(on)), "{on}");
        }
    }
}
