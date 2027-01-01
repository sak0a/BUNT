//! As the title makes its renderer's resources again, one of the 48 steps
//! makes the states of a pass again, from the format of the pass's render
//! target and from its effect. It reads through both without a look. Where
//! one is not there at that moment, the title ends at +0x577D480 (the effect)
//! or +0x577D579 (the target). Players met it as they changed the upscaler or
//! its mode, and once half a minute into a start.
//!
//! The step is passed over then. The pass keeps the states it has, which go by
//! the target's format and not by its size, and the next reset makes them
//! again. The pass's own start calls the same function once it has the effect.
//!
//! The places are from Clancy (`hooks.rs`, `ResetWatch`) and LarpCity b8022984
//! (`framereset.rs`), and the start's own call is described in EngineHook
//! dfd0ad8 (`title_fixes/reset_pass.rs`), after Shiraz. All are
//! GPL-3.0-or-later. Written anew.

use super::Image;
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) const SWITCH: &str = "JAXE_RESET_PASS_GUARD";

/// The step: nothing goes in, and nobody uses what comes out.
const STEP: usize = 0x577_D3C0;
/// push r14 / push rsi / push rdi / push rbp
const STEP_CODE: [u8; 5] = [0x41, 0x56, 0x56, 0x57, 0x55];

/// The pointers to the pass's effect and to its render target, and where the
/// step loads each: mov rsi, [EFFECT] and, in a function it calls,
/// mov rax, [TARGET]
const EFFECT: usize = 0x861_5FE8;
const EFFECT_READ: usize = 0x577_D44D;
const EFFECT_CODE: [u8; 7] = [0x48, 0x8B, 0x35, 0x94, 0x8B, 0xE9, 0x02];
const TARGET: usize = 0x7B9_7610;
const TARGET_READ: usize = 0x577_D590;
const TARGET_CODE: [u8; 7] = [0x48, 0x8B, 0x05, 0x79, 0xA0, 0x41, 0x02];

const SITES: [(usize, &[u8]); 3] = [
    (STEP, &STEP_CODE),
    (EFFECT_READ, &EFFECT_CODE),
    (TARGET_READ, &TARGET_CODE),
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static AS_WAS: AtomicUsize = AtomicUsize::new(0);

extern "system" fn step() {
    let base = BASE.load(Ordering::Relaxed);
    let missing = [(EFFECT, "effect"), (TARGET, "render target")]
        .into_iter()
        // SAFETY: two pointers of the title's image ([`install`]), which stays
        // mapped. Its threads write them, so each is read once.
        .find(|(at, _)| unsafe { ((base + at) as *const usize).read_volatile() } == 0);
    if let Some((_, what)) = missing {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "frame reset: a pass has no {what} yet and is not made again ({SWITCH}, said once)"
            );
        });
        return;
    }
    // SAFETY: the function as it was, set before the first call can come here.
    let as_was: extern "system" fn() =
        unsafe { std::mem::transmute(AS_WAS.load(Ordering::Acquire)) };
    as_was();
}

/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    for at in [EFFECT, TARGET] {
        image
            .at(at, size_of::<usize>())
            .ok_or("a pointer of the pass is outside the image")?;
    }
    BASE.store(image.base, Ordering::Relaxed);
    let hook = step as *const () as usize;
    // SAFETY: the function's first instructions, compared above, whole and
    // with no address in them; the hook takes and gives what the function
    // does; no thread runs the title yet.
    unsafe { crate::detour(image.base + STEP, &STEP_CODE, &[], hook, &AS_WAS) }
        .map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::selected;
    use super::super::testing::{Title, refuses_every_changed_byte, stops};
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;

    /// A count of the stand-in's own, next to the target's pointer.
    const MADE: usize = TARGET + 8;
    /// In the step: where it goes through the target, where through the
    /// effect, and its last instructions.
    const BY_TARGET: usize = STEP + 14;
    const BY_EFFECT: usize = EFFECT_READ + 7;
    const LEAVES: usize = BY_EFFECT + 12;

    /// The step, with what it does between left out.
    fn stand_in() -> Title {
        let title = Title::new(EFFECT + 8, &[(STEP, 0x200), (TARGET, 16), (EFFECT, 8)]);
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        title.write(TARGET_READ + 7, &[0xC3]);
        // sub rsp, 28h / call TARGET_READ
        title.write(STEP + 5, &[0x48, 0x83, 0xEC, 0x28, 0xE8]);
        title.write(STEP + 10, &((TARGET_READ - BY_TARGET) as i32).to_le_bytes());
        // movzx eax, byte [rax+13h] / jmp EFFECT_READ
        title.write(BY_TARGET, &[0x0F, 0xB6, 0x40, 0x13, 0xE9]);
        title.write(
            BY_TARGET + 5,
            &((EFFECT_READ - BY_TARGET - 9) as i32).to_le_bytes(),
        );
        // mov ecx, [rsi+0C68h] / inc dword [MADE]
        let mut code = vec![0x8B, 0x8E, 0x68, 0x0C, 0, 0, 0xFF, 0x05];
        code.extend(((MADE - LEAVES) as i32).to_le_bytes());
        title.write(BY_EFFECT, &code);
        // add rsp, 28h / pop rbp / pop rdi / pop rsi / pop r14 / ret
        title.write(
            LEAVES,
            &[0x48, 0x83, 0xC4, 0x28, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0xC3],
        );
        title
    }

    #[test]
    fn a_reset_passes_over_a_pass_that_is_not_there_yet() {
        let title = stand_in();
        let object = vec![0u8; 0x1000];
        let there = object.as_ptr() as u64;
        // How often the title was ended by a reset with these two pointers,
        // and how often the pass was made again.
        let reset = |effect: u64, target: u64| {
            title.long(EFFECT).store(effect, Relaxed);
            title.long(TARGET).store(target, Relaxed);
            title.word(MADE).store(0, Relaxed);
            let exits = [(BY_TARGET, LEAVES), (BY_EFFECT, LEAVES)];
            let run = || {
                // SAFETY: the stand-in's step, a function of nothing.
                let step: extern "system" fn() = unsafe { std::mem::transmute(title.base + STEP) };
                step();
            };
            (stops(title, &exits, run).1, title.word(MADE).load(Relaxed))
        };
        assert_eq!(reset(there, there), (0, 1));
        assert_eq!(reset(0, there), (1, 0), "the title's own fault");
        assert_eq!(reset(there, 0), (1, 0), "the title's own fault");

        let guard = selected(|_| None).find(|g| g.switch == SWITCH).unwrap();
        // SAFETY: the stand-in, which no thread runs.
        unsafe { (guard.install)(title.image()) }.unwrap();
        for (effect, target) in [(0, there), (there, 0), (0, 0)] {
            assert_eq!(reset(effect, target), (0, 0));
        }
        assert_eq!(
            reset(there, there),
            (0, 1),
            "with both it is made as before"
        );
    }

    #[test]
    fn the_step_loads_the_two_pointers_that_are_looked_at() {
        let names = |at: usize, code: [u8; 7]| {
            let to = i32::from_le_bytes(code[3..].try_into().unwrap());
            (at + 7).wrapping_add_signed(to as isize)
        };
        assert_eq!(names(EFFECT_READ, EFFECT_CODE), EFFECT);
        assert_eq!(names(TARGET_READ, TARGET_CODE), TARGET);
    }

    #[test]
    fn other_code_keeps_its_step() {
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
