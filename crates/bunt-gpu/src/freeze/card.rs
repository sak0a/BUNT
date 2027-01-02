//! Whether the card itself stood during a freeze, and with whose work it was busy (only with
//! `BUNT_FREEZE_MS`, see [`super::Bounds`]).
//!
//! Two sources. Submissions begun and seen landed are the engine's own counts, read at each look
//! ([`Still`]): a card with nothing in the air stood for want of work of ours, one with work in
//! the air and none landed was held, or had one long submission. The other is Windows' graphics
//! kernel (`D3DKMTQueryStatistics`): how long each engine of the card ran for everybody, for us
//! and for the system itself, which moves memory, and how much of our memory lies where. What
//! that question costs, and whether it waits for a lock that a freeze is about, is not known
//! here. So it is asked after a freeze, and before one only within the time a usual frame takes,
//! for one part in [`SHARE`] of the time ([`Asker`]).
//!
//! The layout of the answer was checked against LARP (`overlay/limit/card.rs`, e7cb137, and
//! `movedoff.rs`, 1f655c1) and Mandy (`demoted.rs`, d38c99de), all GPL-3.0-or-later.

use std::sync::OnceLock;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{HANDLE, LUID};

use crate::host::now_us;

/// The numbers of the last submission begun and of the last seen landed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Flights {
    pub begun: u64,
    pub landed: u64,
}

impl Flights {
    pub(super) fn now() -> Self {
        // (In this order: none is landed that is not begun.)
        let landed = crate::host::finished();
        Self { begun: crate::host::started(), landed }
    }

    pub(super) fn flying(&self) -> u64 {
        self.begun.saturating_sub(self.landed)
    }
}

/// How long the submissions stood still in a freeze, from look to look (us).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Still {
    last: Option<(u64, Flights)>,
    /// None was begun.
    pub none_begun: u64,
    /// The card had none of ours.
    pub dry: u64,
    /// It had some, and none was seen landed.
    pub stuck: u64,
}

impl Still {
    pub(super) fn look(&mut self, at: u64, now: Flights) {
        if let Some((since, was)) = self.last {
            let us = at.saturating_sub(since);
            if was.begun == now.begun {
                self.none_begun += us;
                if was.flying() == 0 {
                    self.dry += us;
                }
            }
            if was.landed == now.landed && was.flying() > 0 {
                self.stuck += us;
            }
        }
        self.last = Some((at, now));
    }
}

/// This process's memory of one kind, in MiB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Memory {
    pub budget: u64,
    pub used: u64,
    /// Ours that Windows holds in the PC's memory instead.
    pub demoted: u64,
}

/// What Windows counts of the card at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Count {
    pub at: u64,
    /// Of each engine, the time it ran: for everybody, for the system, for us (100 ns).
    engines: Vec<[u64; 3]>,
    /// The card's memory, and the PC's that it shares.
    pub local: Memory,
    pub shared: Memory,
}

/// Between two counts, the time in ms and that of the engine that ran longest for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ran {
    pub window: u64,
    pub all: u64,
    pub system: u64,
    pub ours: u64,
}

impl Count {
    pub(super) fn since(&self, before: &Count) -> Ran {
        let most = |whose: usize| {
            let ran = self.engines.iter().zip(&before.engines);
            ran.map(|(now, was)| now[whose].saturating_sub(was[whose])).max().unwrap_or(0) / 10_000
        };
        let window = self.at.saturating_sub(before.at) / 1000;
        Ran { window, all: most(0), system: most(1), ours: most(2) }
    }
}

/// The questions in ordinary frames take one part of so many of the time at most, and come no
/// closer than [`APART_US`].
const SHARE: u64 = 100;
const APART_US: u64 = 100_000;

/// Asks, with the count before the frame under way.
#[derive(Default)]
pub(super) struct Asker {
    pub before: Option<Count>,
    next: u64,
    /// What the last question took.
    pub cost_us: u64,
}

impl Asker {
    /// In an ordinary frame at `now`.
    pub(super) fn between(&mut self, now: u64) {
        if now >= self.next {
            self.before = self.ask();
        }
    }

    /// The count now, where this Windows gives one.
    pub(super) fn ask(&mut self) -> Option<Count> {
        let began = now_us();
        let count = count(began);
        let now = now_us();
        self.cost_us = now - began;
        self.next = next(now, self.cost_us, count.is_some());
        count
    }
}

/// When the next question may come. A Windows that does not say is not asked again and again.
fn next(now: u64, cost_us: u64, told: bool) -> u64 {
    if told { now + APART_US.max(cost_us * SHARE) } else { u64::MAX }
}

// What Windows fills, in `d3dkmthk.h`'s layout.
const _: () = assert!(size_of::<D3DKMT_QUERYSTATISTICS>() == 0x328);

type Query = unsafe extern "system" fn(*mut D3DKMT_QUERYSTATISTICS) -> i32;

/// `D3DKMTQueryStatistics`, by name: a system without it still starts.
fn query() -> Option<Query> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    static QUERY: OnceLock<Option<Query>> = OnceLock::new();
    *QUERY.get_or_init(|| {
        // SAFETY: plain lookups by NUL-terminated names; gdi32 is Windows' own and stays loaded.
        // The function of that name takes one pointer and gives an `NTSTATUS`.
        unsafe {
            let gdi = GetModuleHandleW(windows_sys::w!("gdi32.dll"));
            let call = (!gdi.is_null())
                .then(|| GetProcAddress(gdi, c"D3DKMTQueryStatistics".as_ptr().cast()))
                .flatten()?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(call))
        }
    })
}

fn count(at: u64) -> Option<Count> {
    static ENGINES: OnceLock<u32> = OnceLock::new();
    let (call, host) = (query()?, crate::host::host()?);
    // SAFETY: a plain query of a live device.
    let adapter = unsafe { host.device.GetAdapterLuid() };
    let ask = |kind, about| ask(call, adapter, kind, about);
    let engine = |NodeId| D3DKMT_QUERYSTATISTICS_0 { QueryNode: D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId } };
    let engines = match ENGINES.get() {
        Some(&n) => n,
        None => {
            let told = ask(D3DKMT_QUERYSTATISTICS_ADAPTER, engine(0))?;
            // SAFETY: the part of the union this question fills, numbers alone. So it is below.
            let n = unsafe { told.AdapterInformation.NodeCount }.min(64);
            *ENGINES.get_or_init(|| n)
        }
    };
    let ran = |n| {
        let all = ask(D3DKMT_QUERYSTATISTICS_NODE, engine(n))?;
        let ours = ask(D3DKMT_QUERYSTATISTICS_PROCESS_NODE, engine(n))?;
        // SAFETY: as above.
        let times = unsafe {
            let all = all.NodeInformation;
            [
                all.GlobalInformation.RunningTime,
                all.SystemInformation.RunningTime,
                ours.ProcessNodeInformation.RunningTime,
            ]
        };
        Some(times.map(|t| t as u64))
    };
    let memory = |group| {
        let about = D3DKMT_QUERYSTATISTICS_0 { QueryProcessSegmentGroup: group };
        let told = ask(D3DKMT_QUERYSTATISTICS_PROCESS_SEGMENT_GROUP, about)?;
        // SAFETY: as above.
        let m = unsafe { told.ProcessSegmentGroupInformation };
        Some(Memory { budget: m.Budget >> 20, used: m.Usage >> 20, demoted: m.Demoted.iter().sum::<u64>() >> 20 })
    };
    Some(Count {
        at,
        engines: (0..engines).map(ran).collect::<Option<_>>()?,
        local: memory(D3DKMT_MEMORY_SEGMENT_GROUP_LOCAL)?,
        shared: memory(D3DKMT_MEMORY_SEGMENT_GROUP_NON_LOCAL)?,
    })
}

fn ask(
    call: Query,
    adapter: LUID,
    kind: D3DKMT_QUERYSTATISTICS_TYPE,
    about: D3DKMT_QUERYSTATISTICS_0,
) -> Option<D3DKMT_QUERYSTATISTICS_RESULT> {
    let mut request = D3DKMT_QUERYSTATISTICS {
        Type: kind,
        AdapterLuid: adapter,
        // SAFETY: a constant, this process.
        hProcess: HANDLE(unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() }),
        Anonymous: about,
        ..Default::default()
    };
    // SAFETY: the structure this call takes, live and writable for its length.
    (unsafe { call(&raw mut request) } >= 0).then_some(request.QueryResult)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_without_work_and_one_that_is_held_are_told_apart() {
        let at = |begun, landed| Flights { begun, landed };
        let still = |looks: &[(u64, Flights)]| {
            let mut s = Still::default();
            looks.iter().for_each(|&(ms, flights)| s.look(ms * 1000, flights));
            [s.none_begun, s.dry, s.stuck].map(|us| us / 1000)
        };
        // 28 in the air land at once, then nothing is begun.
        assert_eq!(still(&[(0, at(128, 100)), (30, at(128, 110)), (40, at(128, 128)), (70, at(128, 128))]), [70, 30, 0]);
        // The card is held with them.
        assert_eq!(still(&[(0, at(128, 100)), (30, at(128, 100)), (70, at(128, 128))]), [70, 0, 30]);
        // All goes on.
        assert_eq!(still(&[(0, at(128, 100)), (30, at(140, 120)), (70, at(170, 160))]), [0, 0, 0]);
        // One look says nothing by itself.
        assert_eq!(still(&[(30, at(5, 5))]), [0, 0, 0]);
    }

    #[test]
    fn engines_are_told_by_the_one_that_ran_longest_for_each() {
        let ms = |all: u64, system: u64, ours: u64| [all, system, ours].map(|n| 7 + n * 10_000);
        let count = |at, engines: &[[u64; 3]]| Count { at, engines: engines.to_vec(), ..Count::default() };
        let before = count(1_000_000, &[ms(500, 0, 400), ms(90, 90, 0), ms(0, 0, 0)]);
        // The first worked 12 ms of 90 for us and 3 for another program, the second moved memory.
        let after = count(1_090_000, &[ms(515, 0, 412), ms(150, 150, 0), ms(1, 0, 1)]);
        assert_eq!(after.since(&before), Ran { window: 90, all: 60, system: 60, ours: 12 });
        // A driver that began to count anew.
        assert_eq!(before.since(&after), Ran { window: 0, all: 0, system: 0, ours: 0 });
    }

    #[test]
    fn questions_in_ordinary_frames_keep_to_their_share() {
        assert_eq!(next(5_000_000, 200, true), 5_100_000);
        // One that takes 4 ms comes every 400 ms.
        assert_eq!(next(5_000_000, 4_000, true), 5_400_000);
        assert_eq!(next(5_000_000, 200, false), u64::MAX);
        let mut asker = Asker { next: u64::MAX, ..Asker::default() };
        asker.between(5_000_000);
        assert_eq!((asker.before, asker.cost_us), (None, 0));
    }

    /// Prints what Windows says and what a question costs.
    /// `cargo test -p bunt-gpu --lib windows_counts_the_card -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a card on Windows"]
    fn windows_counts_the_card() {
        let mut asker = Asker::default();
        let first = asker.ask().expect("Windows' count");
        let mut costs: Vec<u64> = (0..200).map(|_| asker.ask().map(|_| asker.cost_us).unwrap()).collect();
        costs.sort_unstable();
        let last = asker.ask().unwrap();
        println!("{} engines, {:?}, us: median {}, most {}", first.engines.len(), last.since(&first), costs[100], costs[199]);
        println!("card {:?}, shared {:?}", last.local, last.shared);
        assert!(!last.engines.is_empty() && last.local.budget > 0);
        assert!(last.engines.iter().any(|e| e[0] > 0), "no engine ever ran");
    }
}
