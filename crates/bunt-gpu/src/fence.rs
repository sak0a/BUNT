//! Fences: a 64-bit value and the events waiting for it. Nothing runs on a
//! GPU yet, so only signals (the title's, later our queues') move one.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::object::{self, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

pub(crate) const FENCE_IIDS: [Iid; 4] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Fence {
    object: Object,
    /// Titles also read it straight from memory, at the fence's GPU
    /// address.
    value: AtomicU64,
    flags: u32,
    /// Who waits for which value, told by the [`set`] that reaches it. So each ends,
    /// whatever the fence is set to after that, as with D3D12: of two signals, one that
    /// meets a wait and a lower one behind it, the wait "will be satisfied regardless of
    /// which value remains" (Microsoft's "Multi-engine synchronization").
    waiters: Mutex<Vec<(u64, Waiter)>>,
    /// Signalled whenever [`set`] publishes a new fence value so null-event
    /// blocking callers of `SetEventOnCompletion` wake without lost signals.
    changed: Condvar,
}

enum Waiter {
    /// An event to set (its handle as an integer).
    Event(usize),
    /// A thread in [`Fence::wait_null_event_with`], woken by `changed`.
    Thread(Arc<AtomicBool>),
}

fn fence<'a>(this: This) -> &'a Fence {
    // SAFETY: called from fence methods only.
    unsafe { &*this.cast::<Fence>() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence: made");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        waiters: Mutex::new(Vec::new()),
        changed: Condvar::new(),
    });
    object::hand_out(FENCE, fence, iid, &FENCE_IIDS, out)
}

type WakeAddress = unsafe extern "system" fn(*const c_void);
type WaitAddress = unsafe extern "system" fn(*const c_void, *const c_void, usize, u32) -> i32;

struct AddressWait {
    wake: Option<WakeAddress>,
    wait: Option<WaitAddress>,
}

/// The address wait API (`WaitOnAddress` / `WakeByAddressAll`), loaded once.
fn address_wait() -> &'static AddressWait {
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };

    static API: OnceLock<AddressWait> = OnceLock::new();
    API.get_or_init(|| {
        let name = windows::core::w!("api-ms-win-core-synch-l1-2-0.dll");
        // SAFETY: NUL-terminated library and procedure names. A loaded
        // API set remains available for the life of the process.
        unsafe {
            let mut module = GetModuleHandleW(name.as_ptr());
            if module.is_null() {
                module = LoadLibraryW(name.as_ptr());
            }
            if module.is_null() {
                return AddressWait {
                    wake: None,
                    wait: None,
                };
            }
            type Procedure = unsafe extern "system" fn() -> isize;
            AddressWait {
                wake: GetProcAddress(module, c"WakeByAddressAll".as_ptr().cast())
                    .map(|proc| std::mem::transmute::<Procedure, WakeAddress>(proc)),
                wait: GetProcAddress(module, c"WaitOnAddress".as_ptr().cast())
                    .map(|proc| std::mem::transmute::<Procedure, WaitAddress>(proc)),
            }
        }
    })
}

/// Wakes the threads waiting on the address for a change of its value.
pub(crate) fn wake_address(addr: *const c_void) {
    if let Some(wake) = address_wait().wake {
        // SAFETY: the live address is a key for waking blocked threads.
        unsafe { wake(addr) };
    }
}

/// Wait for a value change, or the timeout if address waits are unavailable.
///
/// # Safety
///
/// `addr` and `cmp` must be valid, readable, and properly aligned for `size`
/// bytes for the full duration of the call, and `size` must be one of the
/// widths accepted by `WaitOnAddress` (1, 2, 4, or 8 bytes).
pub unsafe fn wait_on_address(
    addr: *const c_void,
    cmp: *const c_void,
    size: usize,
    timeout_ms: u32,
) -> bool {
    if let Some(wait) = address_wait().wait {
        // SAFETY: the caller passes live equally sized values.
        (unsafe { wait(addr, cmp, size, timeout_ms) }) != 0
    } else {
        false
    }
}

fn set_event(event: usize) {
    crate::titlewaits::releasing(event);
    // SAFETY: the title passed an event handle.
    unsafe { windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void) };
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        FENCE,
        iid,
        object::is(iid, &FENCE_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Fence>(this)
}
/// An owned COM reference to a [`Fence`], keeping it alive while a queue holds
/// a wait or signal (or a deferred late signal) against it even if the title
/// releases its own reference first.
pub(crate) struct FenceRef(usize);

impl FenceRef {
    /// Retains an additional COM reference to `this` (a live [`Fence`]).
    pub(crate) fn retain(this: This) -> Self {
        object::add_ref(this);
        Self(this as usize)
    }

    pub(crate) fn as_this(&self) -> This {
        self.0 as This
    }

    pub(crate) fn addr(&self) -> usize {
        self.0
    }
}

impl Drop for FenceRef {
    fn drop(&mut self) {
        release(self.as_this());
    }
}
/// The title's call: the value.
extern "system" fn completed(this: This) -> u64 {
    let _zone = bunt_tracy::zone_fine!("fence: completed value");
    fence(this).value.load(Ordering::Acquire)
}
/// The value, for the layer's own looks.
pub(crate) fn value(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}
impl Fence {
    /// Blocks until `self.value` has reached `value` (`SetEventOnCompletion` with a null event
    /// handle), also if it was set back since. Noted as a waiter first; then `settle`, once and
    /// without `self.waiters` held, as it may bring the signal; then the wait on `self.changed`
    /// under `self.waiters`, so signals from [`set`] cannot be lost.
    fn wait_null_event_with(&self, value: u64, settle: impl FnOnce()) -> HRESULT {
        let waiters = || self.waiters.lock().unwrap_or_else(|e| e.into_inner());
        let there = || self.value.load(Ordering::Acquire) >= value;
        if there() {
            return S_OK;
        }
        let reached = Arc::new(AtomicBool::new(false));
        {
            let mut waiters = waiters();
            if there() {
                return S_OK;
            }
            waiters.push((value, Waiter::Thread(reached.clone())));
        }
        settle();
        let _noted = crate::titlewaits::waits(crate::titlewaits::Kind::Fence, &raw const self.value as usize);
        // (The value too: the card may have written it with no `set`.)
        let mut waiters = self
            .changed
            .wait_while(waiters(), |_| !reached.load(Ordering::Acquire) && !there())
            .unwrap_or_else(|e| e.into_inner());
        waiters.retain(|(_, w)| !matches!(w, Waiter::Thread(t) if Arc::ptr_eq(t, &reached)));
        S_OK
    }
}

extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    let _zone = bunt_tracy::zone!("fence: SetEventOnCompletion");
    let fence = fence(this);
    if event.is_null() {
        return fence.wait_null_event_with(value, || {
            // With submissions sent to the card and not waited for
            // (`crate::host::late`) the signal may be behind them: settle
            // them without holding `fence.waiters` before blocking.
            if crate::host::late() {
                crate::submitahead::drain(crate::submitahead::Drain::Fence);
                crate::host::settle_for_fence();
            }
        });
    }
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    if fence.value.load(Ordering::Acquire) >= value {
        set_event(event as usize);
        return S_OK;
    }
    waiters.push((value, Waiter::Event(event as usize)));
    #[cfg(feature = "diagnostics")]
    crate::copystat::fence_asked(event as usize);
    S_OK
}
/// Says the first few times that a fence was set to a lower value than it had: a wait that looks at
/// the value alone can miss the higher one (the title's own, and a queue's, `crate::queue`).
#[cold]
fn set_back(this: This, was: u64, value: u64, waiters: usize) {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
    if times <= 4 || times.is_power_of_two() {
        tracing::info!(times, waiters, "fence {this:p}: set back from {was} to {value}");
    }
}
/// Moves the fence to `value` and tells those that waited for it.
pub(crate) fn set(this: This, value: u64) {
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    crate::titlewaits::releasing(&raw const fence.value as usize);
    let was = fence.value.swap(value, Ordering::AcqRel);
    if value < was {
        set_back(this, was, value, waiters.len());
    }
    // The threads waiting on the address (the title's fence wait detour) are
    // woken: the value they read changed.
    wake_address((&raw const fence.value) as *const c_void);
    crate::framewaits::reached(this as usize, value);
    waiters.retain(|(wanted, waiter)| {
        if *wanted > value {
            return true;
        }
        match waiter {
            &Waiter::Event(event) => {
                set_event(event);
                #[cfg(feature = "diagnostics")]
                crate::copystat::fence_set(event);
            }
            Waiter::Thread(reached) => reached.store(true, Ordering::Release),
        }
        false
    });
    drop(waiters);
    fence.changed.notify_all();
}
pub(crate) extern "system" fn signal(this: This, value: u64) -> HRESULT {
    set(this, value);
    // A queue may have waited for it: what it held runs now.
    crate::queue::release_held(None, crate::queue::Releaser::Fence);
    S_OK
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}
/// Where the value lives (GPU addresses are CPU addresses).
extern "system" fn gpu_address(this: This) -> u64 {
    (&raw const fence(this).value) as u64
}

/// IUnknown 3, object 4, device child 1, fence 3, fence 1 (2, a console
/// one among them).
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = completed as *const (); // 0x40
    f[9] = set_event_on_completion as *const (); // 0x48
    f[10] = signal as *const (); // 0x50
    f[11] = creation_flags as *const (); // 0x58
    f[12] = gpu_address as *const (); // 0x60
    Table(f)
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    struct TestFence(This);
    // SAFETY: `Fence` synchronizes all mutable fields via atomics, `Mutex`, and `Condvar`.
    unsafe impl Send for TestFence {}
    unsafe impl Sync for TestFence {}

    impl TestFence {
        fn new(initial: u64) -> Self {
            let mut out: This = std::ptr::null();
            let hr = create(std::ptr::null(), initial, 0, &FENCE_IIDS[0], &mut out);
            assert_eq!(hr, S_OK);
            assert!(!out.is_null());
            Self(out)
        }

        fn ptr(&self) -> This {
            self.0
        }
    }

    impl Drop for TestFence {
        fn drop(&mut self) {
            release(self.0);
        }
    }

    #[test]
    fn deferred_references_survive_the_title_releasing_its_fence() {
        let title = TestFence::new(0);
        let queued = FenceRef::retain(title.ptr());
        drop(title);
        let delayed = FenceRef::retain(queued.as_this());
        drop(queued);
        set(delayed.as_this(), 42);
        assert_eq!(value(delayed.as_this()), 42);
    }

    fn wait_until_true(flag: &AtomicBool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !flag.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    #[test]
    fn null_event_returns_immediately_when_value_already_reached() {
        let f = TestFence::new(5);
        assert_eq!(
            set_event_on_completion(f.ptr(), 5, std::ptr::null_mut()),
            S_OK
        );
        assert_eq!(
            set_event_on_completion(f.ptr(), 3, std::ptr::null_mut()),
            S_OK
        );
    }

    #[test]
    fn null_event_blocks_until_set_reaches_target_value() {
        let f = Arc::new(TestFence::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let f_w = Arc::clone(&f);
        let done_w = Arc::clone(&done);

        let waiter = std::thread::spawn(move || {
            let hr = set_event_on_completion(f_w.ptr(), 5, std::ptr::null_mut());
            done_w.store(true, Ordering::Release);
            hr
        });

        // Intermediate value below target must not unblock the waiter.
        set(f.ptr(), 3);
        std::thread::sleep(Duration::from_millis(20));
        assert!(!done.load(Ordering::Acquire));

        set(f.ptr(), 5);
        assert!(wait_until_true(&done, Duration::from_secs(2)));
        assert_eq!(waiter.join().unwrap(), S_OK);
    }

    #[test]
    fn null_event_wakes_multiple_waiters_at_their_respective_thresholds() {
        let f = Arc::new(TestFence::new(0));
        let done_3 = Arc::new(AtomicBool::new(false));
        let done_5_a = Arc::new(AtomicBool::new(false));
        let done_5_b = Arc::new(AtomicBool::new(false));

        let spawn_waiter = |target: u64, flag: &Arc<AtomicBool>| {
            let f = Arc::clone(&f);
            let flag = Arc::clone(flag);
            std::thread::spawn(move || {
                let hr = set_event_on_completion(f.ptr(), target, std::ptr::null_mut());
                flag.store(true, Ordering::Release);
                hr
            })
        };

        let w3 = spawn_waiter(3, &done_3);
        let w5a = spawn_waiter(5, &done_5_a);
        let w5b = spawn_waiter(5, &done_5_b);

        set(f.ptr(), 3);
        assert!(wait_until_true(&done_3, Duration::from_secs(2)));
        std::thread::sleep(Duration::from_millis(20));
        assert!(!done_5_a.load(Ordering::Acquire));
        assert!(!done_5_b.load(Ordering::Acquire));

        set(f.ptr(), 5);
        assert!(wait_until_true(&done_5_a, Duration::from_secs(2)));
        assert!(wait_until_true(&done_5_b, Duration::from_secs(2)));
        assert_eq!(w3.join().unwrap(), S_OK);
        assert_eq!(w5a.join().unwrap(), S_OK);
        assert_eq!(w5b.join().unwrap(), S_OK);
    }

    #[test]
    fn null_event_does_not_lose_signal_between_initial_check_and_wait() {
        // Exercises the window between the initial unlocked check and entering
        // `Condvar::wait` (including confirming `settle` runs without holding
        // `waiters`, so calling `set` inside or concurrently with `settle`
        // cannot deadlock or lose the wakeup).
        let f = Arc::new(TestFence::new(0));
        let settle_calls = AtomicUsize::new(0);
        let ptr = f.ptr();
        let hr = fence(ptr).wait_null_event_with(7, || {
            settle_calls.fetch_add(1, Ordering::Relaxed);
            set(ptr, 7);
        });
        assert_eq!(hr, S_OK);
        assert_eq!(settle_calls.load(Ordering::Relaxed), 1);

        // Repeated concurrent check-to-wait stress rounds: signaller races
        // directly against the waiter entering `wait_null_event_with`.
        for round in 1..=64u64 {
            let target = 10 + round;
            let f_s = Arc::clone(&f);
            let signaller = std::thread::spawn(move || {
                set(f_s.ptr(), target);
            });
            let hr = fence(f.ptr()).wait_null_event_with(target, || {
                std::thread::yield_now();
            });
            assert_eq!(hr, S_OK);
            signaller.join().unwrap();
        }
    }

    /// Waits for `target` without an event on a thread of its own, and comes back once that wait is
    /// noted or the thread stands in it.
    fn stands_in_wait(f: &Arc<TestFence>, target: u64) -> Arc<AtomicBool> {
        let (begun, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (f, b, d) = (Arc::clone(f), Arc::clone(&begun), Arc::clone(&done));
        std::thread::spawn(move || {
            let hr = fence(f.ptr()).wait_null_event_with(target, || b.store(true, Ordering::Release));
            assert_eq!(hr, S_OK);
            d.store(true, Ordering::Release);
        });
        assert!(wait_until_true(&begun, Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(20));
        done
    }

    /// D3D12 ends a wait whose value was reached, whatever the fence is set to afterwards
    /// ("Multi-engine synchronization": such a wait "will be satisfied regardless of which value
    /// remains"). One for a value above all that were set waits on.
    #[test]
    fn a_fence_set_back_ends_the_waits_its_higher_value_reached() {
        let f = Arc::new(TestFence::new(0));
        let (low, high) = (stands_in_wait(&f, 5), stands_in_wait(&f, 6));
        set(f.ptr(), 5);
        set(f.ptr(), 2);
        assert!(wait_until_true(&low, Duration::from_secs(5)), "the wait for 5 sleeps on");
        std::thread::sleep(Duration::from_millis(50));
        assert!(!high.load(Ordering::Acquire), "6 was never there");
        set(f.ptr(), 6);
        assert!(wait_until_true(&high, Duration::from_secs(5)));
        assert!(fence(f.ptr()).waiters.lock().unwrap().is_empty());
    }

    /// Both signals behind work that the wait itself settles first.
    #[test]
    fn a_fence_set_back_while_the_wait_settles_ends_it() {
        let f = Arc::new(TestFence::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let (g, d) = (Arc::clone(&f), Arc::clone(&done));
        std::thread::spawn(move || {
            fence(g.ptr()).wait_null_event_with(5, || {
                set(g.ptr(), 5);
                set(g.ptr(), 2);
            });
            d.store(true, Ordering::Release);
        });
        assert!(wait_until_true(&done, Duration::from_secs(5)), "the wait for 5 sleeps on");
    }

    /// A wait that begins after the fence was set back is for the value it has then.
    #[test]
    fn a_wait_after_a_fence_was_set_back_waits_for_the_value_to_come_again() {
        let f = Arc::new(TestFence::new(5));
        set(f.ptr(), 2);
        let done = stands_in_wait(&f, 5);
        set(f.ptr(), 4);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!done.load(Ordering::Acquire));
        set(f.ptr(), 5);
        assert!(wait_until_true(&done, Duration::from_secs(5)));
    }

    #[test]
    fn non_null_event_registration_and_signal_behavior_unchanged() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let f = TestFence::new(1);
        // SAFETY: creating an unnamed manual-reset Win32 event.
        let ev_already = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        let ev_low = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        let ev_later = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        assert!(!ev_already.is_null() && !ev_low.is_null() && !ev_later.is_null());

        assert_eq!(set_event_on_completion(f.ptr(), 1, ev_already), S_OK);
        assert_eq!(unsafe { WaitForSingleObject(ev_already, 0) }, WAIT_OBJECT_0);

        let target = (1_u64 << 32) + 4;
        assert_eq!(set_event_on_completion(f.ptr(), target, ev_later), S_OK);
        assert_eq!(set_event_on_completion(f.ptr(), 4, ev_low), S_OK);
        assert_eq!(unsafe { WaitForSingleObject(ev_low, 0) }, WAIT_TIMEOUT);
        assert_eq!(unsafe { WaitForSingleObject(ev_later, 0) }, WAIT_TIMEOUT);

        // Only the waiter for the smaller of the two targets wakes.
        set(f.ptr(), 4);
        assert_eq!(unsafe { WaitForSingleObject(ev_low, 0) }, WAIT_OBJECT_0);
        assert_eq!(unsafe { WaitForSingleObject(ev_later, 0) }, WAIT_TIMEOUT);
        set(f.ptr(), target);
        assert_eq!(
            unsafe { WaitForSingleObject(ev_later, 1000) },
            WAIT_OBJECT_0
        );

        unsafe {
            CloseHandle(ev_already);
            CloseHandle(ev_low);
            CloseHandle(ev_later);
        }
    }

    /// In a process where a long frame's waits are noted: whoever moves the fence is named, for the
    /// title's wait at its memory, at an event of its own and in the call without one.
    #[test]
    fn who_moves_a_fence_is_named_to_those_that_waited() {
        use crate::titlewaits::{Kind, long_ones, waits};
        use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentThreadId, WaitForSingleObject};
        if crate::host::test_card::apart_with(&[("BUNT_FRAME_TRACE", "22"), ("BUNT_LOG", "info")]) {
            return;
        }
        bunt_core::logging::init();
        assert!(crate::titlewaits::wanted());
        // SAFETY: a plain query.
        let me = || unsafe { GetCurrentThreadId() };
        // SAFETY: an event of this test's own.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) as usize };
        let f = TestFence::new(0);
        let stands = AtomicBool::new(false);
        type Way<'a> = &'a (dyn Fn(u64) + Sync);
        let ways: [(Kind, Way); 3] = [
            (Kind::Fence, &|value| {
                let at = &fence(f.ptr()).value;
                let _noted = waits(Kind::Fence, &raw const *at as usize);
                while at.load(Ordering::Acquire) < value {
                    std::thread::yield_now();
                }
            }),
            (Kind::Object, &|value| {
                assert_eq!(set_event_on_completion(f.ptr(), value, event as *mut c_void), S_OK);
                let _noted = waits(Kind::Object, event);
                // SAFETY: a live event.
                unsafe { WaitForSingleObject(event as *mut c_void, 20_000) };
            }),
            (Kind::Fence, &|value| {
                assert_eq!(set_event_on_completion(f.ptr(), value, std::ptr::null_mut()), S_OK);
            }),
        ];
        for (value, (kind, way)) in (1..).zip(ways) {
            std::thread::scope(|s| {
                let waiter = s.spawn(|| {
                    stands.store(true, Ordering::Release);
                    way(value);
                    me()
                });
                while !stands.swap(false, Ordering::AcqRel) {
                    std::thread::yield_now();
                }
                std::thread::sleep(Duration::from_millis(100));
                set(f.ptr(), value);
                assert_eq!(long_ones(waiter.join().unwrap()), [(kind, me())], "way {value}");
            });
        }
    }
}
