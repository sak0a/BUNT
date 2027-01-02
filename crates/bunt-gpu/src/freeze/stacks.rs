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
//!
//! What the registers and the stack hold may lead anywhere: a frame register
//! of 0 ended the title in three drives of three. So the walk
//! ([`bunt_core::unwind`]) is given the words of the copy and no others, and
//! ends where it leads out of it.

use std::ffi::c_void;

use bunt_core::unwind::{Registers, entry, up};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, ReadProcessMemory,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
    THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// Frames told, from the innermost.
const FRAMES: usize = 16;
/// The most of a stack that is copied. A stack in use for more is not
/// unwound. The copy keeps the stack's alignment.
const COPY: usize = 256 << 10;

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
            copy: vec![0; COPY / 16 + 1],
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
        self.unwind(&context.0, copied)
    }

    /// Unwinds the thread by the `copied` bytes of its stack, whose words are
    /// asked for by where they were.
    fn unwind(&self, c: &CONTEXT, copied: usize) -> Vec<u64> {
        let from = c.Rsp;
        let copy = self.copy.as_ptr().cast::<u8>().wrapping_add(offset(from));
        let word = |at: u64| {
            let into = usize::try_from(at.checked_sub(from)?).ok()?;
            // SAFETY: the eight bytes are inside the copy.
            (into <= copied.checked_sub(8)?)
                .then(|| unsafe { copy.add(into).cast::<u64>().read_unaligned() })
        };
        let mut at = Registers {
            rip: c.Rip,
            of: [
                c.Rax, c.Rcx, c.Rdx, c.Rbx, c.Rsp, c.Rbp, c.Rsi, c.Rdi, c.R8, c.R9, c.R10, c.R11,
                c.R12, c.R13, c.R14, c.R15,
            ],
        };
        let mut frames = vec![at.rip];
        // SAFETY: the entries are Windows' own answers.
        while frames.len() < self.most && unsafe { up(&mut at, entry, word) } && at.rip != 0 {
            frames.push(at.rip);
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

    /// A function whose record says that it sets up `rbp` as its frame
    /// register, by the three bytes of code `frame`. It waits until what its
    /// first parameter points to is not zero.
    fn planted(frame: [u8; 3]) -> u64 {
        use windows_sys::Win32::System::Diagnostics::Debug::RtlAddFunctionTable;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
        };
        // SAFETY: a page of ours that stays, and an entry in it for its code.
        unsafe {
            let new = MEM_RESERVE | MEM_COMMIT;
            let page = VirtualAlloc(std::ptr::null(), 4096, new, PAGE_EXECUTE_READWRITE);
            let page = page.cast::<u8>();
            let put = |at: usize, bytes: &[u8]| page.add(at).copy_from(bytes.as_ptr(), bytes.len());
            // RUNTIME_FUNCTION, then the record: the frame register is set by
            // byte 4, `rbp` pushed by byte 1.
            for (i, word) in [PLANTED as u32, PLANTED as u32 + 14, 0x20].into_iter().enumerate() {
                put(i * 4, &word.to_le_bytes());
            }
            put(0x20, &[1, 4, 2, 5, 4, 0x03, 1, 0x50]);
            put(PLANTED as usize, &[0x55]);
            put(PLANTED as usize + 1, &frame);
            // again: mov eax, [rcx]; test eax, eax; jz again; pop rbp; ret
            put(PLANTED as usize + 4, &[0x8B, 0x01, 0x85, 0xC0, 0x74, 0xFA, 0x5D, 0xC3]);
            assert!(RtlAddFunctionTable(page.cast(), 1, page as u64));
            page as u64
        }
    }

    /// Where the function begins in its page.
    const PLANTED: u64 = 0x100;
    /// mov rbp, rsp: as its record says.
    const HONEST: [u8; 3] = [0x48, 0x89, 0xE5];
    /// mov rbp, rdx: the second parameter.
    const GIVEN: [u8; 3] = [0x48, 0x89, 0xD5];

    /// A thread that stands in a function whose frame register leads nowhere
    /// is told by where it is, and goes on. So does who looks.
    #[test]
    fn a_thread_whose_frame_register_leads_nowhere_is_looked_at_and_goes_on() {
        if crate::host::test_card::apart() {
            return;
        }
        // The end of the thread's own stack, for a register just past it.
        let end = || {
            let end: u64;
            // SAFETY: the base of the stack in this thread's NT_TIB.
            unsafe { std::arch::asm!("mov {}, gs:[8]", out(reg) end, options(nostack, readonly)) };
            end
        };
        type Planted = unsafe extern "system" fn(*const AtomicU32, u64) -> u32;
        let cases: [([u8; 3], fn(u64) -> u64); 7] = [
            (HONEST, |_| 0),
            (GIVEN, |_| 0),
            (GIVEN, |end| end),
            (GIVEN, |end| end - 4),
            (GIVEN, |end| end - 8),
            (GIVEN, |_| u64::MAX - 7),
            (GIVEN, |_| 1 << 62),
        ];
        let mut stacks = Stacks::new();
        for (code, rbp) in cases {
            let page = planted(code);
            let (at, go) = (AtomicU32::new(0), AtomicU32::new(0));
            std::thread::scope(|s| {
                let title = s.spawn(|| {
                    // SAFETY: a plain query, then the code above, which keeps
                    // to the calling convention.
                    unsafe {
                        at.store(windows_sys::Win32::System::Threading::GetCurrentThreadId(), SeqCst);
                        let f = std::mem::transmute::<u64, Planted>(page + PLANTED);
                        f(&go, rbp(end()))
                    }
                });
                let inside = |frames: &[u64]| {
                    frames.first().is_some_and(|pc| (page + PLANTED + 4..page + PLANTED + 10).contains(pc))
                };
                let mut frames = Vec::new();
                while !inside(&frames) {
                    frames = stacks.of(at.load(SeqCst));
                }
                go.store(9, SeqCst);
                assert_eq!(title.join().unwrap(), 9);
                if code == HONEST {
                    assert!(frames.len() > 2, "{frames:x?}");
                } else {
                    assert_eq!(frames.len(), 1, "{frames:x?}");
                }
            });
        }
    }

    /// A stack that is nowhere now but in its copy, with a return address
    /// behind the copy that is not the stack's.
    #[test]
    fn the_copy_is_read_to_its_last_word_and_no_further() {
        if crate::host::test_card::apart() {
            return;
        }
        let inside = planted(HONEST) + PLANTED + 6;
        for from in [0x10_0000u64, 0x10_0008] {
            const COPIED: usize = 256;
            let mut stacks = Stacks::new();
            // SAFETY: words of the buffer.
            unsafe {
                let copy = stacks.copy.as_mut_ptr().cast::<u8>().add(offset(from)).cast::<u64>();
                // The last two are a saved `rbp` and the return address.
                copy.add(COPIED / 8 - 1).write(inside);
                copy.add(COPIED / 8).write(inside);
            }
            let of = |rbp: u64| {
                // SAFETY: zeroed is a valid CONTEXT.
                let mut context = Aligned(unsafe { std::mem::zeroed() });
                (context.0.Rip, context.0.Rsp, context.0.Rbp) = (inside, from, rbp);
                stacks.unwind(&context.0, COPIED).len()
            };
            let end = from + COPIED as u64;
            assert_eq!(of(end - 16), 2);
            for rbp in [end - 12, end - 8, end - 4, end, end + 8, from - 8, from - 16, 0, u64::MAX - 7] {
                assert_eq!(of(rbp), 1, "rbp {rbp:#x} of {from:#x} to {end:#x}");
            }
        }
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
