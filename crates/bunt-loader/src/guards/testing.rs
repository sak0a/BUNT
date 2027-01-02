//! A stand-in for the title: address space laid out as its image, of which a
//! test commits the pages it writes code and data to.

use super::Image;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_POINTERS, RemoveVectoredExceptionHandler,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
};

const PAGE: usize = 0x1000;

#[derive(Clone, Copy)]
pub(super) struct Title {
    pub base: usize,
    pub size: usize,
}

impl Title {
    /// `size` bytes of address space, never freed, with the pages that hold
    /// `ranges` (offset, length) committed and zero.
    pub fn new(size: usize, ranges: &[(usize, usize)]) -> Self {
        // SAFETY: fresh memory of the test's own.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), size, MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!base.is_null());
            for &(at, len) in ranges {
                assert!(at + len <= size);
                let first = at / PAGE * PAGE;
                let last = (at + len).next_multiple_of(PAGE);
                let page = base.byte_add(first);
                let kind = PAGE_EXECUTE_READWRITE;
                assert!(!VirtualAlloc(page, last - first, MEM_COMMIT, kind).is_null());
            }
            Self {
                base: base as usize,
                size,
            }
        }
    }

    pub fn image(self) -> Image {
        Image {
            base: self.base,
            size: self.size,
        }
    }

    /// Writes bytes nothing reads or runs at the same time.
    pub fn write(self, rva: usize, bytes: &[u8]) {
        // SAFETY: committed by `new`; the caller's own code and data.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.base + rva) as *mut u8, bytes.len())
        };
    }

    pub fn read<const N: usize>(self, rva: usize) -> [u8; N] {
        // SAFETY: as `write`.
        unsafe { ((self.base + rva) as *const [u8; N]).read() }
    }

    /// `jmp [rip+0]` to a function of the test's at `rva`.
    pub fn jump_to(self, rva: usize, to: usize) {
        self.write(rva, &[0xFF, 0x25, 0, 0, 0, 0]);
        self.write(rva + 6, &to.to_le_bytes());
    }

    /// The `u64` at `rva`, which threads share.
    pub fn long(self, rva: usize) -> &'static std::sync::atomic::AtomicU64 {
        // SAFETY: aligned, committed by `new` and never freed.
        unsafe { std::sync::atomic::AtomicU64::from_ptr((self.base + rva) as *mut u64) }
    }

    /// The `u32` at `rva`, which threads share.
    pub fn word(self, rva: usize) -> &'static std::sync::atomic::AtomicU32 {
        // SAFETY: as `long`.
        unsafe { std::sync::atomic::AtomicU32::from_ptr((self.base + rva) as *mut u32) }
    }
}

/// Each guard, on an image with one byte of the code it reads changed:
/// `sites` are all left as they were, and it says no.
pub(super) fn refuses_every_changed_byte(
    title: Title,
    sites: &[(usize, &[u8])],
    install: unsafe fn(Image) -> Result<(), String>,
) {
    for &(rva, code) in sites {
        for at in 0..code.len() {
            title.write(rva + at, &[code[at] ^ 0x40]);
            // SAFETY: the stand-in, which nothing runs.
            assert!(
                unsafe { install(title.image()) }.is_err(),
                "title+{:#x} changed",
                rva + at
            );
            title.write(rva + at, &[code[at]]);
            for &(rva, code) in sites {
                assert_eq!(title.image().code(rva, code.len()), Some(code));
            }
        }
    }
}

/// Where the title stops, and where the test sends a thread that did.
static EXITS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static STOPS: AtomicUsize = AtomicUsize::new(0);

/// Behind the crash report's handler: an exception that reaches it would have
/// ended the title.
unsafe extern "system" fn ended(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the system passes the exception being dispatched.
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    let at = record.ExceptionAddress as usize;
    let exits = EXITS.lock().unwrap_or_else(|e| e.into_inner());
    // An `int3` may be reported at the byte behind it.
    let Some(&(_, to)) = exits.iter().find(|(stop, _)| at == *stop || at == stop + 1) else {
        return 0;
    };
    STOPS.fetch_add(1, Ordering::Relaxed);
    context.Rip = to as u64;
    -1
}

/// Runs `run` under the crash report's handler, and gives what it gives and
/// how many exceptions at the places in `exits` that handler let through. In
/// the title each ends the game. Here the thread goes on at the second place.
pub(super) fn stops<T>(
    title: Title,
    exits: &[(usize, usize)],
    run: impl FnOnce() -> T,
) -> (T, usize) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mapped = |&(stop, to): &(usize, usize)| (title.base + stop, title.base + to);
    *EXITS.lock().unwrap() = exits.iter().map(mapped).collect();
    STOPS.store(0, Ordering::Relaxed);
    // SAFETY: the handler under test and the one above, both gone below.
    let handlers = unsafe {
        [
            AddVectoredExceptionHandler(1, Some(crate::crash::handler)),
            AddVectoredExceptionHandler(0, Some(ended)),
        ]
    };
    let done = run();
    for handler in handlers {
        // SAFETY: added above.
        assert_ne!(unsafe { RemoveVectoredExceptionHandler(handler) }, 0);
    }
    (done, STOPS.load(Ordering::Relaxed))
}
