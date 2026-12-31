//! Which threads' stacks are read in a freeze beside those of the frame, and how they are told.
//!
//! A frame can be held by a call into the graphics kernel that a thread of nobody's frame makes: a
//! heap made ahead, the driver's own work. Everybody else then waits for the kernel's lock or for
//! the card. So the threads that have noted a call of that kind ([`crate::stall::busy`]) are read
//! too, and those the system finds inside the kernel ([`in_the_kernel`]), where [`tells`] keeps
//! what says something.

use super::judge::{Cause, State};
use super::system::Process;
use crate::stall::Doing;

/// So many threads that noted a call, and so many the system names, are read at one look; and
/// none is begun after this time, for a thread in the kernel can be long in giving its registers.
pub(super) const NOTED: usize = 12;
pub(super) const KERNEL: usize = 32;
pub(super) const MOST_US: u64 = 8_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Who {
    /// By [`super::ROLES`].
    Role(usize),
    Thread(u32),
}

/// Where a thread stood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stood {
    /// The age of the freeze.
    pub at_us: u64,
    /// What reading it took: a long time is one in which the kernel would not be interrupted there.
    pub took_us: u64,
    pub who: Who,
    pub state: State,
    /// What the thread itself said of what it does.
    pub noted: Option<&'static str>,
    /// From the innermost.
    pub frames: Vec<u64>,
}

/// The same thread in the same place again is one line, with the time it was last seen there.
pub(super) fn merged(all: &[Stood]) -> Vec<(&Stood, u64)> {
    let mut told: Vec<(&Stood, u64)> = Vec::new();
    for s in all {
        match told.iter_mut().find(|(t, _)| t.who == s.who && t.frames == s.frames) {
            Some((_, until)) => *until = s.at_us,
            None => told.push((s, s.at_us)),
        }
    }
    told
}

/// What a thread's own note says, in the words of the log.
pub(super) fn noted(doing: Doing, place: Option<usize>) -> Option<&'static str> {
    Cause::of(doing).map(Cause::name).or_else(|| crate::submitzones::NAMES.get(place?).copied())
}

/// Of the threads that noted something, those to read: memory first, then those in the submit
/// path, then any other wait. None that is at a save, a file or a read of the storage's.
pub(super) fn of_noted(busy: Vec<(u32, Doing, Option<usize>)>, read: &[u32]) -> Vec<(u32, &'static str)> {
    let rank = |&(_, doing, place): &(u32, Doing, Option<usize>)| match doing {
        Doing::HostMemory => Some(0),
        Doing::TitleMemory | Doing::TextureWait | Doing::Upscaler | Doing::SwapChain => Some(1),
        Doing::Idle | Doing::Save | Doing::File | Doing::StorageRead => None,
        // (The wait for the next tick is no work.)
        _ if place.is_some_and(|p| crate::submitzones::NAMES[p] != "frame_wait") => Some(2),
        Doing::Nothing | Doing::Handler => None,
        _ => Some(3),
    };
    let mut some: Vec<_> = busy.into_iter().filter(|b| !read.contains(&b.0)).filter_map(|b| Some((rank(&b)?, b))).collect();
    some.sort_by_key(|(rank, _)| *rank);
    let named = some.into_iter().filter_map(|(_, (id, doing, place))| Some((id, noted(doing, place)?)));
    named.take(NOTED).collect()
}

/// The threads the system finds waiting for one of its locks or pages, at work, or waiting inside
/// one of its calls, in this order.
pub(super) fn in_the_kernel(process: &Process, read: &[u32]) -> Vec<(u32, State)> {
    let of = |state| process.threads.iter().filter(move |t| t.state == state);
    [State::KernelLock, State::PageIn, State::Running, State::System]
        .into_iter()
        .flat_map(of)
        .filter(|t| !read.contains(&t.id))
        .map(|t| (t.id, t.state))
        .take(KERNEL)
        .collect()
}

/// Whether the stack of a thread that is none of ours says something: it is in a call to the
/// graphics kernel or for memory, or it waits for a lock or a page of the system's. Many others
/// always work or wait in a call.
pub(super) fn tells(state: State, call: Option<&str>) -> bool {
    matches!(state, State::KernelLock | State::PageIn)
        || call.is_some_and(|c| c.starts_with("NtGdiDdDDI") || c.contains("VirtualMemory") || c.contains("Section"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::freeze::system::Thread;

    #[test]
    fn makers_of_memory_are_read_before_others_and_idle_ones_never() {
        let place = |name| crate::submitzones::NAMES.iter().position(|&n| n == name);
        let busy = vec![
            (1, Doing::Nothing, None),
            (2, Doing::CardWait, None),
            (3, Doing::Nothing, place("execute")),
            (4, Doing::TextureWait, None),
            (5, Doing::HostMemory, None),
            (6, Doing::Idle, place("execute")),
            (7, Doing::StorageRead, None),
            (8, Doing::Nothing, place("frame_wait")),
            (9, Doing::HostMemory, None),
            (10, Doing::File, None),
        ];
        let read = of_noted(busy, &[9]);
        assert_eq!(read, [(5, "host_memory"), (4, "texture"), (3, "execute"), (2, "gpu")]);
        let many = (0..100).map(|i| (i, Doing::HostMemory, None)).collect();
        assert_eq!(of_noted(many, &[]).len(), NOTED);
    }

    #[test]
    fn threads_at_a_lock_of_the_kernels_are_read_first_and_the_rest_only_told_in_its_calls() {
        let states = [State::System, State::Running, State::Waiting, State::KernelLock, State::PageIn, State::KernelLock];
        let threads = (0..).zip(states).map(|(id, state)| Thread { id, state, ..Thread::default() }).collect();
        let process = Process { threads, ..Process::default() };
        let found = in_the_kernel(&process, &[5]);
        assert_eq!(found, [(3, State::KernelLock), (4, State::PageIn), (1, State::Running), (0, State::System)]);

        for call in ["NtGdiDdDDICreateAllocation", "NtGdiDdDDILock2", "NtAllocateVirtualMemory", "NtMapViewOfSection"] {
            assert!(tells(State::Running, Some(call)) && tells(State::System, Some(call)), "{call}");
        }
        for call in [None, Some("NtDeviceIoControlFile"), Some("NtWaitForSingleObject"), Some("NtDelayExecution")] {
            assert!(!tells(State::Running, call) && !tells(State::System, call), "{call:?}");
            assert!(tells(State::KernelLock, call) && tells(State::PageIn, call), "{call:?}");
        }
    }

    #[test]
    fn a_thread_that_stands_where_it_stood_is_one_line_to_its_last_time() {
        let at = |at_us, who, frames: &[u64]| Stood {
            at_us,
            took_us: 0,
            who,
            state: State::System,
            noted: None,
            frames: frames.to_vec(),
        };
        let (a, b) = (Who::Role(2), Who::Thread(77));
        let all = [at(30, a, &[1, 2]), at(31, b, &[1, 2]), at(50, a, &[1, 2]), at(51, b, &[3, 2]), at(200, a, &[1, 2])];
        let told: Vec<_> = merged(&all).into_iter().map(|(s, until)| (s.who, s.at_us, until)).collect();
        assert_eq!(told, [(a, 30, 200), (b, 31, 31), (b, 51, 51)]);
    }
}
