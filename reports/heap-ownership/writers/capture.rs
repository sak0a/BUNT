//! CPU-side evidence only. No descriptor handle or resource escapes here.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

pub(crate) const N: usize = 1024;
static NEXT: AtomicU64 = AtomicU64::new(1);

fn ticket(counter: &AtomicU64) -> Option<u64> {
    counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .ok()
        .filter(|&n| n != 0)
}

// A range copy updates the host mirrors one destination at a time. A
// successful maker lock alone can land between two mirror calls. Count
// outer and nested copies, including those on other heaps conservatively.
// Writers never wait. A panic or overflow makes future captures decline.
static COPYING: AtomicU64 = AtomicU64::new(0);

#[must_use]
pub(crate) struct Copying(bool);

impl Copying {
    pub(crate) fn begin() -> Self {
        Self(
            COPYING
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
                .is_ok(),
        )
    }
}

impl Drop for Copying {
    fn drop(&mut self) {
        if self.0 && !std::thread::panicking() {
            let _ = COPYING.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n != u64::MAX).then(|| n - 1)
            });
        }
    }
}

/// Process-local IDs. A serial distinguishes observations, not mutations.
pub(crate) struct PrefixCapture {
    pub(crate) heap: u64,
    pub(crate) serial: u64,
    pub(crate) pairs: Box<[[u32; 2]; N]>,
    pub(crate) keys: Box<[u64; N]>,
}

pub(crate) struct Identity {
    heap: Option<u64>,
    invalid: AtomicBool,
}

fn zeroed<T: Copy>(init: T) -> Option<Box<[T; N]>> {
    let mut result = Vec::new();
    result.try_reserve_exact(N).ok()?;
    result.resize(N, init);
    result.into_boxed_slice().try_into().ok()
}

impl Identity {
    pub(crate) fn new() -> Self {
        Self {
            heap: ticket(&NEXT),
            invalid: AtomicBool::new(false),
        }
    }

    pub(crate) fn invalidate(&self) {
        self.invalid.store(true, Ordering::Release);
    }

    pub(crate) fn capture(
        &self,
        made: &Mutex<Vec<u64>>,
        strides: &[AtomicU32],
        shifts: &[AtomicU8],
    ) -> Option<PrefixCapture> {
        let heap = self.heap?;
        if self.invalid.load(Ordering::Acquire) || COPYING.load(Ordering::Acquire) != 0 {
            return None;
        }
        let (strides, shifts) = (strides.get(..N)?, shifts.get(..N)?);
        // All allocation happens before trying the existing maker lock.
        let mut pairs = zeroed([0, 0])?;
        let mut keys = zeroed(0)?;
        let serial;
        {
            // Refuse contention or panic. Do not recover a poisoned lock.
            let guard = made.try_lock().ok()?;
            keys.copy_from_slice(guard.get(..N)?);
            for i in 0..N {
                let x = strides[i].load(Ordering::Relaxed);
                let y = u32::from(shifts[i].load(Ordering::Acquire));
                // No key may denote a deferred raw view with live metadata.
                // Generation zero is not a real key (includes REMADE_AWAY).
                if (keys[i] == 0 && (x != 0 || y != 0))
                    || (keys[i] != 0 && keys[i] >> 32 == 0)
                    || !matches!(y, 0 | 4 | 8 | 12 | 0x80)
                {
                    return None;
                }
                pairs[i] = [x, y];
            }
            if self.invalid.load(Ordering::Acquire) || COPYING.load(Ordering::Acquire) != 0 {
                return None;
            }
            serial = ticket(&NEXT)?;
        }
        Some(PrefixCapture {
            heap,
            serial,
            pairs,
            keys,
        })
    }
}
