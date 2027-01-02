//! `BUNT_JOIN_PARTS=1`: what a queue holds goes to the card in fewer submissions.
//!
//! The title's lists wait for values in memory in the middle of what they record. D3D12 has no such wait, so a list is
//! cut there and each part becomes a submission of its own ([`super::submit_cut`]), and a call's first lists go in up
//! to three groups, each once it is prepared (`crate::host::sendprep`). On an RX 9070 XT the card stood 1.5 ms of a
//! 15.4 ms frame between submissions it had been given 9 ms before and which nothing held back, 34 of them, 44 us each
//! (cardzones, 30 Dec 2026). Between two lists of one submission it is 5 us.
//!
//! Most of those waits are met by the time their part is sent: by what the same queue ran before. Then the part goes
//! with the one ahead of it, a wait for all work between the two in place of the end of the submission. What must hold
//! for that is `crate::host::joins`'. A signal of the title's, a fence it waits for and a wait that is not met yet stay
//! where they are: nothing goes past them. The groups of one call go as the one call they are, with nothing between.
//!
//! Only while the card has other work of this queue: a card that waits is given each part as soon as there is one.
//! Not on the compute queue, whose submissions stand at their waits for graphics, nor with the legacy barriers, which
//! let a buffer's state decay at the end of a submission.
//!
//! By turns (`BUNT_TURNS=join-parts`): read as a submission begins and as each part is sent. A part is joined and sent
//! at once or not at all, so nothing is left over from one state to the next.

use std::sync::OnceLock;

use super::Held;
use crate::host::joins::{self, Part};
use crate::host::{Host, tally};
use crate::list::{Detached, ValueWait};
use crate::queues::GRAPHICS;
use crate::turns::Feature;

/// The most parts of one submission. What waits for a flight waits for all of it.
const MOST_PARTS: usize = 4;

fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("BUNT_JOIN_PARTS")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"));
        if on {
            tracing::info!("queues: parts of the title's submissions whose waits are met go together (BUNT_JOIN_PARTS)");
        }
        on
    })
}

/// Whether parts are joined now.
pub(crate) fn on() -> bool {
    crate::turns::on(Feature::JoinParts, wanted())
}

/// [`on`] for what is counted by state.
pub(crate) fn state() -> bool {
    crate::turns::state(Feature::JoinParts, wanted())
}

/// Whether they are at any time of this run, for the log.
pub(crate) fn asked() -> bool {
    wanted() || crate::turns::named(Feature::JoinParts)
}

/// Whether they are for host queue `queue`.
pub(super) fn on_queue(queue: usize) -> bool {
    queue == GRAPHICS && on() && !crate::barriers::legacy::enabled()
}

/// Host lists taken from the title's, and the order they run in.
pub(super) type Lists = (Vec<Detached>, Vec<usize>);

fn runs((lists, order): &Lists) -> Vec<&crate::host::HostList> {
    order.iter().map(|&i| lists[i].host()).collect()
}

fn append(to: &mut Lists, (lists, order): Lists) {
    let base = to.0.len();
    to.0.extend(lists);
    to.1.extend(order.into_iter().map(|i| i + base));
}

/// `first`, a part about to be sent behind the fence values `after`, takes the parts behind it off `held` that may go
/// with it, their waits with them, in their order.
pub(super) fn parts(host: &Host, queue: usize, held: &mut Vec<Held>, first: &mut Lists, after: &mut [u64; 2]) {
    if !on_queue(queue) || first.1.is_empty() {
        return;
    }
    let mut known = joins::Ahead::default();
    for _ in 1..MOST_PARTS {
        // Up to the next submission there may be waits for values and nothing else.
        let waits: Vec<ValueWait> = held
            .iter()
            .map_while(|h| match h {
                Held::Value(wait, _) => Some(*wait),
                _ => None,
            })
            .collect();
        let Some(Held::Run(lists, order, behind)) = held.get(waits.len()) else {
            return;
        };
        let Some(&last) = first.1.last() else { return };
        if order.is_empty() {
            return;
        }
        let later = Part {
            runs: order.iter().map(|&i| lists[i].host()).collect(),
            after: *behind,
        };
        let ahead = Part {
            runs: runs(first),
            after: *after,
        };
        let joined = joins::may_join(host, &mut known, &ahead, &waits, &later);
        tally::looked(joined.map(|_| ()));
        let Ok(behind) = joined else { return };
        let Some(Held::Run(lists, order, _)) = held.drain(..=waits.len()).next_back() else {
            return;
        };
        first.0[last].host().wait_behind();
        append(first, (lists, order));
        *after = behind;
        crate::turns::acted("join-parts");
    }
}

/// The groups `heads` of one call's lists, each with the one ahead of it if parts might go so ([`joins::may_join`]).
pub(super) fn groups(host: &Host, queue: usize, heads: Vec<Lists>) -> Vec<Lists> {
    if heads.len() < 2 || !on_queue(queue) {
        return heads;
    }
    let mut out: Vec<Lists> = Vec::with_capacity(heads.len());
    let mut known = joins::Ahead::default();
    for group in heads {
        let joined = out.last().map(|ahead| {
            let part = |lists| Part { runs: runs(lists), after: [0; 2] };
            joins::may_join(host, &mut known, &part(ahead), &[], &part(&group)).map(|_| ())
        });
        if let Some(joined) = joined {
            tally::looked(joined);
        }
        match (joined, out.last_mut()) {
            (Some(Ok(())), Some(ahead)) => {
                if let Some(&last) = ahead.1.last() {
                    ahead.0[last].host().join_behind();
                }
                append(ahead, group);
                crate::turns::acted("join-parts");
            }
            _ => {
                out.push(group);
                known = joins::Ahead::default();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
