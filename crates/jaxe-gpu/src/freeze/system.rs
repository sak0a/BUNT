//! What Windows says of this process while a frame is long under way.
//!
//! A frame thread's state, what it waits for and its processor time come of
//! a question about that thread ([`Kept`]), some microseconds. The process's
//! other threads and the pages read from the disk for it come only with every
//! process of the PC ([`Asker`]): milliseconds, and more on a busy one, on the
//! thread that asks and on no other, so that is asked now and then.

use super::judge::State;
use windows_sys::Win32::Foundation::HANDLE;

/// One thread of this process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Thread {
    pub id: u32,
    /// Kernel and user time, in 100 ns.
    pub cpu: u64,
    pub state: State,
    /// `KWAIT_REASON` as it stands there, also of a thread that does not wait now.
    pub reason: u32,
    /// How often it has been put on a processor: the same number is the same wait.
    pub switches: u32,
}

/// This process at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Process {
    /// Page faults that read the disk, since its start (it wraps).
    pub hard_faults: u32,
    /// All page faults, since its start (it wraps).
    pub faults: u32,
    pub threads: Vec<Thread>,
}

// `SYSTEM_PROCESS_INFORMATION` and `SYSTEM_THREAD_INFORMATION` on x64. The
// first has carried the count of hard faults since Windows 7.
const PROCESS: usize = 0x100;
const THREAD: usize = 0x50;

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().unwrap()))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().unwrap()))
}

/// The `SYSTEM_THREAD_INFORMATION` at `at`.
fn thread(bytes: &[u8], at: usize) -> Option<Thread> {
    Some(Thread {
        cpu: u64_at(bytes, at)?.wrapping_add(u64_at(bytes, at + 8)?),
        id: u64_at(bytes, at + 0x30)? as u32,
        state: State::of(u32_at(bytes, at + 0x44)?, u32_at(bytes, at + 0x48)?),
        reason: u32_at(bytes, at + 0x48)?,
        switches: u32_at(bytes, at + 0x40)?,
    })
}

/// The entry of `pid` in what the system answered.
fn parse(bytes: &[u8], pid: usize) -> Option<Process> {
    let (u32_at, u64_at) = (|at| u32_at(bytes, at), |at| u64_at(bytes, at));
    let mut at = 0;
    loop {
        if u64_at(at + 0x50)? as usize == pid {
            let count = u32_at(at + 4)? as usize;
            let threads = (0..count)
                .map_while(|i| thread(bytes, at + PROCESS + i * THREAD))
                .collect();
            return Some(Process {
                hard_faults: u32_at(at + 0x10)?,
                faults: u32_at(at + 0x80)?,
                threads,
            });
        }
        let next = u32_at(at)? as usize;
        if next == 0 {
            return None;
        }
        at += next;
    }
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQuerySystemInformation(
        class: u32,
        out: *mut std::ffi::c_void,
        len: u32,
        needed: *mut u32,
    ) -> i32;
    fn NtQueryInformationThread(
        thread: HANDLE,
        class: i32,
        out: *mut std::ffi::c_void,
        len: u32,
        needed: *mut u32,
    ) -> i32;
}

/// A thread of this process, open to be asked about.
pub(super) struct Kept {
    id: u32,
    handle: HANDLE,
}

// SAFETY: a handle to a thread serves whichever thread has it.
unsafe impl Send for Kept {}

impl Kept {
    pub(super) fn open(id: u32) -> Option<Self> {
        use windows_sys::Win32::System::Threading::{OpenThread, THREAD_QUERY_INFORMATION};
        if id == 0 {
            return None;
        }
        // SAFETY: opens a thread; closed on drop.
        let handle = unsafe { OpenThread(THREAD_QUERY_INFORMATION, 0, id) };
        (!handle.is_null()).then_some(Self { id, handle })
    }

    /// `ThreadSystemThreadInformation`: the thread's own record. `None` where
    /// the system has no such question or the thread is gone.
    pub(super) fn now(&self) -> Option<Thread> {
        const SYSTEM_THREAD_INFORMATION: i32 = 40;
        let mut record = [0u64; THREAD / 8];
        // SAFETY: writes at most the length given into our own record.
        let status = unsafe {
            NtQueryInformationThread(
                self.handle,
                SYSTEM_THREAD_INFORMATION,
                record.as_mut_ptr().cast(),
                THREAD as u32,
                std::ptr::null_mut(),
            )
        };
        let bytes: Vec<u8> = record.iter().flat_map(|w| w.to_le_bytes()).collect();
        thread(&bytes, 0).filter(|t| status >= 0 && t.id == self.id)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        // SAFETY: opened in [`Kept::open`].
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.handle) };
    }
}

/// Asks, with the memory for the answer kept between questions.
#[derive(Default)]
pub(super) struct Asker {
    answer: Vec<u64>,
}

impl Asker {
    pub(super) fn process(&mut self) -> Option<Process> {
        const SYSTEM_PROCESS_INFORMATION: u32 = 5;
        const LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
        if self.answer.is_empty() {
            self.answer.resize((1 << 20) / 8, 0);
        }
        // More threads can start between two tries.
        for _ in 0..4 {
            let len = self.answer.len() * 8;
            let mut needed = 0;
            // SAFETY: writes at most `len` bytes into our own buffer.
            let status = unsafe {
                NtQuerySystemInformation(
                    SYSTEM_PROCESS_INFORMATION,
                    self.answer.as_mut_ptr().cast(),
                    len as u32,
                    &mut needed,
                )
            };
            if status >= 0 {
                // SAFETY: initialised memory of ours, read as bytes.
                let bytes = unsafe { std::slice::from_raw_parts(self.answer.as_ptr().cast(), len) };
                return parse(bytes, std::process::id() as usize);
            }
            if status != LENGTH_MISMATCH || len >= 64 << 20 {
                return None;
            }
            let more = (needed as usize + (256 << 10)).max(len * 2);
            self.answer.resize(more.div_ceil(8), 0);
        }
        None
    }
}

/// Page faults of this process since its start, and the pages the whole PC has read back from the
/// disk (both wrap). Some microseconds: a fault that reads nothing is among the first.
pub(super) fn faults() -> Option<[u32; 2]> {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut own = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of_val(&own) as u32;
    // SAFETY: the sized local output is alive for the call.
    if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut own, size) } == 0 {
        return None;
    }
    // `SYSTEM_PERFORMANCE_INFORMATION`: its `PageReadCount` is at 80. It has grown at its end.
    const SYSTEM_PERFORMANCE_INFORMATION: u32 = 2;
    const PAGES_READ: usize = 80;
    let mut all = [0u64; 64];
    // SAFETY: writes at most so many bytes into our own buffer.
    let status = unsafe {
        let len = size_of_val(&all) as u32;
        NtQuerySystemInformation(SYSTEM_PERFORMANCE_INFORMATION, all.as_mut_ptr().cast(), len, std::ptr::null_mut())
    };
    let bytes: [u8; 8] = all[PAGES_READ / 8].to_le_bytes();
    let read = if status >= 0 { u32_at(&bytes, PAGES_READ % 8)? } else { 0 };
    Some([own.PageFaultCount, read])
}

/// The PC's memory, in MiB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Memory {
    pub commit: u64,
    pub commit_limit: u64,
    pub available: u64,
}

pub(super) fn memory() -> Option<Memory> {
    use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    let mut info = PERFORMANCE_INFORMATION::default();
    let size = size_of_val(&info) as u32;
    // SAFETY: the sized local output is alive for the call.
    if unsafe { GetPerformanceInfo(&mut info, size) } == 0 {
        return None;
    }
    let mib = |pages: usize| (pages as u64).saturating_mul(info.PageSize as u64) >> 20;
    Some(Memory {
        commit: mib(info.CommitTotal),
        commit_limit: mib(info.CommitLimit),
        available: mib(info.PhysicalAvailable),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(next: u32, pid: u64, hard: u32, threads: &[(u32, u64, u32, u32)]) -> Vec<u8> {
        let mut e = vec![0u8; PROCESS + threads.len() * THREAD];
        e[0..4].copy_from_slice(&next.to_le_bytes());
        e[4..8].copy_from_slice(&(threads.len() as u32).to_le_bytes());
        e[0x10..0x14].copy_from_slice(&hard.to_le_bytes());
        e[0x50..0x58].copy_from_slice(&pid.to_le_bytes());
        e[0x80..0x84].copy_from_slice(&(hard + 7).to_le_bytes());
        for (i, &(id, cpu, state, reason)) in threads.iter().enumerate() {
            let t = PROCESS + i * THREAD;
            e[t..t + 8].copy_from_slice(&cpu.to_le_bytes());
            e[t + 8..t + 16].copy_from_slice(&1u64.to_le_bytes());
            e[t + 0x30..t + 0x38].copy_from_slice(&u64::from(id).to_le_bytes());
            e[t + 0x40..t + 0x44].copy_from_slice(&(id * 10).to_le_bytes());
            e[t + 0x44..t + 0x48].copy_from_slice(&state.to_le_bytes());
            e[t + 0x48..t + 0x4c].copy_from_slice(&reason.to_le_bytes());
        }
        e
    }

    #[test]
    fn our_entry_is_found_among_others_and_a_short_answer_ends_it() {
        let other = entry((PROCESS + THREAD) as u32, 4, 999, &[(1, 5, 2, 0)]);
        let ours = entry(0, 77, 31, &[(8, 100, 2, 0), (9, 40, 5, 9), (10, 0, 5, 37)]);
        let all = [other, ours].concat();
        let found = parse(&all, 77).unwrap();
        assert_eq!((found.hard_faults, found.faults), (31, 38));
        assert_eq!(
            found.threads,
            [
                Thread { id: 8, cpu: 101, state: State::Running, reason: 0, switches: 80 },
                Thread { id: 9, cpu: 41, state: State::PageIn, reason: 9, switches: 90 },
                Thread { id: 10, cpu: 1, state: State::Waiting, reason: 37, switches: 100 },
            ]
        );
        assert_eq!(parse(&all, 78), None);
        // The last thread is cut off: the whole ones stay.
        assert_eq!(parse(&all[..all.len() - 8], 77).unwrap().threads.len(), 2);
        assert_eq!(parse(&all[..40], 77), None);
        assert_eq!(parse(&[], 77), None);
    }

    #[test]
    fn the_system_answers_for_this_process() {
        let mut asker = Asker::default();
        let now = asker.process().expect("SystemProcessInformation");
        // SAFETY: a plain query.
        let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        assert!(now.threads.iter().any(|t| t.id == me), "{now:?}");
        assert!(memory().is_some_and(|m| m.commit > 0 && m.commit_limit >= m.commit));
        // Pages touched for the first time are faults, but none that reads the disk.
        let before = faults().expect("this process's faults");
        let touched = vec![1u8; 4 << 20];
        let [more, _] = faults().map(|now| [now[0].wrapping_sub(before[0]), now[1]]).unwrap();
        assert!(touched[4096] == 1 && (more >= 256 || crate::host::on_wine()), "{more}");
        // Wine has not the question about one thread. An answer is its own.
        assert!(Kept::open(0).is_none());
        let one = Kept::open(me).expect("our own thread").now();
        assert!(one.is_none_or(|t| t.id == me && t.state == State::Running), "{one:?}");
    }
}
