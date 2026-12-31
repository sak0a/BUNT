//! Where every thread is: `JAXE_STACKS=<seconds>[,<seconds>...]` prints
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

use crate::crash::{MAX_FRAMES, locate, unwind_into};

/// Reads `JAXE_STACKS` and, if set, starts a thread that prints every
/// thread's stack at each listed time (seconds from now).
pub fn dump_stacks_on_schedule() {
    let Ok(list) = std::env::var("JAXE_STACKS") else {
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
/// only while its context is read and unwound into a buffer allocated
/// beforehand (it may hold the heap lock).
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
    eprintln!("jaxe: stacks of {} threads", ids.len());
    let lock = hook_patch_lock(process);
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
        let Some((frames, (priority, base))) = between_patches(lock, 2000, || frames_of(thread))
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

/// The thread's frames and its current and base scheduling priority (0-31).
fn frames_of(thread: HANDLE) -> (Vec<u64>, (i32, i32)) {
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
    if status != 0 || info.teb.is_null() {
        return (frames, (0, 0));
    }
    // SAFETY: zeroed is a valid CONTEXT.
    let mut context = Aligned(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_FULL_AMD64;
    // SAFETY: suspends, reads and resumes a thread that is not this one;
    // nothing between suspend and resume allocates or takes a lock the
    // thread could hold besides that of the lookup of unwind data.
    unsafe {
        if SuspendThread(thread) == u32::MAX {
            return (frames, (info.priority, info.base_priority));
        }
        // Its registers given, the thread is held and lives. Before that it
        // could end and take its TEB with it, so the TEB is read here, and by
        // the system, which refuses memory that is gone. Its NT_TIB holds the
        // stack base at +8 and the stack limit at +0x10.
        let mut stack = [0usize; 2];
        if GetThreadContext(thread, &mut context.0) != 0
            && ReadProcessMemory(
                GetCurrentProcess(),
                info.teb.add(1).cast(),
                stack.as_mut_ptr().cast(),
                size_of_val(&stack),
                std::ptr::null_mut(),
            ) != 0
        {
            let [high, low] = stack;
            unwind_into(&context.0, low, high, &mut frames);
        }
        ResumeThread(thread);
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
            found += usize::from(!frames_of(handle).0.is_empty());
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
