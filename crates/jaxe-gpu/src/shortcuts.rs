//! Where the layer does otherwise than the console because the console's way
//! would have to wait, or has nothing to give yet. Counted since the start, and
//! said in one line beside "dropped work totals" (whose `pending` is the draws
//! left out while their pipeline was made), zeros too: a run whose line stays
//! at 0 needs none of them mended.
//!
//! Each count is one addition on a path a frame seldom takes.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cut {
    /// A draw with a quad sample mask ran without it: its variant was being made.
    QuadWhole,
    /// A dispatch that traces rays was left out: its top level had no build yet.
    RaysUnbuilt,
    /// One got the empty top level for an address that is none of the title's.
    RaysEmpty,
    /// One was recorded ahead of the first build of the top level it traces and runs behind
    /// it on the card, as on the console (`crate::rt::fresh`). No loss.
    RaysAhead,
    /// Of those, one submitted before any build of it was: its rays find an empty top level, as
    /// they would on the console.
    RaysFirst,
    /// A call for ray tracing structures had a count that went on past the memory
    /// its descriptions lie in, or one no call can have: none of that one is built.
    StructuresUnread,
    /// A present found its queue at a wait that was not met (`crate::queue`).
    PresentHeld,
    /// The queue ran past a memory value nothing had stored or was to store.
    ValuePassed,
    /// It ran past a fence nothing had signalled, or with nothing given to the queue
    /// behind the wait yet that could keep the order.
    FencePassed,
    /// It ran past a fence behind the flights its signal is behind.
    FenceOrdered,
    /// Another queue was let past its wait first, as it held what the presenting one
    /// waited for. (The wait is among those passed too.)
    WaitInTheWay,
    /// A queue was let past a wait nothing had met for two presents, or five
    /// seconds with none: a value the layer failed to write.
    WaitGivenUp,
    /// A mesh dispatch with groups in y or z ran those in x alone: a card whose
    /// mesh programs run as compute (`crate::mesh_emu`).
    MeshRows,
    /// A mesh dispatch whose count is in memory could not be run (the log says why once).
    MeshIndirect,
    /// A mesh dispatch past D3D12's limits (65,535 groups in a dimension, 2^22 in
    /// all) was cut to them.
    MeshMost,
}

const N: usize = Cut::MeshMost as usize + 1;
static COUNTS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

pub(crate) fn count(what: Cut) {
    COUNTS[what as usize].fetch_add(1, Relaxed);
}

pub(crate) fn counted(what: Cut) -> u64 {
    COUNTS[what as usize].load(Relaxed)
}

/// Presents that waited for their queue (`JAXE_PRESENT_WAIT_MS`): those whose queue got through its waits
/// in time, those whose queue did not, and the microseconds of both and of the longest.
static WAITED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(crate) fn waited(met: bool, took: std::time::Duration) {
    let us = took.as_micros() as u64;
    WAITED[usize::from(!met)].fetch_add(1, Relaxed);
    WAITED[2].fetch_add(us, Relaxed);
    WAITED[3].fetch_max(us, Relaxed);
}

/// With [`crate::work::report`]'s lines.
pub(crate) fn report() {
    use Cut::*;
    tracing::info!(
        quad_masks_left_out = counted(QuadWhole),
        rays_left_out_before_a_build = counted(RaysUnbuilt),
        rays_given_nothing = counted(RaysEmpty),
        rays_ahead_of_a_build = counted(RaysAhead),
        rays_before_any_build = counted(RaysFirst),
        structures_not_described = counted(StructuresUnread),
        presents_at_a_wait = counted(PresentHeld),
        values_passed = counted(ValuePassed),
        fences_passed = counted(FencePassed),
        fences_kept_in_order = counted(FenceOrdered),
        waits_of_others_passed = counted(WaitInTheWay),
        waits_given_up = counted(WaitGivenUp),
        mesh_rows_left_out = counted(MeshRows),
        mesh_indirect_left_out = counted(MeshIndirect),
        mesh_groups_cut = counted(MeshMost),
        "shortcuts since the start"
    );
    let [met, unmet, us, most] = WAITED.each_ref().map(|n| n.load(Relaxed));
    if met + unmet != 0 {
        tracing::info!(met, unmet, us, most_us = most, "presents that waited for their queue (JAXE_PRESENT_WAIT_MS)");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// What `f` writes to the log on this thread, each line's fields as one text.
    pub(crate) fn said(f: impl FnOnce()) -> Vec<String> {
        let lines = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::with_default(Texts(lines.clone()), f);
        std::mem::take(&mut *lines.lock().unwrap())
    }

    struct Texts(Arc<Mutex<Vec<String>>>);
    struct Text(String);
    impl tracing::field::Visit for Text {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0 += &format!("{field}={value:?} ");
        }
    }
    impl tracing::Subscriber for Texts {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0.lock().unwrap().push(text.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    struct Line(Arc<Mutex<Vec<u64>>>);
    impl tracing::field::Visit for Line {
        fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
        fn record_u64(&mut self, _: &tracing::field::Field, value: u64) {
            self.0.lock().unwrap().push(value);
        }
    }
    impl tracing::Subscriber for Line {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            event.record(&mut Line(self.0.clone()));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[test]
    fn the_line_has_every_count_in_order() {
        if crate::host::test_card::apart() {
            return;
        }
        for (i, count) in COUNTS.iter().enumerate() {
            count.store(10 + i as u64, Relaxed);
        }
        let said = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::with_default(Line(said.clone()), report);
        assert_eq!(*said.lock().unwrap(), (10..10 + N as u64).collect::<Vec<_>>());
    }
}
