//! When a submission does the upkeep that no list of it needs: the sweep that lets go of what
//! nothing names any more ([`super::sweep`]) and the title's freed view slots
//! (`crate::slotfree::send`).
//!
//! The sweep runs where nothing is in the air. While the card is the slower half that is hardly
//! ever so, but when it is, the card has run dry: we are late, and it stands until this very
//! submission's lists are with it. Then, of all times, the submission swept and gave slots back
//! first. In the 14 longest frames of a lap on an RX 9070 XT the sweep took 0.5 to 2 ms, where
//! it takes 0.1 in others, and the stage with the slots 1 to 2.7.
//!
//! `JAXE_SEND_FIRST=1` has such a submission send its lists first and do both behind them, still
//! under the submission lock. Nothing of it needs an empty line:
//! - What the sweep lets go of waits for the submissions running then ([`super::retire`]), staged
//!   views also for every list that may have looked at them (`crate::descriptor::stage`, "The
//!   order of lists"), the pieces of a heap for their buffers. Whether something is held is asked
//!   of its references, and a flight has those of its lists.
//! - A slot goes back when the submissions started at its first look have finished. This one
//!   counts as started by then, so that a look can only say later, never sooner. The next
//!   submission would ask the same question with this one in the air.
//!
//! So the settle that is made for the sweep once a minute where the line never empties
//! ([`super::sweep_settle_ms`]) is not needed either. The views of pools that were replaced are
//! still looked at before, as they are only where nothing runs.
//!
//! Off: it changes the order of work in every such submission and was not seen on a card yet.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// When it is done.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum When {
    /// Before the lists are prepared, as nothing is in the air.
    Before,
    /// Before them, after everything in the air has landed.
    Settled,
    /// Behind them.
    Behind,
    /// Not by this submission. (Freed slots go back before its lists.)
    Not,
}

impl When {
    /// `late`: the submission is sent ahead; `flying`: something is in the air; `due`: the line
    /// has not been empty for long.
    pub(super) fn of(late: bool, flying: bool, due: bool, send_first: bool) -> Self {
        match (late && flying, due) {
            // (One that is waited for has settled the line and leaves nothing in the air.)
            (false, _) if !late || !send_first => When::Before,
            (false, _) => When::Behind,
            (true, true) if send_first => When::Behind,
            (true, true) => When::Settled,
            (true, false) => When::Not,
        }
    }
}

pub(super) fn send_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("JAXE_SEND_FIRST").is_ok_and(|v| asked(&v));
        if on {
            tracing::info!("submissions: one that finds the card without work sends first and sweeps behind (JAXE_SEND_FIRST)");
        }
        on
    })
}

fn asked(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

/// When the sweep last had its turn ([`super::now_ms`]).
static SWEPT: AtomicU64 = AtomicU64::new(0);

pub(super) fn due() -> bool {
    super::now_ms() > SWEPT.load(Relaxed) + super::sweep_settle_ms()
}

pub(super) fn sweep() {
    super::sweep();
    SWEPT.store(super::now_ms(), Relaxed);
}

/// Behind a submission that is in the line, by its thread, with the submission lock held.
pub(super) fn behind() {
    use crate::frame_trace::tail::{What, add, timed};
    // (Its stages end with this, whatever the thread was in.)
    let _zones = crate::submitzones::enter(crate::submitzones::Place::Sweep);
    sweep();
    crate::submitzones::to(crate::submitzones::Place::Begin);
    let _timed = timed(What::ReturnedSlots);
    add(What::Slots, crate::slotfree::send() as u64);
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use crate::queues::GRAPHICS;

    #[test]
    fn only_a_submission_that_finds_an_empty_line_sends_first_and_only_when_asked() {
        // Late, flying, due.
        for (state, usual, first) in [
            ((false, false, false), When::Before, When::Before),
            ((false, false, true), When::Before, When::Before),
            // (The line is settled before one that is waited for asks.)
            ((false, true, true), When::Before, When::Before),
            ((true, false, false), When::Before, When::Behind),
            ((true, false, true), When::Before, When::Behind),
            ((true, true, false), When::Not, When::Not),
            ((true, true, true), When::Settled, When::Behind),
        ] {
            let (late, flying, due) = state;
            assert_eq!(When::of(late, flying, due, false), usual, "{state:?}");
            assert_eq!(When::of(late, flying, due, true), first, "{state:?}");
        }
        assert!(asked(" 1 ") && asked("On") && !asked("0") && !asked("") && !asked("later"));
    }

    /// The calls that the graphics queue had when a slot went back to the pool.
    static PUSHED: Mutex<Vec<(u64, usize)>> = Mutex::new(Vec::new());
    extern "system" fn to_the_pool(slot: u64) -> u64 {
        PUSHED.lock().unwrap().push((slot, stand_in::calls(GRAPHICS).len()));
        0
    }

    /// A slot that the title freed three frames ago: from the next look on it waits for what runs
    /// then, and no longer.
    fn freed_slot() -> u64 {
        let slot = Box::leak(Box::new([0u32; 8])).as_mut_ptr() as u64;
        crate::slotfree::defer(slot);
        crate::frame::pass_for_test(3);
        slot
    }

    /// Submissions on a queue that writes down what it is told: one that finds nothing in the air,
    /// one behind it, and one after both have landed, each with a slot that may go back.
    fn order(send_first: bool) {
        let set = [("JAXE_SEND_FIRST", if send_first { "1" } else { "0" }), ("JAXE_CARD_TIMES", "0")];
        if test_card::apart_with(&set) {
            return;
        }
        let host = stand_in::install();
        crate::slotfree::placed(to_the_pool as *const () as usize);
        let submit = || {
            let list = host.new_list().unwrap();
            list.close();
            host.execute_late(vec![crate::list::Detached::of(list)], vec![0], GRAPHICS, [0; 2]);
        };
        let calls = || stand_in::calls(GRAPHICS).len();
        let back = || std::mem::take(&mut *PUSHED.lock().unwrap());
        let after = |sent: usize| if send_first { sent + 1 } else { sent };

        // One in the air, and a second one that sees the slot: it waits for the first.
        submit();
        let slot = freed_slot();
        submit();
        assert_eq!((back(), flying()), (vec![], true));
        // Both have landed. The next one finds the slot ready and the card without work.
        stand_in::land();
        test_finished(started());
        let sent = calls();
        assert!(!flying());
        submit();
        assert_eq!((back(), calls()), (vec![(slot, after(sent))], sent + 1));

        // The same with something in the air still: no hurry, and it goes back before the lists.
        let slot = freed_slot();
        submit();
        assert_eq!(back(), []);
        test_finished(started());
        let sent = calls();
        assert!(flying());
        submit();
        assert_eq!((back(), calls()), (vec![(slot, sent)], sent + 1));
    }

    #[test]
    fn upkeep_goes_ahead_of_the_lists_as_it_did() {
        order(false);
    }

    #[test]
    fn a_card_without_work_gets_its_lists_before_the_upkeep() {
        order(true);
    }
}
