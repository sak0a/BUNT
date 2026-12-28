//! Diagnostic only. Clip actual maker spans to a single demand wait, even if the
//! maker was already working on another thread. Never subtract global counters.
use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Phase {
    Lookup,
    Gate,
    Cached,
    Fresh,
}

#[derive(Clone, Copy)]
struct Span(Phase, Instant, Instant);

// One PSO can hit lookup + gate + cached + gate + retry. Reject larger
// multi-PSO paths instead of attributing only their first part.
#[derive(Default)]
pub(super) struct Build {
    spans: [Option<Span>; 5],
    overflow: bool,
}

impl Build {
    fn push(&mut self, span: Span) {
        if let Some(slot) = self.spans.iter_mut().find(|s| s.is_none()) {
            *slot = Some(span);
        } else {
            self.overflow = true;
        }
    }

    fn clipped(&self, start: Instant, stop: Instant) -> Option<Details> {
        if self.overflow || self.spans[0].is_none() {
            return None;
        }
        let mut detail = Details::default();
        let mut previous = None;
        let mut lookup = false;
        for &Span(phase, from, until) in self.spans.iter().flatten() {
            if from > until || previous.is_some_and(|p| p > from) {
                return None;
            }
            previous = Some(until);
            let us = until.min(stop).saturating_duration_since(from.max(start)).as_micros() as u64;
            match phase {
                Phase::Lookup if lookup => return None,
                Phase::Lookup => {
                    lookup = true;
                    detail.lookup_us = us;
                }
                Phase::Gate => detail.gate_us += us,
                Phase::Cached => {
                    detail.cached = true;
                    detail.cached_us += us;
                }
                Phase::Fresh => {
                    detail.fresh = true;
                    detail.fresh_us += us;
                }
            }
        }
        (lookup && (detail.cached || detail.fresh)).then_some(detail)
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Build>> = const { RefCell::new(None) };
}

/// Restore any enclosing capture on early release, refusal or unwind.
pub(super) struct Capture(Option<Build>);
impl Capture {
    pub(super) fn begin() -> Self {
        Self(ACTIVE.replace(Some(Build::default())))
    }

    pub(super) fn finish(self) -> Option<Build> {
        ACTIVE.take()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        ACTIVE.set(self.0.take());
    }
}

pub(super) fn time<T>(phase: Phase, call: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = call();
    let end = Instant::now();
    ACTIVE.with_borrow_mut(|current| {
        if let Some(b) = current {
            b.push(Span(phase, start, end));
        }
    });
    result
}

#[derive(Default, Debug)]
pub(crate) struct Details {
    pub(crate) lookup_us: u64,
    pub(crate) gate_us: u64,
    pub(crate) cached_us: u64,
    pub(crate) fresh_us: u64,
    pub(crate) cached: bool,
    pub(crate) fresh: bool,
}

#[derive(Default, Debug)]
pub(crate) struct Report {
    pub(crate) us: u64,
    pub(crate) path: &'static str,
    pub(crate) kind: &'static str,
    pub(crate) result: &'static str,
    pub(crate) warmed: bool,
    pub(crate) resident_mark: bool,
    pub(crate) lazy: bool,
    pub(crate) detail: Option<Details>,
}

impl Report {
    pub(super) fn attach(&mut self, build: Option<&Build>, start: Instant, elapsed: Duration) {
        self.us = elapsed.as_micros() as u64;
        self.detail = build.and_then(|b| b.clipped(start, start + elapsed));
    }
}

// One lock for the maximum and its provenance. Never hold it while tracing,
// taking any engine locks, touching caches or waiting for the host.
#[derive(Default)]
pub(super) struct Peak(Mutex<Option<Report>>);
impl Peak {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    pub(super) fn note(&self, report: Report) {
        let mut best = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if best.as_ref().is_none_or(|b| b.us < report.us) {
            *best = Some(report);
        }
    }

    pub(super) fn take(&self) -> Report {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Phase::*;

    #[test]
    fn preexisting_cached_creation_excludes_time_before_demand() {
        let t = Instant::now();
        let at = |n| t + Duration::from_micros(n);
        let mut b = Build::default();
        b.push(Span(Lookup, t, at(20)));
        b.push(Span(Gate, at(20), at(50)));
        b.push(Span(Cached, at(50), at(150)));
        let d = b.clipped(at(65), at(130)).unwrap();
        assert_eq!((d.lookup_us, d.gate_us, d.cached_us), (0, 0, 65));
        assert!(d.cached && !d.fresh);
    }

    #[test]
    fn retry_counts_both_gates_and_preserves_a_zero_overlap_attempt() {
        let t = Instant::now();
        let at = |n| t + Duration::from_micros(n);
        let mut b = Build::default();
        for (phase, a, end) in [(Lookup, 0, 10), (Gate, 12, 14), (Cached, 14, 17), (Gate, 20, 23), (Fresh, 24, 50)] {
            b.push(Span(phase, at(a), at(end)));
        }
        let d = b.clipped(t, at(60)).unwrap();
        assert_eq!((d.lookup_us, d.gate_us, d.cached_us, d.fresh_us), (10, 5, 3, 26));
        let d = b.clipped(at(18), at(60)).unwrap();
        assert!(d.cached && d.fresh);
        assert_eq!((d.cached_us, d.fresh_us), (0, 26));
        b.push(Span(Fresh, at(60), at(70)));
        assert!(b.clipped(t, at(90)).is_none());
    }

    #[test]
    fn nested_and_abandoned_captures_do_not_leak() {
        let outer = Capture::begin();
        time(Lookup, || ());
        {
            let _released = Capture::begin();
            time(Fresh, || ());
        }
        let answer = time(Cached, || 23);
        assert_eq!(answer, 23);
        let b = outer.finish().unwrap();
        assert!(matches!(b.spans, [Some(Span(Lookup, ..)), Some(Span(Cached, ..)), None, ..]));
        assert!(ACTIVE.take().is_none());
    }

    #[test]
    fn maximum_keeps_first_tied_owner_and_resets() {
        let peak = Peak::new();
        for (us, path) in [(30, "other"), (90, "self"), (90, "other"), (12, "other")] {
            peak.note(Report { us, path, ..Report::default() });
        }
        let report = peak.take();
        assert_eq!((report.us, report.path), (90, "self"));
        assert_eq!(peak.take().us, 0);
    }

    #[test]
    fn unknown_and_overlapping_paths_remain_unknown() {
        let t = Instant::now();
        let mut report = Report::default();
        report.attach(None, t, Duration::from_millis(55));
        assert!(report.detail.is_none());
        assert_eq!(report.us, 55_000);
        let mut b = Build::default();
        b.push(Span(Lookup, t, t + Duration::from_millis(1)));
        b.push(Span(Fresh, t, t + Duration::from_millis(3)));
        assert!(b.clipped(t, t + Duration::from_millis(5)).is_none());
    }
}
