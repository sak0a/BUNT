//! Where every thread is: `BUNT_STACKS=<seconds>[,<seconds>...]` prints
//! each thread's unwound stack as `module+rva` that many seconds after
//! [`dump_stacks_on_schedule`], to find what a title waits on.

use std::ffi::c_void;

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationThread, ThreadBasicInformation, ThreadQuerySetWin32StartAddress,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, ReadProcessMemory,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription,
    OpenThread, ReleaseMutex, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
    THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME, WaitForSingleObject,
};

use crate::crash::{MAX_FRAMES, locate, unwind_by};

/// Reads `BUNT_STACKS` and, if set, starts a thread that prints every
/// thread's stack at each listed time (seconds from now).
pub fn dump_stacks_on_schedule() {
    let Ok(list) = std::env::var("BUNT_STACKS") else {
        return;
    };
    let mut times: Vec<f64> = list
        .split(',')
        .filter_map(|t| t.trim().parse().ok())
        .collect();
    times.sort_by(f64::total_cmp);
    let start = std::time::Instant::now();
    std::thread::spawn(move || {
        for t in times {
            let at = std::time::Duration::from_secs_f64(t.max(0.0));
            std::thread::sleep(at.saturating_sub(start.elapsed()));
            dump_stacks();
        }
    });
}

/// `THREAD_BASIC_INFORMATION` (ntddk).
#[repr(C)]
struct BasicInfo {
    exit_status: i32,
    teb: *const usize,
    client_id: [usize; 2],
    affinity: usize,
    priority: i32,
    base_priority: i32,
}

/// `GetThreadContext` wants a 16-byte aligned context.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// The mutex VISE's hook patches hold while they keep every other thread
/// suspended (its `thread_suspend.cpp`). Null when it can't be made.
fn hook_patch_lock(process: u32) -> HANDLE {
    let name: Vec<u16> = format!("Local\\VISE.HookPatch.{process:08X}\0")
        .encode_utf16()
        .collect();
    // SAFETY: a terminated name; the caller closes the handle.
    unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) }
}

/// Runs `f` while no hook patch has threads suspended; `None` when one still
/// has after `wait_ms`. Suspending the patching thread itself would leave
/// every thread suspended for good.
fn between_patches<R>(lock: HANDLE, wait_ms: u32, f: impl FnOnce() -> R) -> Option<R> {
    if lock.is_null() {
        return Some(f());
    }
    // SAFETY: an open mutex, released below by the thread that took it.
    if !matches!(
        unsafe { WaitForSingleObject(lock, wait_ms) },
        WAIT_OBJECT_0 | WAIT_ABANDONED
    ) {
        return None;
    }
    let result = f();
    // SAFETY: as above.
    unsafe { ReleaseMutex(lock) };
    Some(result)
}

/// Prints every other thread's stack to stderr. Each thread is suspended
/// only while its registers are read and its stack is copied ([`stood`]).
pub fn dump_stacks() {
    // SAFETY: plain queries and a snapshot of this process's threads.
    let (me, process, snapshot) = unsafe {
        (
            GetCurrentThreadId(),
            GetCurrentProcessId(),
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0),
        )
    };
    if snapshot == INVALID_HANDLE_VALUE {
        return;
    }
    let mut ids = Vec::new();
    // SAFETY: zeroed is a valid THREADENTRY32; its size is set before use.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    // SAFETY: `snapshot` is open; `entry` is sized.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == process && entry.th32ThreadID != me {
            ids.push(entry.th32ThreadID);
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
    }
    // SAFETY: we opened it.
    unsafe { CloseHandle(snapshot) };
    eprintln!("bunt: stacks of {} threads", ids.len());
    let lock = hook_patch_lock(process);
    let mut copy = vec![0u64; COPY / 8];
    for id in ids {
        // SAFETY: opens a thread of our own process.
        let thread = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                id,
            )
        };
        if thread.is_null() {
            continue;
        }
        let Some((frames, (priority, base))) = between_patches(lock, 2000, || frames_of(thread, &mut copy))
        else {
            eprintln!("  a hook patch keeps the threads suspended; no more stacks");
            // SAFETY: we opened it.
            unsafe { CloseHandle(thread) };
            break;
        };
        eprintln!(
            "  thread {id} \"{}\" start {} priority {priority} (base {base})",
            name_of(thread),
            locate(start_of(thread))
        );
        for (i, pc) in frames.into_iter().enumerate() {
            eprintln!("    #{i:<2} {}", locate(pc as usize));
        }
        // SAFETY: we opened it.
        unsafe { CloseHandle(thread) };
    }
    if !lock.is_null() {
        // SAFETY: we made it.
        unsafe { CloseHandle(lock) };
    }
}

/// The most of a stack that is copied, from where it is in use up. Of a
/// longer one the callers in the copy are told.
const COPY: usize = 256 << 10;

/// Where a thread stands: its registers, and how much of its stack is in the
/// copy.
struct Stood {
    context: Aligned,
    copied: usize,
}

/// Holds `thread` while its registers are read and its stack is copied, and
/// no longer: nothing is looked up, nothing taken from the heap and no lock
/// asked for meanwhile, as the thread may own any of them. The system reads,
/// and it refuses memory that is gone. None: the thread is ending.
fn stood(thread: HANDLE, teb: *const usize, copy: &mut [u64]) -> Option<Stood> {
    // SAFETY: zeroed is a valid CONTEXT.
    let mut context = Aligned(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_FULL_AMD64;
    let room = size_of_val(copy);
    // SAFETY: suspends, reads and resumes a thread that is not this one; what
    // is read goes into memory of the sizes given.
    unsafe {
        let read = |from: *const c_void, to: *mut c_void, len: usize| {
            ReadProcessMemory(GetCurrentProcess(), from, to, len, std::ptr::null_mut()) != 0
        };
        if SuspendThread(thread) == u32::MAX {
            return None;
        }
        let given = GetThreadContext(thread, &mut context.0) != 0;
        // The TEB's NT_TIB holds the stack base at +8 and the limit at +0x10.
        let mut stack = [0usize; 2];
        let mut copied = 0;
        if given && read(teb.wrapping_add(1).cast(), (&raw mut stack).cast(), size_of_val(&stack)) {
            let ([high, low], rsp) = (stack, context.0.Rsp as usize);
            if (low..high).contains(&rsp) {
                let used = (high - rsp).min(room);
                if read(rsp as *const c_void, copy.as_mut_ptr().cast(), used) {
                    copied = used;
                }
            }
        }
        // A thread on its way out takes the hold and ends all the same, and
        // its stack may be another's by now. It takes no second hold, and
        // nothing that was read of it counts.
        let before = SuspendThread(thread);
        if before != u32::MAX {
            ResumeThread(thread);
        }
        ResumeThread(thread);
        (given && before != u32::MAX && before != 0).then_some(Stood { context, copied })
    }
}

/// The thread's frames and its current and base scheduling priority (0-31).
/// `copy` takes its stack.
fn frames_of(thread: HANDLE, copy: &mut [u64]) -> (Vec<u64>, (i32, i32)) {
    let mut frames = Vec::with_capacity(MAX_FRAMES);
    let mut info: BasicInfo = BasicInfo {
        exit_status: 0,
        teb: std::ptr::null(),
        client_id: [0; 2],
        affinity: 0,
        priority: 0,
        base_priority: 0,
    };
    // SAFETY: writes `info`, whose layout and size are the system's.
    let status = unsafe {
        NtQueryInformationThread(
            thread,
            ThreadBasicInformation,
            (&raw mut info).cast(),
            size_of::<BasicInfo>() as u32,
            std::ptr::null_mut(),
        )
    };
    // (The number of a thread that ended can be another program's by now, and
    // that one is not ours to hold.)
    if status != 0 || info.teb.is_null() || info.client_id[0] != std::process::id() as usize {
        return (frames, (0, 0));
    }
    if let Some(Stood { context, copied }) = stood(thread, info.teb, copy) {
        // The thread runs on. Each word is asked for by where it was.
        let from = context.0.Rsp;
        let word = |at: u64| {
            let into = usize::try_from(at.checked_sub(from)?).ok()?;
            // SAFETY: the eight bytes are inside the copy.
            (into <= copied.checked_sub(8)?)
                .then(|| unsafe { copy.as_ptr().cast::<u8>().add(into).cast::<u64>().read_unaligned() })
        };
        unwind_by(&context.0, word, &mut frames);
    }
    (frames, (info.priority, info.base_priority))
}

fn start_of(thread: HANDLE) -> usize {
    let mut start = 0usize;
    // SAFETY: writes one pointer-sized start address.
    unsafe {
        NtQueryInformationThread(
            thread,
            ThreadQuerySetWin32StartAddress,
            (&raw mut start).cast(),
            size_of::<usize>() as u32,
            std::ptr::null_mut(),
        )
    };
    start
}

fn name_of(thread: HANDLE) -> String {
    let mut name = std::ptr::null_mut();
    // SAFETY: the system allocates the string; we free it with LocalFree.
    unsafe {
        if GetThreadDescription(thread, &mut name) < 0 || name.is_null() {
            return String::new();
        }
        let len = (0..).take_while(|&i| *name.add(i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
        LocalFree(name.cast::<c_void>());
        text
    }
}

/// Threads that end all the time do no harm to the dump.
#[cfg(test)]
#[test]
fn threads_that_end_while_they_are_dumped_do_no_harm() {
    use std::os::windows::io::AsRawHandle as _;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut copy = vec![0u64; COPY / 8];
    let mut found = 0;
    while std::time::Instant::now() < until {
        let t = std::thread::spawn(|| ());
        // SAFETY: a thread of this process; closed below.
        let handle = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                windows_sys::Win32::System::Threading::GetThreadId(t.as_raw_handle()),
            )
        };
        if !handle.is_null() {
            found += usize::from(!frames_of(handle, &mut copy).0.is_empty());
            // SAFETY: opened above.
            unsafe { CloseHandle(handle) };
        }
        t.join().unwrap();
    }
    assert!(found > 0);
}

#[test]
fn a_stack_is_read_only_between_hook_patches() {
    // Not this process's own name: a dump in another test may hold that one.
    let lock = hook_patch_lock(u32::MAX);
    assert!(!lock.is_null());
    let shared = lock as usize;
    let (held, holding) = std::sync::mpsc::channel();
    let (done, end) = std::sync::mpsc::channel::<()>();
    let patch = std::thread::spawn(move || {
        between_patches(shared as HANDLE, 2000, || {
            held.send(()).unwrap();
            let _ = end.recv();
        })
    });
    holding.recv().unwrap();
    assert_eq!(between_patches(lock, 50, || ()), None);
    done.send(()).unwrap();
    assert_eq!(patch.join().unwrap(), Some(()));
    assert_eq!(between_patches(lock, 2000, || ()), Some(()));
    // SAFETY: we made it.
    unsafe { CloseHandle(lock) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use std::process::{Command, Stdio};

    fn copy() -> Vec<u64> {
        vec![0; COPY / 8]
    }

    /// A thread that waits below `deep` bytes of its stack, looked at.
    fn waiting(deep: usize, look: impl FnOnce(HANDLE)) {
        #[inline(never)]
        fn down(deep: usize, then: &mut dyn FnMut()) -> usize {
            let room = std::hint::black_box([deep as u8; 4096]);
            if deep > room.len() {
                return down(deep - room.len(), then) + usize::from(room[deep % 4096]);
            }
            then();
            usize::from(room[0])
        }
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        let (ready, started) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .stack_size(4 << 20)
            .spawn(move || {
                down(deep, &mut || {
                    ready.send(()).unwrap();
                    let _ = wait.recv();
                })
            })
            .unwrap();
        started.recv().unwrap();
        look(thread.as_raw_handle());
        drop(stop);
        thread.join().unwrap();
    }

    #[test]
    fn a_waiting_thread_has_frames_and_is_let_go_before_they_are_looked_for() {
        waiting(0, |thread| {
            let mut copy = copy();
            let mut info = [0usize; 6];
            // SAFETY: class 0 writes those 48 bytes; the thread is ours. Its
            // hold is counted by one more, taken back at once.
            unsafe {
                let to = info.as_mut_ptr().cast();
                NtQueryInformationThread(thread, ThreadBasicInformation, to, 48, std::ptr::null_mut());
                let stood = stood(thread, info[1] as *const usize, &mut copy).unwrap();
                assert!(stood.copied > 0);
                assert_eq!(SuspendThread(thread), 0, "it is still held");
                ResumeThread(thread);
            }
            let (frames, _) = frames_of(thread, &mut copy);
            assert!(frames.len() > 3, "{frames:x?}");
        });
    }

    /// The callers next to where it stands are told of a stack that is longer
    /// than the copy.
    #[test]
    fn a_stack_longer_than_the_copy_is_told_from_its_inner_end() {
        for deep in [COPY / 2, 4 * COPY] {
            waiting(deep, |thread| {
                let (frames, _) = frames_of(thread, &mut copy());
                assert_eq!(frames.len(), MAX_FRAMES, "{deep}: {frames:x?}");
            });
        }
    }

    /// The number of a thread that ended can be another program's by now.
    #[test]
    fn a_thread_of_another_program_is_not_looked_at() {
        let mut child = Command::new("cmd")
            .args(["/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // SAFETY: a snapshot of the system's threads, read into a sized entry.
        let thread = unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(snapshot, &mut entry) != 0;
            while more && entry.th32OwnerProcessID != child.id() {
                more = Thread32Next(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            assert!(more, "the child has no thread");
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                entry.th32ThreadID,
            )
        };
        assert!(!thread.is_null());
        let (frames, _) = frames_of(thread, &mut copy());
        // SAFETY: we opened it.
        unsafe { CloseHandle(thread) };
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(frames.is_empty(), "{frames:x?}");
    }
}
