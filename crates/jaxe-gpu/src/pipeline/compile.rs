//! A worker can translate, look up a cache entry, or enter the driver. Limit
//! the last operation separately, even for an explicitly sized pool. Never
//! wait here with the pipeline queue locked, or inside the SEH trampoline.
use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

// Limit active work independently of the size of the selected worker pool.
pub(super) const MAX_IN_FLIGHT: usize = 32;
pub(super) const AMD_CALLS: usize = 8;

// Use both physical and Windows commit headroom. Allow roughly 512 MiB
// per concurrent compile after a 2 GiB reserve. Always let one job finish,
// even if available memory never recovers until the queue drains.
fn budget(available: Option<u64>) -> usize {
    available.map_or(8, |bytes| {
        (bytes.saturating_sub(2 << 30) / (512 << 20)).clamp(1, MAX_IN_FLIGHT as u64) as usize
    })
}

struct State {
    active: usize,
    limit: usize,
    sampled: Option<Instant>,
    /// The builds waiting here, only with [`demand_first`]. Whether each was
    /// woken since it last found no permit.
    waiting: Vec<(Build, bool)>,
}

/// [`super::make::Pending::asked`] of a build. A draw can ask for it while it
/// waits, so it is read again whenever a permit comes free.
#[derive(Clone, Copy, PartialEq)]
struct Build(*const AtomicU64);

// SAFETY: only [`Gate::enter`] lists one, and removes it under the same lock
// before it returns to the thread whose [`Job`] borrows the value.
unsafe impl Send for Build {}

impl Build {
    fn asked(&self) -> bool {
        // SAFETY: alive as above, or owned by the calling thread's job.
        !self.0.is_null() && unsafe { &*self.0 }.load(Relaxed) != u64::MAX
    }
}

struct Gate {
    state: Mutex<State>,
    ready: Condvar,
}

impl Gate {
    const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                active: 0,
                limit: 0,
                sampled: None,
                waiting: Vec::new(),
            }),
            ready: Condvar::new(),
        }
    }

    fn wake(&self, state: &mut State) {
        for waiting in &mut state.waiting {
            waiting.1 = true;
        }
        self.ready.notify_all();
    }

    fn activity(&self) -> String {
        match self.state.try_lock() {
            Ok(state) if state.limit != 0 => format!("driver calls {}/{}", state.active, state.limit),
            Ok(_) => "driver idle".into(),
            Err(_) => "driver count unavailable".into(),
        }
    }

    fn enter(
        &self,
        stage: &'static str,
        ceiling: usize,
        memory: impl Fn() -> Option<u64>,
        build: Build,
    ) -> Permit<'_> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut listed = false;
        loop {
            if state
                .sampled
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(250))
            {
                let free = memory();
                let limit = budget(free).min(ceiling);
                if limit != state.limit {
                    if limit > state.limit {
                        self.ready.notify_all();
                    }
                    tracing::info!(
                        stage, limit, ceiling, available_mib = ?free.map(|n| n >> 20),
                        "pipeline compiler concurrency changed"
                    );
                    state.limit = limit;
                }
                state.sampled = Some(Instant::now());
            }
            let asked = build.asked();
            let free = state.active < state.limit;
            if free && (asked || !state.waiting.iter().any(|w| w.0.asked())) {
                state.active += 1;
                if listed && let Some(at) = state.waiting.iter().position(|w| w.0 == build) {
                    state.waiting.swap_remove(at);
                }
                // Others can have stepped back from a permit that is left over.
                if asked && state.active < state.limit {
                    self.wake(&mut state);
                }
                return Permit(self);
            }
            // The one wake for this permit came here. Pass it on to the request.
            if free && state.waiting.iter().any(|w| w.0.asked() && !w.1) {
                self.wake(&mut state);
            }
            if !build.0.is_null() {
                if !listed {
                    state.waiting.push((build, false));
                    listed = true;
                } else if let Some(own) = state.waiting.iter_mut().find(|w| w.0 == build) {
                    own.1 = false;
                }
            }
            state = self
                .ready
                .wait_timeout(state, Duration::from_millis(250))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

pub(super) struct Permit<'a>(&'a Gate);
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        state.active -= 1;
        self.0.ready.notify_one();
    }
}

thread_local! {
    /// [`super::make::Pending::asked`] of the build this thread is at.
    static ASKED: Cell<*const AtomicU64> = const { Cell::new(std::ptr::null()) };
}

/// The build a thread is at, for the order of the gates ([`current`]).
pub(super) struct Job<'a>(*const AtomicU64, PhantomData<&'a AtomicU64>);

pub(super) fn job(asked: &AtomicU64) -> Job<'_> {
    Job(ASKED.replace(asked), PhantomData)
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        ASKED.set(self.0);
    }
}

/// Whether a build a draw or dispatch asked for passes the gates before
/// speculative ones (`JAXE_PIPELINE_GATE_DEMAND=1`, default off). The limits
/// stay. The queue already takes requested builds first, but with every
/// permit out the gate hands the next one to any thread that waits: a title
/// thread that loads a cached pipeline can stand behind background compiles.
fn demand_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("JAXE_PIPELINE_GATE_DEMAND").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("pipelines: requested builds pass the compile gates first (JAXE_PIPELINE_GATE_DEMAND=1)");
        }
        on
    })
}

/// The calling thread's build, or none with the default order.
fn current() -> Build {
    Build(if demand_first() { ASKED.get() } else { std::ptr::null() })
}

static DRIVER: Gate = Gate::new();

pub(super) fn driver_activity() -> String {
    DRIVER.activity()
}

pub(super) fn driver() -> Permit<'static> {
    let ceiling = if super::make::amd_driver() {
        AMD_CALLS
    } else {
        MAX_IN_FLIGHT
    };
    DRIVER.enter("driver", ceiling, super::make::available_for_compile, current())
}

// Separate from driver calls so waiting for a translation can never
// consume the last driver permit or block completion of that translation.
pub(super) fn translation() -> Permit<'static> {
    static TRANSLATE: Gate = Gate::new();
    TRANSLATE.enter(
        "translation",
        MAX_IN_FLIGHT,
        super::make::available_for_compile,
        current(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const NONE: Build = Build(std::ptr::null());

    #[test]
    fn low_headroom_preserves_forward_progress() {
        assert_eq!(budget(None), 8);
        assert_eq!(budget(Some(0)), 1);
        assert_eq!(budget(Some(4 << 30)), 4);
        assert_eq!(budget(Some(32 << 30)), MAX_IN_FLIGHT);
        let gate = Gate::new();
        drop(gate.enter("test", 8, || Some(0), NONE));
        let mut state = gate.state.lock().unwrap();
        assert_eq!(state.limit, 1);
        state.sampled = None;
        drop(state);
        drop(gate.enter("test", 8, || Some(32 << 30), NONE));
        assert_eq!(gate.state.lock().unwrap().limit, 8);
    }

    #[test]
    fn driver_activity_reports_the_effective_limit_without_waiting() {
        let gate = Gate::new();
        assert_eq!(gate.activity(), "driver idle");
        let permit = gate.enter("test", 8, || Some(4 << 30), NONE);
        assert_eq!(gate.activity(), "driver calls 1/4");
        drop(permit);
        assert_eq!(gate.activity(), "driver calls 0/4");
        let _busy = gate.state.lock().unwrap();
        assert_eq!(gate.activity(), "driver count unavailable");
    }

    #[test]
    fn twenty_four_workers_respect_the_driver_limit_and_drain() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let gate = Gate::new();
        let count = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let barrier = std::sync::Barrier::new(24);
        std::thread::scope(|s| {
            for _ in 0..24 {
                s.spawn(|| {
                    barrier.wait();
                    let _permit = gate.enter("test", AMD_CALLS, || Some(64 << 30), NONE);
                    peak.fetch_max(count.fetch_add(1, SeqCst) + 1, SeqCst);
                    std::thread::sleep(Duration::from_millis(3));
                    count.fetch_sub(1, SeqCst);
                });
            }
        });
        assert!((1..=8).contains(&peak.load(SeqCst)));
        assert_eq!(gate.state.lock().unwrap().active, 0);
    }

    /// Holds the only permit, lets one build per entry line up in order, then
    /// returns the order they got it in.
    fn order(builds: &[AtomicU64], before_release: impl FnOnce()) -> Vec<usize> {
        let gate = Gate::new();
        let order = Mutex::new(Vec::new());
        let permit = gate.enter("test", 1, || None, NONE);
        std::thread::scope(|s| {
            for (i, asked) in builds.iter().enumerate() {
                let (gate, order) = (&gate, &order);
                s.spawn(move || {
                    let _permit = gate.enter("test", 1, || None, Build(asked));
                    order.lock().unwrap().push(i);
                    std::thread::sleep(Duration::from_millis(2));
                });
                while gate.state.lock().unwrap().waiting.len() <= i {
                    std::thread::yield_now();
                }
            }
            before_release();
            drop(permit);
        });
        let state = gate.state.lock().unwrap();
        assert!(state.active == 0 && state.waiting.is_empty());
        drop(state);
        order.into_inner().unwrap()
    }

    fn unasked<const N: usize>() -> [AtomicU64; N] {
        [const { AtomicU64::new(u64::MAX) }; N]
    }

    #[test]
    fn a_requested_build_gets_the_next_permit_before_waiting_background_builds() {
        let mut builds = unasked::<5>();
        *builds[4].get_mut() = 7;
        let got = order(&builds, || ());
        assert_eq!((got.len(), got[0]), (5, 4), "{got:?}");
        // With no request every waiter still gets its turn.
        let mut got = order(&unasked::<4>(), || ());
        got.sort_unstable();
        assert_eq!(got, [0, 1, 2, 3]);
    }

    #[test]
    fn a_background_build_leaves_a_free_permit_to_a_waiting_request() {
        let gate = Gate::new();
        drop(gate.enter("test", 2, || None, NONE));
        let (title, [background]) = (AtomicU64::new(7), unasked());
        gate.state.lock().unwrap().waiting.push((Build(&title), false));
        std::thread::scope(|s| {
            let late = s.spawn(|| drop(gate.enter("test", 2, || None, Build(&background))));
            while gate.state.lock().unwrap().waiting.len() < 2 {
                std::thread::yield_now();
                assert!(!late.is_finished(), "took the permit");
            }
            // The request takes one permit. The other is free for the rest.
            let permit = gate.enter("test", 2, || None, Build(&title));
            gate.state.lock().unwrap().waiting.retain(|w| w.0 != Build(&title));
            drop(permit);
            late.join().unwrap();
        });
        assert!(gate.state.lock().unwrap().waiting.is_empty());
    }

    #[test]
    fn a_draw_that_asks_while_its_build_waits_moves_it_ahead() {
        let builds = unasked::<6>();
        let got = order(&builds, || builds[5].store(7, Relaxed));
        assert_eq!((got.len(), got[0]), (6, 5), "{got:?}");
    }

    #[test]
    fn the_gate_reads_the_innermost_build_and_none_by_default() {
        let (outer, [inner]) = (AtomicU64::new(3), unasked());
        let read = || Build(ASKED.get());
        assert!(!read().asked());
        let first = job(&outer);
        assert!(read().asked());
        drop(job(&inner));
        let second = job(&inner);
        assert!(!read().asked());
        inner.store(9, Relaxed);
        assert!(read().asked());
        // The switch is off in tests. The gate then lists and favors nothing.
        assert!(current() == NONE);
        drop(second);
        assert!(read() == Build(&outer));
        drop(first);
        assert!(read() == NONE);
    }
}
