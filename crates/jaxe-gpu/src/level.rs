//! The priority of a storage worker while it holds a lock that the frame waits for.
//!
//! Storage workers read and unpack below normal (`JAXE_DSTORAGE_PRIORITY`), so that the title's
//! threads go first. Between the two they take locks of the frame: the storage scheduler's, which
//! the title takes to queue and submit reads and its streaming allocator with its own lock held,
//! the write watch's, and as a read lands those of the mip handles, of their copies and of the
//! upload memory, which every submission takes. Windows takes the processor from the lowest thread
//! that runs as soon as another is ready, also in the middle of such a lock. With more threads
//! ready than processors, as when a street streams in, the lock then stays taken until nothing else
//! wants to run, and the submitting thread, above all others, waits for the lowest of them.
//!
//! With `JAXE_DSTORAGE_LEVEL=1` a worker is level with the highest thread that the title may have
//! (`JAXE_TITLE_PRIO_CLAMP`) for as long as it holds one. It reads, unpacks and detiles below as
//! before. Nothing changes in what is read or in which order.
//!
//! The idea is Mandy's (commits 6efe53d0 and 43418973, GPL-3.0-or-later), which raises to normal
//! and for the whole landing. This is written anew.

use std::cell::Cell;

thread_local! {
    /// The priority this thread gave itself, and the least it has with such a lock. A thread that
    /// is no storage worker has none.
    static WORKER: Cell<(i32, i32)> = const { Cell::new((0, i32::MIN)) };
}

/// The calling storage worker has the priority `own` from here on, and `held` at least while it
/// holds a lock of the frame's. Win32's numbers, from -2 to 2.
pub fn worker(own: i32, held: i32) {
    WORKER.set((own, held));
}

/// The calling thread is raised while this lives, if it is a storage worker below its level. To be
/// made before the lock is taken and dropped after it was let go.
#[must_use]
pub struct Raised(Option<i32>);

pub fn raised() -> Raised {
    let (own, held) = WORKER.get();
    if own >= held || !set(held) {
        return Raised(None);
    }
    WORKER.set((held, held));
    Raised(Some(own))
}

impl Drop for Raised {
    fn drop(&mut self) {
        if let Some(own) = self.0
            && set(own)
        {
            WORKER.set((own, WORKER.get().1));
        }
    }
}

fn set(priority: i32) -> bool {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY};
    // SAFETY: the pseudo-handle is the calling thread's.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(priority)) }.is_ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// The lowest priority this thread had at a [`lock`], since [`lowest`] was asked.
        static LOWEST: Cell<i32> = const { Cell::new(i32::MAX) };
    }

    fn now() -> i32 {
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        // SAFETY: as in [`set`].
        unsafe { GetThreadPriority(GetCurrentThread()) }
    }

    /// A lock of the frame's is taken here.
    pub(crate) fn lock() {
        LOWEST.set(LOWEST.get().min(now()));
    }

    /// What was before is not asked about.
    pub(crate) fn forget() {
        LOWEST.set(i32::MAX);
    }

    /// What `f` has as its lowest priority at a lock, on a worker of `own` that is at `held` with
    /// one, and the priority it is left with.
    pub(crate) fn lowest(own: i32, held: i32, f: impl FnOnce() + Send) -> (i32, i32) {
        std::thread::scope(|s| {
            s.spawn(move || {
                assert!(set(own));
                worker(own, held);
                f();
                (LOWEST.get(), now())
            })
            .join()
            .unwrap()
        })
    }

    #[test]
    fn a_worker_is_level_with_the_title_while_it_holds_a_lock_and_goes_down_after_it() {
        for held in [0, 1, 2] {
            let at = || {
                let first = raised();
                lock();
                {
                    let _second = raised();
                    lock();
                }
                // Still with the first.
                lock();
                drop(first);
                assert_eq!(now(), -1);
                // Also where the work ends early.
                let _ = std::panic::catch_unwind(|| {
                    let _level = raised();
                    lock();
                    std::panic::resume_unwind(Box::new(()));
                });
            };
            assert_eq!(lowest(-1, held, at), (held, -1));
        }
    }

    #[test]
    fn one_as_high_keeps_its_priority_and_so_does_a_thread_that_is_no_worker() {
        let at = || {
            let _level = raised();
            lock();
        };
        assert_eq!(lowest(1, 0, at), (1, 1));
        assert_eq!(lowest(0, 0, at), (0, 0));
        // (Switched off, and any other thread.)
        assert_eq!(lowest(-1, i32::MIN, at), (-1, -1));
    }
}
