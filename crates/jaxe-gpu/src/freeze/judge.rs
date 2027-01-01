//! What a freeze most likely stood on: arithmetic on what [`super`] gathered,
//! with no clock, lock or call of the system's, so that it can be tested.
//!
//! A cause is named only by a clear majority of the freeze's own time. What
//! has none stays [`Cause::Unexplained`], and the line's figures say the rest.

use crate::stall::Doing;

/// What a freeze is counted under. The names are in the log and stay as
/// they are; `docs/frame-lab.md` says what each means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub(crate) enum Cause {
    /// The title made its renderer's resources again (a settings change, or
    /// the reset the layer asks for after a load).
    FrameReset = 0,
    /// A title thread stood at a save: written, read or waited for.
    Save,
    /// A title thread stood in a file call of its own.
    File,
    /// The upscaler's or frame generation's context was made or destroyed.
    Upscaler,
    /// The swap chain was made or resized.
    SwapChain,
    /// Title memory was mapped, committed or given back.
    TitleMemory,
    /// The host made or released a heap or a buffer's memory.
    HostMemory,
    /// A texture was waited for: its residency, or its bytes.
    Texture,
    /// The graphics driver's own sleep before a frame (Anti-Lag 2, Reflex).
    DriverSleep,
    /// A pipeline was made, or another thread's waited for.
    Compilation,
    /// The card was still at work.
    Gpu,
    /// The host's Present, or the title's present around it.
    Present,
    /// The layer prepared or sent a submission.
    Submission,
    /// A thread waited for a page from the disk or for a free page.
    Paging,
    /// A thread waited for a lock inside Windows: the address space's or the
    /// graphics kernel's.
    KernelLock,
    /// A thread stood in a call of the system's or the driver's.
    SystemCall,
    /// A thread could run and no processor took it.
    CpuStarved,
    /// The layer's own watcher did not run either: the process or the PC
    /// stood still.
    ProcessHeld,
    /// One of the title's frame threads worked all the while.
    TitleCpu,
    /// They waited, and another thread of the process worked.
    TitleWorker,
    /// They waited, no thread of the process worked, and storage read.
    Storage,
    /// They waited, and nothing of the process worked.
    TitleIdle,
    Unexplained,
}

pub(crate) const CAUSES: usize = Cause::Unexplained as usize + 1;

pub(crate) const NAMES: [&str; CAUSES] = [
    "frame_reset",
    "save",
    "file",
    "upscaler",
    "swap_chain",
    "title_memory",
    "host_memory",
    "texture",
    "driver_sleep",
    "compilation",
    "gpu",
    "present",
    "submission",
    "paging",
    "kernel_lock",
    "system_call",
    "cpu_starved",
    "process_held",
    "title_cpu",
    "title_worker",
    "storage",
    "title_idle",
    "unexplained",
];

impl Cause {
    pub(crate) fn name(self) -> &'static str {
        NAMES[self as usize]
    }

    /// What a thread's own note ([`crate::stall::doing`]) says it stands on.
    pub(crate) fn of(doing: Doing) -> Option<Cause> {
        Some(match doing {
            Doing::Nothing | Doing::Idle | Doing::Handler | Doing::StorageRead => return None,
            Doing::PipelineWait | Doing::PipelineMake => Cause::Compilation,
            Doing::CardWait
            | Doing::LineWait
            | Doing::RelayReadback
            | Doing::ReadbackWait
            | Doing::RelayDeviceCheck => Cause::Gpu,
            Doing::GuardsLock | Doing::JournalLock | Doing::WideWait => Cause::Submission,
            Doing::ReadingWait | Doing::GapWait | Doing::ChangeWait | Doing::TitleMemory => Cause::TitleMemory,
            Doing::Save => Cause::Save,
            Doing::File => Cause::File,
            Doing::Upscaler => Cause::Upscaler,
            Doing::SwapChain => Cause::SwapChain,
            Doing::HostMemory => Cause::HostMemory,
            Doing::TextureWait => Cause::Texture,
            Doing::DriverSleep => Cause::DriverSleep,
        })
    }

    /// The signals of the frame trace ([`crate::frame_trace`]) by their names.
    pub(crate) fn of_signal(name: &str) -> Option<Cause> {
        Some(match name {
            "cpu_prepare" => Cause::Submission,
            "gpu_wait" => Cause::Gpu,
            "compilation" => Cause::Compilation,
            "streaming" => Cause::Texture,
            "present" => Cause::Present,
            _ => return None,
        })
    }
}

/// What the scheduler says of a thread at one look.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum State {
    /// Not known (no such thread, or the system was not asked).
    #[default]
    Unknown,
    Running,
    /// It could run; no processor took it.
    Ready,
    /// Waits for a page from the disk or for a free page.
    PageIn,
    /// Waits for a lock of the kernel's.
    KernelLock,
    /// Waits inside a call of the system's or the driver's.
    System,
    Sleeping,
    Suspended,
    /// Waits for an object, a lock or a condition of the process's own.
    Waiting,
}

pub(crate) const STATES: usize = State::Waiting as usize + 1;
pub(crate) const STATE_NAMES: [&str; STATES] = [
    "?", "run", "ready", "page_in", "kernel_lock", "system", "sleep", "suspended", "wait",
];

impl State {
    /// `KTHREAD_STATE` and `KWAIT_REASON`, as `NtQuerySystemInformation`
    /// gives them. A reason that is not listed is an ordinary wait.
    pub(crate) fn of(state: u32, reason: u32) -> State {
        match state {
            // Standby is next on its processor.
            2 | 3 => State::Running,
            1 | 7 => State::Ready,
            // Transition: its kernel stack was paged out.
            6 => State::PageIn,
            5 => match reason {
                // FreePage, PageIn, WrFreePage, WrPageIn, WrProcessInSwap.
                1 | 2 | 8 | 9 | 23 => State::PageIn,
                // PoolAllocation, WrPoolAllocation, WrVirtualMemory,
                // WrResource, WrPushLock, WrMutex, WrFastMutex,
                // WrGuardedMutex, WrRundown.
                3 | 10 | 18 | 27 | 28 | 29 | 34 | 35 | 36 => State::KernelLock,
                0 | 7 => State::System,
                4 | 11 => State::Sleeping,
                5 | 12 => State::Suspended,
                _ => State::Waiting,
            },
            _ => State::Unknown,
        }
    }
}

/// One of the title's frame threads at one look.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen {
    pub state: State,
    pub doing: Doing,
    /// Its place in the submit path, by [`crate::submitzones::NAMES`].
    pub place: Option<usize>,
}

impl Default for Seen {
    fn default() -> Self {
        Seen {
            state: State::Unknown,
            doing: Doing::Nothing,
            place: None,
        }
    }
}

/// The frame threads that are looked at ([`super::Role`]).
pub(crate) const KEYS: usize = 5;

/// One look at the frame threads while a frame is long under way.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Look {
    pub keys: [Seen; KEYS],
    /// Storage workers in a read.
    pub storage: u32,
}

/// What the title's frame stood on at one look. The threads wait for one
/// another, so of all of them the one that does something names it; what a
/// thread of ours noted goes before what the scheduler says.
pub(crate) fn at_look(look: &Look) -> Cause {
    // Of two notes the earlier in `wanted`, whichever thread made it.
    let noted = |wanted: &[Cause]| {
        wanted
            .iter()
            .copied()
            .find(|&c| look.keys.iter().any(|k| Cause::of(k.doing) == Some(c)))
    };
    // A wait for the card is what a submitting thread does in most frames,
    // and the driver's sleep holds the update thread because the frames
    // before it are late: any other note of the same moment says more.
    const DIRECT: [Cause; 8] = [
        Cause::Compilation,
        Cause::Save,
        Cause::File,
        Cause::Upscaler,
        Cause::SwapChain,
        Cause::TitleMemory,
        Cause::HostMemory,
        Cause::Texture,
    ];
    if let Some(c) = noted(&DIRECT) {
        return c;
    }
    let any = |state| look.keys.iter().any(|k| k.state == state);
    if any(State::PageIn) {
        return Cause::Paging;
    }
    if any(State::KernelLock) {
        return Cause::KernelLock;
    }
    if let Some(c) = noted(&[Cause::Submission, Cause::Gpu]) {
        return c;
    }
    // In the submit path, by the stage's name; the wait for the next tick is
    // no work.
    let present = crate::submitzones::place_idx(crate::submitzones::Place::Present);
    let ticks = crate::submitzones::place_idx(crate::submitzones::Place::FrameWait);
    for key in &look.keys {
        match key.place {
            Some(at) if at == present => return Cause::Present,
            Some(at) if at != ticks => return Cause::Submission,
            _ => {}
        }
    }
    if any(State::Running) {
        return Cause::TitleCpu;
    }
    if any(State::Ready) {
        return Cause::CpuStarved;
    }
    if let Some(c) = noted(&[Cause::DriverSleep]) {
        return c;
    }
    if any(State::System) {
        return Cause::SystemCall;
    }
    if any(State::Suspended) {
        return Cause::ProcessHeld;
    }
    if look.keys.iter().all(|k| k.state == State::Unknown) {
        return Cause::Unexplained;
    }
    // (Of the process's some two hundred other threads one always runs or
    // reads a page: that names nothing at one look. [`judge`] asks whether
    // one of them worked through the freeze.)
    if look.storage > 0 {
        return Cause::Storage;
    }
    Cause::TitleIdle
}

/// A freeze's figures.
#[derive(Default)]
pub(crate) struct Facts {
    pub interval_us: u64,
    /// The title's frame reset began in it, so long before its end.
    pub reset_us: Option<u64>,
    /// It began shortly after the frame of a reset.
    pub after_reset: bool,
    /// By [`Cause`]: the time the frame threads spent in timed work of it.
    pub work_us: [u64; CAUSES],
    /// The frame trace's majority signal and its time.
    pub signal: Option<(Cause, u64)>,
    /// By [`Cause`]: the time the looks stand for.
    pub looks_us: [u64; CAUSES],
    /// How much of it the watcher overslept.
    pub late_us: u64,
    /// The card had work of ours.
    pub gpu_busy_us: Option<u64>,
    /// The part of one processor, in percent, that the busiest thread took
    /// which is none of the frame's.
    pub worker_pct: u32,
}

fn most(times: &[u64; CAUSES]) -> (Cause, u64) {
    const ALL: [Cause; CAUSES] = [
        Cause::FrameReset,
        Cause::Save,
        Cause::File,
        Cause::Upscaler,
        Cause::SwapChain,
        Cause::TitleMemory,
        Cause::HostMemory,
        Cause::Texture,
        Cause::DriverSleep,
        Cause::Compilation,
        Cause::Gpu,
        Cause::Present,
        Cause::Submission,
        Cause::Paging,
        Cause::KernelLock,
        Cause::SystemCall,
        Cause::CpuStarved,
        Cause::ProcessHeld,
        Cause::TitleCpu,
        Cause::TitleWorker,
        Cause::Storage,
        Cause::TitleIdle,
        Cause::Unexplained,
    ];
    // The first of equals.
    ALL.into_iter()
        .map(|c| (c, times[c as usize]))
        .rev()
        .max_by_key(|&(_, us)| us)
        .unwrap()
}

/// The cause, and what part of the freeze says so, in percent.
///
/// A reset that took the larger part of its own freeze names it: what else
/// was measured ran inside it. Near a reset otherwise, what has a majority
/// goes first, and the reset is named where nothing has one, with the part
/// it was seen to take (0 in a frame after its own).
pub(crate) fn judge(f: &Facts) -> (Cause, u32) {
    let took = f.reset_us.unwrap_or(0).min(f.interval_us);
    let reset = (Cause::FrameReset, (took * 100 / f.interval_us.max(1)) as u32);
    if f.reset_us.is_some() && took >= f.interval_us.div_ceil(2) {
        return reset;
    }
    match measured(f) {
        // (That all waited names nothing, a reset does.)
        (Cause::Unexplained | Cause::TitleIdle, _) if f.reset_us.is_some() || f.after_reset => reset,
        found => found,
    }
}

fn measured(f: &Facts) -> (Cause, u32) {
    let half = f.interval_us.div_ceil(2);
    let part = |us: u64| (us.min(f.interval_us) * 100 / f.interval_us.max(1)) as u32;
    // The driver's sleep is as often what a freeze does to the update thread
    // as what makes it: it names one only where nothing else does.
    let mut work = f.work_us;
    let slept = std::mem::take(&mut work[Cause::DriverSleep as usize]);
    let (worked, us) = most(&work);
    if us >= half {
        return (worked, part(us));
    }
    if let Some((c, us)) = f.signal
        && us >= half
    {
        return (c, part(us));
    }
    if f.late_us >= half {
        return (Cause::ProcessHeld, part(f.late_us));
    }
    // The card at work nearly all the while, with nobody of ours waiting for
    // it: the title waits for its fence by itself, asleep or spinning. A
    // title that computes that long leaves the card without work after the
    // frame or two it has queued.
    let card = f
        .gpu_busy_us
        .filter(|&us| us.saturating_mul(10) >= f.interval_us.saturating_mul(9));
    let looked: u64 = f.looks_us.iter().sum();
    // Whether storage read meanwhile does not divide the time all waited.
    let mut looks = f.looks_us;
    let read = std::mem::take(&mut looks[Cause::Storage as usize]);
    looks[Cause::TitleIdle as usize] += read;
    let (seen, us) = most(&looks);
    if us * 2 > looked && looked * 10 >= f.interval_us * 3 && seen != Cause::Unexplained {
        return match (seen, card) {
            (
                Cause::TitleIdle | Cause::TitleCpu | Cause::CpuStarved | Cause::DriverSleep,
                Some(busy),
            ) => (Cause::Gpu, part(busy)),
            (Cause::TitleIdle, None) if f.worker_pct >= 50 => (Cause::TitleWorker, part(us)),
            (Cause::TitleIdle, None) if read * 3 >= us * 2 => (Cause::Storage, part(us)),
            _ => (seen, part(us)),
        };
    }
    match card {
        Some(busy) => (Cause::Gpu, part(busy)),
        None if slept >= half => (Cause::DriverSleep, part(slept)),
        None => (Cause::Unexplained, part(us)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(state: State) -> Seen {
        Seen { state, ..Seen::default() }
    }

    fn look(keys: &[Seen]) -> Look {
        let mut look = Look::default();
        look.keys[..keys.len()].copy_from_slice(keys);
        look
    }

    #[test]
    fn every_cause_has_a_name_of_its_own() {
        let mut names = NAMES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CAUSES);
        assert_eq!(Cause::Unexplained.name(), "unexplained");
        assert_eq!(Cause::TitleWorker.name(), "title_worker");
        for signal in ["cpu_prepare", "gpu_wait", "compilation", "streaming", "present"] {
            assert!(Cause::of_signal(signal).is_some());
        }
        assert_eq!(Cause::of_signal("unexplained"), None);
    }

    /// Windows tells how the threads stand, and beside a reset all of them
    /// wait. A thread at work is still named before the reset.
    #[test]
    fn a_reset_is_named_where_all_waited_but_not_where_one_worked() {
        let after = |seen: Cause, after_reset| {
            let mut f = Facts { interval_us: 180_000, after_reset, ..Facts::default() };
            f.looks_us[seen as usize] = 150_000;
            judge(&f).0
        };
        assert_eq!(after(Cause::TitleIdle, true), Cause::FrameReset);
        assert_eq!(after(Cause::TitleIdle, false), Cause::TitleIdle);
        for works in [Cause::Save, Cause::TitleCpu, Cause::Paging, Cause::KernelLock] {
            assert_eq!(after(works, true), works);
        }
    }

    #[test]
    fn the_scheduler_tells_a_page_from_a_lock_and_from_a_plain_wait() {
        assert_eq!(State::of(2, 0), State::Running);
        assert_eq!(State::of(1, 31), State::Ready);
        assert_eq!(State::of(5, 9), State::PageIn);
        assert_eq!(State::of(5, 28), State::KernelLock);
        assert_eq!(State::of(5, 0), State::System);
        assert_eq!(State::of(5, 11), State::Sleeping);
        // WaitForSingleObject and the address waits of locks and conditions.
        assert_eq!(State::of(5, 6), State::Waiting);
        assert_eq!(State::of(5, 37), State::Waiting);
    }

    #[test]
    fn the_thread_that_does_something_names_the_look() {
        let wait = seen(State::Waiting);
        // The chain waits for its update thread, which works.
        assert_eq!(at_look(&look(&[seen(State::Running), wait, wait])), Cause::TitleCpu);
        assert_eq!(at_look(&look(&[wait, seen(State::PageIn), wait])), Cause::Paging);
        assert_eq!(at_look(&look(&[wait, seen(State::KernelLock)])), Cause::KernelLock);
        assert_eq!(at_look(&look(&[wait, seen(State::Ready)])), Cause::CpuStarved);
        // All of them wait, and storage reads or does not.
        let idle = look(&[wait, wait, wait]);
        assert_eq!(at_look(&idle), Cause::TitleIdle);
        assert_eq!(at_look(&Look { storage: 2, ..idle }), Cause::Storage);
        assert_eq!(at_look(&Look::default()), Cause::Unexplained);
    }

    #[test]
    fn a_note_goes_before_the_scheduler_and_the_card_after_other_notes() {
        let noted = |doing| Seen { state: State::Waiting, doing, place: None };
        assert_eq!(at_look(&look(&[noted(Doing::Save), seen(State::Running)])), Cause::Save);
        assert_eq!(
            at_look(&look(&[noted(Doing::LineWait), noted(Doing::PipelineMake)])),
            Cause::Compilation
        );
        assert_eq!(at_look(&look(&[noted(Doing::LineWait), seen(State::Running)])), Cause::Gpu);
        // A handler and an idle helper say nothing by themselves.
        assert_eq!(at_look(&look(&[noted(Doing::Idle)])), Cause::TitleIdle);
        let at = |place| Seen {
            state: State::Waiting,
            doing: Doing::Nothing,
            place: Some(crate::submitzones::place_idx(place)),
        };
        use crate::submitzones::Place;
        assert_eq!(at_look(&look(&[at(Place::Present)])), Cause::Present);
        assert_eq!(at_look(&look(&[at(Place::Execute)])), Cause::Submission);
        // Waiting for the next tick is not work of the layer's.
        assert_eq!(at_look(&look(&[at(Place::FrameWait), seen(State::Running)])), Cause::TitleCpu);
    }

    fn facts(interval_us: u64) -> Facts {
        Facts { interval_us, ..Facts::default() }
    }

    #[test]
    fn a_cause_needs_the_larger_part_of_the_freeze() {
        let mut f = facts(1_000_000);
        assert_eq!(judge(&f), (Cause::Unexplained, 0));
        f.work_us[Cause::File as usize] = 499_999;
        assert_eq!(judge(&f).0, Cause::Unexplained);
        f.work_us[Cause::File as usize] = 500_000;
        assert_eq!(judge(&f), (Cause::File, 50));
    }

    #[test]
    fn a_reset_names_its_own_freeze_and_not_what_was_measured_after_it() {
        // It holds whatever ran inside it, with the part it took.
        let mut f = facts(1_000_000);
        f.work_us[Cause::File as usize] = 500_000;
        f.reset_us = Some(900_000);
        assert_eq!(judge(&f), (Cause::FrameReset, 90));
        // It began at the very end of a save's freeze.
        let mut f = facts(1_500_000);
        f.work_us[Cause::Save as usize] = 1_450_000;
        f.reset_us = Some(40_000);
        assert_eq!(judge(&f), (Cause::Save, 96));
        // A frame later: the save again, and the reset where nothing else is.
        f.reset_us = None;
        f.after_reset = true;
        assert_eq!(judge(&f), (Cause::Save, 96));
        f.work_us = [0; CAUSES];
        assert_eq!(judge(&f), (Cause::FrameReset, 0));
        f.after_reset = false;
        assert_eq!(judge(&f), (Cause::Unexplained, 0));
    }

    #[test]
    fn the_drivers_sleep_is_a_cause_only_where_nothing_else_is() {
        let noted = |doing| Seen { state: State::Waiting, doing, place: None };
        let (sleep, make) = (noted(Doing::DriverSleep), noted(Doing::PipelineMake));
        let wait = seen(State::Waiting);
        for keys in [[sleep, make, wait], [make, sleep, wait]] {
            assert_eq!(at_look(&look(&keys)), Cause::Compilation);
        }
        // Of two notes the list decides, not the thread that comes first.
        let (save, memory) = (noted(Doing::Save), noted(Doing::HostMemory));
        assert_eq!(at_look(&look(&[save, memory])), Cause::Save);
        assert_eq!(at_look(&look(&[memory, save])), Cause::Save);
        assert_eq!(at_look(&look(&[sleep, noted(Doing::LineWait)])), Cause::Gpu);
        assert_eq!(at_look(&look(&[sleep, seen(State::Running)])), Cause::TitleCpu);
        assert_eq!(at_look(&look(&[sleep, wait, wait])), Cause::DriverSleep);

        let mut f = facts(500_000);
        f.work_us[Cause::DriverSleep as usize] = 300_000;
        assert_eq!(judge(&f), (Cause::DriverSleep, 60));
        f.signal = Some((Cause::Compilation, 480_000));
        assert_eq!(judge(&f), (Cause::Compilation, 96));
        f.signal = None;
        f.looks_us[Cause::DriverSleep as usize] = 300_000;
        assert_eq!(judge(&f), (Cause::DriverSleep, 60));
        f.gpu_busy_us = Some(490_000);
        assert_eq!(judge(&f), (Cause::Gpu, 98));
    }

    #[test]
    fn looks_name_a_cause_only_by_a_majority_over_enough_of_the_freeze() {
        let mut f = facts(400_000);
        f.looks_us[Cause::TitleCpu as usize] = 200_000;
        f.looks_us[Cause::Paging as usize] = 100_000;
        assert_eq!(judge(&f), (Cause::TitleCpu, 50));
        f.looks_us[Cause::Paging as usize] = 200_000;
        assert_eq!(judge(&f).0, Cause::Unexplained);
        // One look at the end of a long freeze is not a majority of it.
        let mut f = facts(1_400_000);
        f.looks_us[Cause::TitleCpu as usize] = 50_000;
        assert_eq!(judge(&f).0, Cause::Unexplained);
        f.late_us = 1_200_000;
        assert_eq!(judge(&f), (Cause::ProcessHeld, 85));
    }

    #[test]
    fn a_title_that_waits_while_the_card_works_waits_for_the_card() {
        let mut f = facts(300_000);
        f.looks_us[Cause::TitleIdle as usize] = 250_000;
        assert_eq!(judge(&f).0, Cause::TitleIdle);
        f.gpu_busy_us = Some(200_000);
        assert_eq!(judge(&f).0, Cause::TitleIdle);
        f.gpu_busy_us = Some(290_000);
        assert_eq!(judge(&f), (Cause::Gpu, 96));
        // It polls the fence with sleeps of nothing.
        f.looks_us = [0; CAUSES];
        f.looks_us[Cause::TitleCpu as usize] = 250_000;
        assert_eq!(judge(&f).0, Cause::Gpu);
        f.gpu_busy_us = Some(100_000);
        assert_eq!(judge(&f).0, Cause::TitleCpu);
        // What a thread stood in goes before what the card did.
        f.gpu_busy_us = Some(300_000);
        f.looks_us = [0; CAUSES];
        f.looks_us[Cause::Paging as usize] = 250_000;
        assert_eq!(judge(&f).0, Cause::Paging);
    }

    #[test]
    fn a_title_that_waits_waits_for_a_worker_for_storage_or_for_nothing_seen() {
        let mut f = facts(300_000);
        f.looks_us[Cause::TitleIdle as usize] = 130_000;
        f.looks_us[Cause::Storage as usize] = 130_000;
        assert_eq!(judge(&f), (Cause::TitleIdle, 86));
        f.looks_us[Cause::TitleIdle as usize] = 60_000;
        f.looks_us[Cause::Storage as usize] = 200_000;
        assert_eq!(judge(&f).0, Cause::Storage);
        f.worker_pct = 49;
        assert_eq!(judge(&f).0, Cause::Storage);
        f.worker_pct = 90;
        assert_eq!(judge(&f).0, Cause::TitleWorker);
    }
}
