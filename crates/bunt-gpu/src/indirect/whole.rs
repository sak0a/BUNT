//! `BUNT_SPLIT_WHOLE=1`: no dispatch is taken in parts on a driver that runs all its groups in one.
//!
//! Direct3D 12 ran at most [`PART`] groups in a dimension, and a few programs of the title ask for
//! more. Theirs are a clamp of ours, a barrier and [`SPLIT`] executions each, also where the record
//! asks for less. Since the Agility SDK 1.619 a driver says how many groups in x it takes with one
//! in y and z (`Max1DDispatchSize`; Microsoft, `D3D12IncreasedDispatchDimension.md`), for a record
//! of an indirect dispatch as well, and then has to run them right. An RX 9070 XT's answers
//! 4,294,967,295, and none of 228 programs asked for more than 38,528 at 2560x1440. Pegasus goes
//! by the answer (GPL-3.0). Mandy has the card run a long dispatch first and sees what it did.
//!
//! What goes with the parts is the clamp's look at the record: one of over 2^20 groups ran empty
//! there. The other programs' records, over 200 of them, are run as they are already.

use std::sync::OnceLock;

use super::{PART, SPLIT};

/// Off by default: what it gives is not measured.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = asked(std::env::var("BUNT_SPLIT_WHOLE").ok().as_deref());
        if on {
            // The device was asked before anything is recorded (`crate::cardcaps::ask`).
            let most = crate::cardcaps::most_groups();
            tracing::info!(
                most,
                whole = takes_all(most),
                "indirect: dispatches run whole if the driver takes all their groups (BUNT_SPLIT_WHOLE)"
            );
        }
        on
    })
}

fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Whether a driver that takes `most` groups in x runs in one dispatch what the parts hold.
pub(super) fn takes_all(most: u32) -> bool {
    most >= SPLIT * PART
}

/// Whether every dispatch runs as the title made it.
pub(super) fn runs() -> bool {
    #[cfg(test)]
    if let Some((on, most)) = tests::STAND_IN.get() {
        return on && takes_all(most);
    }
    on() && takes_all(crate::cardcaps::most_groups())
}

#[cfg(test)]
mod tests {
    use super::super::{BINNED_RAYS, BOUNDED, Bound, OVER, PART, REFLECTION_FILTERS, SPLIT, bounded};

    thread_local! {
        /// The switch and the driver's answer, for this thread.
        pub(super) static STAND_IN: std::cell::Cell<Option<(bool, u32)>> = const { std::cell::Cell::new(None) };
    }

    fn with<T>(on: bool, most: u32, f: impl FnOnce() -> T) -> T {
        STAND_IN.set(Some((on, most)));
        let out = f();
        STAND_IN.set(None);
        out
    }

    #[test]
    fn what_ran_in_parts_runs_as_made_where_the_driver_takes_all_of_it() {
        for most in [SPLIT * PART, 16_777_215, u32::MAX] {
            with(true, most, || {
                for hash in OVER.iter().chain(REFLECTION_FILTERS).chain(BINNED_RAYS) {
                    assert_eq!(bounded(hash), Some(Bound::Whole), "{hash} with {most} groups");
                }
                for (hash, _) in BOUNDED {
                    assert!(bounded(hash).is_some(), "{hash}");
                }
                // The fog's own two on a large grid, and one that nothing bounds.
                for hash in [crate::fog::FULL, crate::fog::LAST, "39f0e9aeb156a61c"] {
                    assert!(bounded(hash).is_some(), "{hash}");
                }
            });
        }
    }

    #[test]
    fn parts_stay_unless_asked_for_and_where_the_driver_takes_less_than_they_hold() {
        for (on, most) in [(false, u32::MAX), (true, PART), (true, SPLIT * PART - 1)] {
            with(on, most, || {
                for hash in OVER {
                    assert_eq!(bounded(hash), None, "{hash}, on {on}, {most} groups");
                }
                for (hash, bound) in BOUNDED {
                    assert_eq!(bounded(hash), Some(*bound), "{hash}");
                }
            });
        }
    }

    /// An output of 3840x2160, whatever is drawn of it: in parts only where the driver may need them.
    #[test]
    fn a_large_output_is_split_only_where_the_driver_takes_less() {
        const FULL: u64 = 3840 * 2160;
        const DRAWN: u64 = 2560 * 1440;
        for most in [SPLIT * PART, u32::MAX] {
            assert!(!super::super::splits_unread(None, FULL, most), "{most}");
        }
        for most in [PART, SPLIT * PART - 1] {
            assert!(super::super::splits_unread(None, FULL, most), "{most}");
            assert!(!super::super::splits_unread(None, DRAWN, most), "{most}");
        }
        // What is asked for goes ahead of both.
        for most in [PART, u32::MAX] {
            assert!(super::super::splits_unread(Some(true), DRAWN, most));
            assert!(!super::super::splits_unread(Some(false), FULL, most));
        }
    }

    #[test]
    fn it_is_off_unless_the_switch_says_1() {
        assert!(super::asked(Some("1")) && super::asked(Some(" 1 ")));
        for value in [None, Some(""), Some("0"), Some("on"), Some("11")] {
            assert!(!super::asked(value), "{value:?}");
        }
    }
}
