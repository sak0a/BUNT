//! Where a frame thread stands in the middle of a freeze.
//!
//! The thread is suspended only while its registers are read and the live
//! part of its stack is copied into memory allocated before: no lock, no
//! allocation and no unwinding meanwhile, so nothing it holds can hold us.
//! The copy is unwound afterwards. The way is LNX-xsp's (its `stallstacks`,
//! 2b400ff, GPL-3.0-or-later).
//!
//! A thread can end at any moment, and its memory goes with it. So nothing
//! of it is read before it is held (its registers were given: a thread that
//! is ending gives none), and what is read is asked of the system
//! ([`read`]), which refuses memory that is gone where a load would fault.

use std::ffi::c_void;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, ReadProcessMemory, RtlLookupFunctionEntry,
    RtlVirtualUnwind, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
    THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// Frames told, from the innermost.
const FRAMES: usize = 16;
/// The most of a stack that is copied, and zeroes after it. A stack in use
/// for more is not unwound: cut off, a frame could lead past the copy. The
/// copy keeps the stack's alignment.
const COPY: usize = 256 << 10;
const SLACK: usize = 16 << 10;

/// `CONTEXT` is read and written with 16-byte aligned instructions.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryInformationThread(
        thread: HANDLE,
        class: i32,
        out: *mut c_void,
        len: u32,
        needed: *mut u32,
    ) -> i32;
}

pub(super) struct Stacks {
    copy: Vec<u128>,
    /// Frames read at the most.
    most: usize,
}

/// `len` bytes at `from` of this process, of memory that `thread` may take
/// with it when it ends: false, and nothing read, where they are not there.
///
/// # Safety
/// `to` has room for `len` bytes.
unsafe fn read(thread: HANDLE, from: u64, to: *mut u8, len: usize) -> bool {
    #[cfg(test)]
    tests::reads(thread);
    #[cfg(not(test))]
    let _ = thread;
    // SAFETY: the caller's.
    unsafe { copy_from(from, to, len) }
}

/// # Safety
/// `to` has room for `len` bytes.
unsafe fn copy_from(from: u64, to: *mut u8, len: usize) -> bool {
    let mut done = 0;
    // SAFETY: the caller's room; the system checks `from`.
    let read = unsafe {
        ReadProcessMemory(GetCurrentProcess(), from as *const c_void, to.cast(), len, &mut done)
    };
    read != 0 && done == len
}

/// Where in the buffer the copy of a stack from `rsp` begins.
fn offset(rsp: u64) -> usize {
    (rsp % 16) as usize
}

impl Stacks {
    pub(super) fn new() -> Self {
        Self::deep(FRAMES)
    }

    /// One that tells `most` frames.
    pub(super) fn deep(most: usize) -> Self {
        Self {
            copy: vec![0; (COPY + SLACK) / 16 + 1],
            most,
        }
    }

    /// The frames of `thread` of this process, innermost first; empty if it
    /// is gone or is the caller.
    pub(super) fn of(&mut self, thread: u32) -> Vec<u64> {
        // SAFETY: a plain query.
        if thread == 0 || thread == unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() } {
            return Vec::new();
        }
        // SAFETY: a thread of this process; closed below.
        let handle = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                thread,
            )
        };
        if handle.is_null() {
            return Vec::new();
        }
        let frames = self.capture(handle);
        // SAFETY: opened above.
        unsafe { CloseHandle(handle) };
        frames
    }

    fn capture(&mut self, thread: HANDLE) -> Vec<u64> {
        // `THREAD_BASIC_INFORMATION`: its second word is where the TEB is.
        let mut info = [0usize; 6];
        // SAFETY: class 0 writes those 48 bytes.
        let status = unsafe {
            NtQueryInformationThread(
                thread,
                0,
                info.as_mut_ptr().cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        // (Its fourth is the process's: the number of a thread that ended can be another
        // program's by now, and that one is not ours to stop.)
        if status < 0 || info[1] == 0 || info[2] != std::process::id() as usize {
            return Vec::new();
        }
        // SAFETY: zeroed is a valid CONTEXT.
        let mut context = Aligned(unsafe { std::mem::zeroed() });
        context.0.ContextFlags = CONTEXT_FULL_AMD64;
        let mut copied = 0;
        // SAFETY: suspends, reads and resumes a thread that is not this one.
        let given = unsafe {
            if SuspendThread(thread) == u32::MAX {
                return Vec::new();
            }
            let given = GetThreadContext(thread, &mut context.0) != 0;
            // The TEB begins with the thread's NT_TIB: the stack's base at
            // +8 and its limit at +0x10.
            let mut stack = [0u64; 2];
            if given && read(thread, info[1] as u64 + 8, stack.as_mut_ptr().cast(), 16) {
                let (rsp, [high, low]) = (context.0.Rsp, stack);
                let used = high.saturating_sub(rsp) as usize;
                if rsp % 8 == 0
                    && (low..high).contains(&rsp)
                    && used <= COPY
                    && read(thread, rsp, self.copy.as_mut_ptr().cast::<u8>().add(offset(rsp)), used)
                {
                    copied = used;
                }
            }
            // A thread on its way out takes the suspension and ends all the
            // same, and its stack may be another's by now. It takes no second
            // one, and once it is on that way it stays there: what was read
            // while it was not held is never used.
            let before = SuspendThread(thread);
            if before != u32::MAX {
                ResumeThread(thread);
            }
            ResumeThread(thread);
            given && before != u32::MAX && before != 0
        };
        if !given {
            return Vec::new();
        }
        let end = offset(context.0.Rsp) + copied;
        // SAFETY: inside our own buffer, which is `COPY + SLACK + 16` long.
        unsafe {
            std::ptr::write_bytes(self.copy.as_mut_ptr().cast::<u8>().add(end), 0, SLACK);
        }
        self.unwind(context, copied)
    }

    /// Unwinds the copy as if it were the stack: a register that points into
    /// the stack is made to point into the copy.
    fn unwind(&self, mut context: Aligned, copied: usize) -> Vec<u64> {
        let c = &mut context.0;
        let (from, to) = (c.Rsp, self.copy.as_ptr() as u64 + offset(c.Rsp) as u64);
        let end = to + copied as u64;
        let mut frames = vec![c.Rip];
        if copied == 0 {
            return frames;
        }
        let relocate = |c: &mut CONTEXT| {
            for r in [
                &mut c.Rsp, &mut c.Rbp, &mut c.Rbx, &mut c.Rsi, &mut c.Rdi, &mut c.R12,
                &mut c.R13, &mut c.R14, &mut c.R15,
            ] {
                if *r >= from && *r < from + copied as u64 {
                    *r = *r - from + to;
                }
            }
        };
        relocate(c);
        while frames.len() < self.most {
            if c.Rsp < to || c.Rsp + 8 > end {
                break;
            }
            let mut image = 0;
            // SAFETY: looks up the entry that covers `Rip`, if there is one.
            let entry = unsafe { RtlLookupFunctionEntry(c.Rip, &mut image, std::ptr::null_mut()) };
            if entry.is_null() {
                // A leaf: its return address is on top.
                // SAFETY: `Rsp` is inside the copy.
                c.Rip = unsafe { (c.Rsp as *const u64).read_unaligned() };
                c.Rsp += 8;
            } else {
                let (mut data, mut frame) = (std::ptr::null_mut(), 0);
                // SAFETY: `entry` belongs to `image`. The context is ours,
                // and what it reads of the stack is in the copy.
                unsafe {
                    RtlVirtualUnwind(
                        UNW_FLAG_NHANDLER,
                        image,
                        c.Rip,
                        entry,
                        &mut *c,
                        &mut data,
                        &mut frame,
                        std::ptr::null_mut(),
                    )
                };
            }
            relocate(c);
            if c.Rip == 0 {
                break;
            }
            frames.push(c.Rip);
        }
        frames
    }
}

/// The bytes of one call into the kernel in the libraries that are made of them.
const STUB: u64 = 0x20;

/// The call into the kernel that `address` is in, by the name the library gives it: that of
/// `ntdll` or `win32u` whose few instructions hold it. A thread in the kernel stands there. The
/// graphics kernel's are `NtGdiDdDDI...` with the name of the `D3DKMT` function.
pub(super) fn call(address: u64) -> Option<&'static str> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    [windows_sys::w!("win32u.dll"), windows_sys::w!("ntdll.dll")].into_iter().find_map(|library| {
        // SAFETY: a NUL-terminated name. Both are Windows' own and stay loaded.
        let base = unsafe { GetModuleHandleW(library) };
        if base.is_null() || address < base as u64 {
            return None;
        }
        // SAFETY: the start of a library that stays.
        unsafe { exported(base.cast(), u32::try_from(address - base as u64).ok()?) }
    })
}

/// The export of the library at `base` that begins at `at` or less than [`STUB`] before it.
///
/// # Safety
/// `base` is where a 64-bit library is loaded that stays loaded.
unsafe fn exported(base: *const u8, at: u32) -> Option<&'static str> {
    // SAFETY: the caller's; what is read is the image's headers and its table of exports, as the
    // loader reads them.
    unsafe {
        let word = |at: u32| base.add(at as usize).cast::<u32>().read_unaligned();
        let optional = word(0x3c) + 0x18;
        let (size, table) = (word(optional + 56), word(optional + 112));
        if at >= size || table == 0 {
            return None;
        }
        let [names, addresses, name_table, ordinals] = [0x18, 0x1c, 0x20, 0x24].map(|n| word(table + n));
        let mut best: Option<(u32, &'static str)> = None;
        for i in 0..names {
            let ordinal = base.add(ordinals as usize).cast::<u16>().add(i as usize).read_unaligned();
            let begins = word(addresses + u32::from(ordinal) * 4);
            let far = at.wrapping_sub(begins);
            if u64::from(far) >= STUB || best.is_some_and(|(b, _)| b < far) {
                continue;
            }
            let name = base.add(word(name_table + i * 4) as usize);
            let name = std::ffi::CStr::from_ptr(name.cast()).to_str().ok()?;
            // (`ntdll` has each by two names, and only calls are asked for.)
            if name.starts_with("Nt") {
                best = Some((far, name));
            }
        }
        best.map(|(_, name)| name)
    }
}

/// `module+offset`, by the module's file name alone, or the bare address.
pub(super) fn place(address: u64) -> String {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let mut path = [0u16; 512];
    // SAFETY: looks up the module that holds `address`, with no reference
    // taken, and its name into a buffer of the length given.
    let len = unsafe {
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        ) == 0
        {
            return format!("{address:#x}");
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    let path = String::from_utf16_lossy(&path[..len.min(path.len())]);
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    format!("{name}+{:#x}", address - module as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    thread_local! {
        /// Reads of other threads' memory by this one, and those made while
        /// the other was not held.
        static READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static LOOSE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    pub(super) fn reads(thread: HANDLE) {
        // SAFETY: one more suspension, taken back at once. It says how many
        // there were.
        let before = unsafe {
            let before = SuspendThread(thread);
            if before != u32::MAX {
                ResumeThread(thread);
            }
            before
        };
        READS.set(READS.get() + 1);
        if before == 0 || before == u32::MAX {
            LOOSE.set(LOOSE.get() + 1);
        }
    }

    /// Threads that end all the time, each looked at from its first moment to
    /// after its last: the process lives, and nothing is told of memory that
    /// was read of a thread that was not held.
    #[test]
    fn threads_that_end_while_they_are_looked_at_do_no_harm() {
        let at = AtomicU32::new(0);
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (mut looks, mut found, mut told) = (0u32, 0u32, 0u32);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    while !stop.load(SeqCst) {
                        let _ = std::thread::Builder::new().spawn(|| ()).map(|t| {
                            use std::os::windows::io::AsRawHandle;
                            // SAFETY: a thread of ours, not yet joined.
                            let id = unsafe {
                                windows_sys::Win32::System::Threading::GetThreadId(t.as_raw_handle())
                            };
                            at.store(id, SeqCst);
                            t.join()
                        });
                    }
                });
            }
            let mut stacks = Stacks::new();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
            while std::time::Instant::now() < until {
                looks += 1;
                let loose = LOOSE.get();
                if !stacks.of(at.load(SeqCst)).is_empty() {
                    found += 1;
                    told += LOOSE.get() - loose;
                }
            }
            stop.store(true, SeqCst);
        });
        println!(
            "{looks} looks, {found} with frames, {} reads, {} loose, {told} of them told",
            READS.get(),
            LOOSE.get()
        );
        assert!(looks > 100 && found > 0, "{looks} looks, {found} with frames");
        assert_eq!(told, 0, "memory of a thread that ran on");
    }

    /// Memory that is gone does not end the process that asks for it, as a
    /// load of it would. (Windows refuses it. Wine reads it through the
    /// kernel and gives zeroes.)
    #[test]
    fn memory_that_went_with_its_thread_is_no_fault() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_DECOMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        // SAFETY: a page of ours, read while it is there and after it.
        unsafe {
            let page = VirtualAlloc(
                std::ptr::null(),
                4096,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            );
            page.cast::<u64>().write(7);
            let mut word = 0u64;
            let there = |to: &mut u64| {
                copy_from(page as u64, (to as *mut u64).cast::<u8>(), 8)
            };
            assert!(there(&mut word) && word == 7);
            // (Its addresses stay ours, so that no other test gets them.)
            assert_ne!(VirtualFree(page, 4096, MEM_DECOMMIT), 0);
            assert!(!there(&mut word) || word == 0, "{word}");
        }
    }

    #[inline(never)]
    fn stands_here(at: &AtomicU32, go: &std::sync::atomic::AtomicBool) {
        // SAFETY: a plain query.
        at.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, SeqCst);
        while !go.load(SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn a_waiting_thread_is_found_in_its_function_and_goes_on() {
        use std::sync::atomic::AtomicBool;
        let (at, go) = (AtomicU32::new(0), AtomicBool::new(false));
        std::thread::scope(|s| {
            let worker = s.spawn(|| stands_here(&at, &go));
            while at.load(SeqCst) == 0 {
                std::thread::yield_now();
            }
            let mut stacks = Stacks::new();
            let start = stands_here as *const () as u64;
            // Between two sleeps its innermost frames differ.
            let found = (0..50).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(2));
                stacks.of(at.load(SeqCst)).iter().any(|pc| (start..start + 0x400).contains(pc))
            });
            go.store(true, SeqCst);
            worker.join().unwrap();
            assert!(found, "no frame of the function it stands in");
        });
        assert!(Stacks::new().of(0).is_empty());
        // SAFETY: a plain query.
        let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        assert!(Stacks::new().of(me).is_empty());
    }

    #[test]
    fn a_call_into_the_kernel_has_its_name() {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let found = |library, name: &std::ffi::CStr| {
            // SAFETY: plain lookups by NUL-terminated names.
            unsafe { Some(GetProcAddress(GetModuleHandleW(library), name.as_ptr().cast())? as u64) }
        };
        let ntdll = windows_sys::w!("ntdll.dll");
        for name in [c"NtClose", c"NtDelayExecution", c"NtAllocateVirtualMemory"] {
            let at = found(ntdll, name).expect("a call of every Windows");
            // Where the kernel gives back to: behind the instruction that enters it.
            for inside in [at, at + 0x14] {
                assert_eq!(call(inside), Some(name.to_str().unwrap()));
            }
            assert_ne!(call(at + STUB), Some(name.to_str().unwrap()));
        }
        // The graphics kernel's, where the library is loaded and has them.
        if let Some(at) = found(windows_sys::w!("win32u.dll"), c"NtGdiDdDDIEscape") {
            assert_eq!(call(at + 0x14), Some("NtGdiDdDDIEscape"));
        }
        // No other function of the library, and no other library.
        let library = found(ntdll, c"RtlLookupFunctionEntry").unwrap();
        assert_eq!(call(library), None);
        assert_eq!((call(stands_here as *const () as u64), call(0x10), call(u64::MAX)), (None, None, None));
    }

    #[test]
    fn a_place_names_the_file_without_its_folder() {
        let here = place(stands_here as *const () as u64);
        assert!(here.contains("+0x") && !here.contains(['\\', '/', ':']), "{here}");
        assert_eq!(place(0x10), "0x10");
    }
}
