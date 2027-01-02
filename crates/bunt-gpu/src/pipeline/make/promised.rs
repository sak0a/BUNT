//! Keeps pipelines ready for their first draws only while Windows has memory to promise.
//!
//! The graphics pipelines that earlier runs drew, some 5,500, are created at the start and
//! stay. One that does not is created at its first draw, with the draw waiting for it: on
//! an RX 9070 XT 2,747 such waits took 3.8 ms each. Together they may take some 1.5 GB of
//! what Windows can promise (its commit limit: the PC's memory and the page file; by what
//! Darner b3b300d5 says of 4,454). With less than [`LOW`] left none is kept any more, as
//! the title needs the rest.
//!
//! That is often for a moment alone: another program ends, the title's loading gives
//! memory back, or Windows makes the page file larger. It was for the rest of the run,
//! though. So those that were left out are remembered, and Windows is asked once a second
//! until it has [`BACK`] again. Then they are made behind play, on workers with nothing
//! else to do ([`extra`]), and stay. If that takes too much of it, the rest is left out
//! again. None that is there is let go for it, so nothing goes to and fro.

use super::*;

/// None is kept with less than this left.
const LOW: u64 = 4 << 30;
/// They are again with this much: what all of them take, and something over.
const BACK: u64 = 6 << 30;

static IS_LOW: AtomicBool = AtomicBool::new(false);
/// Those that would have been kept.
static LEFT: Mutex<Vec<Arc<Pending>>> = Mutex::new(Vec::new());

fn left() -> std::sync::MutexGuard<'static, Vec<Arc<Pending>>> {
    LEFT.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
pub(super) static IN_PLACE: Mutex<Option<(u64, u64)>> = Mutex::new(None);

/// What Windows has promised, and what it can.
fn commit() -> Option<(u64, u64)> {
    #[cfg(test)]
    if let Some(commit) = *IN_PLACE.lock().unwrap() {
        return Some(commit);
    }
    system_commit()
}

pub(super) fn is_low() -> bool {
    IS_LOW.load(Ordering::Relaxed)
}

fn low_with(headroom: u64, was: bool) -> bool {
    headroom < if was { BACK } else { LOW }
}

/// Asks Windows. A line in the log says each change.
pub(super) fn look() {
    let Some((used, limit)) = commit() else {
        return;
    };
    let (headroom, was) = (limit.saturating_sub(used), is_low());
    let now = low_with(headroom, was);
    if now == was
        || IS_LOW
            .compare_exchange(was, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    let [headroom_mib, used_mib, limit_mib] = [headroom, used, limit].map(|b| b >> 20);
    if now {
        tracing::warn!(
            headroom_mib,
            used_mib,
            limit_mib,
            "pipelines: Windows commit headroom fell below 4 GiB; no more of them are kept ready for their first \
             draws until it has 6 GiB again"
        );
    } else {
        tracing::info!(
            headroom_mib,
            used_mib,
            limit_mib,
            left_out = left().len(),
            "pipelines: Windows has 6 GiB to give again; those left out meanwhile are made in the background and kept"
        );
    }
}

/// `p` would have been kept.
pub(super) fn leave(p: &Arc<Pending>) {
    left().push(Arc::clone(p));
}

/// Once a second.
pub(super) fn second() {
    if is_low() {
        look();
    }
    if !is_low() {
        let left = std::mem::take(&mut *left());
        extra::keep(left);
    }
}

#[cfg(test)]
mod tests;
