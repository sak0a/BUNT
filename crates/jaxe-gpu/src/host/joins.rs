//! Whether a part of the title's that a queue holds may go to the card in one submission with the part ahead of it
//! (`JAXE_JOIN_PARTS`, `crate::queue`'s `join`): what the flights, the fences and the lists' own steps say.
//!
//! On its own each part is a flight: an `ExecuteCommandLists` call and a signal, prepared once the one before it is
//! sent. As one flight both are prepared, then sent. That is right only where nothing told the two apart:
//! - what the second waits for is met now, by what runs ahead of the first, or by a write of the first's: a wait
//!   that only a later submission meets would stand ahead of the first too;
//! - no queue goes on from inside the first ([`HostList::ends_at_write`]): it would wait for the second as well;
//! - nothing of the first's is copied back behind it (`crate::copyback`): a submission makes those copies once, behind
//!   the last of its lists that wrote any of it, and the title's shaders in the second may read them by address;
//! - preparing the second neither reads what the first writes, nor writes what it reads, nor refreshes a copy where
//!   the first's shaders write it ([`sendprep::closed`]).
//!
//! The end of a call has the card finish and flush, so a wait for all work stands there in its place
//! ([`HostList::wait_behind`]).
//!
//! Four more keep it from costing what it is to give: the card has work of this queue to go on with while the second
//! is prepared ([`busy`]), the second asks for no wait for the other queue that the first does without ([`alone`]),
//! preparing the two waits for no flight to land ([`waits_for_flights`]): the first would not be on the card meanwhile,
//! and the compute queue is not likely to wait for the first alone ([`wanted`]).
//!
//! The groups a call's first lists are cut into ([`sendprep`]) are asked the same as parts are, for they are flights of
//! their own too. Only the wait for all work between them is left out, as the call has none.

use super::*;
use crate::queues::{COMPUTE, GRAPHICS};

/// Why a part stays a submission of its own. The first reason found, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Apart {
    /// The flight has as many parts or lists as one may.
    Full,
    /// The other queue may go on from a write that ends a list ahead of it.
    Marked,
    /// Its lists hold a wait for all earlier work of both queues.
    Setup,
    /// What the part ahead writes is copied to where the title's shaders read it by address.
    Backs,
    /// The card is near the end of what this queue has.
    Idle,
    /// Its wait is not met by what is known now.
    Unmet,
    /// Its wait is met by the other queue, which the part ahead does not wait for.
    Other,
    /// Its preparation needs the part ahead of it sent, or changes what that reads.
    Steps,
    /// It refreshes bytes the shaders of the part ahead may write.
    Refresh,
    /// It touches what flights of the other queue touch.
    Shared,
    /// Its preparation waits until a flight in the air has landed.
    Flights,
    /// The compute queue waits for what the part ahead touches, and would for both.
    Wanted,
}

/// The names of [`Apart`]'s reasons, for the log.
pub(crate) const REASONS: [&str; 12] = [
    "enough in one already",
    "a write the other queue may wait for",
    "a wait for all earlier work",
    "copies back behind the part ahead",
    "the card nearly done",
    "a wait not met yet",
    "a wait for the other queue",
    "steps that need the part ahead sent",
    "a refresh of what the part ahead writes",
    "shared with the other queue",
    "steps that wait for a flight to land",
    "work compute waits for in the part ahead",
];

/// The most host lists of one joined flight. A flight lands whole, and its lists hold their slots until then
/// ([`LATE_MOST`] in the air at most).
const MOST_LISTS: usize = 48;

/// Whether the card has more of the graphics queue's work than it is at: the frame shown last, or a submission behind
/// the one it runs.
pub(crate) fn busy(host: &Host) -> bool {
    // SAFETY: a plain query.
    let done = unsafe { host.fences[GRAPHICS].GetCompletedValue() };
    card_behind() || host.signalled[GRAPHICS].load(Ordering::Acquire) >= done.saturating_add(2)
}

/// A part of the graphics queue's: its lists in the order they run, and the fence values it goes behind.
pub(crate) struct Part<'a> {
    pub(crate) runs: Vec<&'a HostList>,
    pub(crate) after: [u64; 2],
}

/// What is known of a flight that grows, so that a part is asked against those ahead without going over them again.
/// For one flight, from its first part on.
#[derive(Default)]
pub(crate) struct Ahead {
    /// The first so many lists were asked for marked writes and copies back.
    asked: usize,
    /// And the steps and `wants` of so many are taken in.
    known: usize,
    steps: sendprep::Ahead,
    /// What the compute queue is likely to wait for in them ([`WANTED`]).
    wants: Vec<usize>,
}

/// Whether `later`, which stands at `waits`, may be sent in one flight with `first`, the part ahead of it: the fence
/// values the flight goes behind. `ahead` is of the lists of `first`, and of both once they are joined, which the
/// caller then does.
pub(crate) fn may_join(
    host: &Host,
    ahead: &mut Ahead,
    first: &Part,
    waits: &[crate::list::ValueWait],
    later: &Part,
) -> Result<[u64; 2], Apart> {
    if first.runs.len() + later.runs.len() > MOST_LISTS {
        return Err(Apart::Full);
    }
    let unasked = &first.runs[ahead.asked..];
    if unasked.iter().any(|l| l.ends_at_write()) {
        return Err(Apart::Marked);
    }
    if later.runs.iter().any(|l| l.repeat().syncs) {
        return Err(Apart::Setup);
    }
    if crate::copyback::any_behind(unasked) {
        return Err(Apart::Backs);
    }
    ahead.asked = first.runs.len();
    if !busy(host) {
        return Err(Apart::Idle);
    }
    let mut after = later.after;
    for wait in waits {
        let met = met_behind(&first.runs, wait).ok_or(Apart::Unmet)?;
        for (a, m) in after.iter_mut().zip(met) {
            *a = (*a).max(m);
        }
    }
    if after[COMPUTE] > first.after[COMPUTE] && !passed(host, after[COMPUTE]) {
        return Err(Apart::Other);
    }
    for (a, f) in after.iter_mut().zip(first.after) {
        *a = (*a).max(f);
    }
    let places: Vec<(usize, usize)> = waits
        .iter()
        .map(|w| {
            let (at, bytes) = w.place();
            (at, at + bytes)
        })
        .collect();
    let touch = |runs: &[&HostList]| Touch::of(runs, None, &PreludeNotes::default(), 0);
    let new = &first.runs[ahead.known..];
    if !new.is_empty() {
        ahead.steps.take(&sendprep::steps(new));
        if any_wanted() {
            ahead.wants.extend(wanted(&touch(new)));
        }
        ahead.known = first.runs.len();
    }
    let steps = sendprep::steps(&later.runs);
    ahead.steps.closed(&steps, &places).map_err(|open| match open {
        sendprep::Open::Steps => Apart::Steps,
        sendprep::Open::Refresh => Apart::Refresh,
    })?;
    let theirs = touch(&later.runs);
    if !alone(host, &theirs, after[COMPUTE]) {
        return Err(Apart::Shared);
    }
    // For what the later part has as well the compute queue would wait for that one in any case.
    let wants = wanted(&theirs);
    if ahead.wants.iter().any(|key| !wants.contains(key)) {
        return Err(Apart::Wanted);
    }
    if waits_for_flights(&first.runs, &later.runs) {
        return Err(Apart::Flights);
    }
    ahead.steps.take(&steps);
    ahead.wants.extend(wants);
    ahead.known += later.runs.len();
    Ok(after)
}

/// Whether preparing the two as one would wait for `later` until flights in the air have landed, asked as the
/// submission asks it: with what the card can do in their order left out. Of both together, for what the card can do
/// for each may meet.
///
/// Most parts touch nothing that a flight writes. Those are told by their own steps, and only another has the plan made
/// for the whole flight. (If the first waits by itself, `later` came behind that wait before, too.)
fn waits_for_flights(first: &[&HostList], later: &[&HostList]) -> bool {
    if line().written.is_empty() {
        return false;
    }
    // (The plan is the last submission's, whose steps may be gone.)
    PLANNED.with(|p| p.borrow_mut().clear());
    if late_blocked_by(later, false).is_none() {
        return false;
    }
    let both = [first, later].concat();
    plan_card_order(&both, None, false);
    late_blocked_by(&both, false).is_some()
}

/// Whether `wait` is met behind `first`, lists about to be sent on its own queue: per host queue the fence values it is
/// met behind. `None` too where only a wait for the card could tell.
fn met_behind(first: &[&HostList], wait: &crate::list::ValueWait) -> Option<[u64; 2]> {
    let (address, bytes) = wait.place();
    // The last write of theirs into the place is what a wait behind them finds.
    let last = first
        .iter()
        .flat_map(|l| l.deferred().writes.clone())
        .filter(|&(at, _, n)| at < address + bytes && address < at + n)
        .last();
    let met = match last {
        Some(write) => return writes_meet(&[write], wait).then_some([0; 2]),
        None if wait.met() => Some([0; 2]),
        None => match in_the_air(&line(), wait) {
            InTheAir::Met(after, _) => Some(after),
            InTheAir::Unsure | InTheAir::No => None,
        },
    };
    if met.is_some() {
        crate::queue::closed::passed(GRAPHICS, wait);
    }
    met
}

/// Whether the graphics queue is behind `value` of the compute queue's fence, or needs no wait for it.
fn passed(host: &Host, value: u64) -> bool {
    value <= host.waited.lock().unwrap_or_else(|e| e.into_inner())[GRAPHICS]
        // SAFETY: a plain query.
        || unsafe { host.fences[COMPUTE].GetCompletedValue() } >= value
}

/// Whether what lists touch, `touch`, shares nothing with a compute flight in the air above `behind`, the value the title's waits
/// put them behind. (The submission asks again, with all it does by then: this only saves the first part a wait.)
fn alone(host: &Host, touch: &Touch, behind: u64) -> bool {
    if crate::queues::one() {
        return true;
    }
    let floor = host.ordered[GRAPHICS].load(Ordering::Acquire).max(behind);
    host.flights(COMPUTE, floor, |flights, waited| {
        flights
            .iter()
            .filter(|(fence, _)| *fence > waited)
            .all(|(_, other)| other.is_some_and(|o| !meet(touch, o).order && bracketed(touch, o, floor) == 0))
    })
    .unwrap_or(true)
}

/// A texture, or ranges of a host copy, that a compute flight and a graphics flight both touched so that the compute
/// queue had to wait for the other.
struct Wait {
    /// None for a texture.
    ranges: Vec<(usize, usize)>,
    /// The compute flight writes it: it waits for reads as well.
    written: bool,
    /// The frame it did so last.
    frame: u64,
}

/// What [`Wait`]s there were, by texture or host copy. The title's frames are made alike, so what the compute queue
/// waited for in the last ones it is taken to wait for in this one. A wrong guess costs a cut or a longer wait, never
/// an order.
static WANTED: Mutex<Option<FastMap<usize, Wait>>> = Mutex::new(None);

/// Frames a [`Wait`] is remembered for.
const REMEMBERED: u64 = 3;

/// A compute submission that touches `c` goes behind the graphics flight whose fence is at `behind` for what both touch
/// ([`meet`]; 0: for none of `flights`): keeps what that is.
pub(super) fn waited_for(c: &Touch, flights: &[(u64, Option<&Touch>)], behind: u64) {
    if behind == 0 || !crate::queue::join::asked() {
        return;
    }
    let Some(&(_, Some(g))) = flights.iter().find(|f| f.0 == behind) else {
        return;
    };
    let frame = crate::frame::current();
    let mut kept = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(Default::default);
    kept.retain(|_, w| w.frame + REMEMBERED > frame);
    for (&key, u) in &c.textures {
        if g.textures.get(&key).is_some_and(|v| u.write || v.write) {
            kept.insert(key, Wait { ranges: Vec::new(), written: u.write, frame });
        }
    }
    for (uses, written) in [(&c.writes, true), (&c.reads, false), (&c.steps, false)] {
        for (&key, ranges) in uses {
            let met = [Some(&g.writes), written.then_some(&g.reads), written.then_some(&g.steps)]
                .into_iter()
                .flatten()
                .any(|of| of.get(&key).is_some_and(|r| ranges_meet(r, ranges)));
            if met && !kept.get(&key).is_some_and(|w| w.frame == frame && w.written) {
                kept.insert(key, Wait { ranges: ranges.clone(), written, frame });
            }
        }
    }
}

impl Wait {
    /// Whether work that touches `t` has something this waits for, at `key`.
    fn is_for(&self, key: usize, t: &Touch) -> bool {
        if self.ranges.is_empty() {
            return t.textures.get(&key).is_some_and(|u| u.write || self.written);
        }
        let uses = [Some(&t.writes), self.written.then_some(&t.reads), self.written.then_some(&t.steps)];
        uses.into_iter().flatten().any(|of| of.get(&key).is_some_and(|r| ranges_meet(r, &self.ranges)))
    }
}

/// Whether the compute queue waited for anything lately.
fn any_wanted() -> bool {
    WANTED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|k| !k.is_empty())
}

/// Of what the compute queue is likely to wait for, that which `t` has. Joined with a part that has not all of it, the
/// compute queue would wait for that part too.
fn wanted(t: &Touch) -> Vec<usize> {
    let kept = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    let frame = crate::frame::current();
    let of = kept.iter().flatten().filter(|(key, w)| w.frame + REMEMBERED > frame && w.is_for(**key, t));
    of.map(|(&key, _)| key).collect()
}

/// Whether the flight of the graphics queue that signals `value`, or a mark of it, is a joined one.
pub(super) fn in_joined(line: &Line, value: u64) -> bool {
    let flights = line.line.iter().filter_map(|item| match item {
        Late::Run(f) if f.queue == GRAPHICS && f.fence >= value => f.touch.as_ref(),
        _ => None,
    });
    flights.take(1).any(|t| t.joined)
}

#[cfg(test)]
mod tests;
