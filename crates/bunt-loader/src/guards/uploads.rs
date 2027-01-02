//! An upload job works through a local list of up to 64 queues. The usual
//! loop test consults a shared count. When another thread adds work just as
//! the last local queue is removed, going round again can remove it twice
//! and move an underflowed length of data on the stack.
//!
//! The location and original instruction sequence come from TrustNo1/Darner
//! 7e3f2378, native/crates/darner-pc/src/engine/uploads.rs (GPL-3.0-or-later).
//! Keep the title's decrement, store and branch displacement. The store
//! preserves the zero flag, so only the branch condition needs to change.
//! Off by default until the loop exit has been confirmed in play.

use super::Image;
use iced_x86::FlowControl;

pub(super) const SWITCH: &str = "BUNT_UPLOAD_LIST_GUARD";

const AGAIN: usize = 0x53F_EB34;
const REMOVE: usize = 0x53F_EB7B;
/// mov eax, [rsi+4] / dec eax / mov [rsi+4], eax / jmp AGAIN
const CODE: [u8; 10] = [0x8B, 0x46, 4, 0xFF, 0xC8, 0x89, 0x46, 4, 0xEB, 0xAF];
const END: usize = REMOVE + CODE.len();

/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&[(REMOVE, &CODE)])?;
    // Only fall through to an existing exit from this loop. In particular,
    // a jump straight to the store or branch could supply unrelated flags.
    image.reads_on(AGAIN, REMOVE)?;
    image.no_jump_into(REMOVE..END, AGAIN..END)?;
    if image.at(END, 1).is_none()
        || !image.instructions(AGAIN..REMOVE)?.any(|i| {
            i.flow_control() == FlowControl::ConditionalBranch
                && i.near_branch_target() == END as u64
        })
    {
        return Err("the upload loop has no matching exit".into());
    }
    // SAFETY: the two-byte jump was compared above, before any thread
    // executes it. Both destinations are already used by the title.
    unsafe { crate::patch(image.base + END - 2, &CODE[8..], &[0x75, CODE[9]]) }
        .map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::selected;
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use iced_x86::Mnemonic;

    fn stand_in() -> Title {
        let title = Title::new(END + 1, &[(AGAIN, END + 1 - AGAIN)]);
        title.write(AGAIN, &[0x90; REMOVE - AGAIN]);
        // A shared count of zero already ends this job.
        title.write(AGAIN, &[0x85, 0xC9, 0x74, (END - AGAIN - 4) as u8]);
        title.write(REMOVE, &CODE);
        title.write(END, &[0xC3]);
        title
    }

    /// Trace the installed branch without executing any external code.
    /// The unchanged decrement sets ZF iff the list just emptied.
    fn next(title: Title, count: u32) -> usize {
        assert_eq!(title.read::<8>(REMOVE), CODE[..8]);
        let jump = title
            .image()
            .instructions(END - 2..END)
            .unwrap()
            .next()
            .unwrap();
        assert_eq!(jump.near_branch_target(), AGAIN as u64);
        match jump.mnemonic() {
            Mnemonic::Jne if count == 1 => jump.next_ip() as usize,
            Mnemonic::Jmp | Mnemonic::Jne => jump.near_branch_target() as usize,
            _ => panic!("unexpected upload loop branch"),
        }
    }

    #[test]
    fn only_the_last_removal_leaves_the_upload_loop() {
        let title = stand_in();
        assert_eq!(next(title, 1), AGAIN, "the title retries an empty list");
        let guard = selected(|name| (name == SWITCH).then(|| "1".into()))
            .find(|g| g.switch == SWITCH)
            .unwrap();
        // SAFETY: the test image, which no thread runs.
        unsafe { (guard.install)(title.image()) }.unwrap();
        for count in 2..=64 {
            assert_eq!(next(title, count), AGAIN);
        }
        assert_eq!(next(title, 1), END);
    }

    #[test]
    fn changed_code_or_a_different_loop_exit_is_left_alone() {
        let title = stand_in();
        refuses_every_changed_byte(title, &[(REMOVE, &CODE)], install);
        for to in [END - 1, REMOVE + 8, REMOVE] {
            title.write(AGAIN + 3, &[(to - AGAIN - 4) as u8]);
            // SAFETY: the test image, which no thread runs.
            assert!(unsafe { install(title.image()) }.is_err());
            assert_eq!(title.read::<10>(REMOVE), CODE);
        }
    }

    #[test]
    fn the_upload_guard_requires_an_explicit_request() {
        let enabled = |word: Option<&str>| {
            selected(|name| {
                if name == SWITCH {
                    word.map(str::to_owned)
                } else {
                    None
                }
            })
            .any(|g| g.switch == SWITCH)
        };
        for word in [None, Some(""), Some("0"), Some("false"), Some("typo")] {
            assert!(!enabled(word));
        }
        for word in ["1", " ON ", "yes", "True"] {
            assert!(enabled(Some(word)));
        }
    }
}
